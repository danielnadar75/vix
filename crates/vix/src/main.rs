use std::env;
use std::path::{Path, PathBuf};
use std::process;
use vix_core::{
    AppState, Buffer, Config, MessageKind, WorkspaceHub, default_workspaces_store_path,
    discover_git_workspace_root, expand_tilde,
};

mod daemon_cli;
mod hook_cli;
mod review_cli;
mod update;

const SKILL_MD: &str = include_str!("../../../skills/vix/SKILL.md");

fn print_help() {
    println!(
        "vix {} — Vi eXpress, a modern Vim-native TUI editor built in Rust

USAGE:
    vix [OPTIONS] [FILE ... | DIRECTORY]
    vix attach [OPTIONS] [WORKSPACE]   (alias: vix a)
    vix ls [--json] [--socket <PATH>]
    vix kill-server [--force | -f] [--socket <PATH>]

OPTIONS:
    -h, --help       Print help information
    -V, --version    Print version information
    --daemon         Run headless vixd background session daemon
    --no-daemon      Run standalone in-process without vixd
    --socket <PATH>  Override vixd Unix domain socket path (or VIX_SOCKET)
    --skill          Print bundled AI agent skill (skills/vix/SKILL.md) to stdout
    --log <PATH>     Enable JSONL telemetry logging to PATH (or VIX_LOG)

ESSENTIAL KEYS:
    i / a / o / Esc  Insert mode variants and exit
    hjkl / w / b / {{}} / gg / G
                     Motions and navigation
    v / V / Ctrl+v   Visual, Visual-Line, Visual-Block
    d / c / y / p / u / Ctrl+r / .
                     Operators, undo/redo, repeat
    / / ? / * / # / n / N
                     Search forward/backward

TASK TABS, SPLIT BLOCKS & BUFFERS:
    <leader>c / :tabnew [path]
                     New Task Tab (:tabe, :tabedit aliases; Row 0 click selects)
    <leader>T / :tabterm [cmd] / :tabagent [cmd]
                     New Task Tab running a terminal or AI agent
    <leader>1..9, <leader>h/l, gt/gT, ]t/[t
                     Switch Task Tabs (:tabc[!], :tabo[!], :tabr [name])
    :sp, :vsp, Ctrl+h/j/k/l, Ctrl+w h/j/k/l/v/s/q/o/T
                     Split Blocks (Ctrl+w T breaks Block to new Task Tab)
    <leader>z, Ctrl+w z
                     Toggle Block Zoom inside the current Task Tab
    Ctrl+w > / < / + / - / =
                     Resize or equalize Split Blocks (or drag dividers with mouse)
    ]b / [b, <leader>b / <leader>fb, Ctrl+^ / :b#, :e, :bn, :bp, :bd, :ls
                     Per-Block buffer switching & alternate buffer
    <leader>v / s / q, <leader>ff / fb / fw
                     Split shortcuts and Fuzzy Picker (files / buffers / workspaces)
    <leader>e, :Ex, vix <dir>
                     Open file explorer (vix <file> launches in-process Pure Editor mode)
    <leader>g, :Git  Open Git Paired Workbench
    <leader>t, :term / :vterm / :sterm / :agent
                     Open PTY terminal or AI agent buffer (Ctrl+Space: copy mode, c: comment)
    <leader>w        Toggle Workspaces sidebar (a: add, w: worktree, r: rename, p: pin, x: remove)
    <leader>fw, :ws  Open Workspaces fuzzy picker (]w/[w: cycle)
    <leader>a, :Agents
                     Toggle Global Agent Inbox (Tab: all/current WS scope)
    <leader>D, :detach (:det)
                     Detach client while workspaces, PTYs/agents, and buffers keep running in vixd
    :kill-server[!]  Stop background vixd daemon from inside the editor (:killserver[!])
    :tabs all|files|agents|terms
                     Filter tabline by buffer kind (Tab filters <leader>fb picker)

OPTIONS & HELP:
    :set rnu         Enable relative line numbers
    :set nornu       Disable relative line numbers
    :set rnu!        Toggle relative line numbers
    :set wrap        Enable text wrapping
    :colo            Change color scheme
    :reload          Reload configuration
    :syntax on|off|toggle
                     Enable, disable, or toggle syntax highlighting
    :help [topic]    Open built-in help (supports Tab completion; try :help daemon)
    :h [topic]       Alias for :help
    :perf            Open performance telemetry buffer
    --update [VER]   Update vix to a specific version or latest
    attach [WS]      Attach to running vixd daemon (`vix a`, `<leader>D` / `:detach` to detach)
    ls [--json]      List running vixd workspaces, dirty buffers, and live sessions
    kill-server      Stop running vixd daemon (`--force` / `-f` to terminate active sessions)
    review ...       Manage file & terminal review comments (run `vix review help`)
    hook ...         Emit OSC 7501/7577 agent hooks (run `vix hook --help`)

CONFIGURATION (~/.vixrc):
    leader = \" \"
    relative_number = true
    syntax = true
    log_path = \"\"

MANUAL:
    man ./man/vix.1 (or man vix once installed)",
        env!("CARGO_PKG_VERSION")
    );
}

