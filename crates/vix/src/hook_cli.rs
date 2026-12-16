use std::env;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use vix_core::{
    AgentState, AttentionKind, Osc7501Status, encode_osc7501, encode_osc7577, encode_osc7577_clear,
};

/// Cap hook stdin reads to 1 MiB so unexpected inputs cannot exhaust memory.
const MAX_HOOK_STDIN_BYTES: u64 = 1024 * 1024;

const HOOK_HELP: &str = "vix hook - Emit OSC 7501/7577 agent status & resume metadata for vix

USAGE:
    vix hook <SUBCOMMAND> [OPTIONS]

SUBCOMMANDS:
    claude [--stdout] [--force]
        Read Claude Code hook JSON from stdin and emit OSC 7501 / signed OSC 7577
    codex [--stdout] [--force]
        Read Codex hook JSON from stdin and emit OSC 7501 / signed OSC 7577
    emit --state <working|blocked|done|error|idle|clear>
         [--kind <permission|input|notification|error>]
         [--msg <text>] [--progress <0-100>] [--app <name>]
         [--stdout] [--force]
        Emit a generic OSC 7501 agent status sequence
    print-config <claude|codex>
        Print a copy-paste hook configuration snippet (JSON for claude, TOML for codex)
    help, -h, --help
        Print this help message

NOTES:
    By default, emitted OSC sequences are written to /dev/tty (never stdout) so
    Claude Code and Codex JSON hook stdout stays clean. Outside vix (when neither
    VIX_TERMINAL=1 nor OSC7577_TOKEN is set), hooks exit 0 silently unless --force
    is passed. Pass --stdout for testing or piping.";

const CLAUDE_CONFIG_JSON: &str = r#"{
  "hooks": {
    "UserPromptSubmit": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "vix hook claude"
          }
        ]
      }
    ],
    "PreToolUse": [
      {
        "matcher": "*",
        "hooks": [
          {
            "type": "command",
            "command": "vix hook claude"
          }
        ]
      }
    ],
    "PostToolUse": [
      {
        "matcher": "*",
        "hooks": [
          {
            "type": "command",
            "command": "vix hook claude"
          }
        ]
      }
    ],
    "PermissionRequest": [
      {
        "matcher": "*",
        "hooks": [
          {
            "type": "command",
            "command": "vix hook claude"
          }
        ]
      }
    ],
    "Notification": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "vix hook claude"
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "vix hook claude"
          }
        ]
      }
    ],
    "SubagentStop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "vix hook claude"
          }
        ]
      }
    ],
    "SessionEnd": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "vix hook claude"
          }
        ]
      }
    ]
  }
}"#;

const CODEX_CONFIG_TOML: &str = r#"# Paste into ~/.codex/config.toml (vix never modifies dotfiles automatically).
# `vix hook codex` writes OSC 7501/7577 directly to /dev/tty and exits silently
# outside vix (when neither VIX_TERMINAL=1 nor OSC7577_TOKEN is set).

[hooks]
SessionStart = ["vix hook codex"]
UserPromptSubmit = ["vix hook codex"]
PreToolUse = ["vix hook codex"]
PostToolUse = ["vix hook codex"]
PermissionRequest = ["vix hook codex"]
Stop = ["vix hook codex"]
SessionEnd = ["vix hook codex"]"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigTarget {
    Claude,
    Codex,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HookCommand {
    Help,
    PrintConfig(ConfigTarget),
    Claude {
        to_stdout: bool,
        force: bool,
    },
    Codex {
        to_stdout: bool,
        force: bool,
    },
    Emit {
        status: Osc7501Status,
        to_stdout: bool,
        force: bool,
    },
}

#[derive(Debug, Clone, Copy)]
struct HookEnv<'a> {
    osc7577_token: Option<&'a str>,
    pid: u32,
    now_secs: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct HookPayload {
    hook_event_name: Option<String>,
    session_id: Option<String>,
    thread_id: Option<String>,
    cwd: Option<String>,
    tool_name: Option<String>,
    message: Option<String>,
    notification_type: Option<String>,
}

