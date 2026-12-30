use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::key::{KeyEvent, MouseEvent};
use crate::ui_frame::UiFrameDelta;
use crate::workspace_hub::default_workspaces_store_path;

pub const DAEMON_PROTOCOL_VERSION: u32 = 1;
pub const MAX_IPC_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_UNIX_SOCKET_PATH_BYTES: usize = 96;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ClientToDaemon {
    Attach {
        protocol_version: u32,
        binary_version: String,
        cols: u16,
        rows: u16,
        launch_cwd: PathBuf,
        target_workspace: Option<PathBuf>,
        open_files: Vec<PathBuf>,
    },
    InputKey(KeyEvent),
    InputMouse(MouseEvent),
    InputPaste(String),
    Resize {
        cols: u16,
        rows: u16,
    },
    Detach,
    ListSessions,
    KillServer {
        force: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DaemonToClient {
    AttachAck {
        protocol_version: u32,
        binary_version: String,
    },
    AttachRejected {
        protocol_version: u32,
        binary_version: String,
        has_live_state: bool,
        reason: String,
    },
    Frame(Box<UiFrameDelta>),
    ClipboardOsc52(String),
    Detached {
        workspace_count: usize,
        live_session_count: usize,
    },
    SessionEnded,
    SessionsReport(DaemonStatusReport),
    KillServerAck {
        ok: bool,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DaemonStatusReport {
    pub protocol_version: u32,
    pub binary_version: String,
    pub pid: u32,
    pub socket_path: PathBuf,
    pub attached_clients: usize,
    pub workspaces: Vec<DaemonWorkspaceSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DaemonWorkspaceSummary {
    pub id: String,
    pub name: String,
    pub root_dir: PathBuf,
    pub is_active: bool,
    pub is_open: bool,
    pub tab_count: usize,
    pub dirty_buffer_count: usize,
    pub live_agent_count: usize,
    pub live_terminal_count: usize,
    pub urgent_agent_count: usize,
}

pub fn encode_ipc_frame<T: Serialize>(msg: &T) -> Result<Vec<u8>, String> {
    let payload =
        serde_json::to_vec(msg).map_err(|e| format!("failed to serialize IPC message: {e}"))?;
    if payload.len() > MAX_IPC_FRAME_BYTES {
        return Err(format!(
            "IPC frame payload ({} bytes) exceeds max ({MAX_IPC_FRAME_BYTES} bytes)",
            payload.len()
        ));
    }
    let len_bytes = (payload.len() as u32).to_be_bytes();
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&len_bytes);
    out.extend_from_slice(&payload);
    Ok(out)
}

#[derive(Debug, Default, Clone)]
pub struct IpcReadBuffer {
    buf: VecDeque<u8>,
}

impl IpcReadBuffer {
    pub fn new() -> Self {
        Self {
            buf: VecDeque::new(),
        }
    }

    pub fn push_bytes(&mut self, chunk: &[u8]) -> Result<(), String> {
        let total_len = self
            .buf
            .len()
            .checked_add(chunk.len())
            .ok_or_else(|| "IPC read buffer length overflow".to_string())?;

        if total_len > MAX_IPC_FRAME_BYTES.saturating_mul(4).saturating_add(64) {
            return Err(format!(
                "IPC read buffer ({total_len} bytes) exceeds capacity limit"
            ));
        }

        let byte_at = |idx: usize| -> u8 {
            if idx < self.buf.len() {
                self.buf[idx]
            } else {
                chunk[idx - self.buf.len()]
            }
        };

        // Validate every complete 4-byte frame header before extending `self.buf`
        // so oversized headers fail immediately without allocating or waiting for payload bytes.
        let mut pos = 0usize;
        while let Some(hdr_end) = pos.checked_add(4) {
            if hdr_end > total_len {
                break;
            }
            let hdr = [
                byte_at(pos),
                byte_at(pos + 1),
                byte_at(pos + 2),
                byte_at(pos + 3),
            ];
            let declared_len = u32::from_be_bytes(hdr) as usize;
            if declared_len > MAX_IPC_FRAME_BYTES {
                return Err(format!(
                    "IPC frame header length {declared_len} exceeds max {MAX_IPC_FRAME_BYTES} bytes"
                ));
            }
            let Some(next_pos) = hdr_end.checked_add(declared_len) else {
                return Err("IPC frame length overflow".to_string());
            };
            if next_pos > total_len {
                break;
            }
            pos = next_pos;
        }

        self.buf.extend(chunk.iter().copied());
        Ok(())
    }

    pub fn next_frame<T: DeserializeOwned>(&mut self) -> Result<Option<T>, String> {
        if self.buf.len() < 4 {
            return Ok(None);
        }
        let hdr = [self.buf[0], self.buf[1], self.buf[2], self.buf[3]];
        let frame_len = u32::from_be_bytes(hdr) as usize;
        if frame_len > MAX_IPC_FRAME_BYTES {
            return Err(format!(
                "IPC frame header length {frame_len} exceeds max {MAX_IPC_FRAME_BYTES} bytes"
            ));
        }
        let Some(total_needed) = 4usize.checked_add(frame_len) else {
            return Err("IPC frame length overflow".to_string());
        };
        if self.buf.len() < total_needed {
            return Ok(None);
        }

        self.buf.drain(..4);
        let parsed = if self.buf.as_slices().0.len() >= frame_len {
            serde_json::from_slice::<T>(&self.buf.as_slices().0[..frame_len])
        } else {
            let contig = self.buf.make_contiguous();
            serde_json::from_slice::<T>(&contig[..frame_len])
        };
        self.buf.drain(..frame_len);

        parsed
            .map(Some)
            .map_err(|e| format!("invalid IPC JSON frame: {e}"))
    }
}

pub fn write_ipc_message<W: Write, T: Serialize>(writer: &mut W, msg: &T) -> io::Result<()> {
    let frame = encode_ipc_frame(msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    writer.write_all(&frame)?;
    writer.flush()
}

pub fn read_ipc_message<R: Read, T: DeserializeOwned>(reader: &mut R) -> io::Result<Option<T>> {
    let mut hdr = [0u8; 4];
    let mut hdr_read = 0usize;
    while hdr_read < 4 {
        match reader.read(&mut hdr[hdr_read..]) {
            Ok(0) if hdr_read == 0 => return Ok(None),
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated IPC frame header",
                ));
            }
            Ok(n) => hdr_read += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }

    let frame_len = u32::from_be_bytes(hdr) as usize;
    if frame_len > MAX_IPC_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("IPC frame length {frame_len} exceeds max {MAX_IPC_FRAME_BYTES} bytes"),
        ));
    }

    let mut payload = vec![0u8; frame_len];
    reader.read_exact(&mut payload)?;

    serde_json::from_slice::<T>(&payload)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid IPC JSON: {e}")))
}

