use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use vix_core::{
    ClientFrameCache, ClientToDaemon, DAEMON_PROTOCOL_VERSION, DaemonStatusReport, DaemonToClient,
    IpcReadBuffer, Mode, UiFrame, WorkspaceBodyFrame, read_ipc_message, try_current_effective_uid,
    verify_secure_socket_for_connect, write_ipc_message,
};

use crate::clipboard::write_osc52;
use crate::input::{TuiInput, map_crossterm_event_with_kitty};
use crate::render::render_ui_frame;
use crate::telemetry::{DEFAULT_HANG_THRESHOLD, FlightRecorder};
use crate::terminal::{TerminalGuard, cursor_style_for_ui_frame};

const INITIAL_CONNECT_BACKOFF: Duration = Duration::from_millis(5);
const MAX_CONNECT_BACKOFF: Duration = Duration::from_millis(80);
const SOCKET_CHMOD_RACE_RETRIES: usize = 5;
const SOCKET_CHMOD_RACE_SLEEP: Duration = Duration::from_millis(2);
const HANDSHAKE_IO_TIMEOUT: Duration = Duration::from_secs(5);
const CONTROL_RPC_TIMEOUT: Duration = Duration::from_secs(5);
const INITIAL_FRAME_WAIT: Duration = Duration::from_millis(50);
const POST_INPUT_FRAME_WAIT: Duration = Duration::from_millis(4);
const ACTIVE_INPUT_POLL: Duration = Duration::from_millis(4);
const IDLE_INPUT_POLL: Duration = Duration::from_millis(16);
const ACTIVE_POLL_WINDOW: Duration = Duration::from_millis(250);
const MAX_INPUT_DRAIN_BATCH: usize = 16;
const READER_CHANNEL_CAP: usize = 64;
const READER_SEND_POLL: Duration = Duration::from_millis(2);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttachOptions {
    pub launch_cwd: PathBuf,
    pub target_workspace: Option<PathBuf>,
    pub open_files: Vec<PathBuf>,
    pub open_explorer_dir: Option<PathBuf>,
    pub log_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientExitOutcome {
    Detached {
        workspace_count: usize,
        live_session_count: usize,
    },
    SessionEnded,
    ConnectionLost(String),
    Rejected {
        protocol_version: u32,
        binary_version: String,
        has_live_state: bool,
        reason: String,
        daemon_instance_id: Option<String>,
    },
}

fn is_transient_socket_chmod_race(socket_path: &Path) -> bool {
    let Ok(expected_uid) = try_current_effective_uid() else {
        return false;
    };
    let Some(parent) = socket_path.parent() else {
        return false;
    };
    let Ok(parent_meta) = fs::symlink_metadata(parent) else {
        return false;
    };
    if parent_meta.file_type().is_symlink()
        || !parent_meta.file_type().is_dir()
        || parent_meta.uid() != expected_uid
        || (parent_meta.mode() & 0o777) != 0o700
    {
        return false;
    }
    let Ok(sock_meta) = fs::symlink_metadata(socket_path) else {
        return false;
    };
    !sock_meta.file_type().is_symlink()
        && sock_meta.file_type().is_socket()
        && sock_meta.uid() == expected_uid
        && (sock_meta.mode() & 0o077) != 0
}

fn verify_socket_allowing_bind_chmod_race(socket_path: &Path) -> io::Result<()> {
    for _ in 0..SOCKET_CHMOD_RACE_RETRIES {
        match verify_secure_socket_for_connect(socket_path) {
            Ok(()) => return Ok(()),
            Err(err)
                if err.kind() == io::ErrorKind::PermissionDenied
                    && is_transient_socket_chmod_race(socket_path) =>
            {
                thread::sleep(SOCKET_CHMOD_RACE_SLEEP);
            }
            Err(err) => return Err(err),
        }
    }
    verify_secure_socket_for_connect(socket_path)
}

fn is_retryable_connect_error(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::WouldBlock
            | io::ErrorKind::Interrupted
    )
}

pub fn connect_to_daemon_with_backoff(
    socket_path: &Path,
    timeout: Duration,
) -> io::Result<UnixStream> {
    let deadline = Instant::now() + timeout;
    let mut backoff = INITIAL_CONNECT_BACKOFF;

    loop {
        let attempt_err = match verify_socket_allowing_bind_chmod_race(socket_path) {
            Ok(()) => match UnixStream::connect(socket_path) {
                Ok(stream) => match verify_socket_allowing_bind_chmod_race(socket_path) {
                    Ok(()) => return Ok(stream),
                    Err(recheck_err) if recheck_err.kind() == io::ErrorKind::NotFound => {
                        recheck_err
                    }
                    Err(recheck_err) => return Err(recheck_err),
                },
                Err(conn_err) if is_retryable_connect_error(conn_err.kind()) => conn_err,
                Err(conn_err) => return Err(conn_err),
            },
            Err(sec_err) if sec_err.kind() == io::ErrorKind::NotFound => sec_err,
            Err(sec_err) => return Err(sec_err),
        };

        let now = Instant::now();
        if now >= deadline {
            return Err(attempt_err);
        }
        let remaining = deadline.saturating_duration_since(now);
        thread::sleep(backoff.min(remaining));
        backoff = backoff.saturating_mul(2).min(MAX_CONNECT_BACKOFF);
    }
}

fn connect_control_socket(socket_path: &Path) -> Result<Option<UnixStream>, String> {
    match verify_socket_allowing_bind_chmod_race(socket_path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }

    let stream = match UnixStream::connect(socket_path) {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(e) => {
            return Err(format!(
                "failed to connect to daemon socket '{}': {e}",
                socket_path.display()
            ));
        }
    };

    match verify_socket_allowing_bind_chmod_race(socket_path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }

    let _ = stream.set_read_timeout(Some(CONTROL_RPC_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONTROL_RPC_TIMEOUT));
    Ok(Some(stream))
}

pub fn query_daemon_sessions(socket_path: &Path) -> Result<Option<DaemonStatusReport>, String> {
    let Some(mut stream) = connect_control_socket(socket_path)? else {
        return Ok(None);
    };

    write_ipc_message(&mut stream, &ClientToDaemon::ListSessions)
        .map_err(|e| format!("failed to send ListSessions request: {e}"))?;

    match read_ipc_message::<_, DaemonToClient>(&mut stream) {
        Ok(Some(DaemonToClient::SessionsReport(report))) => Ok(Some(report)),
        Ok(Some(other)) => Err(format!(
            "unexpected daemon reply to ListSessions: {other:?}"
        )),
        Ok(None) => Err("daemon closed connection before sending SessionsReport".to_string()),
        Err(e) => Err(format!("failed reading SessionsReport from daemon: {e}")),
    }
}

