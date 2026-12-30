use std::fs;
use std::io;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use vix_core::{
    Buffer, DaemonBindOutcome, DaemonServer, WorkspaceHub, discover_git_workspace_root,
    ensure_secure_socket_parent, expand_tilde, resolve_default_socket_path,
};
use vix_tui::{
    AttachOptions, ClientExitOutcome, connect_to_daemon_with_backoff, query_daemon_sessions,
    request_kill_server, run_attached_client,
};

use crate::{canonicalize_or_self, is_ephemeral_git_file, resolve_against_cwd};

const AUTO_SPAWN_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const SHUTDOWN_UNLINK_TIMEOUT: Duration = Duration::from_secs(1);
const SHUTDOWN_POLL_INTERVAL: Duration = Duration::from_millis(5);

pub const ATTACH_HELP: &str = "vix attach - Attach TUI client to a running vixd session daemon

USAGE:
    vix attach [OPTIONS] [WORKSPACE_PATH_OR_NAME]
    vix a [OPTIONS] [WORKSPACE_PATH_OR_NAME]

OPTIONS:
    --socket <PATH>  Connect to vixd Unix socket at PATH (default: VIX_SOCKET or XDG runtime)
    --log <PATH>     Write client JSONL flight telemetry to PATH
    -h, --help       Print this help message";

pub const LS_HELP: &str = "vix ls - List workspaces and live sessions in the running vixd daemon

USAGE:
    vix ls [OPTIONS]

OPTIONS:
    --json           Print machine-readable JSON status report
    --socket <PATH>  Query vixd Unix socket at PATH
    -h, --help       Print this help message";

pub const KILL_SERVER_HELP: &str = "vix kill-server - Stop the local vixd background session daemon

USAGE:
    vix kill-server [OPTIONS]

OPTIONS:
    -f, --force      Terminate even if workspaces have unsaved buffers or live sessions
    --socket <PATH>  Target vixd Unix socket at PATH
    -h, --help       Print this help message";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchMode {
    InProcess,
    DaemonAttach {
        target_workspace: Option<PathBuf>,
        open_files: Vec<PathBuf>,
        open_explorer_dir: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedCli {
    Help,
    Version,
    Skill,
    Update(Option<String>),
    DaemonServer {
        socket_path: Option<PathBuf>,
        log_path: Option<PathBuf>,
    },
    Attach {
        target: Option<String>,
        socket_path: Option<PathBuf>,
        log_path: Option<PathBuf>,
    },
    AttachHelp,
    ListSessions {
        json: bool,
        socket_path: Option<PathBuf>,
    },
    ListSessionsHelp,
    KillServer {
        force: bool,
        socket_path: Option<PathBuf>,
    },
    KillServerHelp,
    Editor {
        file_args: Vec<String>,
        no_daemon: bool,
        socket_path: Option<PathBuf>,
        log_path: Option<PathBuf>,
    },
}

pub fn usage_string() -> String {
    "Usage: vix [OPTIONS] [<path> ...]
       vix attach [OPTIONS] [<workspace>]
       vix ls [--json] [--socket <PATH>]
       vix kill-server [--force] [--socket <PATH>]
Options:
  -h, --help        Print help information
  -V, --version     Print version information
  --daemon          Run headless vixd background session daemon
  --no-daemon       Run standalone in-process without vixd
  --socket <PATH>   Override vixd Unix domain socket path
  --skill           Print bundled AI agent skill (SKILL.md)
  --update [VER]    Update vix to a specific version or latest
  --log <PATH>      Write JSONL telemetry to PATH"
        .to_string()
}

fn parse_path_opt<'a, I>(
    flag: &str,
    inline_val: Option<&str>,
    iter: &mut I,
    err_msg: &str,
) -> Result<PathBuf, (i32, String)>
where
    I: Iterator<Item = &'a String>,
{
    if let Some(v) = inline_val {
        if v.is_empty() {
            return Err((2, err_msg.to_string()));
        }
        return Ok(expand_tilde(Path::new(v)));
    }
    match iter.next() {
        Some(next) if !next.is_empty() && !next.starts_with('-') => {
            Ok(expand_tilde(Path::new(next)))
        }
        _ => {
            let _ = flag;
            Err((2, err_msg.to_string()))
        }
    }
}

