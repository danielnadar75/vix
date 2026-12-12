use crate::layout::compute_layout;
use crate::theme::Theme;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;
use vix_core::{AppState, MessageKind, Mode};

pub fn render(frame: &mut Frame<'_>, state: &AppState, theme: &Theme) {
    let area = frame.area();
    let line_count = state.buffer.line_count();
    let layout = compute_layout(area, line_count);

    if layout.pane.width > 0 && layout.pane.height > 0 {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(theme.border_style(state.mode));
        frame.render_widget(block, layout.pane);

        let viewport = &state.viewport;

        for i in 0..layout.text.height {
            let line_idx = viewport.top_line + i as usize;
            let y = layout.text.y + i;

            if layout.gutter.width > 0 {
                let gutter_rect = Rect::new(layout.gutter.x, y, layout.gutter.width, 1);
                if line_idx < line_count {
                    let gutter_text = format!(" {:>w$} │ ", line_idx + 1, w = layout.gutter_digits);
                    frame.render_widget(
                        Paragraph::new(gutter_text).style(Style::default().fg(theme.gutter_fg)),
                        gutter_rect,
                    );
                } else {
                    frame.render_widget(
                        Paragraph::new(" ~").style(Style::default().fg(theme.gutter_fg)),
                        gutter_rect,
                    );
                }
            }

            if layout.text.width > 0 && line_idx < line_count {
                let text_rect = Rect::new(layout.text.x, y, layout.text.width, 1);
                let text = state.buffer.render_line_slice(
                    line_idx,
                    viewport.left_col,
                    layout.text.width as usize,
                );
                frame.render_widget(Paragraph::new(text), text_rect);
            }
        }
    }

    if layout.status.height > 0 {
        let mode_str = match state.mode {
            Mode::Normal => " NORMAL ",
            Mode::Command => " COMMAND ",
            Mode::Insert => " INSERT ",
        };
        let file_name = if state.buffer.display_name().is_empty() {
            "[No Name]".to_string()
        } else {
            state.buffer.display_name()
        };
        let ro = if state.buffer.is_read_only() {
            " [RO]"
        } else {
            ""
        };
        let dirty = if state.is_dirty() {
            " [+]"
        } else {
            ""
        };
        
        let cursor = &state.cursor;
        
        let right_status = if let Some(pending) = state.key_mapper.pending_keys() {
            format!("{}  {}:{} ", pending, cursor.line + 1, cursor.col + 1)
        } else {
            format!("{}:{} ", cursor.line + 1, cursor.col + 1)
        };

        let status_line = Line::from(vec![
            Span::styled(
                mode_str,
                theme
                    .mode_pill_style(state.mode)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!(" {}{}{} ", file_name, dirty, ro)),
        ]);

        let right_line = Line::from(vec![Span::raw(right_status)]);

        frame.render_widget(Paragraph::new(status_line), layout.status);
        frame.render_widget(
            Paragraph::new(right_line).alignment(Alignment::Right),
            layout.status,
        );
    }

    if layout.command.height > 0 {
        match state.mode {
            Mode::Command => {
                let cmd = &state.command_input;
                frame.render_widget(Paragraph::new(format!(":{}", cmd)), layout.command);
            }
            Mode::Normal | Mode::Insert => {
                if let Some(msg) = &state.message {
                    let style = match msg.kind {
                        MessageKind::Error => Style::default().fg(theme.error_fg),
                        MessageKind::Info => Style::default(),
                    };
                    frame.render_widget(
                        Paragraph::new(msg.text.as_str()).style(style),
                        layout.command,
                    );
                }
            }
        }
    }

    let cursor = &state.cursor;
    let viewport = &state.viewport;
    match state.mode {
        Mode::Normal | Mode::Insert => {
            if cursor.line >= viewport.top_line
                && cursor.line < viewport.top_line + layout.text.height as usize
            {
                let display_col = state
                    .buffer
                    .display_col_for_grapheme(cursor.line, cursor.col);
                
                if display_col >= viewport.left_col {
                    let cx = (display_col - viewport.left_col) as u16;
                    if cx < layout.text.width {
                        frame.set_cursor_position((
                            layout.text.x + cx,
                            layout.text.y + (cursor.line - viewport.top_line) as u16,
                        ));
                    }
                }
            }
        }
        Mode::Command => {
            if layout.command.height > 0 {
                let cmd_width = state.command_input.as_str().width() as u16;
                let max_x = layout.command.width.saturating_sub(1);
                let cx = (1 + cmd_width).min(max_x);
                frame.set_cursor_position((layout.command.x + cx, layout.command.y));
            }
        }
    }
}