pub fn request_kill_server_matching(
    socket_path: &Path,
    force: bool,
    expected_daemon_id: Option<&str>,
) -> Result<Option<(bool, String)>, String> {
    let Some(mut stream) = connect_control_socket(socket_path)? else {
        return Ok(None);
    };

    write_ipc_message(
        &mut stream,
        &ClientToDaemon::KillServer {
            force,
            expected_daemon_id: expected_daemon_id.map(|s| s.to_string()),
        },
    )
    .map_err(|e| format!("failed to send KillServer request: {e}"))?;

    match read_ipc_message::<_, DaemonToClient>(&mut stream) {
        Ok(Some(DaemonToClient::KillServerAck { ok, message })) => Ok(Some((ok, message))),
        Ok(Some(other)) => Err(format!("unexpected daemon reply to KillServer: {other:?}")),
        Ok(None) => Err("daemon closed connection before sending KillServerAck".to_string()),
        Err(e) => Err(format!("failed reading KillServerAck from daemon: {e}")),
    }
}

pub fn request_kill_server(
    socket_path: &Path,
    force: bool,
) -> Result<Option<(bool, String)>, String> {
    request_kill_server_matching(socket_path, force, None)
}

enum ReaderEvent {
    Message(DaemonToClient),
    Eof,
    Error(String),
}

enum HandshakeOutcome {
    Accepted(PendingAttachedStream),
    Exited(ClientExitOutcome),
}

struct PendingAttachedStream {
    stream: UnixStream,
    cols: u16,
    rows: u16,
}

impl PendingAttachedStream {
    fn into_session(self) -> io::Result<ClientSession> {
        let reader_stream = self.stream.try_clone()?;
        let (tx, rx) = mpsc::sync_channel(READER_CHANNEL_CAP);
        let closed_flag = Arc::new(AtomicBool::new(false));
        let reader_closed = Arc::clone(&closed_flag);

        let reader_join = thread::spawn(move || {
            run_daemon_reader(reader_stream, tx, reader_closed);
        });

        Ok(ClientSession {
            writer: self.stream,
            rx: Some(rx),
            closed_flag,
            reader_join: Some(reader_join),
            cache: ClientFrameCache::new(),
            cols: self.cols,
            rows: self.rows,
        })
    }
}

fn perform_attach_handshake(
    mut stream: UnixStream,
    cols: u16,
    rows: u16,
    opts: &AttachOptions,
) -> HandshakeOutcome {
    let _ = stream.set_read_timeout(Some(HANDSHAKE_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));

    let attach_msg = ClientToDaemon::Attach {
        protocol_version: DAEMON_PROTOCOL_VERSION,
        binary_version: env!("CARGO_PKG_VERSION").to_string(),
        cols,
        rows,
        launch_cwd: opts.launch_cwd.clone(),
        target_workspace: opts.target_workspace.clone(),
        open_files: opts.open_files.clone(),
        open_explorer_dir: opts.open_explorer_dir.clone(),
    };

    if let Err(err) = write_ipc_message(&mut stream, &attach_msg) {
        return HandshakeOutcome::Exited(ClientExitOutcome::ConnectionLost(format!(
            "failed sending Attach handshake: {err}"
        )));
    }

    match read_ipc_message::<_, DaemonToClient>(&mut stream) {
        Ok(Some(DaemonToClient::AttachAck { .. })) => {
            let _ = stream.set_read_timeout(None);
            let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));
            HandshakeOutcome::Accepted(PendingAttachedStream { stream, cols, rows })
        }
        Ok(Some(DaemonToClient::AttachRejected {
            protocol_version,
            binary_version,
            has_live_state,
            reason,
            daemon_instance_id,
        })) => HandshakeOutcome::Exited(ClientExitOutcome::Rejected {
            protocol_version,
            binary_version,
            has_live_state,
            reason,
            daemon_instance_id,
        }),
        Ok(Some(DaemonToClient::SessionEnded)) => {
            HandshakeOutcome::Exited(ClientExitOutcome::SessionEnded)
        }
        Ok(Some(DaemonToClient::Detached {
            workspace_count,
            live_session_count,
        })) => HandshakeOutcome::Exited(ClientExitOutcome::Detached {
            workspace_count,
            live_session_count,
        }),
        Ok(Some(other)) => HandshakeOutcome::Exited(ClientExitOutcome::ConnectionLost(format!(
            "unexpected daemon handshake response: {other:?}"
        ))),
        Ok(None) => HandshakeOutcome::Exited(ClientExitOutcome::ConnectionLost(
            "daemon closed connection during attach handshake".to_string(),
        )),
        Err(err) => HandshakeOutcome::Exited(ClientExitOutcome::ConnectionLost(format!(
            "attach handshake failed: {err}"
        ))),
    }
}

fn send_reader_event(
    tx: &SyncSender<ReaderEvent>,
    closed_flag: &AtomicBool,
    mut event: ReaderEvent,
) -> bool {
    loop {
        if closed_flag.load(Ordering::Acquire) {
            return false;
        }
        match tx.try_send(event) {
            Ok(()) => return true,
            Err(TrySendError::Full(returned)) => {
                event = returned;
                if closed_flag.load(Ordering::Acquire) {
                    return false;
                }
                thread::sleep(READER_SEND_POLL);
            }
            Err(TrySendError::Disconnected(_)) => return false,
        }
    }
}

