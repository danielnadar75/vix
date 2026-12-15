use unicode_segmentation::UnicodeSegmentation;
use vix_core::command::{
    CharFindKind, Command, Direction, InsertPosition, Motion, Operator, OperatorTarget,
    SubstituteRange, TextObjectKind, TextObjectScope, VisualKind,
};
use vix_core::layout_tree::{LayoutRect, SplitAxis};
use vix_core::wrap::{col_for_visual_pos, cursor_visual_pos, wrap_line_grapheme_ranges};
use vix_core::{AppState, Buffer, Config, KeyCode, KeyEvent, LineEnding, Mode, Modifiers};

// ============================================================================
// Test Harness Helpers
// ============================================================================

fn make_app(text: &str) -> AppState {
    make_app_sized(text, 80, 24)
}

fn make_app_sized(text: &str, width: u16, height: u16) -> AppState {
    let mut app = AppState::new(Buffer::from_text(text, None), &Config::default());
    app.set_workspace_area(LayoutRect {
        x: 0,
        y: 0,
        width,
        height,
    });
    app.dispatch(Command::SetViewportSize { width, height });
    app
}

fn buffer_text(app: &AppState) -> String {
    app.buffer.rope().to_string()
}

fn key_char(ch: char) -> KeyEvent {
    KeyEvent::plain(KeyCode::Char(ch))
}

fn key_ctrl(ch: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(ch), Modifiers::CTRL)
}

fn type_keys(app: &mut AppState, seq: &str) {
    for ch in seq.chars() {
        app.handle_key(key_char(ch));
    }
}

fn press_esc(app: &mut AppState) {
    app.handle_key(KeyEvent::plain(KeyCode::Esc));
}

fn press_enter(app: &mut AppState) {
    app.handle_key(KeyEvent::plain(KeyCode::Enter));
}

fn press_backspace(app: &mut AppState) {
    app.handle_key(KeyEvent::plain(KeyCode::Backspace));
}

fn press_ctrl(app: &mut AppState, ch: char) {
    app.handle_key(key_ctrl(ch));
}

fn exec_ex(app: &mut AppState, cmd: &str) {
    app.dispatch(Command::ExecuteExCommand(cmd.to_string()));
}

fn assert_core_invariants(app: &AppState, ctx: &str) {
    let line_count = app.buffer.line_count();
    assert!(line_count >= 1, "[{ctx}] line_count must be >= 1");
    assert!(
        app.cursor.line < line_count,
        "[{ctx}] cursor.line ({}) >= line_count ({line_count}), mode={:?}",
        app.cursor.line,
        app.mode
    );
    let max_col = app.max_col_for_mode(app.cursor.line);
    assert!(
        app.cursor.col <= max_col,
        "[{ctx}] cursor.col ({}) > max_col_for_mode ({max_col}) on line {} ({:?}), mode={:?}",
        app.cursor.col,
        app.cursor.line,
        app.buffer.line_str(app.cursor.line),
        app.mode
    );
    let char_idx = app.buffer.char_idx_at(app.cursor.line, app.cursor.col);
    assert!(
        char_idx <= app.buffer.len_chars(),
        "[{ctx}] char_idx ({char_idx}) > len_chars ({})",
        app.buffer.len_chars()
    );
    let full = app.buffer.rope().to_string();
    assert_eq!(
        full.len(),
        app.buffer.len_bytes(),
        "[{ctx}] byte len mismatch"
    );
}

// ============================================================================
// 1. EOL / EOF / Empty-Buffer & Single-Line Boundary Motions & Operators
// ============================================================================

#[test]
fn cat1_cw_big_cw_never_swallow_newline_and_word_operators_at_boundaries() {
    // cw at start of line, mid-line, and last word before '\n'
    let mut app = make_app("alpha beta gamma\nsecond line\n");
    type_keys(&mut app, "cwONE");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "ONE beta gamma\nsecond line\n");
    assert_core_invariants(&app, "cw start of line");

    // cw on last word before '\n' must NOT swallow '\n'
    type_keys(&mut app, "$bcwEND");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "ONE beta END\nsecond line\n");
    assert_eq!(app.buffer.line_count(), 2);
    assert_core_invariants(&app, "cw last word before newline");

    // cW on punctuation-attached last word before '\n' must NOT swallow '\n'
    let mut app = make_app("foo bar.baz!\nnext\n");
    type_keys(&mut app, "WcWREPL");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "foo REPL\nnext\n");
    assert_eq!(app.buffer.line_count(), 2);
    assert_core_invariants(&app, "cW last word before newline");

    // cw on single-char last word before '\n'
    let mut app = make_app("hi x\nnext\n");
    type_keys(&mut app, "$cwY");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "hi Y\nnext\n");
    assert_core_invariants(&app, "cw single-char last word");

    // cw on trailing spaces before '\n' must NOT swallow '\n'
    let mut app = make_app("word   \nnext\n");
    type_keys(&mut app, "4lcwZ");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "wordZ\nnext\n");
    assert_core_invariants(&app, "cw spaces before eol");

    // c2w and d2w across word boundaries
    let mut app = make_app("one two three\nfour five\n");
    type_keys(&mut app, "c2wX");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "X three\nfour five\n");
    assert_core_invariants(&app, "c2w");

    let mut app = make_app("one two three\nfour five\n");
    type_keys(&mut app, "d2w");
    assert_eq!(buffer_text(&app), "three\nfour five\n");
    assert_core_invariants(&app, "d2w");

    // dw / dW at last word before '\n' does not eat '\n'
    let mut app = make_app("alpha beta\ngamma\n");
    type_keys(&mut app, "wdw");
    assert_eq!(buffer_text(&app), "alpha \ngamma\n");
    assert_core_invariants(&app, "dw last word");

    let mut app = make_app("alpha b.c\ngamma\n");
    type_keys(&mut app, "WdW");
    assert_eq!(buffer_text(&app), "alpha \ngamma\n");
    assert_core_invariants(&app, "dW last word");

    // yw, ce, de, cb, db at start, mid, and EOF
    let mut app = make_app("one two three");
    type_keys(&mut app, "yw");
    assert_eq!(app.registers.unnamed().unwrap().text, "one ");
    type_keys(&mut app, "de");
    assert_eq!(buffer_text(&app), " two three");
    type_keys(&mut app, "wceTWO");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), " TWO three");
    type_keys(&mut app, "$db");
    assert_eq!(buffer_text(&app), " TWO e");
    type_keys(&mut app, "0wcbX");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "XTWO e");
    assert_core_invariants(&app, "yw/ce/de/cb/db");
}

#[test]
fn cat1_word_operators_on_whitespace_only_empty_and_eof() {
    // Whitespace-only line followed by content
    let mut app = make_app("   \nabc\n");
    type_keys(&mut app, "cwX");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "X\nabc\n");
    assert_core_invariants(&app, "cw on whitespace-only line");

    // Empty line followed by content
    let mut app = make_app("\nabc\n");
    type_keys(&mut app, "cwX");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "X\nabc\n");
    assert_core_invariants(&app, "cw on empty line");

    // Empty buffer with every word operator
    for seq in ["cw", "cW", "dw", "dW", "yw", "ce", "de", "cb", "db"] {
        let mut app = make_app("");
        type_keys(&mut app, seq);
        press_esc(&mut app);
        assert_core_invariants(&app, &format!("empty buffer {seq}"));
    }

    // At EOF (last char of buffer without trailing newline)
    for seq in ["cw", "cW", "dw", "dW", "yw", "ce", "de", "cb", "db"] {
        let mut app = make_app("abc");
        type_keys(&mut app, "$");
        type_keys(&mut app, seq);
        press_esc(&mut app);
        assert_core_invariants(&app, &format!("eof {seq}"));
    }
}

#[test]
fn cat1_single_ops_on_empty_single_char_trailing_newline_and_crlf() {
    let cases = [
        ("empty", ""),
        ("one_char", "a"),
        ("one_char_nl", "a\n"),
        ("multi_no_nl", "foo\nbar"),
        ("multi_nl", "foo\nbar\n"),
        ("crlf", "foo\r\nbar\r\n"),
    ];

    for (label, text) in cases {
        for seq in ["x", "X", "dd", "D", "J", "rZ", "~", "p", "P"] {
            let mut app = make_app(text);
            if label == "crlf" {
                assert_eq!(app.buffer.line_ending(), LineEnding::Crlf);
            }
            type_keys(&mut app, seq);
            assert_core_invariants(&app, &format!("{label} op={seq}"));
            assert!(
                !buffer_text(&app).contains('\r'),
                "[{label} op={seq}] internal rope must not contain stray CR"
            );
        }

        for seq in ["C", "S", "s", "o", "O", "a", "A", "i", "I"] {
            let mut app = make_app(text);
            type_keys(&mut app, seq);
            assert_eq!(
                app.mode,
                Mode::Insert,
                "[{label} op={seq}] expected Insert mode"
            );
            assert_core_invariants(&app, &format!("{label} enter {seq}"));
            type_keys(&mut app, "Q");
            assert_core_invariants(&app, &format!("{label} insert Q after {seq}"));
            press_esc(&mut app);
            assert_eq!(app.mode, Mode::Normal);
            assert_core_invariants(&app, &format!("{label} esc after {seq}"));
        }
    }

    // Specific boundary semantics
    let mut app = make_app("a");
    type_keys(&mut app, "x");
    assert_eq!(buffer_text(&app), "");
    assert_eq!(app.cursor.line, 0);
    assert_eq!(app.cursor.col, 0);
    assert_core_invariants(&app, "x on 1-char buffer");

    // dd on last line without trailing newline removes separating newline cleanly
    let mut app = make_app("foo\nbar");
    type_keys(&mut app, "jdd");
    assert_eq!(buffer_text(&app), "foo");
    assert_eq!(app.buffer.line_count(), 1);
    assert_eq!(app.cursor.line, 0);
    assert_core_invariants(&app, "dd last line without trailing nl");

    // dd on last line with trailing newline
    let mut app = make_app("foo\nbar\n");
    type_keys(&mut app, "jdd");
    assert_eq!(buffer_text(&app), "foo\n");
    assert_eq!(app.buffer.line_count(), 1);
    assert_core_invariants(&app, "dd last line with trailing nl");

    // J on single-line buffer is a clean no-op
    let mut app = make_app("only");
    type_keys(&mut app, "J");
    assert_eq!(buffer_text(&app), "only");
    assert!(!app.is_dirty());
}