fn is_supported_terminal(
    vix_terminal: Option<&str>,
    osc7577_token: Option<&str>,
    force: bool,
) -> bool {
    force || vix_terminal == Some("1") || osc7577_token.is_some_and(|token| !token.is_empty())
}

fn parse_agent_flags(
    subcommand: &str,
    args: &[String],
) -> Result<Option<(bool, bool)>, (i32, String)> {
    let mut to_stdout = false;
    let mut force = false;
    for arg in args {
        match arg.as_str() {
            "--stdout" => to_stdout = true,
            "--force" => force = true,
            "-h" | "--help" => return Ok(None),
            _ => {
                return Err((
                    2,
                    format!("Unknown option for `vix hook {subcommand}`: {arg}\n\n{HOOK_HELP}"),
                ));
            }
        }
    }
    Ok(Some((to_stdout, force)))
}

fn parse_emit_state(raw: &str) -> Result<(Option<AgentState>, bool), (i32, String)> {
    match raw.to_ascii_lowercase().as_str() {
        "working" => Ok((Some(AgentState::Working), false)),
        "blocked" => Ok((Some(AgentState::Blocked), false)),
        "done" => Ok((Some(AgentState::Done), false)),
        "error" => Ok((Some(AgentState::Error), false)),
        "idle" => Ok((Some(AgentState::Idle), false)),
        "clear" => Ok((None, true)),
        _ => Err((
            2,
            format!(
                "Invalid --state value `{raw}` (expected: working|blocked|done|error|idle|clear)"
            ),
        )),
    }
}

fn parse_emit_kind(raw: &str) -> Result<AttentionKind, (i32, String)> {
    match raw.to_ascii_lowercase().as_str() {
        "permission" => Ok(AttentionKind::Permission),
        "input" | "question" => Ok(AttentionKind::Question),
        "auth" => Ok(AttentionKind::Auth),
        "notification" | "error" => Ok(AttentionKind::Notification),
        _ => Err((
            2,
            format!("Invalid --kind value `{raw}` (expected: permission|input|notification|error)"),
        )),
    }
}

fn parse_emit_progress(raw: &str) -> Result<u8, (i32, String)> {
    match raw.parse::<u8>() {
        Ok(pct) if pct <= 100 => Ok(pct),
        _ => Err((
            2,
            format!("Invalid --progress value `{raw}` (expected integer 0-100)"),
        )),
    }
}

fn take_opt_value<'a>(
    opt: &str,
    inline: Option<&'a str>,
    iter: &mut std::slice::Iter<'a, String>,
) -> Result<&'a str, (i32, String)> {
    let val = match inline {
        Some(v) => v,
        None => iter
            .next()
            .map(String::as_str)
            .ok_or_else(|| (2, format!("Missing value for {opt}")))?,
    };
    if val.is_empty() {
        return Err((2, format!("Empty value for {opt}")));
    }
    Ok(val)
}

