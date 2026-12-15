use std::path::PathBuf;
use std::time::{Duration, Instant};
use vix_core::command::{Command, TablineFilter};
use vix_core::layout_tree::LayoutRect;
use vix_core::osc::{
    AgentState, AttentionKind, MAX_OSC99_BYTES, MAX_PENDING_OSC99, OscEvent, OscInterceptor,
};
use vix_core::picker::{PickerBufferFilter, PickerKind};
use vix_core::{
    AppState, Buffer, BufferKind, Config, DocId, KeyCode, KeyEvent, Mode, Modifiers, MouseKind,
    SidebarKind, TermSnapshot, TerminalSession,
};

// ============================================================================
// Test Harness Helpers
// ============================================================================

fn make_app(text: &str) -> AppState {
    let mut app = AppState::new(Buffer::from_text(text, None), &Config::default());
    app.set_workspace_area(LayoutRect {
        x: 0,
        y: 0,
        width: 80,
        height: 24,
    });
    app.dispatch(Command::SetViewportSize {
        width: 80,
        height: 24,
    });
    app
}

fn key_char(ch: char) -> KeyEvent {
    KeyEvent::plain(KeyCode::Char(ch))
}

fn key_ctrl(ch: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(ch), Modifiers::CTRL)
}

fn press_ctrl_space(app: &mut AppState) {
    app.handle_key(key_ctrl(' '));
}

fn press_esc(app: &mut AppState) {
    app.handle_key(KeyEvent::plain(KeyCode::Esc));
}

fn assert_snapshot_invariants(snap: &TermSnapshot, ctx: &str) {
    assert!(snap.rows >= 1, "[{ctx}] rows must be >= 1");
    assert!(snap.cols >= 2, "[{ctx}] cols must be >= 2");
    assert_eq!(
        snap.cells.len(),
        snap.rows,
        "[{ctx}] cells.len() must match rows"
    );
    for (r, row) in snap.cells.iter().enumerate() {
        assert_eq!(
            row.len(),
            snap.cols,
            "[{ctx}] row {r} len ({}) != cols ({})",
            row.len(),
            snap.cols
        );
        for (c, cell) in row.iter().enumerate() {
            let sym = cell.symbol();
            assert!(!sym.is_empty(), "[{ctx}] empty symbol at ({r}, {c})");
        }
    }
    assert!(
        snap.cursor.0 < snap.rows && snap.cursor.1 < snap.cols,
        "[{ctx}] cursor {:?} out of bounds ({}x{})",
        snap.cursor,
        snap.rows,
        snap.cols
    );
    if let Some((vr, vc)) = snap.vi_cursor {
        assert!(
            vr < snap.rows && vc < snap.cols,
            "[{ctx}] vi_cursor ({vr}, {vc}) out of bounds ({}x{})",
            snap.rows,
            snap.cols
        );
    }
    assert!(
        snap.display_offset <= snap.history_size,
        "[{ctx}] display_offset ({}) > history_size ({})",
        snap.display_offset,
        snap.history_size
    );
}

// ============================================================================
// 1. Two-Way Ctrl+Space & Ctrl+\ Ctrl+n Round-Trips + Pending-State Clearing
// ============================================================================