#[test]
fn cat1_crlf_save_roundtrip_and_blank_line_motions() {
    // CRLF preservation across edits and save
    let dir = std::env::temp_dir().join(format!("vix_inv_crlf_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("win.txt");
    std::fs::write(&path, "alpha\r\nbeta\r\n").unwrap();

    let buf = Buffer::from_file(&path).unwrap();
    assert_eq!(buf.line_ending(), LineEnding::Crlf);
    let mut app = AppState::new(buf, &Config::default());
    type_keys(&mut app, "cwALPHA");
    press_esc(&mut app);
    exec_ex(&mut app, "w");
    let on_disk = std::fs::read_to_string(&path).unwrap();
    assert_eq!(on_disk, "ALPHA\r\nbeta\r\n");
    assert!(!app.is_dirty());
    let _ = std::fs::remove_dir_all(&dir);

    // 0, $, ^, g_ on empty line and single-char line
    let mut app = make_app("\na\n   \n");
    for line_seq in ["gg", "j", "j"] {
        type_keys(&mut app, line_seq);
        for m in ["0", "$", "^", "g_"] {
            type_keys(&mut app, m);
            assert_core_invariants(&app, &format!("blank/short line {line_seq} {m}"));
        }
    }

    // Paste charwise & linewise into empty buffer
    let mut app = make_app("");
    app.registers.set_unnamed("hello", false);
    type_keys(&mut app, "p");
    assert_eq!(buffer_text(&app), "hello");
    assert_core_invariants(&app, "charwise paste on empty buffer");

    let mut app = make_app("");
    app.registers.set_unnamed("hello", false);
    type_keys(&mut app, "P");
    assert_eq!(buffer_text(&app), "hello");
    assert_core_invariants(&app, "charwise P on empty buffer");
}

// ============================================================================
// 2. Undo / Redo Exact Round-Trip Invariants
// ============================================================================

#[test]
fn cat2_undo_redo_exact_round_trip_across_compound_edits() {
    let initial = "alpha \"quoted\" 10\nfoo bar foo\nbeta gamma\ndelta epsilon\nzeta eta\n";
    let mut app = make_app(initial);
    assert!(!app.is_dirty());

    // 1. Insert session
    type_keys(&mut app, "iSTART ");
    press_enter(&mut app);
    type_keys(&mut app, "CONT ");
    press_esc(&mut app);
    assert_core_invariants(&app, "step 1 insert");

    // 2. cw
    type_keys(&mut app, "0wcwWORD");
    press_esc(&mut app);
    assert_core_invariants(&app, "step 2 cw");

    // 3. ci"
    type_keys(&mut app, "f\"ci\"REPLACED");
    press_esc(&mut app);
    assert_core_invariants(&app, "step 3 ci\"");

    // 4. dd + p
    type_keys(&mut app, "jdd");
    assert_core_invariants(&app, "step 4a dd");
    type_keys(&mut app, "p");
    assert_core_invariants(&app, "step 4b p");

    // 5. :%s/foo/baz/g
    exec_ex(&mut app, "%s/foo/baz/g");
    assert_core_invariants(&app, "step 5 substitute");

    // 6. >> and <<
    type_keys(&mut app, "gg>>");
    assert_core_invariants(&app, "step 6a >>");
    type_keys(&mut app, "<<");
    assert_core_invariants(&app, "step 6b <<");

    // 7. Visual-Block I
    type_keys(&mut app, "gg0");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "jjI// ");
    press_esc(&mut app);
    assert_core_invariants(&app, "step 7 block I");

    // 8. Visual-Block A
    type_keys(&mut app, "gg0");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "jllA!");
    press_esc(&mut app);
    assert_core_invariants(&app, "step 8 block A");

    // 9. Visual-Block d
    type_keys(&mut app, "gg0");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "jld");
    assert_core_invariants(&app, "step 9 block d");

    // 10. Visual-Block c
    type_keys(&mut app, "gg0");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "jcXX");
    press_esc(&mut app);
    assert_core_invariants(&app, "step 10 block c");

    // 11. Dot-repeat . after x
    type_keys(&mut app, "ggx.");
    assert_core_invariants(&app, "step 11 x + dot");

    // 12. Toggle case ~
    type_keys(&mut app, "3~");
    assert_core_invariants(&app, "step 12 ~");

    // 13. Ctrl+a and Ctrl+x on line containing 10
    type_keys(&mut app, "2G0");
    press_ctrl(&mut app, 'a');
    assert_core_invariants(&app, "step 13 Ctrl+a");
    press_ctrl(&mut app, 'x');
    assert_core_invariants(&app, "step 14 Ctrl+x");

    let final_text = buffer_text(&app);
    assert_ne!(final_text, initial);
    assert!(app.is_dirty());

    // Undo all the way back to initial state
    let mut undo_steps = 0usize;
    while app.history.can_undo() {
        type_keys(&mut app, "u");
        undo_steps += 1;
        assert_core_invariants(&app, &format!("undo step {undo_steps}"));
        assert!(undo_steps < 200, "undo loop did not terminate");
    }
    assert!(
        undo_steps >= 14,
        "expected many distinct undo steps, got {undo_steps}"
    );
    assert_eq!(
        buffer_text(&app),
        initial,
        "exact byte-for-byte text equality after full undo"
    );
    assert!(!app.is_dirty(), "must not be dirty after full undo");

    // Redo all the way forward
    let mut redo_steps = 0usize;
    while app.history.can_redo() {
        press_ctrl(&mut app, 'r');
        redo_steps += 1;
        assert_core_invariants(&app, &format!("redo step {redo_steps}"));
        assert!(redo_steps < 200, "redo loop did not terminate");
    }
    assert_eq!(redo_steps, undo_steps);
    assert_eq!(
        buffer_text(&app),
        final_text,
        "exact byte-for-byte text equality after full redo"
    );
    assert!(app.is_dirty());

    // Second full undo confirms idempotent history
    while app.history.can_undo() {
        type_keys(&mut app, "u");
    }
    assert_eq!(buffer_text(&app), initial);
    assert!(!app.is_dirty());
}

#[test]
fn cat2_branching_undo_clears_redo_and_tracks_dirty() {
    let mut app = make_app("hello world\n");
    type_keys(&mut app, "x"); // rev 1: "ello world\n"
    type_keys(&mut app, "x"); // rev 2: "llo world\n"
    app.history.mark_saved();
    assert!(!app.is_dirty());

    type_keys(&mut app, "x"); // rev 3: "lo world\n"
    type_keys(&mut app, "x"); // rev 4: "o world\n"
    assert!(app.is_dirty());

    // Undo back to saved point (rev 2)
    type_keys(&mut app, "uu");
    assert_eq!(buffer_text(&app), "llo world\n");
    assert!(!app.is_dirty());
    assert!(app.history.can_redo());

    // Undo past saved point (rev 1) -> dirty again
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), "ello world\n");
    assert!(app.is_dirty());

    // Branch with a new edit -> redo stack must clear, dirty remains true
    type_keys(&mut app, "rZ");
    assert_eq!(buffer_text(&app), "Zllo world\n");
    assert!(!app.history.can_redo());
    assert!(app.is_dirty());

    // Redo is now a no-op
    press_ctrl(&mut app, 'r');
    assert_eq!(buffer_text(&app), "Zllo world\n");
}

// ============================================================================
// 3. Dot-Repeat (.) & Counts ([count][op][motion]) Consistency
// ============================================================================

#[test]
fn cat3_dot_repeat_across_operators_and_inserts() {
    // dw + .
    let mut app = make_app("one two three four\n");
    type_keys(&mut app, "dw.");
    assert_eq!(buffer_text(&app), "three four\n");

    // cw + .
    let mut app = make_app("one two three\n");
    type_keys(&mut app, "cwX");
    press_esc(&mut app);
    type_keys(&mut app, "w.");
    assert_eq!(buffer_text(&app), "X X three\n");

    // ciw + .
    let mut app = make_app("foo bar baz\n");
    type_keys(&mut app, "lciwZZ");
    press_esc(&mut app);
    type_keys(&mut app, "wl.");
    assert_eq!(buffer_text(&app), "ZZ ZZ baz\n");

    // di( + .
    let mut app = make_app("(aaa) (bbb)\n");
    type_keys(&mut app, "ldi(");
    assert_eq!(buffer_text(&app), "() (bbb)\n");
    type_keys(&mut app, "f(l.");
    assert_eq!(buffer_text(&app), "() ()\n");

    // x + .
    let mut app = make_app("abcdef\n");
    type_keys(&mut app, "x.");
    assert_eq!(buffer_text(&app), "cdef\n");

    // r + .
    let mut app = make_app("abcd\n");
    type_keys(&mut app, "rXl.");
    assert_eq!(buffer_text(&app), "XXcd\n");

    // ~ + .
    let mut app = make_app("abcd\n");
    type_keys(&mut app, "~.");
    assert_eq!(buffer_text(&app), "ABcd\n");

    // J + .
    let mut app = make_app("a\nb\nc\n");
    type_keys(&mut app, "J.");
    assert_eq!(buffer_text(&app), "a b c\n");

    // dd + .
    let mut app = make_app("l1\nl2\nl3\n");
    type_keys(&mut app, "dd.");
    assert_eq!(buffer_text(&app), "l3\n");

    // >> + . and << + .
    let mut app = make_app("a\nb\n");
    type_keys(&mut app, ">>.");
    assert_eq!(buffer_text(&app), "        a\nb\n");
    type_keys(&mut app, "<<.");
    assert_eq!(buffer_text(&app), "a\nb\n");

    // o + text + Esc + .
    let mut app = make_app("line1\n");
    type_keys(&mut app, "oNEW");
    press_esc(&mut app);
    type_keys(&mut app, ".");
    assert_eq!(buffer_text(&app), "line1\nNEW\nNEW\n");

    // a + text + Esc + .
    let mut app = make_app("ab\n");
    type_keys(&mut app, "0a!");
    press_esc(&mut app);
    type_keys(&mut app, "$.");
    assert_eq!(buffer_text(&app), "a!b!\n");

    // Count-prefixed edits: 3dw, 2>>, 3x
    let mut app = make_app("a b c d e f g\n");
    type_keys(&mut app, "3dw.");
    assert_eq!(buffer_text(&app), "g\n");

    let mut app = make_app("a\nb\nc\nd\n");
    type_keys(&mut app, "2>>jj.");
    assert_eq!(buffer_text(&app), "    a\n    b\n    c\n    d\n");

    let mut app = make_app("12345678\n");
    type_keys(&mut app, "3x.");
    assert_eq!(buffer_text(&app), "78\n");
}

