use serde::{Deserialize, Serialize};

use crate::key::KeyEvent;
use crate::layout_tree::{DocId, SplitAxis};
use crate::picker::PickerKind;
use crate::search::SearchDirection;

pub const MAX_COUNT: usize = 100_000;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Operator {
    Delete,
    Change,
    Yank,
    Format,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum VisualKind {
    Char,
    Line,
    Block,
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
    ParagraphBackward,
    ParagraphForward,
    ScreenTop,
    ScreenMiddle,
    ScreenBottom,
    LineLastNonBlank,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub enum SubstituteRange {
    CurrentLine,
    AllLines,
    VisualRange,
}

/// Filter controlling which buffer kinds appear in the top tabline and tab navigation.
#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq, Default)]
pub enum TablineFilter {
    #[default]
    All,
    Files,
    Agents,
    Terminals,
}

impl TablineFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Files => "files",
            Self::Agents => "agents",
            Self::Terminals => "terms",
        }
    }

    pub fn matches(self, kind: crate::terminal_buf::BufferKind) -> bool {
        match self {
            Self::All => true,
            Self::Files => kind == crate::terminal_buf::BufferKind::File,
            Self::Agents => kind == crate::terminal_buf::BufferKind::Agent,
            Self::Terminals => kind == crate::terminal_buf::BufferKind::Terminal,
        }
    }
}

/// Canonical serializable command bus representing all state mutations.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum Command {
    ToggleGit,
    CloseGit,
    FocusGitSidebar,
    FocusGitDiff,
    GitMove {
        down: bool,
        count: usize,
    },
    GitJumpTop,
    GitJumpBottom,
    GitHalfPage {
        down: bool,
    },
    GitPage {
        down: bool,
    },
    GitScreenPos(ViewportAlign),
    GitAlignViewport(ViewportAlign),
    GitHorizontalScroll(isize),
    GitLineStart,
    GitLineEnd,
    GitJumpHunk {
        next: bool,
    },
    GitJumpFile {
        next: bool,
    },
    GitStage,
    GitUnstage,
    GitStageAll,
    GitUnstageAll,
    GitStartDiscard,
    GitStartCommit,
    GitRefresh,
    GitToggleView,
    GitOpenSelected,
    GitYankLine,
    GitStartComment,
    GitToggleCommentResolved,
    GitStartDeleteComment,
    GitJumpComment {
        next: bool,
    },
    GitPromptChar(char),
    GitPromptBackspace,
    GitPromptDelete,
    GitPromptMoveLeft,
    GitPromptMoveRight,
    GitPromptHome,
    GitPromptEnd,
    GitPromptConfirm,
    GitPromptCancel,

    OpenHelp(Option<String>),
    SetSyntax(Option<bool>),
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
        #[serde(default)]
        move_cursor_after: bool,
    },
    PasteText(String),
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
    FocusEditor,
    ToggleExplorer,
    OpenExplorerAt(std::path::PathBuf),
    CloseExplorer,
    FocusExplorer,
    ExplorerMove {
        down: bool,
        count: usize,
    },
    ExplorerJumpTop,
    ExplorerJumpBottom,
    ExplorerHalfPage {
        down: bool,
    },
    ExplorerOpen {
        split: Option<SplitAxis>,
    },
    ExplorerCollapseOrParent,
    ExplorerToggleHidden,
    ExplorerRefresh,
    ExplorerStartCreate,
    ExplorerStartRename,
    ExplorerStartDelete,
    ExplorerCopy,
    ExplorerCut,
    ExplorerPaste,
    ExplorerCopyRelativePath,
    ExplorerPromptChar(char),
    ExplorerPromptBackspace,
    ExplorerPromptDelete,
    ExplorerPromptMoveLeft,
    ExplorerPromptMoveRight,
    ExplorerPromptHome,
    ExplorerPromptEnd,
    ExplorerPromptConfirm,
    ExplorerPromptCancel,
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
    SearchWordUnderCursor {
        backward: bool,
    },
    Substitute {
        range: SubstituteRange,
        pattern: String,
        replacement: String,
        global: bool,
    },
    FormatBuffer,
    IndentLines {
        outdent: bool,
        count: usize,
        visual: bool,
    },
    SetMark(char),
    JumpToMark {
        mark: char,
        exact_col: bool,
    },
    JumpListStep {
        forward: bool,
    },
    JumpToLine(usize),
    AdjustNumber {
        delta: isize,
        count: usize,
    },
    SwapVisualAnchor,
    ReselectVisual,
    VisualBlockInsert {
        append: bool,
    },
    PromptMoveLeft,
    PromptMoveRight,
    PromptMoveHome,
    PromptMoveEnd,
    PromptDelete,
    PromptHistoryPrev,
    PromptHistoryNext,
    PromptComplete {
        reverse: bool,
    },
    SetRelativeNumber(Option<bool>),
    SplitPane {
        axis: SplitAxis,
        path: Option<PathBuf>,
    },
    FocusPane(Direction),
    FocusNextPane,
    ClosePane {
        force: bool,
    },
    CloseOtherPanes,
    NextBuffer,
    PrevBuffer,
    SwitchBuffer(usize),
    SelectBufferByIndex(usize),
    DeleteBuffer {
        force: bool,
    },
    ListBuffers,
    QuitAll {
        force: bool,
    },
    WriteAll,
    WriteQuitAll,
    OpenPicker(PickerKind),
    ClosePicker,
    PickerPushChar(char),
    PickerBackspace,
    PickerMoveUp,
    PickerMoveDown,
    PickerSelect {
        split: Option<SplitAxis>,
    },
    PickerPersist,
    SetWrap(Option<bool>),
    SetTabline(Option<bool>),
    SetTransparentBg(Option<bool>),
    SetClipboard(String),
    SetTheme(Option<String>),
    SetLanguage(Option<String>),
    ReloadConfig(Option<PathBuf>),
    MoveVisualLine {
        down: bool,
        count: usize,
    },
    OpenPerf,
    OpenTerminal {
        command: Option<String>,
        as_agent: bool,
        split: Option<SplitAxis>,
    },
    EnterTerminalMode,
    ExitTerminalMode,
    SendTerminalKey(KeyEvent),
    KillTerminal {
        doc_id: Option<DocId>,
    },
    RestartTerminal {
        doc_id: Option<DocId>,
        #[serde(default)]
        force_fresh: bool,
    },
    RenameSession {
        doc_id: Option<DocId>,
        name: String,
    },
    JumpPromptZone {
        next: bool,
    },
    OpenTermComment,
    TermCommentJump {
        forward: bool,
    },
    TermCommentPushChar(char),
    TermCommentBackspace,
    TermCommentDelete,
    TermCommentCursorLeft,
    TermCommentCursorRight,
    TermCommentCursorHome,
    TermCommentCursorEnd,
    TermCommentSubmit {
        send_to_pty: bool,
    },
    TermCommentToggleResolve,
    TermCommentDeleteEntry,
    TermCommentCancel,
    DismissAttentionToast,
    ToggleAgentsPanel,
    AgentsMoveUp,
    AgentsMoveDown,
    AgentsOpenSelected,
    AgentsNewTerminal,
    AgentsPromptNewAgent,
    AgentsPromptRename,
    AgentsRestartSelected,
    AgentsPromptKill,
    AgentsCycleFilter,
    AgentsToggleScope,
    JumpUrgentAgent {
        next: bool,
    },
    AgentsFocusEditor,
    AgentsPromptSubmit,
    AgentsPromptCancel,
    AgentsPromptPushChar(char),
    AgentsPromptBackspace,
    ToggleWorkspacesSidebar,
    CycleSidebarTab {
        next: bool,
    },
    SidebarFilterStart,
    SidebarFilterChar(char),
    SidebarFilterBackspace,
    SidebarFilterDelete,
    SidebarFilterMoveLeft,
    SidebarFilterMoveRight,
    SidebarFilterHome,
    SidebarFilterEnd,
    SidebarFilterConfirm,
    SidebarFilterCancel,
    WorkspacesSidebarMove {
        down: bool,
        count: usize,
    },
    WorkspacesSidebarJumpTop,
    WorkspacesSidebarJumpBottom,
    WorkspacesSidebarSelect,
    WorkspacesPromptAddFolder,
    WorkspacesPromptNewWorktree,
    WorkspacesPromptRename,
    WorkspacesTogglePin,
    WorkspacesPromptRemove,
    WorkspacesPromptChar(char),
    WorkspacesPromptBackspace,
    WorkspacesPromptTab,
    WorkspacesPromptToggleBase,
    WorkspacesPromptSubmit {
        spawn_agent: bool,
    },
    WorkspacesPromptUnregister,
    WorkspacesPromptDeleteWorktree {
        force: bool,
    },
    WorkspacesPromptCancel,
    SetTablineFilter(TablineFilter),
    PickerCycleFilter,
    OpenGlobalSearch {
        initial_query: Option<String>,
    },
    CloseGlobalSearch,
    GlobalSearchPushChar(char),
    GlobalSearchBackspace,
    GlobalSearchDelete,
    GlobalSearchCursorLeft,
    GlobalSearchCursorRight,
    GlobalSearchCursorHome,
    GlobalSearchCursorEnd,
    GlobalSearchHistoryPrev,
    GlobalSearchHistoryNext,
    GlobalSearchMoveUp,
    GlobalSearchMoveDown,
    GlobalSearchMoveTop,
    GlobalSearchMoveBottom,
    GlobalSearchPageUp,
    GlobalSearchPageDown,
    GlobalSearchSetNavMode(bool),
    GlobalSearchCycleFilter {
        reverse: bool,
    },
    GlobalSearchCycleCase,
    GlobalSearchToggleRegex,
    GlobalSearchToggleHidden,
    GlobalSearchSelect {
        split: Option<SplitAxis>,
    },
    LspGotoDefinition,
    LspGotoDeclaration,
    LspGotoImplementation,
    LspGotoTypeDefinition,
    LspReferences,
    OpenTerminalFileLink,
    DismissPreviewPane,
    LspHover,
    LspHoverScroll {
        down: bool,
        page: bool,
    },
    LspHoverClose,
    LspNextDiagnostic,
    LspPrevDiagnostic,
    OpenDiagnostics,
    LspPickerMoveUp,
    LspPickerMoveDown,
    LspPickerConfirm,
    LspPickerClose,
    LspPickerToggleScope,
    LspInfo,
    LspRestart {
        lang: Option<String>,
    },
    LspStop {
        lang: Option<String>,
    },
    NextWorkspace,
    PrevWorkspace,
    SwitchWorkspace {
        target: String,
    },
    AddWorkspace {
        path: PathBuf,
    },
    CloseWorkspace {
        force: bool,
    },
    OpenRecentWorkspace {
        index: usize,
    },
    CreateWorktree {
        branch: String,
        base: Option<String>,
        spawn_agent: bool,
    },
    TabNew {
        path: Option<PathBuf>,
    },
    TabTerm {
        command: Option<String>,
        as_agent: bool,
    },
    TabClose {
        force: bool,
    },
    TabOnly {
        force: bool,
    },
    TabRename(String),
    NextTab,
    PrevTab,
    SelectTabByIndex(usize),
    BreakPaneToTab,
    ToggleZoomPane,
    ResizePane {
        axis: SplitAxis,
        grow: bool,
        steps: u16,
    },
    EqualizePanes,
    DragSplit {
        area: crate::layout_tree::LayoutRect,
        handle: crate::layout_tree::SplitDragHandle,
        col: u16,
        row: u16,
    },
    AlternateBuffer,
    DetachClient,
    KillServer {
        force: bool,
    },
}