fn parse_emit_args(args: &[String]) -> Result<HookCommand, (i32, String)> {
    let mut state: Option<AgentState> = None;
    let mut clear = false;
    let mut has_state = false;
    let mut kind: Option<AttentionKind> = None;
    let mut msg: Option<String> = None;
    let mut progress: Option<u8> = None;
    let mut app: Option<String> = None;
    let mut to_stdout = false;
    let mut force = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "-h" || arg == "--help" {
            return Ok(HookCommand::Help);
        } else if arg == "--stdout" {
            to_stdout = true;
        } else if arg == "--force" {
            force = true;
        } else if arg == "--state" || arg.starts_with("--state=") {
            let inline = arg.strip_prefix("--state=");
            let val = take_opt_value("--state", inline, &mut iter)?;
            let (parsed_state, parsed_clear) = parse_emit_state(val)?;
            state = parsed_state;
            clear = parsed_clear;
            has_state = true;
        } else if arg == "--kind" || arg.starts_with("--kind=") {
            let inline = arg.strip_prefix("--kind=");
            let val = take_opt_value("--kind", inline, &mut iter)?;
            kind = Some(parse_emit_kind(val)?);
        } else if arg == "--msg" || arg.starts_with("--msg=") {
            let inline = arg.strip_prefix("--msg=");
            let val = take_opt_value("--msg", inline, &mut iter)?;
            msg = Some(val.to_string());
        } else if arg == "--progress" || arg.starts_with("--progress=") {
            let inline = arg.strip_prefix("--progress=");
            let val = take_opt_value("--progress", inline, &mut iter)?;
            progress = Some(parse_emit_progress(val)?);
        } else if arg == "--app" || arg.starts_with("--app=") {
            let inline = arg.strip_prefix("--app=");
            let val = take_opt_value("--app", inline, &mut iter)?;
            app = Some(val.to_string());
        } else {
            return Err((
                2,
                format!("Unknown option for `vix hook emit`: {arg}\n\n{HOOK_HELP}"),
            ));
        }
    }

    if !has_state {
        return Err((
            2,
            format!(
                "Missing required option `--state <working|blocked|done|error|idle|clear>`\n\n{HOOK_HELP}"
            ),
        ));
    }

    let status = Osc7501Status {
        state,
        clear,
        id: None,
        kind,
        progress,
        app,
        title: None,
        msg,
    };

    Ok(HookCommand::Emit {
        status,
        to_stdout,
        force,
    })
}

fn parse_print_config_args(args: &[String]) -> Result<HookCommand, (i32, String)> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return Ok(HookCommand::Help);
    }
    let Some(target) = args.first() else {
        return Err((
            2,
            "Missing target for `vix hook print-config` (expected: claude|codex)".to_string(),
        ));
    };
    if args.len() > 1 {
        return Err((
            2,
            format!(
                "Unexpected extra argument for `vix hook print-config`: {}",
                args[1]
            ),
        ));
    }
    match target.as_str() {
        "claude" => Ok(HookCommand::PrintConfig(ConfigTarget::Claude)),
        "codex" => Ok(HookCommand::PrintConfig(ConfigTarget::Codex)),
        _ => Err((
            2,
            format!("Unknown config target `{target}` (expected: claude|codex)"),
        )),
    }
}

fn parse_hook_command(args: &[String]) -> Result<HookCommand, (i32, String)> {
    let Some(subcommand) = args.first().map(String::as_str) else {
        return Err((
            2,
            format!("Missing subcommand for `vix hook`\n\n{HOOK_HELP}"),
        ));
    };
    let rest = &args[1..];
    match subcommand {
        "-h" | "--help" | "help" => Ok(HookCommand::Help),
        "claude" => match parse_agent_flags("claude", rest)? {
            Some((to_stdout, force)) => Ok(HookCommand::Claude { to_stdout, force }),
            None => Ok(HookCommand::Help),
        },
        "codex" => match parse_agent_flags("codex", rest)? {
            Some((to_stdout, force)) => Ok(HookCommand::Codex { to_stdout, force }),
            None => Ok(HookCommand::Help),
        },
        "emit" => parse_emit_args(rest),
        "print-config" => parse_print_config_args(rest),
        _ => Err((
            2,
            format!("Unknown hook subcommand: {subcommand}\n\n{HOOK_HELP}"),
        )),
    }
}

fn json_non_empty_str(obj: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn parse_hook_payload(raw: &str) -> Option<HookPayload> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    let obj = value.as_object()?;
    Some(HookPayload {
        hook_event_name: json_non_empty_str(obj, "hook_event_name"),
        session_id: json_non_empty_str(obj, "session_id"),
        thread_id: json_non_empty_str(obj, "thread_id"),
        cwd: json_non_empty_str(obj, "cwd"),
        tool_name: json_non_empty_str(obj, "tool_name"),
        message: json_non_empty_str(obj, "message"),
        notification_type: json_non_empty_str(obj, "notification_type"),
    })
}

