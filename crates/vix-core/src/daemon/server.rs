use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, Permissions};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::app::{DispatchOutcome, MessageKind};
use crate::buffer::expand_tilde;
use crate::command::Command;
use crate::daemon::protocol::{
    ClientToDaemon, DAEMON_PROTOCOL_VERSION, DaemonLockGuard, DaemonToClient, IpcReadBuffer,
    MAX_IPC_FRAME_BYTES, encode_ipc_frame, ensure_secure_socket_parent, try_current_effective_uid,
};
use crate::layout_tree::LayoutRect;
use crate::ui_frame::{DaemonFrameEncoder, UiFrame};
use crate::ui_layout::MouseDragState;
use crate::workspace_hub::{HubDaemonRequest, WorkspaceHub};

const DEFAULT_WRITE_STALL_TIMEOUT: Duration = Duration::from_secs(5);
const CLIENT_INBOUND_CAP: usize = 128;
const MAX_INBOUND_BATCH_PER_CLIENT: usize = 32;
const MAX_PENDING_CONTROL_ITEMS: usize = 32;
const MAX_CLIENT_COLS: u16 = 1000;
const MAX_CLIENT_ROWS: u16 = 500;
const MAX_IN_FLIGHT_WRITE_BYTES: usize = MAX_IPC_FRAME_BYTES + 64;

fn clamp_client_dims(cols: u16, rows: u16) -> (u16, u16) {
    (cols.min(MAX_CLIENT_COLS), rows.min(MAX_CLIENT_ROWS))
}
const LIVE_POLL_INTERVAL: Duration = Duration::from_millis(16);
const EXPLORER_POLL_INTERVAL: Duration = Duration::from_millis(500);
const SHUTDOWN_DRAIN_BUDGET: Duration = Duration::from_millis(150);

type ClientId = u64;

enum ServerSignal {
    Accepted(UnixStream),
    Wake,
    Shutdown,
}

enum ClientInbound {
    Message(ClientToDaemon),
    Disconnected,
}

struct NonblockSync {
    writing: Mutex<bool>,
    cv: Condvar,
}

impl NonblockSync {
    fn new() -> Self {
        Self {
            writing: Mutex::new(false),
            cv: Condvar::new(),
        }
    }
}

struct NonblockingWriteGuard<'a> {
    writer: &'a UnixStream,
    sync: &'a NonblockSync,
}

impl<'a> NonblockingWriteGuard<'a> {
    fn enter(writer: &'a UnixStream, sync: &'a NonblockSync) -> io::Result<Self> {
        {
            let mut guard = sync.writing.lock().unwrap_or_else(|p| p.into_inner());
            *guard = true;
        }
        let guard = Self { writer, sync };
        writer.set_nonblocking(true)?;
        Ok(guard)
    }

    fn write(&self, buf: &[u8]) -> io::Result<usize> {
        let mut stream = self.writer;
        stream.write(buf)
    }
}

impl Drop for NonblockingWriteGuard<'_> {
    fn drop(&mut self) {
        let _ = self.writer.set_nonblocking(false);
        let mut guard = self.sync.writing.lock().unwrap_or_else(|p| p.into_inner());
        *guard = false;
        self.sync.cv.notify_all();
    }
}

struct ClientConn {
    writer: UnixStream,
    inbound_rx: Receiver<ClientInbound>,
    inbound_peek: Option<ClientInbound>,
    reader_join: Option<JoinHandle<()>>,
    closed_flag: Arc<AtomicBool>,
    nonblock_sync: Arc<NonblockSync>,
    attached: bool,
    closing_after_flush: bool,
    control_overflowed: bool,
    cols: u16,
    rows: u16,
    last_active_seq: u64,
    encoder: DaemonFrameEncoder,
    pending_control: VecDeque<DaemonToClient>,
    in_flight_write: VecDeque<u8>,
    frame_dirty: bool,
    stalled_since: Option<Instant>,
}

impl ClientConn {
    fn spawn(stream: UnixStream, signal_tx: Sender<ServerSignal>) -> io::Result<Self> {
        let reader_stream = stream.try_clone()?;
        let (inbound_tx, inbound_rx) = mpsc::sync_channel(CLIENT_INBOUND_CAP);
        let closed_flag = Arc::new(AtomicBool::new(false));
        let nonblock_sync = Arc::new(NonblockSync::new());

        let reader_closed = Arc::clone(&closed_flag);
        let reader_sync = Arc::clone(&nonblock_sync);
        let reader_join = thread::spawn(move || {
            run_client_reader(
                reader_stream,
                inbound_tx,
                signal_tx,
                reader_closed,
                reader_sync,
            );
        });

        Ok(Self {
            writer: stream,
            inbound_rx,
            inbound_peek: None,
            reader_join: Some(reader_join),
            closed_flag,
            nonblock_sync,
            attached: false,
            closing_after_flush: false,
            control_overflowed: false,
            cols: 80,
            rows: 24,
            last_active_seq: 0,
            encoder: DaemonFrameEncoder::new(),
            pending_control: VecDeque::new(),
            in_flight_write: VecDeque::new(),
            frame_dirty: false,
            stalled_since: None,
        })
    }

    fn rect(&self) -> LayoutRect {
        LayoutRect {
            x: 0,
            y: 0,
            width: self.cols,
            height: self.rows,
        }
    }

    fn try_next_inbound(&mut self) -> Option<ClientInbound> {
        if let Some(peeked) = self.inbound_peek.take() {
            return Some(peeked);
        }
        match self.inbound_rx.try_recv() {
            Ok(item) => Some(item),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(ClientInbound::Disconnected),
        }
    }

    fn has_queued_inbound(&mut self) -> bool {
        if self.inbound_peek.is_some() {
            return true;
        }
        match self.inbound_rx.try_recv() {
            Ok(item) => {
                self.inbound_peek = Some(item);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.inbound_peek = Some(ClientInbound::Disconnected);
                true
            }
        }
    }

    fn has_pending_outbound(&self) -> bool {
        if self.control_overflowed {
            return false;
        }
        !self.in_flight_write.is_empty()
            || !self.pending_control.is_empty()
            || (self.attached && !self.closing_after_flush && self.frame_dirty)
    }

    fn queue_control(&mut self, msg: DaemonToClient) {
        if self.control_overflowed {
            return;
        }
        if matches!(msg, DaemonToClient::ClipboardOsc52(_))
            && self.pending_control.len() >= MAX_PENDING_CONTROL_ITEMS
            && let Some(pos) = self
                .pending_control
                .iter()
                .position(|m| matches!(m, DaemonToClient::ClipboardOsc52(_)))
        {
            self.pending_control.remove(pos);
        }
        if self.pending_control.len() >= MAX_PENDING_CONTROL_ITEMS {
            let is_terminal_close_msg = matches!(
                msg,
                DaemonToClient::Detached { .. }
                    | DaemonToClient::SessionEnded
                    | DaemonToClient::AttachRejected { .. }
                    | DaemonToClient::KillServerAck { ok: true, .. }
            );
            if is_terminal_close_msg {
                self.pending_control.pop_front();
            } else {
                self.control_overflowed = true;
                self.attached = false;
                self.frame_dirty = false;
                self.closing_after_flush = true;
                self.pending_control.clear();
                self.in_flight_write.clear();
                return;
            }
        }
        self.pending_control.push_back(msg);
    }

    fn flush_outbound<F>(&mut self, write_stall_timeout: Duration, mut get_frame: F) -> bool
    where
        F: FnMut() -> UiFrame,
    {
        if self.control_overflowed {
            self.stalled_since = None;
            return false;
        }
        if !self.has_pending_outbound() {
            self.stalled_since = None;
            return !self.closing_after_flush;
        }

        loop {
            if !self.in_flight_write.is_empty() {
                let Ok(nb_guard) = NonblockingWriteGuard::enter(&self.writer, &self.nonblock_sync)
                else {
                    return false;
                };
                while !self.in_flight_write.is_empty() {
                    let (head, tail) = self.in_flight_write.as_slices();
                    let slice = if !head.is_empty() { head } else { tail };
                    match nb_guard.write(slice) {
                        Ok(0) => return false,
                        Ok(n) => {
                            self.in_flight_write.drain(..n);
                            self.stalled_since = None;
                        }
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            let now = Instant::now();
                            let since = *self.stalled_since.get_or_insert(now);
                            return now.saturating_duration_since(since) < write_stall_timeout;
                        }
                        Err(_) => return false,
                    }
                }
            }

            if let Some(ctrl_msg) = self.pending_control.pop_front() {
                let Ok(bytes) = encode_ipc_frame(&ctrl_msg) else {
                    return false;
                };
                if bytes.len() > MAX_IN_FLIGHT_WRITE_BYTES {
                    return false;
                }
                self.in_flight_write.extend(bytes);
                continue;
            }

            if self.closing_after_flush {
                self.stalled_since = None;
                return false;
            }

            if self.attached && self.frame_dirty {
                let frame = get_frame();
                let delta = self.encoder.encode_delta(frame);
                self.frame_dirty = false;
                let msg = DaemonToClient::Frame(Box::new(delta));
                let Ok(bytes) = encode_ipc_frame(&msg) else {
                    return false;
                };
                if bytes.len() > MAX_IN_FLIGHT_WRITE_BYTES {
                    return false;
                }
                self.in_flight_write.extend(bytes);
                continue;
            }

            self.stalled_since = None;
            return true;
        }
    }

    fn shutdown_and_join(mut self) {
        self.closed_flag.store(true, Ordering::Release);
        let _ = self.writer.shutdown(Shutdown::Both);
        self.nonblock_sync.cv.notify_all();
        drop(self.inbound_rx);
        if let Some(jh) = self.reader_join.take() {
            let _ = jh.join();
        }
    }
}