fn run_daemon_reader(
    mut reader: UnixStream,
    tx: SyncSender<ReaderEvent>,
    closed_flag: Arc<AtomicBool>,
) {
    let mut rbuf = IpcReadBuffer::new();
    let mut chunk = [0u8; 8192];

    loop {
        if closed_flag.load(Ordering::Acquire) {
            break;
        }
        match reader.read(&mut chunk) {
            Ok(0) => {
                if !closed_flag.load(Ordering::Acquire) {
                    let _ = send_reader_event(&tx, &closed_flag, ReaderEvent::Eof);
                }
                break;
            }
            Ok(n) => {
                if let Err(err) = rbuf.push_bytes(&chunk[..n]) {
                    let _ = send_reader_event(&tx, &closed_flag, ReaderEvent::Error(err));
                    break;
                }
                loop {
                    match rbuf.next_frame::<DaemonToClient>() {
                        Ok(Some(msg)) => {
                            if !send_reader_event(&tx, &closed_flag, ReaderEvent::Message(msg)) {
                                return;
                            }
                        }
                        Ok(None) => break,
                        Err(err) => {
                            let _ = send_reader_event(&tx, &closed_flag, ReaderEvent::Error(err));
                            return;
                        }
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                if !closed_flag.load(Ordering::Acquire) {
                    let _ = send_reader_event(&tx, &closed_flag, ReaderEvent::Error(e.to_string()));
                }
                break;
            }
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct SessionPoll {
    pub frame_updated: bool,
    pub saw_osc52: bool,
    pub saw_frame_after_osc52: bool,
    pub exit: Option<ClientExitOutcome>,
}

pub(crate) struct ClientSession {
    writer: UnixStream,
    rx: Option<Receiver<ReaderEvent>>,
    closed_flag: Arc<AtomicBool>,
    reader_join: Option<JoinHandle<()>>,
    cache: ClientFrameCache,
    cols: u16,
    rows: u16,
}

impl ClientSession {
    #[cfg(test)]
    pub(crate) fn attach(
        stream: UnixStream,
        cols: u16,
        rows: u16,
        opts: &AttachOptions,
    ) -> io::Result<Result<Self, ClientExitOutcome>> {
        match perform_attach_handshake(stream, cols, rows, opts) {
            HandshakeOutcome::Accepted(pending) => Ok(Ok(pending.into_session()?)),
            HandshakeOutcome::Exited(outcome) => Ok(Err(outcome)),
        }
    }

    pub(crate) fn current_frame(&self) -> Option<&UiFrame> {
        self.cache.current()
    }

    pub(crate) fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    pub(crate) fn send_input(&mut self, input: TuiInput) -> Result<(), ClientExitOutcome> {
        let msg = match input {
            TuiInput::Key(key) => ClientToDaemon::InputKey(key),
            TuiInput::Mouse(mouse) => ClientToDaemon::InputMouse(mouse),
            TuiInput::Paste(text) => ClientToDaemon::InputPaste(text),
            TuiInput::Resize { width, height } => {
                self.cols = width;
                self.rows = height;
                ClientToDaemon::Resize {
                    cols: width,
                    rows: height,
                }
            }
        };

        if let Err(err) = write_ipc_message(&mut self.writer, &msg) {
            let mut sink = io::sink();
            let drained = self.poll_events(Duration::from_millis(5), &mut sink);
            self.closed_flag.store(true, Ordering::Release);
            let _ = self.writer.shutdown(Shutdown::Both);
            if let Some(exit) = drained.exit {
                return Err(exit);
            }
            let reason = if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) {
                format!("daemon write timed out: {err}")
            } else {
                format!("daemon write failed: {err}")
            };
            return Err(ClientExitOutcome::ConnectionLost(reason));
        }
        Ok(())
    }

    fn apply_reader_event<W: Write>(
        &mut self,
        ev: ReaderEvent,
        poll: &mut SessionPoll,
        out: &mut W,
    ) {
        match ev {
            ReaderEvent::Message(DaemonToClient::Frame(delta)) => {
                match self.cache.apply_delta(*delta) {
                    Ok(_) => {
                        poll.frame_updated = true;
                        if poll.saw_osc52 {
                            poll.saw_frame_after_osc52 = true;
                        }
                    }
                    Err(err) => {
                        poll.exit = Some(ClientExitOutcome::ConnectionLost(err));
                    }
                }
            }
            ReaderEvent::Message(DaemonToClient::ClipboardOsc52(clip)) => {
                let _ = write_osc52(out, &clip);
                poll.saw_osc52 = true;
            }
            ReaderEvent::Message(DaemonToClient::Detached {
                workspace_count,
                live_session_count,
            }) => {
                poll.exit = Some(ClientExitOutcome::Detached {
                    workspace_count,
                    live_session_count,
                });
            }
            ReaderEvent::Message(DaemonToClient::SessionEnded) => {
                poll.exit = Some(ClientExitOutcome::SessionEnded);
            }
            ReaderEvent::Message(DaemonToClient::AttachRejected {
                protocol_version,
                binary_version,
                has_live_state,
                reason,
                daemon_instance_id,
            }) => {
                poll.exit = Some(ClientExitOutcome::Rejected {
                    protocol_version,
                    binary_version,
                    has_live_state,
                    reason,
                    daemon_instance_id,
                });
            }
            ReaderEvent::Message(
                DaemonToClient::AttachAck { .. }
                | DaemonToClient::SessionsReport(_)
                | DaemonToClient::KillServerAck { .. },
            ) => {}
            ReaderEvent::Eof => {
                poll.exit = Some(ClientExitOutcome::ConnectionLost(
                    "daemon closed connection".to_string(),
                ));
            }
            ReaderEvent::Error(err) => {
                poll.exit = Some(ClientExitOutcome::ConnectionLost(err));
            }
        }
    }

    pub(crate) fn poll_events<W: Write>(
        &mut self,
        wait: Duration,
        osc52_out: &mut W,
    ) -> SessionPoll {
        let mut poll = SessionPoll::default();
        let Some(rx) = self.rx.take() else {
            poll.exit = Some(ClientExitOutcome::ConnectionLost(
                "daemon session closed".to_string(),
            ));
            return poll;
        };

        if !wait.is_zero() {
            match rx.recv_timeout(wait) {
                Ok(first) => {
                    self.apply_reader_event(first, &mut poll, osc52_out);
                    if poll.exit.is_some() {
                        self.rx = Some(rx);
                        return poll;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.rx = Some(rx);
                    return poll;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    poll.exit = Some(ClientExitOutcome::ConnectionLost(
                        "daemon reader disconnected".to_string(),
                    ));
                    return poll;
                }
            }
        }

        loop {
            match rx.try_recv() {
                Ok(ev) => {
                    self.apply_reader_event(ev, &mut poll, osc52_out);
                    if poll.exit.is_some() {
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    poll.exit = Some(ClientExitOutcome::ConnectionLost(
                        "daemon reader disconnected".to_string(),
                    ));
                    break;
                }
            }
        }

        self.rx = Some(rx);
        poll
    }

    pub(crate) fn shutdown(&mut self) {
        self.closed_flag.store(true, Ordering::Release);
        self.rx.take();
        let _ = self.writer.shutdown(Shutdown::Both);
        if let Some(jh) = self.reader_join.take() {
            let _ = jh.join();
        }
    }
}

impl Drop for ClientSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn pane_count_for_frame(ui: &UiFrame) -> usize {
    match &ui.body {
        WorkspaceBodyFrame::Panes { panes, .. } => panes.len(),
        WorkspaceBodyFrame::GitDiff(_) => 1,
    }
}

fn record_redacted_client_input(
    recorder: &FlightRecorder,
    input: &TuiInput,
    current_mode: Option<Mode>,
    send_us: u64,
) {
    let mode_str = current_mode
        .map(|m| format!("{m:?}"))
        .unwrap_or_else(|| "Unknown".to_string());

    // Never branch on the cached `current_mode` to expose raw keys or mouse coordinates:
    // queued input immediately following `Enter` or `i` on a terminal pane reaches the
    // daemon in `Mode::Terminal` before the next `UiFrame` arrives on the client.
    match input {
        TuiInput::Key(_) => {
            recorder.begin_op("ClientKey", &mode_str, &[]);
            recorder.end_op("ClientKey", Some("InputKey"), send_us);
        }
        TuiInput::Mouse(_) => {
            recorder.begin_op("ClientMouse", &mode_str, &[]);
            recorder.end_op("ClientMouse", Some("InputMouse"), send_us);
        }
        TuiInput::Paste(text) => {
            let cmd = format!("PasteText({}B)", text.len());
            recorder.begin_op("PasteText(...)", &mode_str, &[]);
            recorder.end_op("PasteText(...)", Some(&cmd), send_us);
        }
        TuiInput::Resize { .. } => {}
    }
}

pub fn run_attached_client(
    stream: UnixStream,
    opts: AttachOptions,
) -> io::Result<ClientExitOutcome> {
    let (probe_cols, probe_rows) = crossterm::terminal::size().unwrap_or((80, 24));

    let pending = match perform_attach_handshake(stream, probe_cols, probe_rows, &opts) {
        HandshakeOutcome::Accepted(pending) => pending,
        HandshakeOutcome::Exited(outcome) => return Ok(outcome),
    };

    let recorder = if let Some(path) = opts.log_path.as_deref() {
        let r = FlightRecorder::open(path, DEFAULT_HANG_THRESHOLD)?;
        r.log_session_start(env!("CARGO_PKG_VERSION"), 0, 0);
        Some(r)
    } else {
        None
    };

    let mut session = pending.into_session()?;
    let mut guard = TerminalGuard::new()?;

    let init_sz = guard.terminal_mut().size()?;
    if (init_sz.width, init_sz.height) != session.size()
        && let Err(exit) = session.send_input(TuiInput::Resize {
            width: init_sz.width,
            height: init_sz.height,
        })
    {
        drop(guard);
        session.shutdown();
        return Ok(exit);
    }

    let mut stdout = io::stdout();
    let mut last_activity = Instant::now();
    let mut local_resize_pending = false;
    let mut pending_poll = session.poll_events(INITIAL_FRAME_WAIT, &mut stdout);

    let outcome = loop {
        if pending_poll.frame_updated || local_resize_pending {
            local_resize_pending = false;
            last_activity = Instant::now();
            if pending_poll.exit.is_none()
                && let Some(ui) = session.current_frame()
            {
                let t0 = Instant::now();
                let theme = crate::resolve_theme_for_ui_frame(ui);
                let style = cursor_style_for_ui_frame(ui);
                guard.draw_sync_with_style(style, |frame| render_ui_frame(frame, ui, &theme))?;
                if let Some(r) = &recorder {
                    r.log_render(
                        &format!("{:?}", ui.mode),
                        pane_count_for_frame(ui),
                        t0.elapsed().as_micros() as u64,
                    );
                }
            }
        }

        if let Some(exit) = pending_poll.exit {
            break exit;
        }

        let poll_dur =
            if session.current_frame().is_none() || last_activity.elapsed() < ACTIVE_POLL_WINDOW {
                ACTIVE_INPUT_POLL
            } else {
                IDLE_INPUT_POLL
            };

        let mut sent_input = false;
        let mut input_exit: Option<ClientExitOutcome> = None;

        if crossterm::event::poll(poll_dur)? {
            for _ in 0..MAX_INPUT_DRAIN_BATCH {
                let event = crossterm::event::read()?;
                if let Some(tui_input) =
                    map_crossterm_event_with_kitty(event, guard.kitty_enabled())
                {
                    let cur_mode = session.current_frame().map(|f| f.mode);
                    let is_resize = matches!(tui_input, TuiInput::Resize { .. });
                    let t0 = Instant::now();
                    let to_record = recorder.as_ref().map(|_| tui_input.clone());
                    match session.send_input(tui_input) {
                        Ok(()) => {
                            if is_resize {
                                local_resize_pending = true;
                            }
                            if let (Some(r), Some(inp)) = (&recorder, &to_record) {
                                record_redacted_client_input(
                                    r,
                                    inp,
                                    cur_mode,
                                    t0.elapsed().as_micros() as u64,
                                );
                            }
                            sent_input = true;
                            last_activity = Instant::now();
                        }
                        Err(exit) => {
                            input_exit = Some(exit);
                            break;
                        }
                    }
                }
                if !crossterm::event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }

        if let Some(exit) = input_exit {
            break exit;
        }

        pending_poll = if sent_input {
            session.poll_events(POST_INPUT_FRAME_WAIT, &mut stdout)
        } else {
            session.poll_events(Duration::ZERO, &mut stdout)
        };
    };

    drop(guard);
    session.shutdown();
    drop(recorder);

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use vix_core::{
        AppState, Buffer, Config, DaemonBindOutcome, DaemonServer, KeyCode, KeyEvent, LayoutRect,
        Modifiers, WorkspaceHub, ensure_secure_socket_parent,
    };

    use crate::{format_osc52, render_hub, resolve_theme_for_ui_frame};

    static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct ShortTempDir {
        path: PathBuf,
    }

    impl ShortTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let base = if Path::new("/tmp").is_dir() {
                PathBuf::from("/tmp")
            } else {
                std::env::temp_dir()
            };
            let path = base.join(format!("vxt_{tag}_{}_{seq}", std::process::id()));
            fs::create_dir_all(&path).expect("create isolated short temp dir");
            fs::set_permissions(&path, Permissions::from_mode(0o700))
                .expect("set 0700 on short temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for ShortTempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn make_hub_for_file(ws_dir: &Path, file_path: &Path) -> WorkspaceHub {
        let cfg = Config {
            clipboard: "unnamedplus".to_string(),
            ..Config::default()
        };
        let (buf, _) = Buffer::open_or_new(file_path).expect("open test Rust file");
        let state = AppState::new_in(ws_dir.to_path_buf(), vec![buf], &cfg);
        WorkspaceHub::from_single(state)
    }

    fn assert_ui_matches_local_hub(ui: &UiFrame, local_hub: &mut WorkspaceHub, w: u16, h: u16) {
        let lrect = LayoutRect {
            x: 0,
            y: 0,
            width: w,
            height: h,
        };
        local_hub.sync_viewport_area(lrect);
        local_hub.active_mut().ensure_syntax_ready();
        let expected_ui = local_hub.build_ui_frame(lrect);

        assert_eq!(
            cursor_style_for_ui_frame(ui),
            cursor_style_for_ui_frame(&expected_ui),
            "cursor style mismatch"
        );

        let theme_actual = resolve_theme_for_ui_frame(ui);
        let theme_expected = resolve_theme_for_ui_frame(&expected_ui);

        let mut term_expected = Terminal::new(TestBackend::new(w, h)).unwrap();
        term_expected
            .set_cursor_position((u16::MAX, u16::MAX))
            .unwrap();
        term_expected
            .draw(|frame| render_hub(frame, local_hub, &theme_expected))
            .unwrap();

        let mut term_actual = Terminal::new(TestBackend::new(w, h)).unwrap();
        term_actual
            .set_cursor_position((u16::MAX, u16::MAX))
            .unwrap();
        term_actual
            .draw(|frame| render_ui_frame(frame, ui, &theme_actual))
            .unwrap();

        assert_eq!(
            term_actual.get_cursor_position().unwrap(),
            term_expected.get_cursor_position().unwrap(),
            "cursor position mismatch"
        );

        let buf_exp = term_expected.backend().buffer();
        let buf_act = term_actual.backend().buffer();
        for y in 0..h {
            for x in 0..w {
                let ce = buf_exp.cell((x, y)).unwrap();
                let ca = buf_act.cell((x, y)).unwrap();
                assert_eq!(
                    (ca.symbol(), ca.fg, ca.bg, ca.modifier),
                    (ce.symbol(), ce.fg, ce.bg, ce.modifier),
                    "cell mismatch at ({x}, {y})"
                );
            }
        }
    }

    fn rendered_buffer_contains(ui: &UiFrame, w: u16, h: u16, needle: &str) -> bool {
        let theme = resolve_theme_for_ui_frame(ui);
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|frame| render_ui_frame(frame, ui, &theme))
            .unwrap();
        let buf = term.backend().buffer();
        for y in 0..h {
            let mut row = String::with_capacity(w as usize);
            for x in 0..w {
                row.push_str(buf.cell((x, y)).unwrap().symbol());
            }
            if row.contains(needle) {
                return true;
            }
        }
        false
    }

    #[test]
    fn connect_with_backoff_retries_missing_or_refused_socket_and_fails_fast_on_insecure_dir() {
        let tmp = ShortTempDir::new("bkf");
        let sock_path = tmp.path().join("run").join("vixd.sock");
        let ws_dir = tmp.path().join("ws");
        fs::create_dir_all(&ws_dir).unwrap();
        let main_rs = ws_dir.join("main.rs");
        fs::write(&main_rs, "fn ready() {}\n").unwrap();

        // Also seed a stale ECONNREFUSED socket first to prove backoff retries both NotFound AND ConnectionRefused!
        ensure_secure_socket_parent(&sock_path).unwrap();
        {
            let stale_listener = UnixListener::bind(&sock_path).unwrap();
            fs::set_permissions(&sock_path, Permissions::from_mode(0o600)).unwrap();
            drop(stale_listener);
        }
        assert!(sock_path.exists());

        // Remove parent too in a first subcase: test missing parent/socket first, then stale socket!
        let missing_sock = tmp.path().join("missing_run").join("vixd.sock");
        let missing_sock_bg = missing_sock.clone();
        let hub_missing = make_hub_for_file(&ws_dir, &main_rs);
        let spawner_missing = thread::spawn(move || {
            thread::sleep(Duration::from_millis(45));
            let server = match DaemonServer::bind(missing_sock_bg, hub_missing).expect("bind") {
                DaemonBindOutcome::Bound(s) => s,
                DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
            };
            server.spawn_in_thread()
        });

        let stream_missing = connect_to_daemon_with_backoff(&missing_sock, Duration::from_secs(2))
            .expect("backoff connect should succeed when parent + socket appear after 45ms");
        drop(stream_missing);
        let handle_missing = spawner_missing.join().expect("join spawner_missing");
        handle_missing.shutdown();
        handle_missing.join().expect("clean shutdown 1");

        // Second subcase: stale ECONNREFUSED socket replaced after 45ms by DaemonServer::bind.
        let refused_sock_bg = sock_path.clone();
        let hub_refused = make_hub_for_file(&ws_dir, &main_rs);
        let spawner_refused = thread::spawn(move || {
            thread::sleep(Duration::from_millis(45));
            let server = match DaemonServer::bind(refused_sock_bg, hub_refused).expect("bind") {
                DaemonBindOutcome::Bound(s) => s,
                DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
            };
            server.spawn_in_thread()
        });

        let stream_refused = connect_to_daemon_with_backoff(&sock_path, Duration::from_secs(2))
            .expect("backoff connect should retry ECONNREFUSED stale socket until rebound");
        drop(stream_refused);
        let handle_refused = spawner_refused.join().expect("join spawner_refused");
        handle_refused.shutdown();
        handle_refused.join().expect("clean shutdown 2");

        // Insecure 0755 directory must fail immediately (<50ms) with PermissionDenied instead of sleeping 2s!
        let insecure_dir = tmp.path().join("insecure_run");
        fs::create_dir_all(&insecure_dir).unwrap();
        fs::set_permissions(&insecure_dir, Permissions::from_mode(0o755)).unwrap();
        let insecure_sock = insecure_dir.join("vixd.sock");

        let t0 = Instant::now();
        let err = connect_to_daemon_with_backoff(&insecure_sock, Duration::from_secs(2))
            .expect_err("0755 socket parent must fail with PermissionDenied");
        let elapsed = t0.elapsed();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            elapsed < Duration::from_millis(50),
            "insecure directory should fail fast without sleeping, took {elapsed:?}"
        );

        // Oversized (> 96 bytes) socket path also fails immediately (<50ms) with InvalidInput.
        let long_sock = tmp.path().join("a".repeat(100)).join("vixd.sock");
        let t_long = Instant::now();
        let long_err = connect_to_daemon_with_backoff(&long_sock, Duration::from_secs(2))
            .expect_err("oversized socket path must fail immediately");
        assert_eq!(long_err.kind(), io::ErrorKind::InvalidInput);
        assert!(t_long.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn end_to_end_daemon_and_client_session_preserve_cell_for_cell_rendering_osc52_and_detach_reattach()
     {
        let tmp = ShortTempDir::new("e2e");
        let sock_path = tmp.path().join("run").join("vixd.sock");
        let ws_dir = tmp.path().join("ws");
        fs::create_dir_all(&ws_dir).unwrap();
        let main_rs = ws_dir.join("main.rs");
        fs::write(&main_rs, "").unwrap();

        // Before daemon starts, control queries cleanly report Ok(None).
        assert_eq!(query_daemon_sessions(&sock_path).unwrap(), None);
        assert_eq!(request_kill_server(&sock_path, false).unwrap(), None);

        let daemon_hub = make_hub_for_file(&ws_dir, &main_rs);
        let mut local_hub = make_hub_for_file(&ws_dir, &main_rs);

        let server = match DaemonServer::bind(sock_path.clone(), daemon_hub).expect("bind e2e") {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        let handle = server.spawn_in_thread();

        // 1. Connect Client 1, complete handshake, edit Rust file, yank line with unnamedplus -> OSC 52 + cell-for-cell parity!
        let stream1 =
            connect_to_daemon_with_backoff(&sock_path, Duration::from_secs(2)).expect("connect c1");
        let mut client1 = ClientSession::attach(
            stream1,
            100,
            24,
            &AttachOptions {
                launch_cwd: ws_dir.clone(),
                target_workspace: Some(ws_dir.clone()),
                open_files: Vec::new(),
                open_explorer_dir: None,
                log_path: None,
            },
        )
        .expect("c1 handshake io")
        .expect("c1 AttachAck");

        let mut osc52_buf = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while client1.current_frame().is_none() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for c1 initial frame"
            );
            let poll = client1.poll_events(Duration::from_millis(20), &mut osc52_buf);
            assert!(
                poll.exit.is_none(),
                "unexpected early exit: {:?}",
                poll.exit
            );
        }

        local_hub.sync_viewport_area(LayoutRect {
            x: 0,
            y: 0,
            width: 100,
            height: 24,
        });

        // Enter Insert mode ('i'), type "let x = 42;", return to Normal mode (Esc).
        let enter_insert = KeyEvent::plain(KeyCode::Char('i'));
        client1.send_input(TuiInput::Key(enter_insert)).unwrap();
        local_hub.handle_key(enter_insert);
        while client1.current_frame().map(|f| f.mode) != Some(Mode::Insert) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for Insert mode frame"
            );
            let poll = client1.poll_events(Duration::from_millis(20), &mut osc52_buf);
            assert!(poll.exit.is_none());
        }

        for ch in "let x = 42;".chars() {
            let ev = KeyEvent::plain(KeyCode::Char(ch));
            client1.send_input(TuiInput::Key(ev)).unwrap();
            local_hub.handle_key(ev);
        }
        let esc = KeyEvent::plain(KeyCode::Esc);
        client1.send_input(TuiInput::Key(esc)).unwrap();
        local_hub.handle_key(esc);

        while client1.current_frame().map(|f| f.mode) != Some(Mode::Normal) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for post-Esc Normal mode frame"
            );
            let poll = client1.poll_events(Duration::from_millis(20), &mut osc52_buf);
            assert!(poll.exit.is_none());
        }

        // Yank line ('yy') with unnamedplus -> verify ClipboardOsc52 OSC 52 payload + post-yy frame parity!
        osc52_buf.clear();
        for _ in 0..2 {
            let y_ev = KeyEvent::plain(KeyCode::Char('y'));
            client1.send_input(TuiInput::Key(y_ev)).unwrap();
            local_hub.handle_key(y_ev);
        }
        let _ = local_hub.active_mut().take_pending_clipboard_write();

        let mut got_osc52 = false;
        let mut got_post_yank_frame = false;
        while !(got_osc52 && got_post_yank_frame) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for ClipboardOsc52 and post-yy Frame"
            );
            let poll = client1.poll_events(Duration::from_millis(20), &mut osc52_buf);
            assert!(poll.exit.is_none());
            if got_osc52 && poll.frame_updated {
                got_post_yank_frame = true;
            }
            if poll.saw_osc52 {
                got_osc52 = true;
                if poll.saw_frame_after_osc52 {
                    got_post_yank_frame = true;
                }
            }
        }

        assert_eq!(
            String::from_utf8(osc52_buf.clone()).unwrap(),
            format_osc52("let x = 42;"),
            "expected exact OSC 52 clipboard sequence from unnamedplus yy"
        );

        let ui_c1 = client1.current_frame().expect("c1 frame").clone();
        assert!(rendered_buffer_contains(&ui_c1, 100, 24, "let x = 42;"));
        assert_ui_matches_local_hub(&ui_c1, &mut local_hub, 100, 24);

        // 2. Detach Client 1 via <Space>D -> assert Detached { workspace_count: 1, .. }.
        local_hub.set_daemon_mode(true);
        let leader_space = KeyEvent::plain(KeyCode::Char(' '));
        let detach_d = KeyEvent::new(KeyCode::Char('D'), Modifiers::SHIFT);
        client1.send_input(TuiInput::Key(leader_space)).unwrap();
        client1.send_input(TuiInput::Key(detach_d)).unwrap();
        local_hub.handle_key(leader_space);
        local_hub.handle_key(detach_d);
        let _ = local_hub.take_daemon_request();

        let detach_outcome = loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for Detached outcome"
            );
            let poll = client1.poll_events(Duration::from_millis(20), &mut osc52_buf);
            if let Some(exit) = poll.exit {
                break exit;
            }
        };
        assert_eq!(
            detach_outcome,
            ClientExitOutcome::Detached {
                workspace_count: 1,
                live_session_count: 0,
            }
        );
        drop(client1);

        // 3. Reconnect Client 2 via connect_to_daemon_with_backoff with target_workspace: None!
        let stream2 =
            connect_to_daemon_with_backoff(&sock_path, Duration::from_secs(2)).expect("connect c2");
        let mut client2 = ClientSession::attach(
            stream2,
            100,
            24,
            &AttachOptions {
                launch_cwd: tmp.path().to_path_buf(),
                target_workspace: None,
                open_files: Vec::new(),
                open_explorer_dir: None,
                log_path: None,
            },
        )
        .expect("c2 handshake io")
        .expect("c2 AttachAck");

        let mut osc52_c2 = Vec::new();
        while client2.current_frame().is_none() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for c2 initial frame"
            );
            let poll = client2.poll_events(Duration::from_millis(20), &mut osc52_c2);
            assert!(poll.exit.is_none());
        }

        let ui_c2 = client2.current_frame().expect("c2 initial frame").clone();
        assert!(rendered_buffer_contains(&ui_c2, 100, 24, "let x = 42;"));
        assert_ui_matches_local_hub(&ui_c2, &mut local_hub, 100, 24);

        // 4. query_daemon_sessions reports dirty_buffer_count == 1.
        let report = query_daemon_sessions(&sock_path)
            .expect("query_daemon_sessions ok")
            .expect("running vixd report");
        assert_eq!(report.protocol_version, DAEMON_PROTOCOL_VERSION);
        assert_eq!(report.attached_clients, 1);
        assert_eq!(report.workspaces.len(), 1);
        assert_eq!(report.workspaces[0].dirty_buffer_count, 1);

        // Non-force request_kill_server refuses while dirty buffer is open.
        let (refused_ok, refused_msg) = request_kill_server(&sock_path, false)
            .expect("non-force request_kill_server ok")
            .expect("running vixd kill refusal");
        assert!(!refused_ok, "non-force kill should refuse on dirty buffer");
        assert!(!refused_msg.is_empty());

        // 5. request_kill_server(..., true) cleanly stops vixd and sends SessionEnded to Client 2!
        let (killed_ok, killed_msg) = request_kill_server(&sock_path, true)
            .expect("request_kill_server ok")
            .expect("running vixd kill ack");
        assert!(killed_ok, "force kill must succeed: {killed_msg}");

        let c2_exit = loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for SessionEnded on Client 2"
            );
            let poll = client2.poll_events(Duration::from_millis(20), &mut osc52_c2);
            if let Some(exit) = poll.exit {
                break exit;
            }
        };
        assert_eq!(c2_exit, ClientExitOutcome::SessionEnded);
        drop(client2);

        handle.join().expect("daemon server thread exited cleanly");
        assert_eq!(query_daemon_sessions(&sock_path).unwrap(), None);
        assert_eq!(request_kill_server(&sock_path, false).unwrap(), None);
    }

    #[test]
    fn run_attached_client_returns_rejected_before_entering_terminal_guard() {
        let (client_stream, mut daemon_side) = UnixStream::pair().expect("socketpair");
        let responder = thread::spawn(move || {
            let msg: ClientToDaemon = read_ipc_message(&mut daemon_side)
                .expect("read Attach")
                .expect("non-EOF Attach");
            assert!(matches!(msg, ClientToDaemon::Attach { .. }));
            write_ipc_message(
                &mut daemon_side,
                &DaemonToClient::AttachRejected {
                    protocol_version: DAEMON_PROTOCOL_VERSION,
                    binary_version: "0.7.9".to_string(),
                    has_live_state: true,
                    reason: "version mismatch: 1 dirty buffer".to_string(),
                    daemon_instance_id: None,
                },
            )
            .expect("write AttachRejected");
        });

        let outcome = run_attached_client(client_stream, AttachOptions::default())
            .expect("AttachRejected must return Ok without touching TerminalGuard");
        responder.join().expect("join mock daemon");

        assert_eq!(
            outcome,
            ClientExitOutcome::Rejected {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: "0.7.9".to_string(),
                has_live_state: true,
                reason: "version mismatch: 1 dirty buffer".to_string(),
                daemon_instance_id: None,
            }
        );
    }

    #[test]
    fn client_session_handles_resize_security_errors_and_connection_lost_cleanly() {
        let tmp = ShortTempDir::new("res");
        let insecure_dir = tmp.path().join("bad_perm");
        fs::create_dir_all(&insecure_dir).unwrap();
        fs::set_permissions(&insecure_dir, Permissions::from_mode(0o755)).unwrap();
        let bad_sock = insecure_dir.join("vixd.sock");
        assert!(query_daemon_sessions(&bad_sock).is_err());
        assert!(request_kill_server(&bad_sock, false).is_err());

        // Verify ClientSession Resize updates viewport dimensions and EOF yields ConnectionLost.
        let (client_stream, mut daemon_side) = UnixStream::pair().expect("socketpair");
        let ws_dir = tmp.path().join("ws");
        fs::create_dir_all(&ws_dir).unwrap();
        let main_rs = ws_dir.join("main.rs");
        fs::write(&main_rs, "fn resize_check() {}\n").unwrap();
        let mut hub = make_hub_for_file(&ws_dir, &main_rs);

        let mock_daemon = thread::spawn(move || {
            let attach: ClientToDaemon = read_ipc_message(&mut daemon_side).unwrap().unwrap();
            assert!(matches!(
                attach,
                ClientToDaemon::Attach {
                    cols: 80,
                    rows: 24,
                    ..
                }
            ));
            write_ipc_message(
                &mut daemon_side,
                &DaemonToClient::AttachAck {
                    protocol_version: DAEMON_PROTOCOL_VERSION,
                    binary_version: env!("CARGO_PKG_VERSION").to_string(),
                },
            )
            .unwrap();

            let mut encoder = vix_core::DaemonFrameEncoder::new();
            let rect1 = LayoutRect {
                x: 0,
                y: 0,
                width: 80,
                height: 24,
            };
            hub.sync_viewport_area(rect1);
            let f1 = hub.build_ui_frame(rect1);
            write_ipc_message(
                &mut daemon_side,
                &DaemonToClient::Frame(Box::new(encoder.encode_delta(f1))),
            )
            .unwrap();

            let resize: ClientToDaemon = read_ipc_message(&mut daemon_side).unwrap().unwrap();
            assert_eq!(
                resize,
                ClientToDaemon::Resize {
                    cols: 120,
                    rows: 36,
                }
            );
            let rect2 = LayoutRect {
                x: 0,
                y: 0,
                width: 120,
                height: 36,
            };
            hub.sync_viewport_area(rect2);
            let f2 = hub.build_ui_frame(rect2);
            write_ipc_message(
                &mut daemon_side,
                &DaemonToClient::Frame(Box::new(encoder.encode_delta(f2))),
            )
            .unwrap();

            // Simulate abrupt daemon crash / EOF.
            drop(daemon_side);
        });

        let mut session = ClientSession::attach(client_stream, 80, 24, &AttachOptions::default())
            .unwrap()
            .unwrap();
        let mut sink = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while session.current_frame().is_none() {
            assert!(Instant::now() < deadline);
            session.poll_events(Duration::from_millis(20), &mut sink);
        }
        assert_eq!(session.size(), (80, 24));

        session
            .send_input(TuiInput::Resize {
                width: 120,
                height: 36,
            })
            .unwrap();
        assert_eq!(session.size(), (120, 36));

        let mut saw_120x36 = false;
        let mut final_exit = None;
        while final_exit.is_none() {
            assert!(Instant::now() < deadline);
            let poll = session.poll_events(Duration::from_millis(20), &mut sink);
            if session
                .current_frame()
                .is_some_and(|f| f.terminal_area.width == 120 && f.terminal_area.height == 36)
            {
                saw_120x36 = true;
            }
            if let Some(exit) = poll.exit {
                final_exit = Some(exit);
            }
        }
        assert!(saw_120x36, "expected resized 120x36 UiFrame before EOF");
        assert!(matches!(
            final_exit,
            Some(ClientExitOutcome::ConnectionLost(_))
        ));
        mock_daemon.join().unwrap();
    }

    #[test]
    fn client_flight_recorder_redacts_terminal_keys_mouse_and_paste_payloads() {
        let tmp = ShortTempDir::new("flt");
        let log_path = tmp.path().join("client_flight.jsonl");

        {
            let recorder = FlightRecorder::open(&log_path, DEFAULT_HANG_THRESHOLD).unwrap();
            record_redacted_client_input(
                &recorder,
                &TuiInput::Key(KeyEvent::plain(KeyCode::Char('Z'))),
                Some(Mode::Terminal),
                15,
            );
            record_redacted_client_input(
                &recorder,
                &TuiInput::Paste("SUPER_SECRET_PASTE_123".to_string()),
                Some(Mode::Terminal),
                20,
            );
            record_redacted_client_input(
                &recorder,
                &TuiInput::Mouse(vix_core::MouseEvent {
                    kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                    col: 33,
                    row: 9,
                    modifiers: Modifiers::NONE,
                }),
                Some(Mode::Terminal),
                10,
            );

            // Rapid Enter + password while cached frame is still Mode::Normal (before daemon's
            // Mode::Terminal frame arrives) MUST also never leak raw keystrokes.
            record_redacted_client_input(
                &recorder,
                &TuiInput::Key(KeyEvent::plain(KeyCode::Enter)),
                Some(Mode::Normal),
                12,
            );
            for ch in "s3cr3t!".chars() {
                record_redacted_client_input(
                    &recorder,
                    &TuiInput::Key(KeyEvent::plain(KeyCode::Char(ch))),
                    Some(Mode::Normal),
                    8,
                );
            }
            record_redacted_client_input(
                &recorder,
                &TuiInput::Mouse(vix_core::MouseEvent {
                    kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                    col: 44,
                    row: 11,
                    modifiers: Modifiers::NONE,
                }),
                Some(Mode::Normal),
                9,
            );
        }

        let content = fs::read_to_string(&log_path).unwrap();
        assert!(content.contains("\"input\":\"ClientKey\""));
        assert!(content.contains("\"cmd\":\"InputKey\""));
        assert!(content.contains("\"input\":\"ClientMouse\""));
        assert!(content.contains("\"cmd\":\"InputMouse\""));
        assert!(content.contains("\"input\":\"PasteText(...)\""));
        assert!(content.contains("\"cmd\":\"PasteText(22B)\""));
        assert!(
            !content.contains("Char('Z')")
                && !content.contains("s3cr3t")
                && !content.contains("Char('s')")
                && !content.contains("SUPER_SECRET_PASTE_123")
                && !content.contains("col: 33")
                && !content.contains("col: 44"),
            "sensitive client input leaked into flight log: {content}"
        );
    }

    #[test]
    fn bounded_reader_sync_channel_exits_cleanly_on_shutdown_when_full() {
        let (client_stream, mut daemon_side) = UnixStream::pair().expect("socketpair");
        let flood_thread = thread::spawn(move || {
            let _attach: ClientToDaemon = read_ipc_message(&mut daemon_side).unwrap().unwrap();
            write_ipc_message(
                &mut daemon_side,
                &DaemonToClient::AttachAck {
                    protocol_version: DAEMON_PROTOCOL_VERSION,
                    binary_version: env!("CARGO_PKG_VERSION").to_string(),
                },
            )
            .unwrap();
            let _ = daemon_side.set_write_timeout(Some(Duration::from_millis(50)));
            for i in 0..(READER_CHANNEL_CAP * 3) {
                if write_ipc_message(
                    &mut daemon_side,
                    &DaemonToClient::ClipboardOsc52(format!("clip-{i}")),
                )
                .is_err()
                {
                    break;
                }
            }
        });

        let mut session = ClientSession::attach(client_stream, 80, 24, &AttachOptions::default())
            .expect("attach io")
            .expect("AttachAck");
        // Allow reader thread to fill bounded 64-item sync_channel without client polling.
        thread::sleep(Duration::from_millis(30));

        let t0 = Instant::now();
        session.shutdown();
        assert!(
            t0.elapsed() < Duration::from_millis(250),
            "ClientSession::shutdown must not deadlock when bounded sync_channel(64) is full"
        );
        flood_thread.join().expect("join flood_thread");
    }

    #[test]
    fn attach_retains_write_timeout_and_write_stall_or_broken_pipe_yields_connection_lost() {
        // 1. Stalled daemon (never reads after AttachAck): post-handshake stream MUST retain
        // SO_SNDTIMEO = Some(HANDSHAKE_IO_TIMEOUT), clear SO_RCVTIMEO = None, and convert
        // socket buffer full write timeout (WouldBlock / TimedOut) into ConnectionLost cleanly.
        let (client_stream, mut stalled_daemon) = UnixStream::pair().expect("socketpair");
        let (release_tx, release_rx) = mpsc::channel::<()>();

        let stalled_thread = thread::spawn(move || {
            let attach: ClientToDaemon = read_ipc_message(&mut stalled_daemon).unwrap().unwrap();
            assert!(matches!(attach, ClientToDaemon::Attach { .. }));
            write_ipc_message(
                &mut stalled_daemon,
                &DaemonToClient::AttachAck {
                    protocol_version: DAEMON_PROTOCOL_VERSION,
                    binary_version: env!("CARGO_PKG_VERSION").to_string(),
                },
            )
            .unwrap();
            // Hold socket open without ever reading so client outbound buffer fills up.
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
            drop(stalled_daemon);
        });

        let mut session = ClientSession::attach(client_stream, 80, 24, &AttachOptions::default())
            .expect("attach io")
            .expect("AttachAck");

        assert_eq!(
            session.writer.write_timeout().expect("query write_timeout"),
            Some(HANDSHAKE_IO_TIMEOUT),
            "post-AttachAck client writer must retain SO_SNDTIMEO"
        );
        assert_eq!(
            session.writer.read_timeout().expect("query read_timeout"),
            None,
            "post-AttachAck socket must clear SO_RCVTIMEO for blocking reader thread"
        );

        // Shorten SO_SNDTIMEO to 25ms for fast deterministic timeout verification.
        session
            .writer
            .set_write_timeout(Some(Duration::from_millis(25)))
            .expect("set 25ms write timeout");

        let chunk = "x".repeat(64 * 1024);
        let t_stall = Instant::now();
        let mut stall_outcome = None;
        for _ in 0..256 {
            match session.send_input(TuiInput::Paste(chunk.clone())) {
                Ok(()) => continue,
                Err(exit) => {
                    stall_outcome = Some(exit);
                    break;
                }
            }
        }
        assert!(
            t_stall.elapsed() < Duration::from_secs(2),
            "write timeout must not hang"
        );
        match stall_outcome {
            Some(ClientExitOutcome::ConnectionLost(msg)) => {
                assert!(
                    msg.contains("timed out") || msg.contains("write failed"),
                    "unexpected ConnectionLost message: {msg}"
                );
            }
            other => panic!("expected ConnectionLost on stalled daemon write, got {other:?}"),
        }

        let t_shutdown = Instant::now();
        session.shutdown();
        drop(session);
        assert!(
            t_shutdown.elapsed() < Duration::from_millis(500),
            "shutdown/drop must wake reader thread without hanging even while peer is stalled"
        );
        let _ = release_tx.send(());
        stalled_thread.join().expect("join stalled_thread");

        // 2. BrokenPipe / abrupt peer close on outbound write also yields ConnectionLost cleanly.
        let (client_stream2, mut closed_daemon) = UnixStream::pair().expect("socketpair 2");
        let closed_thread = thread::spawn(move || {
            let _attach: ClientToDaemon = read_ipc_message(&mut closed_daemon).unwrap().unwrap();
            write_ipc_message(
                &mut closed_daemon,
                &DaemonToClient::AttachAck {
                    protocol_version: DAEMON_PROTOCOL_VERSION,
                    binary_version: env!("CARGO_PKG_VERSION").to_string(),
                },
            )
            .unwrap();
            drop(closed_daemon);
        });

        let mut session2 = ClientSession::attach(client_stream2, 80, 24, &AttachOptions::default())
            .expect("attach 2 io")
            .expect("AttachAck 2");
        closed_thread.join().expect("join closed_thread");

        let mut pipe_outcome = None;
        for _ in 0..16 {
            if let Err(exit) = session2.send_input(TuiInput::Paste(chunk.clone())) {
                pipe_outcome = Some(exit);
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(
            matches!(pipe_outcome, Some(ClientExitOutcome::ConnectionLost(_))),
            "expected ConnectionLost on broken pipe, got {pipe_outcome:?}"
        );
    }

    #[test]
    fn bind_chmod_race_verifier_retries_transient_window_and_rejects_permanent_or_dir_violations() {
        let tmp = ShortTempDir::new("rc");
        let sock_path = tmp.path().join("run").join("vixd.sock");
        ensure_secure_socket_parent(&sock_path).unwrap();

        let listener = UnixListener::bind(&sock_path).unwrap();
        fs::set_permissions(&sock_path, Permissions::from_mode(0o644)).unwrap();

        let sock_bg = sock_path.clone();
        let chmod_worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(4));
            fs::set_permissions(&sock_bg, Permissions::from_mode(0o600)).unwrap();
        });

        verify_socket_allowing_bind_chmod_race(&sock_path)
            .expect("5x2ms retry window should bridge a 4ms bind->chmod preemption gap");
        chmod_worker.join().unwrap();

        // Permanently 0644 socket must still fail with PermissionDenied after the 10ms budget.
        fs::set_permissions(&sock_path, Permissions::from_mode(0o644)).unwrap();
        let err = verify_socket_allowing_bind_chmod_race(&sock_path)
            .expect_err("permanently 0644 socket must fail");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        drop(listener);
    }
}
