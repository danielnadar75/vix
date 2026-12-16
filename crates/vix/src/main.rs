use std::env;
use std::path::{Path, PathBuf};
use std::process;
use vix_core::{AppState, Buffer, Config, MessageKind, expand_tilde};

mod hook_cli;
mod review_cli;
mod update;

const SKILL_MD: &str = include_str!("../../../skills/vix/SKILL.md");

fn print_help() {
    println!(
        "vix {} — Vi eXpress, a modern Vim-native TUI editor built in Rust

USAGE:
    vix [OPTIONS] [FILE ...]

OPTIONS:
    -h, --help       Print help information
    -V, --version    Print version information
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

BUFFERS, SPLITS & PICKER:
    :e, :bn, :bp, :bd, :ls
                     Buffer management
    :sp, :vsp, Ctrl+h/j/k/l, Ctrl+w ...
                     Split creation and navigation
    <leader>v / s / q, <leader>ff / fb
                     Split shortcuts and Fuzzy Picker
    <leader>e, :Ex, vix <dir>
                     Open file explorer
    <leader>g, :Git  Open Git Paired Workbench
    <leader>t, :term / :vterm / :sterm / :agent
                     Open PTY terminal or AI agent buffer (Ctrl+Space: copy mode, c: comment)
    <leader>a, :Agents
                     Toggle unified Agents & Terminals sidebar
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
    :help [topic]    Open built-in help (supports Tab completion)
    :h [topic]       Alias for :help
    :perf            Open performance telemetry buffer
    --update [VER]   Update vix to a specific version or latest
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

fn print_usage() {
    eprintln!("Usage: vix [OPTIONS] [<path> ...]");
    eprintln!("Options:");
    eprintln!("  -h, --help      Print help information");
    eprintln!("  -V, --version   Print version information");
    eprintln!("  --skill         Print bundled AI agent skill (SKILL.md)");
    eprintln!("  --update [VER]  Update vix to a specific version or latest");
    eprintln!("  --log <PATH>    Write JSONL telemetry to PATH");
}

fn build_startup_state(file_args: &[String], config: &Config) -> Result<AppState, String> {
    if file_args.len() == 1 {
        let path = Path::new(&file_args[0]);
        if path.is_dir() {
            let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            let mut state = AppState::from_buffers(vec![Buffer::empty()], config);
            state.open_explorer_at(canonical);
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

    let mut args = env::args().skip(1).peekable();
    let mut file_args = Vec::new();
    let mut log_path: Option<PathBuf> = None;

    if env::var_os("VIX_LOG").is_some() {
        let p = env::var("VIX_LOG").unwrap();
        if !p.is_empty() {
            log_path = Some(expand_tilde(Path::new(&p)));
        }
    }

    while let Some(arg) = args.next() {
        if arg == "-h" || arg == "--help" {
            print_help();
            process::exit(0);
        } else if arg == "-V" || arg == "--version" {
            println!("vix {}", env!("CARGO_PKG_VERSION"));
            process::exit(0);
        } else if arg == "--skill" {
            if !file_args.is_empty() || args.peek().is_some() {
                print_usage();
                process::exit(2);
            }
            print!("{}", SKILL_MD);
            process::exit(0);
        } else if arg.starts_with("--update=") {
            let v = arg.trim_start_matches("--update=");
            if v.is_empty() {
                print_usage();
                process::exit(2);
            }
            match update::run_update(Some(v)) {
                Ok(msg) => {
                    println!("{}", msg);
                    process::exit(0);
                }
                Err(e) => {
                    eprintln!("vix update error: {}", e);
                    process::exit(1);
                }
            }
        } else if arg == "--update" {
            let ver = if let Some(peek) = args.peek() {
                if !peek.starts_with('-') {
                    args.next()
                } else {
                    None
                }
            } else {
                None
            };
            match update::run_update(ver.as_deref()) {
                Ok(msg) => {
                    println!("{}", msg);
                    process::exit(0);
                }
                Err(e) => {
                    eprintln!("vix update error: {}", e);
                    process::exit(1);
                }
            }
        } else if arg.starts_with("--log=") {
            let p = arg.trim_start_matches("--log=");
            if p.is_empty() {
                print_usage();
                process::exit(2);
            }
            log_path = Some(expand_tilde(Path::new(p)));
        } else if arg == "--log" {
            if let Some(p) = args.next() {
                if p.is_empty() || p.starts_with('-') {
                    print_usage();
                    process::exit(2);
                }
                log_path = Some(expand_tilde(Path::new(&p)));
            } else {
                print_usage();
                process::exit(2);
            }
        } else if arg.starts_with('-') {
            print_usage();
            process::exit(2);
        } else {
            file_args.push(arg);
        }
    }

    let config_res = Config::load_default();
    let config = match &config_res {
        Ok(c) => c.clone(),
        Err(_) => Config::default(),
    };

    if log_path.is_none() {
        log_path = config.log_path.clone();
    }

    let mut new_buffers_count = 0;
    #[allow(clippy::collapsible_if)]
    if file_args.len() == 1 && !Path::new(&file_args[0]).is_dir() {
        if let Ok((_, true)) = Buffer::open_or_new(Path::new(&file_args[0])) {
            new_buffers_count += 1;
        }
    }

    let mut state = match build_startup_state(&file_args, &config) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("vix: {}", e);
            process::exit(1);
        }
    };
    state.log_path = log_path.as_ref().map(|p| p.display().to_string());

    if let Err(e) = config_res {
        state.set_message(
            MessageKind::Error,
            format!("~/.vixrc error (using default leader): {e}"),
        );
    } else if file_args.len() > 1 {
        state.set_message(
            MessageKind::Info,
            format!("{} files loaded", file_args.len()),
        );
    } else if file_args.len() == 1 && new_buffers_count == 1 {
        state.set_message(
            MessageKind::Info,
            format!("\"{}\" [New]", state.buffer.display_name()),
        );
    }

    if let Err(e) = vix_tui::run_with_log(state, log_path.as_deref()) {
        eprintln!("vix error: {}", e);
        process::exit(1);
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
}