fn run_client_reader(
    mut reader: UnixStream,
    inbound_tx: SyncSender<ClientInbound>,
    signal_tx: Sender<ServerSignal>,
    closed_flag: Arc<AtomicBool>,
    nonblock_sync: Arc<NonblockSync>,
) {
    let mut rbuf = IpcReadBuffer::new();
    let mut chunk = [0u8; 8192];

    loop {
        if closed_flag.load(Ordering::Acquire) {
            break;
        }
        match reader.read(&mut chunk) {
            Ok(0) => {
                let _ = inbound_tx.send(ClientInbound::Disconnected);
                let _ = signal_tx.send(ServerSignal::Wake);
                break;
            }
            Ok(n) => {
                if rbuf.push_bytes(&chunk[..n]).is_err() {
                    let _ = inbound_tx.send(ClientInbound::Disconnected);
                    let _ = signal_tx.send(ServerSignal::Wake);
                    break;
                }
                let mut sent_any = false;
                loop {
                    match rbuf.next_frame::<ClientToDaemon>() {
                        Ok(Some(msg)) => match inbound_tx.try_send(ClientInbound::Message(msg)) {
                            Ok(()) => {
                                sent_any = true;
                            }
                            Err(mpsc::TrySendError::Full(item)) => {
                                if sent_any {
                                    let _ = signal_tx.send(ServerSignal::Wake);
                                    sent_any = false;
                                }
                                if inbound_tx.send(item).is_err() {
                                    return;
                                }
                                let _ = signal_tx.send(ServerSignal::Wake);
                            }
                            Err(mpsc::TrySendError::Disconnected(_)) => return,
                        },
                        Ok(None) => break,
                        Err(_) => {
                            if sent_any {
                                let _ = signal_tx.send(ServerSignal::Wake);
                            }
                            let _ = inbound_tx.send(ClientInbound::Disconnected);
                            let _ = signal_tx.send(ServerSignal::Wake);
                            return;
                        }
                    }
                }
                if sent_any {
                    let _ = signal_tx.send(ServerSignal::Wake);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let mut guard = nonblock_sync
                    .writing
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                while *guard && !closed_flag.load(Ordering::Acquire) {
                    guard = nonblock_sync
                        .cv
                        .wait(guard)
                        .unwrap_or_else(|p| p.into_inner());
                }
            }
            Err(_) => {
                let _ = inbound_tx.send(ClientInbound::Disconnected);
                let _ = signal_tx.send(ServerSignal::Wake);
                break;
            }
        }
    }
}

#[derive(Debug)]
pub enum DaemonBindOutcome {
    Bound(DaemonServer),
    AlreadyRunning,
}

pub struct DaemonServer {
    inner: Box<DaemonServerInner>,
}

struct DaemonServerInner {
    socket_path: PathBuf,
    bound_socket_identity: (u64, u64),
    listener: UnixListener,
    hub: WorkspaceHub,
    write_stall_timeout: Duration,
    signal_tx: Sender<ServerSignal>,
    signal_rx: Receiver<ServerSignal>,
    shutdown_requested: Arc<AtomicBool>,
    clients: BTreeMap<ClientId, ClientConn>,
    next_client_id: ClientId,
    daemon_instance_id: String,
    active_seq_counter: u64,
    active_sizing_client: Option<ClientId>,
    last_viewport_rect: LayoutRect,
    drag_state: MouseDragState,
    lock_guard: Option<DaemonLockGuard>,
}

impl std::fmt::Debug for DaemonServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DaemonServer")
            .field("socket_path", &self.inner.socket_path)
            .field("write_stall_timeout", &self.inner.write_stall_timeout)
            .finish_non_exhaustive()
    }
}

impl DaemonServer {
    pub fn bind(socket_path: PathBuf, hub: WorkspaceHub) -> io::Result<DaemonBindOutcome> {
        Self::try_bind_with(socket_path, || Ok(hub))
    }

    pub fn try_bind_with<F>(socket_path: PathBuf, build_hub: F) -> io::Result<DaemonBindOutcome>
    where
        F: FnOnce() -> io::Result<WorkspaceHub>,
    {
        let _parent = ensure_secure_socket_parent(&socket_path)?;
        let mut acquired = DaemonLockGuard::try_acquire_for_socket(&socket_path)?;
        if acquired.is_none() {
            // Close the microsecond window in cleanup_socket_and_unlock where socket_path has
            // already been unlinked but lock_guard has not yet been dropped.
            for _ in 0..5 {
                if fs::symlink_metadata(&socket_path).is_ok() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
                acquired = DaemonLockGuard::try_acquire_for_socket(&socket_path)?;
                if acquired.is_some() {
                    break;
                }
            }
        }
        let Some(lock_guard) = acquired else {
            return Ok(DaemonBindOutcome::AlreadyRunning);
        };

        let expected_uid = try_current_effective_uid()?;
        match fs::symlink_metadata(&socket_path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "refusing to unlink symlink at socket path '{}'",
                            socket_path.display()
                        ),
                    ));
                }
                if meta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("socket path '{}' is a directory", socket_path.display()),
                    ));
                }
                if meta.uid() != expected_uid {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "existing path '{}' is owned by uid {} (expected {expected_uid})",
                            socket_path.display(),
                            meta.uid()
                        ),
                    ));
                }
                if !meta.file_type().is_socket() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "refusing to overwrite existing non-socket file '{}'",
                            socket_path.display()
                        ),
                    ));
                }
                if meta.file_type().is_socket() && UnixStream::connect(&socket_path).is_ok() {
                    return Ok(DaemonBindOutcome::AlreadyRunning);
                }
                fs::remove_file(&socket_path)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }

        let listener = UnixListener::bind(&socket_path)?;
        if let Err(err) = fs::set_permissions(&socket_path, Permissions::from_mode(0o600)) {
            let _ = fs::remove_file(&socket_path);
            return Err(err);
        }
        let bound_meta = match fs::symlink_metadata(&socket_path) {
            Ok(m) if !m.file_type().is_symlink() && m.file_type().is_socket() => m,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "bound socket '{}' was replaced during startup",
                        socket_path.display()
                    ),
                ));
            }
            Err(err) => {
                let _ = fs::remove_file(&socket_path);
                return Err(err);
            }
        };
        let bound_socket_identity = (bound_meta.dev(), bound_meta.ino());

        let mut hub = match build_hub() {
            Ok(h) => h,
            Err(err) => {
                let _ = fs::remove_file(&socket_path);
                return Err(err);
            }
        };
        hub.set_daemon_mode(true);
        let (signal_tx, signal_rx) = mpsc::channel();

        Ok(DaemonBindOutcome::Bound(Self {
            inner: Box::new(DaemonServerInner {
                socket_path,
                bound_socket_identity,
                daemon_instance_id: format!(
                    "{}-{}-1",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                ),
                listener,
                hub,
                write_stall_timeout: DEFAULT_WRITE_STALL_TIMEOUT,
                signal_tx,
                signal_rx,
                shutdown_requested: Arc::new(AtomicBool::new(false)),
                clients: BTreeMap::new(),
                next_client_id: 1,
                active_seq_counter: 0,
                active_sizing_client: None,
                last_viewport_rect: LayoutRect {
                    x: 0,
                    y: 0,
                    width: 80,
                    height: 24,
                },
                drag_state: MouseDragState::default(),
                lock_guard: Some(lock_guard),
            }),
        }))
    }

    pub fn socket_path(&self) -> &Path {
        &self.inner.socket_path
    }

    pub fn set_write_stall_timeout(&mut self, timeout: Duration) {
        self.inner.write_stall_timeout = timeout;
    }

    pub fn spawn_in_thread(mut self) -> DaemonServerHandle {
        let socket_path = self.inner.socket_path.clone();
        let shutdown_flag = Arc::clone(&self.inner.shutdown_requested);
        let signal_tx = self.inner.signal_tx.clone();
        let join_handle = thread::spawn(move || {
            let res = self.run();
            drop(self);
            res
        });
        DaemonServerHandle {
            socket_path,
            shutdown_flag,
            signal_tx,
            join_handle: Some(join_handle),
        }
    }

    pub fn run(&mut self) -> io::Result<()> {
        self.inner.run()
    }
}

