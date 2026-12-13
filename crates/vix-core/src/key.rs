#![allow(unused_imports)]
use crate::command::{
    Command, Direction, InsertPosition, Motion, Operator, OperatorTarget, VisualKind,
};
use serde::{Deserialize, Serialize};

/// Editor interaction modes.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    VisualLine,
    Command,
    Search,
}

/// Logical key codes independent of terminal encoding.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum KeyCode {
    Char(char),
    Enter,
    Esc,
    Backspace,
    Delete,
    Tab,
    Left,
    Right,
    Up,
    Down,
    F(u8),
}

/// Modifier keys state.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Hash)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub super_key: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        shift: false,
        ctrl: false,
        alt: false,
        super_key: false,
    };
    pub const SHIFT: Self = Self {
        shift: true,
        ctrl: false,
        alt: false,
        super_key: false,
    };
    pub const CTRL: Self = Self {
        shift: false,
        ctrl: true,
        alt: false,
        super_key: false,
    };
    pub const ALT: Self = Self {
        shift: false,
        ctrl: false,
        alt: true,
        super_key: false,
    };
    pub const SUPER: Self = Self {
        shift: false,
        ctrl: false,
        alt: false,
        super_key: true,
    };

    pub fn has_non_shift(self) -> bool {
        self.ctrl || self.alt || self.super_key
    }
}

/// A keyboard event with key code and modifiers.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub modifiers: Modifiers,
}

impl KeyEvent {
    pub fn new(code: KeyCode, modifiers: Modifiers) -> Self {
        Self { code, modifiers }
    }

    pub fn plain(code: KeyCode) -> Self {
        Self {
            code,
            modifiers: Modifiers::NONE,
        }
    }
}

/// Translates modal key events into canonical commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyMapper {
    leader: char,
    pre_count: Option<usize>,
    pending_op: Option<crate::command::Operator>,
    post_count: Option<usize>,
    pending_prefix: Option<char>,
    pending_display: String,
}

impl KeyMapper {
    pub fn new(leader: char) -> Self {
        Self {
            leader,
            pre_count: None,
            pending_op: None,
            post_count: None,
            pending_prefix: None,
            pending_display: String::new(),
        }
    }

    pub fn leader(&self) -> char {
        self.leader
    }

    pub fn pending_keys(&self) -> Option<&str> {
        if self.pending_display.is_empty() {
            None
        } else {
            Some(&self.pending_display)
        }
    }

    pub fn clear_pending(&mut self) {
        self.pre_count = None;
        self.pending_op = None;
        self.post_count = None;
        self.pending_prefix = None;
        self.refresh_display();
    }

    fn refresh_display(&mut self) {
        use std::fmt::Write;
        self.pending_display.clear();
        if let Some(c) = self.pre_count {
            write!(&mut self.pending_display, "{}", c).unwrap();
        }
        if let Some(op) = self.pending_op {
            let ch = match op {
                crate::command::Operator::Delete => 'd',
                crate::command::Operator::Change => 'c',
                crate::command::Operator::Yank => 'y',
            };
            self.pending_display.push(ch);
        }
        if let Some(c) = self.post_count {
            write!(&mut self.pending_display, "{}", c).unwrap();
        }
        if let Some(p) = self.pending_prefix {
            self.pending_display.push(p);
        }
    }

    fn push_digit(&mut self, d: usize) {
        if self.pending_op.is_none() {
            let cur = self.pre_count.unwrap_or(0);
            self.pre_count = Some(
                cur.saturating_mul(10)
                    .saturating_add(d)
                    .min(crate::command::MAX_COUNT),
            );
        } else {
            let cur = self.post_count.unwrap_or(0);
            self.post_count = Some(
                cur.saturating_mul(10)
                    .saturating_add(d)
                    .min(crate::command::MAX_COUNT),
            );
        }
        self.refresh_display();
    }

    fn total_count(&self) -> Option<usize> {
        match (self.pre_count, self.post_count) {
            (None, None) => None,
            (Some(c), None) | (None, Some(c)) => Some(c),
            (Some(c1), Some(c2)) => Some(c1.saturating_mul(c2).min(crate::command::MAX_COUNT)),
        }
    }