#[test]
fn cat3_huge_counts_clamp_safely_without_panic_or_overflow() {
    let base = "alpha beta gamma\ndelta epsilon\nzeta\n";
    let huge_seqs = [
        "99999j",
        "99999k",
        "99999h",
        "99999l",
        "99999x",
        "99999dd",
        "99999J",
        "99999~",
        "99999G",
        "99999>>",
        "99999<<",
        "99999w",
        "999999999999999999j",
    ];

    for seq in huge_seqs {
        let mut app = make_app(base);
        type_keys(&mut app, seq);
        assert_core_invariants(&app, &format!("huge count {seq}"));
    }

    // Also test moderate-large counts on word motions/operators (99999 runs O(count) in debug)
    for seq in ["2000b", "2000e", "2000W", "2000B", "2000E", "2000dw"] {
        let mut app = make_app(base);
        type_keys(&mut app, seq);
        assert_core_invariants(&app, &format!("large count {seq}"));
    }

    // 99999p on empty register is a safe no-op
    let mut app = make_app(base);
    type_keys(&mut app, "99999p");
    assert_core_invariants(&app, "99999p empty register");
}

#[test]
fn cat3_count_multiplication_dot_override_and_pending_clear() {
    // [count1][op][count2][motion]: 2d2w deletes 4 words
    let mut app = make_app("one two three four five six\n");
    type_keys(&mut app, "2d2w");
    assert_eq!(buffer_text(&app), "five six\n");

    // Count override on dot-repeat: `x` then `3.` deletes 3 chars
    let mut app = make_app("abcdefg\n");
    type_keys(&mut app, "x3.");
    assert_eq!(buffer_text(&app), "efg\n");

    // Pending operator/count clears cleanly on Esc
    let mut app = make_app("hello world\n");
    type_keys(&mut app, "3d");
    assert!(app.key_mapper.pending_keys().is_some());
    press_esc(&mut app);
    assert!(app.key_mapper.pending_keys().is_none());
    type_keys(&mut app, "l");
    assert_eq!(buffer_text(&app), "hello world\n");
    assert_eq!(app.cursor.col, 1);
}

// ============================================================================
// 4. Text Objects & Inline Char Search (f/F/t/T/;/,/%)
// ============================================================================

#[test]
fn cat4_text_objects_nested_adjacent_and_unmatched() {
    // di( on nested parens
    let mut app = make_app("fn(a, (b, c), d)\n");
    type_keys(&mut app, "f(f(ldi(");
    assert_eq!(buffer_text(&app), "fn(a, (), d)\n");

    // da( from inside nested parens deletes only the inner pair
    let mut app = make_app("fn(a, (b, c), d)\n");
    type_keys(&mut app, "f(f(lda(");
    assert_eq!(buffer_text(&app), "fn(a, , d)\n");

    // ci{ on single-line and multiline brace blocks
    let mut app = make_app("if x { one(); }\n");
    type_keys(&mut app, "f{lci{body");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "if x {body}\n");

    let mut app = make_app("if x {\n    one();\n    two();\n}\n");
    type_keys(&mut app, "jci{body");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "if x {\nbody\n}\n");

    // yi[ on brackets
    let mut app = make_app("arr[idx + 1]\n");
    type_keys(&mut app, "f[lyi[");
    assert_eq!(app.registers.unnamed().unwrap().text, "idx + 1");

    // Adjacent quotes: ci", da', ci`
    let mut app = make_app("\"first\" \"second\"\n");
    type_keys(&mut app, "lci\"ONE");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "\"ONE\" \"second\"\n");

    let mut app = make_app("say 'hi' now\n");
    type_keys(&mut app, "f'lda'");
    assert_eq!(buffer_text(&app), "say  now\n");

    let mut app = make_app("run `cmd arg` ok\n");
    type_keys(&mut app, "f`lci`ls");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "run `ls` ok\n");

    // ciw, caw, ciW, caW
    let mut app = make_app("foo.bar baz\n");
    type_keys(&mut app, "lciwX");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "X.bar baz\n");

    let mut app = make_app("one two three\n");
    type_keys(&mut app, "wcaw");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "one three\n");

    let mut app = make_app("foo.bar baz\n");
    type_keys(&mut app, "lciWX");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "X baz\n");

    let mut app = make_app("foo.bar baz\n");
    type_keys(&mut app, "lcaWX");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "Xbaz\n");

    // Unmatched / missing delimiters must be clean no-ops
    let unmatched_cases = [
        ("(unclosed paren\n", "di("),
        ("(unclosed paren\n", "da("),
        ("no quotes here\n", "ci\""),
        ("only 'one quote\n", "da'"),
        ("no backticks\n", "ci`"),
        ("no {match\n", "ci{"),
        ("no [match\n", "yi["),
        ("\n", "ciw"),
        ("   \n", "di("),
    ];
    for (text, seq) in unmatched_cases {
        let mut app = make_app(text);
        type_keys(&mut app, seq);
        assert_eq!(
            buffer_text(&app),
            text,
            "unmatched {seq} must not alter buffer"
        );
        assert_eq!(app.mode, Mode::Normal, "unmatched {seq} must stay Normal");
        assert!(!app.is_dirty(), "unmatched {seq} must not dirty buffer");
        assert_core_invariants(&app, &format!("unmatched {seq}"));
    }
}

#[test]
fn cat4_inline_char_find_repeat_operators_counts_and_utf8() {
    // f / F / t / T + ; / ,
    let mut app = make_app("a-b-c-d-e\n");
    type_keys(&mut app, "f-");
    assert_eq!(app.cursor.col, 1);
    type_keys(&mut app, ";");
    assert_eq!(app.cursor.col, 3);
    type_keys(&mut app, "2;");
    assert_eq!(app.cursor.col, 7);
    type_keys(&mut app, ",");
    assert_eq!(app.cursor.col, 5);
    type_keys(&mut app, "Fb");
    assert_eq!(app.cursor.col, 2);
    type_keys(&mut app, "td");
    assert_eq!(app.cursor.col, 5);
    type_keys(&mut app, "Tb");
    assert_eq!(app.cursor.col, 3);

    // Operators + counts with char find: df, dt, cf, yt
    let mut app = make_app("one,two,three,four\n");
    type_keys(&mut app, "d2f,");
    assert_eq!(buffer_text(&app), "three,four\n");

    let mut app = make_app("hello:world\n");
    type_keys(&mut app, "ct:HI");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "HI:world\n");

    let mut app = make_app("abc_def_ghi\n");
    type_keys(&mut app, "yt_");
    assert_eq!(app.registers.unnamed().unwrap().text, "abc");

    // Multibyte UTF-8 char find + operator
    let mut app = make_app("café 日本語 🚀 end\n");
    type_keys(&mut app, "f日");
    assert_eq!(app.cursor.col, 5);
    type_keys(&mut app, "f🚀");
    assert_eq!(app.cursor.col, 9);
    type_keys(&mut app, "Fé");
    assert_eq!(app.cursor.col, 3);
    type_keys(&mut app, "0dt日");
    assert_eq!(buffer_text(&app), "日本語 🚀 end\n");
    assert_core_invariants(&app, "utf8 char find");

    // Missing char find with d/c is a clean no-op
    let mut app = make_app("abcdef\n");
    type_keys(&mut app, "dfz");
    assert_eq!(buffer_text(&app), "abcdef\n");
    assert!(!app.is_dirty());
    type_keys(&mut app, "ctz");
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(buffer_text(&app), "abcdef\n");
    assert!(!app.is_dirty());
}

#[test]
fn cat4_percent_matching_brackets_nested_multiline_and_none() {
    let mut app = make_app("fn main() {\n    let v = [1, (2 + 3), 4];\n}\n");
    // Forward scan on line 0 finds '(' at col 7 -> matches ')' at col 8
    type_keys(&mut app, "%");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 8));
    type_keys(&mut app, "%");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 7));

    // Jump to '{' at (0, 10) -> matches '}' at (2, 0)
    type_keys(&mut app, "f{%");
    assert_eq!((app.cursor.line, app.cursor.col), (2, 0));
    type_keys(&mut app, "%");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 10));

    // Nested brackets on line 1: '[' at col 12, ']' at col 26
    type_keys(&mut app, "j0f[%");
    assert_eq!((app.cursor.line, app.cursor.col), (1, 26));
    type_keys(&mut app, "%");
    assert_eq!((app.cursor.line, app.cursor.col), (1, 12));

    // d% deletes matching pair inclusively
    let mut app = make_app("a(b(c)d)e\n");
    type_keys(&mut app, "f(d%");
    assert_eq!(buffer_text(&app), "ae\n");

    // Line with no brackets: % and d% are clean no-ops
    let mut app = make_app("plain text only\n");
    type_keys(&mut app, "3l%");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 3));
    type_keys(&mut app, "d%");
    assert_eq!(buffer_text(&app), "plain text only\n");
    assert!(!app.is_dirty());
}

// ============================================================================
// 5. Visual, Visual-Line & Visual-Block (v, V, Ctrl+v) Edge Cases
// ============================================================================