#[test]
fn cat1_two_way_ctrl_space_and_ctrl_backslash_roundtrips_clear_pending_state() {
    let mut app = make_app("scratch file");
    let mut session = TerminalSession::new_headless(60, 12, "/bin/zsh", BufferKind::Terminal);
    for i in 0..30 {
        session.feed_bytes(format!("line_{i:02} alpha beta\r\n").as_bytes());
    }
    app.attach_terminal_session(session, None);

    assert_eq!(app.mode, Mode::Terminal);
    assert!(!app.terminal.as_ref().unwrap().is_vi_mode());
    assert_eq!(app.key_mapper.pending_keys(), None);

    // 1. Ctrl+Space exits Mode::Terminal -> Mode::Normal (Vi copy mode active)
    press_ctrl_space(&mut app);
    assert_eq!(app.mode, Mode::Normal);
    assert!(app.terminal.as_ref().unwrap().is_vi_mode());
    assert_eq!(app.key_mapper.pending_keys(), None);

    // Scroll up into history in Normal mode, then set a pending prefix (`g`)
    app.handle_key(key_char('g'));
    assert_eq!(app.key_mapper.pending_keys(), Some("g"));
    app.handle_key(key_char('g'));
    assert_eq!(app.key_mapper.pending_keys(), None);
    assert!(app.terminal.as_ref().unwrap().display_offset() > 0);

    // Leave a dangling Normal-mode pending prefix (`<leader>` / space) before toggling back
    app.handle_key(key_char(' '));
    assert!(app.key_mapper.pending_keys().is_some());

    // Ctrl+Space from Normal mode clears pending keys, snaps to bottom, and re-enters Mode::Terminal
    press_ctrl_space(&mut app);
    assert_eq!(app.mode, Mode::Terminal);
    assert_eq!(app.key_mapper.pending_keys(), None);
    assert!(!app.terminal.as_ref().unwrap().is_vi_mode());
    assert_eq!(app.terminal.as_ref().unwrap().display_offset(), 0);

    // 2. Ctrl+\ sets terminal escape prefix, then Ctrl+n exits Mode::Terminal and clears pending state
    app.handle_key(key_ctrl('\\'));
    assert!(
        app.key_mapper.pending_keys().is_some(),
        "Ctrl+\\ in Mode::Terminal should set pending escape prefix"
    );
    app.handle_key(key_ctrl('n'));
    assert_eq!(app.mode, Mode::Normal);
    assert!(app.terminal.as_ref().unwrap().is_vi_mode());
    assert_eq!(app.key_mapper.pending_keys(), None);

    // Also test Ctrl+\ followed by Ctrl+N (uppercase) and Ctrl+\ followed by non-escape key
    press_ctrl_space(&mut app);
    assert_eq!(app.mode, Mode::Terminal);
    let _ = app.terminal.as_mut().unwrap().drain_captured_pty_writes();

    app.handle_key(key_ctrl('\\'));
    assert!(app.key_mapper.pending_keys().is_some());
    app.handle_key(key_char('x'));
    assert_eq!(app.mode, Mode::Terminal);
    assert_eq!(app.key_mapper.pending_keys(), None);
    assert_eq!(
        app.terminal.as_mut().unwrap().drain_captured_pty_writes(),
        vec![b"x".to_vec()]
    );

    app.handle_key(key_ctrl('\\'));
    app.handle_key(key_ctrl('N'));
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.key_mapper.pending_keys(), None);

    // 3. Ctrl+\0 (NUL fallback emitted by some terminals for Ctrl+Space) works both ways too
    app.handle_key(key_ctrl('\0'));
    assert_eq!(app.mode, Mode::Terminal);
    app.handle_key(key_ctrl('\0'));
    assert_eq!(app.mode, Mode::Normal);

    // 4. Visual, VisualLine, and VisualBlock -> Ctrl+Space returns cleanly to Mode::Terminal
    for (enter_key, expected_mode) in [
        (key_char('v'), Mode::Visual),
        (key_char('V'), Mode::VisualLine),
        (key_ctrl('v'), Mode::VisualBlock),
    ] {
        assert_eq!(app.mode, Mode::Normal);
        app.handle_key(enter_key);
        assert_eq!(app.mode, expected_mode);
        app.handle_key(key_char('l'));

        press_ctrl_space(&mut app);
        assert_eq!(app.mode, Mode::Terminal);
        assert_eq!(app.visual_anchor, None);
        assert_eq!(app.key_mapper.pending_keys(), None);
        assert!(!app.terminal.as_ref().unwrap().is_vi_mode());

        // Return to Normal for next Visual variant
        press_ctrl_space(&mut app);
        assert_eq!(app.mode, Mode::Normal);
    }

    // 5. On a regular file buffer, Ctrl+Space in Normal mode is a harmless no-op
    let mut file_app = make_app("hello world");
    press_ctrl_space(&mut file_app);
    assert_eq!(file_app.mode, Mode::Normal);
    assert_eq!(file_app.key_mapper.pending_keys(), None);
}

// ============================================================================
// 2. Alt-Screen Normal-Mode Scroll Forwarding (SGR 1006 + ALTERNATE_SCROLL)
// ============================================================================

