use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use vix_core::{
    AgentState, AttentionKind, Osc7501Status, OscEvent, OscInterceptor, verify_osc7577_mac,
};

fn get_bin() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vix"));
    cmd.env("VIX_STATE_DIR", env::temp_dir().join("vix-cli-test-state"));
    cmd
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
    assert!(stdout.contains("--skill"));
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
fn cli_skill_prints_valid_concise_skill_md() {
    let output = get_bin().arg("--skill").output().unwrap();
    assert!(output.status.success());
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr, got: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    let expected = include_str!("../../../skills/vix/SKILL.md");
    assert_eq!(stdout, expected);

    // Valid YAML frontmatter with name: vix and description
    assert!(stdout.starts_with("---\n"));
    let frontmatter = stdout
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map(|(fm, _)| fm)
        .expect("SKILL.md must start with valid YAML frontmatter delimited by ---");
    assert!(frontmatter.lines().any(|line| line.trim() == "name: vix"));
    assert!(
        frontmatter
            .lines()
            .any(|line| line.trim_start().starts_with("description:"))
    );

    // Core topics documented
    assert!(stdout.contains("VIX_TERMINAL=1"));
    assert!(stdout.contains("vix review"));
    assert!(stdout.contains("vix hook"));
    assert!(stdout.contains("OSC 7501"));
    assert!(stdout.contains("OSC 7577"));
    assert!(stdout.contains("OSC7577_TOKEN"));
    assert!(stdout.contains("/dev/tty"));
    assert!(stdout.contains("~/.vixrc"));

    // Context-budget guardrails so the skill never bloats agent context
    let line_count = stdout.lines().count();
    assert!(
        line_count <= 80,
        "SKILL.md too long: {} lines (limit 80)",
        line_count
    );
    assert!(
        stdout.len() <= 3500,
        "SKILL.md too large: {} bytes (limit 3500)",
        stdout.len()
    );
}