/// Parsed ex-command actions supported in Milestone 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExCommand {
    Git,
    Explorer,
    Help(Option<String>),
    Quit {
        force: bool,
    },
    Write(Option<PathBuf>),
    WriteQuit(Option<PathBuf>),
    Edit {
        path: PathBuf,
        force: bool,
    },
    SetSyntax(Option<bool>),
    Reload {
        force: bool,
    },
    NoHighlight,
    Empty,
    GotoLine(usize),
    Substitute {
        range: SubstituteRange,
        pattern: String,
        replacement: String,
        global: bool,
    },
    SetRelativeNumber(Option<bool>),
    Split {
        axis: SplitAxis,
        path: Option<PathBuf>,
    },
    Only,
    NextBuffer,
    PrevBuffer,
    SwitchBuffer(usize),
    DeleteBuffer {
        force: bool,
    },
    ListBuffers,
    QuitAll {
        force: bool,
    },
    WriteAll,
    WriteQuitAll,
    Perf,
    SetWrap(Option<bool>),
    SetTabline(Option<bool>),
    SetTransparentBg(Option<bool>),
    SetClipboard(String),
    SetTheme(Option<String>),
    SetLanguage(Option<String>),
    ReloadConfig(Option<PathBuf>),
    OpenTerminal {
        command: Option<String>,
        as_agent: bool,
        split: Option<SplitAxis>,
    },
    RenameSession(String),
    RestartTerminal {
        force_fresh: bool,
    },
    Agents,
    SetTablineFilter(TablineFilter),
    GlobalSearch(Option<String>),
    Format,
    Diagnostics,
    LspInfo,
    LspRestart(Option<String>),
    LspStop(Option<String>),
    WorkspacePicker,
    WorkspaceSwitchOrAdd(String),
    WorkspaceAdd(PathBuf),
    WorkspaceClose {
        force: bool,
    },
    WorkspaceWorktree {
        branch: String,
        base: Option<String>,
    },
    TabNew(Option<PathBuf>),
    TabTerm {
        command: Option<String>,
        as_agent: bool,
    },
    TabClose {
        force: bool,
    },
    TabOnly {
        force: bool,
    },
    TabRename(String),
    NextTab,
    PrevTab,
    AlternateBuffer,
    Detach,
    KillServer {
        force: bool,
    },
}

/// Errors arising during ex-command line parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExParseError {
    MissingArgument { command: String },
    UnknownCommand(String),
    InvalidLineNumber(String),
    InvalidSubstitute(String),
    UnknownOption(String),
}

impl std::fmt::Display for ExParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownCommand(cmd) => write!(f, "E492: Not a vix command: {cmd}"),
            Self::InvalidLineNumber(l) => write!(f, "Invalid line number: {}", l),
            Self::InvalidSubstitute(s) => write!(f, "Invalid substitute command: {}", s),
            Self::UnknownOption(opt) => write!(f, "E518: Unknown option: {opt}"),
            Self::MissingArgument { command } => {
                write!(f, "E471: Argument required: :{command} <path>")
            }
        }
    }
}

impl std::error::Error for ExParseError {}

