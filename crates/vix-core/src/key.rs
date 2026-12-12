use crate::command::{Command, Direction};
use serde::{Deserialize, Serialize};

/// Editor interaction modes.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Normal,
    Command,
}

/// Logical key codes independent of terminal encoding.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum KeyCode {
    Char(char),
    Enter,
    Esc,
    Backspace,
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
}

impl KeyMapper {
    pub fn new(leader: char) -> Self {
        Self { leader }
    }

    pub fn leader(&self) -> char {
        self.leader
    }

    pub fn map(&self, mode: Mode, event: KeyEvent) -> Option<Command> {
        if event.modifiers.has_non_shift() {
            return None;
        }

        match mode {
            Mode::Normal => match event.code {
                KeyCode::Char('h') if !event.modifiers.shift => {
                    Some(Command::Move(Direction::Left))
                }
                KeyCode::Char('j') if !event.modifiers.shift => {
                    Some(Command::Move(Direction::Down))
                }
                KeyCode::Char('k') if !event.modifiers.shift => Some(Command::Move(Direction::Up)),
                KeyCode::Char('l') if !event.modifiers.shift => {
                    Some(Command::Move(Direction::Right))
                }
                KeyCode::Char(':') => Some(Command::EnterCommandMode),
                _ => None,
            },
            Mode::Command => match event.code {
                KeyCode::Char(c) => Some(Command::CommandPushChar(c)),
                KeyCode::Backspace => Some(Command::CommandBackspace),
                KeyCode::Esc => Some(Command::CancelCommandMode),
                KeyCode::Enter => Some(Command::SubmitCommandLine),
                _ => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_mode_maps_hjkl_and_colon_only_without_non_shift_modifiers() {
        let mapper = KeyMapper::new(' ');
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
        let mapper = KeyMapper::new(',');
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
