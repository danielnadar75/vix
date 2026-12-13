use std::env;
use std::path::Path;
use std::process;
use vix_core::{AppState, Buffer, Config, MessageKind};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    if args.len() == 1 {
        let arg = &args[0];
        if arg == "-h" || arg == "--help" {
            println!("vix {}\nUsage: vix [<path> ...]", env!("CARGO_PKG_VERSION"));
            process::exit(0);
        }
        if arg == "-V" || arg == "--version" {
            println!("vix {}", env!("CARGO_PKG_VERSION"));
            process::exit(0);
        }
    }

    if args.iter().any(|a| a.starts_with('-')) {
        eprintln!("Usage: vix [<path> ...]");
        process::exit(2);
    }

    let config_res = Config::load_default();
    let config = match &config_res {
        Ok(c) => c.clone(),
        Err(_) => Config::default(),
    };

    let mut buffers = Vec::new();
    let mut new_buffers_count = 0;

    if args.is_empty() {
        buffers.push(Buffer::empty());
    } else {
        for arg in &args {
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
    if let Err(e) = config_res {
        state.set_message(
            MessageKind::Error,
            format!("~/.vixrc error (using default leader): {e}"),
        );
    } else if args.len() > 1 {
        state.set_message(MessageKind::Info, format!("{} files loaded", args.len()));
    } else if args.len() == 1 && new_buffers_count == 1 {
        state.set_message(
            MessageKind::Info,
            format!("\"{}\" [New]", state.buffer.display_name()),
        );
    }

    if let Err(e) = vix_tui::run(state) {
        eprintln!("vix error: {}", e);
        process::exit(1);
    }
}