#[test]
fn cat5_visual_block_ragged_lines_all_operations() {
    let ragged = "abcdefg\nx\n\n123456\npqrs\n";

    // Block delete on ragged lines (bottom line has len 4 so block spans cols 1..=3 across short/empty middle lines)
    let mut app = make_app(ragged);
    type_keys(&mut app, "0l"); // col 1
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "4jll"); // lines 0..=4, cols 1..=3
    type_keys(&mut app, "d");
    assert_eq!(buffer_text(&app), "aefg\nx\n\n156\np\n");
    assert_core_invariants(&app, "visual block d ragged");

    // Blockwise yank & p/P on ragged lines
    let mut app = make_app("aaaa\nbb\n\ncccc\n");
    type_keys(&mut app, "0");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "jjly");
    type_keys(&mut app, "0p");
    assert_core_invariants(&app, "visual block p ragged");
    type_keys(&mut app, "0P");
    assert_core_invariants(&app, "visual block P ragged");

    // Block I on ragged lines: lines shorter than target_col (len < 2: "x" and "") are skipped,
    // while lines with len >= target_col ("abcdefg", "123456", "pqrs") receive the prefix.
    let mut app = make_app(ragged);
    type_keys(&mut app, "0ll"); // col 2
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "4jI>>");
    press_esc(&mut app);
    assert_eq!(buffer_text(&app), "ab>>cdefg\nx\n\n12>>3456\npq>>rs\n");
    assert_core_invariants(&app, "visual block I ragged");

    // Block A on ragged lines
    let mut app = make_app(ragged);
    type_keys(&mut app, "0l"); // col 1
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "4jlA!");
    press_esc(&mut app);
    assert_core_invariants(&app, "visual block A ragged");
    assert!(buffer_text(&app).starts_with("abc!defg\n"));

    // Block c on ragged lines
    let mut app = make_app(ragged);
    type_keys(&mut app, "0l");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "3jlcZZ");
    press_esc(&mut app);
    assert_core_invariants(&app, "visual block c ragged");

    // Block ~ (toggle case) on ragged lines (cols 1..=2 toggled: "Bc"->"bC", "qR"->"Qr")
    let mut app = make_app("aBcDe\nx\n\nPqRs\n");
    type_keys(&mut app, "0l");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "3jl~");
    assert_eq!(buffer_text(&app), "abCDe\nx\n\nPQrs\n");
    assert_core_invariants(&app, "visual block ~ ragged");

    // Block r (replace char) on ragged lines
    let mut app = make_app("abcde\nx\n\n12345\n");
    type_keys(&mut app, "0l");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "3jlr#");
    assert_eq!(buffer_text(&app), "a##de\nx\n\n1##45\n");
    assert_core_invariants(&app, "visual block r ragged");

    // Block > and < (indent/outdent)
    let mut app = make_app("abc\n\ndef\n");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "2j>");
    assert_eq!(buffer_text(&app), "    abc\n\n    def\n");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "2j<");
    assert_eq!(buffer_text(&app), "abc\n\ndef\n");
    assert_core_invariants(&app, "visual block > and <");
}

#[test]
fn cat5_visual_swap_anchor_and_gv_reselect_all_three_modes() {
    // 1. Charwise Visual: v, o, Esc, gv
    let mut app = make_app("abcdef\nghijkl\n");
    type_keys(&mut app, "0lvll");
    assert_eq!(app.mode, Mode::Visual);
    assert_eq!(app.visual_anchor, Some((0, 1)));
    assert_eq!((app.cursor.line, app.cursor.col), (0, 3));
    type_keys(&mut app, "o");
    assert_eq!(app.visual_anchor, Some((0, 3)));
    assert_eq!((app.cursor.line, app.cursor.col), (0, 1));
    press_esc(&mut app);
    assert_eq!(app.mode, Mode::Normal);
    type_keys(&mut app, "j0gv");
    assert_eq!(app.mode, Mode::Visual);
    type_keys(&mut app, "d");
    assert_eq!(buffer_text(&app), "aef\nghijkl\n");

    // 2. Linewise Visual: V, o, Esc, gv
    let mut app = make_app("l0\nl1\nl2\nl3\n");
    type_keys(&mut app, "jVj");
    assert_eq!(app.mode, Mode::VisualLine);
    type_keys(&mut app, "o");
    assert_eq!(app.cursor.line, 1);
    assert_eq!(app.visual_anchor.unwrap().0, 2);
    press_esc(&mut app);
    type_keys(&mut app, "gggvd");
    assert_eq!(buffer_text(&app), "l0\nl3\n");

    // 3. Blockwise Visual: Ctrl+v, o, Esc, gv
    let mut app = make_app("1234\n5678\nabcd\n");
    type_keys(&mut app, "0l");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "jl");
    assert_eq!(app.mode, Mode::VisualBlock);
    type_keys(&mut app, "o");
    assert_eq!(app.visual_anchor, Some((1, 2)));
    assert_eq!((app.cursor.line, app.cursor.col), (0, 1));
    press_esc(&mut app);
    type_keys(&mut app, "Ggvd");
    assert_eq!(buffer_text(&app), "14\n58\nabcd\n");
    assert_core_invariants(&app, "gv visual block");
}

#[test]
fn cat5_visual_paste_text_is_single_undo_transaction() {
    // Charwise visual PasteText
    let original = "hello world!\n";
    let mut app = make_app(original);
    type_keys(&mut app, "wve");
    app.dispatch(Command::PasteText("RUST".to_string()));
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(buffer_text(&app), "hello RUST!\n");
    assert_core_invariants(&app, "charwise visual PasteText");
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), original);
    assert!(!app.is_dirty(), "single undo must revert PasteText cleanly");

    // Linewise visual PasteText
    let original = "l0\nl1\nl2\nl3\n";
    let mut app = make_app(original);
    type_keys(&mut app, "jVj");
    app.dispatch(Command::PasteText("REPLACED".to_string()));
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(buffer_text(&app), "l0\nREPLACED\nl3\n");
    assert_core_invariants(&app, "linewise visual PasteText");
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), original);
    assert!(!app.is_dirty());
}

// ============================================================================
// 6. Unicode, Grapheme Clusters, Emoji & Wide-Char Soft Wrap
// ============================================================================

#[test]
fn cat6_unicode_grapheme_clusters_navigation_and_editing() {
    let line = "e\u{0301} 👨‍👩‍👧‍👦 日本語 \tabc";
    let mut app = make_app(&format!("{line}\nsecond 日本\n"));

    let graphemes: Vec<&str> = line.graphemes(true).collect();
    assert_eq!(graphemes[0], "e\u{0301}");
    assert_eq!(graphemes[2], "👨‍👩‍👧‍👦");
    assert_eq!(graphemes[4], "日");

    for col in 0..graphemes.len() {
        assert_eq!(app.cursor.col, col);
        assert_core_invariants(&app, &format!("move right col {col}"));
        if col + 1 < graphemes.len() {
            type_keys(&mut app, "l");
        }
    }
    type_keys(&mut app, "$");
    assert_eq!(app.cursor.col, graphemes.len() - 1);
    type_keys(&mut app, "0");
    assert_eq!(app.cursor.col, 0);
    type_keys(&mut app, "g_");
    assert_eq!(app.cursor.col, graphemes.len() - 1);
    type_keys(&mut app, "^");
    assert_eq!(app.cursor.col, 0);

    type_keys(&mut app, "jk");
    assert_core_invariants(&app, "unicode j/k");

    for seq in ["w", "w", "w", "e", "b", "b"] {
        type_keys(&mut app, seq);
        assert_core_invariants(&app, &format!("unicode motion {seq}"));
    }

    // x on combining diacritic deletes the ENTIRE grapheme
    let mut app = make_app("e\u{0301}X\n");
    type_keys(&mut app, "x");
    assert_eq!(buffer_text(&app), "X\n");

    // x on ZWJ emoji deletes the ENTIRE cluster
    let mut app = make_app("👨‍👩‍👧‍👦X\n");
    type_keys(&mut app, "x");
    assert_eq!(buffer_text(&app), "X\n");

    // Visual-mode r on ZWJ emoji replaces the ENTIRE cluster cleanly
    let mut app = make_app("👨‍👩‍👧‍👦X\n");
    type_keys(&mut app, "vr!");
    assert_eq!(buffer_text(&app), "!X\n");

    // Normal-mode r on single-codepoint CJK wide char
    let mut app = make_app("日本語\n");
    type_keys(&mut app, "r!");
    assert_eq!(buffer_text(&app), "!本語\n");

    // ~ on unicode/accented chars never splits or panics
    let mut app = make_app("éß日本語👨‍👩‍👧‍👦aB\n");
    type_keys(&mut app, "9~");
    assert_core_invariants(&app, "unicode toggle case");
}

#[test]
fn cat6_soft_wrap_narrow_widths_with_cjk_emoji_and_gj_gk() {
    let text = "日本語テスト\n👨‍👩‍👧‍👦🚀a\n\t\thello world\n\nshort\n";
    for wrap in [false, true] {
        for width in [1usize, 2, 3, 5, 10] {
            let mut app = make_app_sized(text, width as u16, 4);
            app.dispatch(Command::SetWrap(Some(wrap)));

            for line_idx in 0..app.buffer.line_count() {
                let spans = wrap_line_grapheme_ranges(&app.buffer, line_idx, width);
                assert!(!spans.is_empty(), "spans non-empty width={width}");
                let gcount = app.buffer.line_grapheme_count(line_idx);
                assert_eq!(spans.first().unwrap().start_col, 0);
                assert_eq!(spans.last().unwrap().end_col, gcount);
                for c in 0..=gcount {
                    let (sr, sc) = cursor_visual_pos(&app.buffer, line_idx, c, width);
                    assert!(sr < spans.len());
                    let back = col_for_visual_pos(&app.buffer, line_idx, sr, sc, width);
                    assert!(back <= gcount);
                }
            }

            for seq in ["gj", "gj", "gj", "gj", "gk", "gk", "$", "gj", "0", "j", "k"] {
                type_keys(&mut app, seq);
                assert_core_invariants(&app, &format!("wrap={wrap} w={width} seq={seq}"));
                let rows = app.render_pane_visual_rows(app.active_pane, width, 4);
                assert!(rows.len() <= 4);
                let _ = app.pane_cursor_screen_pos(app.active_pane, width, 4);
            }
        }
    }
}

