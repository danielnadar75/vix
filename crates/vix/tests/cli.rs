use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use vix_core::{
    AgentState, AttentionKind, Osc7501Status, OscEvent, OscInterceptor, verify_osc7577_mac,
};

fn get_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vix"))
}

#[test]
fn cli_help_and_version_exit_zero() {
    let output = get_bin().arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("USAGE:"));
    assert!(stdout.contains(":help"));
    assert!(stdout.contains(":set rnu"));
    assert!(stdout.contains("~/.vixrc"));
    assert!(stdout.contains("man vix"));
    assert!(stdout.contains("--log"));
    assert!(stdout.contains("VIX_LOG"));
    assert!(stdout.contains(":perf"));
    assert!(stdout.contains("--update"));
    assert!(stdout.contains("<leader>e"));
    assert!(stdout.contains("review"));
    assert!(stdout.contains("hook"));

    let output = get_bin().arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn cli_missing_file_directory_and_invalid_utf8_exit_nonzero_with_stderr() {
    let dir = env::temp_dir();
    let output = get_bin().arg(&dir).arg("other.txt").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("directory") || stderr.contains("Is a directory"));

    let invalid_path = dir.join("invalid_utf8.txt");
    std::fs::write(&invalid_path, b"\xff\xff").unwrap();
    let output = get_bin().arg(&invalid_path).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("UTF-8") || stderr.contains("utf"));

    let output = get_bin().arg("-x").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Usage:"));
}

#[test]
fn cli_log_missing_value_exits_2() {
    let output = get_bin().arg("--log").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Usage:"));
}

#[test]
fn cli_update_empty_value_exits_2() {
    let output = get_bin().arg("--update=").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Usage:"));
}

