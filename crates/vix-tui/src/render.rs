use crate::layout::compute_layout;
use crate::theme::Theme;
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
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
                    if state.relative_number {
                        if line_idx == state.cursor.line {
                            let gutter_text =
                                format!(" {:>w$} │ ", line_idx + 1, w = layout.gutter_digits);
                            frame.render_widget(
                                Paragraph::new(gutter_text).style(
                                    Style::default()
                                        .fg(theme.normal_accent)
                                        .add_modifier(Modifier::BOLD),
                                ),
                                gutter_rect,
                            );
                        } else {
                            let gutter_text = format!(
                                " {:>w$} │ ",
                                line_idx.abs_diff(state.cursor.line),
                                w = layout.gutter_digits
                            );
                            frame.render_widget(
                                Paragraph::new(gutter_text)
                                    .style(Style::default().fg(theme.gutter_fg)),
                                gutter_rect,
                            );
                        }
                    } else {
                        let gutter_text =
                            format!(" {:>w$} │ ", line_idx + 1, w = layout.gutter_digits);
                        frame.render_widget(
                            Paragraph::new(gutter_text).style(Style::default().fg(theme.gutter_fg)),
                            gutter_rect,
                        );
                    }
                } else {
                    frame.render_widget(
                        Paragraph::new(" ~").style(Style::default().fg(theme.gutter_fg)),
                        gutter_rect,
                    );
                }
            }

            if layout.text.width > 0 && line_idx < line_count {
                let text_rect = Rect::new(layout.text.x, y, layout.text.width, 1);
                let spans: Vec<Span> = state
                    .render_styled_line(line_idx, viewport.left_col, layout.text.width as usize)
                    .into_iter()
                    .map(|seg| match seg.highlight {
                        Some(k) => Span::styled(seg.text, theme.highlight_style(k)),
                        None => Span::raw(seg.text),
                    })
                    .collect();
                frame.render_widget(Paragraph::new(Line::from(spans)), text_rect);
            }
        }
    }

    if state.show_welcome() && layout.text.width >= 28 && layout.text.height >= 7 {
        let welcome_lines = [
            Line::from(vec![Span::styled(
                format!("Vi eXpress  v{}", env!("CARGO_PKG_VERSION")),
                Style::default()
                    .fg(theme.normal_accent)
                    .add_modifier(Modifier::BOLD),
            )]),
            Line::from(vec![Span::styled(
                "A modern Vim-native editor built in Rust",
                Style::default().fg(theme.gutter_fg),
            )]),
            Line::from(vec![]),
            Line::from(vec![
                Span::styled("i          ", Style::default().fg(theme.normal_accent)),
                Span::raw("Enter insert mode"),
            ]),
            Line::from(vec![
                Span::styled(":e <file>  ", Style::default().fg(theme.normal_accent)),
                Span::raw("Open or create a file"),
            ]),
            Line::from(vec![
                Span::styled(":set rnu   ", Style::default().fg(theme.normal_accent)),
                Span::raw("Toggle relative line numbers"),
            ]),
            Line::from(vec![
                Span::styled(":q         ", Style::default().fg(theme.normal_accent)),
                Span::raw("Quit vix"),
            ]),
        ];
        let w = 40u16.min(layout.text.width);
        let h = (welcome_lines.len() as u16).min(layout.text.height);
        let start_x = layout.text.x + (layout.text.width.saturating_sub(w)) / 2;
        let start_y = layout.text.y + (layout.text.height.saturating_sub(h)) / 2;
        let welcome_rect = Rect::new(start_x, start_y, w, h);

        frame.render_widget(
            Paragraph::new(welcome_lines[0].clone()).alignment(Alignment::Center),
            Rect::new(welcome_rect.x, welcome_rect.y, welcome_rect.width, 1),
        );
        frame.render_widget(
            Paragraph::new(welcome_lines[1].clone()).alignment(Alignment::Center),
            Rect::new(welcome_rect.x, welcome_rect.y + 1, welcome_rect.width, 1),
        );

        let hints = vec![
            welcome_lines[3].clone(),
            welcome_lines[4].clone(),
            welcome_lines[5].clone(),
            welcome_lines[6].clone(),
        ];
        let hint_rect = Rect::new(welcome_rect.x, welcome_rect.y + 3, welcome_rect.width, 4);
        frame.render_widget(Paragraph::new(hints).alignment(Alignment::Left), hint_rect);
    }

    if layout.status.height > 0 {
        let mode_str = match state.mode {
            Mode::Normal => " NORMAL ",
            Mode::Command => " COMMAND ",
            Mode::Insert => " INSERT ",
            Mode::Visual => " VISUAL ",
            Mode::VisualLine => " V-LINE ",
            Mode::VisualBlock => " V-BLOCK ",
            Mode::Search => " SEARCH ",
            Mode::Picker => " PICKER ",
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
        let dirty = if state.is_dirty() { " [+]" } else { "" };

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
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {}
            Mode::Command => {
                let cmd = state.command_prompt.input();
                frame.render_widget(Paragraph::new(format!(":{}", cmd)), layout.command);
            }
            Mode::Picker => {}
            Mode::Search => {
                use vix_core::search::SearchDirection;
                let prompt = if state.search.active_direction == SearchDirection::Forward {
                    '/'
                } else {
                    '?'
                };
                frame.render_widget(
                    Paragraph::new(format!("{}{}", prompt, state.search.input)),
                    layout.command,
                );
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
        Mode::Normal | Mode::Insert | Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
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

        Mode::Command | Mode::Search | Mode::Picker => {
            if layout.command.height > 0 && layout.command.width > 0 {
                let cx = (1 + state.prompt_cursor_display_width())
                    .min(layout.command.width.saturating_sub(1) as usize)
                    as u16;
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
    use ratatui::{Terminal, backend::TestBackend};
    use std::path::PathBuf;
    use vix_core::{AppState, Buffer as VixBuffer, Command, Config, Direction, InsertPosition};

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
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });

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

        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );
        assert_eq!(cursor, Some((layout.text.x + 3, layout.text.y)));
    }

    #[test]
    fn renders_normal_cursor_aligned_when_scrolled_past_tabs_and_wide_chars() {
        let buf = VixBuffer::from_text("\t界abcd", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        // Move to 'c'
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });

        state.viewport.left_col = 3;

        let (buffer, cursor) = render_to_buffer_and_cursor(&state, 40, 8);
        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );

        assert_eq!(cursor, Some((layout.text.x + 5, layout.text.y)));
    }

    #[test]
    fn renders_pending_key_indicator_and_clamps_long_unicode_command_cursor() {
        let buf = VixBuffer::from_text("abc", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        // Send 'g' directly to handle_key to get a pending key
        use vix_core::{KeyCode, KeyEvent};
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
        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 20, 8),
            state.buffer.line_count(),
        );

        assert!(cursor2.unwrap().0 < layout.command.x + layout.command.width);
    }
    #[test]
    fn renders_visual_and_visual_line_blue_border_pill_and_selection_highlight() {
        use vix_core::command::{Direction, VisualKind};
        let buf = VixBuffer::from_text("a界👍b\n\nc", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 2,
        });
        state.dispatch(Command::EnterVisual(VisualKind::Char));
        state.dispatch(Command::Move {
            dir: Direction::Left,
            count: 1,
        });

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&state, 40, 8);

        assert_eq!(buffer.cell((0, 0)).unwrap().fg, theme.visual_accent);

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" VISUAL "));

        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );
        assert_ne!(
            buffer.cell((layout.text.x, layout.text.y)).unwrap().bg,
            theme.selection_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 1, layout.text.y)).unwrap().bg,
            theme.selection_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 3, layout.text.y)).unwrap().bg,
            theme.selection_bg
        );

        state.dispatch(Command::EnterVisual(VisualKind::Line));
        state.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });

        let (buffer2, _) = render_to_buffer_and_cursor(&state, 40, 8);
        let status_line2 = get_line(&buffer2, 6);
        assert!(status_line2.contains(" V-LINE "));
        assert_eq!(
            buffer2.cell((layout.text.x, layout.text.y + 1)).unwrap().bg,
            theme.selection_bg
        );
    }

    #[test]
    fn renders_search_prompt_pill_match_highlights_and_cursor() {
        use vix_core::search::SearchDirection;
        let buf = VixBuffer::from_text("foo bar foo", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.dispatch(Command::EnterSearch(SearchDirection::Forward));
        state.dispatch(Command::SearchPushChar('f'));
        state.dispatch(Command::SearchPushChar('o'));
        state.search.highlighted = true;
        state.dispatch(Command::SearchPushChar('o'));
        state.search.highlighted = true;

        let theme = Theme::default();
        let (buffer, cursor) = render_to_buffer_and_cursor(&state, 40, 8);

        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" SEARCH "));
        let command_line = get_line(&buffer, 7);
        assert!(
            command_line.starts_with("/foo"),
            "command_line was: {:?}",
            command_line
        );

        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );
        assert_eq!(cursor, Some((layout.command.x + 4, layout.command.y)));

        assert_eq!(
            buffer.cell((layout.text.x, layout.text.y)).unwrap().bg,
            theme.search_current_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 1, layout.text.y)).unwrap().bg,
            theme.search_current_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 8, layout.text.y)).unwrap().bg,
            theme.search_match_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 9, layout.text.y)).unwrap().bg,
            theme.search_match_bg
        );
        assert_eq!(
            buffer.cell((layout.text.x + 10, layout.text.y)).unwrap().bg,
            theme.search_match_bg
        );
    }

    #[test]
    fn renders_pending_count_and_operator_in_status_bar() {
        use vix_core::{KeyCode, KeyEvent};
        let buf = VixBuffer::from_text("test", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.handle_key(KeyEvent::plain(KeyCode::Char('3')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('d')));

        let (buffer, _) = render_to_buffer_and_cursor(&state, 40, 8);
        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains("3d"));
    }

    #[test]
    fn renders_pending_clipboard_register_sequence_in_status_bar() {
        use vix_core::{KeyCode, KeyEvent};
        let buf = VixBuffer::from_text("test", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.handle_key(KeyEvent::plain(KeyCode::Char('"')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('+')));
        state.handle_key(KeyEvent::plain(KeyCode::Char('y')));

        let (buffer, _) = render_to_buffer_and_cursor(&state, 40, 8);
        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains("\"+y"));
    }

    #[test]
    fn renders_visual_block_blue_border_pill_and_rectangular_highlight() {
        let buf = VixBuffer::from_text("abcde\n12345\nVWXYZ", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        state.dispatch(Command::EnterVisual(vix_core::command::VisualKind::Block));
        state.dispatch(Command::Move {
            dir: Direction::Right,
            count: 2,
        });
        state.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&state, 40, 8);

        // Check border and pill
        assert_eq!(buffer.cell((0, 0)).unwrap().fg, theme.visual_accent);
        let status_line = get_line(&buffer, 6);
        assert!(status_line.contains(" V-BLOCK "));

        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );

        // highlight should be on col 1 to 3 for line 0 and 1.
        for line in 0..2 {
            assert_ne!(
                buffer
                    .cell((layout.text.x, layout.text.y + line))
                    .unwrap()
                    .bg,
                theme.selection_bg
            );
            assert_eq!(
                buffer
                    .cell((layout.text.x + 1, layout.text.y + line))
                    .unwrap()
                    .bg,
                theme.selection_bg
            );
            assert_eq!(
                buffer
                    .cell((layout.text.x + 3, layout.text.y + line))
                    .unwrap()
                    .bg,
                theme.selection_bg
            );
            assert_ne!(
                buffer
                    .cell((layout.text.x + 4, layout.text.y + line))
                    .unwrap()
                    .bg,
                theme.selection_bg
            );
        }
        // Line 2 should have no highlight
        assert_ne!(
            buffer
                .cell((layout.text.x + 1, layout.text.y + 2))
                .unwrap()
                .bg,
            theme.selection_bg
        );
    }

    #[test]
    fn renders_hybrid_relative_line_numbers_and_highlights_current_line() {
        let buf = VixBuffer::from_text("L1\nL2\nL3\nL4\nL5", Some(PathBuf::from("test.rs")));
        let config = Config {
            relative_number: true,
            ..Config::default()
        };
        let mut state = AppState::new(buf, &config);
        state.dispatch(Command::Move {
            dir: Direction::Down,
            count: 2,
        }); // line 3 (index 2)

        let theme = Theme::default();
        let (buffer, _) = render_to_buffer_and_cursor(&state, 40, 10);

        let l1 = get_line(&buffer, 1);
        let l2 = get_line(&buffer, 2);
        let l3 = get_line(&buffer, 3);
        let l4 = get_line(&buffer, 4);
        let l5 = get_line(&buffer, 5);

        assert!(l1.starts_with("│  2 │ L1"));
        assert!(l2.starts_with("│  1 │ L2"));
        assert!(l3.starts_with("│  3 │ L3"));
        assert!(l4.starts_with("│  1 │ L4"));
        assert!(l5.starts_with("│  2 │ L5"));
    }

    #[test]
    fn renders_mid_line_prompt_cursor_for_command_and_search_with_unicode() {
        let buf = VixBuffer::from_text("abc", Some(PathBuf::from("test.rs")));
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        state.dispatch(Command::EnterCommandMode);
        for c in "e 界b".chars() {
            state.dispatch(Command::CommandPushChar(c));
        }
        state.dispatch(Command::PromptMoveLeft);

        let (buffer, cursor) = render_to_buffer_and_cursor(&state, 40, 8);
        let layout = compute_layout(
            ratatui::layout::Rect::new(0, 0, 40, 8),
            state.buffer.line_count(),
        );
        // "e 界" -> 1 + 2 + 2 = 5 -> x + 5
        assert_eq!(cursor, Some((layout.command.x + 5, layout.command.y)));

        state.dispatch(Command::SubmitCommandLine);
        state.dispatch(Command::EnterSearch(
            vix_core::search::SearchDirection::Forward,
        ));
        for c in "a界b".chars() {
            state.dispatch(Command::SearchPushChar(c));
        }
        state.dispatch(Command::PromptMoveLeft);
        let (_, cursor) = render_to_buffer_and_cursor(&state, 40, 8);
        // "a界" -> 1 + 2 = 3 -> x + 1 (prompt '/') + 3 = x + 4
        assert_eq!(cursor, Some((layout.command.x + 4, layout.command.y)));
    }

    #[test]
    fn renders_vi_express_welcome_screen_on_empty_unnamed_startup_and_hides_on_edit_or_tiny_terminal()
     {
        let buf = VixBuffer::empty();
        let config = Config::default();
        let mut state = AppState::new(buf, &config);

        let (buffer, _) = render_to_buffer_and_cursor(&state, 60, 16);
        let screen = (0..16)
            .map(|i| get_line(&buffer, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(screen.contains("Vi eXpress"));
        assert!(screen.contains(":e <file>"));

        let (small_buffer, _) = render_to_buffer_and_cursor(&state, 10, 5);
        let small_screen = (0..5)
            .map(|i| get_line(&small_buffer, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!small_screen.contains("Vi eXpress"));

        let (narrow_buf1, _) = render_to_buffer_and_cursor(&state, 38, 12);
        let narrow_screen1 = (0..12)
            .map(|i| get_line(&narrow_buf1, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(narrow_screen1.contains("Vi eXpress"));
        for y in 1..9 {
            assert_eq!(narrow_buf1.cell((37, y)).unwrap().symbol(), "│");
        }

        let (narrow_buf2, _) = render_to_buffer_and_cursor(&state, 34, 10);
        for y in 1..7 {
            assert_eq!(narrow_buf2.cell((33, y)).unwrap().symbol(), "│");
        }

        state.dispatch(Command::EnterInsertMode(
            vix_core::command::InsertPosition::BeforeCursor,
        ));
        let (buffer_ins, _) = render_to_buffer_and_cursor(&state, 60, 16);
        let screen_ins = (0..16)
            .map(|i| get_line(&buffer_ins, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!screen_ins.contains("Vi eXpress"));

        state.dispatch(Command::ExitInsertMode);
        let (buffer_norm, _) = render_to_buffer_and_cursor(&state, 60, 16);
        let screen_norm = (0..16)
            .map(|i| get_line(&buffer_norm, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!screen_norm.contains("Vi eXpress"));

        let buf2 = VixBuffer::from_text("", Some(PathBuf::from("empty.rs")));
        let state2 = AppState::new(buf2, &config);
        let (buffer_file, _) = render_to_buffer_and_cursor(&state2, 60, 16);
        let screen_file = (0..16)
            .map(|i| get_line(&buffer_file, i as u16))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!screen_file.contains("Vi eXpress"));
    }
}
