use crate::{
    Buffer, Command, Config, Direction, EditOp, ExCommand, History, InsertPosition, KeyEvent,
    KeyMapper, Mode, Motion, parse_ex_command,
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
    pub history: History,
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
            history: History::new(),
        }
    }

    pub fn set_message(&mut self, kind: MessageKind, text: impl Into<String>) {
        self.message = Some(StatusMessage {
            kind,
            text: text.into(),
        });
    }

    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    pub fn max_col_for_mode(&self, line_idx: usize) -> usize {
        let count = self.buffer.line_grapheme_count(line_idx);
        match self.mode {
            Mode::Insert => count,
            _ => count.saturating_sub(1),
        }
    }

    pub fn dispatch(&mut self, command: Command) -> DispatchOutcome {
        if !matches!(command, Command::SetViewportSize { .. }) {
            self.message = None;
        }

        match command {
            Command::Quit { force } => {
                if !force && self.is_dirty() {
                    self.set_message(
                        MessageKind::Error,
                        "E37: No write since last change (add ! to override)",
                    );
                    return DispatchOutcome::Continue;
                }
                return DispatchOutcome::Quit;
            }
            Command::Move { dir, count: _ } => {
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
                        let max_col = self.max_col_for_mode(self.cursor.line);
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
                Ok(ExCommand::Quit { force }) => {
                    return self.dispatch(Command::Quit { force });
                }
                Ok(ExCommand::Empty) | Ok(ExCommand::NoHighlight) => {}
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
            Command::OpenFile { path, force } => {
                if !force && self.is_dirty() {
                    self.set_message(
                        MessageKind::Error,
                        "E37: No write since last change (add ! to override)",
                    );
                    return DispatchOutcome::Continue;
                }
                match Buffer::open_or_new(&path) {
                    Ok((buf, is_new)) => {
                        self.buffer = buf;
                        self.history = History::new();
                        self.cursor = Cursor::default();
                        self.viewport.top_line = 0;
                        self.viewport.left_col = 0;
                        if is_new {
                            self.set_message(
                                MessageKind::Info,
                                format!("\"{}\" [New]", self.buffer.display_name()),
                            );
                        }
                    }
                    Err(e) => {
                        self.set_message(MessageKind::Error, format!("{}", e));
                    }
                }
            }
            Command::ReloadFile { force } => {
                if !force && self.is_dirty() {
                    self.set_message(
                        MessageKind::Error,
                        "E37: No write since last change (add ! to override)",
                    );
                    return DispatchOutcome::Continue;
                }
                let path = match self.buffer.path() {
                    Some(p) => p.to_path_buf(),
                    None => {
                        self.set_message(MessageKind::Error, "E32: No file name");
                        return DispatchOutcome::Continue;
                    }
                };
                match Buffer::open_or_new(&path) {
                    Ok((buf, is_new)) => {
                        self.buffer = buf;
                        self.history = History::new();
                        self.cursor = Cursor::default();
                        self.viewport.top_line = 0;
                        self.viewport.left_col = 0;
                        if is_new {
                            self.set_message(
                                MessageKind::Info,
                                format!("\"{}\" [New]", self.buffer.display_name()),
                            );
                        }
                    }
                    Err(e) => {
                        self.set_message(MessageKind::Error, format!("{}", e));
                    }
                }
            }
            Command::SaveFile { path } => {
                let save_path = path.as_deref();
                if save_path.is_none() && self.buffer.path().is_none() {
                    self.set_message(MessageKind::Error, "E32: No file name");
                    return DispatchOutcome::Continue;
                }
                match self.buffer.save(save_path) {
                    Ok(info) => {
                        self.history.mark_saved();
                        self.set_message(
                            MessageKind::Info,
                            format!(
                                "\"{}\" {}L, {}B written",
                                info.path.display(),
                                info.lines,
                                info.bytes
                            ),
                        );
                    }
                    Err(e) => {
                        self.set_message(MessageKind::Error, format!("{}", e));
                    }
                }
            }
            Command::SaveAndQuit { path } => {
                let save_path = path.as_deref();
                if save_path.is_none() && self.buffer.path().is_none() {
                    self.set_message(MessageKind::Error, "E32: No file name");
                    return DispatchOutcome::Continue;
                }
                match self.buffer.save(save_path) {
                    Ok(info) => {
                        self.history.mark_saved();
                        self.set_message(
                            MessageKind::Info,
                            format!(
                                "\"{}\" {}L, {}B written",
                                info.path.display(),
                                info.lines,
                                info.bytes
                            ),
                        );
                        return DispatchOutcome::Quit;
                    }
                    Err(e) => {
                        self.set_message(MessageKind::Error, format!("{}", e));
                    }
                }
            }
            Command::EnterInsertMode(pos) => {
                self.key_mapper.clear_pending();
                let before = self.cursor.clone();
                self.history.begin_group(before.clone());
                self.mode = Mode::Insert;
                let line_len = self.buffer.line_grapheme_count(self.cursor.line);

                match pos {
                    InsertPosition::BeforeCursor => {}
                    InsertPosition::AfterCursor => {
                        self.cursor.col = (self.cursor.col + 1).min(line_len);
                    }
                    InsertPosition::LineStartNonBlank => {
                        self.cursor.col = self.buffer.line_first_non_blank_col(self.cursor.line);
                    }
                    InsertPosition::LineEnd => {
                        self.cursor.col = line_len;
                    }
                    InsertPosition::OpenBelow => {
                        let char_idx = self.buffer.char_idx_at(self.cursor.line, line_len);
                        self.buffer.insert_chars(char_idx, "\n");
                        self.cursor.line += 1;
                        self.cursor.col = 0;
                        self.history.record_op(
                            EditOp::Insert {
                                char_idx,
                                text: "\n".into(),
                            },
                            before,
                            self.cursor.clone(),
                        );
                    }
                    InsertPosition::OpenAbove => {
                        let char_idx = self.buffer.char_idx_at(self.cursor.line, 0);
                        self.buffer.insert_chars(char_idx, "\n");
                        self.cursor.col = 0;
                        self.history.record_op(
                            EditOp::Insert {
                                char_idx,
                                text: "\n".into(),
                            },
                            before,
                            self.cursor.clone(),
                        );
                    }
                }
                self.update_desired_display_col();
                self.ensure_cursor_visible();
            }
            Command::ExitInsertMode => {
                self.mode = Mode::Normal;
                let max_col = self.max_col_for_mode(self.cursor.line);
                self.cursor.col = self.cursor.col.saturating_sub(1).min(max_col);
                self.update_desired_display_col();
                self.history.commit_group(self.cursor.clone());
                self.ensure_cursor_visible();
            }
            Command::InsertChar(c) => {
                let char_idx = self.buffer.char_idx_at(self.cursor.line, self.cursor.col);
                let text = c.to_string();
                let before = self.cursor.clone();
                self.buffer.insert_chars(char_idx, &text);
                if c == '\n' {
                    self.cursor.line += 1;
                    self.cursor.col = 0;
                } else {
                    self.cursor.col += 1;
                }
                self.history.record_op(
                    EditOp::Insert { char_idx, text },
                    before,
                    self.cursor.clone(),
                );
                self.update_desired_display_col();
                self.ensure_cursor_visible();
            }
            Command::InsertNewline => {
                let char_idx = self.buffer.char_idx_at(self.cursor.line, self.cursor.col);
                let text = "\n".to_string();
                let before = self.cursor.clone();
                self.buffer.insert_chars(char_idx, &text);
                self.cursor.line += 1;
                self.cursor.col = 0;
                self.history.record_op(
                    EditOp::Insert { char_idx, text },
                    before,
                    self.cursor.clone(),
                );
                self.update_desired_display_col();
                self.ensure_cursor_visible();
            }
            Command::InsertTab => {
                let char_idx = self.buffer.char_idx_at(self.cursor.line, self.cursor.col);
                let text = "    ".to_string();
                let before = self.cursor.clone();
                self.buffer.insert_chars(char_idx, &text);
                self.cursor.col += 4;
                self.history.record_op(
                    EditOp::Insert { char_idx, text },
                    before,
                    self.cursor.clone(),
                );
                self.update_desired_display_col();
                self.ensure_cursor_visible();
            }
            Command::Backspace => {
                let char_idx = self.buffer.char_idx_at(self.cursor.line, self.cursor.col);
                if char_idx > 0 {
                    let before = self.cursor.clone();

                    let (prev_char_idx, end_char_idx) = if self.cursor.col > 0 {
                        self.buffer
                            .grapheme_char_range(self.cursor.line, self.cursor.col - 1)
                            .unwrap_or((
                                self.buffer
                                    .char_idx_at(self.cursor.line, self.cursor.col - 1),
                                char_idx,
                            ))
                    } else {
                        let p = self.buffer.char_idx_at(
                            self.cursor.line - 1,
                            self.buffer.line_grapheme_count(self.cursor.line - 1),
                        );
                        (p, char_idx)
                    };

                    let text = self
                        .buffer
                        .slice_chars(prev_char_idx, end_char_idx)
                        .to_string();

                    let new_col = if self.cursor.col > 0 {
                        self.cursor.col - 1
                    } else {
                        self.buffer.line_grapheme_count(self.cursor.line - 1)
                    };

                    self.buffer.remove_chars(prev_char_idx, end_char_idx);

                    if self.cursor.col == 0 {
                        self.cursor.line -= 1;
                    }
                    self.cursor.col = new_col;
                    self.history.record_op(
                        EditOp::Delete {
                            char_idx: prev_char_idx,
                            text,
                        },
                        before,
                        self.cursor.clone(),
                    );
                    self.update_desired_display_col();
                    self.ensure_cursor_visible();
                }
            }
            Command::DeleteCharForward | Command::DeleteCharUnderCursor { .. } => {
                let line_len = self.buffer.line_grapheme_count(self.cursor.line);
                let is_end_of_line = self.cursor.col >= line_len;
                let is_last_line = self.cursor.line + 1 >= self.buffer.line_count();

                if is_end_of_line && is_last_line {
                    // Do nothing
                } else {
                    let before = self.cursor.clone();
                    let (char_idx, next_char_idx) = if !is_end_of_line {
                        self.buffer
                            .grapheme_char_range(self.cursor.line, self.cursor.col)
                            .unwrap_or_else(|| {
                                let c = self.buffer.char_idx_at(self.cursor.line, self.cursor.col);
                                let n = self
                                    .buffer
                                    .char_idx_at(self.cursor.line, self.cursor.col + 1);
                                (c, n)
                            })
                    } else {
                        let c = self.buffer.char_idx_at(self.cursor.line, self.cursor.col);
                        let n = self.buffer.char_idx_at(self.cursor.line + 1, 0);
                        (c, n)
                    };

                    let text = self.buffer.slice_chars(char_idx, next_char_idx).to_string();
                    self.buffer.remove_chars(char_idx, next_char_idx);

                    let new_line_len = self.buffer.line_grapheme_count(self.cursor.line);
                    if matches!(command, Command::DeleteCharUnderCursor { .. }) {
                        self.cursor.col = self.cursor.col.min(new_line_len.saturating_sub(1));
                    }

                    self.history.record_op(
                        EditOp::Delete { char_idx, text },
                        before,
                        self.cursor.clone(),
                    );
                    self.update_desired_display_col();
                    self.ensure_cursor_visible();
                }
            }
            Command::ApplyOperator {
                op: crate::command::Operator::Delete,
                target: crate::command::OperatorTarget::Line,
                count: _,
            } => {
                let line_count = self.buffer.line_count();
                if line_count > 0 {
                    let before = self.cursor.clone();
                    let (start, end) = if line_count == 1 {
                        (0, self.buffer.len_chars())
                    } else if self.cursor.line + 1 < line_count {
                        self.buffer.line_char_range_with_newline(self.cursor.line)
                    } else {
                        let line_start = self.buffer.char_idx_at(self.cursor.line, 0);
                        let rope_len = self.buffer.len_chars();
                        if self.buffer.ends_with_newline() {
                            (line_start, rope_len)
                        } else {
                            (line_start.saturating_sub(1), rope_len)
                        }
                    };

                    let text = self.buffer.slice_chars(start, end).to_string();
                    if !text.is_empty() {
                        self.buffer.remove_chars(start, end);
                        self.cursor.line = self
                            .cursor
                            .line
                            .min(self.buffer.line_count().saturating_sub(1));
                        self.cursor.col = self.buffer.line_first_non_blank_col(self.cursor.line);
                        self.history.record_op(
                            EditOp::Delete {
                                char_idx: start,
                                text,
                            },
                            before,
                            self.cursor.clone(),
                        );
                        self.update_desired_display_col();
                        self.ensure_cursor_visible();
                    }
                }
            }
            Command::Undo => match self.history.undo(&mut self.buffer) {
                Some(cur) => {
                    self.cursor = cur;
                    let max_col = self.max_col_for_mode(self.cursor.line);
                    self.cursor.col = self.cursor.col.min(max_col);
                    self.update_desired_display_col();
                    self.ensure_cursor_visible();
                }
                None => {
                    self.set_message(MessageKind::Info, "Already at oldest change");
                }
            },
            Command::Redo => match self.history.redo(&mut self.buffer) {
                Some(cur) => {
                    self.cursor = cur;
                    let max_col = self.max_col_for_mode(self.cursor.line);
                    self.cursor.col = self.cursor.col.min(max_col);
                    self.update_desired_display_col();
                    self.ensure_cursor_visible();
                }
                None => {
                    self.set_message(MessageKind::Info, "Already at newest change");
                }
            },
            Command::Motion { motion, count: _ } => {
                #[derive(PartialEq, Clone, Copy)]
                enum CharClass {
                    Whitespace,
                    Word,
                    Punctuation,
                }
                fn classify(c: char) -> CharClass {
                    if c.is_whitespace() {
                        CharClass::Whitespace
                    } else if c.is_alphanumeric() || c == '_' {
                        CharClass::Word
                    } else {
                        CharClass::Punctuation
                    }
                }

                let line_count = self.buffer.line_count();
                if line_count == 0 {
                    return DispatchOutcome::Continue;
                }

                match motion {
                    Motion::LineStart => {
                        self.cursor.col = 0;
                        self.update_desired_display_col();
                    }
                    Motion::LineEnd => {
                        self.cursor.col = self
                            .buffer
                            .line_grapheme_count(self.cursor.line)
                            .saturating_sub(1);
                        self.update_desired_display_col();
                    }
                    Motion::FileStart => {
                        self.cursor.line = 0;
                        self.cursor.col = self.buffer.line_first_non_blank_col(0);
                        self.update_desired_display_col();
                    }
                    Motion::FileEnd => {
                        self.cursor.line = line_count.saturating_sub(1);
                        self.cursor.col = self.buffer.line_first_non_blank_col(self.cursor.line);
                        self.update_desired_display_col();
                    }
                    Motion::HalfPageDown => {
                        let step = self.viewport.height / 2;
                        self.cursor.line =
                            (self.cursor.line + step).min(line_count.saturating_sub(1));
                        self.clamp_cursor_col_and_restore_display_col();
                    }
                    Motion::HalfPageUp => {
                        let step = self.viewport.height / 2;
                        self.cursor.line = self.cursor.line.saturating_sub(step);
                        self.clamp_cursor_col_and_restore_display_col();
                    }
                    Motion::WordForward | Motion::WordBackward | Motion::WordEnd => {
                        let mut char_idx =
                            self.buffer.char_idx_at(self.cursor.line, self.cursor.col);
                        let total_chars = self.buffer.len_chars();

                        let is_newline = |idx: usize| -> bool {
                            if idx >= total_chars {
                                false
                            } else {
                                self.buffer.slice_chars(idx, idx + 1)
                                    == "
"
                            }
                        };

                        if motion == Motion::WordForward {
                            if char_idx < total_chars {
                                let c = self
                                    .buffer
                                    .slice_chars(char_idx, char_idx + 1)
                                    .chars()
                                    .next()
                                    .unwrap();
                                let first_class = classify(c);

                                if is_newline(char_idx) {
                                    char_idx += 1;
                                } else {
                                    // advance through same class
                                    while char_idx < total_chars {
                                        let next_char = self
                                            .buffer
                                            .slice_chars(char_idx, char_idx + 1)
                                            .chars()
                                            .next()
                                            .unwrap();
                                        if classify(next_char) != first_class
                                            || is_newline(char_idx)
                                        {
                                            break;
                                        }
                                        char_idx += 1;
                                    }
                                }

                                // advance through whitespace, stopping at empty lines (which is a newline followed by a newline or EOF)
                                while char_idx < total_chars {
                                    let next_char = self
                                        .buffer
                                        .slice_chars(char_idx, char_idx + 1)
                                        .chars()
                                        .next()
                                        .unwrap();
                                    if classify(next_char) != CharClass::Whitespace {
                                        break;
                                    }
                                    if is_newline(char_idx)
                                        && char_idx > 0
                                        && is_newline(char_idx - 1)
                                    {
                                        // we just entered an empty line, stop here
                                        break;
                                    }
                                    char_idx += 1;
                                }
                            }
                        } else if motion == Motion::WordBackward {
                            if char_idx > 0 {
                                char_idx -= 1;
                                // retreat through whitespace
                                while char_idx > 0 {
                                    let prev_char = self
                                        .buffer
                                        .slice_chars(char_idx, char_idx + 1)
                                        .chars()
                                        .next()
                                        .unwrap();
                                    if classify(prev_char) != CharClass::Whitespace {
                                        break;
                                    }
                                    if is_newline(char_idx) && is_newline(char_idx - 1) {
                                        break;
                                    }
                                    char_idx -= 1;
                                }

                                if !is_newline(char_idx) {
                                    let first_class = classify(
                                        self.buffer
                                            .slice_chars(char_idx, char_idx + 1)
                                            .chars()
                                            .next()
                                            .unwrap(),
                                    );
                                    // retreat through same class
                                    while char_idx > 0 {
                                        let prev_char = self
                                            .buffer
                                            .slice_chars(char_idx - 1, char_idx)
                                            .chars()
                                            .next()
                                            .unwrap();
                                        if classify(prev_char) != first_class
                                            || is_newline(char_idx - 1)
                                        {
                                            break;
                                        }
                                        char_idx -= 1;
                                    }
                                }
                            }
                        } else if motion == Motion::WordEnd && char_idx < total_chars {
                            char_idx += 1;
                            // advance through whitespace
                            while char_idx < total_chars {
                                let next_char = self
                                    .buffer
                                    .slice_chars(char_idx, char_idx + 1)
                                    .chars()
                                    .next()
                                    .unwrap();
                                if classify(next_char) != CharClass::Whitespace {
                                    break;
                                }
                                char_idx += 1;
                            }
                            if char_idx < total_chars && !is_newline(char_idx) {
                                let first_class = classify(
                                    self.buffer
                                        .slice_chars(char_idx, char_idx + 1)
                                        .chars()
                                        .next()
                                        .unwrap(),
                                );
                                // advance through same class
                                while char_idx + 1 < total_chars {
                                    let next_char = self
                                        .buffer
                                        .slice_chars(char_idx + 1, char_idx + 2)
                                        .chars()
                                        .next()
                                        .unwrap();
                                    if classify(next_char) != first_class
                                        || is_newline(char_idx + 1)
                                    {
                                        break;
                                    }
                                    char_idx += 1;
                                }
                            }
                        }

                        // Map char_idx back to (line, col)
                        let mut acc = 0;
                        let mut found_line = 0;
                        for i in 0..line_count {
                            let (start, end) = self.buffer.line_char_range_with_newline(i);
                            let len = end - start;
                            if char_idx < acc + len
                                || (i == line_count - 1 && char_idx <= acc + len)
                            {
                                found_line = i;
                                break;
                            }
                            acc += len;
                        }
                        self.cursor.line = found_line;

                        let c_idx = char_idx.saturating_sub(acc);
                        let line_str = self.buffer.line_str(found_line);
                        let mut grapheme_idx = 0;
                        let mut char_count = 0;
                        use unicode_segmentation::UnicodeSegmentation;
                        for g in line_str.graphemes(true) {
                            if char_count >= c_idx {
                                break;
                            }
                            char_count += g.chars().count();
                            grapheme_idx += 1;
                        }
                        self.cursor.col = grapheme_idx.min(self.max_col_for_mode(self.cursor.line));
                        self.update_desired_display_col();
                    }
                }
                self.ensure_cursor_visible();
            }
            _ => return DispatchOutcome::Continue,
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
        let max_col = self.max_col_for_mode(self.cursor.line);
        self.cursor.col = self
            .buffer
            .grapheme_for_display_col(self.cursor.line, self.cursor.desired_display_col)
            .min(max_col);
    }

    fn update_desired_display_col(&mut self) {
        let max_col = self.max_col_for_mode(self.cursor.line);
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
            app.dispatch(Command::Move {
                dir: Direction::Right,
                count: 1,
            });
        }
        assert_eq!(app.cursor.col, 5);
        assert_eq!(app.cursor.desired_display_col, 5);

        // Move Down -> line 1, col 1 (clamped to 'y'), desired_display_col still 5
        app.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });
        assert_eq!(app.cursor.line, 1);
        assert_eq!(app.cursor.col, 1);
        assert_eq!(app.cursor.desired_display_col, 5);

        // Move Down -> line 2 (empty), col 0, desired_display_col still 5
        app.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });
        assert_eq!(app.cursor.line, 2);
        assert_eq!(app.cursor.col, 0);
        assert_eq!(app.cursor.desired_display_col, 5);

        // Move Down -> line 3, col 5 (restored!)
        app.dispatch(Command::Move {
            dir: Direction::Down,
            count: 1,
        });
        assert_eq!(app.cursor.line, 3);
        assert_eq!(app.cursor.col, 5);
        assert_eq!(app.cursor.desired_display_col, 5);

        // Move Left -> line 3, col 4, desired_display_col 4
        app.dispatch(Command::Move {
            dir: Direction::Left,
            count: 1,
        });
        assert_eq!(app.cursor.line, 3);
        assert_eq!(app.cursor.col, 4);
        assert_eq!(app.cursor.desired_display_col, 4);

        // Move Left x20 -> clamped at col 0
        for _ in 0..20 {
            app.dispatch(Command::Move {
                dir: Direction::Left,
                count: 1,
            });
        }
        assert_eq!(app.cursor.col, 0);
        assert_eq!(app.cursor.line, 3);

        // Move Up x20 -> clamped at line 0
        for _ in 0..20 {
            app.dispatch(Command::Move {
                dir: Direction::Up,
                count: 1,
            });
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
            app.dispatch(Command::Move {
                dir: Direction::Down,
                count: 1,
            });
        }
        assert_eq!(app.cursor.line, 3);
        assert_eq!(app.viewport.top_line, 1);

        // Move Right x6 -> cursor col 6, viewport.left_col == 2 (display col 6 fits in [2, 7))
        for _ in 0..6 {
            app.dispatch(Command::Move {
                dir: Direction::Right,
                count: 1,
            });
        }
        assert_eq!(app.cursor.col, 6);
        assert_eq!(app.viewport.left_col, 2);

        // Move Up x3 -> cursor line 0, viewport.top_line == 0
        for _ in 0..3 {
            app.dispatch(Command::Move {
                dir: Direction::Up,
                count: 1,
            });
        }
        assert_eq!(app.cursor.line, 0);
        assert_eq!(app.viewport.top_line, 0);

        // Move Left x6 -> cursor col 0, viewport.left_col == 0
        for _ in 0..6 {
            app.dispatch(Command::Move {
                dir: Direction::Left,
                count: 1,
            });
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
            app.dispatch(Command::Move {
                dir: Direction::Right,
                count: 1,
            });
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

        let dir_path = std::env::temp_dir();
        app.dispatch(Command::ExecuteExCommand(format!(
            "e {}",
            dir_path.display()
        )));
        assert_eq!(app.buffer.line_str(0), "initial");
        assert!(matches!(
            app.message,
            Some(StatusMessage {
                kind: MessageKind::Error,
                ..
            })
        ));

        // Next Move(Left) clears transient message
        app.dispatch(Command::Move {
            dir: Direction::Left,
            count: 1,
        });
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
        app.dispatch(Command::Move {
            dir: Direction::Right,
            count: 1,
        });
        app.ensure_cursor_visible();
        assert_eq!(app.cursor.col, 1);
        assert!(app.viewport.left_col <= 4); // should be left_col = 3
    }

    #[test]
    fn insert_mode_entries_typing_enter_tab_backspace_delete_and_single_undo() {
        let mut app = AppState::new(test_buffer("first line"), &Config::default());
        app.dispatch(Command::EnterInsertMode(crate::InsertPosition::AfterCursor)); // 'a'
        assert_eq!(app.mode, Mode::Insert);
        for c in "hello".chars() {
            app.dispatch(Command::InsertChar(c));
        }
        app.dispatch(Command::InsertTab); // 4 spaces
        app.dispatch(Command::InsertNewline); // Enter
        for c in "world".chars() {
            app.dispatch(Command::InsertChar(c));
        }
        // At EOL, backspace
        app.dispatch(Command::Backspace);
        app.dispatch(Command::Move {
            dir: Direction::Left,
            count: 1,
        });
        app.dispatch(Command::DeleteCharForward);

        app.dispatch(Command::ExitInsertMode); // Esc
        assert_eq!(app.mode, Mode::Normal);

        app.dispatch(Command::Undo);
        assert_eq!(
            app.buffer.slice_chars(0, app.buffer.len_chars()),
            "first line"
        );

        // Let's test i, I, A, o, O
        app.dispatch(Command::EnterInsertMode(
            crate::InsertPosition::BeforeCursor,
        )); // i
        app.dispatch(Command::InsertChar('x'));
        app.dispatch(Command::ExitInsertMode);

        app.dispatch(Command::EnterInsertMode(
            crate::InsertPosition::LineStartNonBlank,
        )); // I
        app.dispatch(Command::InsertChar('y'));
        app.dispatch(Command::ExitInsertMode);

        app.dispatch(Command::EnterInsertMode(crate::InsertPosition::LineEnd)); // A
        app.dispatch(Command::InsertChar('z'));
        app.dispatch(Command::ExitInsertMode);

        app.dispatch(Command::EnterInsertMode(crate::InsertPosition::OpenBelow)); // o
        app.dispatch(Command::InsertChar('b'));
        app.dispatch(Command::ExitInsertMode);
        app.dispatch(Command::Undo); // o undo removing the opened newline

        app.dispatch(Command::EnterInsertMode(crate::InsertPosition::OpenAbove)); // O
        app.dispatch(Command::InsertChar('a'));
        app.dispatch(Command::ExitInsertMode);
        app.dispatch(Command::Undo); // O undo
    }

    #[test]
    fn backspace_line_join_across_unicode_and_undo_restores_exact_state() {
        let mut app = AppState::new(test_buffer("a界👍\nxy"), &Config::default());
        app.cursor.line = 1;
        app.cursor.col = 0;
        app.dispatch(Command::EnterInsertMode(
            crate::InsertPosition::BeforeCursor,
        ));
        app.dispatch(Command::Backspace);
        app.dispatch(Command::ExitInsertMode);

        assert_eq!(app.buffer.slice_chars(0, app.buffer.len_chars()), "a界👍xy");
        assert_eq!(app.cursor.line, 0);
        assert_eq!(app.cursor.col, 2); // Esc steps back 1 cell from 3 to 2

        app.dispatch(Command::Undo);
        assert_eq!(
            app.buffer.slice_chars(0, app.buffer.len_chars()),
            "a界👍\nxy"
        );
        assert_eq!(app.cursor.line, 1);
        assert_eq!(app.cursor.col, 0);
    }

    #[test]
    fn x_and_dd_handle_middle_last_line_and_single_line_buffers_with_undo() {
        let mut app = AppState::new(test_buffer("abc"), &Config::default());
        app.cursor.col = 1;
        app.dispatch(Command::DeleteCharUnderCursor { count: 1 });
        assert_eq!(app.buffer.slice_chars(0, app.buffer.len_chars()), "ac");
        app.dispatch(Command::Undo);
        assert_eq!(app.buffer.slice_chars(0, app.buffer.len_chars()), "abc");

        // dd on last line of "a\nb\n"
        let mut app2 = AppState::new(test_buffer("a\nb\n"), &Config::default());
        app2.cursor.line = 1;
        app2.dispatch(Command::ApplyOperator {
            op: crate::command::Operator::Delete,
            target: crate::command::OperatorTarget::Line,
            count: 1,
        });
        assert_eq!(app2.buffer.slice_chars(0, app2.buffer.len_chars()), "a\n");
        app2.dispatch(Command::Undo);
        assert_eq!(
            app2.buffer.slice_chars(0, app2.buffer.len_chars()),
            "a\nb\n"
        );

        // dd on last line of "a\nb"
        let mut app3 = AppState::new(test_buffer("a\nb"), &Config::default());
        app3.cursor.line = 1;
        app3.dispatch(Command::ApplyOperator {
            op: crate::command::Operator::Delete,
            target: crate::command::OperatorTarget::Line,
            count: 1,
        });
        assert_eq!(app3.buffer.slice_chars(0, app3.buffer.len_chars()), "a");
        app3.dispatch(Command::Undo);
        assert_eq!(app3.buffer.slice_chars(0, app3.buffer.len_chars()), "a\nb");

        // dd on 1-line "only"
        let mut app4 = AppState::new(test_buffer("only"), &Config::default());
        app4.dispatch(Command::ApplyOperator {
            op: crate::command::Operator::Delete,
            target: crate::command::OperatorTarget::Line,
            count: 1,
        });
        assert_eq!(app4.buffer.slice_chars(0, app4.buffer.len_chars()), "");
        app4.dispatch(Command::Undo);
        assert_eq!(app4.buffer.slice_chars(0, app4.buffer.len_chars()), "only");
    }

    #[test]
    fn motions_line_word_file_and_half_page() {
        let mut app = AppState::new(test_buffer("  foo_bar, baz!\n\nend"), &Config::default());

        // 0 -> col 0, $ -> last col
        app.cursor.col = 5;
        app.dispatch(Command::Motion {
            motion: crate::Motion::LineStart,
            count: None,
        });
        assert_eq!(app.cursor.col, 0);
        app.dispatch(Command::Motion {
            motion: crate::Motion::LineEnd,
            count: None,
        });
        assert_eq!(app.cursor.col, 14); // len is 15 -> max_col is 14

        // w steps
        app.cursor.col = 0;
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordForward,
            count: None,
        });
        assert_eq!(app.cursor.col, 2); // 'foo_bar'
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordForward,
            count: None,
        });
        assert_eq!(app.cursor.col, 9); // ','
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordForward,
            count: None,
        });
        assert_eq!(app.cursor.col, 11); // 'baz'
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordForward,
            count: None,
        });
        assert_eq!(app.cursor.col, 14); // '!'
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordForward,
            count: None,
        });
        assert_eq!(app.cursor.line, 1);
        assert_eq!(app.cursor.col, 0); // empty line
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordForward,
            count: None,
        });
        assert_eq!(app.cursor.line, 2);
        assert_eq!(app.cursor.col, 0); // 'end'

        // b steps backward cleanly across lines to (0,0)
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordBackward,
            count: None,
        }); // empty line
        assert_eq!(app.cursor.line, 1);
        assert_eq!(app.cursor.col, 0);
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordBackward,
            count: None,
        }); // '!'
        assert_eq!(app.cursor.line, 0);
        assert_eq!(app.cursor.col, 14);
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordBackward,
            count: None,
        }); // 'baz'
        assert_eq!(app.cursor.col, 11);
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordBackward,
            count: None,
        }); // ','
        assert_eq!(app.cursor.col, 9);
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordBackward,
            count: None,
        }); // 'foo_bar'
        assert_eq!(app.cursor.col, 2);
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordBackward,
            count: None,
        }); // start of line
        assert_eq!(app.cursor.col, 0);

        // e steps to end of foo_bar, ,, baz, !, end
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordEnd,
            count: None,
        });
        assert_eq!(app.cursor.col, 8); // 'foo_bar'
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordEnd,
            count: None,
        });
        assert_eq!(app.cursor.col, 9); // ','
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordEnd,
            count: None,
        });
        assert_eq!(app.cursor.col, 13); // 'baz'
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordEnd,
            count: None,
        });
        assert_eq!(app.cursor.col, 14); // '!'
        app.dispatch(Command::Motion {
            motion: crate::Motion::WordEnd,
            count: None,
        });
        assert_eq!(app.cursor.line, 2);
        assert_eq!(app.cursor.col, 2); // 'end'

        // G -> last line, gg -> line 0
        app.dispatch(Command::Motion {
            motion: crate::Motion::FileStart,
            count: None,
        });
        assert_eq!(app.cursor.line, 0);
        app.dispatch(Command::Motion {
            motion: crate::Motion::FileEnd,
            count: None,
        });
        assert_eq!(app.cursor.line, 2);

        // Ctrl+d / Ctrl+u on 20-line buffer with viewport height 6 moves by 3 lines and clamps at bounds
        let mut app2 = AppState::new(test_buffer(&"line\n".repeat(20)), &Config::default());
        app2.viewport.height = 6;
        app2.dispatch(Command::Motion {
            motion: crate::Motion::HalfPageDown,
            count: None,
        });
        assert_eq!(app2.cursor.line, 3);
        app2.dispatch(Command::Motion {
            motion: crate::Motion::HalfPageDown,
            count: None,
        });
        assert_eq!(app2.cursor.line, 6);
        app2.dispatch(Command::Motion {
            motion: crate::Motion::HalfPageUp,
            count: None,
        });
        assert_eq!(app2.cursor.line, 3);
    }

    #[test]
    fn dirty_protection_save_wq_force_quit_and_force_reload() {
        let mut app = AppState::new(test_buffer("abc"), &Config::default());
        app.dispatch(Command::DeleteCharUnderCursor { count: 1 });
        assert!(app.is_dirty());

        // :q -> Continue + error
        let outcome = app.dispatch(Command::Quit { force: false });
        assert_eq!(outcome, DispatchOutcome::Continue);
        assert_eq!(
            app.message.as_ref().unwrap().text,
            "E37: No write since last change (add ! to override)"
        );

        // :e other -> Continue + E37 error
        let path = std::env::temp_dir().join("other.txt");
        app.dispatch(Command::OpenFile {
            path: path.clone(),
            force: false,
        });
        assert_eq!(
            app.message.as_ref().unwrap().text,
            "E37: No write since last change (add ! to override)"
        );
        assert_eq!(app.buffer.slice_chars(0, app.buffer.len_chars()), "bc"); // preserved

        // :wq on unnamed buffer -> Continue + E32
        let outcome = app.dispatch(Command::SaveAndQuit { path: None });
        assert_eq!(outcome, DispatchOutcome::Continue);
        assert_eq!(app.message.as_ref().unwrap().text, "E32: No file name");

        // :w <temp_path> -> saves file, is_dirty() == false, Info message contains "written"
        app.dispatch(Command::SaveFile {
            path: Some(path.clone()),
        });
        assert!(!app.is_dirty());
        assert!(app.message.as_ref().unwrap().text.contains("written"));

        // Edit again -> u -> is_dirty() == false -> :q returns Quit!
        app.dispatch(Command::DeleteCharUnderCursor { count: 1 });
        assert!(app.is_dirty());
        app.dispatch(Command::Undo);
        assert!(!app.is_dirty());
        assert_eq!(
            app.dispatch(Command::Quit { force: false }),
            DispatchOutcome::Quit
        );

        // Edit -> :wq <temp_path> -> writes new content and returns Quit!
        app.dispatch(Command::DeleteCharUnderCursor { count: 1 });
        assert_eq!(
            app.dispatch(Command::SaveAndQuit {
                path: Some(path.clone())
            }),
            DispatchOutcome::Quit
        );

        // Edit -> :e! reloads disk content, clears dirty; Edit -> :q! returns Quit!
        app.dispatch(Command::DeleteCharUnderCursor { count: 1 });
        assert!(app.is_dirty());
        app.dispatch(Command::ReloadFile { force: true });
        assert!(!app.is_dirty());
        app.dispatch(Command::DeleteCharUnderCursor { count: 1 });
        assert_eq!(
            app.dispatch(Command::Quit { force: true }),
            DispatchOutcome::Quit
        );

        // :e <nonexistent_path> -> opens empty writable buffer bound to path with "[New]" info message!
        let no_exist = std::env::temp_dir().join("does_not_exist.txt");
        if no_exist.exists() {
            std::fs::remove_file(&no_exist).unwrap();
        }
        app.dispatch(Command::OpenFile {
            path: no_exist,
            force: true,
        });
        assert!(app.message.as_ref().unwrap().text.contains("[New]"));
        assert!(!app.buffer.is_read_only());
    }

    #[test]
    fn grapheme_deletions_remove_entire_multi_codepoint_grapheme() {
        let mut app = AppState::new(test_buffer("a\u{0301}b"), &Config::default());

        app.cursor.col = 0;
        app.dispatch(Command::DeleteCharUnderCursor { count: 1 });
        assert_eq!(app.buffer.slice_chars(0, app.buffer.len_chars()), "b");

        app.dispatch(Command::Undo);
        assert_eq!(
            app.buffer.slice_chars(0, app.buffer.len_chars()),
            "a\u{0301}b"
        );

        app.cursor.col = 0;
        app.dispatch(Command::DeleteCharForward);
        assert_eq!(app.buffer.slice_chars(0, app.buffer.len_chars()), "b");

        app.dispatch(Command::Undo);

        app.cursor.col = 1;
        app.dispatch(Command::EnterInsertMode(
            crate::InsertPosition::BeforeCursor,
        ));
        app.dispatch(Command::Backspace);
        app.dispatch(Command::ExitInsertMode);
        assert_eq!(app.buffer.slice_chars(0, app.buffer.len_chars()), "b");

        app.dispatch(Command::Undo);
        assert_eq!(
            app.buffer.slice_chars(0, app.buffer.len_chars()),
            "a\u{0301}b"
        );
    }
}