#[test]
fn cli_skill_rejects_extra_args_with_exit_2() {
    let output = get_bin().args(["--skill", "extra.md"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Usage:"));

    let output = get_bin().args(["foo.rs", "--skill"]).output().unwrap();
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

    // Claude SessionEnd emits ONLY OSC 7501 state=clear (must preserve OSC 7577 resume metadata)
    let out = run_hook_with_stdin(
        &["claude", "--stdout", "--force"],
        r#"{"hook_event_name":"SessionEnd","session_id":"claude-s1"}"#,
        None,
        Some(claude_token),
    );
    assert!(out.status.success());
    let events = osc.feed(&out.stdout);
    assert_eq!(
        events,
        vec![OscEvent::AgentStatus(Osc7501Status {
            clear: true,
            app: Some("claude".to_string()),
            ..Default::default()
        })]
    );

    // Claude SubagentStop must NOT emit state=done or clobber resume metadata
    let out = run_hook_with_stdin(
        &["claude", "--stdout", "--force"],
        r#"{"hook_event_name":"SubagentStop","session_id":"claude-sub"}"#,
        None,
        Some(claude_token),
    );
    assert!(out.status.success());
    assert!(out.stdout.is_empty());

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

    // Codex SessionEnd emits ONLY OSC 7501 state=clear (must preserve OSC 7577 resume metadata)
    let out = run_hook_with_stdin(
        &["codex", "--stdout", "--force"],
        r#"{"hook_event_name":"SessionEnd","thread_id":"thr-42"}"#,
        None,
        Some(codex_token),
    );
    assert!(out.status.success());
    let events = osc.feed(&out.stdout);
    assert_eq!(
        events,
        vec![OscEvent::AgentStatus(Osc7501Status {
            clear: true,
            app: Some("codex".to_string()),
            ..Default::default()
        })]
    );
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
    assert!(
        parsed["hooks"].get("SubagentStop").is_none(),
        "print-config claude must not include SubagentStop"
    );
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

#[cfg(unix)]
#[test]
fn test_hook_real_pty_writes_to_dev_tty_and_preserves_resume_on_session_end() {
    use std::time::{Duration, Instant};
    use vix_core::{BufferKind, TerminalSession};

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sh_quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\\''"))
    }

    fn drain_session(session: &mut TerminalSession) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while session.is_live() && Instant::now() < deadline {
            let _ = session.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !session.is_live(),
            "expected PTY hook command to finish exit and EOF within 5s"
        );
        assert_eq!(session.meta.exited, Some(0));
    }

    let temp_dir = env::temp_dir().join(format!("vix-hook-pty-e2e-{}", std::process::id()));
    fs::create_dir_all(&temp_dir).unwrap();
    let _guard = TempDirGuard(temp_dir.clone());

    let pre_tool_path = temp_dir.join("pre_tool.json");
    let session_end_path = temp_dir.join("session_end.json");
    let stdout1_path = temp_dir.join("stdout1.txt");
    let stdout2_path = temp_dir.join("stdout2.txt");
    let script1_path = temp_dir.join("run_pre_tool.sh");
    let script2_path = temp_dir.join("run_lifecycle.sh");

    fs::write(
        &pre_tool_path,
        r#"{"hook_event_name":"PreToolUse","session_id":"pty-sess-1","cwd":"/tmp/pty-demo","tool_name":"Bash"}"#,
    )
    .unwrap();
    fs::write(
        &session_end_path,
        r#"{"hook_event_name":"SessionEnd","session_id":"pty-sess-1"}"#,
    )
    .unwrap();

    let vix_q = sh_quote(env!("CARGO_BIN_EXE_vix"));
    let pre_q = sh_quote(&pre_tool_path.to_string_lossy());
    let end_q = sh_quote(&session_end_path.to_string_lossy());
    let out1_q = sh_quote(&stdout1_path.to_string_lossy());
    let out2_q = sh_quote(&stdout2_path.to_string_lossy());

    // 1. Real controlling PTY: `vix hook claude` (no --stdout, no --force) writes
    // OSC 7501 + signed OSC 7577 directly to /dev/tty while redirected stdout stays empty.
    fs::write(
        &script1_path,
        format!("{vix_q} hook claude < {pre_q} > {out1_q}\n"),
    )
    .unwrap();
    let cmd1 = format!("/bin/sh {}", sh_quote(&script1_path.to_string_lossy()));
    let mut session =
        TerminalSession::spawn(Some(&cmd1), Some(&temp_dir), 80, 24, BufferKind::Terminal)
            .expect("spawn PTY for PreToolUse hook");
    drain_session(&mut session);

    assert!(
        fs::read(&stdout1_path).unwrap().is_empty(),
        "vix hook stdout must remain empty when writing to /dev/tty"
    );
    assert_eq!(session.meta.status, AgentState::Working);
    assert_eq!(session.meta.status_msg.as_deref(), Some("Bash"));
    let resume = session
        .meta
        .resume
        .as_ref()
        .expect("expected signed OSC 7577 resume metadata delivered via /dev/tty");
    assert_eq!(resume.argv, vec!["claude", "--resume", "pty-sess-1"]);
    assert_eq!(resume.cwd, Some(PathBuf::from("/tmp/pty-demo")));
    assert_eq!(resume.app.as_deref(), Some("claude"));
    assert_eq!(resume.session_id.as_deref(), Some("pty-sess-1"));

    // 2. Full lifecycle in one real PTY: PreToolUse followed by SessionEnd clears
    // OSC 7501 status back to Idle while preserving OSC 7577 meta.resume for `R`.
    fs::write(
        &script2_path,
        format!(
            "{vix_q} hook claude < {pre_q} > {out1_q} && {vix_q} hook claude < {end_q} > {out2_q}\n"
        ),
    )
    .unwrap();
    let cmd2 = format!("/bin/sh {}", sh_quote(&script2_path.to_string_lossy()));
    let mut session =
        TerminalSession::spawn(Some(&cmd2), Some(&temp_dir), 80, 24, BufferKind::Terminal)
            .expect("spawn PTY for PreToolUse + SessionEnd lifecycle");
    drain_session(&mut session);

    assert!(fs::read(&stdout1_path).unwrap().is_empty());
    assert!(fs::read(&stdout2_path).unwrap().is_empty());
    assert_eq!(session.meta.status, AgentState::Idle);
    assert_eq!(session.meta.status_msg, None);
    let resume = session
        .meta
        .resume
        .as_ref()
        .expect("SessionEnd must preserve OSC 7577 resume metadata");
    assert_eq!(resume.argv, vec!["claude", "--resume", "pty-sess-1"]);
    assert_eq!(resume.cwd, Some(PathBuf::from("/tmp/pty-demo")));
    assert_eq!(resume.app.as_deref(), Some("claude"));
    assert_eq!(resume.session_id.as_deref(), Some("pty-sess-1"));
}

#[test]
fn test_review_cli_terminal_kind_and_session_filters_e2e() {
    let temp_dir = std::env::temp_dir().join(format!("vix-e2e-term-review-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    Command::new("git")
        .arg("init")
        .current_dir(&temp_dir)
        .output()
        .unwrap();

    // Seed store with 1 file comment + 2 terminal comments across different sessions
    let store_path = vix_core::resolve_review_store_path(&temp_dir).unwrap();
    let mut store = vix_core::ReviewStore::default();
    store.add(
        "src/lib.rs".to_string(),
        12,
        vix_core::ReviewSide::New,
        "pub fn foo() {}".to_string(),
        "human".to_string(),
        "file comment".to_string(),
    );
    let claude_id = store
        .add_terminal_comment(
            "claude".to_string(),
            5,
            "error[E0382]: borrow of moved value".to_string(),
            "clone here instead".to_string(),
            "human".to_string(),
        )
        .id;
    store.set_delivered(claude_id, true);
    store.add_terminal_comment(
        "codex".to_string(),
        9,
        "test failed".to_string(),
        "rerun with --nocapture".to_string(),
        "human".to_string(),
    );
    store.save(&store_path).unwrap();

    let vix = env!("CARGO_BIN_EXE_vix");

    // --kind terminal returns both terminal comments and excludes file comment
    let out = Command::new(vix)
        .args(["review", "list", "--kind", "terminal"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("clone here instead") && stdout.contains("[sent]"));
    assert!(stdout.contains("rerun with --nocapture"));
    assert!(!stdout.contains("file comment"));

    // --kind terminal --session claude --json returns only claude's terminal comment
    let out = Command::new(vix)
        .args([
            "review",
            "list",
            "--kind",
            "terminal",
            "--session",
            "claude",
            "--json",
        ])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let json_out = String::from_utf8(out.stdout).unwrap();
    assert!(json_out.contains("\"kind\": \"terminal\""));
    assert!(json_out.contains("\"session_title\": \"claude\""));
    assert!(json_out.contains("\"delivered\": true"));
    assert!(json_out.contains("clone here instead"));
    assert!(!json_out.contains("codex"));
    assert!(!json_out.contains("file comment"));

    // --kind file returns only file comment
    let out = Command::new(vix)
        .args(["review", "list", "--kind=file"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("file comment"));
    assert!(!stdout.contains("clone here instead"));

    // Resolve terminal comment by ID works identically to file comments
    let out = Command::new(vix)
        .args(["review", "resolve", &format!("#{claude_id}")])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // Invalid --kind exits 2
    let out = Command::new(vix)
        .args(["review", "list", "--kind", "invalid"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));

    let _ = fs::remove_dir_all(&temp_dir);
}
