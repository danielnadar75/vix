use crossterm::{
    cursor::{SetCursorStyle, Show},
    event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute, queue,
    terminal::{
        BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen,
        disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement,
    },
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use std::io::{self, Stdout};
use std::sync::atomic::{AtomicBool, Ordering};
use vix_core::{AppState, Mode};

static KITTY_ENABLED: AtomicBool = AtomicBool::new(false);
static GUARD_ACTIVE: AtomicBool = AtomicBool::new(false);

fn restore_terminal() {
    if !GUARD_ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    let mut stdout = io::stdout();
    let _ = execute!(stdout, EndSynchronizedUpdate);
    if KITTY_ENABLED.load(Ordering::SeqCst) {
        let _ = execute!(stdout, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(
        stdout,
        DisableMouseCapture,
        DisableBracketedPaste,
        SetCursorStyle::DefaultUserShape,
        Show,
        LeaveAlternateScreen
    );
    let _ = disable_raw_mode();
}

pub(crate) fn cursor_style_for_mode(mode: Mode) -> SetCursorStyle {
    match mode {
        Mode::Normal => SetCursorStyle::SteadyBlock,
        Mode::Command | Mode::Insert | Mode::Search | Mode::Picker | Mode::GlobalSearch => {
            SetCursorStyle::SteadyBar
        }
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock => SetCursorStyle::SteadyBlock,
        Mode::Explorer => SetCursorStyle::SteadyBlock,
        Mode::GitSidebar | Mode::GitDiff => SetCursorStyle::SteadyBlock,
        Mode::AgentsSidebar | Mode::WorkspacesSidebar => SetCursorStyle::SteadyBlock,
        Mode::Terminal => SetCursorStyle::SteadyBlock,
        Mode::LspPicker => SetCursorStyle::SteadyBlock,
    }
}

pub fn cursor_style_for_ui_frame(ui: &vix_core::UiFrame) -> SetCursorStyle {
    match ui.cursor_shape {
        vix_core::CursorShape::SteadyBlock => SetCursorStyle::SteadyBlock,
        vix_core::CursorShape::SteadyBar => SetCursorStyle::SteadyBar,
    }
}

#[cfg(test)]
pub(crate) fn cursor_style_for_state(state: &AppState) -> SetCursorStyle {
    match vix_core::cursor_shape_for_state(state) {
        vix_core::CursorShape::SteadyBlock => SetCursorStyle::SteadyBlock,
        vix_core::CursorShape::SteadyBar => SetCursorStyle::SteadyBar,
    }
}

pub struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    last_cursor_style: Option<SetCursorStyle>,
    kitty_enabled: bool,
}

impl TerminalGuard {
    pub fn new() -> io::Result<Self> {
        GUARD_ACTIVE.store(true, Ordering::SeqCst);
        let mut stdout = io::stdout();
        enable_raw_mode()?;
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableBracketedPaste,
            EnableMouseCapture
        )?;

        let kitty_enabled = supports_keyboard_enhancement().unwrap_or(false);
        KITTY_ENABLED.store(false, Ordering::SeqCst);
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
            restore_terminal();
            original_hook(panic_info);
        }));

        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;

        Ok(Self {
            terminal,
            last_cursor_style: None,
            kitty_enabled,
        })
    }

    pub fn kitty_enabled(&self) -> bool {
        self.kitty_enabled
    }

    pub fn terminal_mut(&mut self) -> &mut Terminal<CrosstermBackend<Stdout>> {
        &mut self.terminal
    }

    pub fn draw_sync<F>(&mut self, mode: Mode, f: F) -> io::Result<()>
    where
        F: FnOnce(&mut ratatui::Frame),
    {
        self.draw_sync_with_style(cursor_style_for_mode(mode), f)
    }

    pub fn draw_sync_with_style<F>(&mut self, style: SetCursorStyle, f: F) -> io::Result<()>
    where
        F: FnOnce(&mut ratatui::Frame),
    {
        if self.last_cursor_style != Some(style) {
            queue!(self.terminal.backend_mut(), style)?;
            self.last_cursor_style = Some(style);
        }

        execute!(io::stdout(), BeginSynchronizedUpdate)?;
        let res = self.terminal.draw(f);
        execute!(io::stdout(), EndSynchronizedUpdate)?;

        res.map(|_| ())
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

pub fn sync_viewport(state: &mut AppState, terminal_area: Rect) {
    state.sync_viewport_area(crate::layout::to_layout_rect(terminal_area));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use vix_core::{Buffer, Command, Config};

    #[test]
    fn sync_viewport_updates_width_when_e_changes_gutter_digits() {
        let buffer = Buffer::empty();
        let config = Config::default();
        let mut state = AppState::new(buffer, &config);

        // tabline = true by default -> workspace 80x21; gutter = 2 + 3 = 5 -> text 75x21
        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        assert_eq!(state.viewport.width, 75);
        assert_eq!(state.viewport.height, 21);

        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("vix_test_file_{ts}.txt"));
        let mut f = std::fs::File::create(&path).unwrap();
        for _ in 0..1000 {
            writeln!(f, "a").unwrap();
        }
        f.flush().unwrap();

        state.dispatch(Command::OpenFile {
            path: path.clone(),
            force: false,
        });
        let _ = std::fs::remove_file(&path);

        // 1000 lines -> gutter = 4 + 3 = 7 -> text 73x21
        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        assert_eq!(state.viewport.width, 73);
        assert_eq!(state.viewport.height, 21);
    }

    #[test]
    fn sync_viewport_accounts_for_tabline_height() {
        let buffer = Buffer::empty();
        let config = Config::default();
        let mut state = AppState::new(buffer, &config);
        assert!(state.tabline);

        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        assert_eq!(state.viewport.height, 21);
        assert_eq!(state.workspace_area.y, 1);
        assert_eq!(state.workspace_area.height, 21);

        state.tabline = false;
        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        assert_eq!(state.viewport.height, 22);
        assert_eq!(state.workspace_area.y, 0);
        assert_eq!(state.workspace_area.height, 22);

        state.tabline = true;
        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        assert_eq!(state.viewport.height, 21);
        assert_eq!(state.workspace_area.y, 1);
        assert_eq!(state.workspace_area.height, 21);
    }

    #[test]
    fn sync_viewport_resizes_terminals_and_agents_panel() {
        let buffer = Buffer::empty();
        let config = Config::default();
        let mut state = AppState::new(buffer, &config);

        let session = vix_core::TerminalSession::new_headless(
            80,
            24,
            "/bin/sh",
            vix_core::BufferKind::Terminal,
        );
        state.attach_terminal_session(session, None);

        // Full 100x30 terminal (tabline = true): workspace & borderless single pane are 100x27
        sync_viewport(&mut state, Rect::new(0, 0, 100, 30));
        let term = state.terminal.as_ref().unwrap();
        assert_eq!(term.cols(), 100);
        assert_eq!(term.rows(), 27);

        // Open Agents sidebar (28 cols wide, height 27 -> body height 23): workspace becomes 72x27
        state.dispatch(Command::ToggleAgentsPanel);
        sync_viewport(&mut state, Rect::new(0, 0, 100, 30));
        assert_eq!(state.agents_panel.viewport_height, 23);
        let term = state.terminal.as_ref().unwrap();
        assert_eq!(term.cols(), 72);
        assert_eq!(term.rows(), 27);
    }

    #[test]
    fn cursor_style_uses_steady_bar_for_global_search_and_prompt_modes() {
        assert_eq!(
            cursor_style_for_mode(Mode::GlobalSearch),
            SetCursorStyle::SteadyBar
        );
        assert_eq!(
            cursor_style_for_mode(Mode::Picker),
            SetCursorStyle::SteadyBar
        );
        assert_eq!(
            cursor_style_for_mode(Mode::Search),
            SetCursorStyle::SteadyBar
        );
        assert_eq!(
            cursor_style_for_mode(Mode::Insert),
            SetCursorStyle::SteadyBar
        );
        assert_eq!(
            cursor_style_for_mode(Mode::Normal),
            SetCursorStyle::SteadyBlock
        );
        assert_eq!(
            cursor_style_for_mode(Mode::LspPicker),
            SetCursorStyle::SteadyBlock
        );

        let mut state = AppState::new(Buffer::empty(), &Config::default());
        state.dispatch(Command::OpenGlobalSearch {
            initial_query: None,
        });
        assert_eq!(cursor_style_for_state(&state), SetCursorStyle::SteadyBar);
        state.dispatch(Command::GlobalSearchSetNavMode(true));
        assert_eq!(cursor_style_for_state(&state), SetCursorStyle::SteadyBlock);
        state.dispatch(Command::GlobalSearchSetNavMode(false));
        assert_eq!(cursor_style_for_state(&state), SetCursorStyle::SteadyBar);
    }

    #[test]
    fn sync_viewport_borderless_single_and_split_terminal_sizes() {
        let mut state = AppState::new(Buffer::empty(), &Config::default());
        assert!(state.tabline);

        let s1 = vix_core::TerminalSession::new_headless(
            20,
            10,
            "/bin/sh",
            vix_core::BufferKind::Terminal,
        );
        state.attach_terminal_session(s1, None);

        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        let term = state.terminal.as_ref().unwrap();
        assert_eq!((term.cols(), term.rows()), (80, 21));

        let s2 = vix_core::TerminalSession::new_headless(
            20,
            10,
            "/bin/sh",
            vix_core::BufferKind::Terminal,
        );
        state.attach_terminal_session(s2, Some(vix_core::SplitAxis::Vertical));

        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        let ids = state.layout.pane_ids();
        assert_eq!(ids.len(), 2);
        let left = state.pane_view(ids[0]).unwrap().terminal.unwrap();
        let right = state.pane_view(ids[1]).unwrap().terminal.unwrap();
        assert_eq!((left.cols(), left.rows()), (40, 20));
        assert_eq!((right.cols(), right.rows()), (39, 20));
    }

    #[test]
    fn sync_viewport_zoomed_pane_uses_full_width_minus_one_header_row_and_survives_tiny_terminals()
    {
        let mut state = AppState::new(Buffer::from_text("alpha\nbeta\n", None), &Config::default());
        assert!(state.tabline);

        let s2 = vix_core::TerminalSession::new_headless(
            20,
            10,
            "/bin/sh",
            vix_core::BufferKind::Terminal,
        );
        state.attach_terminal_session(s2, Some(vix_core::SplitAxis::Vertical));
        let term_pane = state.active_pane;
        let ids = state.layout.pane_ids();
        let file_pane = ids[0];
        assert_eq!(ids[1], term_pane);

        // Zoom the terminal split on an 80x24 terminal (workspace is 80x21; zoomed header takes 1 row -> 80x20).
        state.dispatch(Command::ToggleZoomPane);
        assert!(state.is_active_pane_zoomed());
        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        let term = state.terminal.as_ref().unwrap();
        assert_eq!((term.cols(), term.rows()), (80, 20));

        // Unzoom, focus file pane, zoom file pane -> full width minus 5-col gutter = 75, height = 20.
        state.dispatch(Command::ToggleZoomPane);
        state.focus_pane(file_pane);
        state.dispatch(Command::ToggleZoomPane);
        assert!(state.is_active_pane_zoomed());
        sync_viewport(&mut state, Rect::new(0, 0, 80, 24));
        assert_eq!((state.viewport.width, state.viewport.height), (75, 20));

        // Tiny terminal dimensions never panic while zoomed (`0x0`, `6x3`).
        sync_viewport(&mut state, Rect::new(0, 0, 0, 0));
        assert_eq!((state.viewport.width, state.viewport.height), (0, 0));
        sync_viewport(&mut state, Rect::new(0, 0, 6, 3));
        assert_eq!((state.viewport.width, state.viewport.height), (1, 1));
    }
}
