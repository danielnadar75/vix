pub mod clipboard;
pub mod icons;
pub mod input;
pub mod layout;
pub mod render;
pub mod telemetry;
pub mod terminal;
pub mod theme;

pub use clipboard::{encode_base64, format_osc52, write_osc52};
pub use input::{TuiInput, map_crossterm_event};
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

fn handle_tui_input(
    state: &mut AppState,
    tui_input: TuiInput,
    recorder: Option<&FlightRecorder>,
) -> bool {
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
            outcome == DispatchOutcome::Quit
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

            outcome == DispatchOutcome::Quit
        }
        TuiInput::Resize { .. } => false,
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
            guard.draw_sync(state.mode, |frame| render(frame, &state, &theme))?;
            let render_us = t0.elapsed().as_micros() as u64;
            state.record_render_us(render_us);
            if let Some(r) = &recorder {
                r.log_render(&format!("{:?}", state.mode), state.pane_count(), render_us);
            }
            needs_redraw = false;
        }

        if !state.has_live_terminals() {
            let event = crossterm::event::read()?;
            if let Some(tui_input) = map_crossterm_event(event) {
                if handle_tui_input(&mut state, tui_input, recorder.as_ref()) {
                    break;
                }
                needs_redraw = true;
            }
        } else {
            if crossterm::event::poll(LIVE_TERMINAL_POLL_INTERVAL)? {
                let event = crossterm::event::read()?;
                if let Some(tui_input) = map_crossterm_event(event) {
                    if handle_tui_input(&mut state, tui_input, recorder.as_ref()) {
                        break;
                    }
                    needs_redraw = true;
                }
            }
            if state.poll_terminals() {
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
            handle_tui_input(
                &mut state,
                TuiInput::Key(KeyEvent::plain(KeyCode::Char('Q'))),
                Some(&recorder),
            );
            handle_tui_input(
                &mut state,
                TuiInput::Paste("TOP_SECRET_TOKEN_999".to_string()),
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
            !content.contains("Char('Q')") && !content.contains("TOP_SECRET_TOKEN_999"),
            "secret terminal input leaked into flight log: {content}"
        );
    }
}