/// Parses an ex-command line input into a typed `ExCommand`.
#[allow(clippy::manual_strip)]
pub fn parse_ex_command(input: &str) -> Result<ExCommand, ExParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(ExCommand::Empty);
    }

    if let Ok(line_num) = trimmed.parse::<usize>() {
        if line_num == 0 {
            return Err(ExParseError::InvalidLineNumber(trimmed.to_string()));
        }
        return Ok(ExCommand::GotoLine(line_num));
    }

    let mut sub_range = SubstituteRange::CurrentLine;
    let mut cmd_start = trimmed;

    if trimmed.starts_with("'<,'>") {
        sub_range = SubstituteRange::VisualRange;
        cmd_start = &trimmed["'<,'>".len()..];
    } else if trimmed.starts_with('%') {
        sub_range = SubstituteRange::AllLines;
        cmd_start = &trimmed[1..];
    }

    if cmd_start.starts_with('s') {
        let is_substitute_word = cmd_start.starts_with("substitute");
        let after_s = if is_substitute_word {
            &cmd_start["substitute".len()..]
        } else {
            &cmd_start[1..]
        };

        if after_s.is_empty() || after_s.chars().next().unwrap().is_alphanumeric() {
            if after_s.is_empty() {
                return Err(ExParseError::InvalidSubstitute(trimmed.to_string()));
            }
        } else {
            let delim = after_s.chars().next().unwrap();
            let rest = &after_s[delim.len_utf8()..];
            let mut parts = Vec::new();
            let mut current = String::new();
            let mut escaped = false;

            for c in rest.chars() {
                if escaped {
                    current.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == delim {
                    parts.push(current.clone());
                    current.clear();
                } else {
                    current.push(c);
                }
            }
            parts.push(current);

            if parts.len() < 2 {
                return Err(ExParseError::InvalidSubstitute(trimmed.to_string()));
            }

            let pattern = parts[0].clone();
            let replacement = parts[1].clone();
            let flags_str = if parts.len() > 2 {
                parts[2].clone()
            } else {
                String::new()
            };
            let global = flags_str.contains('g');

            return Ok(ExCommand::Substitute {
                range: sub_range,
                pattern,
                replacement,
                global,
            });
        }
    }

    let (cmd, rest) = match trimmed.find(|c: char| c.is_ascii_whitespace()) {
        Some(idx) => (&trimmed[..idx], &trimmed[idx..]),
        None => (trimmed, ""),
    };
    let rest = rest.trim();

    match cmd {
        "G" | "Git" | "git" => Ok(ExCommand::Git),
        "syntax" | "syntax!" => {
            let force = cmd.ends_with('!');
            if rest.is_empty() {
                if force {
                    Ok(ExCommand::SetSyntax(None))
                } else {
                    Err(ExParseError::UnknownOption(
                        "syntax requires on/off/toggle or !".to_string(),
                    ))
                }
            } else {
                match rest {
                    "on" => Ok(ExCommand::SetSyntax(Some(true))),
                    "off" => Ok(ExCommand::SetSyntax(Some(false))),
                    "toggle" => Ok(ExCommand::SetSyntax(None)),
                    _ => Err(ExParseError::UnknownOption(rest.to_string())),
                }
            }
        }
        "Ex" | "ex" | "Explorer" | "explorer" => {
            if rest.is_empty() {
                Ok(ExCommand::Explorer)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "h" | "help" => {
            let topic = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::Help(topic))
        }
        "perf" => {
            if rest.is_empty() {
                Ok(ExCommand::Perf)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "Format" | "format" | "Fmt" | "fmt" => {
            if rest.is_empty() {
                Ok(ExCommand::Format)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "Diagnostics" | "diagnostics" | "Diag" | "diag" => {
            if rest.is_empty() {
                Ok(ExCommand::Diagnostics)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "LspInfo" | "lspinfo" | "lspInfo" => {
            if rest.is_empty() {
                Ok(ExCommand::LspInfo)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "LspRestart" | "lsprestart" | "lspRestart" => {
            let lang = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::LspRestart(lang))
        }
        "LspStop" | "lspstop" | "lspStop" => {
            let lang = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::LspStop(lang))
        }
        "q" | "quit" | "q!" | "quit!" => {
            if rest.is_empty() {
                let force = cmd.ends_with('!');
                Ok(ExCommand::Quit { force })
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "sp" | "split" | "vsp" | "vsplit" => {
            let axis = if cmd.starts_with('v') {
                SplitAxis::Vertical
            } else {
                SplitAxis::Horizontal
            };
            let path = if rest.is_empty() {
                None
            } else {
                Some(crate::expand_tilde(std::path::Path::new(rest)))
            };
            Ok(ExCommand::Split { axis, path })
        }
        "only" => Ok(ExCommand::Only),
        "bn" | "bnext" => Ok(ExCommand::NextBuffer),
        "bp" | "bprev" | "bprevious" => Ok(ExCommand::PrevBuffer),
        "b#" | "buffer#" => {
            if rest.is_empty() {
                Ok(ExCommand::AlternateBuffer)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "b" | "buffer" => {
            if rest == "#" {
                Ok(ExCommand::AlternateBuffer)
            } else if let Ok(n) = rest.parse::<usize>() {
                if n > 0 {
                    Ok(ExCommand::SwitchBuffer(n))
                } else {
                    Err(ExParseError::UnknownCommand(format!("{} {}", cmd, rest)))
                }
            } else {
                Err(ExParseError::UnknownCommand(format!("{} {}", cmd, rest)))
            }
        }
        "bd" | "bdelete" | "bd!" | "bdelete!" => {
            let force = cmd.ends_with('!');
            Ok(ExCommand::DeleteBuffer { force })
        }
        "ls" | "buffers" => Ok(ExCommand::ListBuffers),
        "qa" | "qall" | "qa!" | "qall!" => {
            let force = cmd.ends_with('!');
            Ok(ExCommand::QuitAll { force })
        }
        "wa" | "wall" => Ok(ExCommand::WriteAll),
        "wqa" | "wqall" | "xa" => Ok(ExCommand::WriteQuitAll),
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
        "set" => {
            if rest.is_empty() {
                Err(ExParseError::UnknownOption("".to_string()))
            } else {
                match rest {
                    "rnu" | "relativenumber" => Ok(ExCommand::SetRelativeNumber(Some(true))),
                    "nornu" | "norelativenumber" => Ok(ExCommand::SetRelativeNumber(Some(false))),
                    "rnu!" | "relativenumber!" => Ok(ExCommand::SetRelativeNumber(None)),
                    "syntax" => Ok(ExCommand::SetSyntax(Some(true))),
                    "nosyntax" => Ok(ExCommand::SetSyntax(Some(false))),
                    "syntax!" => Ok(ExCommand::SetSyntax(None)),
                    "wrap" => Ok(ExCommand::SetWrap(Some(true))),
                    "nowrap" => Ok(ExCommand::SetWrap(Some(false))),
                    "wrap!" => Ok(ExCommand::SetWrap(None)),
                    "tabline" | "tl" => Ok(ExCommand::SetTabline(Some(true))),
                    "notabline" | "notl" => Ok(ExCommand::SetTabline(Some(false))),
                    "tabline!" | "tl!" => Ok(ExCommand::SetTabline(None)),
                    "transparent_bg" | "transbg" | "trans" => {
                        Ok(ExCommand::SetTransparentBg(Some(true)))
                    }
                    "notransparent_bg" | "notransbg" | "notrans" => {
                        Ok(ExCommand::SetTransparentBg(Some(false)))
                    }
                    "transparent_bg!" | "transbg!" | "trans!" => {
                        Ok(ExCommand::SetTransparentBg(None))
                    }
                    _ => {
                        if let Some(val) = rest
                            .strip_prefix("clipboard=")
                            .or_else(|| rest.strip_prefix("cb="))
                        {
                            let normalized = val.trim().to_lowercase();
                            if crate::config::is_valid_clipboard(&normalized) {
                                Ok(ExCommand::SetClipboard(normalized))
                            } else {
                                Err(ExParseError::UnknownOption(rest.to_string()))
                            }
                        } else {
                            Err(ExParseError::UnknownOption(rest.to_string()))
                        }
                    }
                }
            }
        }
        "colorscheme" | "colo" | "theme" => {
            let arg = if rest.is_empty() {
                None
            } else {
                Some(rest.to_lowercase())
            };
            Ok(ExCommand::SetTheme(arg))
        }
        "lang" | "ft" | "filetype" => {
            let arg = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::SetLanguage(arg))
        }
        "source" | "so" | "reload" => {
            let path = if rest.is_empty() {
                None
            } else {
                Some(crate::expand_tilde(std::path::Path::new(rest)))
            };
            Ok(ExCommand::ReloadConfig(path))
        }
        "term" | "terminal" => {
            let command = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::OpenTerminal {
                command,
                as_agent: false,
                split: None,
            })
        }
        "vterm" => {
            let command = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::OpenTerminal {
                command,
                as_agent: false,
                split: Some(SplitAxis::Vertical),
            })
        }
        "sterm" => {
            let command = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::OpenTerminal {
                command,
                as_agent: false,
                split: Some(SplitAxis::Horizontal),
            })
        }
        "agent" => {
            let command = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::OpenTerminal {
                command,
                as_agent: true,
                split: None,
            })
        }
        "rename" => {
            if rest.is_empty() {
                Err(ExParseError::MissingArgument {
                    command: cmd.to_string(),
                })
            } else {
                Ok(ExCommand::RenameSession(rest.to_string()))
            }
        }
        cmd if cmd.eq_ignore_ascii_case("termrestart")
            || cmd.eq_ignore_ascii_case("termresume") =>
        {
            if rest.is_empty() {
                Ok(ExCommand::RestartTerminal { force_fresh: false })
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        cmd if cmd.eq_ignore_ascii_case("termrestart!") => {
            if rest.is_empty() {
                Ok(ExCommand::RestartTerminal { force_fresh: true })
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "Agents" | "Agent" | "agents" => {
            if rest.is_empty() {
                Ok(ExCommand::Agents)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "Rg" | "rg" | "Grep" | "grep" => {
            let query = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::GlobalSearch(query))
        }
        cmd if cmd.eq_ignore_ascii_case("tabs") => {
            if rest.is_empty() {
                Err(ExParseError::UnknownOption(
                    "tabs requires all|files|agents|terms".to_string(),
                ))
            } else {
                match rest.to_lowercase().as_str() {
                    "all" => Ok(ExCommand::SetTablineFilter(TablineFilter::All)),
                    "files" => Ok(ExCommand::SetTablineFilter(TablineFilter::Files)),
                    "agents" => Ok(ExCommand::SetTablineFilter(TablineFilter::Agents)),
                    "terms" | "terminals" => {
                        Ok(ExCommand::SetTablineFilter(TablineFilter::Terminals))
                    }
                    _ => Err(ExParseError::UnknownOption(rest.to_string())),
                }
            }
        }
        "ws" | "workspace" => {
            if rest.is_empty() {
                Ok(ExCommand::WorkspacePicker)
            } else if rest == "close" {
                Ok(ExCommand::WorkspaceClose { force: false })
            } else if rest == "close!" {
                Ok(ExCommand::WorkspaceClose { force: true })
            } else if rest == "add" {
                Err(ExParseError::UnknownOption(
                    "ws add requires a path".to_string(),
                ))
            } else if let Some(path_str) = rest.strip_prefix("add ") {
                let trimmed = path_str.trim();
                if trimmed.is_empty() {
                    Err(ExParseError::UnknownOption(
                        "ws add requires a path".to_string(),
                    ))
                } else {
                    Ok(ExCommand::WorkspaceAdd(crate::expand_tilde(
                        std::path::Path::new(trimmed),
                    )))
                }
            } else if rest == "wt" {
                Err(ExParseError::MissingArgument {
                    command: "ws wt".to_string(),
                })
            } else if let Some(wt_args) = rest.strip_prefix("wt ") {
                let mut parts = wt_args.split_whitespace();
                let Some(branch) = parts.next() else {
                    return Err(ExParseError::MissingArgument {
                        command: "ws wt".to_string(),
                    });
                };
                let base = parts.next().map(|s| s.to_string());
                if parts.next().is_some() {
                    return Err(ExParseError::UnknownOption(wt_args.trim().to_string()));
                }
                Ok(ExCommand::WorkspaceWorktree {
                    branch: branch.to_string(),
                    base,
                })
            } else {
                Ok(ExCommand::WorkspaceSwitchOrAdd(rest.to_string()))
            }
        }
        "tabnew" | "tabe" | "tabedit" => {
            let path = if rest.is_empty() {
                None
            } else {
                Some(crate::expand_tilde(std::path::Path::new(rest)))
            };
            Ok(ExCommand::TabNew(path))
        }
        "tabterm" => {
            let command = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::TabTerm {
                command,
                as_agent: false,
            })
        }
        "tabagent" => {
            let command = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
            Ok(ExCommand::TabTerm {
                command,
                as_agent: true,
            })
        }
        "tabc" | "tabclose" | "tabc!" | "tabclose!" => {
            if rest.is_empty() {
                Ok(ExCommand::TabClose {
                    force: cmd.ends_with('!'),
                })
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "tabo" | "tabonly" | "tabo!" | "tabonly!" => {
            if rest.is_empty() {
                Ok(ExCommand::TabOnly {
                    force: cmd.ends_with('!'),
                })
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "tabn" | "tabnext" => {
            if rest.is_empty() {
                Ok(ExCommand::NextTab)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "tabp" | "tabprev" | "tabprevious" => {
            if rest.is_empty() {
                Ok(ExCommand::PrevTab)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "tabr" | "tabrename" => Ok(ExCommand::TabRename(rest.to_string())),
        "detach" | "det" => {
            if rest.is_empty() {
                Ok(ExCommand::Detach)
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        "kill-server" | "kill-server!" | "killserver" | "killserver!" => {
            if rest.is_empty() {
                Ok(ExCommand::KillServer {
                    force: cmd.ends_with('!'),
                })
            } else {
                Err(ExParseError::UnknownCommand(format!("{cmd} {rest}")))
            }
        }
        _ => Err(ExParseError::UnknownCommand(cmd.to_string())),
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn parse_ex_command_task1() {
        assert_eq!(
            parse_ex_command("set wrap"),
            Ok(ExCommand::SetWrap(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set nowrap"),
            Ok(ExCommand::SetWrap(Some(false)))
        );
        assert_eq!(parse_ex_command("set wrap!"), Ok(ExCommand::SetWrap(None)));

        assert_eq!(parse_ex_command("colo"), Ok(ExCommand::SetTheme(None)));
        assert_eq!(parse_ex_command("theme"), Ok(ExCommand::SetTheme(None)));
        assert_eq!(
            parse_ex_command("theme tokyo-night"),
            Ok(ExCommand::SetTheme(Some("tokyo-night".to_string())))
        );
        assert_eq!(
            parse_ex_command("colorscheme GruvBox"),
            Ok(ExCommand::SetTheme(Some("gruvbox".to_string())))
        );

        assert_eq!(parse_ex_command("so"), Ok(ExCommand::ReloadConfig(None)));
        assert_eq!(
            parse_ex_command("source ~/.vixrc"),
            Ok(ExCommand::ReloadConfig(Some(crate::expand_tilde(
                std::path::Path::new("~/.vixrc")
            ))))
        );
        assert_eq!(
            parse_ex_command("reload foo.toml"),
            Ok(ExCommand::ReloadConfig(Some(std::path::PathBuf::from(
                "foo.toml"
            ))))
        );
    }

    #[test]
    fn parse_ex_format_aliases() {
        assert_eq!(parse_ex_command("Format"), Ok(ExCommand::Format));
        assert_eq!(parse_ex_command("format"), Ok(ExCommand::Format));
        assert_eq!(parse_ex_command("Fmt"), Ok(ExCommand::Format));
        assert_eq!(parse_ex_command("fmt"), Ok(ExCommand::Format));
    }

    #[test]
    fn parse_ex_command_syntax() {
        assert_eq!(
            parse_ex_command("syntax on"),
            Ok(ExCommand::SetSyntax(Some(true)))
        );
        assert_eq!(
            parse_ex_command("syntax off"),
            Ok(ExCommand::SetSyntax(Some(false)))
        );
        assert_eq!(
            parse_ex_command("syntax toggle"),
            Ok(ExCommand::SetSyntax(None))
        );
        assert_eq!(parse_ex_command("syntax!"), Ok(ExCommand::SetSyntax(None)));
        assert_eq!(
            parse_ex_command("set syntax"),
            Ok(ExCommand::SetSyntax(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set nosyntax"),
            Ok(ExCommand::SetSyntax(Some(false)))
        );
        assert_eq!(
            parse_ex_command("set syntax!"),
            Ok(ExCommand::SetSyntax(None))
        );
        assert!(parse_ex_command("syntax foo").is_err());
    }

    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parse_ex_command_milestone_4_1() {
        assert_eq!(parse_ex_command("42"), Ok(ExCommand::GotoLine(42)));
        assert_eq!(
            parse_ex_command("0"),
            Err(ExParseError::InvalidLineNumber("0".to_string()))
        );

        assert_eq!(
            parse_ex_command("s/foo/bar/"),
            Ok(ExCommand::Substitute {
                range: SubstituteRange::CurrentLine,
                pattern: "foo".to_string(),
                replacement: "bar".to_string(),
                global: false,
            })
        );

        assert_eq!(
            parse_ex_command("%s/foo/bar/g"),
            Ok(ExCommand::Substitute {
                range: SubstituteRange::AllLines,
                pattern: "foo".to_string(),
                replacement: "bar".to_string(),
                global: true,
            })
        );

        assert_eq!(
            parse_ex_command("'<,'>s|a/b|c/d|g"),
            Ok(ExCommand::Substitute {
                range: SubstituteRange::VisualRange,
                pattern: "a/b".to_string(),
                replacement: "c/d".to_string(),
                global: true,
            })
        );

        assert_eq!(
            parse_ex_command("%s//new/g"),
            Ok(ExCommand::Substitute {
                range: SubstituteRange::AllLines,
                pattern: "".to_string(),
                replacement: "new".to_string(),
                global: true,
            })
        );

        assert_eq!(
            parse_ex_command("s/foo/bar"),
            Ok(ExCommand::Substitute {
                range: SubstituteRange::CurrentLine,
                pattern: "foo".to_string(),
                replacement: "bar".to_string(),
                global: false,
            })
        );

        assert_eq!(
            parse_ex_command("s/foo"),
            Err(ExParseError::InvalidSubstitute("s/foo".to_string()))
        );
    }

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
    fn parse_ex_command_set_tabline() {
        assert_eq!(
            parse_ex_command("set tabline"),
            Ok(ExCommand::SetTabline(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set tl"),
            Ok(ExCommand::SetTabline(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set notabline"),
            Ok(ExCommand::SetTabline(Some(false)))
        );
        assert_eq!(
            parse_ex_command("set notl"),
            Ok(ExCommand::SetTabline(Some(false)))
        );
        assert_eq!(
            parse_ex_command("set tabline!"),
            Ok(ExCommand::SetTabline(None))
        );
        assert_eq!(parse_ex_command("set tl!"), Ok(ExCommand::SetTabline(None)));
    }

    #[test]
    fn parse_ex_command_set_transparent_bg() {
        assert_eq!(
            parse_ex_command("set transparent_bg"),
            Ok(ExCommand::SetTransparentBg(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set transbg"),
            Ok(ExCommand::SetTransparentBg(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set notransparent_bg"),
            Ok(ExCommand::SetTransparentBg(Some(false)))
        );
        assert_eq!(
            parse_ex_command("set notransbg"),
            Ok(ExCommand::SetTransparentBg(Some(false)))
        );
        assert_eq!(
            parse_ex_command("set transparent_bg!"),
            Ok(ExCommand::SetTransparentBg(None))
        );
        assert_eq!(
            parse_ex_command("set transbg!"),
            Ok(ExCommand::SetTransparentBg(None))
        );
        assert_eq!(
            parse_ex_command("set trans"),
            Ok(ExCommand::SetTransparentBg(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set notrans"),
            Ok(ExCommand::SetTransparentBg(Some(false)))
        );
        assert_eq!(
            parse_ex_command("set trans!"),
            Ok(ExCommand::SetTransparentBg(None))
        );
    }

    #[test]
    fn parse_ex_command_set_clipboard() {
        assert_eq!(
            parse_ex_command("set clipboard=unnamedplus"),
            Ok(ExCommand::SetClipboard("unnamedplus".to_string()))
        );
        assert_eq!(
            parse_ex_command("set clipboard=unnamed"),
            Ok(ExCommand::SetClipboard("unnamed".to_string()))
        );
        assert_eq!(
            parse_ex_command("set clipboard="),
            Ok(ExCommand::SetClipboard(String::new()))
        );
        assert_eq!(
            parse_ex_command("set clipboard=UnnamedPlus"),
            Ok(ExCommand::SetClipboard("unnamedplus".to_string()))
        );
        assert_eq!(
            parse_ex_command("set cb=unnamedplus"),
            Ok(ExCommand::SetClipboard("unnamedplus".to_string()))
        );
        assert!(parse_ex_command("set clipboard=bogus").is_err());
    }

    #[test]
    fn parse_ex_command_set_language() {
        assert_eq!(parse_ex_command("lang"), Ok(ExCommand::SetLanguage(None)));
        assert_eq!(parse_ex_command("ft"), Ok(ExCommand::SetLanguage(None)));
        assert_eq!(
            parse_ex_command("filetype"),
            Ok(ExCommand::SetLanguage(None))
        );
        assert_eq!(
            parse_ex_command("lang toml"),
            Ok(ExCommand::SetLanguage(Some("toml".to_string())))
        );
        assert_eq!(
            parse_ex_command("ft py"),
            Ok(ExCommand::SetLanguage(Some("py".to_string())))
        );
        assert_eq!(
            parse_ex_command("filetype   none  "),
            Ok(ExCommand::SetLanguage(Some("none".to_string())))
        );
        assert_eq!(
            parse_ex_command("lang auto"),
            Ok(ExCommand::SetLanguage(Some("auto".to_string())))
        );
    }

    #[test]
    fn parse_ex_command_set_rnu() {
        assert_eq!(
            parse_ex_command("set rnu"),
            Ok(ExCommand::SetRelativeNumber(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set relativenumber"),
            Ok(ExCommand::SetRelativeNumber(Some(true)))
        );
        assert_eq!(
            parse_ex_command("set nornu"),
            Ok(ExCommand::SetRelativeNumber(Some(false)))
        );
        assert_eq!(
            parse_ex_command("set norelativenumber"),
            Ok(ExCommand::SetRelativeNumber(Some(false)))
        );
        assert_eq!(
            parse_ex_command("set rnu!"),
            Ok(ExCommand::SetRelativeNumber(None))
        );
        assert_eq!(
            parse_ex_command("set relativenumber!"),
            Ok(ExCommand::SetRelativeNumber(None))
        );
        assert_eq!(
            parse_ex_command("set foo"),
            Err(ExParseError::UnknownOption("foo".to_string()))
        );
        assert_eq!(
            parse_ex_command("set "),
            Err(ExParseError::UnknownOption("".to_string()))
        );
        assert_eq!(
            ExParseError::UnknownOption("foo".to_string()).to_string(),
            "E518: Unknown option: foo"
        );
    }

    #[test]
    fn command_serde_round_trip() {
        let commands = vec![
            Command::OpenPerf,
            Command::OpenHelp(None),
            Command::OpenHelp(Some("rnu".to_string())),
            Command::SetSyntax(Some(true)),
            Command::SetSyntax(Some(false)),
            Command::SetSyntax(None),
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
            Command::Motion {
                motion: Motion::ParagraphBackward,
                count: None,
            },
            Command::Motion {
                motion: Motion::ParagraphForward,
                count: None,
            },
            Command::Motion {
                motion: Motion::ScreenTop,
                count: None,
            },
            Command::Motion {
                motion: Motion::ScreenMiddle,
                count: None,
            },
            Command::Motion {
                motion: Motion::ScreenBottom,
                count: None,
            },
            Command::Motion {
                motion: Motion::LineLastNonBlank,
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
                move_cursor_after: false,
            },
            Command::Paste {
                before: false,
                count: 1,
                register: Some('"'),
                move_cursor_after: true,
            },
            Command::PasteText("leader = \" \"\nrelative_number = true\n".to_string()),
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
            Command::EnterVisual(VisualKind::Block),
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
            Command::SearchWordUnderCursor { backward: false },
            Command::Substitute {
                range: SubstituteRange::AllLines,
                pattern: "a".to_string(),
                replacement: "b".to_string(),
                global: true,
            },
            Command::IndentLines {
                outdent: true,
                count: 2,
                visual: false,
            },
            Command::SetMark('a'),
            Command::JumpToMark {
                mark: 'a',
                exact_col: true,
            },
            Command::JumpListStep { forward: false },
            Command::JumpToLine(42),
            Command::AdjustNumber {
                delta: -1,
                count: 2,
            },
            Command::SwapVisualAnchor,
            Command::ReselectVisual,
            Command::VisualBlockInsert { append: true },
            Command::VisualBlockInsert { append: false },
            Command::PromptMoveLeft,
            Command::PromptMoveRight,
            Command::PromptMoveHome,
            Command::PromptMoveEnd,
            Command::PromptDelete,
            Command::PromptHistoryPrev,
            Command::PromptHistoryNext,
            Command::PromptComplete { reverse: true },
            Command::PromptComplete { reverse: false },
            Command::SetRelativeNumber(Some(true)),
            Command::SetRelativeNumber(Some(false)),
            Command::SetRelativeNumber(None),
            Command::SetTabline(Some(true)),
            Command::SetTabline(Some(false)),
            Command::SetTabline(None),
            Command::SetTransparentBg(Some(true)),
            Command::SetTransparentBg(Some(false)),
            Command::SetTransparentBg(None),
            Command::SetClipboard("unnamedplus".to_string()),
            Command::SetClipboard("unnamed".to_string()),
            Command::SetClipboard(String::new()),
            Command::SplitPane {
                axis: SplitAxis::Horizontal,
                path: Some(PathBuf::from("test.rs")),
            },
            Command::FocusPane(Direction::Left),
            Command::FocusNextPane,
            Command::ClosePane { force: true },
            Command::CloseOtherPanes,
            Command::NextBuffer,
            Command::PrevBuffer,
            Command::SwitchBuffer(1),
            Command::SelectBufferByIndex(2),
            Command::DeleteBuffer { force: false },
            Command::ListBuffers,
            Command::QuitAll { force: true },
            Command::WriteAll,
            Command::WriteQuitAll,
            Command::OpenPicker(PickerKind::Files),
            Command::OpenPicker(PickerKind::Themes),
            Command::OpenPicker(PickerKind::Languages),
            Command::ClosePicker,
            Command::PickerPushChar('a'),
            Command::PickerBackspace,
            Command::PickerMoveUp,
            Command::PickerMoveDown,
            Command::PickerSelect { split: None },
            Command::PickerSelect {
                split: Some(SplitAxis::Vertical),
            },
            Command::PickerPersist,
            Command::SetLanguage(None),
            Command::SetLanguage(Some("toml".to_string())),
        ];

        for cmd in commands {
            let json = serde_json::to_string(&cmd).expect("serialize command");
            let round_tripped: Command = serde_json::from_str(&json).expect("deserialize command");
            assert_eq!(cmd, round_tripped);
        }

        let explorer_cmds = vec![
            Command::ToggleExplorer,
            Command::OpenExplorerAt(std::path::PathBuf::from("/tmp")),
            Command::CloseExplorer,
            Command::FocusExplorer,
            Command::FocusEditor,
            Command::ExplorerMove {
                down: true,
                count: 3,
            },
            Command::ExplorerJumpTop,
            Command::ExplorerJumpBottom,
            Command::ExplorerHalfPage { down: false },
            Command::ExplorerOpen { split: None },
            Command::ExplorerOpen {
                split: Some(SplitAxis::Vertical),
            },
            Command::ExplorerCollapseOrParent,
            Command::ExplorerToggleHidden,
            Command::ExplorerRefresh,
            Command::ExplorerStartCreate,
            Command::ExplorerStartRename,
            Command::ExplorerStartDelete,
            Command::ExplorerCopy,
            Command::ExplorerCut,
            Command::ExplorerPaste,
            Command::ExplorerCopyRelativePath,
            Command::ExplorerPromptChar('x'),
            Command::ExplorerPromptBackspace,
            Command::ExplorerPromptDelete,
            Command::ExplorerPromptMoveLeft,
            Command::ExplorerPromptMoveRight,
            Command::ExplorerPromptHome,
            Command::ExplorerPromptEnd,
            Command::ExplorerPromptConfirm,
            Command::ExplorerPromptCancel,
        ];
        for cmd in explorer_cmds {
            let json = serde_json::to_string(&cmd).unwrap();
            assert_eq!(cmd, serde_json::from_str(&json).unwrap());
        }

        let operators = vec![Operator::Delete, Operator::Change, Operator::Yank];
        for op in operators {
            let json = serde_json::to_string(&op).unwrap();
            assert_eq!(op, serde_json::from_str(&json).unwrap());
        }

        let ranges = vec![
            SubstituteRange::CurrentLine,
            SubstituteRange::AllLines,
            SubstituteRange::VisualRange,
        ];
        for r in ranges {
            let json = serde_json::to_string(&r).unwrap();
            assert_eq!(r, serde_json::from_str(&json).unwrap());
        }

        let visual_kinds = vec![VisualKind::Char, VisualKind::Line, VisualKind::Block];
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

        // Legacy Command::Paste JSON without `move_cursor_after` defaults to `false`.
        let legacy_paste_json = r#"{"Paste":{"before":false,"count":2,"register":"a"}}"#;
        let legacy_paste: Command =
            serde_json::from_str(legacy_paste_json).expect("deserialize legacy Paste");
        assert_eq!(
            legacy_paste,
            Command::Paste {
                before: false,
                count: 2,
                register: Some('a'),
                move_cursor_after: false,
            }
        );
    }
}

#[test]
fn parse_ex_command_milestone_5_split_buffer() {
    assert_eq!(
        parse_ex_command("sp"),
        Ok(ExCommand::Split {
            axis: SplitAxis::Horizontal,
            path: None
        })
    );
    assert_eq!(
        parse_ex_command("split"),
        Ok(ExCommand::Split {
            axis: SplitAxis::Horizontal,
            path: None
        })
    );
    assert_eq!(
        parse_ex_command("vsp foo.rs"),
        Ok(ExCommand::Split {
            axis: SplitAxis::Vertical,
            path: Some(PathBuf::from("foo.rs"))
        })
    );
    assert_eq!(
        parse_ex_command("vsplit bar.rs"),
        Ok(ExCommand::Split {
            axis: SplitAxis::Vertical,
            path: Some(PathBuf::from("bar.rs"))
        })
    );
    assert_eq!(parse_ex_command("only"), Ok(ExCommand::Only));
    assert_eq!(parse_ex_command("bn"), Ok(ExCommand::NextBuffer));
    assert_eq!(parse_ex_command("bnext"), Ok(ExCommand::NextBuffer));
    assert_eq!(parse_ex_command("bp"), Ok(ExCommand::PrevBuffer));
    assert_eq!(parse_ex_command("bprev"), Ok(ExCommand::PrevBuffer));
    assert_eq!(parse_ex_command("bprevious"), Ok(ExCommand::PrevBuffer));
    assert_eq!(parse_ex_command("b 2"), Ok(ExCommand::SwitchBuffer(2)));
    assert_eq!(parse_ex_command("buffer 3"), Ok(ExCommand::SwitchBuffer(3)));
    assert_eq!(
        parse_ex_command("bd"),
        Ok(ExCommand::DeleteBuffer { force: false })
    );
    assert_eq!(
        parse_ex_command("bdelete"),
        Ok(ExCommand::DeleteBuffer { force: false })
    );
    assert_eq!(
        parse_ex_command("bd!"),
        Ok(ExCommand::DeleteBuffer { force: true })
    );
    assert_eq!(
        parse_ex_command("bdelete!"),
        Ok(ExCommand::DeleteBuffer { force: true })
    );
    assert_eq!(parse_ex_command("ls"), Ok(ExCommand::ListBuffers));
    assert_eq!(parse_ex_command("buffers"), Ok(ExCommand::ListBuffers));
    assert_eq!(
        parse_ex_command("qa"),
        Ok(ExCommand::QuitAll { force: false })
    );
    assert_eq!(
        parse_ex_command("qall"),
        Ok(ExCommand::QuitAll { force: false })
    );
    assert_eq!(
        parse_ex_command("qa!"),
        Ok(ExCommand::QuitAll { force: true })
    );
    assert_eq!(
        parse_ex_command("qall!"),
        Ok(ExCommand::QuitAll { force: true })
    );
    assert_eq!(parse_ex_command("wa"), Ok(ExCommand::WriteAll));
    assert_eq!(parse_ex_command("wall"), Ok(ExCommand::WriteAll));
    assert_eq!(parse_ex_command("wqa"), Ok(ExCommand::WriteQuitAll));
    assert_eq!(parse_ex_command("wqall"), Ok(ExCommand::WriteQuitAll));
    assert_eq!(parse_ex_command("xa"), Ok(ExCommand::WriteQuitAll));
}

#[cfg(test)]
mod help_tests {
    use super::*;

    #[test]
    fn test_explorer_ex_command_parsing() {
        assert_eq!(parse_ex_command("Ex"), Ok(ExCommand::Explorer));
        assert_eq!(parse_ex_command("ex"), Ok(ExCommand::Explorer));
        assert_eq!(parse_ex_command("Explorer"), Ok(ExCommand::Explorer));
        assert_eq!(parse_ex_command("explorer"), Ok(ExCommand::Explorer));
    }

    #[test]
    fn test_help_ex_command_parsing() {
        assert_eq!(parse_ex_command("h"), Ok(ExCommand::Help(None)));
        assert_eq!(parse_ex_command("help"), Ok(ExCommand::Help(None)));
        assert_eq!(
            parse_ex_command("h rnu"),
            Ok(ExCommand::Help(Some("rnu".to_string())))
        );
        assert_eq!(
            parse_ex_command("help   options  "),
            Ok(ExCommand::Help(Some("options".to_string())))
        );
        assert_eq!(parse_ex_command("perf"), Ok(ExCommand::Perf));
        assert!(parse_ex_command("perf extra").is_err());
    }

    #[test]
    fn parse_ex_command_git() {
        assert_eq!(parse_ex_command("G"), Ok(ExCommand::Git));
        assert_eq!(parse_ex_command("Git"), Ok(ExCommand::Git));
        assert_eq!(parse_ex_command("git"), Ok(ExCommand::Git));
    }

    #[test]
    fn serde_git_commands() {
        let cmds = vec![
            Command::ToggleGit,
            Command::CloseGit,
            Command::FocusGitSidebar,
            Command::FocusGitDiff,
            Command::GitMove {
                down: true,
                count: 5,
            },
            Command::GitJumpTop,
            Command::GitJumpBottom,
            Command::GitHalfPage { down: false },
            Command::GitPage { down: true },
            Command::GitScreenPos(ViewportAlign::Center),
            Command::GitAlignViewport(ViewportAlign::Top),
            Command::GitHorizontalScroll(-4),
            Command::GitLineStart,
            Command::GitLineEnd,
            Command::GitJumpHunk { next: true },
            Command::GitJumpFile { next: false },
            Command::GitStage,
            Command::GitUnstage,
            Command::GitStageAll,
            Command::GitUnstageAll,
            Command::GitStartDiscard,
            Command::GitStartCommit,
            Command::GitRefresh,
            Command::GitToggleView,
            Command::GitOpenSelected,
            Command::GitYankLine,
            Command::GitStartComment,
            Command::GitToggleCommentResolved,
            Command::GitStartDeleteComment,
            Command::GitJumpComment { next: true },
            Command::GitPromptChar('c'),
            Command::GitPromptBackspace,
            Command::GitPromptDelete,
            Command::GitPromptMoveLeft,
            Command::GitPromptMoveRight,
            Command::GitPromptHome,
            Command::GitPromptEnd,
            Command::GitPromptConfirm,
            Command::GitPromptCancel,
        ];
        for cmd in cmds {
            let serialized = serde_json::to_string(&cmd).unwrap();
            let deserialized: Command = serde_json::from_str(&serialized).unwrap();
            assert_eq!(cmd, deserialized);
        }
    }

    #[test]
    fn parse_ex_command_terminal_and_rename() {
        assert_eq!(
            parse_ex_command("term"),
            Ok(ExCommand::OpenTerminal {
                command: None,
                as_agent: false,
                split: None,
            })
        );
        assert_eq!(
            parse_ex_command("terminal ls -la"),
            Ok(ExCommand::OpenTerminal {
                command: Some("ls -la".to_string()),
                as_agent: false,
                split: None,
            })
        );
        assert_eq!(
            parse_ex_command("vterm htop"),
            Ok(ExCommand::OpenTerminal {
                command: Some("htop".to_string()),
                as_agent: false,
                split: Some(SplitAxis::Vertical),
            })
        );
        assert_eq!(
            parse_ex_command("sterm"),
            Ok(ExCommand::OpenTerminal {
                command: None,
                as_agent: false,
                split: Some(SplitAxis::Horizontal),
            })
        );
        assert_eq!(
            parse_ex_command("sterm echo hi"),
            Ok(ExCommand::OpenTerminal {
                command: Some("echo hi".to_string()),
                as_agent: false,
                split: Some(SplitAxis::Horizontal),
            })
        );
        assert_eq!(
            parse_ex_command("agent"),
            Ok(ExCommand::OpenTerminal {
                command: None,
                as_agent: true,
                split: None,
            })
        );
        assert_eq!(
            parse_ex_command("agent claude --resume"),
            Ok(ExCommand::OpenTerminal {
                command: Some("claude --resume".to_string()),
                as_agent: true,
                split: None,
            })
        );
        assert_eq!(
            parse_ex_command("rename Build Watch"),
            Ok(ExCommand::RenameSession("Build Watch".to_string()))
        );
        assert_eq!(
            parse_ex_command("rename"),
            Err(ExParseError::MissingArgument {
                command: "rename".to_string(),
            })
        );
        assert_eq!(
            parse_ex_command("TermRestart"),
            Ok(ExCommand::RestartTerminal { force_fresh: false })
        );
        assert_eq!(
            parse_ex_command("termrestart"),
            Ok(ExCommand::RestartTerminal { force_fresh: false })
        );
        assert_eq!(
            parse_ex_command("TERMRESTART"),
            Ok(ExCommand::RestartTerminal { force_fresh: false })
        );
        assert_eq!(
            parse_ex_command("TermResume"),
            Ok(ExCommand::RestartTerminal { force_fresh: false })
        );
        assert_eq!(
            parse_ex_command("termresume"),
            Ok(ExCommand::RestartTerminal { force_fresh: false })
        );
        assert_eq!(
            parse_ex_command("TermRestart!"),
            Ok(ExCommand::RestartTerminal { force_fresh: true })
        );
        assert_eq!(
            parse_ex_command("termrestart!"),
            Ok(ExCommand::RestartTerminal { force_fresh: true })
        );
        assert!(parse_ex_command("TermRestart extra").is_err());
        assert!(parse_ex_command("TermResume extra").is_err());
        assert!(parse_ex_command("TermRestart! extra").is_err());
    }

    #[test]
    fn serde_terminal_commands_roundtrip() {
        use crate::key::{KeyCode, Modifiers};
        let cmds = vec![
            Command::OpenTerminal {
                command: None,
                as_agent: false,
                split: None,
            },
            Command::OpenTerminal {
                command: Some("claude --resume".to_string()),
                as_agent: true,
                split: Some(SplitAxis::Vertical),
            },
            Command::EnterTerminalMode,
            Command::ExitTerminalMode,
            Command::SendTerminalKey(KeyEvent::new(KeyCode::Char('c'), Modifiers::CTRL)),
            Command::KillTerminal { doc_id: None },
            Command::KillTerminal {
                doc_id: Some(DocId(4)),
            },
            Command::RestartTerminal {
                doc_id: None,
                force_fresh: false,
            },
            Command::RestartTerminal {
                doc_id: Some(DocId(7)),
                force_fresh: true,
            },
            Command::RenameSession {
                doc_id: Some(DocId(2)),
                name: "Refactor".to_string(),
            },
            Command::JumpPromptZone { next: true },
            Command::JumpPromptZone { next: false },
            Command::OpenTermComment,
            Command::TermCommentJump { forward: true },
            Command::TermCommentJump { forward: false },
            Command::TermCommentPushChar('a'),
            Command::TermCommentBackspace,
            Command::TermCommentDelete,
            Command::TermCommentCursorLeft,
            Command::TermCommentCursorRight,
            Command::TermCommentCursorHome,
            Command::TermCommentCursorEnd,
            Command::TermCommentSubmit { send_to_pty: false },
            Command::TermCommentSubmit { send_to_pty: true },
            Command::TermCommentToggleResolve,
            Command::TermCommentDeleteEntry,
            Command::TermCommentCancel,
            Command::DismissAttentionToast,
            Command::ToggleAgentsPanel,
            Command::AgentsMoveUp,
            Command::AgentsMoveDown,
            Command::AgentsOpenSelected,
            Command::AgentsNewTerminal,
            Command::AgentsPromptNewAgent,
            Command::AgentsPromptRename,
            Command::AgentsRestartSelected,
            Command::AgentsPromptKill,
            Command::AgentsCycleFilter,
            Command::AgentsToggleScope,
            Command::JumpUrgentAgent { next: true },
            Command::JumpUrgentAgent { next: false },
            Command::AgentsFocusEditor,
            Command::AgentsPromptSubmit,
            Command::AgentsPromptCancel,
            Command::AgentsPromptPushChar('c'),
            Command::AgentsPromptBackspace,
            Command::SetTablineFilter(TablineFilter::All),
            Command::SetTablineFilter(TablineFilter::Files),
            Command::SetTablineFilter(TablineFilter::Agents),
            Command::SetTablineFilter(TablineFilter::Terminals),
            Command::PickerCycleFilter,
        ];
        for cmd in cmds {
            let serialized = serde_json::to_string(&cmd).unwrap();
            let deserialized: Command = serde_json::from_str(&serialized).unwrap();
            assert_eq!(cmd, deserialized);
        }
    }

    #[test]
    fn parse_ex_command_agents_and_tabs() {
        assert_eq!(parse_ex_command("Agents"), Ok(ExCommand::Agents));
        assert_eq!(parse_ex_command("Agent"), Ok(ExCommand::Agents));
        assert_eq!(parse_ex_command("agents"), Ok(ExCommand::Agents));
        assert!(parse_ex_command("Agents extra").is_err());

        assert_eq!(
            parse_ex_command("tabs all"),
            Ok(ExCommand::SetTablineFilter(TablineFilter::All))
        );
        assert_eq!(
            parse_ex_command("tabs files"),
            Ok(ExCommand::SetTablineFilter(TablineFilter::Files))
        );
        assert_eq!(
            parse_ex_command("tabs agents"),
            Ok(ExCommand::SetTablineFilter(TablineFilter::Agents))
        );
        assert_eq!(
            parse_ex_command("tabs terms"),
            Ok(ExCommand::SetTablineFilter(TablineFilter::Terminals))
        );
        assert_eq!(
            parse_ex_command("tabs TERMINALS"),
            Ok(ExCommand::SetTablineFilter(TablineFilter::Terminals))
        );
        assert_eq!(
            parse_ex_command("TABS agents"),
            Ok(ExCommand::SetTablineFilter(TablineFilter::Agents))
        );
        assert_eq!(
            parse_ex_command("Tabs files"),
            Ok(ExCommand::SetTablineFilter(TablineFilter::Files))
        );
        assert!(parse_ex_command("tabs").is_err());
        assert!(parse_ex_command("tabs invalid").is_err());
    }

    #[test]
    fn parse_ex_command_and_serde_global_search() {
        assert_eq!(parse_ex_command("Rg"), Ok(ExCommand::GlobalSearch(None)));
        assert_eq!(parse_ex_command("rg"), Ok(ExCommand::GlobalSearch(None)));
        assert_eq!(parse_ex_command("Grep"), Ok(ExCommand::GlobalSearch(None)));
        assert_eq!(parse_ex_command("grep"), Ok(ExCommand::GlobalSearch(None)));
        assert_eq!(
            parse_ex_command("Rg foo bar"),
            Ok(ExCommand::GlobalSearch(Some("foo bar".to_string())))
        );
        assert_eq!(
            parse_ex_command("grep   needle"),
            Ok(ExCommand::GlobalSearch(Some("needle".to_string())))
        );

        let cmds = vec![
            Command::OpenGlobalSearch {
                initial_query: None,
            },
            Command::OpenGlobalSearch {
                initial_query: Some("needle".to_string()),
            },
            Command::CloseGlobalSearch,
            Command::GlobalSearchPushChar('x'),
            Command::GlobalSearchBackspace,
            Command::GlobalSearchDelete,
            Command::GlobalSearchCursorLeft,
            Command::GlobalSearchCursorRight,
            Command::GlobalSearchCursorHome,
            Command::GlobalSearchCursorEnd,
            Command::GlobalSearchHistoryPrev,
            Command::GlobalSearchHistoryNext,
            Command::GlobalSearchMoveUp,
            Command::GlobalSearchMoveDown,
            Command::GlobalSearchMoveTop,
            Command::GlobalSearchMoveBottom,
            Command::GlobalSearchPageUp,
            Command::GlobalSearchPageDown,
            Command::GlobalSearchSetNavMode(true),
            Command::GlobalSearchSetNavMode(false),
            Command::GlobalSearchCycleFilter { reverse: false },
            Command::GlobalSearchCycleFilter { reverse: true },
            Command::GlobalSearchCycleCase,
            Command::GlobalSearchToggleRegex,
            Command::GlobalSearchToggleHidden,
            Command::GlobalSearchSelect { split: None },
            Command::GlobalSearchSelect {
                split: Some(SplitAxis::Vertical),
            },
            Command::GlobalSearchSelect {
                split: Some(SplitAxis::Horizontal),
            },
        ];
        for cmd in cmds {
            let json = serde_json::to_string(&cmd).unwrap();
            let roundtrip: Command = serde_json::from_str(&json).unwrap();
            assert_eq!(cmd, roundtrip);
        }
    }
}

#[cfg(test)]
mod lsp_ex_commands_tests {
    use super::*;
    #[test]
    fn parse_lsp_ex_commands() {
        assert_eq!(parse_ex_command("LspInfo"), Ok(ExCommand::LspInfo));
        assert_eq!(
            parse_ex_command("LspRestart"),
            Ok(ExCommand::LspRestart(None))
        );
        assert_eq!(
            parse_ex_command("LspRestart rust"),
            Ok(ExCommand::LspRestart(Some("rust".to_string())))
        );
        assert_eq!(
            parse_ex_command("LspStop all"),
            Ok(ExCommand::LspStop(Some("all".to_string())))
        );
        assert_eq!(parse_ex_command("Diagnostics"), Ok(ExCommand::Diagnostics));
    }

    #[test]
    fn parse_ex_command_workspaces() {
        assert_eq!(parse_ex_command("ws"), Ok(ExCommand::WorkspacePicker));
        assert_eq!(
            parse_ex_command("workspace"),
            Ok(ExCommand::WorkspacePicker)
        );
        assert_eq!(
            parse_ex_command("ws vix-wt"),
            Ok(ExCommand::WorkspaceSwitchOrAdd("vix-wt".to_string()))
        );
        assert_eq!(
            parse_ex_command("workspace vix-wt"),
            Ok(ExCommand::WorkspaceSwitchOrAdd("vix-wt".to_string()))
        );
        assert_eq!(
            parse_ex_command("ws add ~/dev/other"),
            Ok(ExCommand::WorkspaceAdd(crate::expand_tilde(
                std::path::Path::new("~/dev/other")
            )))
        );
        assert_eq!(
            parse_ex_command("workspace add ~/dev/other"),
            Ok(ExCommand::WorkspaceAdd(crate::expand_tilde(
                std::path::Path::new("~/dev/other")
            )))
        );
        assert_eq!(
            parse_ex_command("ws close"),
            Ok(ExCommand::WorkspaceClose { force: false })
        );
        assert_eq!(
            parse_ex_command("ws close!"),
            Ok(ExCommand::WorkspaceClose { force: true })
        );
        assert_eq!(
            parse_ex_command("workspace close"),
            Ok(ExCommand::WorkspaceClose { force: false })
        );
        assert_eq!(
            parse_ex_command("workspace close!"),
            Ok(ExCommand::WorkspaceClose { force: true })
        );

        let cmds = vec![
            Command::OpenPicker(PickerKind::Workspaces),
            Command::NextWorkspace,
            Command::PrevWorkspace,
            Command::SwitchWorkspace {
                target: "ws_12345678".to_string(),
            },
            Command::AddWorkspace {
                path: PathBuf::from("/tmp/other"),
            },
            Command::CloseWorkspace { force: false },
            Command::CloseWorkspace { force: true },
            Command::OpenRecentWorkspace { index: 2 },
            Command::CreateWorktree {
                branch: "feat/test".to_string(),
                base: Some("main".to_string()),
                spawn_agent: true,
            },
            Command::TabNew { path: None },
            Command::TabNew {
                path: Some(PathBuf::from("src/lib.rs")),
            },
            Command::TabTerm {
                command: None,
                as_agent: false,
            },
            Command::TabTerm {
                command: Some("claude".to_string()),
                as_agent: true,
            },
            Command::TabClose { force: false },
            Command::TabClose { force: true },
            Command::TabOnly { force: false },
            Command::TabOnly { force: true },
            Command::TabRename("review".to_string()),
            Command::NextTab,
            Command::PrevTab,
            Command::SelectTabByIndex(3),
            Command::BreakPaneToTab,
            Command::ToggleZoomPane,
            Command::ResizePane {
                axis: SplitAxis::Vertical,
                grow: true,
                steps: 2,
            },
            Command::ResizePane {
                axis: SplitAxis::Horizontal,
                grow: false,
                steps: 1,
            },
            Command::EqualizePanes,
            Command::DragSplit {
                area: crate::layout_tree::LayoutRect {
                    x: 0,
                    y: 1,
                    width: 80,
                    height: 22,
                },
                handle: crate::layout_tree::SplitDragHandle {
                    path: vec![true, false],
                    axis: SplitAxis::Vertical,
                },
                col: 40,
                row: 10,
            },
            Command::AlternateBuffer,
        ];
        for cmd in cmds {
            let json = serde_json::to_string(&cmd).unwrap();
            let roundtrip: Command = serde_json::from_str(&json).unwrap();
            assert_eq!(cmd, roundtrip);
        }
    }

    #[test]
    fn parses_all_tab_and_alternate_buffer_ex_commands_and_completions() {
        assert_eq!(parse_ex_command("tabnew"), Ok(ExCommand::TabNew(None)));
        assert_eq!(
            parse_ex_command("tabnew src/lib.rs"),
            Ok(ExCommand::TabNew(Some(PathBuf::from("src/lib.rs"))))
        );
        assert_eq!(
            parse_ex_command("tabe ~/notes.md"),
            Ok(ExCommand::TabNew(Some(crate::expand_tilde(
                std::path::Path::new("~/notes.md")
            ))))
        );
        assert_eq!(
            parse_ex_command("tabedit a.rs"),
            Ok(ExCommand::TabNew(Some(PathBuf::from("a.rs"))))
        );

        assert_eq!(
            parse_ex_command("tabterm"),
            Ok(ExCommand::TabTerm {
                command: None,
                as_agent: false
            })
        );
        assert_eq!(
            parse_ex_command("tabterm cargo test"),
            Ok(ExCommand::TabTerm {
                command: Some("cargo test".to_string()),
                as_agent: false
            })
        );
        assert_eq!(
            parse_ex_command("tabagent"),
            Ok(ExCommand::TabTerm {
                command: None,
                as_agent: true
            })
        );
        assert_eq!(
            parse_ex_command("tabagent claude"),
            Ok(ExCommand::TabTerm {
                command: Some("claude".to_string()),
                as_agent: true
            })
        );

        assert_eq!(
            parse_ex_command("tabc"),
            Ok(ExCommand::TabClose { force: false })
        );
        assert_eq!(
            parse_ex_command("tabc!"),
            Ok(ExCommand::TabClose { force: true })
        );
        assert_eq!(
            parse_ex_command("tabclose"),
            Ok(ExCommand::TabClose { force: false })
        );
        assert_eq!(
            parse_ex_command("tabclose!"),
            Ok(ExCommand::TabClose { force: true })
        );
        assert!(parse_ex_command("tabclose extra").is_err());

        assert_eq!(
            parse_ex_command("tabo"),
            Ok(ExCommand::TabOnly { force: false })
        );
        assert_eq!(
            parse_ex_command("tabo!"),
            Ok(ExCommand::TabOnly { force: true })
        );
        assert_eq!(
            parse_ex_command("tabonly"),
            Ok(ExCommand::TabOnly { force: false })
        );
        assert_eq!(
            parse_ex_command("tabonly!"),
            Ok(ExCommand::TabOnly { force: true })
        );
        assert!(parse_ex_command("tabonly extra").is_err());

        assert_eq!(parse_ex_command("tabn"), Ok(ExCommand::NextTab));
        assert_eq!(parse_ex_command("tabnext"), Ok(ExCommand::NextTab));
        assert_eq!(parse_ex_command("tabp"), Ok(ExCommand::PrevTab));
        assert_eq!(parse_ex_command("tabprev"), Ok(ExCommand::PrevTab));
        assert_eq!(parse_ex_command("tabprevious"), Ok(ExCommand::PrevTab));
        assert!(parse_ex_command("tabn extra").is_err());
        assert!(parse_ex_command("tabp extra").is_err());

        assert_eq!(
            parse_ex_command("tabr review"),
            Ok(ExCommand::TabRename("review".to_string()))
        );
        assert_eq!(
            parse_ex_command("tabrename my task"),
            Ok(ExCommand::TabRename("my task".to_string()))
        );
        assert_eq!(
            parse_ex_command("tabr"),
            Ok(ExCommand::TabRename(String::new()))
        );

        assert_eq!(parse_ex_command("b#"), Ok(ExCommand::AlternateBuffer));
        assert_eq!(parse_ex_command("b #"), Ok(ExCommand::AlternateBuffer));
        assert_eq!(parse_ex_command("buffer#"), Ok(ExCommand::AlternateBuffer));
        assert_eq!(parse_ex_command("buffer #"), Ok(ExCommand::AlternateBuffer));

        let cmd_matches = crate::prompt::complete_ex_command("tabn").unwrap();
        assert!(
            cmd_matches.contains(&"tabnew".to_string()),
            "expected tabnew in {cmd_matches:?}"
        );
        assert!(
            cmd_matches.contains(&"tabnext".to_string()),
            "expected tabnext in {cmd_matches:?}"
        );

        let all_tab_cmds = crate::prompt::complete_ex_command("tab").unwrap();
        for expected in [
            "tabnew",
            "tabedit",
            "tabterm",
            "tabagent",
            "tabclose",
            "tabonly",
            "tabnext",
            "tabprev",
            "tabrename",
        ] {
            assert!(
                all_tab_cmds.contains(&expected.to_string()),
                "expected {expected} in {all_tab_cmds:?}"
            );
        }

        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vix_tab_complete_{ts}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("alpha.rs"), "").unwrap();

        let tabnew_paths = crate::prompt::complete_ex_command_in("tabnew ", &dir).unwrap();
        assert!(tabnew_paths.contains(&"tabnew alpha.rs".to_string()));
        let tabe_paths = crate::prompt::complete_ex_command_in("tabe ", &dir).unwrap();
        assert!(tabe_paths.contains(&"tabe alpha.rs".to_string()));
        let tabedit_paths = crate::prompt::complete_ex_command_in("tabedit ", &dir).unwrap();
        assert!(tabedit_paths.contains(&"tabedit alpha.rs".to_string()));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