// ============================================================================
// 7. Multi-Pane & Multi-Buffer Synchronization
// ============================================================================

#[test]
fn cat7_two_panes_same_buffer_edit_undo_redo_and_cursor_clamping() {
    let mut app = make_app("l0\nl1\nl2\nl3\nl4\nl5\nl6\n");
    let pane1 = app.active_pane;

    exec_ex(&mut app, "vsp");
    assert_eq!(app.pane_count(), 2);
    let pane2 = app.active_pane;
    assert_ne!(pane1, pane2);

    type_keys(&mut app, "G$");
    assert_eq!(app.cursor.line, 6);
    assert_eq!(app.cursor.col, 1);

    press_ctrl(&mut app, 'h');
    assert_eq!(app.active_pane, pane1);
    type_keys(&mut app, "gg6dd");
    assert_eq!(app.buffer.line_count(), 1);
    assert_core_invariants(&app, "pane1 after 6dd");

    let _ = app.render_pane_visual_rows(pane1, 40, 20);
    let _ = app.render_pane_visual_rows(pane2, 40, 20);

    press_ctrl(&mut app, 'l');
    assert_eq!(app.active_pane, pane2);
    assert_core_invariants(&app, "pane2 clamped after pane1 delete");
    assert_eq!(app.cursor.line, 0);

    type_keys(&mut app, "u");
    assert_eq!(app.buffer.line_count(), 7);
    assert_core_invariants(&app, "pane2 undo shared buffer");
    press_ctrl(&mut app, 'r');
    assert_eq!(app.buffer.line_count(), 1);
    assert_core_invariants(&app, "pane2 redo shared buffer");
}

#[test]
fn cat7_two_panes_different_buffers_isolation_and_lifecycle() {
    let dir = std::env::temp_dir().join(format!("vix_inv_cat7_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path1 = dir.join("one.rs");
    let path2 = dir.join("two.json");
    std::fs::write(&path1, "fn main() {}\n").unwrap();
    std::fs::write(&path2, "{\"k\": 1}\n").unwrap();

    let b1 = Buffer::from_file(&path1).unwrap();
    let b2 = Buffer::from_file(&path2).unwrap();
    let mut app = AppState::from_buffers(vec![b1, b2], &Config::default());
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
    app.ensure_syntax_ready();

    let pane1 = app.active_pane;
    let doc1 = app.active_doc;
    assert_eq!(app.doc_count(), 2);

    exec_ex(&mut app, "vsp");
    let pane2 = app.active_pane;
    assert_ne!(pane1, pane2);
    exec_ex(&mut app, "bn");
    let doc2 = app.active_doc;
    assert_ne!(doc1, doc2);
    assert_eq!(buffer_text(&app), "{\"k\": 1}\n");
    app.ensure_syntax_ready();

    // Edit doc2 in pane 2; verify doc1 in pane 1 stays clean and untouched
    type_keys(&mut app, "f1r9");
    assert_eq!(buffer_text(&app), "{\"k\": 9}\n");
    assert!(app.is_dirty());
    let pv1 = app.pane_view(pane1).unwrap();
    assert!(!pv1.is_dirty);
    assert_eq!(pv1.buffer.rope().to_string(), "fn main() {}\n");

    // Save doc2 via :w
    exec_ex(&mut app, "w");
    assert!(!app.is_dirty());
    assert_eq!(std::fs::read_to_string(&path2).unwrap(), "{\"k\": 9}\n");

    // Hop to pane 1 via Ctrl+h, check :bp/:bn
    press_ctrl(&mut app, 'h');
    assert_eq!(app.active_pane, pane1);
    assert_eq!(app.active_doc, doc1);
    assert!(!app.is_dirty());

    // Edit doc1, verify :bd without ! refuses dirty buffer, :bd! deletes it
    type_keys(&mut app, "i// ");
    press_esc(&mut app);
    assert!(app.is_dirty());
    exec_ex(&mut app, "bd");
    assert_eq!(app.doc_count(), 2, ":bd must refuse dirty buffer");
    exec_ex(&mut app, "bd!");
    assert_eq!(app.doc_count(), 1, ":bd! must delete dirty buffer");
    assert_core_invariants(&app, "after bd!");

    // Close one pane with :q -> stays open with 1 pane remaining
    let outcome = app.dispatch(Command::ExecuteExCommand("q".to_string()));
    assert_eq!(outcome, vix_core::DispatchOutcome::Continue);
    assert_eq!(app.pane_count(), 1);
    assert_core_invariants(&app, "after closing split pane");

    // Save and quit last pane with :wq
    type_keys(&mut app, "f9r7");
    let outcome = app.dispatch(Command::ExecuteExCommand("wq".to_string()));
    assert_eq!(outcome, vix_core::DispatchOutcome::Quit);
    assert_eq!(std::fs::read_to_string(&path2).unwrap(), "{\"k\": 7}\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cat7_multi_pane_ctrl_w_navigation_and_only() {
    let mut app = make_app("a\nb\nc\nd\n");
    let p1 = app.active_pane;

    // Create 3-pane layout: horizontal split then vertical split
    exec_ex(&mut app, "sp");
    let p2 = app.active_pane;
    exec_ex(&mut app, "vsp");
    let p3 = app.active_pane;
    assert_eq!(app.pane_count(), 3);
    assert_ne!(p1, p2);
    assert_ne!(p2, p3);

    // Focus hopping with Ctrl+h / Ctrl+k / Ctrl+j / Ctrl+l and Ctrl+w w
    press_ctrl(&mut app, 'h');
    assert_eq!(app.active_pane, p2);
    press_ctrl(&mut app, 'k');
    assert_eq!(app.active_pane, p1);
    press_ctrl(&mut app, 'j');
    assert!(app.active_pane == p2 || app.active_pane == p3);
    press_ctrl(&mut app, 'w');
    type_keys(&mut app, "w");
    assert_core_invariants(&app, "after Ctrl+w w");

    // Ctrl+w o (:only) collapses all other panes cleanly
    press_ctrl(&mut app, 'w');
    type_keys(&mut app, "o");
    assert_eq!(app.pane_count(), 1);
    assert_core_invariants(&app, "after Ctrl+w o");
}

// ============================================================================
// 8. Marks, Jump List, Registers & Search/Substitute Invariants
// ============================================================================

#[test]
fn cat8_named_registers_append_and_paste_consistency() {
    let mut app = make_app("alpha beta\ngamma delta\nepsilon\n");

    type_keys(&mut app, "\"ayw");
    assert_eq!(app.registers.read(Some('a')).unwrap().text, "alpha ");
    type_keys(&mut app, "w\"byw");
    assert_eq!(app.registers.read(Some('b')).unwrap().text, "beta");
    assert_eq!(app.registers.read(Some('a')).unwrap().text, "alpha ");

    // Uppercase append "A appends charwise onto "a
    type_keys(&mut app, "j0\"Ayw");
    assert_eq!(app.registers.read(Some('a')).unwrap().text, "alpha gamma ");
    assert!(!app.registers.read(Some('a')).unwrap().linewise);

    // Linewise yank into "c + uppercase append "C
    type_keys(&mut app, "gg\"cyy");
    type_keys(&mut app, "j\"Cyy");
    let reg_c = app.registers.read(Some('c')).unwrap();
    assert!(reg_c.linewise);
    assert_eq!(reg_c.text, "alpha beta\ngamma delta");

    // Paste from "a and "c
    type_keys(&mut app, "G0\"aP");
    assert_eq!(app.buffer.line_str(2), "alpha gamma epsilon");
    type_keys(&mut app, "\"cp");
    assert_eq!(app.buffer.line_count(), 5);
    assert_eq!(app.buffer.line_str(3), "alpha beta");
    assert_eq!(app.buffer.line_str(4), "gamma delta");
    assert_core_invariants(&app, "named register paste");
}

#[test]
fn cat8_marks_survive_edits_and_clamp_safely_on_deletion() {
    let mut app = make_app("line0\nline1_long_text\nline2\nline3\nline4\n");

    type_keys(&mut app, "j10lma");
    type_keys(&mut app, "G3lmb");

    // Delete lines 3 and 4 so mark 'b' points past EOF
    type_keys(&mut app, "3G2dd");
    assert_eq!(app.buffer.line_count(), 3);

    // Shorten line 1 so mark 'a' col (10) exceeds line length
    type_keys(&mut app, "2G03lD");
    assert_eq!(app.buffer.line_str(1), "lin");

    type_keys(&mut app, "gg`a");
    assert_core_invariants(&app, "jump `a after shorten");
    assert_eq!(app.cursor.line, 1);
    type_keys(&mut app, "gg'a");
    assert_core_invariants(&app, "jump 'a");

    type_keys(&mut app, "gg`b");
    assert_core_invariants(&app, "jump `b after line deletion");
    type_keys(&mut app, "gg'b");
    assert_core_invariants(&app, "jump 'b after line deletion");
}

#[test]
fn cat8_jump_list_bounds_safety_after_edits_and_deletions() {
    let mut app = make_app("l0\nl1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9_long_end\n");

    type_keys(&mut app, "G");
    type_keys(&mut app, "gg");
    type_keys(&mut app, "7G");
    type_keys(&mut app, "G$");

    type_keys(&mut app, "gg9dd");
    assert_eq!(app.buffer.line_count(), 1);

    for i in 0..8 {
        press_ctrl(&mut app, 'o');
        assert_core_invariants(&app, &format!("Ctrl+o #{i}"));
    }
    for i in 0..8 {
        press_ctrl(&mut app, 'i');
        assert_core_invariants(&app, &format!("Ctrl+i #{i}"));
    }
}

#[test]
fn cat8_search_and_substitute_invariants() {
    let mut app = make_app("foo bar foo\nfoo.bar [a]*\\z\nbar foo baz\n");

    // Incremental '/' search + Backspace + Esc restores original cursor
    type_keys(&mut app, "0");
    type_keys(&mut app, "/baz");
    assert_eq!(app.mode, Mode::Search);
    assert_eq!(app.cursor.line, 2);
    press_backspace(&mut app);
    press_esc(&mut app);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!((app.cursor.line, app.cursor.col), (0, 0));

    // Confirm '/' search and wrap with n / N
    type_keys(&mut app, "/foo");
    press_enter(&mut app);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!((app.cursor.line, app.cursor.col), (0, 0));
    type_keys(&mut app, "n");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 8));
    type_keys(&mut app, "n");
    assert_eq!((app.cursor.line, app.cursor.col), (1, 0));
    type_keys(&mut app, "n");
    assert_eq!((app.cursor.line, app.cursor.col), (2, 4));
    type_keys(&mut app, "n");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 0));
    type_keys(&mut app, "N");
    assert_eq!((app.cursor.line, app.cursor.col), (2, 4));

    // Backward '?' search
    type_keys(&mut app, "?bar");
    press_enter(&mut app);
    assert_eq!((app.cursor.line, app.cursor.col), (2, 0));
    type_keys(&mut app, "n");
    assert_eq!((app.cursor.line, app.cursor.col), (1, 4));

    // '*' and '#' word-under-cursor search
    let mut app = make_app("cat caterpillar cat\ncat\n");
    type_keys(&mut app, "*");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 16));
    type_keys(&mut app, "#");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 0));

    // :s, :%s, :'<,'>s with empty replacement, regex-like literal chars, and single undo
    let orig = "a.b [x]*\\1 a.b\na.b [x]*\\1\na.b\n";
    let mut app = make_app(orig);

    // Current-line :s (non-global replaces only first occurrence)
    exec_ex(&mut app, "s/a.b/Z/");
    assert_eq!(buffer_text(&app), "Z [x]*\\1 a.b\na.b [x]*\\1\na.b\n");
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), orig);
    assert!(!app.is_dirty());

    // :%s with regex-like literal chars (\\ escapes literal '\' in ex parser) & empty replacement
    exec_ex(&mut app, "%s/[x]*\\\\1//g");
    assert_eq!(buffer_text(&app), "a.b  a.b\na.b \na.b\n");
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), orig);
    assert!(!app.is_dirty());

    // Visual range :'<,'>s/a.b/Q/g entered via ':' directly from VisualLine mode
    type_keys(&mut app, "ggVj:s/a.b/Q/g");
    press_enter(&mut app);
    assert_eq!(buffer_text(&app), "Q [x]*\\1 Q\nQ [x]*\\1\na.b\n");
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), orig);
    assert!(!app.is_dirty());
}

