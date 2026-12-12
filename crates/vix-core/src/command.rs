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

/// Canonical serializable command bus representing all state mutations.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Move(Direction),
    OpenFile { path: PathBuf },
    EnterCommandMode,
    CancelCommandMode,
    CommandPushChar(char),
    CommandBackspace,
    SubmitCommandLine,
    ExecuteExCommand(String),
    SetViewportSize { width: u16, height: u16 },
    Quit,
}

/// Parsed ex-command actions supported in Milestone 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExCommand {
    Quit,
    Edit(PathBuf),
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
        "q" | "quit" => {
            if rest.is_empty() {
                Ok(ExCommand::Quit)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "e" | "edit" => {
            if rest.is_empty() {
                Err(ExParseError::MissingArgument {
                    command: cmd.to_string(),
                })
            } else {
                Ok(ExCommand::Edit(PathBuf::from(rest)))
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
    fn parse_ex_command_handles_quit_edit_empty_and_errors() {
        assert_eq!(parse_ex_command("q"), Ok(ExCommand::Quit));
        assert_eq!(parse_ex_command("  quit  "), Ok(ExCommand::Quit));
        assert_eq!(
            parse_ex_command("e src/main.rs"),
            Ok(ExCommand::Edit(PathBuf::from("src/main.rs")))
        );
        assert_eq!(
            parse_ex_command("edit  my notes.txt "),
            Ok(ExCommand::Edit(PathBuf::from("my notes.txt")))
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
            parse_ex_command("wq").unwrap_err().to_string(),
            "E492: Not a vix command: wq"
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
            Command::OpenFile {
                path: PathBuf::from("src/main.rs"),
            },
            Command::SetViewportSize {
                width: 80,
                height: 24,
            },
            Command::Quit,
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
    }
}