#[cfg(test)]
#[allow(unused_variables)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;
    use ratatui::{backend::TestBackend, Terminal};
    use std::path::PathBuf;
    use vix_core::{AppState, Buffer as VixBuffer, Command, Config, Direction};

    fn get_line(buf: &Buffer, y: u16) -> String {
        let mut s = String::new();
        for x in 0..buf.area.width {
            s.push_str(buf.cell((x, y)).unwrap().symbol());
        }
        s
    }

    fn render_to_buffer_and_cursor(
        state: &AppState,
        width: u16,
        height: u16,
    ) -> (Buffer, Option<(u16, u16)>) {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = Theme::default();
        terminal.draw(|f| render(f, state, &theme)).unwrap();
        let pos = terminal.get_cursor_position().map(|p| (p.x, p.y)).ok();
        (terminal.backend().buffer().clone(), pos)
    }

    #[test]
    fn renders_normal_mode_border_gutter_eof_tildes_status_pill_and_cursor() {
        let buf = VixBuffer::from_text("fn main() {}\n", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.dispatch(Command::Move(Direction::Right));
        state.dispatch(Command::Move(Direction::Right));
        state.dispatch(Command::Move(Direction::Right));

        let (buffer, cursor) = render_to_buffer_and_cursor(&state, 40, 8);

        let l0 = get_line(&buffer, 0);
        assert!(l0.starts_with('╭'));

        let l1 = get_line(&buffer, 1);
        assert!(l1.contains(" 1 │ fn main() {}"), "Actual line 1: {:?}", l1);

        let l2 = get_line(&buffer, 2);
        assert!(l2.contains("~"));

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" NORMAL "));
        assert!(status_line.contains("test.rs"));
        assert!(status_line.contains("1:4"));

        let layout = compute_layout(Rect::new(0, 0, 40, 8), state.buffer.line_count());
        assert_eq!(cursor, Some((layout.text.x + 3, layout.text.y)));
    }

    #[test]
    fn renders_command_mode_pill_input_and_command_cursor() {
        let buf = VixBuffer::from_text("", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.dispatch(Command::EnterCommandMode);
        state.dispatch(Command::CommandPushChar('q'));

        let (buffer, cursor) = render_to_buffer_and_cursor(&state, 40, 8);

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" COMMAND "));

        let command_line = get_line(&buffer, 7);
        assert!(command_line.starts_with(":q"));

        let layout = compute_layout(Rect::new(0, 0, 40, 8), state.buffer.line_count());
        assert_eq!(cursor, Some((2, layout.command.y)));
    }

    #[test]
    fn renders_wide_chars_clipped_at_left_and_right_viewport_edges_without_panic() {
        let buf = VixBuffer::from_text("a界b界c界", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        state.viewport.left_col = 2;

        let (buffer, _) = render_to_buffer_and_cursor(&state, 20, 8);
        assert_eq!(buffer.area.width, 20);
        assert_eq!(buffer.area.height, 8);
    }

    #[test]
    fn renders_tiny_terminal_without_panic() {
        let buf = VixBuffer::from_text("text", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let state = AppState::new(buf, &config);

        let (buf4x2, _) = render_to_buffer_and_cursor(&state, 4, 2);
        assert_eq!(buf4x2.area.width, 4);

        let (buf1x1, _) = render_to_buffer_and_cursor(&state, 1, 1);
        assert_eq!(buf1x1.area.width, 1);
    }
}

#[cfg(test)]
#[allow(unused_variables)]
mod tests2 {
    use super::*;
    use ratatui::buffer::Buffer;
    use ratatui::{backend::TestBackend, Terminal};
    use std::path::PathBuf;
    use vix_core::{AppState, Buffer as VixBuffer, Command, Config, Direction, InsertPosition};
    use crate::theme::Theme;

    fn get_line(buf: &Buffer, y: u16) -> String {
        let mut s = String::new();
        for x in 0..buf.area.width {
            s.push_str(buf.cell((x, y)).unwrap().symbol());
        }
        s
    }

    fn render_to_buffer_and_cursor(
        state: &AppState,
        width: u16,
        height: u16,
    ) -> (Buffer, Option<(u16, u16)>) {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = Theme::default();
        terminal.draw(|f| render(f, state, &theme)).unwrap();
        let pos = terminal.get_cursor_position().map(|p| (p.x, p.y)).ok();
        (terminal.backend().buffer().clone(), pos)
    }

    #[test]
    fn renders_insert_mode_red_border_pill_dirty_badge_and_eol_cursor() {
        let buf = VixBuffer::from_text("hi", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        
        state.dispatch(Command::EnterInsertMode(InsertPosition::LineEnd));
        state.dispatch(Command::InsertChar('!'));

        let theme = Theme::default();
        let (buffer, cursor) = render_to_buffer_and_cursor(&state, 40, 8);

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" INSERT "));
        assert!(status_line.contains("[+]"));
        assert!(!status_line.contains("[RO]"));

        assert_eq!(buffer.cell((0, 0)).unwrap().fg, theme.insert_accent);

        let layout = compute_layout(ratatui::layout::Rect::new(0, 0, 40, 8), state.buffer.line_count());
        assert_eq!(cursor, Some((layout.text.x + 3, layout.text.y)));
    }

    #[test]
    fn renders_normal_cursor_aligned_when_scrolled_past_tabs_and_wide_chars() {
        let buf = VixBuffer::from_text("\t界abcd", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        
        // Move to 'c'
        state.dispatch(Command::Move(Direction::Right));
        state.dispatch(Command::Move(Direction::Right));
        state.dispatch(Command::Move(Direction::Right));
        state.dispatch(Command::Move(Direction::Right));

        state.viewport.left_col = 3;

        let (buffer, cursor) = render_to_buffer_and_cursor(&state, 40, 8);
        let layout = compute_layout(ratatui::layout::Rect::new(0, 0, 40, 8), state.buffer.line_count());
        
        assert_eq!(cursor, Some((layout.text.x + 5, layout.text.y)));
    }

    #[test]
    fn renders_pending_key_indicator_and_clamps_long_unicode_command_cursor() {
        let buf = VixBuffer::from_text("abc", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);
        
        // Send 'g' directly to handle_key to get a pending key
        use vix_core::{KeyEvent, KeyCode};
        state.handle_key(KeyEvent::plain(KeyCode::Char('g')));

        let (buffer, _) = render_to_buffer_and_cursor(&state, 40, 8);
        let status_line = get_line(&buffer, 6);
        // It should contain 'g' right before the line/col indicator
        assert!(status_line.contains("g"));

        state.dispatch(Command::EnterCommandMode);
        for _ in 0..50 {
            state.dispatch(Command::CommandPushChar('界'));
        }

        let (_buffer2, cursor2) = render_to_buffer_and_cursor(&state, 20, 8);
        let layout = compute_layout(ratatui::layout::Rect::new(0, 0, 20, 8), state.buffer.line_count());
        
        assert!(cursor2.unwrap().0 < layout.command.x + layout.command.width);
    }
}
