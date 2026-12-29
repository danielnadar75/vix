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
    PaneInnerLayout, PaneLayout, SidebarLayout, WorkspaceAreas, compute_layout,
    compute_pane_layout, compute_pane_layout_with_header, compute_sidebar_layout,
    compute_workspace_areas, compute_workspace_areas_full, compute_workspace_areas_with_explorer,
    should_show_pane_header, sidebar_tab_at_col,
};
pub use render::{render, render_hub};
pub use telemetry::{DEFAULT_HANG_THRESHOLD, FlightRecorder, json_escape};
pub use terminal::{TerminalGuard, sync_viewport};
pub use theme::Theme;

use ratatui::layout::Rect;
use std::time::{Duration, Instant};
use vix_core::{AppState, DispatchOutcome, WorkspaceHub};

const LIVE_TERMINAL_POLL_INTERVAL: Duration = Duration::from_millis(16);
const EXPLORER_IDLE_POLL_INTERVAL: Duration = Duration::from_millis(500);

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

fn exit_transient_mode_for_focus(state: &mut AppState) {
    match state.mode {
        vix_core::Mode::Insert => {
            let _ = state.dispatch(vix_core::Command::ExitInsertMode);
        }
        vix_core::Mode::Terminal => {
            let _ = state.dispatch(vix_core::Command::ExitTerminalMode);
        }
        vix_core::Mode::Visual | vix_core::Mode::VisualLine | vix_core::Mode::VisualBlock => {
            let _ = state.dispatch(vix_core::Command::ExitVisual);
        }
        vix_core::Mode::Command => {
            let _ = state.dispatch(vix_core::Command::CancelCommandMode);
        }
        vix_core::Mode::Search => {
            let _ = state.dispatch(vix_core::Command::CancelSearch);
        }
        _ => {}
    }
}

fn handle_sidebar_tab_click(state: &mut AppState, target: vix_core::SidebarKind) -> bool {
    match target {
        vix_core::SidebarKind::Files => {
            let files_active = state.sidebar == vix_core::SidebarKind::Files
                || (state.sidebar == vix_core::SidebarKind::None && state.explorer.visible);
            if files_active {
                if state.mode == vix_core::Mode::Explorer {
                    return false;
                }
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::FocusExplorer);
                true
            } else {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::ToggleExplorer);
                true
            }
        }
        vix_core::SidebarKind::Git => {
            if state.sidebar == vix_core::SidebarKind::Git {
                if state.mode == vix_core::Mode::GitSidebar {
                    return false;
                }
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::FocusGitSidebar);
                true
            } else {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::ToggleGit);
                true
            }
        }
        vix_core::SidebarKind::Agents => {
            if state.sidebar == vix_core::SidebarKind::Agents {
                if state.mode == vix_core::Mode::AgentsSidebar {
                    return false;
                }
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::ToggleAgentsPanel);
                let _ = state.dispatch(vix_core::Command::ToggleAgentsPanel);
                true
            } else {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::ToggleAgentsPanel);
                true
            }
        }
        vix_core::SidebarKind::Workspaces => {
            if state.sidebar == vix_core::SidebarKind::Workspaces {
                if state.mode == vix_core::Mode::WorkspacesSidebar {
                    return false;
                }
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::ToggleWorkspacesSidebar);
                true
            } else {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::ToggleWorkspacesSidebar);
                true
            }
        }
        vix_core::SidebarKind::None => false,
    }
}

