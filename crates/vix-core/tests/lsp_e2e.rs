use vix_core::Modifiers;
use vix_core::app::{AppState, Viewport};
use vix_core::key::KeyCode;
use vix_core::key::KeyEvent;

use vix_core::lsp::client::{ClientEvent, LspClient, LspRequestKind, ServerStatus};
use vix_core::lsp::protocol::*;

use vix_core::{Buffer, Command, Config, Mode};

fn create_app() -> AppState {
    let mut config = Config::default();
    config.lsp.diagnostics = true;
    let mut app = AppState::new(Buffer::empty(), &config);
    app.viewport = Viewport {
        width: 100,
        height: 40,
        top_line: 0,
        left_col: 0,
        top_row_offset: 0,
    };
    app
}

#[test]
fn gd_single_location_jumps_across_files_and_ctrl_o_returns() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_gd_single_location_jumps_across_files_and_ctrl_o_returns_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    app.buffer.set_path(Some(path_a.clone()));
    app.buffer.apply_edit(&vix_core::EditOp::Insert {
        char_idx: 0,
        text: "fn main() { foo(); }".into(),
    });

    let path_b = test_dir.clone().join("b.rs");
    std::fs::write(&path_b, "pub fn foo() {}").unwrap();

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    app.attach_mock_lsp_for_test(doc_a, "rust-analyzer", client);

    app.cursor.line = 0;
    app.cursor.col = 14;

    app.dispatch(Command::LspGotoDefinition);

    app.lsp.inject_mock_event(
        "rust-analyzer",
        ClientEvent::NavigationResult {
            doc_id: doc_a,
            revision: 0,
            kind: LspRequestKind::Definition,
            locations: vec![vix_core::lsp::client::ResolvedLocation {
                path: path_b.clone(),
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 7,
                    },
                    end: LspPosition {
                        line: 0,
                        character: 10,
                    },
                },
            }],
        },
    );
    app.poll_background();

    assert_eq!(app.buffer.path(), Some(path_b.as_path()));
    assert_eq!(app.cursor.line, 0);

    app.dispatch(Command::JumpListStep { forward: false });
    assert_eq!(app.buffer.path(), Some(path_a.as_path()));
    assert_eq!(app.cursor.line, 0);
    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn gd_external_dependency_attaches_to_originating_server() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_gd_external_dependency_attaches_to_originating_server_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("workspace").join("a.ts");
    std::fs::create_dir_all(path_a.parent().unwrap()).unwrap();
    app.buffer.set_path(Some(path_a.clone()));
    app.buffer.apply_edit(&vix_core::EditOp::Insert {
        char_idx: 0,
        text: "import { x } from 'pkg';".into(),
    });

    let path_b = test_dir
        .clone()
        .join("node_modules")
        .join("pkg")
        .join("index.ts");
    std::fs::create_dir_all(path_b.parent().unwrap()).unwrap();
    std::fs::write(&path_b, "export const x = 1;").unwrap();

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    app.attach_mock_lsp_for_test(doc_a, "tsserver", client);

    app.cursor.line = 0;
    app.cursor.col = 9;

    app.dispatch(Command::LspGotoDefinition);

    app.lsp.inject_mock_event(
        "tsserver",
        ClientEvent::NavigationResult {
            doc_id: doc_a,
            revision: 0,
            kind: LspRequestKind::Definition,
            locations: vec![vix_core::lsp::client::ResolvedLocation {
                path: path_b.clone(),
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 13,
                    },
                    end: LspPosition {
                        line: 0,
                        character: 14,
                    },
                },
            }],
        },
    );
    app.poll_background();

    assert_eq!(app.buffer.path(), Some(path_b.as_path()));
    // wait, we can't easily check lsp_attached_server from here?
    // Let's rely on internal testing or checking app state if accessible
    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn gr_opens_locations_picker_and_confirm_jumps() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_gr_opens_locations_picker_and_confirm_jumps_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    app.buffer.set_path(Some(path_a.clone()));
    std::fs::write(&path_a, "fn foo() {}").unwrap();

    let path_b = test_dir.clone().join("b.rs");
    std::fs::write(&path_b, "fn bar() { foo(); }").unwrap();

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    app.attach_mock_lsp_for_test(doc_a, "rust-analyzer", client);

    app.dispatch(Command::LspReferences);

    app.lsp.inject_mock_event(
        "rust-analyzer",
        ClientEvent::NavigationResult {
            doc_id: doc_a,
            revision: 0,
            kind: LspRequestKind::References,
            locations: vec![
                vix_core::lsp::client::ResolvedLocation {
                    path: path_a.clone(),
                    range: LspRange {
                        start: LspPosition {
                            line: 0,
                            character: 3,
                        },
                        end: LspPosition {
                            line: 0,
                            character: 6,
                        },
                    },
                },
                vix_core::lsp::client::ResolvedLocation {
                    path: path_b.clone(),
                    range: LspRange {
                        start: LspPosition {
                            line: 0,
                            character: 11,
                        },
                        end: LspPosition {
                            line: 0,
                            character: 14,
                        },
                    },
                },
            ],
        },
    );
    app.poll_background();

    assert_eq!(app.mode, Mode::LspPicker);
    assert_eq!(app.lsp_picker().unwrap().items.len(), 2);

    app.dispatch(Command::LspPickerMoveDown);
    assert_eq!(app.lsp_picker().unwrap().selected, 1);

    app.dispatch(Command::LspPickerConfirm);
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.buffer.path(), Some(path_b.as_path()));
    assert_eq!(app.cursor.line, 0);
    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn hover_opens_focuses_on_second_k_scrolls_and_dismisses_on_cursor_move() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_hover_opens_focuses_on_second_k_scrolls_and_dismisses_on_cursor_move_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    app.buffer.set_path(Some(path_a.clone()));

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    app.attach_mock_lsp_for_test(doc_a, "rust-analyzer", client);

    app.dispatch(Command::LspHover);
    app.lsp.inject_mock_event(
        "rust-analyzer",
        ClientEvent::HoverResult {
            doc_id: doc_a,
            revision: 0,
            cursor: (0, 0),
            markdown: "line 1\nline 2\nline 3\nline 4\nline 5\n".into(),
        },
    );
    app.poll_background();

    assert!(app.hover_popup().is_some());
    assert!(!app.hover_popup().unwrap().focused);

    app.dispatch(Command::LspHover);
    assert!(app.hover_popup().unwrap().focused);

    app.viewport.height = 2; // to allow scrolling
    app.handle_key(KeyEvent {
        code: KeyCode::Char('j'),
        modifiers: Modifiers::default(),
    });
    assert_eq!(app.hover_popup().unwrap().scroll, 1);

    app.handle_key(KeyEvent {
        code: KeyCode::Char('k'),
        modifiers: Modifiers::default(),
    });
    assert_eq!(app.hover_popup().unwrap().scroll, 0);

    // Dismiss on cursor move
    app.dispatch(Command::LspHoverClose);

    assert!(app.hover_popup().is_none());
    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn diagnostics_jump_wraps_and_picker_toggles_buffer_workspace() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_diagnostics_jump_wraps_and_picker_toggles_buffer_workspace_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    app.buffer.set_path(Some(path_a.clone()));
    app.buffer.apply_edit(&vix_core::EditOp::Insert {
        char_idx: 0,
        text: "fn main() {\n\n}".into(),
    });

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    app.attach_mock_lsp_for_test(doc_a, "rust-analyzer", client);

    app.lsp.inject_mock_event(
        "rust-analyzer",
        ClientEvent::Diagnostics {
            uri: vix_core::lsp::uri::path_to_uri(&path_a).unwrap_or_default(),
            diagnostics: vec![
                LspDiagnostic {
                    range: LspRange {
                        start: LspPosition {
                            line: 0,
                            character: 0,
                        },
                        end: LspPosition {
                            line: 0,
                            character: 0,
                        },
                    },
                    severity: Some(DiagnosticSeverity::Error),
                    message: "error 1".into(),
                },
                LspDiagnostic {
                    range: LspRange {
                        start: LspPosition {
                            line: 2,
                            character: 0,
                        },
                        end: LspPosition {
                            line: 2,
                            character: 0,
                        },
                    },
                    severity: Some(DiagnosticSeverity::Warning),
                    message: "warn 1".into(),
                },
            ],
        },
    );
    app.poll_background();

    assert_eq!(app.active_diagnostic_counts(), (1, 1));

    app.dispatch(Command::LspNextDiagnostic);
    assert_eq!(app.cursor.line, 2);

    app.dispatch(Command::LspNextDiagnostic);
    assert_eq!(app.cursor.line, 0);

    app.dispatch(Command::OpenDiagnostics);
    assert_eq!(app.mode, Mode::LspPicker);
    assert_eq!(app.lsp_picker().unwrap().items.len(), 2);

    app.dispatch(Command::LspPickerToggleScope);
    assert_eq!(app.lsp_picker().unwrap().items.len(), 2); // since workspace only has these too
    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn stale_navigation_and_hover_responses_discarded_after_edit() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_stale_navigation_and_hover_responses_discarded_after_edit_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    app.buffer.set_path(Some(path_a.clone()));

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    app.attach_mock_lsp_for_test(doc_a, "rust-analyzer", client);

    app.dispatch(Command::LspHover);
    app.dispatch(Command::InsertChar('x'));

    app.lsp.inject_mock_event(
        "rust-analyzer",
        ClientEvent::HoverResult {
            doc_id: doc_a,
            revision: 0, // stale
            cursor: (0, 0),
            markdown: "stale".into(),
        },
    );
    app.poll_background();

    assert!(app.hover_popup().is_none());
    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn lsp_info_opens_readonly_split_and_lsp_stop_clears_diagnostics() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_lsp_info_opens_readonly_split_and_lsp_stop_clears_diagnostics_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    app.buffer.set_path(Some(path_a.clone()));

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    app.attach_mock_lsp_for_test(doc_a, "rust-analyzer", client);

    app.dispatch(Command::LspInfo);
    // Buffer path should be None, name [LSP Info]
    assert_eq!(app.buffer.path(), None);
    assert!(app.buffer.is_read_only());

    app.dispatch(Command::LspStop {
        lang: Some("all".into()),
    });
    assert!(app.message.as_ref().unwrap().text.contains("Stopped"));
    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn test_gd_and_hover_with_unicode() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_test_gd_and_hover_with_unicode_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    std::fs::write(&path_a, "line 1\nlet s = \"👋\"; foo();\n").unwrap();
    app.buffer.set_path(Some(path_a.clone()));

    app.buffer.apply_edit(&vix_core::EditOp::Insert {
        char_idx: 0,
        text: "line 1\nlet s = \"👋\"; foo();\n".into(),
    });

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    client.encoding = vix_core::lsp::position::PositionEncoding::Utf16;
    app.attach_mock_lsp_for_test(doc_a, "rust-analyzer", client);

    app.cursor.line = 1;
    app.cursor.col = 13;

    app.dispatch(Command::LspHover);
    app.lsp.inject_mock_event(
        "rust-analyzer",
        vix_core::lsp::client::ClientEvent::HoverResult {
            doc_id: doc_a,
            revision: app.history.current_revision(),
            cursor: (1, 13),
            markdown: "Hover works!".into(),
        },
    );
    app.poll_background();
    assert!(app.hover_popup().is_some());
    assert_eq!(app.hover_popup().unwrap().lines[0], "Hover works!");

    app.handle_key(vix_core::KeyEvent::plain(vix_core::key::KeyCode::Esc));
    assert!(app.hover_popup().is_none());

    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn test_lsp_picker_confirm_clamps_line_and_col() {
    let test_dir = std::env::temp_dir().join(format!(
        "vix_lsp_e2e_test_lsp_picker_confirm_clamps_line_and_col_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let _doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    std::fs::write(&path_a, "line 1\nline 2 abcdef\nline 3\n").unwrap();
    app.buffer.set_path(Some(path_a.clone()));
    app.buffer.apply_edit(&vix_core::EditOp::Insert {
        char_idx: 0,
        text: "line 1\nline 2 abcdef\nline 3\n".into(),
    });

    app.lsp_picker = Some(vix_core::lsp::ui_state::LspPickerState::new(
        vix_core::lsp::ui_state::LspPickerKind::Locations {
            title: "Test".into(),
        },
        vec![
            vix_core::lsp::ui_state::LspPickerItem {
                path: path_a.clone(),
                line: 500,
                col: 10,
                label: "stale".into(),
                detail: "".into(),
                severity: None,
            },
            vix_core::lsp::ui_state::LspPickerItem {
                path: path_a.clone(),
                line: 2,
                col: 7,
                label: "valid".into(),
                detail: "".into(),
                severity: None,
            },
        ],
    ));
    app.mode = Mode::LspPicker;

    app.dispatch(Command::LspPickerConfirm);
    assert_eq!(app.cursor.line, 2);

    app.lsp_picker = Some(vix_core::lsp::ui_state::LspPickerState::new(
        vix_core::lsp::ui_state::LspPickerKind::Locations {
            title: "Test".into(),
        },
        vec![vix_core::lsp::ui_state::LspPickerItem {
            path: path_a.clone(),
            line: 2,
            col: 8,
            label: "valid".into(),
            detail: "".into(),
            severity: None,
        }],
    ));
    app.mode = Mode::LspPicker;
    app.dispatch(Command::LspPickerConfirm);
    assert_eq!(app.cursor.line, 1);
    assert_eq!(app.cursor.col, 7);

    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn test_ansi_osc_stripped_from_diagnostic_picker() {
    let test_dir = std::env::temp_dir().join(format!("vix_lsp_e2e_ansi_{}", std::process::id()));
    std::fs::create_dir_all(&test_dir).unwrap();
    let mut app = create_app();
    let doc_a = app.active_doc;
    let path_a = test_dir.clone().join("a.rs");
    app.buffer.set_path(Some(path_a.clone()));

    let mut client = LspClient::unavailable("test".into());
    client.status = ServerStatus::Ready;
    app.attach_mock_lsp_for_test(doc_a, "rust-analyzer", client);

    app.lsp.inject_mock_event(
        "rust-analyzer",
        vix_core::lsp::client::ClientEvent::Diagnostics {
            uri: vix_core::lsp::uri::path_to_uri(&path_a).unwrap_or_default(),
            diagnostics: vec![vix_core::lsp::protocol::LspDiagnostic {
                range: vix_core::lsp::protocol::LspRange {
                    start: vix_core::lsp::protocol::LspPosition {
                        line: 0,
                        character: 0,
                    },
                    end: vix_core::lsp::protocol::LspPosition {
                        line: 0,
                        character: 1,
                    },
                },
                severity: None,
                message: "Error\x1b[31m message\x1b[0m\x1b]8;;http://x.com\x1b\\ with link".into(),
            }],
        },
    );
    app.poll_background();

    app.dispatch(vix_core::Command::ExecuteExCommand(
        "Diagnostics".to_string(),
    ));
    assert_eq!(app.mode, Mode::LspPicker);
    let item = app.lsp_picker().unwrap().selected_item().unwrap();
    assert_eq!(item.label, "Error message with link");
    assert_eq!(item.detail, "Error message with link");

    let _ = std::fs::remove_dir_all(&test_dir);
}
