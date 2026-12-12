use ratatui::layout::Rect;
use vix_core::{AppState, Mode, Command};
use std::io::{self, Stdout};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::sync::atomic::{AtomicBool, Ordering};
use crossterm::{
    event::{KeyboardEnhancementFlags, PushKeyboardEnhancementFlags, PopKeyboardEnhancementFlags},
    terminal::{enable_raw_mode, disable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen, BeginSynchronizedUpdate, EndSynchronizedUpdate, supports_keyboard_enhancement},
    cursor::{SetCursorStyle, Show},
    execute,
    queue,
};

static KITTY_ENABLED: AtomicBool = AtomicBool::new(false);

pub struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    kitty_enabled: bool,
    last_mode: Option<Mode>,
}

impl TerminalGuard {
    pub fn new() -> io::Result<Self> {
        let mut stdout = io::stdout();
        enable_raw_mode()?;
        execute!(stdout, EnterAlternateScreen)?;

        let kitty_enabled = supports_keyboard_enhancement().unwrap_or(false);
        if kitty_enabled {
            execute!(
                stdout,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                        | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
                )
            )?;
            KITTY_ENABLED.store(true, Ordering::SeqCst);
        }

        let original_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            let mut stdout = io::stdout();
            if KITTY_ENABLED.load(Ordering::SeqCst) {
                let _ = execute!(stdout, PopKeyboardEnhancementFlags);
            }
            let _ = execute!(
                stdout,
                SetCursorStyle::DefaultUserShape,
                Show,
                LeaveAlternateScreen
            );
            let _ = disable_raw_mode();
            original_hook(panic_info);
        }));

        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;

        Ok(Self {
            terminal,
            kitty_enabled,
            last_mode: None,
        })
    }

    pub fn terminal_mut(&mut self) -> &mut Terminal<CrosstermBackend<Stdout>> {
        &mut self.terminal
    }

    pub fn draw_sync<F>(&mut self, mode: Mode, f: F) -> io::Result<()>
    where
        F: FnOnce(&mut ratatui::Frame),
    {
        if self.last_mode != Some(mode) {
            let style = match mode {
                Mode::Normal => SetCursorStyle::SteadyBlock,
                Mode::Command => SetCursorStyle::SteadyBar,
            };
            queue!(self.terminal.backend_mut(), style)?;
            self.last_mode = Some(mode);
        }

        execute!(io::stdout(), BeginSynchronizedUpdate)?;
        let res = self.terminal.draw(f);
        execute!(io::stdout(), EndSynchronizedUpdate)?;

        res.map(|_| ())
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        if self.kitty_enabled {
            let _ = execute!(stdout, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(
            stdout,
            SetCursorStyle::DefaultUserShape,
            Show,
            LeaveAlternateScreen
        );
        let _ = disable_raw_mode();
    }
}

pub fn sync_viewport(state: &mut AppState, terminal_area: Rect) {
    let layout = crate::compute_layout(terminal_area, state.buffer.line_count());
    if state.viewport.width != layout.text.width as usize || state.viewport.height != layout.text.height as usize {
        state.dispatch(Command::SetViewportSize {
            width: layout.text.width,
            height: layout.text.height,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vix_core::{Buffer, Config};
    use std::io::Write;

    #[test]
    fn sync_viewport_updates_width_when_e_changes_gutter_digits() {
        let buffer = Buffer::empty();
        let config = Config::default();
        let mut state = AppState::new(buffer, &config);

        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        assert_eq!(state.viewport.width, 72);
        assert_eq!(state.viewport.height, 20);

        let dir = std::env::temp_dir();
        let path = dir.join("vix_test_file.txt");
        let mut f = std::fs::File::create(&path).unwrap();
        for _ in 0..1000 {
            writeln!(f, "a").unwrap();
        }
        f.flush().unwrap();

        state.dispatch(Command::OpenFile { path: path.clone() });

        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        assert_eq!(state.viewport.width, 70);
        assert_eq!(state.viewport.height, 20);
    }
}