fn parse_attach_subcommand<'a, I>(
    mut iter: I,
    mut socket_path: Option<PathBuf>,
    mut log_path: Option<PathBuf>,
) -> Result<ParsedCli, (i32, String)>
where
    I: Iterator<Item = &'a String>,
{
    let mut target: Option<String> = None;
    let mut after_dd = false;

    while let Some(arg) = iter.next() {
        if after_dd {
            if target.is_some() {
                return Err((
                    2,
                    format!("Too many arguments for `vix attach`\n\n{ATTACH_HELP}"),
                ));
            }
            target = Some(arg.clone());
            continue;
        }
        if arg == "--" {
            after_dd = true;
        } else if arg == "-h" || arg == "--help" {
            return Ok(ParsedCli::AttachHelp);
        } else if let Some(v) = arg.strip_prefix("--socket=") {
            socket_path = Some(parse_path_opt("--socket", Some(v), &mut iter, ATTACH_HELP)?);
        } else if arg == "--socket" {
            socket_path = Some(parse_path_opt("--socket", None, &mut iter, ATTACH_HELP)?);
        } else if let Some(v) = arg.strip_prefix("--log=") {
            log_path = Some(parse_path_opt("--log", Some(v), &mut iter, ATTACH_HELP)?);
        } else if arg == "--log" {
            log_path = Some(parse_path_opt("--log", None, &mut iter, ATTACH_HELP)?);
        } else if arg.starts_with('-') {
            return Err((
                2,
                format!("Unknown option for `vix attach`: {arg}\n\n{ATTACH_HELP}"),
            ));
        } else if target.is_none() {
            target = Some(arg.clone());
        } else {
            return Err((
                2,
                format!("Too many arguments for `vix attach`\n\n{ATTACH_HELP}"),
            ));
        }
    }

    Ok(ParsedCli::Attach {
        target,
        socket_path,
        log_path,
    })
}

fn parse_ls_subcommand<'a, I>(
    mut iter: I,
    mut socket_path: Option<PathBuf>,
) -> Result<ParsedCli, (i32, String)>
where
    I: Iterator<Item = &'a String>,
{
    let mut json = false;
    while let Some(arg) = iter.next() {
        if arg == "-h" || arg == "--help" {
            return Ok(ParsedCli::ListSessionsHelp);
        } else if arg == "--json" {
            json = true;
        } else if let Some(v) = arg.strip_prefix("--socket=") {
            socket_path = Some(parse_path_opt("--socket", Some(v), &mut iter, LS_HELP)?);
        } else if arg == "--socket" {
            socket_path = Some(parse_path_opt("--socket", None, &mut iter, LS_HELP)?);
        } else {
            return Err((
                2,
                format!("Unknown argument for `vix ls`: {arg}\n\n{LS_HELP}"),
            ));
        }
    }
    Ok(ParsedCli::ListSessions { json, socket_path })
}

fn parse_kill_server_subcommand<'a, I>(
    mut iter: I,
    mut socket_path: Option<PathBuf>,
) -> Result<ParsedCli, (i32, String)>
where
    I: Iterator<Item = &'a String>,
{
    let mut force = false;
    while let Some(arg) = iter.next() {
        if arg == "-h" || arg == "--help" {
            return Ok(ParsedCli::KillServerHelp);
        } else if arg == "-f" || arg == "--force" {
            force = true;
        } else if let Some(v) = arg.strip_prefix("--socket=") {
            socket_path = Some(parse_path_opt(
                "--socket",
                Some(v),
                &mut iter,
                KILL_SERVER_HELP,
            )?);
        } else if arg == "--socket" {
            socket_path = Some(parse_path_opt(
                "--socket",
                None,
                &mut iter,
                KILL_SERVER_HELP,
            )?);
        } else {
            return Err((
                2,
                format!("Unknown argument for `vix kill-server`: {arg}\n\n{KILL_SERVER_HELP}"),
            ));
        }
    }
    Ok(ParsedCli::KillServer { force, socket_path })
}

