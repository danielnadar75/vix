use crate::command::{Command, Direction, InsertPosition, Motion};
use serde::{Deserialize, Serialize};

/// Editor interaction modes.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Normal,
    Insert,
    Command,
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

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum PendingKey {
    G,
    D,
}

/// Translates modal key events into canonical commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyMapper {
    leader: char,
    pending: Option<PendingKey>,
}

impl KeyMapper {
    pub fn new(leader: char) -> Self {
        Self {
            leader,
            pending: None,
        }
    }

    pub fn leader(&self) -> char {
        self.leader
    }

    pub fn pending_keys(&self) -> Option<&str> {
        match self.pending {
            Some(PendingKey::G) => Some("g"),
            Some(PendingKey::D) => Some("d"),
            None => None,
        }
    }

    pub fn clear_pending(&mut self) {
        self.pending = None;
    }

    pub fn map(&mut self, mode: Mode, event: KeyEvent) -> Option<Command> {
        match mode {
            Mode::Normal => {
                // If we have a pending key sequence, process it first
                if let Some(pending) = self.pending.take() {
                    return match pending {
                        PendingKey::G => {
                            if !event.modifiers.has_non_shift()
                                && !event.modifiers.shift
                                && event.code == KeyCode::Char('g')
                            {
                                Some(Command::Motion(Motion::FileStart))
                            } else {
                                None
                            }
                        }
                        PendingKey::D => {
                            if !event.modifiers.has_non_shift()
                                && !event.modifiers.shift
                                && event.code == KeyCode::Char('d')
                            {
                                Some(Command::DeleteLine)
                            } else {
                                None
                            }
                        }
                    };
                }

                // Check for Ctrl combinations
                if event.modifiers.ctrl && !event.modifiers.alt && !event.modifiers.super_key {
                    return match event.code {
                        KeyCode::Char('r' | 'R') => Some(Command::Redo),
                        KeyCode::Char('d' | 'D') => Some(Command::Motion(Motion::HalfPageDown)),
                        KeyCode::Char('u' | 'U') => Some(Command::Motion(Motion::HalfPageUp)),
                        _ => None,
                    };
                }

                // Reject any other non-shift modifiers (Alt, Super, unhandled Ctrl)
                if event.modifiers.has_non_shift() {
                    return None;
                }

                // Match shifted or punctuation keys (shift may or may not be set by terminal)
                match event.code {
                    KeyCode::Char(':') => return Some(Command::EnterCommandMode),
                    KeyCode::Char('I') => {
                        return Some(Command::EnterInsertMode(InsertPosition::LineStartNonBlank));
                    }
                    KeyCode::Char('A') => {
                        return Some(Command::EnterInsertMode(InsertPosition::LineEnd));
                    }
                    KeyCode::Char('O') => {
                        return Some(Command::EnterInsertMode(InsertPosition::OpenAbove));
                    }
                    KeyCode::Char('G') => return Some(Command::Motion(Motion::FileEnd)),
                    KeyCode::Char('$') => return Some(Command::Motion(Motion::LineEnd)),
                    _ => {}
                }

                // Lowercase/unshifted keys must not have shift
                if event.modifiers.shift {
                    return None;
                }

                match event.code {
                    KeyCode::Char('h') => Some(Command::Move(Direction::Left)),
                    KeyCode::Char('j') => Some(Command::Move(Direction::Down)),
                    KeyCode::Char('k') => Some(Command::Move(Direction::Up)),
                    KeyCode::Char('l') => Some(Command::Move(Direction::Right)),
                    KeyCode::Char('i') => {
                        Some(Command::EnterInsertMode(InsertPosition::BeforeCursor))
                    }
                    KeyCode::Char('a') => {
                        Some(Command::EnterInsertMode(InsertPosition::AfterCursor))
                    }
                    KeyCode::Char('o') => Some(Command::EnterInsertMode(InsertPosition::OpenBelow)),
                    KeyCode::Char('x') => Some(Command::DeleteCharUnderCursor),
                    KeyCode::Char('u') => Some(Command::Undo),
                    KeyCode::Char('0') => Some(Command::Motion(Motion::LineStart)),
                    KeyCode::Char('w') => Some(Command::Motion(Motion::WordForward)),
                    KeyCode::Char('b') => Some(Command::Motion(Motion::WordBackward)),
                    KeyCode::Char('e') => Some(Command::Motion(Motion::WordEnd)),
                    KeyCode::Char('g') => {
                        self.pending = Some(PendingKey::G);
                        None
                    }
                    KeyCode::Char('d') => {
                        self.pending = Some(PendingKey::D);
                        None
                    }
                    _ => None,
                }
            }
            Mode::Insert => {
                self.clear_pending();
                if event.modifiers.has_non_shift() {
                    return None;
                }
                match event.code {
                    KeyCode::Esc => Some(Command::ExitInsertMode),
                    KeyCode::Enter => Some(Command::InsertNewline),
                    KeyCode::Tab => Some(Command::InsertTab),
                    KeyCode::Backspace => Some(Command::Backspace),
                    KeyCode::Delete => Some(Command::DeleteCharForward),
                    KeyCode::Left => Some(Command::Move(Direction::Left)),
                    KeyCode::Right => Some(Command::Move(Direction::Right)),
                    KeyCode::Up => Some(Command::Move(Direction::Up)),
                    KeyCode::Down => Some(Command::Move(Direction::Down)),
                    KeyCode::Char(c) => Some(Command::InsertChar(c)),
                    _ => None,
                }
            }
            Mode::Command => {
                self.clear_pending();
                if event.modifiers.has_non_shift() {
                    return None;
                }
                match event.code {
                    KeyCode::Char(c) => Some(Command::CommandPushChar(c)),
                    KeyCode::Backspace => Some(Command::CommandBackspace),
                    KeyCode::Esc => Some(Command::CancelCommandMode),
                    KeyCode::Enter => Some(Command::SubmitCommandLine),
                    _ => None,
                }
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
            Some(Command::DeleteCharUnderCursor)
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
            Some(Command::Motion(Motion::LineStart))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('$'))),
            Some(Command::Motion(Motion::LineEnd))
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('$'), Modifiers::SHIFT)
            ),
            Some(Command::Motion(Motion::LineEnd))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::Motion(Motion::WordForward))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('b'))),
            Some(Command::Motion(Motion::WordBackward))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('e'))),
            Some(Command::Motion(Motion::WordEnd))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('G'))),
            Some(Command::Motion(Motion::FileEnd))
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('G'), Modifiers::SHIFT)
            ),
            Some(Command::Motion(Motion::FileEnd))
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('d'), Modifiers::CTRL)
            ),
            Some(Command::Motion(Motion::HalfPageDown))
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('u'), Modifiers::CTRL)
            ),
            Some(Command::Motion(Motion::HalfPageUp))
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
            Some(Command::Motion(Motion::FileStart))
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
            Some(Command::DeleteLine)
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
            Some(Command::Move(Direction::Left))
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Right)),
            Some(Command::Move(Direction::Right))
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Up)),
            Some(Command::Move(Direction::Up))
        );
        assert_eq!(
            mapper.map(Mode::Insert, KeyEvent::plain(KeyCode::Down)),
            Some(Command::Move(Direction::Down))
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
            Some(Command::Move(Direction::Left))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::Move(Direction::Down))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('k'))),
            Some(Command::Move(Direction::Up))
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('l'))),
            Some(Command::Move(Direction::Right))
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
