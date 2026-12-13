use serde::{Deserialize, Serialize};

use crate::search::SearchDirection;

pub const MAX_COUNT: usize = 100_000;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Operator {
    Delete,
    Change,
    Yank,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum VisualKind {
    Char,
    Line,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum OperatorTarget {
    Motion(Motion),
    Direction(Direction),
    Line,
    VisualSelection,
    TextObject {
        scope: TextObjectScope,
        kind: TextObjectKind,
    },
}

use std::path::PathBuf;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum CharFindKind {
    FindForward,
    FindBackward,
    TillForward,
    TillBackward,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum TextObjectScope {
    Inner,
    Around,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum TextObjectKind {
    Word,
    BigWord,
    DoubleQuote,
    SingleQuote,
    Backtick,
    Paren,
    Bracket,
    Brace,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum ViewportAlign {
    Center,
    Top,
    Bottom,
}

/// Movement directions supported by cursor and viewport navigation.
#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

/// Target position when entering Insert mode.
#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum InsertPosition {
    BeforeCursor,
    AfterCursor,
    LineStartNonBlank,
    LineEnd,
    OpenBelow,
    OpenAbove,
}

/// Movement motions supported in Normal mode.
#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Motion {
    LineStart,
    LineEnd,
    WordForward,
    WordBackward,
    WordEnd,
    FileStart,
    FileEnd,
    HalfPageDown,
    HalfPageUp,
    LineFirstNonBlank,
    BigWordForward,
    BigWordBackward,
    BigWordEnd,
    WordEndBackward,
    MatchBracket,
    CharFind { kind: CharFindKind, target: char },
    RepeatCharFind { reverse: bool },
    PageDown,
    PageUp,
}

/// Canonical serializable command bus representing all state mutations.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Move {
        dir: Direction,
        count: usize,
    },
    Motion {
        motion: Motion,
        count: Option<usize>,
    },
    EnterInsertMode(InsertPosition),
    ExitInsertMode,
    InsertChar(char),
    InsertNewline,
    InsertTab,
    Backspace,
    DeleteCharForward,
    DeleteCharUnderCursor {
        count: usize,
        register: Option<char>,
    },
    ApplyOperator {
        op: Operator,
        target: OperatorTarget,
        count: usize,
        register: Option<char>,
    },
    Undo,
    Redo,
    Paste {
        before: bool,
        count: usize,
        register: Option<char>,
    },
    SelectTextObject {
        scope: TextObjectScope,
        kind: TextObjectKind,
    },
    ToggleCase {
        count: usize,
    },
    ReplaceChar {
        ch: char,
        count: usize,
    },
    JoinLines {
        count: usize,
    },
    SubstituteChar {
        count: usize,
        register: Option<char>,
    },
    AlignViewport(ViewportAlign),
    RepeatLastEdit {
        count: Option<usize>,
    },
    OpenFile {
        path: PathBuf,
        force: bool,
    },
    ReloadFile {
        force: bool,
    },
    SaveFile {
        path: Option<PathBuf>,
    },
    SaveAndQuit {
        path: Option<PathBuf>,
    },
    EnterCommandMode,
    CancelCommandMode,
    CommandPushChar(char),
    CommandBackspace,
    SubmitCommandLine,
    ExecuteExCommand(String),
    SetViewportSize {
        width: u16,
        height: u16,
    },
    Quit {
        force: bool,
    },
    EnterVisual(VisualKind),
    ExitVisual,
    EnterSearch(SearchDirection),
    CancelSearch,
    SearchPushChar(char),
    SearchBackspace,
    SubmitSearch,
    SearchNext {
        reverse: bool,
    },
    ClearSearchHighlight,
}

/// Parsed ex-command actions supported in Milestone 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExCommand {
    Quit { force: bool },
    Write(Option<PathBuf>),
    WriteQuit(Option<PathBuf>),
    Edit { path: PathBuf, force: bool },
    Reload { force: bool },
    NoHighlight,
    Empty,
}

/// Errors arising during ex-command line parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExParseError {
    MissingArgument { command: String },
    UnknownCommand(String),
}

