pub mod protocol;
pub mod server;

pub use protocol::{
    ClientToDaemon, DAEMON_PROTOCOL_VERSION, DaemonLockGuard, DaemonStatusReport, DaemonToClient,
    DaemonWorkspaceSummary, IpcReadBuffer, MAX_IPC_FRAME_BYTES, MAX_UNIX_SOCKET_PATH_BYTES,
    current_effective_uid, encode_ipc_frame, ensure_secure_socket_parent, lock_path_for_socket,
    read_ipc_message, resolve_default_socket_path, resolve_socket_path_with,
    try_current_effective_uid, verify_secure_socket_for_connect, write_ipc_message,
};
pub use server::{DaemonBindOutcome, DaemonServer, DaemonServerHandle};