fn build_claude_osc(stdin: &str, env: &HookEnv<'_>) -> String {
    let Some(payload) = parse_hook_payload(stdin) else {
        return String::new();
    };

    let event = payload.hook_event_name.as_deref();
    let status = match event {
        Some("UserPromptSubmit" | "PreToolUse" | "PostToolUse") => Some(Osc7501Status {
            state: Some(AgentState::Working),
            app: Some("claude".to_string()),
            msg: payload.tool_name,
            ..Default::default()
        }),
        Some("PermissionRequest") => Some(Osc7501Status {
            state: Some(AgentState::Blocked),
            kind: Some(AttentionKind::Permission),
            app: Some("claude".to_string()),
            msg: payload.tool_name,
            ..Default::default()
        }),
        Some("Notification") => {
            if payload.notification_type.as_deref() == Some("idle_prompt") {
                Some(Osc7501Status {
                    state: Some(AgentState::Idle),
                    app: Some("claude".to_string()),
                    ..Default::default()
                })
            } else {
                Some(Osc7501Status {
                    state: Some(AgentState::Blocked),
                    kind: Some(AttentionKind::Notification),
                    app: Some("claude".to_string()),
                    msg: payload.message,
                    ..Default::default()
                })
            }
        }
        Some("Stop" | "SubagentStop") => Some(Osc7501Status {
            state: Some(AgentState::Done),
            app: Some("claude".to_string()),
            ..Default::default()
        }),
        Some("SessionEnd") => Some(Osc7501Status {
            clear: true,
            app: Some("claude".to_string()),
            ..Default::default()
        }),
        _ => None,
    };

    let mut out = String::new();
    if let Some(status) = status {
        out.push_str(&encode_osc7501(&status));
    }

    if let Some(token) = env.osc7577_token.filter(|t| !t.is_empty()) {
        if event == Some("SessionEnd") {
            out.push_str(&encode_osc7577_clear(env.pid, env.now_secs, token));
        } else if let Some(session_id) = payload.session_id.as_deref() {
            let argv = ["claude", "--resume", session_id];
            let cwd = payload.cwd.as_deref().map(Path::new);
            out.push_str(&encode_osc7577(
                env.pid,
                env.now_secs,
                &argv,
                cwd,
                Some("claude"),
                Some(session_id),
                token,
            ));
        }
    }

    out
}

fn build_codex_osc(stdin: &str, env: &HookEnv<'_>) -> String {
    let Some(payload) = parse_hook_payload(stdin) else {
        return String::new();
    };

    let event = payload.hook_event_name.as_deref();
    let status = match event {
        Some("SessionStart") => Some(Osc7501Status {
            state: Some(AgentState::Idle),
            app: Some("codex".to_string()),
            ..Default::default()
        }),
        Some("UserPromptSubmit" | "PreToolUse" | "PostToolUse") => Some(Osc7501Status {
            state: Some(AgentState::Working),
            app: Some("codex".to_string()),
            msg: payload.tool_name,
            ..Default::default()
        }),
        Some("PermissionRequest") => Some(Osc7501Status {
            state: Some(AgentState::Blocked),
            kind: Some(AttentionKind::Permission),
            app: Some("codex".to_string()),
            msg: payload.tool_name,
            ..Default::default()
        }),
        Some("Stop") => Some(Osc7501Status {
            state: Some(AgentState::Done),
            app: Some("codex".to_string()),
            ..Default::default()
        }),
        Some("SessionEnd") => Some(Osc7501Status {
            clear: true,
            app: Some("codex".to_string()),
            ..Default::default()
        }),
        _ => None,
    };

    let mut out = String::new();
    if let Some(status) = status {
        out.push_str(&encode_osc7501(&status));
    }

    let session_id = payload
        .session_id
        .as_deref()
        .or(payload.thread_id.as_deref());

    if let Some(token) = env.osc7577_token.filter(|t| !t.is_empty()) {
        if event == Some("SessionEnd") {
            out.push_str(&encode_osc7577_clear(env.pid, env.now_secs, token));
        } else if let Some(session_id) = session_id {
            let argv = ["codex", "resume", session_id];
            let cwd = payload.cwd.as_deref().map(Path::new);
            out.push_str(&encode_osc7577(
                env.pid,
                env.now_secs,
                &argv,
                cwd,
                Some("codex"),
                Some(session_id),
                token,
            ));
        }
    }

    out
}