pub fn parse_main_args(
    args: &[String],
    vix_log_env: Option<&str>,
) -> Result<ParsedCli, (i32, String)> {
    let usage = usage_string();
    let mut log_path = vix_log_env
        .filter(|p| !p.is_empty())
        .map(|p| expand_tilde(Path::new(p)));
    let mut socket_path: Option<PathBuf> = None;
    let mut daemon_mode = false;
    let mut no_daemon = false;
    let mut file_args: Vec<String> = Vec::new();
    let mut saw_any_token = false;

    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            for rest in iter {
                file_args.push(rest.clone());
            }
            break;
        } else if arg == "-h" || arg == "--help" {
            return Ok(ParsedCli::Help);
        } else if arg == "-V" || arg == "--version" {
            return Ok(ParsedCli::Version);
        } else if arg == "--skill" {
            if saw_any_token || iter.peek().is_some() {
                return Err((2, usage));
            }
            return Ok(ParsedCli::Skill);
        } else if let Some(v) = arg.strip_prefix("--update=") {
            if v.is_empty() {
                return Err((2, usage));
            }
            return Ok(ParsedCli::Update(Some(v.to_string())));
        } else if arg == "--update" {
            let ver = if let Some(peek) = iter.peek() {
                if !peek.starts_with('-') {
                    iter.next().cloned()
                } else {
                    None
                }
            } else {
                None
            };
            return Ok(ParsedCli::Update(ver));
        } else if arg == "--daemon" {
            daemon_mode = true;
        } else if arg == "--no-daemon" {
            no_daemon = true;
        } else if let Some(v) = arg.strip_prefix("--socket=") {
            socket_path = Some(parse_path_opt("--socket", Some(v), &mut iter, &usage)?);
        } else if arg == "--socket" {
            socket_path = Some(parse_path_opt("--socket", None, &mut iter, &usage)?);
        } else if let Some(v) = arg.strip_prefix("--log=") {
            log_path = Some(parse_path_opt("--log", Some(v), &mut iter, &usage)?);
        } else if arg == "--log" {
            log_path = Some(parse_path_opt("--log", None, &mut iter, &usage)?);
        } else if arg.starts_with('-') {
            return Err((2, usage));
        } else if file_args.is_empty() && !daemon_mode && !no_daemon {
            match arg.as_str() {
                "attach" | "a" => return parse_attach_subcommand(iter, socket_path, log_path),
                "ls" => return parse_ls_subcommand(iter, socket_path),
                "kill-server" => return parse_kill_server_subcommand(iter, socket_path),
                _ => file_args.push(arg.clone()),
            }
        } else {
            file_args.push(arg.clone());
        }
        saw_any_token = true;
    }

    if daemon_mode && no_daemon {
        return Err((2, usage));
    }
    if daemon_mode {
        if !file_args.is_empty() {
            return Err((2, usage));
        }
        return Ok(ParsedCli::DaemonServer {
            socket_path,
            log_path,
        });
    }

    Ok(ParsedCli::Editor {
        file_args,
        no_daemon,
        socket_path,
        log_path,
    })
}

pub fn classify_launch_mode(file_args: &[String], no_daemon: bool, cwd: &Path) -> LaunchMode {
    if no_daemon {
        return LaunchMode::InProcess;
    }

    if file_args.is_empty() {
        let canon_cwd = canonicalize_or_self(cwd);
        let ws_root = discover_git_workspace_root(&canon_cwd).unwrap_or(canon_cwd);
        return LaunchMode::DaemonAttach {
            target_workspace: Some(ws_root),
            open_files: Vec::new(),
            open_explorer_dir: None,
        };
    }

    if file_args.len() == 1 {
        let resolved = resolve_against_cwd(&file_args[0], cwd);
        if is_ephemeral_git_file(&resolved) {
            return LaunchMode::InProcess;
        }
        if resolved.is_dir() {
            let canon_dir = canonicalize_or_self(&resolved);
            let ws_root =
                discover_git_workspace_root(&canon_dir).unwrap_or_else(|| canon_dir.clone());
            return LaunchMode::DaemonAttach {
                target_workspace: Some(ws_root),
                open_files: Vec::new(),
                open_explorer_dir: Some(canon_dir),
            };
        }
        return LaunchMode::InProcess;
    }

    let resolved_files: Vec<PathBuf> = file_args
        .iter()
        .map(|arg| resolve_against_cwd(arg, cwd))
        .collect();
    if resolved_files.iter().any(|p| is_ephemeral_git_file(p)) {
        return LaunchMode::InProcess;
    }

    let anchor_dir = resolved_files
        .first()
        .and_then(|p| p.parent())
        .filter(|d| !d.as_os_str().is_empty())
        .map(canonicalize_or_self)
        .unwrap_or_else(|| canonicalize_or_self(cwd));
    let ws_root = discover_git_workspace_root(&anchor_dir)
        .or_else(|| discover_git_workspace_root(cwd))
        .unwrap_or_else(|| canonicalize_or_self(cwd));

    LaunchMode::DaemonAttach {
        target_workspace: Some(ws_root),
        open_files: resolved_files,
        open_explorer_dir: None,
    }
}