pub(crate) fn is_ephemeral_git_file(path: &Path) -> bool {
    let mut in_git_dir = false;
    for comp in path.components() {
        if comp.as_os_str() == ".git" {
            in_git_dir = true;
            break;
        }
    }
    if in_git_dir {
        return true;
    }
    matches!(
        path.file_name().and_then(|n| n.to_str()),
        Some("COMMIT_EDITMSG" | "MERGE_MSG" | "SQUASH_MSG" | "TAG_EDITMSG" | "git-rebase-todo")
    )
}

pub(crate) fn canonicalize_or_self(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub(crate) fn resolve_against_cwd(arg: &str, cwd: &Path) -> PathBuf {
    let expanded = expand_tilde(Path::new(arg));
    if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    }
}

fn build_startup_hub_in(
    file_args: &[String],
    cwd: &Path,
    config: &Config,
    store_path: Option<PathBuf>,
) -> Result<(WorkspaceHub, usize), String> {
    if file_args.len() == 1 {
        let resolved = resolve_against_cwd(&file_args[0], cwd);
        if resolved.is_dir() {
            let canon_dir = canonicalize_or_self(&resolved);
            let root_dir =
                discover_git_workspace_root(&canon_dir).unwrap_or_else(|| canon_dir.clone());
            let mut state = AppState::new_in(root_dir, vec![Buffer::empty()], config);
            let _ = state.dispatch(vix_core::Command::OpenExplorerAt(canon_dir));
            return Ok((
                WorkspaceHub::open_startup(state, config.clone(), store_path, true),
                0,
            ));
        }
    }

    let mut buffers = Vec::new();
    let mut new_buffers_count = 0usize;
    let mut resolved_paths = Vec::new();

    if file_args.is_empty() {
        buffers.push(Buffer::empty());
    } else {
        for arg in file_args {
            let resolved = resolve_against_cwd(arg, cwd);
            match Buffer::open_or_new(&resolved) {
                Ok((buf, is_new)) => {
                    if is_new && file_args.len() == 1 {
                        new_buffers_count += 1;
                    }
                    buffers.push(buf);
                    resolved_paths.push(resolved);
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    let anchor_dir = resolved_paths
        .first()
        .and_then(|p| p.parent())
        .filter(|d| !d.as_os_str().is_empty())
        .map(canonicalize_or_self)
        .unwrap_or_else(|| canonicalize_or_self(cwd));
    let git_root =
        discover_git_workspace_root(&anchor_dir).or_else(|| discover_git_workspace_root(cwd));
    let has_ephemeral_git_file = resolved_paths.iter().any(|p| is_ephemeral_git_file(p));
    let persist_startup = git_root.is_some() && !has_ephemeral_git_file;
    let root_dir = git_root.unwrap_or_else(|| canonicalize_or_self(cwd));

    let mut state = AppState::new_in(root_dir, buffers, config);
    if file_args.len() == 1 {
        state.single_file_launch = true;
        state.sidebar = vix_core::SidebarKind::None;
        state.explorer.visible = false;
        if !config.tabline_explicit {
            state.tabline = false;
        }
    }
    Ok((
        WorkspaceHub::open_startup(state, config.clone(), store_path, persist_startup),
        new_buffers_count,
    ))
}

fn build_startup_hub(
    file_args: &[String],
    config: &Config,
    store_path: Option<PathBuf>,
) -> Result<(WorkspaceHub, usize), String> {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    build_startup_hub_in(file_args, &cwd, config, store_path)
}

#[cfg(test)]
fn build_startup_state(file_args: &[String], config: &Config) -> Result<AppState, String> {
    if file_args.len() == 1 {
        let path = Path::new(&file_args[0]);
        if path.is_dir() {
            let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            let mut state = AppState::from_buffers(vec![Buffer::empty()], config);
            let _ = state.dispatch(vix_core::Command::OpenExplorerAt(canonical));
            return Ok(state);
        }
    }

    let mut buffers = Vec::new();
    if file_args.is_empty() {
        buffers.push(Buffer::empty());
    } else {
        for arg in file_args {
            match Buffer::open_or_new(Path::new(arg)) {
                Ok((buf, _is_new)) => buffers.push(buf),
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    Ok(AppState::from_buffers(buffers, config))
}

fn main() {
    let raw_args: Vec<String> = env::args().collect();
    if raw_args.len() > 1 && raw_args[1] == "hook" {
        let hook_args = &raw_args[2..];
        match hook_cli::run_hook_cli(hook_args) {
            Ok(()) => process::exit(0),
            Err((code, msg)) => {
                if !msg.is_empty() {
                    eprintln!("{}", msg);
                }
                process::exit(code);
            }
        }
    }

    if raw_args.len() > 1 && raw_args[1] == "review" {
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let review_args = &raw_args[2..];
        match review_cli::run_review_cli(review_args, &cwd) {
            Ok(output) => {
                if !output.is_empty() {
                    println!("{}", output);
                }
                process::exit(0);
            }
            Err((code, msg)) => {
                if !msg.is_empty() {
                    eprintln!("{}", msg);
                }
                process::exit(code);
            }
        }
    }

    let vix_log_env = env::var("VIX_LOG").ok();
    let parsed = match daemon_cli::parse_main_args(&raw_args[1..], vix_log_env.as_deref()) {
        Ok(p) => p,
        Err((code, msg)) => {
            if !msg.is_empty() {
                eprintln!("{msg}");
            }
            process::exit(code);
        }
    };

    match parsed {
        daemon_cli::ParsedCli::Help => {
            print_help();
            process::exit(0);
        }
        daemon_cli::ParsedCli::Version => {
            println!("vix {}", env!("CARGO_PKG_VERSION"));
            process::exit(0);
        }
        daemon_cli::ParsedCli::Skill => {
            print!("{}", SKILL_MD);
            process::exit(0);
        }
        daemon_cli::ParsedCli::Update(ver) => match update::run_update(ver.as_deref()) {
            Ok(msg) => {
                println!("{msg}");
                process::exit(0);
            }
            Err(e) => {
                eprintln!("vix update error: {e}");
                process::exit(1);
            }
        },
        daemon_cli::ParsedCli::AttachHelp => {
            println!("{}", daemon_cli::ATTACH_HELP);
            process::exit(0);
        }
        daemon_cli::ParsedCli::ListSessionsHelp => {
            println!("{}", daemon_cli::LS_HELP);
            process::exit(0);
        }
        daemon_cli::ParsedCli::KillServerHelp => {
            println!("{}", daemon_cli::KILL_SERVER_HELP);
            process::exit(0);
        }
        daemon_cli::ParsedCli::DaemonServer {
            socket_path,
            log_path,
        } => {
            let sock = daemon_cli::resolve_socket_path(socket_path.as_deref());
            let res = daemon_cli::run_daemon_server(sock, || {
                let config_res = Config::load_default();
                let config = match &config_res {
                    Ok(c) => c.clone(),
                    Err(_) => Config::default(),
                };
                let effective_log = log_path.clone().or_else(|| config.log_path.clone());
                let (mut hub, _) =
                    build_startup_hub(&[], &config, default_workspaces_store_path())?;
                hub.mark_daemon_bootstrap();
                hub.active_mut().log_path = effective_log.as_ref().map(|p| p.display().to_string());
                if let Err(e) = config_res {
                    hub.active_mut().set_message(
                        MessageKind::Error,
                        format!("~/.vixrc error (using default leader): {e}"),
                    );
                }
                Ok(hub)
            });
            match res {
                Ok(()) => process::exit(0),
                Err((code, msg)) => {
                    if !msg.is_empty() {
                        eprintln!("{msg}");
                    }
                    process::exit(code);
                }
            }
        }
        daemon_cli::ParsedCli::ListSessions { json, socket_path } => {
            let sock = daemon_cli::resolve_socket_path(socket_path.as_deref());
            match daemon_cli::run_ls(&sock, json) {
                Ok(out) => {
                    if !out.is_empty() {
                        println!("{out}");
                    }
                    process::exit(0);
                }
                Err((code, msg)) => {
                    if !msg.is_empty() {
                        eprintln!("{msg}");
                    }
                    process::exit(code);
                }
            }
        }
        daemon_cli::ParsedCli::KillServer { force, socket_path } => {
            let sock = daemon_cli::resolve_socket_path(socket_path.as_deref());
            match daemon_cli::run_kill_server(&sock, force) {
                Ok(out) => {
                    if !out.is_empty() {
                        println!("{out}");
                    }
                    process::exit(0);
                }
                Err((code, msg)) => {
                    if !msg.is_empty() {
                        eprintln!("{msg}");
                    }
                    process::exit(code);
                }
            }
        }
        daemon_cli::ParsedCli::Attach {
            target,
            socket_path,
            mut log_path,
        } => {
            if log_path.is_none()
                && let Ok(cfg) = Config::load_default()
            {
                log_path = cfg.log_path;
            }
            let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let sock = daemon_cli::resolve_socket_path(socket_path.as_deref());
            match daemon_cli::run_attach_subcommand(&sock, target, &cwd, log_path) {
                Ok(Some(banner)) => {
                    println!("{banner}");
                    process::exit(0);
                }
                Ok(None) => process::exit(0),
                Err((code, msg)) => {
                    if !msg.is_empty() {
                        eprintln!("{msg}");
                    }
                    process::exit(code);
                }
            }
        }
        daemon_cli::ParsedCli::Editor {
            file_args,
            no_daemon,
            socket_path,
            mut log_path,
        } => {
            let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            match daemon_cli::classify_launch_mode(&file_args, no_daemon, &cwd) {
                daemon_cli::LaunchMode::DaemonAttach {
                    target_workspace,
                    open_files,
                    open_explorer_dir,
                } => {
                    if log_path.is_none()
                        && let Ok(cfg) = Config::load_default()
                    {
                        log_path = cfg.log_path;
                    }
                    let sock = daemon_cli::resolve_socket_path(socket_path.as_deref());
                    match daemon_cli::run_auto_spawn_and_attach(
                        &sock,
                        &cwd,
                        target_workspace,
                        open_files,
                        open_explorer_dir,
                        log_path,
                    ) {
                        Ok(Some(banner)) => {
                            println!("{banner}");
                            process::exit(0);
                        }
                        Ok(None) => process::exit(0),
                        Err((code, msg)) => {
                            if !msg.is_empty() {
                                eprintln!("{msg}");
                            }
                            process::exit(code);
                        }
                    }
                }
                daemon_cli::LaunchMode::InProcess => {
                    let config_res = Config::load_default();
                    let config = match &config_res {
                        Ok(c) => c.clone(),
                        Err(_) => Config::default(),
                    };

                    if log_path.is_none() {
                        log_path = config.log_path.clone();
                    }

                    let (mut hub, new_buffers_count) = match build_startup_hub_in(
                        &file_args,
                        &cwd,
                        &config,
                        default_workspaces_store_path(),
                    ) {
                        Ok(res) => res,
                        Err(e) => {
                            eprintln!("vix: {e}");
                            process::exit(1);
                        }
                    };
                    hub.active_mut().log_path = log_path.as_ref().map(|p| p.display().to_string());

                    if let Err(e) = config_res {
                        hub.active_mut().set_message(
                            MessageKind::Error,
                            format!("~/.vixrc error (using default leader): {e}"),
                        );
                    } else if file_args.len() > 1 {
                        hub.active_mut().set_message(
                            MessageKind::Info,
                            format!("{} files loaded", file_args.len()),
                        );
                    } else if file_args.len() == 1 && new_buffers_count == 1 {
                        let name = hub.active().buffer.display_name();
                        hub.active_mut()
                            .set_message(MessageKind::Info, format!("\"{}\" [New]", name));
                    }

                    if let Err(e) = vix_tui::run_hub_with_log(hub, log_path.as_deref()) {
                        eprintln!("vix error: {e}");
                        process::exit(1);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vix_core::Mode;

    #[test]
    fn test_build_startup_state_dir() {
        let temp_dir = env::temp_dir();
        let config = Config::default();
        let state =
            build_startup_state(&[temp_dir.to_str().unwrap().to_string()], &config).unwrap();
        assert!(state.explorer.visible);
        assert_eq!(state.mode, Mode::Explorer);
        assert_eq!(
            state.explorer.root,
            temp_dir.canonicalize().unwrap_or(temp_dir)
        );
    }

    #[test]
    fn test_startup_root_normalization_and_hygiene() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = env::temp_dir().join(format!("vix_cli_ws_norm_{ts}"));
        let repo = base.join("repo");
        let sub = repo.join("crates").join("sub");
        let git_dir = repo.join(".git");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&git_dir).unwrap();
        let file_path = sub.join("lib.rs");
        std::fs::write(&file_path, "pub fn hi() {}\n").unwrap();
        let commit_msg = git_dir.join("COMMIT_EDITMSG");
        std::fs::write(&commit_msg, "feat: test\n").unwrap();

        let store_path = base.join("workspaces.json");
        let config = Config::default();

        // 1. Relative file from repo/crates/sub opens sub/lib.rs while normalizing root_dir to repo.
        let (hub, _new_count) = build_startup_hub_in(
            &["lib.rs".to_string()],
            &sub,
            &config,
            Some(store_path.clone()),
        )
        .unwrap();
        let canon_repo = repo.canonicalize().unwrap();
        assert_eq!(hub.active().root_dir, canon_repo);
        assert_eq!(
            hub.active()
                .buffer
                .path()
                .and_then(|p| p.canonicalize().ok()),
            Some(file_path.canonicalize().unwrap())
        );
        assert!(
            store_path.exists(),
            "normal repo startup should persist workspaces.json"
        );

        // 2. Ephemeral .git/COMMIT_EDITMSG must NOT touch workspaces.json.
        let store_path2 = base.join("workspaces_commit.json");
        let (hub2, _) = build_startup_hub_in(
            &[commit_msg.to_string_lossy().into_owned()],
            &repo,
            &config,
            Some(store_path2.clone()),
        )
        .unwrap();
        assert!(!store_path2.exists());
        assert_eq!(hub2.active().root_dir, canon_repo);

        // 3. Non-git ad-hoc file must NOT create/insert a new record in workspaces.json.
        let adhoc_dir = base.join("outside_git");
        std::fs::create_dir_all(&adhoc_dir).unwrap();
        let adhoc_file = adhoc_dir.join("notes.txt");
        std::fs::write(&adhoc_file, "scratch\n").unwrap();
        let store_path3 = base.join("workspaces_adhoc.json");
        let (_hub3, _) = build_startup_hub_in(
            &[adhoc_file.to_string_lossy().into_owned()],
            &adhoc_dir,
            &config,
            Some(store_path3.clone()),
        )
        .unwrap();
        assert!(
            !store_path3.exists(),
            "non-git ad-hoc file should not persist a new workspaces.json record"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_resolve_against_cwd_expands_tilde() {
        let cwd = Path::new("/some/cwd");
        let resolved = resolve_against_cwd("~/note.txt", cwd);
        let expected = expand_tilde(Path::new("~/note.txt"));
        assert_eq!(resolved, expected);
        assert!(!resolved.starts_with(cwd));
    }

    #[test]
    fn single_file_launch_hides_tabline_by_default_and_reveals_on_tabnew_while_dir_and_multi_file_keep_workbench_tabline()
     {
        let base = std::env::temp_dir().join(format!(
            "vix_single_file_launch_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let file_a = base.join("a.rs");
        let file_b = base.join("b.rs");
        std::fs::write(&file_a, "fn a() {}\n").unwrap();
        std::fs::write(&file_b, "fn b() {}\n").unwrap();

        let store_path = base.join("workspaces.json");

        // 1. Single file with default config -> Pure Editor mode (tabline hidden, no sidebar).
        let (mut hub, _) = build_startup_hub_in(
            &["a.rs".to_string()],
            &base,
            &Config::default(),
            Some(store_path.clone()),
        )
        .unwrap();
        assert!(hub.active().single_file_launch);
        assert!(!hub.active().tabline);
        assert_eq!(hub.active().sidebar, vix_core::SidebarKind::None);
        assert!(!hub.active().explorer.visible);

        // Dispatching TabNew reveals tabline.
        hub.active_mut()
            .dispatch(vix_core::Command::TabNew { path: None });
        assert!(hub.active().tabline);

        // Dispatching `:set tabline` on a single-file launch also reveals tabline.
        let (mut hub_set, _) = build_startup_hub_in(
            &["a.rs".to_string()],
            &base,
            &Config::default(),
            Some(store_path.clone()),
        )
        .unwrap();
        assert!(!hub_set.active().tabline);
        hub_set
            .active_mut()
            .dispatch(vix_core::Command::ExecuteExCommand("set tabline".into()));
        assert!(hub_set.active().tabline);

        // 2. Single file with explicit `tabline = true` keeps tabline visible.
        let explicit_cfg = Config {
            tabline: true,
            tabline_explicit: true,
            ..Config::default()
        };
        let (hub_explicit, _) = build_startup_hub_in(
            &["a.rs".to_string()],
            &base,
            &explicit_cfg,
            Some(store_path.clone()),
        )
        .unwrap();
        assert!(hub_explicit.active().single_file_launch);
        assert!(hub_explicit.active().tabline);

        // 3. No args, dir arg, and multi-file args keep workbench tabline.
        let (hub_empty, _) =
            build_startup_hub_in(&[], &base, &Config::default(), Some(store_path.clone())).unwrap();
        assert!(!hub_empty.active().single_file_launch);
        assert!(hub_empty.active().tabline);

        let (hub_dir, _) = build_startup_hub_in(
            &[".".to_string()],
            &base,
            &Config::default(),
            Some(store_path.clone()),
        )
        .unwrap();
        assert!(!hub_dir.active().single_file_launch);
        assert!(hub_dir.active().tabline);

        let (hub_multi, _) = build_startup_hub_in(
            &["a.rs".to_string(), "b.rs".to_string()],
            &base,
            &Config::default(),
            Some(store_path),
        )
        .unwrap();
        assert!(!hub_multi.active().single_file_launch);
        assert!(hub_multi.active().tabline);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cli_routing_classification_preserves_single_file_and_git_editor_in_process_bypass() {
        use crate::daemon_cli::{LaunchMode, ParsedCli, classify_launch_mode, parse_main_args};

        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let base_guard = TempDirGuard(
            std::env::temp_dir().join(format!("vix_cli_routing_test_{}", std::process::id())),
        );
        let base = &base_guard.0;
        let _ = std::fs::remove_dir_all(base);
        let repo = base.join("repo");
        let src_dir = repo.join("src");
        let git_dir = repo.join(".git");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&git_dir).unwrap();
        std::fs::write(repo.join("foo.rs"), "fn foo() {}\n").unwrap();
        std::fs::write(repo.join("a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(repo.join("b.rs"), "fn b() {}\n").unwrap();
        std::fs::write(git_dir.join("COMMIT_EDITMSG"), "feat: msg\n").unwrap();
        std::fs::write(repo.join("git-rebase-todo"), "pick deadbeef init\n").unwrap();

        let canon_repo = repo.canonicalize().unwrap();
        let canon_src = src_dir.canonicalize().unwrap();

        let route = |argv: &[&str]| -> LaunchMode {
            let owned: Vec<String> = argv.iter().map(|s| (*s).to_string()).collect();
            match parse_main_args(&owned, None).expect("parse_main_args ok") {
                ParsedCli::Editor {
                    file_args,
                    no_daemon,
                    ..
                } => classify_launch_mode(&file_args, no_daemon, &repo),
                other => panic!("expected ParsedCli::Editor for {argv:?}, got {other:?}"),
            }
        };

        // 1. Single-file & ephemeral Git editor invocations + `--no-daemon` stay strictly InProcess.
        assert_eq!(route(&["foo.rs"]), LaunchMode::InProcess);
        assert_eq!(route(&["new_file.txt"]), LaunchMode::InProcess);
        assert_eq!(route(&[".git/COMMIT_EDITMSG"]), LaunchMode::InProcess);
        assert_eq!(route(&["git-rebase-todo"]), LaunchMode::InProcess);
        assert_eq!(route(&["--no-daemon"]), LaunchMode::InProcess);
        assert_eq!(route(&["--no-daemon", "."]), LaunchMode::InProcess);
        assert_eq!(
            route(&["--no-daemon", "a.rs", "b.rs"]),
            LaunchMode::InProcess
        );

        // 2. `--` end-of-options (`vix -- attach`) treats `"attach"` as a single file (InProcess).
        assert_eq!(route(&["--", "attach"]), LaunchMode::InProcess);

        // 3. Empty args, `<dir>`, and 2+ files classify as DaemonAttach.
        assert_eq!(
            route(&[]),
            LaunchMode::DaemonAttach {
                target_workspace: Some(canon_repo.clone()),
                open_files: Vec::new(),
                open_explorer_dir: None,
            }
        );
        assert_eq!(
            route(&["."]),
            LaunchMode::DaemonAttach {
                target_workspace: Some(canon_repo.clone()),
                open_files: Vec::new(),
                open_explorer_dir: Some(canon_repo.clone()),
            }
        );
        assert_eq!(
            route(&["src/"]),
            LaunchMode::DaemonAttach {
                target_workspace: Some(canon_repo.clone()),
                open_files: Vec::new(),
                open_explorer_dir: Some(canon_src),
            }
        );
        assert_eq!(
            route(&["a.rs", "b.rs"]),
            LaunchMode::DaemonAttach {
                target_workspace: Some(canon_repo),
                open_files: vec![repo.join("a.rs"), repo.join("b.rs")],
                open_explorer_dir: None,
            }
        );

        // 4. Explicit daemon subcommands parse cleanly.
        let parse = |argv: &[&str]| {
            let owned: Vec<String> = argv.iter().map(|s| (*s).to_string()).collect();
            parse_main_args(&owned, None).expect("parse daemon subcmd")
        };
        assert_eq!(
            parse(&["attach"]),
            ParsedCli::Attach {
                target: None,
                socket_path: None,
                log_path: None,
            }
        );
        assert_eq!(
            parse(&["a", "my-ws", "--socket", "/tmp/s.sock"]),
            ParsedCli::Attach {
                target: Some("my-ws".to_string()),
                socket_path: Some(PathBuf::from("/tmp/s.sock")),
                log_path: None,
            }
        );
        assert_eq!(
            parse(&["ls", "--json", "--socket=/tmp/s.sock"]),
            ParsedCli::ListSessions {
                json: true,
                socket_path: Some(PathBuf::from("/tmp/s.sock")),
            }
        );
        assert_eq!(
            parse(&["kill-server", "-f"]),
            ParsedCli::KillServer {
                force: true,
                socket_path: None,
            }
        );
        assert_eq!(parse(&["attach", "--help"]), ParsedCli::AttachHelp);
        assert_eq!(parse(&["ls", "--help"]), ParsedCli::ListSessionsHelp);
        assert_eq!(parse(&["kill-server", "--help"]), ParsedCli::KillServerHelp);
        assert_eq!(
            parse(&["--daemon", "--socket", "/tmp/d.sock"]),
            ParsedCli::DaemonServer {
                socket_path: Some(PathBuf::from("/tmp/d.sock")),
                log_path: None,
            }
        );

        let parse_err = |argv: &[&str]| {
            let owned: Vec<String> = argv.iter().map(|s| (*s).to_string()).collect();
            parse_main_args(&owned, None).expect_err("expected CLI parse error")
        };
        assert_eq!(parse_err(&["--daemon", "--no-daemon"]).0, 2);
        assert_eq!(parse_err(&["--daemon", "foo.rs"]).0, 2);
        assert_eq!(parse_err(&["--socket"]).0, 2);
        assert_eq!(parse_err(&["ls", "--bogus"]).0, 2);
        assert_eq!(parse_err(&["kill-server", "--bogus"]).0, 2);
        assert_eq!(parse_err(&["attach", "ws1", "ws2"]).0, 2);
    }
}