pub(crate) fn resolve_theme(state: &AppState) -> Theme {
    Theme::by_name(&state.theme_name)
        .unwrap_or_default()
        .with_transparency(state.transparent_bg)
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
        let sl = compute_sidebar_layout(exp_rect, state.transparent_bg);
        if matches!(
            m.kind,
            vix_core::MouseKind::Down(vix_core::MouseButton::Left)
        ) && let Some(tabs_row) = sl.tabs_row
            && rect_contains(tabs_row, m.col, m.row)
        {
            if let Some(target) = sidebar_tab_at_col(tabs_row, m.col) {
                return handle_sidebar_tab_click(state, target);
            }
            return false;
        }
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
    let pane_rects = state.effective_pane_rects(ws_rect);
    let show_header = should_show_pane_header(state, pane_rects.len());
    for (pane_id, lr) in pane_rects {
        let line_count = state
            .pane_view(pane_id)
            .map(|v| v.buffer.line_count())
            .unwrap_or(1);
        let inner = compute_pane_layout_with_header(
            Rect::new(lr.x, lr.y, lr.width, lr.height),
            line_count,
            show_header,
        );
        if let Some(header) = inner.header
            && rect_contains(header, m.col, m.row)
        {
            if !matches!(
                m.kind,
                vix_core::MouseKind::Down(vix_core::MouseButton::Left)
            ) {
                return false;
            }
            let in_sidebar_mode = matches!(
                state.mode,
                vix_core::Mode::Explorer
                    | vix_core::Mode::GitSidebar
                    | vix_core::Mode::AgentsSidebar
                    | vix_core::Mode::WorkspacesSidebar
            );
            if pane_id == state.active_pane && !in_sidebar_mode {
                return false;
            }
            if pane_id != state.active_pane {
                state.focus_pane(pane_id);
            }
            if state
                .terminal
                .as_ref()
                .is_some_and(|t| t.meta.exited.is_none())
            {
                let _ = state.dispatch(vix_core::Command::EnterTerminalMode);
            } else if in_sidebar_mode || state.mode == vix_core::Mode::Terminal {
                exit_transient_mode_for_focus(state);
                let _ = state.dispatch(vix_core::Command::FocusEditor);
            }
            return true;
        }
        if rect_contains(inner.content, m.col, m.row) {
            let rel_col = m.col.saturating_sub(inner.content.x).saturating_add(1);
            let rel_row = m.row.saturating_sub(inner.content.y).saturating_add(1);
            return state.handle_pane_mouse(pane_id, m.kind, rel_col, rel_row, m.modifiers);
        }
    }

    false
}