impl DaemonServerInner {
    fn run(&mut self) -> io::Result<()> {
        if self.shutdown_requested.load(Ordering::Acquire) {
            self.cleanup_socket_and_unlock();
            return Ok(());
        }

        let accept_listener = self.listener.try_clone()?;
        accept_listener.set_nonblocking(true)?;
        let acceptor_stop = Arc::new(AtomicBool::new(false));
        let acceptor_stop_bg = Arc::clone(&acceptor_stop);
        let acceptor_tx = self.signal_tx.clone();

        let acceptor_join = thread::spawn(move || {
            loop {
                if acceptor_stop_bg.load(Ordering::Acquire) {
                    break;
                }
                match accept_listener.accept() {
                    Ok((stream, _)) => {
                        if acceptor_stop_bg.load(Ordering::Acquire) {
                            break;
                        }
                        let _ = stream.set_nonblocking(false);
                        if acceptor_tx.send(ServerSignal::Accepted(stream)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        if acceptor_stop_bg.load(Ordering::Acquire) {
                            break;
                        }
                        if e.kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        });

        let mut server_exit = false;

        while !server_exit && !self.shutdown_requested.load(Ordering::Acquire) {
            let any_queued_inbound = self.clients.values_mut().any(|c| c.has_queued_inbound());
            if !any_queued_inbound {
                match self.compute_wait_timeout() {
                    None => match self.signal_rx.recv() {
                        Ok(sig) => {
                            if self.handle_signal(sig) {
                                break;
                            }
                        }
                        Err(_) => break,
                    },
                    Some(dur) if dur.is_zero() => {}
                    Some(dur) => {
                        if let Ok(sig) = self.signal_rx.recv_timeout(dur)
                            && self.handle_signal(sig)
                        {
                            break;
                        }
                    }
                }
            }

            while let Ok(sig) = self.signal_rx.try_recv() {
                if self.handle_signal(sig) {
                    server_exit = true;
                    break;
                }
            }
            if server_exit || self.shutdown_requested.load(Ordering::Acquire) {
                break;
            }

            let client_ids: Vec<ClientId> = self.clients.keys().copied().collect();
            let mut disconnected_ids: Vec<ClientId> = Vec::new();
            let mut broadcast_dirty = false;

            for cid in client_ids {
                for _ in 0..MAX_INBOUND_BATCH_PER_CLIENT {
                    let next_item = self
                        .clients
                        .get_mut(&cid)
                        .and_then(|c| c.try_next_inbound());
                    let Some(item) = next_item else {
                        break;
                    };
                    match item {
                        ClientInbound::Disconnected => {
                            disconnected_ids.push(cid);
                            break;
                        }
                        ClientInbound::Message(msg) => {
                            let outcome = self.process_client_message(cid, msg);
                            if outcome.broadcast_dirty {
                                broadcast_dirty = true;
                            }
                            if outcome.stop_server {
                                server_exit = true;
                                break;
                            }
                            if self.clients.get(&cid).is_none_or(|c| c.closing_after_flush) {
                                break;
                            }
                        }
                    }
                }
                if server_exit {
                    break;
                }
            }

            if !disconnected_ids.is_empty() {
                let mut active_dropped = false;
                let mut any_attached_dropped = false;
                for cid in disconnected_ids {
                    if let Some(removed) = self.clients.remove(&cid) {
                        if removed.attached {
                            any_attached_dropped = true;
                        }
                        if self.active_sizing_client == Some(cid) {
                            active_dropped = true;
                        }
                        removed.shutdown_and_join();
                    }
                }
                if any_attached_dropped {
                    let _ = self.hub.save_all_layouts();
                }
                if active_dropped && self.recompute_active_sizing_client() {
                    broadcast_dirty = true;
                }
            }

            if !server_exit {
                if self.hub.needs_background_poll() {
                    if self.hub.poll_background() {
                        broadcast_dirty = true;
                    }
                } else if self.hub.active().explorer.visible
                    && self.hub.active().explorer.prompt.is_none()
                    && self
                        .hub
                        .active_mut()
                        .explorer
                        .poll_fs_changes(EXPLORER_POLL_INTERVAL)
                {
                    broadcast_dirty = true;
                }

                if broadcast_dirty {
                    self.mark_attached_clients_dirty();
                }

                self.flush_all_clients();
            }
        }

        // If shutdown was triggered externally via DaemonServerHandle::shutdown(), notify attached clients.
        if self.shutdown_requested.load(Ordering::Acquire) {
            let _ = self.hub.save_all_layouts();
            for client in self.clients.values_mut() {
                if client.attached && !client.closing_after_flush {
                    client.attached = false;
                    client.frame_dirty = false;
                    client.closing_after_flush = true;
                    client.queue_control(DaemonToClient::SessionEnded);
                }
            }
        }

        self.drain_final_control_messages();

        // Stop acceptor BEFORE unlinking socket_path. Because accept_listener is nonblocking
        // and polls acceptor_stop after at most a 5ms WouldBlock sleep, joining completes
        // promptly without risking a blocking wake-up connect() if the listen backlog is full.
        acceptor_stop.store(true, Ordering::Release);
        let _ = acceptor_join.join();

        let remaining: Vec<ClientConn> = std::mem::take(&mut self.clients).into_values().collect();
        for conn in remaining {
            conn.shutdown_and_join();
        }
        self.active_sizing_client = None;

        self.cleanup_socket_and_unlock();
        Ok(())
    }

    fn compute_wait_timeout(&self) -> Option<Duration> {
        let bg_poll = self.hub.needs_background_poll();
        let has_outbound = self.clients.values().any(|c| c.has_pending_outbound());
        let explorer_poll = !bg_poll
            && self.hub.active().explorer.visible
            && self.hub.active().explorer.prompt.is_none();

        let mut timeout = if bg_poll || has_outbound {
            Some(LIVE_POLL_INTERVAL)
        } else if explorer_poll {
            Some(
                self.hub
                    .active()
                    .explorer
                    .time_until_next_fs_poll(EXPLORER_POLL_INTERVAL),
            )
        } else {
            None
        };

        let now = Instant::now();
        for client in self.clients.values() {
            if let Some(since) = client.stalled_since {
                let elapsed = now.saturating_duration_since(since);
                let rem = self.write_stall_timeout.saturating_sub(elapsed);
                timeout = Some(timeout.map_or(rem, |cur| cur.min(rem)));
            }
        }

        timeout
    }

    fn handle_signal(&mut self, sig: ServerSignal) -> bool {
        match sig {
            ServerSignal::Accepted(stream) => {
                if let Ok(conn) = ClientConn::spawn(stream, self.signal_tx.clone()) {
                    let cid = self.next_client_id;
                    self.next_client_id = self.next_client_id.wrapping_add(1);
                    self.clients.insert(cid, conn);
                }
                false
            }
            ServerSignal::Wake => false,
            ServerSignal::Shutdown => {
                self.shutdown_requested.store(true, Ordering::Release);
                true
            }
        }
    }

    fn attached_client_count(&self) -> usize {
        self.clients
            .values()
            .filter(|c| c.attached && !c.closing_after_flush)
            .count()
    }

    fn mark_attached_clients_dirty(&mut self) {
        for client in self.clients.values_mut() {
            if client.attached && !client.closing_after_flush {
                client.frame_dirty = true;
            }
        }
    }

    fn promote_client_as_sizing_owner(&mut self, cid: ClientId) -> LayoutRect {
        self.active_seq_counter = self.active_seq_counter.wrapping_add(1);
        let seq = self.active_seq_counter;
        let Some(client) = self.clients.get_mut(&cid) else {
            return self.last_viewport_rect;
        };
        client.last_active_seq = seq;
        let rect = client.rect();
        let owner_changed = self.active_sizing_client != Some(cid);
        if owner_changed {
            self.active_sizing_client = Some(cid);
            self.drag_state = MouseDragState::default();
        }
        let rect_changed = self.last_viewport_rect != rect;
        if rect_changed {
            self.last_viewport_rect = rect;
        }
        if owner_changed || rect_changed {
            self.hub.sync_viewport_area(rect);
        }
        rect
    }

    fn recompute_active_sizing_client(&mut self) -> bool {
        let next = self
            .clients
            .iter()
            .filter(|(_, c)| c.attached && !c.closing_after_flush)
            .max_by_key(|(_, c)| c.last_active_seq)
            .map(|(cid, c)| (*cid, c.rect()));

        self.drag_state = MouseDragState::default();
        match next {
            Some((next_cid, rect)) => {
                self.active_sizing_client = Some(next_cid);
                let changed = self.last_viewport_rect != rect;
                self.last_viewport_rect = rect;
                self.hub.sync_viewport_area(rect);
                changed
            }
            None => {
                self.active_sizing_client = None;
                false
            }
        }
    }

    fn detach_client(&mut self, cid: ClientId) -> bool {
        let workspace_count = self.hub.open_workspace_count();
        let live_session_count = self.hub.live_session_count();
        if let Some(client) = self.clients.get_mut(&cid) {
            client.attached = false;
            client.frame_dirty = false;
            client.closing_after_flush = true;
            client.queue_control(DaemonToClient::Detached {
                workspace_count,
                live_session_count,
            });
        }
        if self.active_sizing_client == Some(cid) {
            self.recompute_active_sizing_client()
        } else {
            false
        }
    }

    fn initiate_session_end_for_all(&mut self) {
        let _ = self.hub.save_all_layouts();
        for client in self.clients.values_mut() {
            if client.attached && !client.closing_after_flush {
                client.attached = false;
                client.frame_dirty = false;
                client.closing_after_flush = true;
                client.queue_control(DaemonToClient::SessionEnded);
            }
        }
    }

    fn process_client_message(&mut self, cid: ClientId, msg: ClientToDaemon) -> MsgProcessOutcome {
        match msg {
            ClientToDaemon::Attach {
                protocol_version,
                binary_version,
                cols,
                rows,
                launch_cwd,
                target_workspace,
                open_files,
                open_explorer_dir,
            } => {
                let my_bin_ver = env!("CARGO_PKG_VERSION");
                if protocol_version != DAEMON_PROTOCOL_VERSION || binary_version != my_bin_ver {
                    let live_summary = self.hub.any_dirty_or_live();
                    let base = if protocol_version != DAEMON_PROTOCOL_VERSION {
                        format!(
                            "protocol version mismatch (client={protocol_version}, daemon={DAEMON_PROTOCOL_VERSION})"
                        )
                    } else {
                        format!(
                            "binary version mismatch (client=v{binary_version}, daemon=v{my_bin_ver})"
                        )
                    };
                    let reason = match &live_summary {
                        Some(detail) => format!("{base}: {detail}"),
                        None => base,
                    };
                    if let Some(client) = self.clients.get_mut(&cid) {
                        client.attached = false;
                        client.frame_dirty = false;
                        client.closing_after_flush = true;
                        client.queue_control(DaemonToClient::AttachRejected {
                            protocol_version: DAEMON_PROTOCOL_VERSION,
                            binary_version: my_bin_ver.to_string(),
                            has_live_state: live_summary.is_some(),
                            reason,
                            daemon_instance_id: Some(self.daemon_instance_id.clone()),
                        });
                    }
                    return MsgProcessOutcome::none();
                }

                if let Some(ws_target) = target_workspace {
                    self.apply_attach_target_workspace(
                        &launch_cwd,
                        &ws_target,
                        open_explorer_dir.is_some(),
                        open_files.is_empty(),
                    );
                } else {
                    self.hub.clear_daemon_bootstrap_on_bare_attach();
                }
                if !open_files.is_empty() {
                    self.apply_attach_open_files(&launch_cwd, &open_files);
                }
                if let Some(dir) = open_explorer_dir {
                    self.apply_attach_open_explorer(&launch_cwd, &dir);
                }

                let (cols, rows) = clamp_client_dims(cols, rows);
                if let Some(client) = self.clients.get_mut(&cid) {
                    client.cols = cols;
                    client.rows = rows;
                    client.attached = true;
                    client.closing_after_flush = false;
                    client.encoder.reset();
                    client.queue_control(DaemonToClient::AttachAck {
                        protocol_version: DAEMON_PROTOCOL_VERSION,
                        binary_version: my_bin_ver.to_string(),
                    });
                }
                self.promote_client_as_sizing_owner(cid);
                MsgProcessOutcome::dirty()
            }
            ClientToDaemon::InputKey(key) => {
                let is_attached = self
                    .clients
                    .get(&cid)
                    .is_some_and(|c| c.attached && !c.closing_after_flush);
                if !is_attached {
                    return MsgProcessOutcome::none();
                }
                self.promote_client_as_sizing_owner(cid);
                let prev_ws_id = self.hub.active_id().clone();
                let prev_tab = self.hub.active().active_tab_index();
                let prev_panes = self.hub.active().pane_count();

                let outcome = self.hub.handle_key(key);
                if self.hub.active_id() != &prev_ws_id
                    || self.hub.active().has_modal_prompt()
                    || self.hub.active().active_tab_index() != prev_tab
                    || self.hub.active().pane_count() != prev_panes
                    || self.hub.active().is_active_pane_zoomed()
                {
                    self.drag_state = MouseDragState::default();
                }

                if let Some(clip) = self.hub.active_mut().take_pending_clipboard_write()
                    && let Some(client) = self.clients.get_mut(&cid)
                {
                    client.queue_control(DaemonToClient::ClipboardOsc52(clip));
                }

                self.resolve_post_dispatch_outcome(cid, outcome, true)
            }
            ClientToDaemon::InputMouse(mouse) => {
                let is_attached = self
                    .clients
                    .get(&cid)
                    .is_some_and(|c| c.attached && !c.closing_after_flush);
                if !is_attached {
                    return MsgProcessOutcome::none();
                }
                let prev_rect = self.last_viewport_rect;
                let rect = self.promote_client_as_sizing_owner(cid);
                let mouse_dirty = self
                    .hub
                    .route_mouse_event(mouse, rect, &mut self.drag_state);

                if let Some(clip) = self.hub.active_mut().take_pending_clipboard_write()
                    && let Some(client) = self.clients.get_mut(&cid)
                {
                    client.queue_control(DaemonToClient::ClipboardOsc52(clip));
                }

                self.resolve_post_dispatch_outcome(
                    cid,
                    DispatchOutcome::Continue,
                    mouse_dirty || rect != prev_rect,
                )
            }
            ClientToDaemon::InputPaste(text) => {
                let is_attached = self
                    .clients
                    .get(&cid)
                    .is_some_and(|c| c.attached && !c.closing_after_flush);
                if !is_attached {
                    return MsgProcessOutcome::none();
                }
                self.promote_client_as_sizing_owner(cid);
                let prev_ws_id = self.hub.active_id().clone();
                let outcome = self.hub.dispatch(Command::PasteText(text));
                if self.hub.active_id() != &prev_ws_id || self.hub.active().has_modal_prompt() {
                    self.drag_state = MouseDragState::default();
                }

                if let Some(clip) = self.hub.active_mut().take_pending_clipboard_write()
                    && let Some(client) = self.clients.get_mut(&cid)
                {
                    client.queue_control(DaemonToClient::ClipboardOsc52(clip));
                }

                self.resolve_post_dispatch_outcome(cid, outcome, true)
            }
            ClientToDaemon::Resize { cols, rows } => {
                let (cols, rows) = clamp_client_dims(cols, rows);
                let Some(client) = self.clients.get_mut(&cid) else {
                    return MsgProcessOutcome::none();
                };
                client.cols = cols;
                client.rows = rows;
                if !client.attached || client.closing_after_flush {
                    return MsgProcessOutcome::none();
                }
                // Passive secondary clients record their new dimensions and repaint from
                // the latest frame without promoting active_sizing_client or resizing WorkspaceHub.
                if self.active_sizing_client == Some(cid) {
                    let rect = LayoutRect {
                        x: 0,
                        y: 0,
                        width: cols,
                        height: rows,
                    };
                    self.last_viewport_rect = rect;
                    self.hub.sync_viewport_area(rect);
                    MsgProcessOutcome::dirty()
                } else {
                    client.frame_dirty = true;
                    MsgProcessOutcome::none()
                }
            }
            ClientToDaemon::Detach => {
                let _ = self.hub.save_all_layouts();
                let resized = self.detach_client(cid);
                if resized {
                    MsgProcessOutcome::dirty()
                } else {
                    MsgProcessOutcome::none()
                }
            }
            ClientToDaemon::ListSessions => {
                let attached = self.attached_client_count();
                let report = self.hub.status_report(&self.socket_path, attached);
                if let Some(client) = self.clients.get_mut(&cid) {
                    client.queue_control(DaemonToClient::SessionsReport(report));
                }
                MsgProcessOutcome::none()
            }
            ClientToDaemon::KillServer {
                force,
                expected_daemon_id,
            } => {
                if let Some(expected) = expected_daemon_id.as_deref()
                    && expected != self.daemon_instance_id
                {
                    if let Some(client) = self.clients.get_mut(&cid) {
                        client.queue_control(DaemonToClient::KillServerAck {
                            ok: false,
                            message: "daemon_instance_mismatch".to_string(),
                        });
                    }
                    return MsgProcessOutcome::none();
                }
                if !force && let Some(reason) = self.hub.any_dirty_or_live() {
                    if let Some(client) = self.clients.get_mut(&cid) {
                        client.queue_control(DaemonToClient::KillServerAck {
                            ok: false,
                            message: format!(
                                "Active state running: {reason} (pass --force to terminate)"
                            ),
                        });
                    }
                    return MsgProcessOutcome::none();
                }

                if let Some(client) = self.clients.get_mut(&cid) {
                    client.queue_control(DaemonToClient::KillServerAck {
                        ok: true,
                        message: "vixd server stopped".to_string(),
                    });
                }
                self.initiate_session_end_for_all();
                if let Some(client) = self.clients.get_mut(&cid) {
                    client.closing_after_flush = true;
                }
                MsgProcessOutcome::stop()
            }
        }
    }

    fn resolve_post_dispatch_outcome(
        &mut self,
        cid: ClientId,
        outcome: DispatchOutcome,
        mut dirty: bool,
    ) -> MsgProcessOutcome {
        if let Some(req) = self.hub.take_daemon_request() {
            match req {
                HubDaemonRequest::DetachActiveClient => {
                    let resized = self.detach_client(cid);
                    return if dirty || resized {
                        MsgProcessOutcome::dirty()
                    } else {
                        MsgProcessOutcome::none()
                    };
                }
                HubDaemonRequest::KillServer { force } => {
                    if !force && let Some(reason) = self.hub.any_dirty_or_live() {
                        self.hub.active_mut().set_message(
                            MessageKind::Error,
                            format!("Active state running: {reason} (add ! to force)"),
                        );
                        return MsgProcessOutcome::dirty();
                    }
                    self.initiate_session_end_for_all();
                    return MsgProcessOutcome::stop();
                }
            }
        }

        if outcome == DispatchOutcome::Quit {
            self.initiate_session_end_for_all();
            return MsgProcessOutcome::stop();
        }

        if self.hub.active().explorer.visible && self.hub.active().explorer.prompt.is_none() {
            dirty = true;
        }

        if dirty {
            MsgProcessOutcome::dirty()
        } else {
            MsgProcessOutcome::none()
        }
    }

    fn apply_attach_target_workspace(
        &mut self,
        launch_cwd: &Path,
        target: &Path,
        has_explorer_dir: bool,
        no_open_files: bool,
    ) {
        let expanded = expand_tilde(target);
        let resolved = if expanded.is_absolute() || launch_cwd.as_os_str().is_empty() {
            expanded
        } else {
            launch_cwd.join(expanded)
        };

        if resolved.is_dir() {
            let persist_record = has_explorer_dir
                || crate::discover_git_workspace_root(&resolved).is_some()
                || (no_open_files
                    && crate::workspace_hub::canonicalize_or_self(launch_cwd)
                        != crate::workspace_hub::canonicalize_or_self(&resolved));
            if let Err(err) = self.hub.attach_workspace(&resolved, persist_record) {
                self.hub.active_mut().set_message(MessageKind::Error, err);
            }
            return;
        }

        if let Some(target_str) = target.to_str() {
            self.hub.clear_daemon_bootstrap_on_bare_attach();
            if let Err(err) = self.hub.switch_or_add(target_str) {
                self.hub.active_mut().set_message(MessageKind::Error, err);
            }
        }
    }

    fn apply_attach_open_files(&mut self, launch_cwd: &Path, open_files: &[PathBuf]) {
        let mut resolved_files = Vec::with_capacity(open_files.len());
        for raw in open_files {
            let expanded = expand_tilde(raw);
            let full = if expanded.is_absolute() || launch_cwd.as_os_str().is_empty() {
                expanded
            } else {
                launch_cwd.join(expanded)
            };
            let _ = self.hub.dispatch(Command::OpenFile {
                path: full.clone(),
                force: false,
            });
            resolved_files.push(full);
        }
        if resolved_files.len() > 1
            && let Some(first) = resolved_files.into_iter().next()
        {
            let _ = self.hub.dispatch(Command::OpenFile {
                path: first,
                force: false,
            });
        }
    }

    fn apply_attach_open_explorer(&mut self, launch_cwd: &Path, dir: &Path) {
        let expanded = expand_tilde(dir);
        let resolved = if expanded.is_absolute() || launch_cwd.as_os_str().is_empty() {
            expanded
        } else {
            launch_cwd.join(expanded)
        };
        if resolved.is_dir() {
            let canon = resolved.canonicalize().unwrap_or(resolved);
            self.hub.active_mut().open_explorer_at(canon);
        }
    }

    fn active_viewport_rect(&self) -> LayoutRect {
        if let Some(cid) = self.active_sizing_client
            && let Some(client) = self.clients.get(&cid)
        {
            return client.rect();
        }
        self.last_viewport_rect
    }

    fn flush_all_clients(&mut self) {
        let write_stall_timeout = self.write_stall_timeout;
        let active_rect = self.active_viewport_rect();
        let client_ids: Vec<ClientId> = self.clients.keys().copied().collect();
        let mut cached_frame: Option<UiFrame> = None;
        let mut to_remove: Vec<ClientId> = Vec::new();

        for cid in client_ids {
            let Some(client) = self.clients.get_mut(&cid) else {
                continue;
            };
            let hub = &mut self.hub;
            let keep = client.flush_outbound(write_stall_timeout, || {
                if let Some(existing) = &cached_frame {
                    return existing.clone();
                }
                hub.sync_viewport_area(active_rect);
                hub.active_mut().ensure_syntax_ready();
                let built = hub.build_ui_frame(active_rect);
                cached_frame = Some(built.clone());
                built
            });
            if !keep {
                to_remove.push(cid);
            }
        }

        if !to_remove.is_empty() {
            let mut active_removed = false;
            let mut attached_evicted = false;
            for cid in to_remove {
                if let Some(removed) = self.clients.remove(&cid) {
                    if removed.attached {
                        attached_evicted = true;
                    }
                    if self.active_sizing_client == Some(cid) {
                        active_removed = true;
                    }
                    removed.shutdown_and_join();
                }
            }
            if attached_evicted {
                let _ = self.hub.save_all_layouts();
            }
            if active_removed && self.recompute_active_sizing_client() {
                self.mark_attached_clients_dirty();
                self.flush_all_clients();
            }
        }
    }

    fn drain_final_control_messages(&mut self) {
        let deadline = Instant::now() + SHUTDOWN_DRAIN_BUDGET;
        loop {
            self.flush_all_clients();
            let any_pending = self
                .clients
                .values()
                .any(|c| !c.in_flight_write.is_empty() || !c.pending_control.is_empty());
            if !any_pending || Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn cleanup_socket_and_unlock(&mut self) {
        if self.lock_guard.is_some() {
            if let Ok(meta) = fs::symlink_metadata(&self.socket_path)
                && meta.file_type().is_socket()
                && !meta.file_type().is_symlink()
                && (meta.dev(), meta.ino()) == self.bound_socket_identity
            {
                let _ = fs::remove_file(&self.socket_path);
            }
            self.lock_guard.take();
        }
    }
}

impl Drop for DaemonServerInner {
    fn drop(&mut self) {
        self.cleanup_socket_and_unlock();
    }
}

#[derive(Clone, Copy)]
struct MsgProcessOutcome {
    broadcast_dirty: bool,
    stop_server: bool,
}

impl MsgProcessOutcome {
    fn none() -> Self {
        Self {
            broadcast_dirty: false,
            stop_server: false,
        }
    }

    fn dirty() -> Self {
        Self {
            broadcast_dirty: true,
            stop_server: false,
        }
    }

    fn stop() -> Self {
        Self {
            broadcast_dirty: false,
            stop_server: true,
        }
    }
}

pub struct DaemonServerHandle {
    socket_path: PathBuf,
    shutdown_flag: Arc<AtomicBool>,
    signal_tx: Sender<ServerSignal>,
    join_handle: Option<JoinHandle<io::Result<()>>>,
}

impl std::fmt::Debug for DaemonServerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DaemonServerHandle")
            .field("socket_path", &self.socket_path)
            .finish_non_exhaustive()
    }
}

impl DaemonServerHandle {
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn shutdown(&self) {
        self.shutdown_flag.store(true, Ordering::Release);
        let _ = self.signal_tx.send(ServerSignal::Shutdown);
    }

    pub fn join(mut self) -> io::Result<()> {
        let Some(jh) = self.join_handle.take() else {
            return Ok(());
        };
        jh.join()
            .map_err(|_| io::Error::other("DaemonServer thread panicked"))?
    }
}

impl Drop for DaemonServerHandle {
    fn drop(&mut self) {
        if let Some(jh) = self.join_handle.take() {
            self.shutdown();
            let _ = jh.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Instant;

    use crate::app::AppState;
    use crate::buffer::Buffer;
    use crate::config::Config;
    use crate::daemon::protocol::{
        ClientToDaemon, DAEMON_PROTOCOL_VERSION, DaemonToClient, read_ipc_message,
        verify_secure_socket_for_connect, write_ipc_message,
    };
    use crate::key::{KeyCode, KeyEvent};
    use crate::layout_tree::{LayoutRect, SplitAxis};
    use crate::osc::{AgentState, Osc7501Status, encode_osc7501};
    use crate::terminal_buf::{BufferKind, TerminalSession};
    use crate::ui_frame::{
        ClientFrameCache, PaneContentFrame, UiFrame, UiFrameDelta, WorkspaceBodyFrame,
    };
    use crate::workspace_hub::WorkspaceHub;

    static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let base = if Path::new("/tmp").is_dir() {
                PathBuf::from("/tmp")
            } else {
                std::env::temp_dir()
            };
            let path = base.join(format!("vxd_{tag}_{}_{seq}", std::process::id()));
            fs::create_dir_all(&path).expect("create short isolated temp dir");
            fs::set_permissions(&path, Permissions::from_mode(0o700))
                .expect("set 0700 on isolated temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn make_hub_in(root: &Path, text: &str) -> WorkspaceHub {
        let ws_dir = root.join("ws");
        fs::create_dir_all(&ws_dir).expect("create workspace dir");
        let cfg = Config {
            clipboard: "unnamedplus".to_string(),
            ..Config::default()
        };
        let file_path = ws_dir.join("main.rs");
        fs::write(&file_path, text).expect("write test file");
        let (buf, _) = Buffer::open_or_new(&file_path).expect("open test file");
        let state = AppState::new_in(ws_dir, vec![buf], &cfg);
        WorkspaceHub::from_single(state)
    }

    fn attach_client(
        sock_path: &Path,
        cols: u16,
        rows: u16,
        launch_cwd: &Path,
        target_workspace: Option<PathBuf>,
    ) -> (UnixStream, UiFrameDelta) {
        let mut stream = UnixStream::connect(sock_path).expect("connect to vixd");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("set read timeout");
        write_ipc_message(
            &mut stream,
            &ClientToDaemon::Attach {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: env!("CARGO_PKG_VERSION").to_string(),
                cols,
                rows,
                launch_cwd: launch_cwd.to_path_buf(),
                target_workspace,
                open_files: Vec::new(),
                open_explorer_dir: None,
            },
        )
        .expect("send Attach");

        let ack = read_ipc_message::<_, DaemonToClient>(&mut stream)
            .expect("read AttachAck")
            .expect("non-EOF AttachAck");
        assert_eq!(
            ack,
            DaemonToClient::AttachAck {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: env!("CARGO_PKG_VERSION").to_string(),
            }
        );

        let first_msg = read_ipc_message::<_, DaemonToClient>(&mut stream)
            .expect("read initial Frame")
            .expect("non-EOF initial Frame");
        let DaemonToClient::Frame(delta) = first_msg else {
            panic!("expected initial Frame after AttachAck, got {first_msg:?}");
        };
        (stream, *delta)
    }

    fn read_next_frame(stream: &mut UnixStream, cache: &mut ClientFrameCache) -> UiFrame {
        loop {
            let msg = read_ipc_message::<_, DaemonToClient>(stream)
                .expect("read daemon message")
                .expect("expected Frame before EOF");
            if let DaemonToClient::Frame(delta) = msg {
                return cache
                    .apply_delta(*delta)
                    .expect("apply_delta cleanly")
                    .clone();
            }
        }
    }

    fn extract_terminal_dims(frame: &UiFrame) -> (usize, usize) {
        let WorkspaceBodyFrame::Panes { panes, .. } = &frame.body else {
            panic!("expected WorkspaceBodyFrame::Panes");
        };
        for pane in panes {
            if let PaneContentFrame::Terminal(term) = &pane.content {
                return (term.snapshot.cols, term.snapshot.rows);
            }
        }
        panic!("expected a Terminal pane in UiFrame");
    }

    #[test]
    fn concurrent_bind_respects_lockfile_without_unlinking_live_socket_and_stale_socket_is_recovered()
     {
        let tmp = TempDirGuard::new("b1");
        let sock_dir = tmp.path().join("run");
        let sock_path = sock_dir.join("vixd.sock");

        let hub1 = make_hub_in(tmp.path(), "fn alpha() {}\n");
        let server1 = match DaemonServer::bind(sock_path.clone(), hub1).expect("bind server1") {
            DaemonBindOutcome::Bound(srv) => srv,
            DaemonBindOutcome::AlreadyRunning => panic!("expected server1 to bind"),
        };
        assert_eq!(server1.socket_path(), sock_path.as_path());

        let dir_meta = fs::symlink_metadata(&sock_dir).expect("sock_dir metadata");
        assert_eq!(dir_meta.mode() & 0o777, 0o700);
        let sock_meta = fs::symlink_metadata(&sock_path).expect("sock_path metadata");
        assert!(sock_meta.file_type().is_socket());
        assert_eq!(sock_meta.mode() & 0o777, 0o600);
        verify_secure_socket_for_connect(&sock_path).expect("secure socket verified");

        let handle1 = server1.spawn_in_thread();
        assert_eq!(handle1.socket_path(), sock_path.as_path());

        // Second bind at the same path must see vixd.lock and return AlreadyRunning
        // WITHOUT unlinking server1's live vixd.sock!
        let hub2 = make_hub_in(tmp.path(), "fn beta() {}\n");
        let outcome2 = DaemonServer::bind(sock_path.clone(), hub2).expect("bind server2");
        assert!(
            matches!(outcome2, DaemonBindOutcome::AlreadyRunning),
            "expected AlreadyRunning while server1 holds vixd.lock"
        );

        let mut probe = UnixStream::connect(&sock_path).expect("server1 socket still live");
        probe
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_ipc_message(&mut probe, &ClientToDaemon::ListSessions).expect("send ListSessions");
        let resp = read_ipc_message::<_, DaemonToClient>(&mut probe)
            .expect("read SessionsReport")
            .expect("non-EOF SessionsReport");
        match resp {
            DaemonToClient::SessionsReport(rep) => {
                assert_eq!(rep.socket_path, sock_path);
                assert_eq!(rep.attached_clients, 0);
            }
            other => panic!("expected SessionsReport, got {other:?}"),
        }
        drop(probe);

        handle1.shutdown();
        handle1.join().expect("server1 clean exit");
        assert!(!sock_path.exists(), "shutdown should unlink vixd.sock");

        // Refuses symlink or directory at socket_path before unlinking.
        let target_dummy = tmp.path().join("do_not_unlink.txt");
        fs::write(&target_dummy, b"protected").unwrap();
        std::os::unix::fs::symlink(&target_dummy, &sock_path).unwrap();
        let sym_err = DaemonServer::bind(sock_path.clone(), make_hub_in(tmp.path(), ""))
            .expect_err("must refuse symlink at socket_path");
        assert_eq!(sym_err.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            target_dummy.exists(),
            "symlink target must remain untouched"
        );
        fs::remove_file(&sock_path).unwrap();

        fs::create_dir(&sock_path).unwrap();
        let dir_err = DaemonServer::bind(sock_path.clone(), make_hub_in(tmp.path(), ""))
            .expect_err("must refuse directory at socket_path");
        assert_eq!(dir_err.kind(), io::ErrorKind::InvalidInput);
        fs::remove_dir(&sock_path).unwrap();

        // Leave a stale dummy file at vixd.sock with vixd.lock unlocked -> fails without deleting.
        fs::write(&sock_path, b"stale leftover").expect("write stale dummy file");
        let hub3 = make_hub_in(tmp.path(), "fn gamma() {}\n");
        let err =
            DaemonServer::bind(sock_path.clone(), hub3).expect_err("should refuse regular file");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(fs::read(&sock_path).unwrap(), b"stale leftover");

        // Now remove the file, create a genuine stale socket, and verify recovery.
        fs::remove_file(&sock_path).unwrap();
        drop(UnixListener::bind(&sock_path).unwrap());
        let hub3 = make_hub_in(tmp.path(), "fn gamma() {}\n");
        let server3 = match DaemonServer::bind(sock_path.clone(), hub3).expect("bind server3") {
            DaemonBindOutcome::Bound(srv) => srv,
            DaemonBindOutcome::AlreadyRunning => panic!("expected server3 to recover stale socket"),
        };
        let rebound_meta = fs::symlink_metadata(&sock_path).expect("rebound metadata");
        assert!(rebound_meta.file_type().is_socket());
        assert_eq!(rebound_meta.mode() & 0o777, 0o600);

        let handle3 = server3.spawn_in_thread();
        let mut probe3 = UnixStream::connect(&sock_path).expect("connect server3");
        probe3
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_ipc_message(&mut probe3, &ClientToDaemon::ListSessions).expect("send ListSessions");
        assert!(matches!(
            read_ipc_message::<_, DaemonToClient>(&mut probe3).unwrap(),
            Some(DaemonToClient::SessionsReport(_))
        ));
        drop(probe3);

        handle3.shutdown();
        handle3.join().expect("server3 clean exit");
    }

    #[test]
    fn multi_client_active_input_sizing_and_passive_resize_isolation() {
        let tmp = TempDirGuard::new("sz");
        let sock_path = tmp.path().join("run").join("vixd.sock");

        let mut hub = make_hub_in(tmp.path(), "abcdefghij\n");
        let term = TerminalSession::new_headless(40, 10, "/bin/sh", BufferKind::Terminal);
        hub.active_mut()
            .attach_terminal_session(term, Some(SplitAxis::Vertical));
        let first_pane = hub.active().layout.pane_ids()[0];
        hub.active_mut().focus_pane(first_pane);

        let server = match DaemonServer::bind(sock_path.clone(), hub).expect("bind") {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        let handle = server.spawn_in_thread();

        // 1. Client A attaches at 120x40 -> active sizing owner (hub viewport is 120x40).
        let mut cache_a = ClientFrameCache::new();
        let (mut stream_a, delta_a0) = attach_client(&sock_path, 120, 40, tmp.path(), None);
        let frame_a0 = cache_a.apply_delta(delta_a0).unwrap().clone();
        assert_eq!(
            frame_a0.terminal_area,
            LayoutRect {
                x: 0,
                y: 0,
                width: 120,
                height: 40
            }
        );
        let dims_120x40 = extract_terminal_dims(&frame_a0);
        assert!(dims_120x40.0 >= 55 && dims_120x40.1 >= 35);

        // 2. Client B attaches at 80x24 -> Attach promotes Client B (80x24), both clients receive frames.
        let mut cache_b = ClientFrameCache::new();
        let (mut stream_b, delta_b0) = attach_client(&sock_path, 80, 24, tmp.path(), None);
        let frame_b0 = cache_b.apply_delta(delta_b0).unwrap().clone();
        let frame_a1 = read_next_frame(&mut stream_a, &mut cache_a);
        assert_eq!(frame_b0.terminal_area.width, 80);
        assert_eq!(frame_b0.terminal_area.height, 24);
        assert_eq!(frame_a1.terminal_area, frame_b0.terminal_area);
        let dims_80x24 = extract_terminal_dims(&frame_b0);
        assert!(dims_80x24.0 < dims_120x40.0 && dims_80x24.1 < dims_120x40.1);

        // 3. Client A sends InputKey ('l') -> Client A reclaims active sizing (120x40).
        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char('l'))),
        )
        .expect("send 'l' from Client A");
        let frame_a2 = read_next_frame(&mut stream_a, &mut cache_a);
        let frame_b1 = read_next_frame(&mut stream_b, &mut cache_b);
        assert_eq!(frame_a2.terminal_area.width, 120);
        assert_eq!(frame_a2.terminal_area.height, 40);
        assert_eq!(extract_terminal_dims(&frame_a2), dims_120x40);
        assert_eq!(frame_b1.terminal_area, frame_a2.terminal_area);

        // Verify yank forwards ClipboardOsc52 to the active input client (Client A).
        for ch in ['y', 'y'] {
            write_ipc_message(
                &mut stream_a,
                &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char(ch))),
            )
            .unwrap();
        }
        let mut saw_clipboard = false;
        for _ in 0..8 {
            match read_ipc_message::<_, DaemonToClient>(&mut stream_a)
                .unwrap()
                .unwrap()
            {
                DaemonToClient::ClipboardOsc52(clip) => {
                    assert_eq!(clip, "abcdefghij");
                    saw_clipboard = true;
                    break;
                }
                DaemonToClient::Frame(d) => {
                    cache_a.apply_delta(*d).unwrap();
                }
                other => panic!("unexpected message on Client A: {other:?}"),
            }
        }
        assert!(
            saw_clipboard,
            "active input client must receive ClipboardOsc52"
        );

        // 4. Client B sends passive Resize { cols: 60, rows: 20 } followed by ListSessions
        // (same-socket FIFO barrier proving Resize was processed before Client A inspects hub!).
        write_ipc_message(
            &mut stream_b,
            &ClientToDaemon::Resize { cols: 60, rows: 20 },
        )
        .expect("send passive Resize from Client B");
        write_ipc_message(&mut stream_b, &ClientToDaemon::ListSessions)
            .expect("barrier ListSessions on Client B");
        loop {
            match read_ipc_message::<_, DaemonToClient>(&mut stream_b)
                .unwrap()
                .unwrap()
            {
                DaemonToClient::SessionsReport(rep) => {
                    assert_eq!(rep.attached_clients, 2);
                    break;
                }
                DaemonToClient::Frame(d) => {
                    cache_b.apply_delta(*d).unwrap();
                }
                other => panic!("unexpected message on Client B: {other:?}"),
            }
        }

        // Sync Client A's stream via ListSessions barrier, then send 'l' on Client A to verify
        // WorkspaceHub's live viewport stayed 120x40 (no passive Resize ping-pong!).
        write_ipc_message(&mut stream_a, &ClientToDaemon::ListSessions).unwrap();
        loop {
            match read_ipc_message::<_, DaemonToClient>(&mut stream_a)
                .unwrap()
                .unwrap()
            {
                DaemonToClient::SessionsReport(_) => break,
                DaemonToClient::Frame(d) => {
                    cache_a.apply_delta(*d).unwrap();
                }
                other => panic!("unexpected message on Client A: {other:?}"),
            }
        }
        let cursor_before_l = cache_a.current().unwrap().cursor;

        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char('l'))),
        )
        .expect("send 'l' from Client A after passive resize");
        let frame_a3 = read_next_frame(&mut stream_a, &mut cache_a);
        assert_ne!(frame_a3.cursor, cursor_before_l);
        assert_eq!(
            (frame_a3.terminal_area.width, frame_a3.terminal_area.height),
            (120, 40),
            "passive Resize from Client B must NOT shrink WorkspaceHub"
        );
        assert_eq!(extract_terminal_dims(&frame_a3), dims_120x40);

