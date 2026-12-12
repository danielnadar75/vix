use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
}

/// Canonical serializable command bus representing all state mutations.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Move(Direction),
    Motion(Motion),
    EnterInsertMode(InsertPosition),
    ExitInsertMode,
    InsertChar(char),
    InsertNewline,
    InsertTab,
    Backspace,
    DeleteCharForward,
    DeleteCharUnderCursor,
    DeleteLine,
    Undo,
    Redo,
    OpenFile { path: PathBuf, force: bool },
    ReloadFile { force: bool },
    SaveFile { path: Option<PathBuf> },
    SaveAndQuit { path: Option<PathBuf> },
    EnterCommandMode,
    CancelCommandMode,
    CommandPushChar(char),
    CommandBackspace,
    SubmitCommandLine,
    ExecuteExCommand(String),
    SetViewportSize { width: u16, height: u16 },
    Quit { force: bool },
}

/// Parsed ex-command actions supported in Milestone 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExCommand {
    Quit { force: bool },
    Write(Option<PathBuf>),
    WriteQuit(Option<PathBuf>),
    Edit { path: PathBuf, force: bool },
    Reload { force: bool },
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
        assert_eq!(parse_ex_command("q!"), Ok(ExCommand::Quit { force: true }));
        assert_eq!(
            parse_ex_command("quit!"),
            Ok(ExCommand::Quit { force: true })
        );
        assert_eq!(parse_ex_command("w"), Ok(ExCommand::Write(None)));
        assert_eq!(
            parse_ex_command("write ~/my file.rs"),
            Ok(ExCommand::Write(Some(PathBuf::from("~/my file.rs"))))
        );
        assert_eq!(parse_ex_command("wq"), Ok(ExCommand::WriteQuit(None)));
        assert_eq!(
            parse_ex_command("wq out.txt"),
            Ok(ExCommand::WriteQuit(Some(PathBuf::from("out.txt"))))
        );
        assert_eq!(parse_ex_command("x"), Ok(ExCommand::WriteQuit(None)));
        assert_eq!(parse_ex_command("xit"), Ok(ExCommand::WriteQuit(None)));
        assert_eq!(
            parse_ex_command("e!"),
            Ok(ExCommand::Reload { force: true })
        );
        assert_eq!(
            parse_ex_command("e! ~/notes.md"),
            Ok(ExCommand::Edit {
                path: PathBuf::from("~/notes.md"),
                force: true
            })
        );
        assert_eq!(
            parse_ex_command("q! extra").unwrap_err().to_string(),
            "E492: Not a vix command: q! extra"
        );
    }

    #[test]
    fn parse_ex_command_handles_quit_edit_empty_and_errors() {
        assert_eq!(parse_ex_command("q"), Ok(ExCommand::Quit { force: false }));
        assert_eq!(
            parse_ex_command("  quit  "),
            Ok(ExCommand::Quit { force: false })
        );
        assert_eq!(
            parse_ex_command("e src/main.rs"),
            Ok(ExCommand::Edit {
                path: PathBuf::from("src/main.rs"),
                force: false
            })
        );
        assert_eq!(
            parse_ex_command("edit  my notes.txt "),
            Ok(ExCommand::Edit {
                path: PathBuf::from("my notes.txt"),
                force: false
            })
        );
        assert_eq!(parse_ex_command("   "), Ok(ExCommand::Empty));
        assert_eq!(
            parse_ex_command("e").unwrap_err().to_string(),
            "E471: Argument required: :e <path>"
        );
        assert_eq!(
            parse_ex_command("edit").unwrap_err().to_string(),
            "E471: Argument required: :edit <path>"
        );
        assert_eq!(
            parse_ex_command("q extra").unwrap_err().to_string(),
            "E492: Not a vix command: q extra"
        );
    }

    #[test]
    fn command_serde_round_trip() {
        let commands = vec![
            Command::Move(Direction::Left),
            Command::Move(Direction::Down),
            Command::Move(Direction::Up),
            Command::Move(Direction::Right),
            Command::Motion(Motion::LineStart),
            Command::Motion(Motion::LineEnd),
            Command::Motion(Motion::WordForward),
            Command::Motion(Motion::WordBackward),
            Command::Motion(Motion::WordEnd),
            Command::Motion(Motion::FileStart),
            Command::Motion(Motion::FileEnd),
            Command::Motion(Motion::HalfPageDown),
            Command::Motion(Motion::HalfPageUp),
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
            Command::DeleteCharUnderCursor,
            Command::DeleteLine,
            Command::Undo,
            Command::Redo,
            Command::OpenFile {
                path: PathBuf::from("src/main.rs"),
                force: false,
            },
            Command::OpenFile {
                path: PathBuf::from("src/main.rs"),
                force: true,
            },
            Command::ReloadFile { force: false },
            Command::ReloadFile { force: true },
            Command::SaveFile { path: None },
            Command::SaveFile {
                path: Some(PathBuf::from("saved.txt")),
            },
            Command::SaveAndQuit { path: None },
            Command::SaveAndQuit {
                path: Some(PathBuf::from("saved_and_quit.txt")),
            },
            Command::SetViewportSize {
                width: 80,
                height: 24,
            },
            Command::Quit { force: false },
            Command::Quit { force: true },
            Command::EnterCommandMode,
            Command::CancelCommandMode,
            Command::CommandPushChar(':'),
            Command::CommandBackspace,
            Command::SubmitCommandLine,
            Command::ExecuteExCommand("quit".to_string()),
        ];

        for cmd in commands {
            let json = serde_json::to_string(&cmd).expect("serialize command");
            let round_tripped: Command = serde_json::from_str(&json).expect("deserialize command");
            assert_eq!(cmd, round_tripped);
        }

        let positions = vec![
            InsertPosition::BeforeCursor,
            InsertPosition::AfterCursor,
            InsertPosition::LineStartNonBlank,
            InsertPosition::LineEnd,
            InsertPosition::OpenBelow,
            InsertPosition::OpenAbove,
        ];
        for pos in positions {
            let json = serde_json::to_string(&pos).expect("serialize insert position");
            let round_tripped: InsertPosition =
                serde_json::from_str(&json).expect("deserialize insert position");
            assert_eq!(pos, round_tripped);
        }

        let motions = vec![
            Motion::LineStart,
            Motion::LineEnd,
            Motion::WordForward,
            Motion::WordBackward,
            Motion::WordEnd,
            Motion::FileStart,
            Motion::FileEnd,
            Motion::HalfPageDown,
            Motion::HalfPageUp,
        ];
        for m in motions {
            let json = serde_json::to_string(&m).expect("serialize motion");
            let round_tripped: Motion = serde_json::from_str(&json).expect("deserialize motion");
            assert_eq!(m, round_tripped);
        }
    }
}