    fn take_count(&mut self) -> usize {
        self.total_count().unwrap_or(1)
    }

    pub fn map(&mut self, mode: Mode, event: KeyEvent) -> Option<crate::command::Command> {
        use crate::command::{
            Command, Direction, InsertPosition, Motion, Operator, OperatorTarget, VisualKind,
        };
        use crate::search::SearchDirection;

        match mode {
            Mode::Insert | Mode::Command | Mode::Search => {
                self.clear_pending();
            }
            _ => {}
        }

        match mode {
            Mode::Insert => {
                if event.modifiers.has_non_shift() {
                    return None;
                }
                match event.code {
                    KeyCode::Esc => Some(Command::ExitInsertMode),
                    KeyCode::Backspace => Some(Command::Backspace),
                    KeyCode::Delete => Some(Command::DeleteCharForward),
                    KeyCode::Enter => Some(Command::InsertNewline),
                    KeyCode::Tab => Some(Command::InsertTab),
                    KeyCode::Char(c) => Some(Command::InsertChar(c)),
                    KeyCode::Left => Some(Command::Move {
                        dir: Direction::Left,
                        count: 1,
                    }),
                    KeyCode::Right => Some(Command::Move {
                        dir: Direction::Right,
                        count: 1,
                    }),
                    KeyCode::Up => Some(Command::Move {
                        dir: Direction::Up,
                        count: 1,
                    }),
                    KeyCode::Down => Some(Command::Move {
                        dir: Direction::Down,
                        count: 1,
                    }),
                    _ => None,
                }
            }
            Mode::Command => {
                if event.modifiers.has_non_shift() {
                    return None;
                }
                match event.code {
                    KeyCode::Esc => Some(Command::CancelCommandMode),
                    KeyCode::Backspace => Some(Command::CommandBackspace),
                    KeyCode::Enter => Some(Command::SubmitCommandLine),
                    KeyCode::Char(c) => Some(Command::CommandPushChar(c)),
                    _ => None,
                }
            }
            Mode::Search => {
                if event.modifiers.has_non_shift() {
                    return None;
                }
                match event.code {
                    KeyCode::Esc => Some(Command::CancelSearch),
                    KeyCode::Backspace => Some(Command::SearchBackspace),
                    KeyCode::Enter => Some(Command::SubmitSearch),
                    KeyCode::Char(c) => Some(Command::SearchPushChar(c)),
                    _ => None,
                }
            }
            Mode::Normal | Mode::Visual | Mode::VisualLine => {
                if event.modifiers.has_non_shift() && !event.modifiers.ctrl {
                    return None;
                }

                if event.modifiers.ctrl {
                    if event.code == KeyCode::Char('r') || event.code == KeyCode::Char('R') {
                        self.clear_pending();
                        return Some(Command::Redo);
                    }
                    if event.code == KeyCode::Char('d') || event.code == KeyCode::Char('D') {
                        self.clear_pending();
                        return Some(Command::Motion {
                            motion: Motion::HalfPageDown,
                            count: self.total_count(),
                        });
                    }
                    if event.code == KeyCode::Char('u') || event.code == KeyCode::Char('U') {
                        self.clear_pending();
                        return Some(Command::Motion {
                            motion: Motion::HalfPageUp,
                            count: self.total_count(),
                        });
                    }
                    return None;
                }

                if event.code == KeyCode::Esc {
                    self.clear_pending();
                    if mode != Mode::Normal {
                        return Some(Command::ExitVisual);
                    }
                    return None;
                }

                let c = match event.code {
                    KeyCode::Char(c) => {
                        if event.modifiers.shift && c.is_ascii_lowercase() {
                            c.to_ascii_uppercase()
                        } else {
                            c
                        }
                    }
                    _ => return None,
                };

                // Prefix handling (e.g. 'g')
                if let Some(prefix) = self.pending_prefix {
                    let cmd = match (prefix, c) {
                        ('g', 'g') => {
                            if let Some(op) = self.pending_op {
                                Some(Command::ApplyOperator {
                                    op,
                                    target: OperatorTarget::Motion(Motion::FileStart),
                                    count: self.take_count(),
                                })
                            } else {
                                Some(Command::Motion {
                                    motion: Motion::FileStart,
                                    count: self.total_count(),
                                })
                            }
                        }
                        _ => None,
                    };
                    self.clear_pending();
                    return cmd;
                }

                // Digits
                if ('1'..='9').contains(&c) {
                    self.push_digit((c as u8 - b'0') as usize);
                    return None;
                }
                if c == '0' {
                    if (self.pending_op.is_none() && self.pre_count.is_some())
                        || (self.pending_op.is_some() && self.post_count.is_some())
                    {
                        self.push_digit(0);
                        return None;
                    } else {
                        // standalone 0 is motion
                        let cmd = if let Some(op) = self.pending_op {
                            Some(Command::ApplyOperator {
                                op,
                                target: OperatorTarget::Motion(Motion::LineStart),
                                count: self.take_count(),
                            })
                        } else {
                            Some(Command::Motion {
                                motion: Motion::LineStart,
                                count: None,
                            })
                        };
                        self.clear_pending();
                        return cmd;
                    }
                }

                let motion = match c {
                    'h' => {
                        return {
                            let cnt = self.take_count();
                            self.clear_pending();
                            Some(Command::Move {
                                dir: Direction::Left,
                                count: cnt,
                            })
                        };
                    }
                    'j' => {
                        return {
                            let cnt = self.take_count();
                            self.clear_pending();
                            Some(Command::Move {
                                dir: Direction::Down,
                                count: cnt,
                            })
                        };
                    }
                    'k' => {
                        return {
                            let cnt = self.take_count();
                            self.clear_pending();
                            Some(Command::Move {
                                dir: Direction::Up,
                                count: cnt,
                            })
                        };
                    }
                    'l' => {
                        return {
                            let cnt = self.take_count();
                            self.clear_pending();
                            Some(Command::Move {
                                dir: Direction::Right,
                                count: cnt,
                            })
                        };
                    }
                    'w' => Some(Motion::WordForward),
                    'b' => Some(Motion::WordBackward),
                    'e' => Some(Motion::WordEnd),
                    '$' => Some(Motion::LineEnd),
                    'G' => Some(Motion::FileEnd),
                    _ => None,
                };

                // If the user typed a motion
                if let Some(m) = motion {
                    let cmd = if let Some(op) = self.pending_op {
                        Some(Command::ApplyOperator {
                            op,
                            target: OperatorTarget::Motion(m),
                            count: self.take_count(),
                        })
                    } else {
                        Some(Command::Motion {
                            motion: m,
                            count: self.total_count(),
                        })
                    };
                    self.clear_pending();
                    return cmd;
                }

                // Normal / Visual mode commands
                match c {
                    'i' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterInsertMode(InsertPosition::BeforeCursor));
                    }
                    'a' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterInsertMode(InsertPosition::AfterCursor));
                    }
                    'I' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterInsertMode(InsertPosition::LineStartNonBlank));
                    }
                    'A' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterInsertMode(InsertPosition::LineEnd));
                    }
                    'o' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterInsertMode(InsertPosition::OpenBelow));
                    }
                    'O' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterInsertMode(InsertPosition::OpenAbove));
                    }
                    'u' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::Undo);
                    }
                    'p' | 'P' if mode == Mode::Normal => {
                        let cnt = self.take_count();
                        self.clear_pending();
                        return Some(Command::Paste {
                            before: c == 'P',
                            count: cnt,
                        });
                    }
                    ':' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterCommandMode);
                    }
                    'v' => {
                        self.clear_pending();
                        if mode == Mode::Normal || mode == Mode::VisualLine {
                            return Some(Command::EnterVisual(VisualKind::Char));
                        } else if mode == Mode::Visual {
                            return Some(Command::ExitVisual);
                        }
                    }
                    'V' => {
                        self.clear_pending();
                        if mode == Mode::Normal || mode == Mode::Visual {
                            return Some(Command::EnterVisual(VisualKind::Line));
                        } else if mode == Mode::VisualLine {
                            return Some(Command::ExitVisual);
                        }
                    }
                    '/' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterSearch(SearchDirection::Forward));
                    }
                    '?' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::EnterSearch(SearchDirection::Backward));
                    }
                    'n' | 'N' if mode == Mode::Normal => {
                        self.clear_pending();
                        return Some(Command::SearchNext { reverse: c == 'N' });
                    }
                    'g' => {
                        self.pending_prefix = Some('g');
                        self.refresh_display();
                        return None;
                    }
                    _ => {}
                }

                // Operators
                let is_op = matches!(c, 'd' | 'c' | 'y');

                if is_op {
                    let op = match c {
                        'd' => Operator::Delete,
                        'c' => Operator::Change,
                        'y' => Operator::Yank,
                        _ => unreachable!(),
                    };
                    if mode == Mode::Visual || mode == Mode::VisualLine {
                        let cnt = self.take_count();
                        self.clear_pending();
                        return Some(Command::ApplyOperator {
                            op,
                            target: OperatorTarget::VisualSelection,
                            count: cnt,
                        });
                    }

                    if let Some(pending_op) = self.pending_op {
                        if pending_op == op {
                            let cnt = self.take_count();
                            self.clear_pending();
                            return Some(Command::ApplyOperator {
                                op,
                                target: OperatorTarget::Line,
                                count: cnt,
                            });
                        } else {
                            self.clear_pending();
                            return None; // invalid doubled operator
                        }
                    } else {
                        self.pending_op = Some(op);
                        self.refresh_display();
                        return None;
                    }
                }

                // Also 'x' in Normal/Visual mode
                if c == 'x' {
                    let cnt = self.take_count();
                    self.clear_pending();
                    if mode == Mode::Normal {
                        return Some(Command::DeleteCharUnderCursor { count: cnt });
                    } else {
                        return Some(Command::ApplyOperator {
                            op: Operator::Delete,
                            target: OperatorTarget::VisualSelection,
                            count: cnt,
                        });
                    }
                }

                // anything else clears pending
                self.clear_pending();
                None
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{InsertPosition, Motion};

    #[test]
    fn normal_mode_maps_insert_entries_edits_motions_and_pending_gg_dd() {
        let mut mapper = KeyMapper::new(' ');
        // i/a/I/A/o/O -> EnterInsertMode(...)
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('i'))),
            Some(Command::EnterInsertMode(InsertPosition::BeforeCursor))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('a'))),
            Some(Command::EnterInsertMode(InsertPosition::AfterCursor))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('I'))),
            Some(Command::EnterInsertMode(InsertPosition::LineStartNonBlank))
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('I'), Modifiers::SHIFT)
            ),
            Some(Command::EnterInsertMode(InsertPosition::LineStartNonBlank))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('A'))),
            Some(Command::EnterInsertMode(InsertPosition::LineEnd))
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('A'), Modifiers::SHIFT)
            ),
            Some(Command::EnterInsertMode(InsertPosition::LineEnd))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('o'))),
            Some(Command::EnterInsertMode(InsertPosition::OpenBelow))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('O'))),
            Some(Command::EnterInsertMode(InsertPosition::OpenAbove))
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('O'), Modifiers::SHIFT)
            ),
            Some(Command::EnterInsertMode(InsertPosition::OpenAbove))
        );

        // x -> DeleteCharUnderCursor, u -> Undo, Ctrl+r -> Redo
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('x'))),
            Some(Command::DeleteCharUnderCursor { count: 1 })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('u'))),
            Some(Command::Undo)
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('r'), Modifiers::CTRL)
            ),
            Some(Command::Redo)
        );

        // 0/$ / w/b/e / G / Ctrl+d / Ctrl+u -> Motion(...)
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('0'))),
            Some(Command::Motion {
                motion: Motion::LineStart,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('$'))),
            Some(Command::Motion {
                motion: Motion::LineEnd,
                count: None
            })
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('$'), Modifiers::SHIFT)
            ),
            Some(Command::Motion {
                motion: Motion::LineEnd,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::Motion {
                motion: Motion::WordForward,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('b'))),
            Some(Command::Motion {
                motion: Motion::WordBackward,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('e'))),
            Some(Command::Motion {
                motion: Motion::WordEnd,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('G'))),
            Some(Command::Motion {
                motion: Motion::FileEnd,
                count: None
            })
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('G'), Modifiers::SHIFT)
            ),
            Some(Command::Motion {
                motion: Motion::FileEnd,
                count: None
            })
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('d'), Modifiers::CTRL)
            ),
            Some(Command::Motion {
                motion: Motion::HalfPageDown,
                count: None
            })
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('u'), Modifiers::CTRL)
            ),
            Some(Command::Motion {
                motion: Motion::HalfPageUp,
                count: None
            })
        );

        // 'g' -> None, pending_keys() == Some("g"); second 'g' -> Some(Motion(FileStart)), pending_keys() == None
        assert_eq!(mapper.pending_keys(), None);
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(mapper.pending_keys(), Some("g"));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('g'))),
            Some(Command::Motion {
                motion: Motion::FileStart,
                count: None
            })
        );
        assert_eq!(mapper.pending_keys(), None);

        // 'd' -> None, pending_keys() == Some("d"); second 'd' -> Some(DeleteLine), pending_keys() == None
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            None
        );
        assert_eq!(mapper.pending_keys(), Some("d"));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            Some(Command::ApplyOperator {
                op: crate::command::Operator::Delete,
                target: crate::command::OperatorTarget::Line,
                count: 1
            })
        );
        assert_eq!(mapper.pending_keys(), None);

        // 'g' then 'x' -> None, pending_keys() == None (invalid follow-up clears pending!)
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(mapper.pending_keys(), Some("g"));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('x'))),
            None
        );
        assert_eq!(mapper.pending_keys(), None);

        // 'd' then Esc -> None, pending_keys() == None
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            None
        );
        assert_eq!(mapper.pending_keys(), Some("d"));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Esc)),
            None
        );
        assert_eq!(mapper.pending_keys(), None);
    }

    #[test]
    fn insert_mode_maps_chars_edit_keys_arrows_and_esc() {
        let mut mapper = KeyMapper::new(' ');
        // Char('a') -> InsertChar('a'), Char('A')+SHIFT -> InsertChar('A'), Char('a')+CTRL -> None
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Char('a'))),
            Some(Command::InsertChar('a'))
        );
        assert_eq!(
            mapper.map(
                Mode::Insert,
                KeyEvent::new(KeyCode::Char('A'), Modifiers::SHIFT)
            ),
            Some(Command::InsertChar('A'))
        );
        assert_eq!(
            mapper.map(
                Mode::Insert,
                KeyEvent::new(KeyCode::Char('a'), Modifiers::CTRL)
            ),
            None
        );

        // Enter -> InsertNewline, Tab -> InsertTab, Backspace -> Backspace, Delete -> DeleteCharForward
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Enter)),
            Some(Command::InsertNewline)
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Tab)),
            Some(Command::InsertTab)
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Backspace)),
            Some(Command::Backspace)
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Delete)),
            Some(Command::DeleteCharForward)
        );

        // Left/Right/Up/Down -> Move(...), Esc -> ExitInsertMode
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Left)),
            Some(Command::Move {
                dir: Direction::Left,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Right)),
            Some(Command::Move {
                dir: Direction::Right,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Up)),
            Some(Command::Move {
                dir: Direction::Up,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Down)),
            Some(Command::Move {
                dir: Direction::Down,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::ExitInsertMode)
        );
    }

    #[test]
    fn normal_mode_maps_hjkl_and_colon_only_without_non_shift_modifiers() {
        let mut mapper = KeyMapper::new(' ');
        assert_eq!(mapper.leader(), ' ');
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('h'))),
            Some(Command::Move {
                dir: Direction::Left,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::Move {
                dir: Direction::Down,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('k'))),
            Some(Command::Move {
                dir: Direction::Up,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('l'))),
            Some(Command::Move {
                dir: Direction::Right,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char(':'), Modifiers::SHIFT)
            ),
            Some(Command::EnterCommandMode)
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(':'))),
            Some(Command::EnterCommandMode)
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('h'), Modifiers::CTRL)
            ),
            None
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('j'), Modifiers::ALT)
            ),
            None
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('H'), Modifiers::SHIFT)
            ),
            None
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('h'), Modifiers::SHIFT)
            ),
            None
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('l'), Modifiers::SUPER)
            ),
            None
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Left)),
            None
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Esc)),
            None
        );
    }

    #[test]
    fn command_mode_maps_typing_backspace_esc_and_enter() {
        let mut mapper = KeyMapper::new(',');
        assert_eq!(mapper.leader(), ',');
        assert_eq!(
            mapper.map(Mode::Command, KeyEvent::plain(KeyCode::Char('q'))),
            Some(Command::CommandPushChar('q'))
        );
        assert_eq!(
            mapper.map(
                Mode::Command,
                KeyEvent::new(KeyCode::Char('A'), Modifiers::SHIFT)
            ),
            Some(Command::CommandPushChar('A'))
        );
        assert_eq!(
            mapper.map(Mode::Command, KeyEvent::plain(KeyCode::Backspace)),
            Some(Command::CommandBackspace)
        );
        assert_eq!(
            mapper.map(Mode::Command, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::CancelCommandMode)
        );
        assert_eq!(
            mapper.map(Mode::Command, KeyEvent::plain(KeyCode::Enter)),
            Some(Command::SubmitCommandLine)
        );
        assert_eq!(
            mapper.map(
                Mode::Command,
                KeyEvent::new(KeyCode::Char('c'), Modifiers::CTRL)
            ),
            None
        );
        assert_eq!(
            mapper.map(Mode::Command, KeyEvent::new(KeyCode::Esc, Modifiers::ALT)),
            None
        );
    }

    #[test]
    fn modifiers_has_non_shift() {
        assert!(!Modifiers::NONE.has_non_shift());
        assert!(!Modifiers::SHIFT.has_non_shift());
        assert!(Modifiers::CTRL.has_non_shift());
        assert!(Modifiers::ALT.has_non_shift());
        assert!(Modifiers::SUPER.has_non_shift());
        assert!(
            Modifiers {
                shift: true,
                ctrl: true,
                alt: false,
                super_key: false,
            }
            .has_non_shift()
        );
    }
}

