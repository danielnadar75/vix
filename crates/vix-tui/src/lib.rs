pub mod theme;
pub mod layout;
pub mod input;
pub mod render;
pub mod terminal;

pub use theme::Theme;
pub use layout::{PaneLayout, compute_layout};
pub use input::{TuiInput, map_crossterm_event};
pub use render::render;
pub use terminal::{TerminalGuard, sync_viewport};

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
                    if state.handle_key(k) == DispatchOutcome::Quit {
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