fn read_stdin_capped() -> String {
    let mut buf = Vec::new();
    let _ = io::stdin()
        .lock()
        .take(MAX_HOOK_STDIN_BYTES)
        .read_to_end(&mut buf);
    String::from_utf8(buf).unwrap_or_default()
}

fn write_stdout_line(text: &str) -> Result<(), (i32, String)> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{text}")
        .and_then(|()| stdout.flush())
        .map_err(|e| (1, format!("Failed to write to stdout: {e}")))
}

fn write_osc_output(bytes: &str, to_stdout: bool) -> Result<(), (i32, String)> {
    if bytes.is_empty() {
        return Ok(());
    }
    if to_stdout {
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(bytes.as_bytes())
            .and_then(|()| stdout.flush())
            .map_err(|e| (1, format!("Failed to write OSC output to stdout: {e}")))
    } else {
        // Best-effort write to /dev/tty so Claude Code / Codex JSON hook stdout
        // is never polluted and detached processes without a controlling TTY still exit 0.
        if let Ok(mut tty) = OpenOptions::new().write(true).open("/dev/tty") {
            let _ = tty.write_all(bytes.as_bytes());
            let _ = tty.flush();
        }
        Ok(())
    }
}

pub fn run_hook_cli(args: &[String]) -> Result<(), (i32, String)> {
    let cmd = parse_hook_command(args)?;

    match cmd {
        HookCommand::Help => write_stdout_line(HOOK_HELP),
        HookCommand::PrintConfig(ConfigTarget::Claude) => write_stdout_line(CLAUDE_CONFIG_JSON),
        HookCommand::PrintConfig(ConfigTarget::Codex) => write_stdout_line(CODEX_CONFIG_TOML),
        HookCommand::Claude { to_stdout, force } => {
            let vix_terminal = env::var("VIX_TERMINAL").ok();
            let osc7577_token = env::var("OSC7577_TOKEN").ok();
            if !is_supported_terminal(vix_terminal.as_deref(), osc7577_token.as_deref(), force) {
                return Ok(());
            }
            let stdin = read_stdin_capped();
            let hook_env = HookEnv {
                osc7577_token: osc7577_token.as_deref(),
                pid: std::process::id(),
                now_secs: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            };
            let osc = build_claude_osc(&stdin, &hook_env);
            write_osc_output(&osc, to_stdout)
        }
        HookCommand::Codex { to_stdout, force } => {
            let vix_terminal = env::var("VIX_TERMINAL").ok();
            let osc7577_token = env::var("OSC7577_TOKEN").ok();
            if !is_supported_terminal(vix_terminal.as_deref(), osc7577_token.as_deref(), force) {
                return Ok(());
            }
            let stdin = read_stdin_capped();
            let hook_env = HookEnv {
                osc7577_token: osc7577_token.as_deref(),
                pid: std::process::id(),
                now_secs: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            };
            let osc = build_codex_osc(&stdin, &hook_env);
            write_osc_output(&osc, to_stdout)
        }
        HookCommand::Emit {
            status,
            to_stdout,
            force,
        } => {
            let vix_terminal = env::var("VIX_TERMINAL").ok();
            let osc7577_token = env::var("OSC7577_TOKEN").ok();
            if !is_supported_terminal(vix_terminal.as_deref(), osc7577_token.as_deref(), force) {
                return Ok(());
            }
            let osc = encode_osc7501(&status);
            write_osc_output(&osc, to_stdout)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use vix_core::{OscEvent, OscInterceptor, verify_osc7577_mac};

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|i| (*i).to_string()).collect()
    }

    #[test]
    fn zero_noise_guard_logic() {
        assert!(!is_supported_terminal(None, None, false));
        assert!(!is_supported_terminal(Some("0"), Some(""), false));
        assert!(!is_supported_terminal(Some("true"), None, false));
        assert!(is_supported_terminal(Some("1"), None, false));
        assert!(is_supported_terminal(None, Some("tok123"), false));
        assert!(is_supported_terminal(None, None, true));
    }

    #[test]
    fn claude_events_round_trip_and_sign_osc7577() {
        let token = "test-secret-token-7577";
        let env = HookEnv {
            osc7577_token: Some(token),
            pid: 4242,
            now_secs: 1_700_000_555,
        };

        // PreToolUse -> Working + signed OSC 7577
        let wire = build_claude_osc(
            r#"{"hook_event_name":"PreToolUse","session_id":"sess-abc","cwd":"/tmp/proj","tool_name":"Bash"}"#,
            &env,
        );
        let mut osc = OscInterceptor::new();
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Working),
                app: Some("claude".to_string()),
                msg: Some("Bash".to_string()),
                ..Default::default()
            })
        );
        let OscEvent::Resume(resume) = &events[1] else {
            panic!("expected Resume event, got {:?}", events[1]);
        };
        assert!(!resume.clear);
        assert_eq!(resume.pid, Some(4242));
        assert_eq!(resume.time, 1_700_000_555);
        assert_eq!(resume.argv, vec!["claude", "--resume", "sess-abc"]);
        assert_eq!(resume.cwd, Some(PathBuf::from("/tmp/proj")));
        assert_eq!(resume.app.as_deref(), Some("claude"));
        assert_eq!(resume.session_id.as_deref(), Some("sess-abc"));
        assert!(verify_osc7577_mac(&resume.raw_body, &resume.mac, token));

        // PermissionRequest -> Blocked(Permission)
        let wire = build_claude_osc(
            r#"{"hook_event_name":"PermissionRequest","tool_name":"Edit","session_id":"sess-abc"}"#,
            &env,
        );
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Blocked),
                kind: Some(AttentionKind::Permission),
                app: Some("claude".to_string()),
                msg: Some("Edit".to_string()),
                ..Default::default()
            })
        );

        // Notification idle_prompt -> Idle
        let wire = build_claude_osc(
            r#"{"hook_event_name":"Notification","notification_type":"idle_prompt","message":"waiting"}"#,
            &env,
        );
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Idle),
                app: Some("claude".to_string()),
                ..Default::default()
            })
        );

        // Notification generic -> Blocked(Notification) with message
        let wire = build_claude_osc(
            r#"{"hook_event_name":"Notification","notification_type":"permission_prompt","message":"Approve tool?"}"#,
            &env,
        );
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Blocked),
                kind: Some(AttentionKind::Notification),
                app: Some("claude".to_string()),
                msg: Some("Approve tool?".to_string()),
                ..Default::default()
            })
        );

        // Stop & SubagentStop -> Done
        for ev in ["Stop", "SubagentStop"] {
            let wire = build_claude_osc(&format!(r#"{{"hook_event_name":"{ev}"}}"#), &env);
            let events = osc.feed(wire.as_bytes());
            assert_eq!(
                events,
                vec![OscEvent::AgentStatus(Osc7501Status {
                    state: Some(AgentState::Done),
                    app: Some("claude".to_string()),
                    ..Default::default()
                })]
            );
        }

        // SessionEnd -> Clear + signed OSC 7577 clear (never resume argv)
        let wire = build_claude_osc(
            r#"{"hook_event_name":"SessionEnd","session_id":"sess-abc"}"#,
            &env,
        );
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            OscEvent::AgentStatus(Osc7501Status {
                clear: true,
                app: Some("claude".to_string()),
                ..Default::default()
            })
        );
        let OscEvent::Resume(clear_payload) = &events[1] else {
            panic!("expected clear Resume event, got {:?}", events[1]);
        };
        assert!(clear_payload.clear);
        assert!(clear_payload.argv.is_empty());
        assert!(verify_osc7577_mac(
            &clear_payload.raw_body,
            &clear_payload.mac,
            token
        ));
    }

    #[test]
    fn codex_events_support_session_id_and_thread_id() {
        let token = "codex-secret-token";
        let env = HookEnv {
            osc7577_token: Some(token),
            pid: 9001,
            now_secs: 1_700_001_000,
        };
        let mut osc = OscInterceptor::new();

        // SessionStart with thread_id fallback
        let wire = build_codex_osc(
            r#"{"hook_event_name":"SessionStart","thread_id":"thr-99","cwd":"/workspace/app"}"#,
            &env,
        );
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Idle),
                app: Some("codex".to_string()),
                ..Default::default()
            })
        );
        let OscEvent::Resume(resume) = &events[1] else {
            panic!("expected Resume event");
        };
        assert_eq!(resume.argv, vec!["codex", "resume", "thr-99"]);
        assert_eq!(resume.cwd, Some(PathBuf::from("/workspace/app")));
        assert_eq!(resume.app.as_deref(), Some("codex"));
        assert_eq!(resume.session_id.as_deref(), Some("thr-99"));
        assert!(verify_osc7577_mac(&resume.raw_body, &resume.mac, token));

        // UserPromptSubmit with session_id preferred over thread_id
        let wire = build_codex_osc(
            r#"{"hook_event_name":"UserPromptSubmit","session_id":"sess-1","thread_id":"thr-2","tool_name":"shell"}"#,
            &env,
        );
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Working),
                app: Some("codex".to_string()),
                msg: Some("shell".to_string()),
                ..Default::default()
            })
        );
        let OscEvent::Resume(resume) = &events[1] else {
            panic!("expected Resume event");
        };
        assert_eq!(resume.argv, vec!["codex", "resume", "sess-1"]);

        // PermissionRequest -> Blocked(Permission)
        let wire = build_codex_osc(
            r#"{"hook_event_name":"PermissionRequest","tool_name":"apply_patch"}"#,
            &env,
        );
        let events = osc.feed(wire.as_bytes());
        assert_eq!(
            events,
            vec![OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Blocked),
                kind: Some(AttentionKind::Permission),
                app: Some("codex".to_string()),
                msg: Some("apply_patch".to_string()),
                ..Default::default()
            })]
        );

        // Stop -> Done
        let wire = build_codex_osc(r#"{"hook_event_name":"Stop"}"#, &env);
        let events = osc.feed(wire.as_bytes());
        assert_eq!(
            events,
            vec![OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Done),
                app: Some("codex".to_string()),
                ..Default::default()
            })]
        );

        // SessionEnd -> Clear + signed OSC 7577 clear
        let wire = build_codex_osc(r#"{"hook_event_name":"SessionEnd"}"#, &env);
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            OscEvent::AgentStatus(Osc7501Status {
                clear: true,
                app: Some("codex".to_string()),
                ..Default::default()
            })
        );
        let OscEvent::Resume(clear_payload) = &events[1] else {
            panic!("expected clear Resume event");
        };
        assert!(clear_payload.clear);
        assert!(verify_osc7577_mac(
            &clear_payload.raw_body,
            &clear_payload.mac,
            token
        ));
    }

    #[test]
    fn malformed_and_empty_json_are_silently_ignored() {
        let env = HookEnv {
            osc7577_token: Some("tok"),
            pid: 1,
            now_secs: 100,
        };
        for raw in ["", "   \n", "{bad json", "null", "[]", "42", "\"text\""] {
            assert!(build_claude_osc(raw, &env).is_empty(), "claude: {raw:?}");
            assert!(build_codex_osc(raw, &env).is_empty(), "codex: {raw:?}");
        }
        // Partial JSON with non-string fields still extracts valid string fields
        let wire = build_claude_osc(
            r#"{"hook_event_name":"PreToolUse","tool_name":null,"session_id":123}"#,
            &env,
        );
        let mut osc = OscInterceptor::new();
        let events = osc.feed(wire.as_bytes());
        assert_eq!(
            events,
            vec![OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Working),
                app: Some("claude".to_string()),
                ..Default::default()
            })]
        );
    }

    #[test]
    fn emit_argument_parsing_and_validation() {
        let cmd = parse_hook_command(&s(&[
            "emit",
            "--state",
            "blocked",
            "--kind",
            "input",
            "--msg=Need approval",
            "--progress",
            "75",
            "--app",
            "custom-agent",
            "--stdout",
            "--force",
        ]))
        .expect("valid emit args");
        assert_eq!(
            cmd,
            HookCommand::Emit {
                status: Osc7501Status {
                    state: Some(AgentState::Blocked),
                    clear: false,
                    id: None,
                    kind: Some(AttentionKind::Question),
                    progress: Some(75),
                    app: Some("custom-agent".to_string()),
                    title: None,
                    msg: Some("Need approval".to_string()),
                },
                to_stdout: true,
                force: true,
            }
        );

        let clear_cmd = parse_hook_command(&s(&["emit", "--state=clear"])).expect("clear state");
        assert_eq!(
            clear_cmd,
            HookCommand::Emit {
                status: Osc7501Status {
                    clear: true,
                    ..Default::default()
                },
                to_stdout: false,
                force: false,
            }
        );

        // Missing --state -> exit 2
        assert_eq!(parse_hook_command(&s(&["emit"])).unwrap_err().0, 2);
        // Invalid --state -> exit 2
        assert_eq!(
            parse_hook_command(&s(&["emit", "--state", "bogus"]))
                .unwrap_err()
                .0,
            2
        );
        // Invalid --kind -> exit 2
        assert_eq!(
            parse_hook_command(&s(&["emit", "--state", "blocked", "--kind", "bogus"]))
                .unwrap_err()
                .0,
            2
        );
        // Progress out of range -> exit 2
        assert_eq!(
            parse_hook_command(&s(&["emit", "--state", "working", "--progress", "101"]))
                .unwrap_err()
                .0,
            2
        );
        assert_eq!(
            parse_hook_command(&s(&["emit", "--state", "working", "--progress", "-5"]))
                .unwrap_err()
                .0,
            2
        );
        // Unknown option -> exit 2
        assert_eq!(
            parse_hook_command(&s(&["emit", "--state", "idle", "--unknown"]))
                .unwrap_err()
                .0,
            2
        );
    }

    #[test]
    fn print_config_snippets_are_valid_json_and_toml() {
        let claude_val: Value =
            serde_json::from_str(CLAUDE_CONFIG_JSON).expect("claude snippet must be valid JSON");
        let hooks = claude_val["hooks"]
            .as_object()
            .expect("claude snippet must have hooks object");
        for ev in [
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PermissionRequest",
            "Notification",
            "Stop",
            "SubagentStop",
            "SessionEnd",
        ] {
            assert!(hooks.contains_key(ev), "missing Claude hook event {ev}");
        }

        let codex_val: toml::Value =
            toml::from_str(CODEX_CONFIG_TOML).expect("codex snippet must be valid TOML");
        let codex_hooks = codex_val
            .get("hooks")
            .and_then(toml::Value::as_table)
            .expect("codex snippet must have [hooks] table");
        for ev in [
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PermissionRequest",
            "Stop",
            "SessionEnd",
        ] {
            assert!(
                codex_hooks.contains_key(ev),
                "missing Codex hook event {ev}"
            );
        }
    }
}