#[cfg(test)]
mod new_tests {
    use super::*;
    use crate::command::{Direction, Motion, Operator, OperatorTarget, VisualKind};
    use crate::search::SearchDirection;

    #[test]
    fn counts_zero_disambiguation_and_saturation() {
        let mut mapper = KeyMapper::new(' ');

        // '0' alone -> Motion { motion: LineStart, count: None }
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('0'))),
            Some(Command::Motion {
                motion: Motion::LineStart,
                count: None
            })
        );

        // '1' -> None (pending "1"), '0' -> None (pending "10"), 'G' -> Motion { motion: FileEnd, count: Some(10) }
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('1'))),
            None
        );
        assert_eq!(mapper.pending_keys(), Some("1"));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('0'))),
            None
        );
        assert_eq!(mapper.pending_keys(), Some("10"));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('G'))),
            Some(Command::Motion {
                motion: Motion::FileEnd,
                count: Some(10)
            })
        );

        // '5' + 'j' -> Move { dir: Down, count: 5 }
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('5'))),
            None
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::Move {
                dir: Direction::Down,
                count: 5
            })
        );

        // '2' + 'd' + '3' + 'w' -> ApplyOperator { op: Delete, target: Motion(WordForward), count: 6 }
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('2'))),
            None
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            None
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('3'))),
            None
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Motion(Motion::WordForward),
                count: 6
            })
        );

        // '9' x 10 + 'j' -> Move { dir: Down, count: MAX_COUNT } (no overflow!)
        for _ in 0..10 {
            assert_eq!(
                mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('9'))),
                None
            );
        }
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::Move {
                dir: Direction::Down,
                count: crate::command::MAX_COUNT
            })
        );
    }

    #[test]
    fn operator_pending_and_doubled_operators() {
        let mut mapper = KeyMapper::new(' ');

        // dd -> ApplyOperator { op, target: Line, count: 1 }
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            None
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Line,
                count: 1
            })
        );

        // 3dd -> count: 3
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('3')));
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d')));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Line,
                count: 3
            })
        );

        // cw -> ApplyOperator { op: Change, target: Motion(WordForward), count: 1 }
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('c')));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::Motion(Motion::WordForward),
                count: 1
            })
        );

        // 'd' + 'z' (invalid) -> None, pending_keys() == None
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d')));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('z'))),
            None
        );
        assert_eq!(mapper.pending_keys(), None);

        // '3' + 'd' + Esc -> None, pending_keys() == None
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('3')));
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d')));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Esc)),
            None
        );
        assert_eq!(mapper.pending_keys(), None);
    }

    #[test]
    fn visual_and_search_mode_key_mappings() {
        let mut mapper = KeyMapper::new(' ');

        // Normal: v -> EnterVisual(Char), V -> EnterVisual(Line), p/2p/P -> Paste, / -> EnterSearch(Forward), ? -> EnterSearch(Backward), n/N -> SearchNext
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::EnterVisual(VisualKind::Char))
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('V'), Modifiers::SHIFT)
            ),
            Some(Command::EnterVisual(VisualKind::Line))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('p'))),
            Some(Command::Paste {
                before: false,
                count: 1
            })
        );
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('2')));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('p'))),
            Some(Command::Paste {
                before: false,
                count: 2
            })
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('P'), Modifiers::SHIFT)
            ),
            Some(Command::Paste {
                before: true,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('/'))),
            Some(Command::EnterSearch(SearchDirection::Forward))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('?'))),
            Some(Command::EnterSearch(SearchDirection::Backward))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('n'))),
            Some(Command::SearchNext { reverse: false })
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('N'), Modifiers::SHIFT)
            ),
            Some(Command::SearchNext { reverse: true })
        );

        // Visual: 3j -> Move { Down, 3 }, d/x -> ApplyOperator(Delete, VisualSelection, 1), y -> Yank, c -> Change, v -> ExitVisual, V -> EnterVisual(Line), Esc -> ExitVisual
        mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('3')));
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::Move {
                dir: Direction::Down,
                count: 3
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('d'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::VisualSelection,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('x'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::VisualSelection,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('y'))),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::VisualSelection,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('c'))),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::VisualSelection,
                count: 1
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::ExitVisual)
        );
        assert_eq!(
            mapper.map(
                Mode::Visual,
                KeyEvent::new(KeyCode::Char('V'), Modifiers::SHIFT)
            ),
            Some(Command::EnterVisual(VisualKind::Line))
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::ExitVisual)
        );

        // VisualLine: V -> ExitVisual, v -> EnterVisual(Char)
        assert_eq!(
            mapper.map(
                Mode::VisualLine,
                KeyEvent::new(KeyCode::Char('V'), Modifiers::SHIFT)
            ),
            Some(Command::ExitVisual)
        );
        assert_eq!(
            mapper.map(Mode::VisualLine, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::EnterVisual(VisualKind::Char))
        );

        // Search: Char('a') -> SearchPushChar('a'), Backspace -> SearchBackspace, Esc -> CancelSearch, Enter -> SubmitSearch
        assert_eq!(
            mapper.map(Mode::Search, KeyEvent::plain(KeyCode::Char('a'))),
            Some(Command::SearchPushChar('a'))
        );
        assert_eq!(
            mapper.map(Mode::Search, KeyEvent::plain(KeyCode::Backspace)),
            Some(Command::SearchBackspace)
        );
        assert_eq!(
            mapper.map(Mode::Search, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::CancelSearch)
        );
        assert_eq!(
            mapper.map(Mode::Search, KeyEvent::plain(KeyCode::Enter)),
            Some(Command::SubmitSearch)
        );
    }
}