#[test]
fn cat2_alt_screen_normal_scroll_forwarding_and_visual_selection_suppression() {
    let mut app = make_app("file");
    let mut session = TerminalSession::new_headless(80, 20, "claude", BufferKind::Agent);
    // Enter alt-screen + SGR 1006 mouse tracking
    session.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
    for row in 0..20 {
        session.feed_bytes(format!("\x1b[{};1Halt_row_{row:02}", row + 1).as_bytes());
    }
    app.attach_terminal_session(session, None);
    let _ = app.terminal.as_mut().unwrap().drain_captured_pty_writes();

    // Switch to Normal / Vi Copy mode via Ctrl+Space
    press_ctrl_space(&mut app);
    assert_eq!(app.mode, Mode::Normal);
    assert!(app.terminal.as_ref().unwrap().is_alt_screen());
    assert!(app.terminal.as_ref().unwrap().is_vi_mode());

    // Move to top edge (`gg`), then push up with `k` -> 1 SGR wheel-up tick at viewport center (40, 10)
    app.handle_key(key_char('g'));
    app.handle_key(key_char('g'));
    assert!(
        app.terminal
            .as_mut()
            .unwrap()
            .drain_captured_pty_writes()
            .is_empty()
    );
    app.handle_key(key_char('k'));
    assert_eq!(
        app.terminal.as_mut().unwrap().drain_captured_pty_writes(),
        vec![b"\x1b[<64;40;10M".to_vec()]
    );

    // Move to bottom edge (`G`), then push down with `j` -> 1 SGR wheel-down tick
    app.handle_key(key_char('G'));
    assert!(
        app.terminal
            .as_mut()
            .unwrap()
            .drain_captured_pty_writes()
            .is_empty()
    );
    app.handle_key(key_char('j'));
    assert_eq!(
        app.terminal.as_mut().unwrap().drain_captured_pty_writes(),
        vec![b"\x1b[<65;40;10M".to_vec()]
    );

    // `{` at top edge and `}` at bottom edge forward 3 ticks
    app.handle_key(key_char('g'));
    app.handle_key(key_char('g'));
    app.handle_key(key_char('{'));
    app.handle_key(key_char('G'));
    app.handle_key(key_char('}'));
    assert_eq!(
        app.terminal.as_mut().unwrap().drain_captured_pty_writes(),
        vec![b"\x1b[<64;40;10M".repeat(3), b"\x1b[<65;40;10M".repeat(3)]
    );

    // Ctrl+u / Ctrl+d forward 3 ticks; Ctrl+b / Ctrl+f and PageUp / PageDown forward 6 ticks
    app.handle_key(key_ctrl('u'));
    app.handle_key(key_ctrl('d'));
    app.handle_key(key_ctrl('b'));
    app.handle_key(key_ctrl('f'));
    app.handle_key(KeyEvent::plain(KeyCode::PageUp));
    app.handle_key(KeyEvent::plain(KeyCode::PageDown));
    assert_eq!(
        app.terminal.as_mut().unwrap().drain_captured_pty_writes(),
        vec![
            b"\x1b[<64;40;10M".repeat(3),
            b"\x1b[<65;40;10M".repeat(3),
            b"\x1b[<64;40;10M".repeat(6),
            b"\x1b[<65;40;10M".repeat(6),
            b"\x1b[<64;40;10M".repeat(6),
            b"\x1b[<65;40;10M".repeat(6),
        ]
    );

    // Mouse wheel through AppState::handle_pane_mouse in Normal mode forwards SGR wheel at clicked coords
    let active_pane = app.active_pane;
    assert!(app.handle_pane_mouse(active_pane, MouseKind::ScrollUp, 17, 9, Modifiers::NONE));
    assert!(app.handle_pane_mouse(active_pane, MouseKind::ScrollDown, 17, 9, Modifiers::NONE));
    assert_eq!(
        app.terminal.as_mut().unwrap().drain_captured_pty_writes(),
        vec![b"\x1b[<64;17;9M".to_vec(), b"\x1b[<65;17;9M".to_vec()]
    );

    // Active Visual selection (Char, Line, Block) MUST suppress all alt-screen scroll forwarding!
    for visual_trigger in [key_char('v'), key_char('V'), key_ctrl('v')] {
        app.handle_key(key_char('g'));
        app.handle_key(key_char('g'));
        app.handle_key(visual_trigger);

        app.handle_key(key_char('k'));
        app.handle_key(key_char('{'));
        app.handle_key(key_ctrl('u'));
        app.handle_key(key_ctrl('d'));
        app.handle_key(key_ctrl('b'));
        app.handle_key(key_ctrl('f'));
        app.handle_key(KeyEvent::plain(KeyCode::PageUp));
        app.handle_key(KeyEvent::plain(KeyCode::PageDown));
        assert!(!app.handle_pane_mouse(active_pane, MouseKind::ScrollUp, 10, 5, Modifiers::NONE));
        assert!(!app.handle_pane_mouse(active_pane, MouseKind::ScrollDown, 10, 5, Modifiers::NONE));
        assert!(
            app.terminal
                .as_mut()
                .unwrap()
                .drain_captured_pty_writes()
                .is_empty(),
            "Visual selection must suppress alt-screen PTY scroll forwarding"
        );

        press_esc(&mut app);
        assert_eq!(app.mode, Mode::Normal);
    }

    // Switch off mouse tracking and enable ALTERNATE_SCROLL (?1007h) + DECCKM (?1h)
    app.terminal
        .as_mut()
        .unwrap()
        .feed_bytes(b"\x1b[?1000l\x1b[?1006l\x1b[?1007h\x1b[?1h");
    let _ = app.terminal.as_mut().unwrap().drain_captured_pty_writes();

    app.handle_key(key_char('g'));
    app.handle_key(key_char('g'));
    app.handle_key(key_char('k'));
    app.handle_key(key_ctrl('d'));
    app.handle_key(KeyEvent::plain(KeyCode::PageUp));
    assert!(app.handle_pane_mouse(active_pane, MouseKind::ScrollDown, 10, 5, Modifiers::NONE));
    assert_eq!(
        app.terminal.as_mut().unwrap().drain_captured_pty_writes(),
        vec![
            b"\x1bOA".to_vec(),
            b"\x1bOB".repeat(3),
            b"\x1bOA".repeat(6),
            b"\x1bOB".repeat(3),
        ]
    );

    // Disable DECCKM (?1l) -> ALTERNATE_SCROLL emits CSI A / CSI B arrows
    app.terminal.as_mut().unwrap().feed_bytes(b"\x1b[?1l");
    app.handle_key(key_ctrl('u'));
    app.handle_key(key_ctrl('f'));
    assert_eq!(
        app.terminal.as_mut().unwrap().drain_captured_pty_writes(),
        vec![b"\x1b[A".repeat(3), b"\x1b[B".repeat(6)]
    );
}

