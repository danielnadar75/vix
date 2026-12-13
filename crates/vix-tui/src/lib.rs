pub mod clipboard;
pub mod input;
pub mod layout;
pub mod render;
pub mod terminal;
pub mod theme;

pub use clipboard::{encode_base64, format_osc52, write_osc52};
pub use input::{TuiInput, map_crossterm_event};
pub use layout::{
    PaneInnerLayout, PaneLayout, WorkspaceAreas, compute_layout, compute_pane_layout,
    compute_workspace_areas,
};
pub use render::render;
pub use terminal::{TerminalGuard, sync_viewport};
pub use theme::Theme;

pub fn run(mut state: vix_core::AppState) -> std::io::Result<()> {
    use ratatui::layout::Rect;
    use vix_core::DispatchOutcome;

    let mut guard = TerminalGuard::new()?;
    let theme = Theme::default();

    loop {
        let sz = guard.terminal_mut().size()?;
        sync_viewport(&mut state, Rect::new(0, 0, sz.width, sz.height));

        guard.draw_sync(state.mode, |frame| render(frame, &state, &theme))?;

        let event = crossterm::event::read()?;
        if let Some(tui_input) = map_crossterm_event(event) {
            match tui_input {
                TuiInput::Key(k) => {
                    let outcome = state.handle_key(k);
                    if let Some(clip) = state.take_pending_clipboard_write() {
                        let mut stdout = std::io::stdout();
                        // We intentionally ignore clipboard IO errors so a failed clipboard write doesn't crash the TUI loop.
                        let _ = clipboard::write_osc52(&mut stdout, &clip);
                    }
                    if outcome == DispatchOutcome::Quit {
                        break;
                    }
                }
                TuiInput::Paste(text) => {
                    let outcome = state.dispatch(vix_core::Command::PasteText(text));
                    if outcome == DispatchOutcome::Quit {
                        break;
                    }
                }
                TuiInput::Resize { .. } => {
                    // loop immediately so step 1 syncs the new size and redraws.
                    continue;
                }
            }
        }
    }

    Ok(())
}