pub fn current_effective_uid() -> u32 {
    static EFFECTIVE_UID: OnceLock<u32> = OnceLock::new();
    *EFFECTIVE_UID.get_or_init(detect_effective_uid)
}

fn detect_effective_uid() -> u32 {
    if let Ok(meta) = fs::metadata("/proc/self") {
        return meta.uid();
    }

    let tmp_dir = std::env::temp_dir();
    let pid = std::process::id();
    let base_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();

    for attempt in 0..64u32 {
        let probe_path = tmp_dir.join(format!(".vix-uid-{pid}-{base_nanos}-{attempt}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&probe_path)
        {
            Ok(file) => {
                let uid = file.metadata().map(|m| m.uid()).ok();
                drop(file);
                let _ = fs::remove_file(&probe_path);
                if let Some(u) = uid {
                    return u;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => break,
        }
    }

    fs::metadata(&tmp_dir).map(|m| m.uid()).unwrap_or(0)
}

pub fn resolve_default_socket_path() -> PathBuf {
    let uid = current_effective_uid();
    let vix_socket = std::env::var_os("VIX_SOCKET");
    let xdg_runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
    let state_dir = default_workspaces_store_path()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/vix-{uid}")));
    resolve_socket_path_with(
        vix_socket.as_deref(),
        xdg_runtime_dir.as_deref(),
        &state_dir,
        uid,
    )
}

pub fn resolve_socket_path_with(
    vix_socket: Option<&OsStr>,
    xdg_runtime_dir: Option<&OsStr>,
    state_dir: &Path,
    uid: u32,
) -> PathBuf {
    if let Some(explicit) = vix_socket.filter(|s| !s.is_empty()) {
        return PathBuf::from(explicit);
    }

    let candidate = if let Some(rt) = xdg_runtime_dir.filter(|s| !s.is_empty()) {
        PathBuf::from(rt).join("vix").join("vixd.sock")
    } else {
        state_dir.join("run").join("vixd.sock")
    };

    if candidate.as_os_str().as_bytes().len() > MAX_UNIX_SOCKET_PATH_BYTES {
        PathBuf::from(format!("/tmp/vix-{uid}/vixd.sock"))
    } else {
        candidate
    }
}

fn validate_socket_path_shape(sock_path: &Path) -> io::Result<&Path> {
    if sock_path.as_os_str().is_empty() || sock_path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid socket path '{}'", sock_path.display()),
        ));
    }
    let byte_len = sock_path.as_os_str().as_bytes().len();
    if byte_len > MAX_UNIX_SOCKET_PATH_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "socket path '{}' ({byte_len} bytes) exceeds {MAX_UNIX_SOCKET_PATH_BYTES}-byte limit",
                sock_path.display()
            ),
        ));
    }
    sock_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "socket path '{}' must have a parent directory",
                    sock_path.display()
                ),
            )
        })
}