        // Drain Client B up to frame_a3.
        loop {
            let fb = read_next_frame(&mut stream_b, &mut cache_b);
            if fb.cursor == frame_a3.cursor {
                assert_eq!((fb.terminal_area.width, fb.terminal_area.height), (120, 40));
                break;
            }
        }

        // 5. Client B sends InputKey ('h') -> Client B promotes and WorkspaceHub resizes to 60x20!
        write_ipc_message(
            &mut stream_b,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char('h'))),
        )
        .expect("send 'h' from Client B");
        let frame_b_promoted = read_next_frame(&mut stream_b, &mut cache_b);
        assert_eq!(
            (
                frame_b_promoted.terminal_area.width,
                frame_b_promoted.terminal_area.height
            ),
            (60, 20)
        );
        let dims_60x20 = extract_terminal_dims(&frame_b_promoted);
        assert!(dims_60x20.0 < dims_80x24.0 && dims_60x20.1 < dims_80x24.1);

        drop(stream_a);
        drop(stream_b);
        handle.shutdown();
        handle.join().expect("clean shutdown");
    }

    #[test]
    fn nonblocking_backpressure_coalesces_frames_without_blocking_healthy_peer_or_desyncing_cache_and_evicts_stalled_client()
     {
        // Phase 1: Slow Client never reads during 200 heavy updates -> Healthy Client completes
        // in <200ms, and when Slow Client drains before write_stall_timeout, its ClientFrameCache
        // reconstructs the exact latest UiFrame with zero Unchanged rev mismatch.
        let tmp1 = TempDirGuard::new("bp1");
        let sock1 = tmp1.path().join("run").join("vixd.sock");

        let initial_text =
            "pub fn keep_unchanged_pane(x: u64) -> u64 {\n    x.wrapping_add(42)\n}\n";
        let build_rainbow_terminal = || {
            let mut session =
                TerminalSession::new_headless(60, 36, "/bin/sh", BufferKind::Terminal);
            session.feed_bytes(b"MARKER_TOP_000\r\n");
            for row in 1..220 {
                let mut line = format!("r{row:03} ");
                for col in 0..24 {
                    let color = 31 + ((row + col) % 6);
                    line.push_str(&format!(
                        "\x1b[{color}m{}",
                        (b'A' + (col % 26) as u8) as char
                    ));
                }
                line.push_str("\x1b[0m\r\n");
                session.feed_bytes(line.as_bytes());
            }
            session
        };

        let mut hub1 = make_hub_in(tmp1.path(), initial_text);
        hub1.active_mut()
            .attach_terminal_session(build_rainbow_terminal(), Some(SplitAxis::Vertical));
        hub1.dispatch(crate::command::Command::ExitTerminalMode);

        let mut server1 = match DaemonServer::bind(sock1.clone(), hub1).expect("bind bp1") {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        server1.set_write_stall_timeout(Duration::from_secs(5));
        let handle1 = server1.spawn_in_thread();

        let mut slow_cache = ClientFrameCache::new();
        let (mut slow_stream, slow_init_delta) = attach_client(&sock1, 120, 40, tmp1.path(), None);
        slow_cache
            .apply_delta(slow_init_delta)
            .expect("slow initial cache");

        let (healthy_stream, healthy_init_delta) =
            attach_client(&sock1, 120, 40, tmp1.path(), None);
        let mut healthy_writer = healthy_stream.try_clone().expect("clone healthy stream");
        let (warmup_ack_tx, warmup_ack_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel::<(UiFrame, usize)>();
        let reader_join = thread::spawn(move || {
            let mut reader = healthy_stream;
            let mut cache = ClientFrameCache::new();
            let mut healthy_frames = 0usize;
            cache
                .apply_delta(healthy_init_delta)
                .expect("healthy initial cache");
            while let Some(msg) =
                read_ipc_message::<_, DaemonToClient>(&mut reader).expect("healthy read")
            {
                if let DaemonToClient::Frame(delta) = msg {
                    healthy_frames += 1;
                    if healthy_frames <= 20 {
                        let _ = warmup_ack_tx.send(());
                    }
                    let frame = cache
                        .apply_delta(*delta)
                        .expect("healthy apply_delta")
                        .clone();
                    if let WorkspaceBodyFrame::Panes { panes, .. } = &frame.body {
                        let saw_top = panes.iter().any(|p| match &p.content {
                            PaneContentFrame::Terminal(term) => {
                                term.snapshot.cells.iter().any(|row| {
                                    let text: String = row.iter().map(|c| c.ch).collect();
                                    text.contains("MARKER_TOP_000")
                                })
                            }
                            PaneContentFrame::Editor(_) => false,
                        });
                        if saw_top {
                            let _ = done_tx.send((frame, healthy_frames));
                            break;
                        }
                    }
                }
            }
        });

        let key_k = encode_ipc_frame(&ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char(
            'k',
        ))))
        .unwrap();

        // Step A: Causally send 20 distinct 1-row 'k' steps (waiting for Healthy Client's frame
        // after each step so zero steps coalesce/cancel), guaranteeing ~900 KB (> SO_SNDBUF) is
        // pushed toward Slow Client so Slow Client is 100% in WouldBlock before t0!
        for _ in 0..20 {
            healthy_writer.write_all(&key_k).unwrap();
            healthy_writer.flush().unwrap();
            warmup_ack_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("warmup frame ack");
        }

        // Step B: With Slow Client already in WouldBlock, dispatch 200 terminal updates and verify
        // Healthy Client receives the final state in <200ms without blocking!
        let t0 = Instant::now();
        let mut burst_200 = Vec::with_capacity(key_k.len() * 200);
        for _ in 0..200 {
            burst_200.extend_from_slice(&key_k);
        }
        healthy_writer.write_all(&burst_200).unwrap();
        healthy_writer.flush().unwrap();

        let (healthy_final, healthy_frames_received) = done_rx
            .recv_timeout(Duration::from_millis(200))
            .expect(
                "Healthy Client must receive all 200+ updates in <200ms despite Slow Client WouldBlock",
            );
        let elapsed = t0.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "Healthy Client took {elapsed:?} (>= 200ms)"
        );
        reader_join.join().expect("healthy reader thread join");

        let mut slow_frames_received = 0usize;
        let slow_final = loop {
            let msg = read_ipc_message::<_, DaemonToClient>(&mut slow_stream)
                .expect("slow drain read")
                .expect("slow stream still connected before stall timeout");
            if let DaemonToClient::Frame(delta) = msg {
                slow_frames_received += 1;
                let frame = slow_cache
                    .apply_delta(*delta)
                    .expect("zero Unchanged rev mismatch on Slow Client catch-up")
                    .clone();
                if frame == healthy_final {
                    break frame;
                }
            }
        };
        assert_eq!(slow_final, healthy_final);
        assert!(
            slow_frames_received < healthy_frames_received,
            "expected WouldBlock coalescing on Slow Client: slow={slow_frames_received}, healthy={healthy_frames_received}"
        );

        drop(slow_stream);
        drop(healthy_writer);
        handle1.shutdown();
        handle1.join().expect("bp1 clean shutdown");

        // Phase 2: Slow Client stays unread past a 120ms write_stall_timeout -> DaemonServer
        // evicts Slow Client cleanly while Healthy Client stays connected!
        let tmp2 = TempDirGuard::new("bp2");
        let sock2 = tmp2.path().join("run").join("vixd.sock");
        let mut hub2 = make_hub_in(tmp2.path(), initial_text);
        hub2.active_mut()
            .attach_terminal_session(build_rainbow_terminal(), Some(SplitAxis::Vertical));
        hub2.dispatch(crate::command::Command::ExitTerminalMode);
        let mut server2 = match DaemonServer::bind(sock2.clone(), hub2).expect("bind bp2") {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        server2.set_write_stall_timeout(Duration::from_millis(120));
        let handle2 = server2.spawn_in_thread();

        let (mut stalled_stream, _stalled_init) = attach_client(&sock2, 120, 40, tmp2.path(), None);
        let mut healthy_cache2 = ClientFrameCache::new();
        let (mut healthy_stream2, healthy_init2) =
            attach_client(&sock2, 120, 40, tmp2.path(), None);
        healthy_cache2.apply_delta(healthy_init2).unwrap();

        // Causally send 20 distinct 1-row 'k' steps (reading Healthy Client's frame after each
        // step so zero steps coalesce/cancel), guaranteeing ~900 KB (> SO_SNDBUF) hits WouldBlock
        // on stalled_stream before waiting past the 120ms write_stall_timeout!
        for _ in 0..20 {
            healthy_stream2.write_all(&key_k).unwrap();
            healthy_stream2.flush().unwrap();
            let _ = read_next_frame(&mut healthy_stream2, &mut healthy_cache2);
        }

        // Wait past the 120ms write_stall_timeout so DaemonServer evicts stalled_stream.
        thread::sleep(Duration::from_millis(200));

        stalled_stream
            .set_read_timeout(Some(Duration::from_millis(250)))
            .unwrap();
        let mut evicted_eof = false;
        for _ in 0..512 {
            match read_ipc_message::<_, DaemonToClient>(&mut stalled_stream) {
                Ok(None) => {
                    evicted_eof = true;
                    break;
                }
                Err(e)
                    if e.kind() != io::ErrorKind::WouldBlock
                        && e.kind() != io::ErrorKind::TimedOut =>
                {
                    evicted_eof = true;
                    break;
                }
                Err(e) => panic!("stalled_stream was NOT evicted (timed out reading): {e}"),
                Ok(Some(_)) => continue,
            }
        }
        assert!(
            evicted_eof,
            "stalled client must be evicted past 120ms timeout"
        );

        let mut ls_probe = UnixStream::connect(&sock2).unwrap();
        ls_probe
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_ipc_message(&mut ls_probe, &ClientToDaemon::ListSessions).unwrap();
        match read_ipc_message::<_, DaemonToClient>(&mut ls_probe).unwrap() {
            Some(DaemonToClient::SessionsReport(rep)) => {
                assert_eq!(rep.attached_clients, 1);
            }
            other => panic!("expected SessionsReport with 1 healthy client, got {other:?}"),
        }
        drop(ls_probe);

        healthy_stream2
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_ipc_message(
            &mut healthy_stream2,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char('j'))),
        )
        .unwrap();
        let post_evict_frame = read_next_frame(&mut healthy_stream2, &mut healthy_cache2);
        assert_eq!(post_evict_frame.mode, crate::key::Mode::Normal);

        drop(healthy_stream2);
        handle2.shutdown();
        handle2.join().expect("bp2 clean shutdown");
    }

    #[test]
    fn detach_eof_version_mismatch_list_sessions_and_kill_server_lifecycle() {
        let tmp = TempDirGuard::new("lc");
        let sock_path = tmp.path().join("run").join("vixd.sock");

        let mut hub = make_hub_in(tmp.path(), "fn initial() {}\n");
        let mut agent_session = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        let osc_working = encode_osc7501(&Osc7501Status {
            state: Some(AgentState::Working),
            app: Some("claude".to_string()),
            title: Some("Implementing PR2".to_string()),
            ..Osc7501Status::default()
        });
        agent_session.feed_bytes(osc_working.as_bytes());
        hub.active_mut()
            .attach_terminal_session(agent_session, Some(SplitAxis::Vertical));
        let file_pane = hub.active().layout.pane_ids()[0];
        hub.active_mut().focus_pane(file_pane);

        let server = match DaemonServer::bind(sock_path.clone(), hub).expect("bind lc") {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        let handle = server.spawn_in_thread();

        // 1. Client A attaches, edits buffer (making it dirty), then drops socket abruptly (EOF / SIGHUP).
        let mut cache_a = ClientFrameCache::new();
        let (mut stream_a, init_delta_a) = attach_client(&sock_path, 100, 30, tmp.path(), None);
        cache_a.apply_delta(init_delta_a).unwrap();

        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char('i'))),
        )
        .unwrap();
        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::InputPaste("// unsaved edit\n".to_string()),
        )
        .unwrap();
        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Esc)),
        )
        .unwrap();
        loop {
            let f = read_next_frame(&mut stream_a, &mut cache_a);
            if f.mode == crate::key::Mode::Normal {
                break;
            }
        }
        drop(stream_a);

        // 2. Reattach Client B -> dirty buffer + live agent session survived EOF; now press <Space>D!
        let mut cache_b = ClientFrameCache::new();
        let (mut stream_b, init_delta_b) = attach_client(&sock_path, 100, 30, tmp.path(), None);
        let frame_b = cache_b.apply_delta(init_delta_b).unwrap().clone();
        let WorkspaceBodyFrame::Panes { panes, .. } = &frame_b.body else {
            panic!("expected Panes");
        };
        assert_eq!(
            panes.len(),
            2,
            "both file and live agent panes must survive EOF"
        );

        write_ipc_message(
            &mut stream_b,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char(' '))),
        )
        .unwrap();
        write_ipc_message(
            &mut stream_b,
            &ClientToDaemon::InputKey(KeyEvent::new(
                KeyCode::Char('D'),
                crate::key::Modifiers::SHIFT,
            )),
        )
        .unwrap();

        let mut detached_ack = None;
        for _ in 0..8 {
            match read_ipc_message::<_, DaemonToClient>(&mut stream_b).unwrap() {
                Some(DaemonToClient::Detached {
                    workspace_count,
                    live_session_count,
                }) => {
                    detached_ack = Some((workspace_count, live_session_count));
                    break;
                }
                Some(DaemonToClient::Frame(_)) => continue,
                other => panic!("unexpected message waiting for Detached: {other:?}"),
            }
        }
        assert_eq!(detached_ack, Some((1, 1)));
        drop(stream_b);

        // 3. Connecting with mismatched protocol_version: 999 receives AttachRejected { has_live_state: true, .. }.
        let mut bad_client = UnixStream::connect(&sock_path).expect("connect mismatched client");
        bad_client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_ipc_message(
            &mut bad_client,
            &ClientToDaemon::Attach {
                protocol_version: 999,
                binary_version: env!("CARGO_PKG_VERSION").to_string(),
                cols: 80,
                rows: 24,
                launch_cwd: tmp.path().to_path_buf(),
                target_workspace: None,
                open_files: Vec::new(),
                open_explorer_dir: None,
            },
        )
        .unwrap();
        let rejected = read_ipc_message::<_, DaemonToClient>(&mut bad_client)
            .expect("read AttachRejected")
            .expect("non-EOF AttachRejected");
        match rejected {
            DaemonToClient::AttachRejected {
                protocol_version,
                binary_version,
                has_live_state,
                reason,
                ..
            } => {
                assert_eq!(protocol_version, DAEMON_PROTOCOL_VERSION);
                assert_eq!(binary_version, env!("CARGO_PKG_VERSION"));
                assert!(has_live_state, "must report live/dirty state");
                assert!(!reason.is_empty());
            }
            other => panic!("expected AttachRejected, got {other:?}"),
        }
        drop(bad_client);

        // 4. ListSessions returns SessionsReport with accurate dirty/live counts.
        let mut ctl = UnixStream::connect(&sock_path).expect("connect ctl");
        ctl.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let rep = loop {
            write_ipc_message(&mut ctl, &ClientToDaemon::ListSessions).unwrap();
            match read_ipc_message::<_, DaemonToClient>(&mut ctl).unwrap() {
                Some(DaemonToClient::SessionsReport(r)) if r.attached_clients == 0 => break r,
                Some(DaemonToClient::SessionsReport(_)) => {
                    thread::sleep(Duration::from_millis(5));
                }
                other => panic!("expected SessionsReport, got {other:?}"),
            }
        };
        assert_eq!(rep.protocol_version, DAEMON_PROTOCOL_VERSION);
        assert_eq!(rep.attached_clients, 0);
        assert_eq!(rep.workspaces.len(), 1);
        let ws = &rep.workspaces[0];
        assert!(ws.is_active && ws.is_open);
        assert_eq!(ws.dirty_buffer_count, 1);
        assert_eq!(ws.live_agent_count, 1);
        assert_eq!(ws.live_terminal_count, 0);

        // 5. Attach Client C with target_workspace + open_files, verify workspace switch + file open,
        // and verify KillServer { force: true } broadcasts SessionEnded.
        let ws2_dir = tmp.path().join("ws_two");
        fs::create_dir_all(&ws2_dir).unwrap();
        fs::write(ws2_dir.join("lib.rs"), "pub fn two() {}\n").unwrap();

        let mut stream_c = UnixStream::connect(&sock_path).expect("connect Client C");
        stream_c
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_ipc_message(
            &mut stream_c,
            &ClientToDaemon::Attach {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: env!("CARGO_PKG_VERSION").to_string(),
                cols: 90,
                rows: 28,
                launch_cwd: ws2_dir.clone(),
                target_workspace: Some(ws2_dir.clone()),
                open_files: vec![PathBuf::from("lib.rs")],
                open_explorer_dir: None,
            },
        )
        .unwrap();
        assert!(matches!(
            read_ipc_message::<_, DaemonToClient>(&mut stream_c).unwrap(),
            Some(DaemonToClient::AttachAck { .. })
        ));
        let Some(DaemonToClient::Frame(delta_c)) =
            read_ipc_message::<_, DaemonToClient>(&mut stream_c).unwrap()
        else {
            panic!("expected initial Frame on Client C");
        };
        let mut cache_c = ClientFrameCache::new();
        let frame_c = cache_c.apply_delta(*delta_c).unwrap();
        assert!(
            frame_c
                .status_bar
                .as_ref()
                .is_some_and(|s| s.file_label.contains("lib.rs"))
        );

        // KillServer { force: false } must STILL refuse because parked workspace 1 has dirty+live state!
        write_ipc_message(
            &mut ctl,
            &ClientToDaemon::KillServer {
                force: false,
                expected_daemon_id: None,
            },
        )
        .unwrap();
        match read_ipc_message::<_, DaemonToClient>(&mut ctl).unwrap() {
            Some(DaemonToClient::KillServerAck { ok, message }) => {
                assert!(
                    !ok,
                    "non-force KillServer must refuse with dirty/live state"
                );
                assert!(!message.is_empty());
            }
            other => panic!("expected KillServerAck(false), got {other:?}"),
        }

        // KillServer { force: true } returns KillServerAck { ok: true, .. }, broadcasts SessionEnded,
        // unlinks vixd.sock, and exits DaemonServer::run cleanly.
        write_ipc_message(
            &mut ctl,
            &ClientToDaemon::KillServer {
                force: true,
                expected_daemon_id: None,
            },
        )
        .unwrap();
        match read_ipc_message::<_, DaemonToClient>(&mut ctl).unwrap() {
            Some(DaemonToClient::KillServerAck { ok, .. }) => {
                assert!(ok, "force KillServer must succeed");
            }
            other => panic!("expected KillServerAck(true), got {other:?}"),
        }

        let mut saw_session_ended = false;
        for _ in 0..8 {
            match read_ipc_message::<_, DaemonToClient>(&mut stream_c).unwrap() {
                Some(DaemonToClient::SessionEnded) => {
                    saw_session_ended = true;
                    break;
                }
                Some(DaemonToClient::Frame(_)) => continue,
                other => panic!("expected SessionEnded on attached Client C, got {other:?}"),
            }
        }
        assert!(
            saw_session_ended,
            "attached client must receive SessionEnded"
        );

        handle
            .join()
            .expect("DaemonServer::run must exit cleanly on KillServer");
        assert!(!sock_path.exists(), "KillServer must unlink vixd.sock");
    }

    #[test]
    fn multiple_sockets_coexist_in_one_dir_and_live_socket_probe_plus_inode_guard_protect_running_server()
     {
        let tmp = TempDirGuard::new("coex");
        let shared_dir = tmp.path().join("run");
        let sock_a = shared_dir.join("a.sock");
        let sock_b = shared_dir.join("b.sock");

        let srv_a = match DaemonServer::bind(sock_a.clone(), make_hub_in(tmp.path(), "a\n"))
            .expect("bind a.sock")
        {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("expected a.sock to bind"),
        };
        let handle_a = srv_a.spawn_in_thread();

        let srv_b = match DaemonServer::bind(sock_b.clone(), make_hub_in(tmp.path(), "b\n"))
            .expect("bind b.sock in same 0700 dir")
        {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => {
                panic!("b.sock must use distinct lockfile from a.sock")
            }
        };
        let handle_b = srv_b.spawn_in_thread();

        // Simulate macOS tmp_cleaner deleting a.sock.lock while server A is still live:
        // a competing DaemonServer::bind(sock_a) must probe connect() and return AlreadyRunning
        // WITHOUT unlinking server A's live socket!
        let lock_a = shared_dir.join("a.sock.lock");
        assert!(lock_a.exists());
        fs::remove_file(&lock_a).expect("simulate lockfile removal");
        let competing = DaemonServer::bind(sock_a.clone(), make_hub_in(tmp.path(), "competing\n"))
            .expect("competing bind io");
        assert!(
            matches!(competing, DaemonBindOutcome::AlreadyRunning),
            "live-socket connect probe must return AlreadyRunning when lockfile was removed"
        );
        let mut probe_a = UnixStream::connect(&sock_a).expect("a.sock must remain live");
        probe_a
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_ipc_message(&mut probe_a, &ClientToDaemon::ListSessions).unwrap();
        assert!(matches!(
            read_ipc_message::<_, DaemonToClient>(&mut probe_a).unwrap(),
            Some(DaemonToClient::SessionsReport(_))
        ));
        drop(probe_a);

        // Verify (dev, ino) check in cleanup_socket_and_unlock: if sock_b path was replaced by
        // another socket inode, shutting down handle_b must NOT unlink the replacement socket!
        fs::remove_file(&sock_b).unwrap();
        let replacement_listener = UnixListener::bind(&sock_b).unwrap();
        let rep_meta = fs::symlink_metadata(&sock_b).unwrap();

        handle_b.shutdown();
        handle_b.join().expect("handle_b clean exit");
        let after_meta = fs::symlink_metadata(&sock_b).expect("replacement socket preserved");
        assert_eq!(
            (after_meta.dev(), after_meta.ino()),
            (rep_meta.dev(), rep_meta.ino())
        );
        drop(replacement_listener);
        let _ = fs::remove_file(&sock_b);

        handle_a.shutdown();
        handle_a.join().expect("handle_a clean exit");
        assert!(!sock_a.exists());
    }

    #[test]
    fn attach_and_resize_clamp_oversized_dimensions_and_control_queue_cap_evicts_flooding_client() {
        let tmp = TempDirGuard::new("clamp");
        let sock_path = tmp.path().join("run").join("vixd.sock");
        let server = match DaemonServer::bind(sock_path.clone(), make_hub_in(tmp.path(), "hello\n"))
            .expect("bind")
        {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        let handle = server.spawn_in_thread();

        // 1. Attach with u16::MAX x u16::MAX -> clamped to 1000 x 500 without OOM.
        let mut cache_a = ClientFrameCache::new();
        let (mut stream_a, init_delta_a) =
            attach_client(&sock_path, u16::MAX, u16::MAX, tmp.path(), None);
        let frame_a = cache_a.apply_delta(init_delta_a).unwrap().clone();
        assert_eq!(frame_a.terminal_area.width, MAX_CLIENT_COLS);
        assert_eq!(frame_a.terminal_area.height, MAX_CLIENT_ROWS);

        // Resize to (0, 0) preserves 0; Resize to (5000, 3000) clamps to (1000, 500); then set (100, 30).
        write_ipc_message(&mut stream_a, &ClientToDaemon::Resize { cols: 0, rows: 0 }).unwrap();
        let frame_zero = read_next_frame(&mut stream_a, &mut cache_a);
        assert_eq!(frame_zero.terminal_area.width, 0);
        assert_eq!(frame_zero.terminal_area.height, 0);

        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::Resize {
                cols: 5000,
                rows: 3000,
            },
        )
        .unwrap();
        let frame_clamped = read_next_frame(&mut stream_a, &mut cache_a);
        assert_eq!(frame_clamped.terminal_area.width, MAX_CLIENT_COLS);
        assert_eq!(frame_clamped.terminal_area.height, MAX_CLIENT_ROWS);

        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::Resize {
                cols: 100,
                rows: 30,
            },
        )
        .unwrap();
        let _ = read_next_frame(&mut stream_a, &mut cache_a);

        // Passive secondary Client B attaches (promoting B to 80x24), then A reclaims (100x30);
        // when passive B sends Resize, B receives a dirty frame immediately while hub stays 100x30.
        let mut cache_b = ClientFrameCache::new();
        let (mut stream_b, init_delta_b) = attach_client(&sock_path, 80, 24, tmp.path(), None);
        cache_b.apply_delta(init_delta_b).unwrap();
        let _ = read_next_frame(&mut stream_a, &mut cache_a);

        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char('l'))),
        )
        .unwrap();
        let _ = read_next_frame(&mut stream_a, &mut cache_a);
        let _ = read_next_frame(&mut stream_b, &mut cache_b);

        write_ipc_message(
            &mut stream_b,
            &ClientToDaemon::Resize { cols: 70, rows: 22 },
        )
        .unwrap();
        let passive_repaint = read_next_frame(&mut stream_b, &mut cache_b);
        assert_eq!(passive_repaint.terminal_area.width, 100);
        assert_eq!(passive_repaint.terminal_area.height, 30);

        // 2. Unit-check ClientConn::queue_control hard cap directly: > MAX_PENDING_CONTROL_ITEMS
        // non-terminal control items marks control_overflowed and causes flush_outbound to return false.
        let (c_side, _s_side) = UnixStream::pair().unwrap();
        let (sig_tx, _sig_rx) = mpsc::channel();
        let mut conn = ClientConn::spawn(c_side, sig_tx).unwrap();
        let dummy_report = DaemonToClient::KillServerAck {
            ok: false,
            message: "busy".to_string(),
        };
        for _ in 0..MAX_PENDING_CONTROL_ITEMS {
            conn.queue_control(dummy_report.clone());
        }
        assert!(!conn.control_overflowed);
        assert_eq!(conn.pending_control.len(), MAX_PENDING_CONTROL_ITEMS);
        conn.queue_control(dummy_report);
        assert!(conn.control_overflowed);
        assert!(conn.pending_control.is_empty());
        assert!(
            !conn.flush_outbound(Duration::from_secs(1), || unreachable!()),
            "overflowed client must be evicted immediately on flush_outbound"
        );
        conn.shutdown_and_join();

        drop(stream_a);
        drop(stream_b);
        handle.shutdown();
        handle.join().expect("clean shutdown");
    }

    #[test]
    fn detach_command_repaints_remaining_same_size_client() {
        let tmp = TempDirGuard::new("detach_repaint");
        let sock_path = tmp.path().join("run").join("vixd.sock");
        let hub = make_hub_in(tmp.path(), "hello world\n");

        let server = match DaemonServer::bind(sock_path.clone(), hub).expect("bind detach_repaint")
        {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        let handle = server.spawn_in_thread();

        let mut cache_a = ClientFrameCache::new();
        let (mut stream_a, init_delta_a) = attach_client(&sock_path, 100, 30, tmp.path(), None);
        cache_a.apply_delta(init_delta_a).unwrap();

        let mut cache_b = ClientFrameCache::new();
        let (mut stream_b, init_delta_b) = attach_client(&sock_path, 100, 30, tmp.path(), None);
        cache_b.apply_delta(init_delta_b).unwrap();

        for ch in ":detach".chars() {
            write_ipc_message(
                &mut stream_a,
                &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Char(ch))),
            )
            .unwrap();
        }
        let mut saw_command = false;
        for _ in 0..16 {
            let f = read_next_frame(&mut stream_b, &mut cache_b);
            if f.mode == crate::key::Mode::Command {
                saw_command = true;
                break;
            }
        }
        assert!(
            saw_command,
            "Client B must observe Command mode while Client A types :detach"
        );

        write_ipc_message(
            &mut stream_a,
            &ClientToDaemon::InputKey(KeyEvent::plain(KeyCode::Enter)),
        )
        .unwrap();

        let mut saw_detached = false;
        for _ in 0..16 {
            match read_ipc_message::<_, DaemonToClient>(&mut stream_a).unwrap() {
                Some(DaemonToClient::Detached { .. }) => {
                    saw_detached = true;
                    break;
                }
                Some(DaemonToClient::Frame(_)) => continue,
                other => panic!("unexpected message waiting for Detached: {other:?}"),
            }
        }
        assert!(saw_detached, "Client A must receive Detached ack");

        // Wait until Client B receives the post-:detach clean Normal-mode frame (not stuck in Command mode).
        let mut clean_normal = false;
        for _ in 0..16 {
            let f = read_next_frame(&mut stream_b, &mut cache_b);
            if f.mode == crate::key::Mode::Normal {
                clean_normal = true;
                break;
            }
        }
        assert!(
            clean_normal,
            "remaining same-size client must immediately receive a clean Normal-mode frame after :detach"
        );

        drop(stream_a);
        drop(stream_b);
        handle.shutdown();
        handle.join().expect("clean shutdown");
    }

    #[test]
    fn attach_with_open_explorer_dir_opens_files_sidebar_in_explorer_mode() {
        let tmp = TempDirGuard::new("ex");
        let sock_path = tmp.path().join("run").join("vixd.sock");
        let sub_dir = tmp.path().join("ws").join("src");
        fs::create_dir_all(&sub_dir).unwrap();
        fs::write(sub_dir.join("mod.rs"), "pub mod a;\n").unwrap();

        let hub = make_hub_in(tmp.path(), "fn root() {}\n");
        let server = match DaemonServer::bind(sock_path.clone(), hub).expect("bind ex") {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        let handle = server.spawn_in_thread();

        let mut stream = UnixStream::connect(&sock_path).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_ipc_message(
            &mut stream,
            &ClientToDaemon::Attach {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: env!("CARGO_PKG_VERSION").to_string(),
                cols: 100,
                rows: 30,
                launch_cwd: tmp.path().join("ws"),
                target_workspace: Some(tmp.path().join("ws")),
                open_files: Vec::new(),
                open_explorer_dir: Some(PathBuf::from("src")),
            },
        )
        .unwrap();
        assert!(matches!(
            read_ipc_message::<_, DaemonToClient>(&mut stream).unwrap(),
            Some(DaemonToClient::AttachAck { .. })
        ));
        let Some(DaemonToClient::Frame(delta)) =
            read_ipc_message::<_, DaemonToClient>(&mut stream).unwrap()
        else {
            panic!("expected initial Frame");
        };
        let mut cache = ClientFrameCache::new();
        let frame = cache.apply_delta(*delta).unwrap();
        assert_eq!(frame.mode, crate::key::Mode::Explorer);
        let sidebar = frame.sidebar.as_ref().expect("Explorer sidebar visible");
        assert_eq!(sidebar.active_tab, crate::app::SidebarKind::Files);
        match &sidebar.body {
            crate::ui_frame::SidebarBodyFrame::Files { rows, .. } => {
                assert!(
                    rows.iter().any(|r| r.name == "mod.rs"),
                    "expected src/mod.rs in Explorer entries, got {rows:?}"
                );
            }
            other => panic!("expected Explorer sidebar body, got {other:?}"),
        }

        drop(stream);
        handle.shutdown();
        handle.join().unwrap();
    }

    #[test]
    fn try_bind_with_retries_when_lock_held_without_socket_and_returns_immediately_when_socket_exists()
     {
        let tmp = TempDirGuard::new("respawn_lock");
        let sock_path = tmp.path().join("run").join("vixd.sock");
        let _parent = ensure_secure_socket_parent(&sock_path).expect("secure parent");

        // 1. Lock held WITH socket present -> AlreadyRunning immediately (no retry sleep).
        let lock_with_sock = DaemonLockGuard::try_acquire_for_socket(&sock_path)
            .expect("acquire lock")
            .expect("lock free");
        fs::write(&sock_path, b"live-marker").expect("create socket placeholder");
        let started = Instant::now();
        let outcome = DaemonServer::try_bind_with(sock_path.clone(), || {
            panic!("build_hub must not run when already locked")
        })
        .expect("try_bind_with with socket");
        let elapsed = started.elapsed();
        assert!(matches!(outcome, DaemonBindOutcome::AlreadyRunning));
        assert!(
            elapsed < Duration::from_millis(10),
            "expected immediate AlreadyRunning when socket exists, took {elapsed:?}"
        );
        fs::remove_file(&sock_path).expect("remove socket placeholder");

        // 2. Lock held WITHOUT socket, released within 20ms -> retry succeeds and binds.
        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            drop(lock_with_sock);
        });
        let outcome =
            DaemonServer::try_bind_with(sock_path.clone(), || Ok(make_hub_in(tmp.path(), "ok\n")))
                .expect("try_bind_with without socket");
        releaser.join().expect("releaser thread");
        let server = match outcome {
            DaemonBindOutcome::Bound(srv) => srv,
            DaemonBindOutcome::AlreadyRunning => {
                panic!("expected retry to acquire lock after socket unlink window")
            }
        };
        let handle = server.spawn_in_thread();
        handle.shutdown();
        handle.join().expect("server clean exit");
    }
}