pub fn resolve_socket_path(cli_socket: Option<&Path>) -> PathBuf {
    cli_socket
        .map(expand_tilde)
        .unwrap_or_else(resolve_default_socket_path)
}

pub fn format_detach_banner(
    workspace_count: usize,
    live_session_count: usize,
    selected_socket: &std::path::Path,
    default_socket: &std::path::Path,
) -> String {
    if selected_socket == default_socket {
        format!(
            "[detached from vixd · {workspace_count} workspace(s), {live_session_count} active session(s) — run 'vix attach' to resume]"
        )
    } else {
        let sock_str = selected_socket.to_string_lossy();
        let safe = sock_str
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:@=-".contains(c));
        let quoted = if safe && !sock_str.contains(' ') {
            sock_str.to_string()
        } else {
            format!("'{}'", sock_str.replace("'", "'\''"))
        };
        format!(
            "[detached from vixd · {workspace_count} workspace(s), {live_session_count} active session(s) — run 'vix --socket {} attach' to resume]",
            quoted
        )
    }
}
pub fn prevalidate_attach_files(open_files: &[PathBuf]) -> Result<(), String> {
    for path in open_files {
        if path.is_dir() {
            return Err(format!("'{}' is a directory", path.display()));
        }
        Buffer::open_or_new(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn spawn_background_daemon(
    socket_path: &Path,
    log_path: Option<&Path>,
    initial_cwd: Option<&Path>,
) -> io::Result<()> {
    ensure_secure_socket_parent(socket_path)?;

    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    if let Some(dir) = initial_cwd.filter(|d| d.is_dir()) {
        cmd.current_dir(dir);
    }
    cmd.arg("--daemon")
        .arg("--socket")
        .arg(socket_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(log) = log_path {
        cmd.arg("--log").arg(log);
    }

    let mut child = cmd.spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn wait_for_socket_unlink(socket_path: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match fs::symlink_metadata(socket_path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            _ => thread::sleep(SHUTDOWN_POLL_INTERVAL),
        }
    }
}

fn active_version_mismatch_error(daemon_version: &str, detail: &str) -> String {
    format!(
        "vixd v{daemon_version} is running active sessions ({detail}); finish & run 'vix kill-server' to upgrade daemon, or run 'vix --no-daemon'"
    )
}

pub fn recover_from_version_mismatch<F>(
    socket_path: &Path,
    daemon_version: &str,
    has_live_state: bool,
    reason: &str,
    daemon_instance_id: Option<&str>,
    spawn_daemon: F,
) -> Result<UnixStream, String>
where
    F: FnOnce(&Path) -> io::Result<()>,
{
    if has_live_state {
        return Err(active_version_mismatch_error(daemon_version, reason));
    }

    match vix_tui::client::request_kill_server_matching(socket_path, false, daemon_instance_id) {
        Ok(Some((false, msg))) if msg == "daemon_instance_mismatch" => {
            // Daemon is already upgraded and has a different instance id, just connect.
        }
        Ok(Some((false, msg))) => return Err(active_version_mismatch_error(daemon_version, &msg)),
        Err(err) => {
            return Err(format!(
                "failed stopping idle vixd v{daemon_version} during upgrade: {err}"
            ));
        }
        Ok(Some((true, _))) | Ok(None) => {
            wait_for_socket_unlink(socket_path, SHUTDOWN_UNLINK_TIMEOUT);
            spawn_daemon(socket_path).map_err(|e| format!("failed spawning upgraded vixd: {e}"))?;
        }
    }

    connect_to_daemon_with_backoff(socket_path, AUTO_SPAWN_CONNECT_TIMEOUT).map_err(|e| {
        format!(
            "failed connecting to upgraded vixd at '{}': {e}",
            socket_path.display()
        )
    })
}

pub fn run_daemon_server<F>(socket_path: PathBuf, build_hub: F) -> Result<(), (i32, String)>
where
    F: FnOnce() -> Result<WorkspaceHub, String>,
{
    let outcome =
        DaemonServer::try_bind_with(socket_path, || build_hub().map_err(io::Error::other))
            .map_err(|e| (1, format!("vixd: {e}")))?;

    match outcome {
        DaemonBindOutcome::AlreadyRunning => Ok(()),
        DaemonBindOutcome::Bound(mut server) => server.run().map_err(|e| (1, format!("vixd: {e}"))),
    }
}

pub fn run_ls(socket_path: &Path, json: bool) -> Result<String, (i32, String)> {
    let report_opt = query_daemon_sessions(socket_path).map_err(|e| (1, format!("vix ls: {e}")))?;

    match report_opt {
        None => {
            if json {
                serde_json::to_string_pretty(&serde_json::json!({
                    "running": false,
                    "socket_path": socket_path,
                }))
                .map_err(|e| (1, format!("vix ls: {e}")))
            } else {
                Ok("No vixd server running.".to_string())
            }
        }
        Some(report) => {
            if json {
                let mut fields =
                    match serde_json::to_value(&report).map_err(|e| (1, format!("vix ls: {e}")))? {
                        serde_json::Value::Object(m) => m,
                        _ => serde_json::Map::new(),
                    };
                let mut out = serde_json::Map::with_capacity(fields.len() + 1);
                out.insert("running".to_string(), serde_json::Value::Bool(true));
                out.append(&mut fields);
                serde_json::to_string_pretty(&serde_json::Value::Object(out))
                    .map_err(|e| (1, format!("vix ls: {e}")))
            } else {
                let mut out = format!(
                    "vixd v{} (pid {}) · {} attached client(s) · {}",
                    report.binary_version,
                    report.pid,
                    report.attached_clients,
                    report.socket_path.display()
                );
                if report.workspaces.is_empty() {
                    out.push_str("\n  (no workspaces)");
                } else {
                    for ws in &report.workspaces {
                        let (marker, status) = if ws.is_active {
                            ('*', "active")
                        } else if ws.is_open {
                            ('+', "parked")
                        } else {
                            ('-', "cold")
                        };
                        let urgent = if ws.urgent_agent_count > 0 {
                            format!(" ({} urgent)", ws.urgent_agent_count)
                        } else {
                            String::new()
                        };
                        out.push_str(&format!(
                            "\n  {marker} {} [{status}]  tabs: {}  dirty: {}  agents: {}{urgent}  terms: {}  ({})",
                            ws.name,
                            ws.tab_count,
                            ws.dirty_buffer_count,
                            ws.live_agent_count,
                            ws.live_terminal_count,
                            vix_core::workspace_hub::short_tilde_path(&ws.root_dir),
                        ));
                    }
                }
                Ok(out)
            }
        }
    }
}

pub fn run_kill_server(socket_path: &Path, force: bool) -> Result<String, (i32, String)> {
    let ack = request_kill_server(socket_path, force)
        .map_err(|e| (1, format!("vix kill-server: {e}")))?;

    match ack {
        None => Ok("No vixd server running.".to_string()),
        Some((false, msg)) => Err((1, format!("vix kill-server: {msg}"))),
        Some((true, msg)) => {
            wait_for_socket_unlink(socket_path, SHUTDOWN_UNLINK_TIMEOUT);
            Ok(msg)
        }
    }
}

fn handle_client_exit(
    outcome: ClientExitOutcome,
    socket_path: &Path,
) -> Result<Option<String>, (i32, String)> {
    match outcome {
        ClientExitOutcome::Detached {
            workspace_count,
            live_session_count,
        } => Ok(Some(format_detach_banner(
            workspace_count,
            live_session_count,
            socket_path,
            &resolve_socket_path(None),
        ))),
        ClientExitOutcome::SessionEnded => Ok(None),
        ClientExitOutcome::ConnectionLost(reason) => {
            Err((1, format!("vix: lost connection to vixd: {reason}")))
        }
        ClientExitOutcome::Rejected {
            binary_version,
            reason,
            ..
        } => Err((1, active_version_mismatch_error(&binary_version, &reason))),
    }
}

fn attach_with_version_recovery(
    stream: UnixStream,
    socket_path: &Path,
    opts: AttachOptions,
) -> Result<Option<String>, (i32, String)> {
    let first =
        run_attached_client(stream, opts.clone()).map_err(|e| (1, format!("vix error: {e}")))?;

    match first {
        ClientExitOutcome::Rejected {
            binary_version,
            has_live_state,
            reason,
            daemon_instance_id,
            ..
        } => {
            let log_for_spawn = opts.log_path.clone();
            let upgraded_stream = recover_from_version_mismatch(
                socket_path,
                &binary_version,
                has_live_state,
                &reason,
                daemon_instance_id.as_deref(),
                |sock| spawn_background_daemon(sock, log_for_spawn.as_deref(), None),
            )
            .map_err(|msg| (1, format!("vix: {msg}")))?;

            let second = run_attached_client(upgraded_stream, opts)
                .map_err(|e| (1, format!("vix error: {e}")))?;
            handle_client_exit(second, socket_path)
        }
        other => handle_client_exit(other, socket_path),
    }
}

pub fn run_attach_subcommand(
    socket_path: &Path,
    target: Option<String>,
    cwd: &Path,
    log_path: Option<PathBuf>,
) -> Result<Option<String>, (i32, String)> {
    let stream = match connect_to_daemon_with_backoff(socket_path, Duration::ZERO) {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err((
                1,
                format!(
                    "No vixd server running (socket: {}). Run 'vix' to start one.",
                    socket_path.display()
                ),
            ));
        }
        Err(e) => return Err((1, format!("vix attach: {e}"))),
    };

    let opts = AttachOptions {
        launch_cwd: cwd.to_path_buf(),
        target_workspace: target.map(PathBuf::from),
        open_files: Vec::new(),
        open_explorer_dir: None,
        log_path,
    };
    attach_with_version_recovery(stream, socket_path, opts)
}

pub fn run_auto_spawn_and_attach(
    socket_path: &Path,
    cwd: &Path,
    target_workspace: Option<PathBuf>,
    open_files: Vec<PathBuf>,
    open_explorer_dir: Option<PathBuf>,
    log_path: Option<PathBuf>,
) -> Result<Option<String>, (i32, String)> {
    if let Err(err) = prevalidate_attach_files(&open_files) {
        return Err((1, format!("vix: {err}")));
    }

    let stream = match connect_to_daemon_with_backoff(socket_path, Duration::ZERO) {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            spawn_background_daemon(
                socket_path,
                log_path.as_deref(),
                target_workspace.as_deref(),
            )
            .map_err(|spawn_err| (1, format!("vix: failed to start vixd: {spawn_err}")))?;
            connect_to_daemon_with_backoff(socket_path, AUTO_SPAWN_CONNECT_TIMEOUT).map_err(
                |conn_err| {
                    (
                        1,
                        format!(
                            "vix: failed connecting to vixd at '{}': {conn_err}",
                            socket_path.display()
                        ),
                    )
                },
            )?
        }
        Err(e) => return Err((1, format!("vix: {e}"))),
    };

    let opts = AttachOptions {
        launch_cwd: cwd.to_path_buf(),
        target_workspace,
        open_files,
        open_explorer_dir,
        log_path,
    };
    attach_with_version_recovery(stream, socket_path, opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vix_core::{
        AppState, Buffer, ClientToDaemon, Config, DaemonBindOutcome, DaemonServer, DaemonToClient,
        KeyCode, KeyEvent, WorkspaceHub, read_ipc_message, write_ipc_message,
    };
    use vix_tui::query_daemon_sessions;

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
            let path = base.join(format!("vxdc_{tag}_{}_{seq}", std::process::id()));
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

    fn make_hub(ws_dir: &Path, dirty: bool) -> WorkspaceHub {
        fs::create_dir_all(ws_dir).unwrap();
        let file = ws_dir.join("lib.rs");
        fs::write(&file, "pub fn v() {}\n").unwrap();
        let (buf, _) = Buffer::open_or_new(&file).unwrap();
        let state = AppState::new_in(ws_dir.to_path_buf(), vec![buf], &Config::default());
        let mut hub = WorkspaceHub::from_single(state);
        if dirty {
            hub.handle_key(KeyEvent::plain(KeyCode::Char('i')));
            hub.handle_key(KeyEvent::plain(KeyCode::Char('x')));
            hub.handle_key(KeyEvent::plain(KeyCode::Esc));
        }
        hub
    }

    #[test]
    fn version_mismatch_auto_restarts_clean_daemon_and_preserves_dirty_daemon() {
        assert_eq!(
            format_detach_banner(2, 1, Path::new("/def"), Path::new("/def")),
            "[detached from vixd · 2 workspace(s), 1 active session(s) — run 'vix attach' to resume]"
        );

        // 1. Clean daemon (`has_live_state == false`): sends `request_kill_server(..., false)`,
        // waits for shutdown, invokes respawn callback, and connects to the upgraded daemon.
        let tmp_clean = ShortTempDir::new("vm1");
        let sock_clean = tmp_clean.path().join("run").join("vixd.sock");
        let ws_clean = tmp_clean.path().join("ws_clean");

        let server1 = match DaemonServer::bind(sock_clean.clone(), make_hub(&ws_clean, false))
            .expect("bind clean server1")
        {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        let handle1 = server1.spawn_in_thread();

        let mut handle2_slot = None;
        let ws_clean_respawn = ws_clean.clone();
        let mut stream = recover_from_version_mismatch(
            &sock_clean,
            "0.7.9",
            false,
            "binary version mismatch (client=v0.8.0, daemon=v0.7.9)",
            None,
            |sock| {
                let srv2 =
                    DaemonServer::bind(sock.to_path_buf(), make_hub(&ws_clean_respawn, false))?;
                match srv2 {
                    DaemonBindOutcome::Bound(s) => {
                        handle2_slot = Some(s.spawn_in_thread());
                        Ok(())
                    }
                    DaemonBindOutcome::AlreadyRunning => Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        "old daemon still bound",
                    )),
                }
            },
        )
        .expect("clean daemon version mismatch must auto-restart and connect");

        handle1
            .join()
            .expect("server1 exited cleanly after request_kill_server");
        write_ipc_message(&mut stream, &ClientToDaemon::ListSessions).unwrap();
        assert!(matches!(
            read_ipc_message::<_, DaemonToClient>(&mut stream).unwrap(),
            Some(DaemonToClient::SessionsReport(_))
        ));
        drop(stream);
        let handle2 = handle2_slot.expect("respawn callback must have started server2");
        handle2.shutdown();
        handle2.join().unwrap();

        // 2. Dirty daemon (`has_live_state == true`): returns actionable error WITHOUT calling
        // respawn and WITHOUT stopping the live daemon.
        let tmp_dirty = ShortTempDir::new("vm2");
        let sock_dirty = tmp_dirty.path().join("run").join("vixd.sock");
        let ws_dirty = tmp_dirty.path().join("ws_dirty");

        let server_dirty = match DaemonServer::bind(sock_dirty.clone(), make_hub(&ws_dirty, true))
            .expect("bind dirty server")
        {
            DaemonBindOutcome::Bound(s) => s,
            DaemonBindOutcome::AlreadyRunning => panic!("unexpected AlreadyRunning"),
        };
        let handle_dirty = server_dirty.spawn_in_thread();

        let mut respawn_called = false;
        let err = recover_from_version_mismatch(
            &sock_dirty,
            "0.7.9",
            true,
            "ws_dirty (1 unsaved buffer(s))",
            None,
            |_| {
                respawn_called = true;
                Ok(())
            },
        )
        .expect_err("dirty daemon must NOT be restarted on version mismatch");
        assert!(
            !respawn_called,
            "respawn must not run when has_live_state is true"
        );
        assert!(err.contains("0.7.9"), "err={err}");
        assert!(err.contains("vix kill-server"), "err={err}");
        assert!(err.contains("vix --no-daemon"), "err={err}");

        // TOCTOU race check: even if `has_live_state` was reported false just before buffer dirtied,
        // `request_kill_server(..., false)` refuses and preserves the dirty daemon!
        let err_race =
            recover_from_version_mismatch(&sock_dirty, "0.7.9", false, "stale", None, |_| {
                respawn_called = true;
                Ok(())
            })
            .expect_err("non-force KillServer must refuse if daemon became dirty");
        assert!(!respawn_called);
        assert!(err_race.contains("vix kill-server"), "err_race={err_race}");

        let still_alive = query_daemon_sessions(&sock_dirty)
            .expect("query dirty daemon")
            .expect("dirty daemon must still be running");
        assert_eq!(still_alive.workspaces[0].dirty_buffer_count, 1);

        handle_dirty.shutdown();
        handle_dirty.join().unwrap();
    }
}