fn handle_hub_tui_input(
    hub: &mut WorkspaceHub,
    tui_input: TuiInput,
    terminal_area: Rect,
    recorder: Option<&FlightRecorder>,
) -> InputOutcome {
    match tui_input {
        TuiInput::Key(k) => {
            let (op_label, mode_str, recent) = {
                let state = hub.active();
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
                (op_label, mode_str, recent)
            };
            if let Some(r) = recorder {
                r.begin_op(&op_label, &mode_str, &recent);
            }
            let t0 = Instant::now();

            let outcome = hub.handle_key(k);

            if let Some(r) = recorder {
                r.end_op(
                    &op_label,
                    hub.active().perf.last_command().map(|c| c.command.as_str()),
                    t0.elapsed().as_micros() as u64,
                );
            }

            if let Some(clip) = hub.active_mut().take_pending_clipboard_write() {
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
            let was_terminal = hub.active().mode == vix_core::Mode::Terminal;
            let op_label = if was_terminal {
                "TerminalMouse"
            } else {
                "Mouse"
            };
            let mode_str = format!("{:?}", hub.active().mode);
            let recent = hub
                .active()
                .perf
                .recent_commands()
                .iter()
                .map(|c| c.command.clone())
                .collect::<Vec<_>>();
            if !was_terminal && let Some(r) = recorder {
                r.begin_op(op_label, &mode_str, &recent);
            }
            let t0 = Instant::now();

            let dirty = route_mouse_event(hub.active_mut(), m, terminal_area);
            hub.flush_pending_workspace_action();

            if !was_terminal && let Some(r) = recorder {
                r.end_op(
                    op_label,
                    hub.active().perf.last_command().map(|c| c.command.as_str()),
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
            let mode_str = format!("{:?}", hub.active().mode);
            let recent = hub
                .active()
                .perf
                .recent_commands()
                .iter()
                .map(|c| c.command.clone())
                .collect::<Vec<_>>();
            if let Some(r) = recorder {
                r.begin_op(&op_label, &mode_str, &recent);
            }
            let t0 = Instant::now();

            let outcome = hub.dispatch(vix_core::Command::PasteText(text));

            if let Some(r) = recorder {
                r.end_op(
                    &op_label,
                    hub.active().perf.last_command().map(|c| c.command.as_str()),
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

pub fn run_with_log(state: AppState, log_path: Option<&std::path::Path>) -> std::io::Result<()> {
    run_hub_with_log(WorkspaceHub::from_single(state), log_path)
}

pub fn run_hub(hub: WorkspaceHub) -> std::io::Result<()> {
    run_hub_with_log(hub, None)
}

pub fn run_hub_with_log(
    mut hub: WorkspaceHub,
    log_path: Option<&std::path::Path>,
) -> std::io::Result<()> {
    let mut guard = TerminalGuard::new()?;

    let recorder = if let Some(path) = log_path {
        let r = FlightRecorder::open(path, DEFAULT_HANG_THRESHOLD)?;
        r.log_session_start(
            env!("CARGO_PKG_VERSION"),
            hub.active().doc_count(),
            hub.active().pane_count(),
        );
        Some(r)
    } else {
        None
    };

    let mut needs_redraw = true;

    loop {
        if needs_redraw {
            let sz = guard.terminal_mut().size()?;
            sync_viewport(hub.active_mut(), Rect::new(0, 0, sz.width, sz.height));

            let t0 = Instant::now();
            hub.active_mut().ensure_syntax_ready();
            let theme = resolve_theme(hub.active());
            guard
                .draw_sync_with_style(terminal::cursor_style_for_state(hub.active()), |frame| {
                    render_hub(frame, &hub, &theme)
                })?;
            let render_us = t0.elapsed().as_micros() as u64;
            hub.active_mut().record_render_us(render_us);
            if let Some(r) = &recorder {
                r.log_render(
                    &format!("{:?}", hub.active().mode),
                    hub.active().pane_count(),
                    render_us,
                );
            }
            needs_redraw = false;
        }

        let explorer_idle_poll = !hub.needs_background_poll()
            && hub.active().explorer.visible
            && hub.active().explorer.prompt.is_none();

        if !hub.needs_background_poll() && !explorer_idle_poll {
            let event = crossterm::event::read()?;
            if let Some(tui_input) = map_crossterm_event_with_kitty(event, guard.kitty_enabled()) {
                let sz = guard.terminal_mut().size()?;
                let outcome = handle_hub_tui_input(
                    &mut hub,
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
            let poll_interval = if explorer_idle_poll {
                let wait = hub
                    .active()
                    .explorer
                    .time_until_next_fs_poll(EXPLORER_IDLE_POLL_INTERVAL);
                if wait.is_zero() {
                    if hub.active_mut().explorer.poll_fs_changes_now() {
                        needs_redraw = true;
                    }
                    continue;
                }
                wait
            } else {
                LIVE_TERMINAL_POLL_INTERVAL
            };
            if crossterm::event::poll(poll_interval)? {
                let event = crossterm::event::read()?;
                if let Some(tui_input) =
                    map_crossterm_event_with_kitty(event, guard.kitty_enabled())
                {
                    let sz = guard.terminal_mut().size()?;
                    let outcome = handle_hub_tui_input(
                        &mut hub,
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
            if explorer_idle_poll {
                if hub
                    .active_mut()
                    .explorer
                    .poll_fs_changes(EXPLORER_IDLE_POLL_INTERVAL)
                {
                    needs_redraw = true;
                }
            } else if hub.poll_background() {
                needs_redraw = true;
            }
        }
    }

    if let Some(r) = &recorder {
        r.log_session_end(&hub.active().perf.stats());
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
        let mut hub = WorkspaceHub::from_single(state);

        {
            let recorder = FlightRecorder::open(&log_path, DEFAULT_HANG_THRESHOLD).unwrap();
            let area = Rect::new(0, 0, 80, 24);
            handle_hub_tui_input(
                &mut hub,
                TuiInput::Key(KeyEvent::plain(KeyCode::Char('Q'))),
                area,
                Some(&recorder),
            );
            handle_hub_tui_input(
                &mut hub,
                TuiInput::Paste("TOP_SECRET_TOKEN_999".to_string()),
                area,
                Some(&recorder),
            );
            handle_hub_tui_input(
                &mut hub,
                TuiInput::Mouse(vix_core::MouseEvent {
                    kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                    col: 17,
                    row: 11,
                    modifiers: vix_core::Modifiers::NONE,
                }),
                area,
                Some(&recorder),
            );
            recorder.log_session_end(&hub.active().perf.stats());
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
        let mut session = TerminalSession::new_headless(80, 21, "pi", BufferKind::Agent);
        session.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        state.attach_terminal_session(session, None);

        let area = Rect::new(0, 0, 80, 24);
        sync_viewport(&mut state, area);
        let mut hub = WorkspaceHub::from_single(state);

        // Status bar row (row 22) is outside pane inner rect -> no redraw!
        let status_hit = handle_hub_tui_input(
            &mut hub,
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

        // Borderless single pane content starts at (0, 1); screen (col=10, row=5) -> 1-based inner (11, 5)
        let pane_hit = handle_hub_tui_input(
            &mut hub,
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
            hub.active()
                .terminal
                .as_ref()
                .unwrap()
                .drain_captured_pty_writes(),
            vec![b"\x1b[<64;11;5M".to_vec()]
        );

        // Open Agents sidebar + New Agent modal prompt -> mouse clicks must NOT leak to underlying pane
        hub.dispatch(vix_core::Command::ToggleAgentsPanel);
        hub.dispatch(vix_core::Command::AgentsPromptNewAgent);
        assert!(hub.active().has_modal_prompt());
        let modal_click = handle_hub_tui_input(
            &mut hub,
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
        assert_eq!(hub.active().mode, vix_core::Mode::AgentsSidebar);
        assert!(hub.active().agents_panel.prompt.is_some());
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

        // Type query via handle_hub_tui_input -> schedules debounce -> needs_background_poll() == true
        let mut hub = WorkspaceHub::from_single(state);
        let area = Rect::new(0, 0, 100, 30);
        for ch in "beta_needle".chars() {
            let outcome = handle_hub_tui_input(
                &mut hub,
                TuiInput::Key(KeyEvent::plain(KeyCode::Char(ch))),
                area,
                None,
            );
            assert!(outcome.redraw);
            assert!(!outcome.quit);
        }
        assert!(!hub.active().has_live_terminals());
        assert!(
            hub.needs_background_poll(),
            "debouncing global search must trigger background polling even with zero live terminals"
        );

        // Poll at 16ms intervals (same cadence as the event loop) until search completes & returns idle.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_dirty = false;
        while hub.needs_background_poll() && Instant::now() < deadline {
            std::thread::sleep(LIVE_TERMINAL_POLL_INTERVAL);
            if hub.poll_background() {
                saw_dirty = true;
            }
        }
        let _ = std::fs::remove_dir_all(&dir);

        assert!(saw_dirty, "expected poll_background() to report redraw");
        assert!(
            !hub.needs_background_poll(),
            "event loop must return to blocking idle read once search completes"
        );
        let gs = hub
            .active()
            .global_search()
            .expect("global search still open");
        assert_eq!(gs.hits.len(), 1);
        assert!(gs.hits[0].line_text.contains("beta_needle"));
        assert!(
            gs.preview.is_some(),
            "poll_background() should refresh cached preview"
        );
    }

    #[test]
    fn route_mouse_event_split_header_focuses_pane_and_content_maps_1based() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let repo_dir = std::env::temp_dir().join(format!("vix_tui_mouse_split_tabs_{ts}"));
        std::fs::create_dir_all(&repo_dir).unwrap();
        let init_status = std::process::Command::new("git")
            .arg("init")
            .current_dir(&repo_dir)
            .output()
            .unwrap();
        assert!(init_status.status.success());

        let mut state = AppState::new(
            Buffer::from_text("hello\nworld\n", Some(repo_dir.join("main.rs"))),
            &Config::default(),
        );
        assert!(state.tabline);

        let mut s1 = TerminalSession::new_headless(80, 21, "agent-1", BufferKind::Agent);
        s1.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        state.attach_terminal_session(s1, None);

        let area = Rect::new(0, 0, 80, 24);
        sync_viewport(&mut state, area);

        // Single borderless pane: content starts at (0, 1) -> maps to 1-based (1, 1)
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 0,
                row: 1,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(
            state.terminal.as_ref().unwrap().drain_captured_pty_writes(),
            vec![b"\x1b[<0;1;1M".to_vec()]
        );

        // Split vertically: left (0..40), divider (40), right (41..80), active is right (ids[1])
        let mut s2 = TerminalSession::new_headless(39, 20, "agent-2", BufferKind::Agent);
        s2.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        state.attach_terminal_session(s2, Some(vix_core::SplitAxis::Vertical));
        sync_viewport(&mut state, area);

        let ids = state.layout.pane_ids();
        assert_eq!(ids.len(), 2);
        assert_eq!(state.active_pane, ids[1]);

        let ws_rect = vix_core::LayoutRect {
            x: 0,
            y: 1,
            width: 80,
            height: 21,
        };
        let rects = state.layout.compute_rects(ws_rect);
        let left_inner = compute_pane_layout_with_header(
            Rect::new(
                rects[0].1.x,
                rects[0].1.y,
                rects[0].1.width,
                rects[0].1.height,
            ),
            1,
            true,
        );
        let right_inner = compute_pane_layout_with_header(
            Rect::new(
                rects[1].1.x,
                rects[1].1.y,
                rects[1].1.width,
                rects[1].1.height,
            ),
            1,
            true,
        );
        let left_hdr = left_inner.header.unwrap();

        // Clicking header row of inactive left split focuses left pane WITHOUT forwarding click into PTY
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: left_hdr.x + 2,
                row: left_hdr.y,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(state.active_pane, ids[0]);
        assert_eq!(state.mode, Mode::Terminal);
        assert!(
            state
                .terminal
                .as_ref()
                .unwrap()
                .drain_captured_pty_writes()
                .is_empty(),
            "clicking split header must not forward mouse event into PTY"
        );

        // Clicking (left_inner.content.x, left_inner.content.y) maps to 1-based (1, 1)
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: left_inner.content.x,
                row: left_inner.content.y,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(
            state.terminal.as_ref().unwrap().drain_captured_pty_writes(),
            vec![b"\x1b[<0;1;1M".to_vec()]
        );

        // Clicking (right_inner.content.x, right_inner.content.y) focuses right split AND maps to (1, 1)
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: right_inner.content.x,
                row: right_inner.content.y,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(state.active_pane, ids[1]);
        assert_eq!(
            state.terminal.as_ref().unwrap().drain_captured_pty_writes(),
            vec![b"\x1b[<0;1;1M".to_vec()]
        );

        // Open sidebar (Files) and click tabs_row segments: Files -> Git -> Inbox -> Ws -> Files
        // Columns for "  ws   files   git   inbox": 0..6 Ws, 6..14 Files, 14..20 Git, 20.. Agents
        state.open_explorer_at(repo_dir.clone());
        sync_viewport(&mut state, area);
        assert_eq!(state.sidebar, vix_core::SidebarKind::Files);

        // Click "git" segment (col 16, row 1)
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 16,
                row: 1,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(state.sidebar, vix_core::SidebarKind::Git);

        // Click "inbox" segment (col 22, row 1)
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 22,
                row: 1,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(state.sidebar, vix_core::SidebarKind::Agents);
        assert_eq!(state.mode, Mode::AgentsSidebar);

        // Click "ws" segment (col 2, row 1)
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 2,
                row: 1,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(state.sidebar, vix_core::SidebarKind::Workspaces);
        assert_eq!(state.mode, Mode::WorkspacesSidebar);

        // Click "files" segment (col 8, row 1)
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 8,
                row: 1,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(state.sidebar, vix_core::SidebarKind::Files);
        assert_eq!(state.mode, Mode::Explorer);

        // Unfocus sidebar to Normal mode, then click active "files" tab -> focuses Explorer instead of closing
        state.dispatch(vix_core::Command::FocusEditor);
        assert_eq!(state.mode, Mode::Normal);
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 8,
                row: 1,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(state.sidebar, vix_core::SidebarKind::Files);
        assert_eq!(state.mode, Mode::Explorer);

        // Verify resolve_theme applies transparent_bg
        state.theme_name = "opencode".to_string();
        state.transparent_bg = false;
        assert_ne!(resolve_theme(&state).bg_base, ratatui::style::Color::Reset);
        state.transparent_bg = true;
        assert_eq!(resolve_theme(&state).bg_base, ratatui::style::Color::Reset);

        let _ = std::fs::remove_dir_all(&repo_dir);
    }

    #[test]
    fn route_mouse_event_zoomed_pane_uses_effective_pane_rects_and_zoomed_header() {
        let mut state = AppState::new(
            Buffer::from_text("hello\nworld\n", None),
            &Config::default(),
        );
        let mut s1 = TerminalSession::new_headless(80, 21, "agent-1", BufferKind::Agent);
        s1.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        state.attach_terminal_session(s1, None);

        let mut s2 = TerminalSession::new_headless(39, 20, "agent-2", BufferKind::Agent);
        s2.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        state.attach_terminal_session(s2, Some(vix_core::SplitAxis::Vertical));
        let ids = state.layout.pane_ids();
        state.focus_pane(ids[0]);
        state.dispatch(vix_core::Command::EnterTerminalMode);
        state.dispatch(vix_core::Command::ToggleZoomPane);
        assert!(state.is_active_pane_zoomed());

        let area = Rect::new(0, 0, 80, 24);
        sync_viewport(&mut state, area);

        // Row 1 (workspace.y == 1) is the 1-row zoomed split header across all 80 cols -> must NOT forward into PTY.
        assert!(!route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 60,
                row: 1,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert!(
            state
                .terminal
                .as_ref()
                .unwrap()
                .drain_captured_pty_writes()
                .is_empty()
        );

        // Row 2, col 60 (on the right half where ids[1] used to sit) routes to zoomed ids[0] at 1-based (61, 1).
        assert!(route_mouse_event(
            &mut state,
            vix_core::MouseEvent {
                kind: vix_core::MouseKind::Down(vix_core::MouseButton::Left),
                col: 60,
                row: 2,
                modifiers: vix_core::Modifiers::NONE,
            },
            area,
        ));
        assert_eq!(state.active_pane, ids[0]);
        assert_eq!(
            state.terminal.as_ref().unwrap().drain_captured_pty_writes(),
            vec![b"\x1b[<0;61;1M".to_vec()]
        );
    }
}