fn validate_parent_dir_identity(
    parent: &Path,
    meta: &fs::Metadata,
    expected_uid: u32,
) -> io::Result<()> {
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "socket directory '{}' must not be a symlink",
                parent.display()
            ),
        ));
    }
    if !meta.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("socket parent '{}' is not a directory", parent.display()),
        ));
    }
    if meta.uid() != expected_uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "socket directory '{}' is owned by uid {} (expected {expected_uid})",
                parent.display(),
                meta.uid()
            ),
        ));
    }
    Ok(())
}

fn validate_parent_dir_metadata(
    parent: &Path,
    meta: &fs::Metadata,
    expected_uid: u32,
) -> io::Result<()> {
    validate_parent_dir_identity(parent, meta, expected_uid)?;
    let mode = meta.mode() & 0o777;
    if mode != 0o700 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "socket directory '{}' has insecure permissions {:04o} (expected 0700)",
                parent.display(),
                mode
            ),
        ));
    }
    Ok(())
}

fn harden_created_socket_parent(parent: &Path, expected_uid: u32) -> io::Result<()> {
    let sym_meta = fs::symlink_metadata(parent)?;
    validate_parent_dir_identity(parent, &sym_meta, expected_uid)?;
    if (sym_meta.mode() & 0o777) != 0o700 {
        let dir_file = File::open(parent)?;
        let fd_meta = dir_file.metadata()?;
        if fd_meta.dev() != sym_meta.dev()
            || fd_meta.ino() != sym_meta.ino()
            || !fd_meta.is_dir()
            || fd_meta.uid() != expected_uid
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "socket directory '{}' changed during permission hardening",
                    parent.display()
                ),
            ));
        }
        dir_file.set_permissions(Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn ensure_secure_socket_parent(sock_path: &Path) -> io::Result<PathBuf> {
    let parent = validate_socket_path_shape(sock_path)?;
    let expected_uid = current_effective_uid();

    if let Some(grandparent) = parent.parent().filter(|gp| !gp.as_os_str().is_empty())
        && fs::symlink_metadata(grandparent).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    {
        let mut gp_builder = DirBuilder::new();
        gp_builder.recursive(true).mode(0o700);
        gp_builder.create(grandparent)?;
    }

    match fs::symlink_metadata(parent) {
        Ok(existing_meta) => {
            validate_parent_dir_metadata(parent, &existing_meta, expected_uid)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut builder = DirBuilder::new();
            builder.mode(0o700);
            match builder.create(parent) {
                Ok(()) => {
                    harden_created_socket_parent(parent, expected_uid)?;
                }
                Err(create_err) if create_err.kind() == io::ErrorKind::AlreadyExists => {}
                Err(create_err) => return Err(create_err),
            }
            let meta = fs::symlink_metadata(parent)?;
            validate_parent_dir_metadata(parent, &meta, expected_uid)?;
        }
        Err(e) => return Err(e),
    }

    Ok(parent.to_path_buf())
}

pub fn verify_secure_socket_for_connect(sock_path: &Path) -> io::Result<()> {
    let parent = validate_socket_path_shape(sock_path)?;
    let expected_uid = current_effective_uid();

    let parent_meta = fs::symlink_metadata(parent)?;
    validate_parent_dir_metadata(parent, &parent_meta, expected_uid)?;

    let sock_meta = fs::symlink_metadata(sock_path)?;
    if sock_meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("socket '{}' must not be a symlink", sock_path.display()),
        ));
    }
    if !sock_meta.file_type().is_socket() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("'{}' is not a Unix domain socket", sock_path.display()),
        ));
    }
    if sock_meta.uid() != expected_uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "socket '{}' is owned by uid {} (expected {expected_uid})",
                sock_path.display(),
                sock_meta.uid()
            ),
        ));
    }
    let sock_mode = sock_meta.mode() & 0o777;
    if (sock_mode & 0o077) != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "socket '{}' has group/world permissions {:04o} (expected 0600)",
                sock_path.display(),
                sock_mode
            ),
        ));
    }
    Ok(())
}