#[test]
fn cat8_search_whole_word_reset_and_empty_buffer_search() {
    // '*' activates whole-word search; subsequent '/' resets whole_word to false
    let mut app = make_app("cat caterpillar cat\n");
    type_keys(&mut app, "*");
    assert_eq!(app.cursor.col, 16);
    type_keys(&mut app, "0/cat");
    press_enter(&mut app);
    type_keys(&mut app, "n");
    assert_eq!(
        app.cursor.col, 4,
        "'/' must match substring inside caterpillar"
    );

    // Searching on an empty buffer never panics
    let mut app = make_app("");
    type_keys(&mut app, "/abc");
    press_enter(&mut app);
    type_keys(&mut app, "nN*#");
    type_keys(&mut app, "?xyz");
    press_enter(&mut app);
    assert_core_invariants(&app, "search on empty buffer");
}

// ============================================================================
// 9. Deterministic Fuzz / Property-Style State Machine Stress Test
// ============================================================================

struct Xorshift64(u64);

impl Xorshift64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }
}

fn drive_random_step(app: &mut AppState, rng: &mut Xorshift64) {
    match app.mode {
        Mode::Normal => {
            let pick = rng.gen_range(100);
            match pick {
                0..=29 => {
                    let keys = [
                        'h', 'j', 'k', 'l', 'w', 'b', 'e', 'W', 'B', 'E', '0', '$', '^', 'G', '%',
                        ';', ',', '*', '#', 'n', 'N',
                    ];
                    let ch = keys[rng.gen_range(keys.len())];
                    app.handle_key(key_char(ch));
                }
                30..=44 => {
                    let seqs = [
                        "gg", "ge", "g_", "gj", "gk", "gv", "dd", "yy", ">>", "<<", "dw", "dW",
                        "de", "db", "di(", "da(", "ci\"", "ciw", "caw", "di[", "di{", "fa", "Fa",
                        "te", "Te", "ma", "`a", "'a", "rX",
                    ];
                    type_keys(app, seqs[rng.gen_range(seqs.len())]);
                }
                45..=59 => {
                    let ops = [
                        'x', '~', 'J', 'p', 'P', '.', 'u', 'i', 'I', 'a', 'A', 'o', 'O', 's', 'S',
                        'C', 'D', 'v', 'V',
                    ];
                    let ch = ops[rng.gen_range(ops.len())];
                    app.handle_key(key_char(ch));
                }
                60..=69 => {
                    let cnt = char::from_digit((rng.gen_range(5) + 1) as u32, 10).unwrap();
                    app.handle_key(key_char(cnt));
                    let actions = ['h', 'j', 'k', 'l', 'w', 'b', 'x', '~', 'J'];
                    app.handle_key(key_char(actions[rng.gen_range(actions.len())]));
                }
                70..=82 => {
                    let ctrls = ['v', 'r', 'd', 'u', 'f', 'b', 'o', 'i', 'a', 'x', 'h', 'l'];
                    press_ctrl(app, ctrls[rng.gen_range(ctrls.len())]);
                }
                83..=88 => {
                    let triggers = [':', '/', '?'];
                    app.handle_key(key_char(triggers[rng.gen_range(triggers.len())]));
                }
                89..=93 => {
                    let pastes = ["hi", "日本語", "e\u{0301}\n🚀", "a\r\nb"];
                    app.dispatch(Command::PasteText(
                        pastes[rng.gen_range(pastes.len())].to_string(),
                    ));
                }
                94..=96 => {
                    let ex = ["1", "999", "s/a/b/", "%s/e/E/g", "set wrap!"];
                    exec_ex(app, ex[rng.gen_range(ex.len())]);
                }
                _ => {
                    if app.pane_count() < 3 && rng.gen_range(2) == 0 {
                        app.dispatch(Command::SplitPane {
                            axis: if rng.gen_range(2) == 0 {
                                SplitAxis::Vertical
                            } else {
                                SplitAxis::Horizontal
                            },
                            path: None,
                        });
                    } else if app.pane_count() > 1 {
                        app.dispatch(Command::ClosePane { force: false });
                    }
                }
            }
        }
        Mode::Insert => {
            let pick = rng.gen_range(10);
            match pick {
                0..=3 => {
                    let chars = ['a', ' ', '9', '(', ')', '"', 'é', '日', '🚀'];
                    app.handle_key(key_char(chars[rng.gen_range(chars.len())]));
                }
                4 => press_enter(app),
                5 => press_backspace(app),
                6 => {
                    app.handle_key(KeyEvent::plain(KeyCode::Tab));
                }
                7 => {
                    app.dispatch(Command::PasteText("α\nβ".to_string()));
                }
                _ => press_esc(app),
            }
        }
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
            let pick = rng.gen_range(14);
            match pick {
                0..=4 => {
                    let moves = ['h', 'j', 'k', 'l', 'w', 'b', '$', '0', 'o'];
                    app.handle_key(key_char(moves[rng.gen_range(moves.len())]));
                }
                5..=10 => {
                    let ops = ['d', 'y', 'c', '~', '>', '<', 'I', 'A'];
                    let ch = ops[rng.gen_range(ops.len())];
                    app.handle_key(key_char(ch));
                }
                11 => {
                    type_keys(app, "r*");
                }
                12 => {
                    app.dispatch(Command::PasteText("P".to_string()));
                }
                _ => press_esc(app),
            }
        }
        Mode::Command => {
            let pick = rng.gen_range(6);
            match pick {
                0..=2 => {
                    let chars = ['1', 's', '/', 'a', 'b', 'w'];
                    app.handle_key(key_char(chars[rng.gen_range(chars.len())]));
                }
                3 => press_backspace(app),
                4 => press_enter(app),
                _ => press_esc(app),
            }
        }
        Mode::Search => {
            let pick = rng.gen_range(6);
            match pick {
                0..=2 => {
                    let chars = ['a', 'e', '日', '1', '('];
                    app.handle_key(key_char(chars[rng.gen_range(chars.len())]));
                }
                3 => press_backspace(app),
                4 => press_enter(app),
                _ => press_esc(app),
            }
        }
        _ => {
            press_esc(app);
        }
    }
}

#[test]
fn cat9_deterministic_fuzz_state_machine_invariants() {
    let initial = "hello café 🚀 (a [b {c}])\n\t日本語 42 end\n\n👨‍👩‍👧‍👦 e\u{0301} \"quote\"\nshort\n";
    let seeds = [0x1234_5678_9abc_def0u64, 42, 1337, 999_999, 0xdead_beef];

    for (seed_idx, &seed) in seeds.iter().enumerate() {
        let mut rng = Xorshift64::new(seed);
        let width = if seed_idx % 2 == 0 { 6u16 } else { 12u16 };
        let height = 4u16;
        let mut app = make_app_sized(initial, width, height);
        app.dispatch(Command::SetWrap(Some(seed_idx % 2 == 0)));

        for step in 0..500 {
            drive_random_step(&mut app, &mut rng);
            let ctx = format!("seed={seed} step={step} mode={:?}", app.mode);
            assert_core_invariants(&app, &ctx);

            let _ = app.render_pane_visual_rows(app.active_pane, width as usize, height as usize);
            let _ = app.pane_cursor_screen_pos(app.active_pane, width as usize, height as usize);
        }
    }
}

