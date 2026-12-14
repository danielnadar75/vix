use std::env;
use std::path::{Path, PathBuf};
use std::process;
use vix_core::{AppState, Buffer, Config, MessageKind, expand_tilde};

fn print_help() {
    println!(
        "vix {} — Vi eXpress, a modern Vim-native TUI editor built in Rust

USAGE:
    vix [OPTIONS] [FILE ...]

OPTIONS:
    -h, --help       Print help information
    -V, --version    Print version information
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

OPTIONS & HELP:
    :set rnu         Enable relative line numbers
    :set nornu       Disable relative line numbers
    :set rnu!        Toggle relative line numbers
    :syntax on|off|toggle
                     Enable, disable, or toggle syntax highlighting
    :help [topic]    Open built-in help (supports Tab completion)
    :h [topic]       Alias for :help
    :perf            Open performance telemetry buffer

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
    eprintln!("  --log <PATH>   Write JSONL telemetry to PATH");
}

fn main() {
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

    let mut buffers = Vec::new();
    let mut new_buffers_count = 0;

    if file_args.is_empty() {
        buffers.push(Buffer::empty());
    } else {
        for arg in &file_args {
            match Buffer::open_or_new(Path::new(arg)) {
                Ok((buf, is_new)) => {
                    buffers.push(buf);
                    if is_new {
                        new_buffers_count += 1;
                    }
                }
                Err(e) => {
                    eprintln!("vix: {}", e);
                    process::exit(1);
                }
            }
        }
    }

    let mut state = AppState::from_buffers(buffers, &config);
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