// ============================================================================
// 3. Narrow Terminal (2x2) & Rapid Resize Stress with Multi-Byte / Wide / ZWJ
// ============================================================================

#[test]
fn cat3_narrow_terminal_and_rapid_resize_unicode_stress() {
    let mut session = TerminalSession::new_headless(2, 2, "/bin/sh", BufferKind::Terminal);
    assert_eq!(session.cols(), 2);
    assert_eq!(session.rows(), 2);

    let unicode_corpus = [
        "你好世界日本語\r\n",
        "👨‍👩‍👧‍👦 family ZWJ\r\n",
        "e\u{0301} a\u{0300}\u{0323} #\u{FE0F} ❤️\r\n",
        "\x1b[1;38;2;255;120;40m🌈🚀🦀漢字e\u{0301}\x1b[0m\r\n",
        "\x1b]133;A\x07$ echo 你好👨‍👩‍👧‍👦e\u{0301}#\u{FE0F}\r\n",
    ];

    for (idx, chunk) in unicode_corpus.iter().enumerate() {
        session.feed_bytes(chunk.as_bytes());
        let snap = session.snapshot();
        assert_snapshot_invariants(&snap, &format!("initial 2x2 feed {idx}"));
    }

    // Rapid resize stress including degenerate (0,0) and (1,1) dimensions
    let resize_plan: &[(u16, u16)] = &[
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 2),
        (80, 24),
        (2, 1),
        (5, 3),
        (2, 2),
        (120, 40),
        (4, 2),
        (2, 2),
    ];

    for &(cols, rows) in resize_plan {
        session.resize(cols, rows);
        session.feed_bytes("中e\u{0301}👨‍👩‍👧‍👦#\u{FE0F}\r\n".as_bytes());
        let snap = session.snapshot();
        assert_snapshot_invariants(&snap, &format!("resize ({cols}x{rows}) primary"));
    }

    // Exercise Vi copy mode & scrollback extraction at narrow 2x2
    session.enter_vi_mode();
    let _ = session.vi_apply_motion(vix_core::Motion::FileStart, 1);
    assert_snapshot_invariants(&session.snapshot(), "vi FileStart at 2x2");
    let _ = session.vi_move_dir(vix_core::Direction::Down, 5);
    let _ = session.vi_move_dir(vix_core::Direction::Right, 10);
    let _ = session.vi_search("e\u{0301}", true);
    assert_snapshot_invariants(&session.snapshot(), "vi search at 2x2");
    session.vi_start_selection(vix_core::command::VisualKind::Char);
    let _ = session.vi_move_dir(vix_core::Direction::Down, 2);
    let _ = session.vi_yank_selection();
    let text = session.scrollback_text();
    assert!(!text.is_empty());
    session.exit_vi_mode();

    // Alt-screen narrow resize stress too
    session.feed_bytes(b"\x1b[?1049h");
    for &(cols, rows) in &[(2, 2), (1, 1), (10, 4), (2, 2)] {
        session.resize(cols, rows);
        session.feed_bytes("你好👨‍👩‍👧‍👦e\u{0301}#\u{FE0F}".as_bytes());
        assert_snapshot_invariants(&session.snapshot(), &format!("alt-screen ({cols}x{rows})"));
    }
    session.feed_bytes(b"\x1b[?1049l");
    assert_snapshot_invariants(&session.snapshot(), "after alt-screen exit");
}

// ============================================================================
// 4. Malformed / Adversarial / Unterminated / Oversized OSC Stream Fuzzing
// ============================================================================