#[test]
fn cat9_direct_command_api_smoke() {
    let mut app = make_app("alpha (beta) gamma\n");
    app.dispatch(Command::Motion {
        motion: Motion::CharFind {
            kind: CharFindKind::FindForward,
            target: '(',
        },
        count: None,
    });
    app.dispatch(Command::Move {
        dir: Direction::Right,
        count: 1,
    });
    app.dispatch(Command::ApplyOperator {
        op: Operator::Change,
        target: OperatorTarget::TextObject {
            scope: TextObjectScope::Inner,
            kind: TextObjectKind::Paren,
        },
        count: 1,
        register: None,
    });
    app.dispatch(Command::InsertChar('X'));
    app.dispatch(Command::ExitInsertMode);
    app.dispatch(Command::EnterInsertMode(InsertPosition::LineEnd));
    app.dispatch(Command::InsertChar('!'));
    app.dispatch(Command::ExitInsertMode);
    app.dispatch(Command::EnterVisual(VisualKind::Char));
    app.dispatch(Command::ExitVisual);
    app.dispatch(Command::Substitute {
        range: SubstituteRange::AllLines,
        pattern: "gamma".to_string(),
        replacement: "GAMMA".to_string(),
        global: true,
    });
    assert_eq!(buffer_text(&app), "alpha (X) GAMMA!\n");
    assert_core_invariants(&app, "direct command api");
}

// ============================================================================
// Discovered Genuine vix-core Bug Regressions
// ============================================================================

#[test]
fn bug_repro_join_lines_undo_redo_corrupts_buffer() {
    let initial = "foo\n  bar\n";
    let mut app = make_app(initial);
    type_keys(&mut app, "J");
    assert_eq!(buffer_text(&app), "foo bar\n");

    type_keys(&mut app, "u");
    assert_eq!(
        buffer_text(&app),
        initial,
        "Undo of J must restore newline and indent"
    );
    assert!(!app.is_dirty());

    press_ctrl(&mut app, 'r');
    assert_eq!(
        buffer_text(&app),
        "foo bar\n",
        "Redo of J must re-join lines"
    );
}

#[test]
fn bug_repro_open_below_no_trailing_newline_oob_cursor_line() {
    for text in ["", "a", "foo\nbar"] {
        let mut app = make_app(text);
        type_keys(&mut app, "Go");
        assert_eq!(app.mode, Mode::Insert);
        assert!(
            app.cursor.line < app.buffer.line_count(),
            "text={text:?}: cursor.line ({}) must be < line_count ({})",
            app.cursor.line,
            app.buffer.line_count()
        );
    }
}

#[test]
fn bug_repro_visual_paste_text_unclamped_cursor_col() {
    // VisualLine: start_col = 10, replace whole line with 1-char "P" -> cursor.col stays 10 > 0!
    let mut app = make_app("hello world\n");
    type_keys(&mut app, "$V");
    app.dispatch(Command::PasteText("P".to_string()));
    assert_core_invariants(&app, "VisualLine PasteText shorter replacement");

    // VisualBlock: min_line is empty "" while min_col = 3 -> cursor.col becomes 3 > 0!
    let mut app = make_app("\nabcdef\n");
    type_keys(&mut app, "j03l");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "k");
    app.dispatch(Command::PasteText("P".to_string()));
    assert_core_invariants(&app, "VisualBlock PasteText ragged min_line");
}

#[test]
fn bug_repro_replace_char_normal_splits_grapheme_cluster() {
    let mut app = make_app("👨‍👩‍👧‍👦X\n");
    type_keys(&mut app, "r!");
    assert_eq!(buffer_text(&app), "!X\n");

    let mut app = make_app("e\u{0301}X\n");
    type_keys(&mut app, "r!");
    assert_eq!(buffer_text(&app), "!X\n");
}

#[test]
fn bug_repro_jump_to_line_and_mark_oob_col_on_whitespace_and_tabs() {
    let mut app = make_app("    \n\t\tfoo\n");
    exec_ex(&mut app, "1");
    assert_core_invariants(&app, ":1 on whitespace-only line");

    exec_ex(&mut app, "2");
    assert_core_invariants(&app, ":2 on tab-indented line");

    let mut app = make_app("    \nhello\n");
    type_keys(&mut app, "ma");
    type_keys(&mut app, "j'a");
    assert_core_invariants(&app, "'a on whitespace-only line");
}

#[test]
fn bug_repro_caret_motion_wrong_col_on_tab_indented_line() {
    let mut app = make_app("\t\tfoo\n");
    type_keys(&mut app, "$^");
    // Grapheme 0='\t', 1='\t', 2='f' -> `^` should land on col 2 ('f'), not col 4 ('o')
    assert_eq!(app.cursor.col, 2);
}

#[test]
fn bug_repro_text_object_on_closing_delimiter_skips_inner_pair() {
    let mut app = make_app("fn(a, (), d)\n");
    // Place cursor on ')' of inner empty parens () at col 7
    type_keys(&mut app, "07lda(");
    assert_eq!(buffer_text(&app), "fn(a, , d)\n");
}

#[test]
fn bug_repro_substitute_after_multi_char_grapheme_corrupts_line() {
    let mut app = make_app("👨‍👩‍👧‍👦 foo\n");
    exec_ex(&mut app, "%s/foo/bar/g");
    assert_eq!(buffer_text(&app), "👨‍👩‍👧‍👦 bar\n");

    let mut app = make_app("e\u{0301} foo\n");
    exec_ex(&mut app, "%s/foo/bar/g");
    assert_eq!(buffer_text(&app), "e\u{0301} bar\n");
}

#[test]
fn bug_repro_visual_indent_corrupts_gv_last_visual() {
    let mut app = make_app("abc\n\ndef\n");
    press_ctrl(&mut app, 'v');
    type_keys(&mut app, "2j>");
    assert_eq!(buffer_text(&app), "    abc\n\n    def\n");
    type_keys(&mut app, "gv<");
    assert_eq!(buffer_text(&app), "abc\n\ndef\n");
}

#[test]
fn operator_directions_dj_dk_cj_ck_yj_yk_dh_dl_and_arrows() {
    // dj, dk, d2j, 2dj, 2d2j, and undo/redo round-trips
    let mut app = make_app("l0\nl1\nl2\nl3\nl4\nl5\n");
    type_keys(&mut app, "dj");
    assert_eq!(buffer_text(&app), "l2\nl3\nl4\nl5\n");
    assert_eq!(app.registers.unnamed().unwrap().text, "l0\nl1");
    assert!(app.registers.unnamed().unwrap().linewise);
    assert_core_invariants(&app, "dj");
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), "l0\nl1\nl2\nl3\nl4\nl5\n");
    press_ctrl(&mut app, 'r');
    assert_eq!(buffer_text(&app), "l2\nl3\nl4\nl5\n");
    type_keys(&mut app, "u");

    // dk on line 2 deletes lines 1..=2
    type_keys(&mut app, "gg2jdk");
    assert_eq!(buffer_text(&app), "l0\nl3\nl4\nl5\n");
    assert_eq!(app.registers.unnamed().unwrap().text, "l1\nl2");
    assert!(app.registers.unnamed().unwrap().linewise);
    assert_core_invariants(&app, "dk");
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), "l0\nl1\nl2\nl3\nl4\nl5\n");

    // d2j deletes 3 lines (0..=2)
    type_keys(&mut app, "ggd2j");
    assert_eq!(buffer_text(&app), "l3\nl4\nl5\n");
    assert_eq!(app.registers.unnamed().unwrap().text, "l0\nl1\nl2");
    assert_core_invariants(&app, "d2j");
    type_keys(&mut app, "u");

    // 2dj deletes 3 lines (0..=2)
    type_keys(&mut app, "gg2dj");
    assert_eq!(buffer_text(&app), "l3\nl4\nl5\n");
    assert_core_invariants(&app, "2dj");
    type_keys(&mut app, "u");

    // 2d2j multiplies counts -> 4 lines down (0..=4)
    type_keys(&mut app, "gg2d2j");
    assert_eq!(buffer_text(&app), "l5\n");
    assert_eq!(app.registers.unnamed().unwrap().text, "l0\nl1\nl2\nl3\nl4");
    assert_core_invariants(&app, "2d2j");
    type_keys(&mut app, "u");
    assert_eq!(buffer_text(&app), "l0\nl1\nl2\nl3\nl4\nl5\n");

    // dk at line 0 and dj at last line are clean no-ops (do not edit buffer or clobber register)
    type_keys(&mut app, "gg\"ayy");
    let before_reg = app.registers.unnamed().cloned();
    type_keys(&mut app, "dk");
    assert_eq!(buffer_text(&app), "l0\nl1\nl2\nl3\nl4\nl5\n");
    assert_eq!(app.registers.unnamed().cloned(), before_reg);
    type_keys(&mut app, "Gdj");
    assert_eq!(buffer_text(&app), "l0\nl1\nl2\nl3\nl4\nl5\n");
    assert_eq!(app.registers.unnamed().cloned(), before_reg);
    assert_core_invariants(&app, "dk at line 0 / dj at EOF no-op");

    // dj at second-to-last line (EOF without trailing newline) leaves no stray trailing newline
    let mut app_eof = make_app("a\nb\nc");
    type_keys(&mut app_eof, "jdj");
    assert_eq!(buffer_text(&app_eof), "a");
    assert_core_invariants(&app_eof, "dj at EOF no trailing newline");
    type_keys(&mut app_eof, "u");
    assert_eq!(buffer_text(&app_eof), "a\nb\nc");

    // cj and ck: delete lines linewise, leave empty line in Insert mode, single undo/redo
    let mut app_c = make_app("l0\nl1\nl2\nl3\n");
    type_keys(&mut app_c, "cjNEW");
    press_esc(&mut app_c);
    assert_eq!(buffer_text(&app_c), "NEW\nl2\nl3\n");
    assert_eq!(app_c.registers.unnamed().unwrap().text, "l0\nl1");
    assert!(app_c.registers.unnamed().unwrap().linewise);
    assert_core_invariants(&app_c, "cj");
    type_keys(&mut app_c, "u");
    assert_eq!(buffer_text(&app_c), "l0\nl1\nl2\nl3\n");
    press_ctrl(&mut app_c, 'r');
    assert_eq!(buffer_text(&app_c), "NEW\nl2\nl3\n");

    type_keys(&mut app_c, "GckEND");
    press_esc(&mut app_c);
    assert_eq!(buffer_text(&app_c), "NEW\nEND\n");
    assert_eq!(app_c.registers.unnamed().unwrap().text, "l2\nl3");
    assert!(app_c.registers.unnamed().unwrap().linewise);
    assert_core_invariants(&app_c, "ck at EOF");
    type_keys(&mut app_c, "u");
    assert_eq!(buffer_text(&app_c), "NEW\nl2\nl3\n");

    // yj and yk yank linewise
    let mut app_y = make_app("alpha\nbeta\ngamma\n");
    type_keys(&mut app_y, "yj");
    assert_eq!(app_y.registers.unnamed().unwrap().text, "alpha\nbeta");
    assert!(app_y.registers.unnamed().unwrap().linewise);
    assert_eq!(buffer_text(&app_y), "alpha\nbeta\ngamma\n");
    type_keys(&mut app_y, "Gyk");
    assert_eq!(app_y.registers.unnamed().unwrap().text, "beta\ngamma");
    assert!(app_y.registers.unnamed().unwrap().linewise);

    // dh and dl (charwise)
    let mut app_hl = make_app("abcd\n");
    type_keys(&mut app_hl, "dl");
    assert_eq!(buffer_text(&app_hl), "bcd\n");
    assert_eq!(app_hl.registers.unnamed().unwrap().text, "a");
    assert!(!app_hl.registers.unnamed().unwrap().linewise);
    assert_eq!(app_hl.cursor.col, 0);
    type_keys(&mut app_hl, "2ldh");
    assert_eq!(buffer_text(&app_hl), "bd\n");
    assert_eq!(app_hl.registers.unnamed().unwrap().text, "c");
    assert!(!app_hl.registers.unnamed().unwrap().linewise);
    assert_eq!(app_hl.cursor.col, 1);
    assert_core_invariants(&app_hl, "dh and dl");
    type_keys(&mut app_hl, "uu");
    assert_eq!(buffer_text(&app_hl), "abcd\n");

    // Arrow keys with operators (d<Down>, d<Right>)
    let mut app_arr = make_app("x0\nx1\nx2\n");
    app_arr.handle_key(key_char('d'));
    app_arr.handle_key(KeyEvent::plain(KeyCode::Down));
    assert_eq!(buffer_text(&app_arr), "x2\n");
    app_arr.handle_key(key_char('d'));
    app_arr.handle_key(KeyEvent::plain(KeyCode::Right));
    assert_eq!(buffer_text(&app_arr), "2\n");
    assert_core_invariants(&app_arr, "arrow keys with operators");
}