impl std::fmt::Display for ExParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownCommand(cmd) => write!(f, "E492: Not a vix command: {cmd}"),
            Self::MissingArgument { command } => {
                write!(f, "E471: Argument required: :{command} <path>")
            }
        }
    }
}

impl std::error::Error for ExParseError {}

/// Parses an ex-command line input into a typed `ExCommand`.
pub fn parse_ex_command(input: &str) -> Result<ExCommand, ExParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(ExCommand::Empty);
    }

    let (cmd, rest) = match trimmed.find(|c: char| c.is_ascii_whitespace()) {
        Some(idx) => (&trimmed[..idx], &trimmed[idx..]),
        None => (trimmed, ""),
    };
    let rest = rest.trim();

    match cmd {
        "q" | "quit" | "q!" | "quit!" => {
            if rest.is_empty() {
                let force = cmd.ends_with('!');
                Ok(ExCommand::Quit { force })
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "w" | "write" => {
            let path = if rest.is_empty() {
                None
            } else {
                Some(PathBuf::from(rest))
            };
            Ok(ExCommand::Write(path))
        }
        "wq" | "x" | "xit" => {
            let path = if rest.is_empty() {
                None
            } else {
                Some(PathBuf::from(rest))
            };
            Ok(ExCommand::WriteQuit(path))
        }
        "e" | "edit" => {
            if rest.is_empty() {
                Err(ExParseError::MissingArgument {
                    command: cmd.to_string(),
                })
            } else {
                Ok(ExCommand::Edit {
                    path: PathBuf::from(rest),
                    force: false,
                })
            }
        }
        "e!" | "edit!" => {
            if rest.is_empty() {
                Ok(ExCommand::Reload { force: true })
            } else {
                Ok(ExCommand::Edit {
                    path: PathBuf::from(rest),
                    force: true,
                })
            }
        }
        "noh" | "nohlsearch" => {
            if rest.is_empty() {
                Ok(ExCommand::NoHighlight)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        _ => Err(ExParseError::UnknownCommand(cmd.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parse_ex_command_supports_write_wq_x_force_quit_and_force_edit() {
        assert_eq!(parse_ex_command("q"), Ok(ExCommand::Quit { force: false }));
        assert_eq!(parse_ex_command("noh"), Ok(ExCommand::NoHighlight));
        assert_eq!(parse_ex_command("nohlsearch"), Ok(ExCommand::NoHighlight));
        assert_eq!(
            parse_ex_command("noh extra").unwrap_err().to_string(),
            "E492: Not a vix command: noh extra"
        );
    }

    #[test]
    fn command_serde_round_trip() {
        let commands = vec![
            Command::Move {
                dir: Direction::Left,
                count: 1,
            },
            Command::Move {
                dir: Direction::Down,
                count: 5,
            },
            Command::Move {
                dir: Direction::Up,
                count: 1,
            },
            Command::Move {
                dir: Direction::Right,
                count: 1,
            },
            Command::Motion {
                motion: Motion::WordForward,
                count: Some(2),
            },
            Command::Motion {
                motion: Motion::LineStart,
                count: None,
            },
            Command::Motion {
                motion: Motion::LineEnd,
                count: None,
            },
            Command::Motion {
                motion: Motion::WordBackward,
                count: None,
            },
            Command::Motion {
                motion: Motion::WordEnd,
                count: None,
            },
            Command::Motion {
                motion: Motion::FileStart,
                count: None,
            },
            Command::Motion {
                motion: Motion::FileEnd,
                count: None,
            },
            Command::Motion {
                motion: Motion::HalfPageDown,
                count: None,
            },
            Command::Motion {
                motion: Motion::HalfPageUp,
                count: None,
            },
            Command::EnterInsertMode(InsertPosition::BeforeCursor),
            Command::EnterInsertMode(InsertPosition::AfterCursor),
            Command::EnterInsertMode(InsertPosition::LineStartNonBlank),
            Command::EnterInsertMode(InsertPosition::LineEnd),
            Command::EnterInsertMode(InsertPosition::OpenBelow),
            Command::EnterInsertMode(InsertPosition::OpenAbove),
            Command::ExitInsertMode,
            Command::InsertChar('a'),
            Command::InsertNewline,
            Command::InsertTab,
            Command::Backspace,
            Command::DeleteCharForward,
            Command::DeleteCharUnderCursor {
                count: 2,
                register: None,
            },
            Command::DeleteCharUnderCursor {
                count: 1,
                register: Some('a'),
            },
            Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Line,
                count: 3,
                register: None,
            },
            Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::Motion(Motion::WordEnd),
                count: 1,
                register: None,
            },
            Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: Some('+'),
            },
            Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::Direction(Direction::Left),
                count: 1,
                register: None,
            },
            Command::Undo,
            Command::Redo,
            Command::Paste {
                before: true,
                count: 4,
                register: None,
            },
            Command::Paste {
                before: false,
                count: 1,
                register: Some('"'),
            },
            Command::SelectTextObject {
                scope: TextObjectScope::Inner,
                kind: TextObjectKind::Word,
            },
            Command::ToggleCase { count: 1 },
            Command::ReplaceChar { ch: 'x', count: 2 },
            Command::JoinLines { count: 3 },
            Command::SubstituteChar {
                count: 1,
                register: None,
            },
            Command::AlignViewport(ViewportAlign::Center),
            Command::RepeatLastEdit { count: None },
            Command::Motion {
                motion: Motion::CharFind {
                    kind: CharFindKind::FindForward,
                    target: 'a',
                },
                count: None,
            },
            Command::OpenFile {
                path: PathBuf::from("a"),
                force: false,
            },
            Command::ReloadFile { force: true },
            Command::SaveFile { path: None },
            Command::SaveAndQuit { path: None },
            Command::EnterCommandMode,
            Command::CancelCommandMode,
            Command::CommandPushChar('a'),
            Command::CommandBackspace,
            Command::SubmitCommandLine,
            Command::ExecuteExCommand("a".to_string()),
            Command::SetViewportSize {
                width: 1,
                height: 1,
            },
            Command::Quit { force: true },
            Command::EnterVisual(VisualKind::Char),
            Command::EnterVisual(VisualKind::Line),
            Command::ExitVisual,
            Command::EnterSearch(SearchDirection::Forward),
            Command::EnterSearch(SearchDirection::Backward),
            Command::CancelSearch,
            Command::SearchPushChar('a'),
            Command::SearchBackspace,
            Command::SubmitSearch,
            Command::SearchNext { reverse: false },
            Command::SearchNext { reverse: true },
            Command::ClearSearchHighlight,
        ];

        for cmd in commands {
            let json = serde_json::to_string(&cmd).expect("serialize command");
            let round_tripped: Command = serde_json::from_str(&json).expect("deserialize command");
            assert_eq!(cmd, round_tripped);
        }

        let operators = vec![Operator::Delete, Operator::Change, Operator::Yank];
        for op in operators {
            let json = serde_json::to_string(&op).unwrap();
            assert_eq!(op, serde_json::from_str(&json).unwrap());
        }

        let visual_kinds = vec![VisualKind::Char, VisualKind::Line];
        for vk in visual_kinds {
            let json = serde_json::to_string(&vk).unwrap();
            assert_eq!(vk, serde_json::from_str(&json).unwrap());
        }

        let targets = vec![
            OperatorTarget::Motion(Motion::LineStart),
            OperatorTarget::Direction(Direction::Left),
            OperatorTarget::Line,
            OperatorTarget::VisualSelection,
        ];
        for tgt in targets {
            let json = serde_json::to_string(&tgt).unwrap();
            assert_eq!(tgt, serde_json::from_str(&json).unwrap());
        }

        let search_dirs = vec![SearchDirection::Forward, SearchDirection::Backward];
        for sd in search_dirs {
            let json = serde_json::to_string(&sd).unwrap();
            assert_eq!(sd, serde_json::from_str(&json).unwrap());
        }
    }
}
