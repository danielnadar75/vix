use crate::{
    parse_ex_command, Buffer, Command, Config, Direction, ExCommand, KeyEvent, KeyMapper, Mode,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
    pub desired_display_col: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Viewport {
    pub top_line: usize,
    pub left_col: usize,
    pub width: usize,
    pub height: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusMessage {
    pub kind: MessageKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchOutcome {
    Continue,
    Quit,
}

pub struct AppState {
    pub buffer: Buffer,
    pub cursor: Cursor,
    pub viewport: Viewport,
    pub mode: Mode,
    pub command_input: String,
    pub message: Option<StatusMessage>,
    pub key_mapper: KeyMapper,
}

impl AppState {
    pub fn new(buffer: Buffer, config: &Config) -> Self {
        Self {
            buffer,
            cursor: Cursor::default(),
            viewport: Viewport::default(),
            mode: Mode::Normal,
            command_input: String::new(),
            message: None,
            key_mapper: KeyMapper::new(config.leader),
        }
    }

    pub fn set_message(&mut self, kind: MessageKind, text: impl Into<String>) {
        self.message = Some(StatusMessage {
            kind,
            text: text.into(),
        });
    }

    pub fn dispatch(&mut self, command: Command) -> DispatchOutcome {
        if !matches!(command, Command::SetViewportSize { .. }) {
            self.message = None;
        }

        match command {
            Command::Quit { force: _ } => return DispatchOutcome::Quit,
            Command::Move(dir) => {
                let line_count = self.buffer.line_count();
                if line_count == 0 {
                    return DispatchOutcome::Continue;
                }

                match dir {
                    Direction::Up => {
                        self.cursor.line = self.cursor.line.saturating_sub(1);
                        self.clamp_cursor_col_and_restore_display_col();
                    }
                    Direction::Down => {
                        if self.cursor.line + 1 < line_count {
                            self.cursor.line += 1;
                        }
                        self.clamp_cursor_col_and_restore_display_col();
                    }
                    Direction::Left => {
                        self.cursor.col = self.cursor.col.saturating_sub(1);
                        self.update_desired_display_col();
                    }
                    Direction::Right => {
                        let max_col = self
                            .buffer
                            .line_grapheme_count(self.cursor.line)
                            .saturating_sub(1);
                        if self.cursor.col < max_col {
                            self.cursor.col += 1;
                        }
                        self.update_desired_display_col();
                    }
                }
                self.ensure_cursor_visible();
            }
            Command::SetViewportSize { width, height } => {
                self.viewport.width = width as usize;
                self.viewport.height = height as usize;
                self.ensure_cursor_visible();
            }
            Command::EnterCommandMode => {
                self.mode = Mode::Command;
                self.command_input.clear();
            }
            Command::CancelCommandMode => {
                self.mode = Mode::Normal;
                self.command_input.clear();
            }
            Command::CommandPushChar(c) => {
                self.command_input.push(c);
            }
            Command::CommandBackspace => {
                if self.command_input.is_empty() {
                    self.mode = Mode::Normal;
                } else {
                    self.command_input.pop();
                }
            }
            Command::SubmitCommandLine => {
                let input = std::mem::take(&mut self.command_input);
                self.mode = Mode::Normal;
                return self.dispatch(Command::ExecuteExCommand(input));
            }
            Command::ExecuteExCommand(line) => match parse_ex_command(&line) {
                Ok(ExCommand::Quit { force: _ }) => return DispatchOutcome::Quit,
                Ok(ExCommand::Empty) => {}
                Ok(ExCommand::Edit { path, force }) => {
                    return self.dispatch(Command::OpenFile { path, force });
                }
                Ok(ExCommand::Write(path)) => {
                    return self.dispatch(Command::SaveFile { path });
                }
                Ok(ExCommand::WriteQuit(path)) => {
                    return self.dispatch(Command::SaveAndQuit { path });
                }
                Ok(ExCommand::Reload { force }) => {
                    return self.dispatch(Command::ReloadFile { force });
                }
                Err(e) => {
                    self.set_message(MessageKind::Error, e.to_string());
                }
            },
            Command::OpenFile { path, force: _ } => match Buffer::from_file(&path) {
                Ok(buf) => {
                    self.buffer = buf;
                    self.cursor = Cursor::default();
                    self.viewport.top_line = 0;
                    self.viewport.left_col = 0;
                }
                Err(e) => {
                    self.set_message(MessageKind::Error, format!("{}", e));
                }
            },
            Command::Motion(_)
            | Command::EnterInsertMode(_)
            | Command::ExitInsertMode
            | Command::InsertChar(_)
            | Command::InsertNewline
            | Command::InsertTab
            | Command::Backspace
            | Command::DeleteCharForward
            | Command::DeleteCharUnderCursor
            | Command::DeleteLine
            | Command::Undo
            | Command::Redo
            | Command::ReloadFile { .. }
            | Command::SaveFile { .. }
            | Command::SaveAndQuit { .. } => {
                // Extended commands handled in Milestone 2 Task 4
            }
        }
        DispatchOutcome::Continue
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> DispatchOutcome {
        let mode = self.mode;
        if let Some(cmd) = self.key_mapper.map(mode, key) {
            self.dispatch(cmd)
        } else {
            DispatchOutcome::Continue
        }
    }

    fn clamp_cursor_col_and_restore_display_col(&mut self) {
        let max_col = self
            .buffer
            .line_grapheme_count(self.cursor.line)
            .saturating_sub(1);
        self.cursor.col = self
            .buffer
            .grapheme_for_display_col(self.cursor.line, self.cursor.desired_display_col)
            .min(max_col);
    }

    fn update_desired_display_col(&mut self) {
        let max_col = self
            .buffer
            .line_grapheme_count(self.cursor.line)
            .saturating_sub(1);
        self.cursor.col = self.cursor.col.min(max_col);
        self.cursor.desired_display_col = self
            .buffer
            .display_col_for_grapheme(self.cursor.line, self.cursor.col);
    }

    fn ensure_cursor_visible(&mut self) {
        if self.viewport.height > 0 {
            if self.cursor.line < self.viewport.top_line {
                self.viewport.top_line = self.cursor.line;
            } else if self.cursor.line >= self.viewport.top_line + self.viewport.height {
                self.viewport.top_line = self.cursor.line - self.viewport.height + 1;
            }
        }

        if self.viewport.width > 0 {
            let start_col = self
                .buffer
                .display_col_for_grapheme(self.cursor.line, self.cursor.col);
            let glyph_w = self
                .buffer
                .grapheme_width_at(self.cursor.line, self.cursor.col)
                .max(1);

            if start_col < self.viewport.left_col {
                self.viewport.left_col = start_col;
            } else if start_col + glyph_w > self.viewport.left_col + self.viewport.width {
                self.viewport.left_col = (start_col + glyph_w)
                    .saturating_sub(self.viewport.width)
                    .min(start_col);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn test_buffer(text: &str) -> Buffer {
        Buffer::from_text(text, None)
    }

    #[test]
    fn hjkl_clamps_and_preserves_sticky_display_col_across_short_and_empty_lines() {
        let mut app = AppState::new(
            test_buffer("abcdefghij\nxy\n\n0123456789"),
            &Config::default(),
        );

        // Move Right x5 -> col 5, desired_display_col 5
        for _ in 0..5 {
            app.dispatch(Command::Move(Direction::Right));
        }
        assert_eq!(app.cursor.col, 5);
        assert_eq!(app.cursor.desired_display_col, 5);

        // Move Down -> line 1, col 1 (clamped to 'y'), desired_display_col still 5
        app.dispatch(Command::Move(Direction::Down));
        assert_eq!(app.cursor.line, 1);
        assert_eq!(app.cursor.col, 1);
        assert_eq!(app.cursor.desired_display_col, 5);

        // Move Down -> line 2 (empty), col 0, desired_display_col still 5
        app.dispatch(Command::Move(Direction::Down));
        assert_eq!(app.cursor.line, 2);
        assert_eq!(app.cursor.col, 0);
        assert_eq!(app.cursor.desired_display_col, 5);

        // Move Down -> line 3, col 5 (restored!)
        app.dispatch(Command::Move(Direction::Down));
        assert_eq!(app.cursor.line, 3);
        assert_eq!(app.cursor.col, 5);
        assert_eq!(app.cursor.desired_display_col, 5);

        // Move Left -> line 3, col 4, desired_display_col 4
        app.dispatch(Command::Move(Direction::Left));
        assert_eq!(app.cursor.line, 3);
        assert_eq!(app.cursor.col, 4);
        assert_eq!(app.cursor.desired_display_col, 4);

        // Move Left x20 -> clamped at col 0
        for _ in 0..20 {
            app.dispatch(Command::Move(Direction::Left));
        }
        assert_eq!(app.cursor.col, 0);
        assert_eq!(app.cursor.line, 3);

        // Move Up x20 -> clamped at line 0
        for _ in 0..20 {
            app.dispatch(Command::Move(Direction::Up));
        }
        assert_eq!(app.cursor.line, 0);
        assert_eq!(app.cursor.col, 0);
    }

    #[test]
    fn viewport_scrolls_vertically_and_horizontally_to_keep_cursor_visible() {
        let text = (0..10)
            .map(|_| "0123456789abcdef")
            .collect::<Vec<_>>()
            .join("\n");
        let mut app = AppState::new(test_buffer(&text), &Config::default());

        app.dispatch(Command::SetViewportSize {
            width: 5,
            height: 3,
        });

        // Move Down x3 -> cursor line 3, viewport.top_line == 1
        for _ in 0..3 {
            app.dispatch(Command::Move(Direction::Down));
        }
        assert_eq!(app.cursor.line, 3);
        assert_eq!(app.viewport.top_line, 1);

        // Move Right x6 -> cursor col 6, viewport.left_col == 2 (display col 6 fits in [2, 7))
        for _ in 0..6 {
            app.dispatch(Command::Move(Direction::Right));
        }
        assert_eq!(app.cursor.col, 6);
        assert_eq!(app.viewport.left_col, 2);

        // Move Up x3 -> cursor line 0, viewport.top_line == 0
        for _ in 0..3 {
            app.dispatch(Command::Move(Direction::Up));
        }
        assert_eq!(app.cursor.line, 0);
        assert_eq!(app.viewport.top_line, 0);

        // Move Left x6 -> cursor col 0, viewport.left_col == 0
        for _ in 0..6 {
            app.dispatch(Command::Move(Direction::Left));
        }
        assert_eq!(app.cursor.col, 0);
        assert_eq!(app.viewport.left_col, 0);
    }

    #[test]
    fn wide_char_at_right_edge_scrolls_viewport_so_full_glyph_fits() {
        // Line "abc界d", viewport width 4: 'a'(0), 'b'(1), 'c'(2), '界'(3..5)
        let mut app = AppState::new(test_buffer("abc界d"), &Config::default());
        app.dispatch(Command::SetViewportSize {
            width: 4,
            height: 10,
        });
        assert_eq!(app.viewport.left_col, 0);

        // Moving to '界' (col 3, display cols 3..5)
        for _ in 0..3 {
            app.dispatch(Command::Move(Direction::Right));
        }
        // must advance left_col to 1 so both cells of '界' are visible.
        assert_eq!(app.cursor.col, 3);
        assert_eq!(app.viewport.left_col, 1);
    }

    #[test]
    fn command_mode_lifecycle_and_backspace_on_empty_cancels() {
        let mut app = AppState::new(test_buffer(""), &Config::default());

        app.dispatch(Command::EnterCommandMode);
        assert_eq!(app.mode, Mode::Command);

        // CommandBackspace on empty -> returns to Mode::Normal
        app.dispatch(Command::CommandBackspace);
        assert_eq!(app.mode, Mode::Normal);

        app.dispatch(Command::EnterCommandMode);
        app.dispatch(Command::CommandPushChar('q'));
        let outcome = app.dispatch(Command::SubmitCommandLine);
        assert_eq!(outcome, DispatchOutcome::Quit);

        app.dispatch(Command::EnterCommandMode);
        app.dispatch(Command::CommandPushChar('x'));
        app.dispatch(Command::CancelCommandMode);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.command_input, "");
    }

    #[test]
    fn ex_edit_loads_file_resets_cursor_and_preserves_buffer_on_error() {
        let path = std::env::temp_dir().join("test_file.txt");
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(b"line1\nline2\n").unwrap();
        let path_str = path.to_str().unwrap();

        let mut app = AppState::new(test_buffer("initial"), &Config::default());
        // set cursor at (0, 2)
        app.cursor.line = 0;
        app.cursor.col = 2;

        app.dispatch(Command::ExecuteExCommand("e <missing>".to_string()));
        assert_eq!(app.buffer.line_str(0), "initial");
        assert!(matches!(
            app.message,
            Some(StatusMessage {
                kind: MessageKind::Error,
                ..
            })
        ));

        // Next Move(Left) clears transient message
        app.dispatch(Command::Move(Direction::Left));
        assert!(app.message.is_none());

        app.dispatch(Command::ExecuteExCommand(format!("e {}", path_str)));
        assert_eq!(app.buffer.line_str(0), "line1");
        assert_eq!(app.cursor.line, 0);
        assert_eq!(app.cursor.col, 0);
        assert_eq!(app.viewport.top_line, 0);
        assert_eq!(app.viewport.left_col, 0);
    }

    #[test]
    fn unknown_ex_command_sets_e492_error_and_returns_to_normal() {
        let mut app = AppState::new(test_buffer(""), &Config::default());
        app.dispatch(Command::EnterCommandMode);
        app.dispatch(Command::CommandPushChar('f'));
        app.dispatch(Command::CommandPushChar('o'));
        app.dispatch(Command::CommandPushChar('o'));
        app.dispatch(Command::SubmitCommandLine);

        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(
            app.message,
            Some(StatusMessage {
                kind: MessageKind::Error,
                text: "E492: Not a vix command: foo".to_string(),
            })
        );
    }

    #[test]
    fn ensure_cursor_visible_when_glyph_wider_than_viewport() {
        let mut app = AppState::new(test_buffer("\tabc"), &Config::default());
        app.dispatch(Command::SetViewportSize {
            width: 2,
            height: 10,
        });

        // moving into tab at col 0, width 4
        // start_col = 0, glyph_w = 4
        app.ensure_cursor_visible();
        assert_eq!(app.viewport.left_col, 0);

        // move to 'a' at col 1, start_col = 4, glyph_w = 1
        app.dispatch(Command::Move(Direction::Right));
        app.ensure_cursor_visible();
        assert_eq!(app.cursor.col, 1);
        assert!(app.viewport.left_col <= 4); // should be left_col = 3
    }
}