#[test]
fn cat4_adversarial_malformed_unterminated_and_oversized_osc_fuzzing() {
    let mut osc = OscInterceptor::new();
    let mut session = TerminalSession::new_headless(40, 10, "/bin/sh", BufferKind::Terminal);

    let adversarial_inputs: &[&[u8]] = &[
        // Unterminated OSC aborted by CAN (0x18) / SUB (0x1A) / fresh ESC ]
        b"\x1b]7501;state=blocked:msg=unterminated\x18",
        b"\x1b]99;i=cut:d=0;partial\x1a",
        b"\x1b]2;never_terminated",
        b"\x1b]2;recovered_title\x07",
        // Invalid UTF-8 bytes embedded in every OSC family
        b"\x1b]0;\xff\xfe\xc0\xafbad_title\x07",
        b"\x1b]7;file://host/\xff\xfe%ZZ%2\x07",
        b"\x1b]7;not-a-file-uri\x07",
        b"\x1b]7;file://onlyhost\x07",
        b"\x1b]9;\xff\xfe\x80\x07",
        b"\x1b]9;4;99;notnum\x07",
        b"\x1b]9;4;1;99999999999999999\x07",
        b"\x1b]9;4;2;-5\x07",
        b"\x1b]9;4\x07",
        b"\x1b]99\x07",
        b"\x1b]99;malformed_no_eq:e=1:d=1;\xff\xfe!!!\x07",
        b"\x1b]99;i=bad:d=1:p=unknown;ignored\x07",
        b"\x1b]777;notnotify;a;b\x07",
        b"\x1b]777;notify;\xff\xfe;\x80\x81\x07",
        b"\x1b]133\x07",
        b"\x1b]133;Z\x07",
        b"\x1b]133;D;not_an_int\x07",
        b"\x1b]133;D;99999999999999999999999999\x07",
        b"\x1b]7501;\x07",
        b"\x1b]7501;::::noeq:state=unknown:kind=nope:progress=abc:msg=\xff\xfe\x07",
        b"\x1b]7501;progress=999999999:title=!!!:msg=SGVs===\x07",
    ];

    for payload in adversarial_inputs {
        let _ = osc.feed(payload);
        let _ = session.feed_bytes(payload);
    }
    assert_eq!(session.meta.title.as_deref(), Some("!!!"));
    assert_eq!(session.meta.progress, None);
    assert_snapshot_invariants(&session.snapshot(), "after adversarial OSC inputs");

    // Oversized OSC 99 flood: 64 distinct unfinished IDs with huge IDs and 8 KiB payloads
    let mut flood_osc = OscInterceptor::new();
    let huge_id = "x".repeat(4096);
    let huge_body = "é".repeat(4096); // 8192 bytes (> MAX_OSC99_BYTES)
    for i in 0..64 {
        let seq = format!("\x1b]99;i={i}_{huge_id}:d=0:p=body;{huge_body}\x07");
        assert!(flood_osc.feed(seq.as_bytes()).is_empty());
        assert!(
            flood_osc.pending_osc99_count() <= MAX_PENDING_OSC99,
            "pending OSC 99 count ({}) exceeded MAX_PENDING_OSC99 ({MAX_PENDING_OSC99})",
            flood_osc.pending_osc99_count()
        );
    }

    // Finalizing a large multi-part OSC 99 strictly caps combined title+body to MAX_OSC99_BYTES
    let mut cap_osc = OscInterceptor::new();
    let chunk = "漢".repeat(1000); // 3000 bytes
    assert!(
        cap_osc
            .feed(format!("\x1b]99;i=cap:d=0:p=title;{chunk}\x07").as_bytes())
            .is_empty()
    );
    let emitted = cap_osc.feed(format!("\x1b]99;i=cap:d=1:p=body;{chunk}\x07").as_bytes());
    assert_eq!(emitted.len(), 1);
    match &emitted[0] {
        OscEvent::Notification { title, body } => {
            let total = title.as_ref().map_or(0, String::len) + body.len();
            assert!(
                total <= MAX_OSC99_BYTES,
                "combined OSC 99 notification size {total} > MAX_OSC99_BYTES ({MAX_OSC99_BYTES})"
            );
        }
        other => panic!("expected Notification, got {other:?}"),
    }

    // Split multi-byte UTF-8 and mixed OSC sequences across arbitrary chunk sizes (1, 2, 3, 5 bytes)
    let stream = concat!(
        "\x1b]2;日本語タイトル\x07",
        "\x1b]7;file://localhost/tmp/caf%C3%A9\x1b\\",
        "\x1b]99;i=split:d=0:p=title;你好\x07",
        "\x1b]99;i=split:d=1:p=body;世界👨‍👩‍👧‍👦\x1b\\",
        "\x1b]133;A\x07$ echo café\r\n",
        "\x1b]7501;state=working:progress=42:msg=SGVsbG8=\x07",
    )
    .as_bytes();

    for step in [1usize, 2, 3, 5] {
        let mut split_session =
            TerminalSession::new_headless(40, 8, "/bin/sh", BufferKind::Terminal);
        let mut toasts = Vec::new();
        for chunk in stream.chunks(step) {
            let outcome = split_session.feed_bytes(chunk);
            if let Some(toast) = outcome.attention_toast {
                toasts.push(toast);
            }
        }
        assert_eq!(
            toasts,
            vec!["你好: 世界👨‍👩‍👧‍👦".to_string()],
            "split step={step} should emit exactly one complete OSC 99 toast"
        );
        assert_eq!(split_session.meta.title.as_deref(), Some("日本語タイトル"));
        assert_eq!(
            split_session.meta.cwd.as_deref(),
            Some(PathBuf::from("/tmp/café").as_path())
        );
        assert_eq!(split_session.meta.status, AgentState::Working);
        assert_eq!(split_session.meta.progress, Some(42));
        assert_eq!(split_session.meta.status_msg.as_deref(), Some("Hello"));
        assert_eq!(split_session.meta.prompt_lines, vec![0]);
        assert!(split_session.scrollback_text().contains("echo café"));
        assert_snapshot_invariants(&split_session.snapshot(), &format!("split step={step}"));
    }
}