#[derive(Debug)]
pub struct DaemonLockGuard {
    _file: File,
    lock_path: PathBuf,
}

impl DaemonLockGuard {
    pub fn try_acquire(sock_dir: &Path) -> io::Result<Option<Self>> {
        let expected_uid = current_effective_uid();
        let dir_meta = fs::symlink_metadata(sock_dir)?;
        validate_parent_dir_metadata(sock_dir, &dir_meta, expected_uid)?;

        let lock_path = sock_dir.join("vixd.lock");
        if let Ok(existing) = fs::symlink_metadata(&lock_path) {
            if existing.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("lockfile '{}' must not be a symlink", lock_path.display()),
                ));
            }
            if existing.uid() != expected_uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "lockfile '{}' is owned by uid {} (expected {expected_uid})",
                        lock_path.display(),
                        existing.uid()
                    ),
                ));
            }
        }

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_path)?;

        let meta = file.metadata()?;
        if meta.uid() != expected_uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "lockfile '{}' is owned by uid {} (expected {expected_uid})",
                    lock_path.display(),
                    meta.uid()
                ),
            ));
        }
        if (meta.mode() & 0o777) != 0o600 {
            file.set_permissions(Permissions::from_mode(0o600))?;
        }

        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                _file: file,
                lock_path,
            })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(err)) => Err(err),
        }
    }

    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::fs::{self, Permissions};
    use std::io::Cursor as IoCursor;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::app::AppState;
    use crate::buffer::Buffer;
    use crate::config::Config;
    use crate::key::{KeyCode, KeyEvent, Modifiers, MouseButton, MouseEvent, MouseKind};
    use crate::layout_tree::LayoutRect;
    use crate::ui_frame::DaemonFrameEncoder;
    use crate::workspace_hub::WorkspaceHub;

    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct ShortTempDir {
        path: PathBuf,
    }

    impl ShortTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let base = if Path::new("/tmp").is_dir() {
                PathBuf::from("/tmp")
            } else {
                std::env::temp_dir()
            };
            let path = base.join(format!("vx_{tag}_{}_{seq}", std::process::id()));
            fs::create_dir_all(&path).expect("create isolated temp dir");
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

    #[test]
    fn ipc_framing_reassembles_byte_by_byte_chunks_and_rejects_oversized_header_without_allocating()
    {
        let tmp = ShortTempDir::new("ipc");
        let cfg = Config::default();
        let state = AppState::new_in(
            tmp.path().to_path_buf(),
            vec![Buffer::from_text("fn main() {}\n", None)],
            &cfg,
        );
        let hub = WorkspaceHub::from_single(state);
        let mut encoder = DaemonFrameEncoder::new();
        let frame = hub.build_ui_frame(LayoutRect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        });
        let delta = encoder.encode_delta(frame);

        let client_msgs = vec![
            ClientToDaemon::Attach {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: "0.8.0-test".to_string(),
                cols: 120,
                rows: 40,
                launch_cwd: PathBuf::from("/tmp/repo"),
                target_workspace: Some(PathBuf::from("/tmp/repo")),
                open_files: vec![PathBuf::from("src/lib.rs")],
            },
            ClientToDaemon::InputKey(KeyEvent::new(KeyCode::Char('D'), Modifiers::SHIFT)),
            ClientToDaemon::InputMouse(MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                col: 12,
                row: 4,
                modifiers: Modifiers::NONE,
            }),
            ClientToDaemon::InputPaste("hello CJK 界 🚀\n".to_string()),
            ClientToDaemon::Resize {
                cols: 100,
                rows: 30,
            },
            ClientToDaemon::Detach,
            ClientToDaemon::ListSessions,
            ClientToDaemon::KillServer { force: false },
            ClientToDaemon::KillServer { force: true },
        ];

        let mut wire_client = Vec::new();
        for msg in &client_msgs {
            wire_client.extend_from_slice(&encode_ipc_frame(msg).expect("encode client msg"));
        }

        let mut rbuf = IpcReadBuffer::new();
        let mut decoded_client = Vec::new();
        for chunk in wire_client.chunks(3) {
            rbuf.push_bytes(chunk).expect("push 3-byte client chunk");
            while let Some(msg) = rbuf
                .next_frame::<ClientToDaemon>()
                .expect("decode client frame")
            {
                decoded_client.push(msg);
            }
        }
        assert_eq!(decoded_client, client_msgs);
        assert_eq!(
            rbuf.next_frame::<ClientToDaemon>()
                .expect("empty after drain"),
            None
        );

        let daemon_msgs = vec![
            DaemonToClient::AttachAck {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: "0.8.0-test".to_string(),
            },
            DaemonToClient::AttachRejected {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: "0.7.9".to_string(),
                has_live_state: true,
                reason: "active agent running".to_string(),
            },
            DaemonToClient::Frame(Box::new(delta)),
            DaemonToClient::ClipboardOsc52("\x1b]52;c;aGVsbG8=\x07".to_string()),
            DaemonToClient::Detached {
                workspace_count: 2,
                live_session_count: 3,
            },
            DaemonToClient::SessionEnded,
            DaemonToClient::SessionsReport(DaemonStatusReport {
                protocol_version: DAEMON_PROTOCOL_VERSION,
                binary_version: "0.8.0-test".to_string(),
                pid: 4242,
                socket_path: PathBuf::from("/tmp/vix-1000/vixd.sock"),
                attached_clients: 1,
                workspaces: vec![DaemonWorkspaceSummary {
                    id: "ws_deadbeef".to_string(),
                    name: "vix".to_string(),
                    root_dir: PathBuf::from("/tmp/vix"),
                    is_active: true,
                    is_open: true,
                    tab_count: 2,
                    dirty_buffer_count: 1,
                    live_agent_count: 1,
                    live_terminal_count: 0,
                    urgent_agent_count: 1,
                }],
            }),
            DaemonToClient::KillServerAck {
                ok: true,
                message: "stopped".to_string(),
            },
        ];

        let mut wire_daemon = Vec::new();
        for msg in &daemon_msgs {
            wire_daemon.extend_from_slice(&encode_ipc_frame(msg).expect("encode daemon msg"));
        }

        let mut dbuf = IpcReadBuffer::new();
        let mut decoded_daemon = Vec::new();
        for chunk in wire_daemon.chunks(3) {
            dbuf.push_bytes(chunk).expect("push 3-byte daemon chunk");
            while let Some(msg) = dbuf
                .next_frame::<DaemonToClient>()
                .expect("decode daemon frame")
            {
                decoded_daemon.push(msg);
            }
        }
        assert_eq!(decoded_daemon, daemon_msgs);

        // Oversized 4-byte header must fail immediately on the 4-byte header without waiting for payload.
        let oversized_hdr = ((MAX_IPC_FRAME_BYTES as u32) + 1).to_be_bytes();
        let mut bad_buf = IpcReadBuffer::new();
        let err = bad_buf
            .push_bytes(&oversized_hdr)
            .expect_err("oversized 4-byte header must fail immediately");
        assert!(err.contains("exceeds"), "err={err}");

        // Byte-by-byte oversized header also fails immediately upon completing the 4th header byte.
        let mut bad_buf_byte = IpcReadBuffer::new();
        for &b in &oversized_hdr[..3] {
            bad_buf_byte.push_bytes(&[b]).expect("partial header ok");
        }
        assert!(
            bad_buf_byte.push_bytes(&[oversized_hdr[3]]).is_err(),
            "4th header byte must fail immediately without waiting for payload"
        );

        // Synchronous write_ipc_message / read_ipc_message EOF and error semantics.
        let mut sync_stream = Vec::new();
        write_ipc_message(&mut sync_stream, &ClientToDaemon::ListSessions)
            .expect("write_ipc_message");
        let mut cursor = IoCursor::new(sync_stream.clone());
        assert_eq!(
            read_ipc_message::<_, ClientToDaemon>(&mut cursor).expect("read valid msg"),
            Some(ClientToDaemon::ListSessions)
        );
        assert_eq!(
            read_ipc_message::<_, ClientToDaemon>(&mut cursor).expect("clean EOF after frame"),
            None
        );

        let mut empty_cursor = IoCursor::new(Vec::<u8>::new());
        assert_eq!(
            read_ipc_message::<_, ClientToDaemon>(&mut empty_cursor).expect("clean 0-byte EOF"),
            None
        );

        let mut truncated_hdr = IoCursor::new(vec![0u8, 0u8]);
        let err_hdr = read_ipc_message::<_, ClientToDaemon>(&mut truncated_hdr)
            .expect_err("truncated header must be UnexpectedEof");
        assert_eq!(err_hdr.kind(), std::io::ErrorKind::UnexpectedEof);

        let truncated_body_len = sync_stream.len() - 2;
        let mut truncated_body = IoCursor::new(sync_stream[..truncated_body_len].to_vec());
        let err_body = read_ipc_message::<_, ClientToDaemon>(&mut truncated_body)
            .expect_err("truncated payload must be UnexpectedEof");
        assert_eq!(err_body.kind(), std::io::ErrorKind::UnexpectedEof);

        let mut oversized_cursor = IoCursor::new(oversized_hdr.to_vec());
        let err_over = read_ipc_message::<_, ClientToDaemon>(&mut oversized_cursor)
            .expect_err("oversized header must be InvalidData");
        assert_eq!(err_over.kind(), std::io::ErrorKind::InvalidData);

        let mut bad_json_bytes = Vec::from(4u32.to_be_bytes());
        bad_json_bytes.extend_from_slice(b"{bad");
        let mut bad_json_cursor = IoCursor::new(bad_json_bytes);
        let err_json = read_ipc_message::<_, ClientToDaemon>(&mut bad_json_cursor)
            .expect_err("malformed JSON must be InvalidData");
        assert_eq!(err_json.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn socket_path_resolution_permissions_symlink_and_lock_guard_invariants() {
        let tmp = ShortTempDir::new("sec");
        let probe_file = tmp.path().join("uid_probe");
        fs::write(&probe_file, b"").unwrap();
        let expected_uid = fs::metadata(&probe_file).unwrap().uid();
        assert_eq!(current_effective_uid(), expected_uid);
        assert!(!resolve_default_socket_path().as_os_str().is_empty());

        // Precedence: VIX_SOCKET > XDG_RUNTIME_DIR > <state_dir>/run/vixd.sock
        let short_state = Path::new("/tmp/state/vix");
        assert_eq!(
            resolve_socket_path_with(
                Some(OsStr::new("/tmp/custom.sock")),
                Some(OsStr::new("/run/user/1000")),
                short_state,
                1000,
            ),
            PathBuf::from("/tmp/custom.sock")
        );
        assert_eq!(
            resolve_socket_path_with(
                Some(OsStr::new("")),
                Some(OsStr::new("/run/user/1000")),
                short_state,
                1000,
            ),
            PathBuf::from("/run/user/1000/vix/vixd.sock")
        );
        assert_eq!(
            resolve_socket_path_with(None, None, short_state, 1000),
            PathBuf::from("/tmp/state/vix/run/vixd.sock")
        );

        // > 96-byte state_dir falls back to /tmp/vix-<uid>/vixd.sock
        let long_state = PathBuf::from(format!("/tmp/{}/vix", "a".repeat(95)));
        assert!(long_state.as_os_str().len() > MAX_UNIX_SOCKET_PATH_BYTES);
        assert_eq!(
            resolve_socket_path_with(None, None, &long_state, 4242),
            PathBuf::from("/tmp/vix-4242/vixd.sock")
        );

        // Explicit VIX_SOCKET > 96 bytes is returned verbatim by resolve_socket_path_with,
        // and rejected on ensure_secure_socket_parent / verify_secure_socket_for_connect.
        let explicit_overlong = tmp.path().join(format!("{}.sock", "x".repeat(100)));
        assert_eq!(
            resolve_socket_path_with(
                Some(explicit_overlong.as_os_str()),
                None,
                short_state,
                expected_uid,
            ),
            explicit_overlong
        );
        assert_eq!(
            ensure_secure_socket_parent(&explicit_overlong)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );

        // Missing leaf dir is created with 0700.
        let sock_ok = tmp.path().join("leaf700").join("vixd.sock");
        let parent_ok = ensure_secure_socket_parent(&sock_ok).expect("create 0700 leaf dir");
        assert_eq!(parent_ok, tmp.path().join("leaf700"));
        let meta_ok = fs::symlink_metadata(&parent_ok).unwrap();
        assert_eq!(meta_ok.mode() & 0o777, 0o700);
        // Calling again on an existing 0700 dir succeeds.
        assert_eq!(ensure_secure_socket_parent(&sock_ok).unwrap(), parent_ok);

        // Pre-existing 0755 and 0777 dirs are rejected without weakening/mutating them.
        for bad_mode in [0o755u32, 0o777u32] {
            let bad_dir = tmp.path().join(format!("d{bad_mode:o}"));
            fs::create_dir(&bad_dir).unwrap();
            fs::set_permissions(&bad_dir, Permissions::from_mode(bad_mode)).unwrap();
            let err = ensure_secure_socket_parent(&bad_dir.join("vixd.sock"))
                .expect_err("insecure parent dir must be rejected");
            assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
            assert_eq!(
                fs::symlink_metadata(&bad_dir).unwrap().mode() & 0o777,
                bad_mode
            );
        }

        // Symlink leaf dir is rejected even when pointing at a valid 0700 directory.
        let sym_dir = tmp.path().join("symleaf");
        symlink(&parent_ok, &sym_dir).unwrap();
        let err_sym = ensure_secure_socket_parent(&sym_dir.join("vixd.sock"))
            .expect_err("symlink parent dir must be rejected");
        assert_eq!(err_sym.kind(), std::io::ErrorKind::PermissionDenied);

        // verify_secure_socket_for_connect checks parent + socket type/mode/symlink.
        assert_eq!(
            verify_secure_socket_for_connect(&sock_ok)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
        let listener = UnixListener::bind(&sock_ok).expect("bind test unix socket");
        fs::set_permissions(&sock_ok, Permissions::from_mode(0o600)).unwrap();
        verify_secure_socket_for_connect(&sock_ok).expect("0600 socket in 0700 dir is valid");

        fs::set_permissions(&sock_ok, Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            verify_secure_socket_for_connect(&sock_ok)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        fs::set_permissions(&sock_ok, Permissions::from_mode(0o600)).unwrap();

        let sym_sock = parent_ok.join("sym.sock");
        symlink(&sock_ok, &sym_sock).unwrap();
        assert_eq!(
            verify_secure_socket_for_connect(&sym_sock)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        drop(listener);

        // DaemonLockGuard::try_acquire acquires once, returns Ok(None) while held, and re-acquires after drop.
        let guard1 = DaemonLockGuard::try_acquire(&parent_ok)
            .expect("first try_acquire io ok")
            .expect("first try_acquire must acquire lock");
        assert_eq!(guard1.lock_path(), parent_ok.join("vixd.lock"));
        let lock_meta = fs::symlink_metadata(parent_ok.join("vixd.lock")).unwrap();
        assert_eq!(lock_meta.mode() & 0o777, 0o600);

        let second = DaemonLockGuard::try_acquire(&parent_ok).expect("second try_acquire io ok");
        assert!(
            second.is_none(),
            "second try_acquire in same directory must return Ok(None) while held"
        );

        drop(guard1);

        let guard2 = DaemonLockGuard::try_acquire(&parent_ok)
            .expect("third try_acquire io ok")
            .expect("try_acquire must succeed again after first guard drops");
        drop(guard2);

        // fd-verified post-create hardening (umask fallback) upgrades 0600 dir via fchmod
        // while refusing symlinks or non-directories without touching symlink targets.
        let umask_dir = tmp.path().join("umask600");
        fs::create_dir(&umask_dir).unwrap();
        fs::set_permissions(&umask_dir, Permissions::from_mode(0o600)).unwrap();

        let sym_to_umask = tmp.path().join("sym_umask");
        symlink(&umask_dir, &sym_to_umask).unwrap();
        assert_eq!(
            harden_created_socket_parent(&sym_to_umask, expected_uid)
                .expect_err("symlink must be rejected before opening fd")
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            fs::symlink_metadata(&umask_dir).unwrap().mode() & 0o777,
            0o600,
            "symlink target permissions must remain untouched"
        );

        let reg_file = tmp.path().join("not_a_dir");
        fs::write(&reg_file, b"x").unwrap();
        assert_eq!(
            harden_created_socket_parent(&reg_file, expected_uid)
                .expect_err("regular file must be rejected")
                .kind(),
            std::io::ErrorKind::InvalidInput
        );

        harden_created_socket_parent(&umask_dir, expected_uid)
            .expect("fchmod on verified open dir fd should succeed");
        assert_eq!(
            fs::symlink_metadata(&umask_dir).unwrap().mode() & 0o777,
            0o700
        );
    }
}
