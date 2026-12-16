pub mod clipboard;
pub mod icons;
pub mod input;
pub mod layout;
pub mod render;
pub mod telemetry;
pub mod terminal;
pub mod theme;

pub use clipboard::{encode_base64, format_osc52, write_osc52};
pub use input::{TuiInput, map_crossterm_event, map_crossterm_event_with_kitty};
pub use layout::{
    PaneInnerLayout, PaneLayout, WorkspaceAreas, compute_layout, compute_pane_layout,
    compute_workspace_areas, compute_workspace_areas_full, compute_workspace_areas_with_explorer,
};
pub use render::render;
pub use telemetry::{DEFAULT_HANG_THRESHOLD, FlightRecorder, json_escape};
pub use terminal::{TerminalGuard, sync_viewport};
pub use theme::Theme;

use ratatui::layout::Rect;
use std::time::{Duration, Instant};
use vix_core::{AppState, DispatchOutcome};

const LIVE_TERMINAL_POLL_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InputOutcome {
    quit: bool,
    redraw: bool,
}

fn rect_contains(rect: Rect, col: u16, row: u16) -> bool {
    rect.width > 0
        && rect.height > 0
        && col >= rect.x
        && col < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

fn route_mouse_event(state: &mut AppState, m: vix_core::MouseEvent, terminal_area: Rect) -> bool {
    if state.has_modal_prompt() {
        return false;
    }

    let sidebar_visible = state.sidebar != vix_core::SidebarKind::None || state.explorer.visible;
    let areas = compute_workspace_areas_full(terminal_area, sidebar_visible, state.tabline);

    if let Some(exp_rect) = areas.explorer
        && rect_contains(exp_rect, m.col, m.row)
    {
        return state.handle_sidebar_mouse(m.kind);
    }

    if state.git.active && rect_contains(areas.workspace, m.col, m.row) {
        return state.handle_git_diff_mouse(m.kind);
    }

    let ws_rect = vix_core::LayoutRect {
        x: areas.workspace.x,
        y: areas.workspace.y,
        width: areas.workspace.width,
        height: areas.workspace.height,
    };
    for (pane_id, lr) in state.layout.compute_rects(ws_rect) {
        let inner = Rect::new(
            lr.x.saturating_add(1),
            lr.y.saturating_add(1),
            lr.width.saturating_sub(2),
            lr.height.saturating_sub(2),
        );
        if rect_contains(inner, m.col, m.row) {
            let rel_col = m.col.saturating_sub(inner.x).saturating_add(1);
            let rel_row = m.row.saturating_sub(inner.y).saturating_add(1);
            return state.handle_pane_mouse(pane_id, m.kind, rel_col, rel_row, m.modifiers);
        }
    }

    false
}

fn handle_tui_input(
    state: &mut AppState,
    tui_input: TuiInput,
    terminal_area: Rect,
    recorder: Option<&FlightRecorder>,
) -> InputOutcome {
    match tui_input {
        TuiInput::Key(k) => {
            let op_label = if state.mode == vix_core::Mode::Terminal {
                "TerminalKey".to_string()
            } else {
                format!("{:?}", k)
            };
            let mode_str = format!("{:?}", state.mode);
            let recent = state
                .perf
                .recent_commands()
                .iter()
                .map(|c| c.command.clone())
                .collect::<Vec<_>>();
            if let Some(r) = recorder {
                r.begin_op(&op_label, &mode_str, &recent);
            }
            let t0 = Instant::now();

            let outcome = state.handle_key(k);

            if let Some(r) = recorder {
                r.end_op(
                    &op_label,
                    state.perf.last_command().map(|c| c.command.as_str()),
                    t0.elapsed().as_micros() as u64,
                );
            }

            if let Some(clip) = state.take_pending_clipboard_write() {
                let mut stdout = std::io::stdout();
                let _ = clipboard::write_osc52(&mut stdout, &clip);
            }
            InputOutcome {
                quit: outcome == DispatchOutcome::Quit,
                redraw: true,
            }
        }
        TuiInput::Mouse(m) => {
            // Never log raw mouse coordinates/buttons into FlightRecorder in Mode::Terminal.
            let was_terminal = state.mode == vix_core::Mode::Terminal;
            let op_label = if was_terminal {
                "TerminalMouse"
            } else {
                "Mouse"
            };
            let mode_str = format!("{:?}", state.mode);
            let recent = state
                .perf
                .recent_commands()
                .iter()
                .map(|c| c.command.clone())
                .collect::<Vec<_>>();
            if !was_terminal && let Some(r) = recorder {
                r.begin_op(op_label, &mode_str, &recent);
            }
            let t0 = Instant::now();

            let dirty = route_mouse_event(state, m, terminal_area);

            if !was_terminal && let Some(r) = recorder {
                r.end_op(
                    op_label,
                    state.perf.last_command().map(|c| c.command.as_str()),
                    t0.elapsed().as_micros() as u64,
                );
            }

            InputOutcome {
                quit: false,
                redraw: dirty,
            }
        }
        TuiInput::Paste(text) => {
            let op_label = "PasteText(...)".to_string();
            let mode_str = format!("{:?}", state.mode);
            let recent = state
                .perf
                .recent_commands()
                .iter()
                .map(|c| c.command.clone())
                .collect::<Vec<_>>();
            if let Some(r) = recorder {
                r.begin_op(&op_label, &mode_str, &recent);
            }
            let t0 = Instant::now();

            let outcome = state.dispatch(vix_core::Command::PasteText(text));

            if let Some(r) = recorder {
                r.end_op(
                    &op_label,
                    state.perf.last_command().map(|c| c.command.as_str()),
                    t0.elapsed().as_micros() as u64,
                );
            }

            InputOutcome {
                quit: outcome == DispatchOutcome::Quit,
                redraw: true,
            }
        }
        TuiInput::Resize { .. } => InputOutcome {
            quit: false,
            redraw: true,
        },
    }
}

pub fn run(state: AppState) -> std::io::Result<()> {
    run_with_log(state, None)
}

pub fn run_with_log(
    mut state: AppState,
    log_path: Option<&std::path::Path>,
) -> std::io::Result<()> {
    let mut guard = TerminalGuard::new()?;

    let recorder = if let Some(path) = log_path {
        let r = FlightRecorder::open(path, DEFAULT_HANG_THRESHOLD)?;
        r.log_session_start(
            env!("CARGO_PKG_VERSION"),
            state.doc_count(),
            state.pane_count(),
        );
        Some(r)
    } else {
        None
    };

    let mut needs_redraw = true;

    loop {
        if needs_redraw {
            let sz = guard.terminal_mut().size()?;
            sync_viewport(&mut state, Rect::new(0, 0, sz.width, sz.height));

            let t0 = Instant::now();
            state.ensure_syntax_ready();
            let theme = Theme::by_name(&state.theme_name).unwrap_or_default();
            guard.draw_sync_with_style(terminal::cursor_style_for_state(&state), |frame| {
                render(frame, &state, &theme)
            })?;
            let render_us = t0.elapsed().as_micros() as u64;
            state.record_render_us(render_us);
            if let Some(r) = &recorder {
                r.log_render(&format!("{:?}", state.mode), state.pane_count(), render_us);
            }
            needs_redraw = false;
        }

        if !state.needs_background_poll() {
            let event = crossterm::event::read()?;
            if let Some(tui_input) = map_crossterm_event_with_kitty(event, guard.kitty_enabled()) {
                let sz = guard.terminal_mut().size()?;
                let outcome = handle_tui_input(
                    &mut state,
                    tui_input,
                    Rect::new(0, 0, sz.width, sz.height),
                    recorder.as_ref(),
                );
                if outcome.quit {
                    break;
                }
                if outcome.redraw {
                    needs_redraw = true;
                }
            }
        } else {
            if crossterm::event::poll(LIVE_TERMINAL_POLL_INTERVAL)? {
                let event = crossterm::event::read()?;
                if let Some(tui_input) =
                    map_crossterm_event_with_kitty(event, guard.kitty_enabled())
                {
                    let sz = guard.terminal_mut().size()?;
                    let outcome = handle_tui_input(
                        &mut state,
                        tui_input,
                        Rect::new(0, 0, sz.width, sz.height),
                        recorder.as_ref(),
                    );
                    if outcome.quit {
                        break;
                    }
                    if outcome.redraw {
                        needs_redraw = true;
                    }
                }
            }
            if state.poll_background() {
                needs_redraw = true;
            }
        }
    }

    if let Some(r) = &recorder {
        r.log_session_end(&state.perf.stats());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vix_core::{Buffer, BufferKind, Config, KeyCode, KeyEvent, Mode, TerminalSession};

    #[test]
    fn flight_recorder_redacts_terminal_keys_and_paste_payloads() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let log_path = std::env::temp_dir().join(format!("vix_flight_redact_{ts}.jsonl"));

        let mut state = AppState::new(Buffer::empty(), &Config::default());
        let session = TerminalSession::new_headless(40, 10, "/bin/sh", BufferKind::Terminal);
        state.attach_terminal_session(session, None);
        assert_eq!(state.mode, Mode::Terminal);

        {
            let recorder = FlightRecorder::open(&log_path, DEFAULT_HANG_THRESHOLD).unwrap();
            let area = Rect::new(0, 0, 80, 24);
            handle_tui_input(
                &mut state,
                TuiInput::Key(KeyEvent::plain(KeyCode::Char('Q'))),
                area,
                Some(&recorder),
            );
            handle_tui_input(
                &mut state,
                TuiInput::Paste("TOP_SECRET_TOKEN_999".to_string()),
                area,
                Some(&recorder),
            );
            handle_tui_input(
                &mut state,
                TuiInput::Mouse(vix_core::MouseEvent {
                    kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                    col: 17,
                    row: 11,
                    modifiers: vix_core::Modifiers::NONE,
                }),
                area,
                Some(&recorder),
            );
            recorder.log_session_end(&state.perf.stats());
        }

        let content = std::fs::read_to_string(&log_path).unwrap();
        let _ = std::fs::remove_file(&log_path);

        assert!(
            content.contains("\"input\":\"TerminalKey\""),
            "expected redacted TerminalKey input in flight log: {content}"
        );
        assert!(
            content.contains("\"cmd\":\"SendTerminalKey\""),
            "expected redacted SendTerminalKey cmd in flight log: {content}"
        );
        assert!(
            content.contains("\"cmd\":\"PasteText(20B)\""),
            "expected redacted PasteText(20B) cmd in flight log: {content}"
        );
        assert!(
            !content.contains("Char('Q')")
                && !content.contains("TOP_SECRET_TOKEN_999")
                && !content.contains("col: 17")
                && !content.contains("MouseButton::Left"),
            "secret terminal input or mouse coords leaked into flight log: {content}"
        );
    }

    #[test]
    fn mouse_hit_testing_routes_to_panes_with_1based_inner_coords_and_skips_redraw_on_noop() {
        let mut state = AppState::new(
            Buffer::from_text("a\nb\nc\nd\ne\nf", None),
            &Config::default(),
        );
        let mut session = TerminalSession::new_headless(78, 20, "pi", BufferKind::Agent);
        session.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        state.attach_terminal_session(session, None);

        let area = Rect::new(0, 0, 80, 24);
        sync_viewport(&mut state, area);

        // Status bar row (row 22) is outside pane inner rect -> no redraw!
        let status_hit = handle_tui_input(
            &mut state,
            TuiInput::Mouse(vix_core::MouseEvent {
                kind: vix_core::MouseKind::ScrollUp,
                col: 10,
                row: 22,
                modifiers: vix_core::Modifiers::NONE,
            }),
            area,
            None,
        );
        assert!(!status_hit.quit);
        assert!(!status_hit.redraw);

        // Pane inner starts at (1, 1); screen (col=10, row=5) -> 1-based inner (10, 5)
        let pane_hit = handle_tui_input(
            &mut state,
            TuiInput::Mouse(vix_core::MouseEvent {
                kind: vix_core::MouseKind::ScrollUp,
                col: 10,
                row: 5,
                modifiers: vix_core::Modifiers::NONE,
            }),
            area,
            None,
        );
        assert!(!pane_hit.quit);
        assert!(pane_hit.redraw);
        assert_eq!(
            state.terminal.as_ref().unwrap().drain_captured_pty_writes(),
            vec![b"\x1b[<64;10;5M".to_vec()]
        );

        // Open Agents sidebar + New Agent modal prompt -> mouse clicks must NOT leak to underlying pane
        state.dispatch(vix_core::Command::ToggleAgentsPanel);
        state.dispatch(vix_core::Command::AgentsPromptNewAgent);
        assert!(state.has_modal_prompt());
        let modal_click = handle_tui_input(
            &mut state,
            TuiInput::Mouse(vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 50,
                row: 10,
                modifiers: vix_core::Modifiers::NONE,
            }),
            area,
            None,
        );
        assert!(!modal_click.redraw);
        assert_eq!(state.mode, vix_core::Mode::AgentsSidebar);
        assert!(state.agents_panel.prompt.is_some());
    }

    #[test]
    fn background_poll_drives_global_search_without_live_terminals_and_returns_idle() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vix_tui_bg_poll_{ts}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("sample.rs"),
            "fn alpha() {}\nfn beta_needle() {}\nfn gamma() {}\n",
        )
        .unwrap();

        let mut state = AppState::new(Buffer::empty(), &Config::default());
        assert!(!state.has_live_terminals());
        assert!(!state.needs_background_poll());

        // Open modal with empty query -> idle (0% CPU blocking read)
        state.open_global_search_in(dir.clone(), None);
        assert_eq!(state.mode, Mode::GlobalSearch);
        assert!(!state.needs_background_poll());

        // Type query via handle_tui_input -> schedules debounce -> needs_background_poll() == true
        let area = Rect::new(0, 0, 100, 30);
        for ch in "beta_needle".chars() {
            let outcome = handle_tui_input(
                &mut state,
                TuiInput::Key(KeyEvent::plain(KeyCode::Char(ch))),
                area,
                None,
            );
            assert!(outcome.redraw);
            assert!(!outcome.quit);
        }
        assert!(!state.has_live_terminals());
        assert!(
            state.needs_background_poll(),
            "debouncing global search must trigger background polling even with zero live terminals"
        );

        // Poll at 16ms intervals (same cadence as the event loop) until search completes & returns idle.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_dirty = false;
        while state.needs_background_poll() && Instant::now() < deadline {
            std::thread::sleep(LIVE_TERMINAL_POLL_INTERVAL);
            if state.poll_background() {
                saw_dirty = true;
            }
        }
        let _ = std::fs::remove_dir_all(&dir);

        assert!(saw_dirty, "expected poll_background() to report redraw");
        assert!(
            !state.needs_background_poll(),
            "event loop must return to blocking idle read once search completes"
        );
        let gs = state.global_search().expect("global search still open");
        assert_eq!(gs.hits.len(), 1);
        assert!(gs.hits[0].line_text.contains("beta_needle"));
        assert!(
            gs.preview.is_some(),
            "poll_background() should refresh cached preview"
        );
    }
}