#[test]
fn test_review_cli_e2e() {
    let temp_dir = std::env::temp_dir().join(format!("vix-e2e-test-{}", std::process::id()));
    fs::create_dir_all(&temp_dir).unwrap();

    Command::new("git")
        .arg("init")
        .current_dir(&temp_dir)
        .output()
        .unwrap();

    let vix = env!("CARGO_BIN_EXE_vix");

    // 1. Add
    let out = Command::new(vix)
        .args([
            "review",
            "add",
            "file.rs:42",
            "hello world",
            "--author",
            "test-agent",
        ])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 2. List --json
    let out = Command::new(vix)
        .args(["review", "list", "--json"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let json_str = String::from_utf8(out.stdout).unwrap();
    assert!(json_str.contains("hello world"));

    // 3. Resolve
    let out = Command::new(vix)
        .args(["review", "resolve", "1"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 4. List (empty)
    let out = Command::new(vix)
        .args(["review", "list"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("No open review comments."));

    // 5. List --all
    let out = Command::new(vix)
        .args(["review", "list", "--all"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("hello world"));

    // 6. Reopen
    let out = Command::new(vix)
        .args(["review", "reopen", "1"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 7. Delete
    let out = Command::new(vix)
        .args(["review", "delete", "1"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 8. Clear
    let out = Command::new(vix)
        .args(["review", "clear", "--resolved"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 9. Path
    let out = Command::new(vix)
        .args(["review", "path"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 10. Help
    let out = Command::new(vix)
        .args(["review", "--help"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 11. Invalid args
    let out = Command::new(vix)
        .args(["review", "invalid-subcmd"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));

    fs::remove_dir_all(&temp_dir).unwrap();
}

fn run_hook_with_stdin(
    args: &[&str],
    stdin_payload: &str,
    vix_terminal: Option<&str>,
    osc7577_token: Option<&str>,
) -> std::process::Output {
    let mut cmd = get_bin();
    cmd.arg("hook")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("VIX_TERMINAL")
        .env_remove("OSC7577_TOKEN");
    if let Some(val) = vix_terminal {
        cmd.env("VIX_TERMINAL", val);
    }
    if let Some(tok) = osc7577_token {
        cmd.env("OSC7577_TOKEN", tok);
    }
    let mut child = cmd.spawn().expect("spawn vix hook");
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_payload.as_bytes());
    }
    child.wait_with_output().expect("wait for vix hook")
}

#[test]
fn test_hook_claude_and_codex_e2e_osc_and_mac() {
    let claude_token = "e2e-claude-secret-token";
    let out = run_hook_with_stdin(
        &["claude", "--stdout", "--force"],
        r#"{"hook_event_name":"PreToolUse","session_id":"claude-s1","cwd":"/tmp/demo","tool_name":"Bash"}"#,
        None,
        Some(claude_token),
    );
    assert!(out.status.success());
    assert!(out.stderr.is_empty());

    let mut osc = OscInterceptor::new();
    let events = osc.feed(&out.stdout);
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
    assert_eq!(resume.argv, vec!["claude", "--resume", "claude-s1"]);
    assert_eq!(resume.cwd, Some(PathBuf::from("/tmp/demo")));
    assert_eq!(resume.app.as_deref(), Some("claude"));
    assert_eq!(resume.session_id.as_deref(), Some("claude-s1"));
    assert!(verify_osc7577_mac(
        &resume.raw_body,
        &resume.mac,
        claude_token
    ));

    // Claude SessionEnd emits state=clear + signed OSC 7577 clear
    let out = run_hook_with_stdin(
        &["claude", "--stdout", "--force"],
        r#"{"hook_event_name":"SessionEnd","session_id":"claude-s1"}"#,
        None,
        Some(claude_token),
    );
    assert!(out.status.success());
    let events = osc.feed(&out.stdout);
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[0],
        OscEvent::AgentStatus(Osc7501Status {
            clear: true,
            app: Some("claude".to_string()),
            ..Default::default()
        })
    );
    let OscEvent::Resume(clear_evt) = &events[1] else {
        panic!("expected clear Resume event, got {:?}", events[1]);
    };
    assert!(clear_evt.clear);
    assert!(verify_osc7577_mac(
        &clear_evt.raw_body,
        &clear_evt.mac,
        claude_token
    ));

    // Empty and invalid JSON stdin exit 0 cleanly with empty stdout
    for bad in ["", "{not-json"] {
        let out = run_hook_with_stdin(
            &["claude", "--stdout", "--force"],
            bad,
            None,
            Some(claude_token),
        );
        assert!(out.status.success());
        assert!(out.stdout.is_empty());
    }

    // Without --stdout, stdout MUST stay empty even with --force
    let out = run_hook_with_stdin(
        &["claude", "--force"],
        r#"{"hook_event_name":"Stop","session_id":"claude-s1"}"#,
        None,
        Some(claude_token),
    );
    assert!(out.status.success());
    assert!(out.stdout.is_empty());

    // Codex with thread_id fallback -> OSC 7501 + signed OSC 7577 (codex resume <id>)
    let codex_token = "e2e-codex-secret-token";
    let out = run_hook_with_stdin(
        &["codex", "--stdout", "--force"],
        r#"{"hook_event_name":"PermissionRequest","thread_id":"thr-42","cwd":"/tmp/codex","tool_name":"shell"}"#,
        None,
        Some(codex_token),
    );
    assert!(out.status.success());
    let events = osc.feed(&out.stdout);
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[0],
        OscEvent::AgentStatus(Osc7501Status {
            state: Some(AgentState::Blocked),
            kind: Some(AttentionKind::Permission),
            app: Some("codex".to_string()),
            msg: Some("shell".to_string()),
            ..Default::default()
        })
    );
    let OscEvent::Resume(resume) = &events[1] else {
        panic!("expected codex Resume event, got {:?}", events[1]);
    };
    assert_eq!(resume.argv, vec!["codex", "resume", "thr-42"]);
    assert_eq!(resume.cwd, Some(PathBuf::from("/tmp/codex")));
    assert_eq!(resume.app.as_deref(), Some("codex"));
    assert_eq!(resume.session_id.as_deref(), Some("thr-42"));
    assert!(verify_osc7577_mac(
        &resume.raw_body,
        &resume.mac,
        codex_token
    ));
}

#[test]
fn test_hook_zero_noise_guard() {
    // Outside vix (neither VIX_TERMINAL=1 nor OSC7577_TOKEN, and no --force): silent exit 0
    let out = run_hook_with_stdin(
        &["claude", "--stdout"],
        r#"{"hook_event_name":"PreToolUse","session_id":"s1","tool_name":"Bash"}"#,
        None,
        None,
    );
    assert!(out.status.success());
    assert!(out.stdout.is_empty());

    let out = run_hook_with_stdin(
        &["codex", "--stdout"],
        r#"{"hook_event_name":"Stop","session_id":"s2"}"#,
        Some("0"),
        Some(""),
    );
    assert!(out.status.success());
    assert!(out.stdout.is_empty());

    let out = run_hook_with_stdin(&["emit", "--state", "working", "--stdout"], "", None, None);
    assert!(out.status.success());
    assert!(out.stdout.is_empty());

    // Inside vix via VIX_TERMINAL=1 (no token) -> emits OSC 7501 only
    let out = run_hook_with_stdin(
        &["claude", "--stdout"],
        r#"{"hook_event_name":"Stop","session_id":"s1"}"#,
        Some("1"),
        None,
    );
    assert!(out.status.success());
    let mut osc = OscInterceptor::new();
    let events = osc.feed(&out.stdout);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0],
        OscEvent::AgentStatus(Osc7501Status {
            state: Some(AgentState::Done),
            app: Some("claude".to_string()),
            ..Default::default()
        })
    );

    // Inside vix via OSC7577_TOKEN (without VIX_TERMINAL) -> emits OSC 7501 + OSC 7577
    let out = run_hook_with_stdin(
        &["codex", "--stdout"],
        r#"{"hook_event_name":"SessionStart","session_id":"s9"}"#,
        None,
        Some("tok-only"),
    );
    assert!(out.status.success());
    let events = osc.feed(&out.stdout);
    assert_eq!(events.len(), 2);
}

#[test]
fn test_hook_print_config_and_help() {
    for flag in ["--help", "-h", "help"] {
        let out = get_bin().args(["hook", flag]).output().unwrap();
        assert!(out.status.success());
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(stdout.contains("vix hook"));
        assert!(stdout.contains("print-config"));
    }

    let out = get_bin()
        .args(["hook", "print-config", "claude"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    let parsed: serde_json::Value =
        serde_json::from_str(&stdout).expect("claude print-config must emit valid JSON");
    assert!(parsed["hooks"].is_object());
    assert!(stdout.contains("vix hook claude"));

    let out = get_bin()
        .args(["hook", "print-config", "codex"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    let parsed: toml::Value =
        toml::from_str(&stdout).expect("codex print-config must emit valid TOML");
    assert!(
        parsed
            .get("hooks")
            .and_then(toml::Value::as_table)
            .is_some()
    );
    assert!(stdout.contains("vix hook codex"));

    let out = get_bin()
        .args(["hook", "print-config", "unknown"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn test_hook_emit_e2e_and_validation() {
    let out = run_hook_with_stdin(
        &[
            "emit",
            "--state",
            "blocked",
            "--kind",
            "permission",
            "--msg",
            "Allow rm?",
            "--progress",
            "50",
            "--app",
            "my-agent",
            "--stdout",
            "--force",
        ],
        "",
        None,
        None,
    );
    assert!(out.status.success());
    let mut osc = OscInterceptor::new();
    let events = osc.feed(&out.stdout);
    assert_eq!(
        events,
        vec![OscEvent::AgentStatus(Osc7501Status {
            state: Some(AgentState::Blocked),
            kind: Some(AttentionKind::Permission),
            progress: Some(50),
            app: Some("my-agent".to_string()),
            msg: Some("Allow rm?".to_string()),
            ..Default::default()
        })]
    );

    // Invalid state, progress, kind, or missing state -> exit 2 with stderr
    for bad_args in [
        &["emit"][..],
        &["emit", "--state", "nope"][..],
        &["emit", "--state", "working", "--progress", "101"][..],
        &["emit", "--state", "working", "--progress", "abc"][..],
        &["emit", "--state", "blocked", "--kind", "nope"][..],
    ] {
        let out = run_hook_with_stdin(bad_args, "", None, None);
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for {:?}",
            bad_args
        );
        assert!(!out.stderr.is_empty());
    }
}