// ============================================================================
// 5. Real-PTY Smoke Test & Clean Child Kill + Reap on Drop
// ============================================================================

fn extract_pid_line(text: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("PID=")
            .and_then(|s| s.parse().ok())
    })
}

fn assert_pid_reaped(pid: u32, ctx: &str) {
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        #[cfg(target_os = "linux")]
        {
            let status_path = format!("/proc/{pid}/status");
            match std::fs::read_to_string(&status_path) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
                Ok(contents) => {
                    let state = contents
                        .lines()
                        .find(|l| l.starts_with("State:"))
                        .unwrap_or("State: unknown");
                    if Instant::now() >= deadline {
                        panic!("[{ctx}] expected PID {pid} to be reaped, still present ({state})");
                    }
                }
                Err(err) => {
                    if Instant::now() >= deadline {
                        panic!("[{ctx}] failed checking {status_path}: {err}");
                    }
                }
            }
        }
        #[cfg(all(unix, not(target_os = "linux")))]
        {
            let out = std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", &pid.to_string()])
                .output()
                .expect("run ps to inspect child PID");
            let stat = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !out.status.success() || stat.is_empty() {
                return;
            }
            if Instant::now() >= deadline {
                panic!("[{ctx}] expected PID {pid} to be reaped, still present (stat={stat:?})");
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn cat5_real_pty_smoke_and_clean_reap_on_drop() {
    // 5a. Short-lived command attached to AppState drains output, exits 0, and flips to Normal mode
    let mut app = make_app("file");
    let session = TerminalSession::spawn(
        Some("/bin/sh -c \"printf 'hi_from_real_pty\\n'\""),
        None,
        80,
        24,
        BufferKind::Terminal,
    )
    .expect("spawn short-lived PTY");
    app.attach_terminal_session(session, None);
    assert_eq!(app.mode, Mode::Terminal);

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.has_live_terminals() && Instant::now() < deadline {
        app.poll_terminals();
        std::thread::sleep(Duration::from_millis(15));
    }
    // One final poll to ensure exit + EOF state is reflected
    app.poll_terminals();

    assert!(
        !app.has_live_terminals(),
        "short-lived PTY should finish and reach EOF within timeout"
    );
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.terminal.as_ref().unwrap().meta.exited, Some(0));
    assert!(
        app.terminal
            .as_ref()
            .unwrap()
            .scrollback_text()
            .contains("hi_from_real_pty"),
        "expected PTY output in scrollback, got: {:?}",
        app.terminal.as_ref().unwrap().scrollback_text()
    );

    // 5b. Interactive child verifies full stdin->child->stdout round-trip (non-echo `REPLY:` prefix)
    // and confirms the child PID is genuinely killed and reaped (not a zombie) on `Drop`.
    let mut interactive = TerminalSession::spawn(
        Some(
            "/bin/sh -c 'printf \"PID=%d\\n\" $$; read line; printf \"REPLY:%s\\n\" \"$line\"; exec sleep 30'",
        ),
        None,
        80,
        24,
        BufferKind::Terminal,
    )
    .expect("spawn interactive PTY");

    let pid_deadline = Instant::now() + Duration::from_secs(5);
    let mut interactive_pid = None;
    while Instant::now() < pid_deadline {
        interactive.poll();
        if let Some(pid) = extract_pid_line(&interactive.scrollback_text()) {
            interactive_pid = Some(pid);
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let interactive_pid = interactive_pid.expect("expected interactive child to print PID");

    interactive
        .write_bytes(b"ping_vix_pty\n")
        .expect("write to interactive PTY");

    let reply_deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_reply = false;
    while Instant::now() < reply_deadline {
        interactive.poll();
        if interactive.scrollback_text().contains("REPLY:ping_vix_pty") {
            saw_reply = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        saw_reply,
        "expected child-transformed REPLY:ping_vix_pty (not just local echo), got: {:?}",
        interactive.scrollback_text()
    );
    assert!(interactive.is_live());

    let drop_start = Instant::now();
    drop(interactive);
    assert!(
        drop_start.elapsed() < Duration::from_secs(2),
        "Drop on live interactive PTY should kill and reap promptly without hanging"
    );
    assert_pid_reaped(interactive_pid, "Drop interactive PTY");

    // 5c. Long-lived sleeping PTY killed via Command::KillTerminal is killed and reaped (no zombie)
    let sleep_session = TerminalSession::spawn(
        Some("/bin/sh -c 'printf \"PID=%d\\n\" $$; exec sleep 30'"),
        None,
        80,
        24,
        BufferKind::Terminal,
    )
    .expect("spawn sleeping PTY");
    let sleep_doc = app.attach_terminal_session(sleep_session, None);

    let sleep_pid_deadline = Instant::now() + Duration::from_secs(5);
    let mut sleep_pid = None;
    while Instant::now() < sleep_pid_deadline {
        app.poll_terminals();
        if let Some(pid) = app
            .terminal
            .as_ref()
            .and_then(|s| extract_pid_line(&s.scrollback_text()))
        {
            sleep_pid = Some(pid);
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let sleep_pid = sleep_pid.expect("expected sleeping child to print PID");

    let kill_start = Instant::now();
    app.dispatch(Command::KillTerminal {
        doc_id: Some(sleep_doc),
    });
    assert!(
        kill_start.elapsed() < Duration::from_secs(2),
        "KillTerminal should terminate and reap child promptly"
    );
    assert!(!app.other_docs.contains_key(&sleep_doc));
    assert_ne!(app.active_doc, sleep_doc);
    assert_pid_reaped(sleep_pid, "KillTerminal sleeping PTY");
}

// ============================================================================
// 6. Agents Sidebar Sorting, Attention Toast Clear on Focus, <leader>fb & :tabs
// ============================================================================

#[test]
fn cat6_agents_sidebar_sorting_toast_clear_and_buffer_filtering_invariants() {
    let mut app = make_app("main.rs");
    let file1 = app.active_doc;
    app.dispatch(Command::OpenFile {
        path: PathBuf::from("lib.rs"),
        force: false,
    });
    let file2 = app.active_doc;

    // Attach agents in reverse urgency order plus a plain terminal
    let make_agent = |name: &str, osc: &[u8]| {
        let mut s = TerminalSession::new_headless(80, 24, name, BufferKind::Agent);
        s.meta.title = Some(name.to_string());
        if !osc.is_empty() {
            s.feed_bytes(osc);
        }
        s
    };

    let idle_doc =
        app.attach_terminal_session(make_agent("agent-idle", b"\x1b]7501;state=idle\x07"), None);
    let done_doc =
        app.attach_terminal_session(make_agent("agent-done", b"\x1b]7501;state=done\x07"), None);
    let working_doc = app.attach_terminal_session(
        make_agent("agent-working", b"\x1b]7501;state=working:progress=50\x07"),
        None,
    );
    let error_doc = app.attach_terminal_session(
        make_agent("agent-error", b"\x1b]7501;state=error:msg=boom\x07"),
        None,
    );
    let blocked_doc = app.attach_terminal_session(
        make_agent(
            "agent-blocked",
            b"\x1b]7501;state=blocked:kind=permission:msg=approve\x07",
        ),
        None,
    );
    let mut plain_term = TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Terminal);
    plain_term.meta.title = Some("zsh".to_string());
    let term_doc = app.attach_terminal_session(plain_term, None);

    // Return to file1 so all agent/terminal sessions are in background
    app.dispatch(Command::SwitchBuffer(file1.0));
    assert_eq!(app.active_doc, file1);

    // Open Agents sidebar via <leader>a and verify exact urgency sort order:
    // Agents first: Blocked -> Error -> Working -> Done -> Idle, then Terminals underneath.
    app.handle_key(key_char(' '));
    app.handle_key(key_char('a'));
    assert_eq!(app.sidebar, SidebarKind::Agents);

    let ordered_ids: Vec<DocId> = app.agents_panel.entries.iter().map(|e| e.doc_id).collect();
    assert_eq!(
        ordered_ids,
        vec![
            blocked_doc,
            error_doc,
            working_doc,
            done_doc,
            idle_doc,
            term_doc
        ]
    );
    assert_eq!(app.agents_panel.agent_count(), 5);
    assert_eq!(app.agents_panel.terminal_count(), 1);

    // Drain initial setup poll outcomes before testing live background OSC 99 toast
    app.dispatch(Command::SwitchBuffer(file1.0));
    app.mode = Mode::Normal;
    let _ = app.poll_terminals();
    app.attention_toast = None;

    // Fire a multi-part OSC 99 notification on background `working_doc`:
    // first chunk (`d=0`) must NOT emit a toast; final chunk (`d=1`) triggers attention_toast.
    {
        let bg_session = app
            .other_docs
            .get_mut(&working_doc)
            .and_then(|d| d.terminal.as_mut())
            .expect("background agent session");
        bg_session.feed_bytes(b"\x1b]99;i=attn1:d=0:p=title;Agent\x07");
    }
    let _ = app.poll_terminals();
    assert!(app.attention_toast.is_none());
    {
        let bg_session = app
            .other_docs
            .get_mut(&working_doc)
            .and_then(|d| d.terminal.as_mut())
            .expect("background agent session");
        bg_session.feed_bytes(b"\x1b]99;i=attn1:d=1:p=body;Need review\x07");
    }
    assert!(app.poll_terminals());
    let toast = app
        .attention_toast
        .as_ref()
        .expect("background OSC 99 notification must trigger attention_toast");
    assert_eq!(toast.doc_id, working_doc);
    assert_eq!(toast.message, "Agent: Need review");
    assert_eq!(toast.kind, AttentionKind::Notification);

    // Focusing the agent clears both `attention_toast` and `needs_attention`!
    app.dispatch(Command::SwitchBuffer(working_doc.0));
    assert_eq!(app.active_doc, working_doc);
    assert_eq!(app.attention_toast, None);
    assert!(!app.terminal.as_ref().unwrap().meta.needs_attention);
    let working_entry = app
        .agents_panel
        .entries
        .iter()
        .find(|e| e.doc_id == working_doc)
        .unwrap();
    assert!(!working_entry.needs_attention);

    // Return to file1 in Normal mode to test `<leader>fb` picker filtering invariants
    app.dispatch(Command::SwitchBuffer(file1.0));
    assert_eq!(app.mode, Mode::Normal);
    app.handle_key(key_char(' '));
    app.handle_key(key_char('f'));
    app.handle_key(key_char('b'));
    assert_eq!(app.mode, Mode::Picker);
    assert_eq!(app.picker().unwrap().kind(), PickerKind::Buffers);
    assert_eq!(app.picker().unwrap().filter(), PickerBufferFilter::All);
    assert_eq!(app.picker().unwrap().filtered().len(), 8);

    // Cycle Tab: Files (2) -> Agents (5) -> Terminals (1) -> All (8)
    app.handle_key(KeyEvent::plain(KeyCode::Tab));
    assert_eq!(app.picker().unwrap().filter(), PickerBufferFilter::Files);
    assert_eq!(app.picker().unwrap().filtered().len(), 2);

    app.handle_key(KeyEvent::plain(KeyCode::Tab));
    assert_eq!(app.picker().unwrap().filter(), PickerBufferFilter::Agents);
    assert_eq!(app.picker().unwrap().filtered().len(), 5);

    app.handle_key(KeyEvent::plain(KeyCode::Tab));
    assert_eq!(
        app.picker().unwrap().filter(),
        PickerBufferFilter::Terminals
    );
    assert_eq!(app.picker().unwrap().filtered().len(), 1);
    assert_eq!(
        app.picker().unwrap().selected_item().unwrap().doc_id,
        Some(term_doc)
    );

    app.handle_key(KeyEvent::plain(KeyCode::Tab));
    assert_eq!(app.picker().unwrap().filter(), PickerBufferFilter::All);
    assert_eq!(app.picker().unwrap().filtered().len(), 8);
    app.dispatch(Command::ClosePicker);

    // `:tabs` filtering invariants (`files`, `agents`, `terms`, `all`)
    app.dispatch(Command::ExecuteExCommand("tabs files".to_string()));
    assert_eq!(app.tabline_filter, TablineFilter::Files);
    assert_eq!(
        app.visible_tabline_summaries()
            .into_iter()
            .map(|s| s.id)
            .collect::<Vec<_>>(),
        vec![file1, file2]
    );
    app.dispatch(Command::NextBuffer);
    assert_eq!(app.active_doc, file2);
    app.dispatch(Command::NextBuffer);
    assert_eq!(app.active_doc, file1);

    app.dispatch(Command::ExecuteExCommand("tabs agents".to_string()));
    assert_eq!(app.tabline_filter, TablineFilter::Agents);
    assert_eq!(app.visible_tabline_summaries().len(), 5);
    app.dispatch(Command::SelectBufferByIndex(1));
    assert_eq!(app.active_doc, idle_doc);

    app.dispatch(Command::ExecuteExCommand("tabs terms".to_string()));
    assert_eq!(app.tabline_filter, TablineFilter::Terminals);
    assert_eq!(
        app.visible_tabline_summaries()
            .into_iter()
            .map(|s| s.id)
            .collect::<Vec<_>>(),
        vec![term_doc]
    );
    app.dispatch(Command::SelectBufferByIndex(1));
    assert_eq!(app.active_doc, term_doc);

    app.dispatch(Command::ExecuteExCommand("tabs all".to_string()));
    assert_eq!(app.tabline_filter, TablineFilter::All);
    assert_eq!(app.visible_tabline_summaries().len(), 8);
}
