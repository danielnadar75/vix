use std::fs;
use std::path::{Path, PathBuf};
use vix_core::review::{
    ReviewSide, ReviewStore, ReviewTargetKind, comments_to_json_pretty, resolve_review_store_path,
};

pub fn run_review_cli(args: &[String], cwd: &Path) -> Result<String, (i32, String)> {
    let store_path = resolve_review_store_path(cwd).map_err(|e| (1, e))?;
    let mut store = ReviewStore::load(&store_path).map_err(|e| (1, e))?;

    // Default to list
    let subcommand = args.first().map(|s| s.as_str()).unwrap_or("list");
    let mut iter_args = args.iter().skip(1).peekable();

    match subcommand {
        "list" => {
            let mut is_json = false;
            let mut all = false;
            let mut filter_file = None;
            let mut filter_kind: Option<ReviewTargetKind> = None;
            let mut filter_session: Option<String> = None;

            let parse_kind = |val: &str| -> Result<ReviewTargetKind, (i32, String)> {
                match val {
                    "file" => Ok(ReviewTargetKind::File),
                    "terminal" => Ok(ReviewTargetKind::Terminal),
                    _ => Err((
                        2,
                        format!("Invalid --kind `{val}` (expected `file` or `terminal`)"),
                    )),
                }
            };

            while let Some(arg) = iter_args.next() {
                if arg == "--json" {
                    is_json = true;
                } else if arg == "--all" {
                    all = true;
                } else if arg.starts_with("--file=") {
                    filter_file = Some(arg.trim_start_matches("--file=").to_string());
                } else if arg == "--file" {
                    if let Some(f) = iter_args.next() {
                        filter_file = Some(f.to_string());
                    } else {
                        return Err((2, "Missing file path after --file".to_string()));
                    }
                } else if let Some(val) = arg.strip_prefix("--kind=") {
                    filter_kind = Some(parse_kind(val)?);
                } else if arg == "--kind" {
                    if let Some(val) = iter_args.next() {
                        filter_kind = Some(parse_kind(val)?);
                    } else {
                        return Err((2, "Missing value after --kind".to_string()));
                    }
                } else if let Some(val) = arg.strip_prefix("--session=") {
                    filter_session = Some(val.to_string());
                } else if arg == "--session" {
                    if let Some(val) = iter_args.next() {
                        filter_session = Some(val.to_string());
                    } else {
                        return Err((2, "Missing session name after --session".to_string()));
                    }
                } else {
                    return Err((2, format!("Unknown list option: {}", arg)));
                }
            }

            let mut comments: Vec<_> = store
                .comments
                .iter()
                .filter(|c| all || !c.resolved)
                .collect();
            if let Some(file) = &filter_file {
                let mut norm = file.replace('\\', "/");
                if norm.starts_with("./") {
                    norm = norm[2..].to_string();
                }
                comments.retain(|c| c.file == norm);
            }
            if let Some(kind) = filter_kind {
                comments.retain(|c| c.effective_kind() == kind);
            }
            if let Some(session) = &filter_session {
                comments.retain(|c| c.session_title.as_deref() == Some(session.as_str()));
            }

            if is_json {
                if comments.is_empty() {
                    return Ok("[]".to_string());
                } else {
                    return comments_to_json_pretty(&comments).map_err(|e| (1, e));
                }
            }

            if comments.is_empty() {
                return Ok("No open review comments.".to_string());
            }

            let mut out = String::new();
            for c in comments {
                let status = if c.resolved { "resolved" } else { "open" };
                let side = match c.side {
                    ReviewSide::New => "new",
                    ReviewSide::Old => "old",
                };
                let sent_tag = if c.delivered == Some(true) {
                    " [sent]"
                } else {
                    ""
                };
                let line = format!(
                    "#{} [{}] {}:{} ({}) [{}]{} — {}\n",
                    c.id, status, c.file, c.line, side, c.author, sent_tag, c.body
                );
                out.push_str(&line);
            }
            Ok(out.trim_end().to_string())
        }
        "add" => {
            let mut file_line = None;
            let mut side = ReviewSide::New;
            let mut author = "agent".to_string();
            let mut message_parts = Vec::new();

            while let Some(arg) = iter_args.next() {
                if arg.starts_with("--side=") {
                    let val = arg.trim_start_matches("--side=");
                    side = match val {
                        "new" => ReviewSide::New,
                        "old" => ReviewSide::Old,
                        _ => return Err((2, "Invalid --side".to_string())),
                    };
                } else if arg == "--side" {
                    if let Some(val) = iter_args.next() {
                        side = match val.as_str() {
                            "new" => ReviewSide::New,
                            "old" => ReviewSide::Old,
                            _ => return Err((2, "Invalid --side".to_string())),
                        };
                    } else {
                        return Err((2, "Missing value for --side".to_string()));
                    }
                } else if arg.starts_with("--author=") {
                    author = arg.trim_start_matches("--author=").to_string();
                } else if arg == "--author" {
                    if let Some(val) = iter_args.next() {
                        author = val.to_string();
                    } else {
                        return Err((2, "Missing value for --author".to_string()));
                    }
                } else if arg.starts_with('-') {
                    return Err((2, format!("Unknown option: {}", arg)));
                } else if file_line.is_none() && arg.contains(':') {
                    file_line = Some(arg.to_string());
                } else {
                    message_parts.push(arg.clone());
                }
            }

            let fl = file_line.ok_or_else(|| (2, "Missing <file>:<line>".to_string()))?;
            let (file, line_str) = fl
                .rsplit_once(':')
                .ok_or_else(|| (2, "Invalid <file>:<line>".to_string()))?;
            let line: usize = line_str
                .parse()
                .map_err(|_| (2, "Invalid line number".to_string()))?;

            if file.is_empty() || line < 1 {
                return Err((2, "Invalid <file>:<line>".to_string()));
            }

            let body = message_parts.join(" ");
            if body.is_empty() {
                return Err((2, "Missing message".to_string()));
            }

            // try reading line_text
            let mut line_text = String::new();
            if let Some(repo_root) = store_path.parent().and_then(|p| p.parent()) {
                let fp = repo_root.join(file);
                if let Ok(content) = fs::read_to_string(&fp) {
                    line_text = content
                        .lines()
                        .nth(line.saturating_sub(1))
                        .unwrap_or("")
                        .to_string();
                }
            }

            store.add(file.to_string(), line, side, line_text, author, body);
            store.save(&store_path).map_err(|e| (1, e))?;
            Ok(String::new())
        }
        "resolve" | "reopen" | "delete" => {
            let id_str = iter_args
                .next()
                .ok_or_else(|| (2, "Missing ID".to_string()))?;
            let id: u64 = id_str
                .trim_start_matches('#')
                .parse()
                .map_err(|_| (2, "Invalid ID".to_string()))?;

            if store.get(id).is_none() {
                return Err((1, "Comment not found".to_string()));
            }

            match subcommand {
                "resolve" => {
                    store.set_resolved(id, true);
                }
                "reopen" => {
                    store.set_resolved(id, false);
                }
                "delete" => {
                    store.delete(id);
                }
                _ => unreachable!(),
            }
            store.save(&store_path).map_err(|e| (1, e))?;

            let action = match subcommand {
                "resolve" => "resolved",
                "reopen" => "reopened",
                "delete" => "deleted",
                _ => unreachable!(),
            };
            Ok(format!("Comment #{} {}", id, action))
        }
        "clear" => {
            let mut resolved = false;
            for arg in iter_args {
                if arg == "--resolved" {
                    resolved = true;
                } else {
                    return Err((2, format!("Unknown option: {}", arg)));
                }
            }
            let initial = store.comments.len();
            store.clear(resolved);
            let removed = initial - store.comments.len();
            store.save(&store_path).map_err(|e| (1, e))?;
            Ok(format!("Removed {} comments", removed))
        }
        "path" => {
            let abs_path = if store_path.is_absolute() {
                store_path.clone()
            } else {
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .join(store_path)
            };
            Ok(abs_path.display().to_string())
        }
        "-h" | "--help" | "help" => Ok("vix review - Manage code review comments

USAGE:
    vix review [SUBCOMMAND]

SUBCOMMANDS:
    list [--json] [--all] [--file <path>] [--kind <file|terminal>] [--session <name>]
    add <file>:<line> <message...> [--side new|old] [--author <name>]
    resolve <id>
    reopen <id>
    delete <id>
    clear [--resolved]
    path
    help"
            .to_string()),
        _ => Err((2, format!("Unknown subcommand: {}", subcommand))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_review_cli() {
        let temp_dir = std::env::temp_dir().join(format!("vix-cli-test-{}", std::process::id()));
        fs::create_dir_all(&temp_dir).unwrap();

        // Init git so resolve_review_store_path works
        std::process::Command::new("git")
            .arg("init")
            .current_dir(&temp_dir)
            .output()
            .unwrap();

        // Test add
        let args = vec![
            "add".to_string(),
            "file.rs:10".to_string(),
            "test message".to_string(),
        ];
        let res = run_review_cli(&args, &temp_dir).unwrap();
        assert_eq!(res, "");

        // Test list
        let args = vec!["list".to_string()];
        let res = run_review_cli(&args, &temp_dir).unwrap();
        assert!(res.contains("test message"));

        // Test resolve
        let args = vec!["resolve".to_string(), "1".to_string()];
        let res = run_review_cli(&args, &temp_dir).unwrap();
        assert_eq!(res, "Comment #1 resolved");

        fs::remove_dir_all(&temp_dir).unwrap();
    }
}
