use std::env;
use std::process;
use std::path::Path;
use vix_core::{AppState, Buffer, Config, MessageKind};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    // Check for help and version first
    if args.len() == 1 {
        let arg = &args[0];
        if arg == "-h" || arg == "--help" {
            println!("vix {}\nUsage: vix [<path>]", env!("CARGO_PKG_VERSION"));
            process::exit(0);
        }
        if arg == "-V" || arg == "--version" {
            println!("vix {}", env!("CARGO_PKG_VERSION"));
            process::exit(0);
        }
    }

    // Check invalid args
    if args.len() > 1 || args.iter().any(|a| a.starts_with('-')) {
        eprintln!("Usage: vix [<path>]");
        process::exit(2);
    }

    let config_res = Config::load_default();
    let config = match &config_res {
        Ok(c) => c.clone(),
        Err(_) => Config::default(),
    };

    let mut buffer = Buffer::empty();
    if args.len() == 1 {
        match Buffer::from_file(Path::new(&args[0])) {
            Ok(buf) => buffer = buf,
            Err(e) => {
                eprintln!("vix: {}", e);
                process::exit(1);
            }
        }
    }

    let mut state = AppState::new(buffer, &config);
    if let Err(e) = config_res {
        state.set_message(MessageKind::Error, format!("~/.vixrc error (using default leader): {e}"));
    }

    if let Err(e) = vix_tui::run(state) {
        eprintln!("vix error: {}", e);
        process::exit(1);
    }
}