#[test]
fn gp_and_big_gp_charwise_linewise_blockwise_eof_and_dot_repeat() {
    // Charwise single-line gp: cursor lands on char immediately AFTER pasted text
    let mut app = make_app("ad\n");
    app.registers.write(None, "bc", false);
    type_keys(&mut app, "gp");
    assert_eq!(buffer_text(&app), "abcd\n");
    assert_eq!((app.cursor.line, app.cursor.col), (0, 3)); // on 'd'
    assert_core_invariants(&app, "charwise gp");

    // Charwise single-line gP: cursor lands on char immediately AFTER pasted text
    let mut app2 = make_app("cd\n");
    app2.registers.write(None, "ab", false);
    type_keys(&mut app2, "gP");
    assert_eq!(buffer_text(&app2), "abcd\n");
    assert_eq!((app2.cursor.line, app2.cursor.col), (0, 2)); // on 'c'
    assert_core_invariants(&app2, "charwise gP");

    // 2gp and "agp
    let mut app3 = make_app("ad\n");
    app3.registers.write(Some('a'), "xy", false);
    type_keys(&mut app3, "\"a2gp");
    assert_eq!(buffer_text(&app3), "axyxyd\n");
    assert_eq!((app3.cursor.line, app3.cursor.col), (0, 5)); // on 'd'
    assert_core_invariants(&app3, "\"a2gp");

    // Dot-repeat `.` repeats gp (including register and move_cursor_after!)
    type_keys(&mut app3, "0.");
    // At col 0 ('a'), repeating "a2gp inserts "xyxy" after 'a' -> "axyxyxyxyd\n", cursor at col 5 ('x')
    assert_eq!(buffer_text(&app3), "axyxyxyxyd\n");
    assert_eq!((app3.cursor.line, app3.cursor.col), (0, 5));
    assert_core_invariants(&app3, "dot-repeat gp");

    // Charwise multi-line gp & EOL clamping
    let mut app_ml = make_app("ad\n");
    app_ml.registers.write(None, "X\nYZ", false);
    type_keys(&mut app_ml, "gp");
    assert_eq!(buffer_text(&app_ml), "aX\nYZd\n");
    assert_eq!((app_ml.cursor.line, app_ml.cursor.col), (1, 2)); // on 'd'
    assert_core_invariants(&app_ml, "multi-line charwise gp");

    let mut app_eol = make_app("ab\n");
    app_eol.registers.write(None, "cd", false);
    type_keys(&mut app_eol, "$gp");
    assert_eq!(buffer_text(&app_eol), "abcd\n");
    assert_eq!((app_eol.cursor.line, app_eol.cursor.col), (0, 3)); // clamped to 'd'
    assert_core_invariants(&app_eol, "charwise gp EOL clamp");

    // Linewise gp: cursor at col 0 of line immediately AFTER last pasted line
    let mut app_lw = make_app("L0\nL1\nL2\n");
    app_lw.registers.write(None, "X\nY", true);
    type_keys(&mut app_lw, "gp");
    assert_eq!(buffer_text(&app_lw), "L0\nX\nY\nL1\nL2\n");
    assert_eq!((app_lw.cursor.line, app_lw.cursor.col), (3, 0)); // on "L1"
    assert_core_invariants(&app_lw, "linewise gp");

    // Linewise gP: cursor at col 0 of line immediately AFTER last pasted line
    type_keys(&mut app_lw, "gP");
    assert_eq!(buffer_text(&app_lw), "L0\nX\nY\nX\nY\nL1\nL2\n");
    assert_eq!((app_lw.cursor.line, app_lw.cursor.col), (5, 0)); // still on "L1"
    assert_core_invariants(&app_lw, "linewise gP");

    // Linewise gp at EOF clamps to last line, col 0
    let mut app_lw_eof = make_app("L0\nL1\n");
    app_lw_eof.registers.write(None, "Z", true);
    type_keys(&mut app_lw_eof, "G2gp");
    assert_eq!(buffer_text(&app_lw_eof), "L0\nL1\nZ\nZ\n");
    assert_eq!((app_lw_eof.cursor.line, app_lw_eof.cursor.col), (3, 0));
    assert_core_invariants(&app_lw_eof, "linewise 2gp EOF clamp");

    // Blockwise gp places cursor safely after pasted block
    let mut app_bw = make_app("1234\n5678\n");
    app_bw.registers.write_blockwise(None, "ab\ncd");
    type_keys(&mut app_bw, "gp");
    assert_eq!(buffer_text(&app_bw), "1ab234\n5cd678\n");
    assert_eq!((app_bw.cursor.line, app_bw.cursor.col), (1, 3)); // on '6' after "cd"
    assert_core_invariants(&app_bw, "blockwise gp");
}

#[test]
fn smart_backspace_soft_tab_4_spaces_and_undo_redo() {
    // Insert <Tab> + <Backspace> deletes 4 spaces in 1 step
    let mut app = make_app("\n");
    type_keys(&mut app, "i");
    app.handle_key(KeyEvent::plain(KeyCode::Tab));
    assert_eq!(buffer_text(&app), "    \n");
    assert_eq!(app.cursor.col, 4);
    press_backspace(&mut app);
    assert_eq!(buffer_text(&app), "\n");
    assert_eq!(app.cursor.col, 0);
    press_esc(&mut app);
    assert_core_invariants(&app, "Tab + Backspace");

    // 6 leading spaces + <Backspace> -> col 4 (deletes 2), then <Backspace> -> col 0 (deletes 4)
    let mut app2 = make_app("      foo\n");
    app2.cursor.col = 6;
    type_keys(&mut app2, "i");
    press_backspace(&mut app2);
    assert_eq!(buffer_text(&app2), "    foo\n");
    assert_eq!(app2.cursor.col, 4);
    press_backspace(&mut app2);
    assert_eq!(buffer_text(&app2), "foo\n");
    assert_eq!(app2.cursor.col, 0);
    press_esc(&mut app2);
    assert_core_invariants(&app2, "6 leading spaces smart backspace");

    // Single undo restores all 6 spaces (grouped per insert session), redo re-deletes
    type_keys(&mut app2, "u");
    assert_eq!(buffer_text(&app2), "      foo\n");
    press_ctrl(&mut app2, 'r');
    assert_eq!(buffer_text(&app2), "foo\n");

    // Mid-line 4-space soft tab at multiple of 4 deletes all 4 spaces in one Backspace
    let mut app_mid = make_app("fooo    bar\n");
    app_mid.cursor.col = 8;
    type_keys(&mut app_mid, "i");
    press_backspace(&mut app_mid);
    assert_eq!(buffer_text(&app_mid), "fooobar\n");
    assert_eq!(app_mid.cursor.col, 4);
    press_esc(&mut app_mid);
    type_keys(&mut app_mid, "u");
    assert_eq!(buffer_text(&app_mid), "fooo    bar\n");
    assert_core_invariants(&app_mid, "mid-line 4-space soft tab backspace");

    // "foo " + <Backspace> deletes only 1 space
    let mut app_word = make_app("foo \n");
    type_keys(&mut app_word, "A");
    assert_eq!(app_word.cursor.col, 4);
    press_backspace(&mut app_word);
    assert_eq!(buffer_text(&app_word), "foo\n");
    assert_eq!(app_word.cursor.col, 3);
    press_esc(&mut app_word);
    assert_core_invariants(&app_word, "single space after word backspace");

    // Literal '\t' deletes in 1 step
    let mut app_tab = make_app("\tfoo\n");
    app_tab.cursor.col = 1;
    type_keys(&mut app_tab, "i");
    press_backspace(&mut app_tab);
    assert_eq!(buffer_text(&app_tab), "foo\n");
    assert_eq!(app_tab.cursor.col, 0);
    press_esc(&mut app_tab);
    type_keys(&mut app_tab, "u");
    assert_eq!(buffer_text(&app_tab), "\tfoo\n");
    assert_core_invariants(&app_tab, "literal tab backspace");
}
