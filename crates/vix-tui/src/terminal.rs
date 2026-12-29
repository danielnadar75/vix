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

pub(crate) fn cursor_style_for_state(state: &AppState) -> SetCursorStyle {
    if state.mode == Mode::GlobalSearch && state.global_search().is_some_and(|gs| gs.nav_mode) {
        return SetCursorStyle::SteadyBlock;
    }
    if state.is_sidebar_filter_editing() {
        return SetCursorStyle::SteadyBar;
    }
    cursor_style_for_mode(state.mode)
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

const HOVER_POPUP_CHROME_ROWS: usize = 2;

pub fn sync_viewport(state: &mut AppState, terminal_area: Rect) {
    use vix_core::LayoutRect;
    let sidebar_visible = state.sidebar != vix_core::SidebarKind::None || state.explorer.visible;
    let areas = crate::compute_workspace_areas_full(terminal_area, sidebar_visible, state.tabline);

    if let (true, Some(r)) = (
        state.sidebar == vix_core::SidebarKind::Files || state.explorer.visible,
        areas.explorer,
    ) {
        let sl = crate::compute_sidebar_layout(r, state.transparent_bg);
        state.explorer.set_viewport_height(sl.body.height as usize);
    }

    if state.sidebar == vix_core::SidebarKind::Git || state.git.active {
        let sidebar_h = areas
            .explorer
            .map(|r| {
                crate::compute_sidebar_layout(r, state.transparent_bg)
                    .body
                    .height as usize
            })
            .unwrap_or(0);
        let diff_w = areas.workspace.width as usize;
        let diff_h = areas
            .workspace
            .height
            .saturating_sub(u16::from(areas.workspace.height >= 2)) as usize;
        state.git.set_viewport_sizes(sidebar_h, diff_w, diff_h);
    }

    if let (true, Some(r)) = (
        state.sidebar == vix_core::SidebarKind::Agents,
        areas.explorer,
    ) {
        let sl = crate::compute_sidebar_layout(r, state.transparent_bg);
        state
            .agents_panel
            .set_viewport_height(sl.body.height as usize);
    }

    if let (true, Some(r)) = (
        state.sidebar == vix_core::SidebarKind::Workspaces,
        areas.explorer,
    ) {
        let sl = crate::compute_sidebar_layout(r, state.transparent_bg);
        state
            .workspaces_sidebar
            .set_viewport_height(sl.body.height as usize);
    }

    let ws_rect = LayoutRect {
        x: areas.workspace.x,
        y: areas.workspace.y,
        width: areas.workspace.width,
        height: areas.workspace.height,
    };
    state.set_workspace_area(ws_rect);

    let pane_rects = state.effective_pane_rects(ws_rect);
    let show_header = crate::should_show_pane_header(state, pane_rects.len());
    let mut pane_inner_sizes = Vec::with_capacity(pane_rects.len());
    for &(pane_id, lr) in &pane_rects {
        let line_count = state
            .pane_view(pane_id)
            .map(|v| v.buffer.line_count())
            .unwrap_or(1);
        let inner = crate::compute_pane_layout_with_header(
            Rect::new(lr.x, lr.y, lr.width, lr.height),
            line_count,
            show_header,
        );
        state.set_pane_viewport_size(pane_id, inner.text.width, inner.text.height);
        pane_inner_sizes.push((pane_id, inner.content.width, inner.content.height));
    }

    state.sync_terminal_sizes(&pane_inner_sizes);

    if let Some(hover) = state.hover_popup.as_ref() {
        let mut hover_lines_len = 0;
        let max_w;
        let mut best_space = 0;

        if let Some((_, lr)) = pane_rects.iter().find(|(id, _)| *id == state.active_pane) {
            let pr = Rect::new(lr.x, lr.y, lr.width, lr.height);
            if let Some(view) = state.pane_view(state.active_pane) {
                let inner = crate::compute_pane_layout_with_header(
                    pr,
                    view.buffer.line_count(),
                    show_header,
                );
                if let Some((_, cy)) = state.pane_cursor_screen_pos(
                    state.active_pane,
                    inner.text.width as usize,
                    inner.text.height as usize,
                ) {
                    let cursor_screen_y = inner.text.y + cy;
                    max_w = (pr.width as usize).saturating_sub(4).clamp(10, 100);

                    // hover is in scope
                    let wrapped = vix_core::lsp::ui_state::wrap_hover_lines(&hover.lines, max_w);
                    hover_lines_len = wrapped.len();

                    let desired_h = (hover_lines_len + HOVER_POPUP_CHROME_ROWS) as u16;
                    let space_above = cursor_screen_y.saturating_sub(inner.content.y);
                    let space_below = inner.content.bottom().saturating_sub(cursor_screen_y + 1);

                    best_space = if space_below >= desired_h {
                        space_below
                    } else if space_above >= desired_h {
                        space_above
                    } else if space_below >= space_above {
                        space_below
                    } else {
                        space_above
                    } as usize;
                }
            }
        }

        if let Some(hover) = state.hover_popup.as_mut() {
            let popup_h = (hover_lines_len + HOVER_POPUP_CHROME_ROWS).min(best_space);
            let content_h = popup_h.saturating_sub(HOVER_POPUP_CHROME_ROWS);
            hover.max_scroll = Some(hover_lines_len.saturating_sub(content_h));
        }
    }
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
