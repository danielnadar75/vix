#![allow(unused_imports)]
use crate::command::{
    Command, Direction, InsertPosition, Motion, Operator, OperatorTarget, VisualKind,
};
use serde::{Deserialize, Serialize};

/// Editor interaction modes.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    GitSidebar,
    GitDiff,
    Normal,
    Insert,
    Visual,
    VisualLine,
    VisualBlock,
    Command,
    Search,
    Picker,
    GlobalSearch,
    Explorer,
    AgentsSidebar,
    WorkspacesSidebar,
    Terminal,
    LspPicker,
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
    BackTab,
    Home,
    End,
    PageUp,
    PageDown,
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

/// Terminal-agnostic mouse button identifier.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Terminal-agnostic mouse action kind.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum MouseKind {
    Down(MouseButton),
    Up(MouseButton),
    Drag(MouseButton),
    ScrollUp,
    ScrollDown,
}

/// A terminal-agnostic mouse event with 0-based screen coordinates and modifiers.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub struct MouseEvent {
    pub kind: MouseKind,
    pub col: u16,
    pub row: u16,
    pub modifiers: Modifiers,
}

/// Translates modal key events into canonical commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingState {
    BracketOpen,
    BracketClose,
    None,
    AwaitingRegister,
    AwaitingReplace,
    AwaitingCharFind(crate::command::CharFindKind),
    AwaitingTextObject(crate::command::TextObjectScope),
    PrefixG,
    PrefixZ,
    AwaitingMarkSet,
    AwaitingMarkJump { exact_col: bool },
    PendingIndent { outdent: bool },
    Window,
    Leader,
    LeaderFind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyMapper {
    leader: char,
    pre_count: Option<usize>,
    pending_op: Option<crate::command::Operator>,
    post_count: Option<usize>,
    pending_register: Option<char>,
    pending_state: PendingState,
    pending_display: String,
    terminal_escape_prefix: bool,
}

impl Default for KeyMapper {
    fn default() -> Self {
        Self::new(' ')
    }
}

impl KeyMapper {
    pub fn new(leader: char) -> Self {
        Self {
            leader,
            pre_count: None,
            pending_op: None,
            post_count: None,
            pending_register: None,
            pending_state: PendingState::None,
            pending_display: String::new(),
            terminal_escape_prefix: false,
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

    pub fn is_leader_pending(&self) -> bool {
        self.pending_state == PendingState::Leader
    }

    pub fn clear_pending(&mut self) {
        self.pre_count = None;
        self.pending_op = None;
        self.post_count = None;
        self.pending_register = None;
        self.pending_state = PendingState::None;
        self.terminal_escape_prefix = false;
        self.refresh_display();
    }

    fn refresh_display(&mut self) {
        use std::fmt::Write;
        self.pending_display.clear();

        if self.terminal_escape_prefix {
            self.pending_display.push_str("^\\");
            return;
        }

        if let Some(r) = self.pending_register {
            write!(&mut self.pending_display, "\"{}", r).unwrap();
        }

        if let Some(c) = self.pre_count {
            write!(&mut self.pending_display, "{}", c).unwrap();
        }

        if let Some(op) = self.pending_op {
            let ch = match op {
                crate::command::Operator::Delete => 'd',
                crate::command::Operator::Change => 'c',
                crate::command::Operator::Yank => 'y',
                crate::command::Operator::Format => '=',
            };
            self.pending_display.push(ch);
        }

        if let Some(c) = self.post_count {
            write!(&mut self.pending_display, "{}", c).unwrap();
        }

        match self.pending_state {
            PendingState::PrefixG => self.pending_display.push('g'),
            PendingState::PrefixZ => self.pending_display.push('z'),
            PendingState::AwaitingRegister => self.pending_display.push('"'),
            PendingState::AwaitingReplace => self.pending_display.push('r'),
            PendingState::AwaitingCharFind(crate::command::CharFindKind::FindForward) => {
                self.pending_display.push('f')
            }
            PendingState::AwaitingCharFind(crate::command::CharFindKind::FindBackward) => {
                self.pending_display.push('F')
            }
            PendingState::AwaitingCharFind(crate::command::CharFindKind::TillForward) => {
                self.pending_display.push('t')
            }
            PendingState::AwaitingCharFind(crate::command::CharFindKind::TillBackward) => {
                self.pending_display.push('T')
            }
            PendingState::AwaitingTextObject(crate::command::TextObjectScope::Inner) => {
                self.pending_display.push('i')
            }
            PendingState::AwaitingTextObject(crate::command::TextObjectScope::Around) => {
                self.pending_display.push('a')
            }

            PendingState::None => {}
            PendingState::BracketOpen => self.pending_display.push('['),
            PendingState::BracketClose => self.pending_display.push(']'),
            PendingState::Window => self.pending_display.push_str("^W"),
            PendingState::Leader => {
                if self.leader == ' ' {
                    self.pending_display.push_str("<SPC>");
                } else {
                    self.pending_display.push(self.leader);
                }
            }
            PendingState::LeaderFind => {
                if self.leader == ' ' {
                    self.pending_display.push_str("<SPC>f");
                } else {
                    self.pending_display.push(self.leader);
                    self.pending_display.push('f');
                }
            }

            PendingState::AwaitingMarkSet => self.pending_display.push('m'),
            PendingState::AwaitingMarkJump { exact_col } => {
                if exact_col {
                    self.pending_display.push('`');
                } else {
                    self.pending_display.push('\'');
                }
            }
            PendingState::PendingIndent { outdent: false } => self.pending_display.push('>'),
            PendingState::PendingIndent { outdent: true } => self.pending_display.push('<'),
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

    fn handle_action(
        &mut self,
        mode: Mode,
        motion: Option<crate::command::Motion>,
        op: Option<crate::command::Operator>,
        other: Option<crate::command::Command>,
    ) -> Option<crate::command::Command> {
        use crate::command::{Command, OperatorTarget};
        let cnt = self.take_count();
        let actual_count = self.total_count();
        let reg = self.pending_register;
        let pending_op = self.pending_op;
        self.clear_pending();

        if let Some(cmd) = other {
            return Some(cmd);
        }

        if let Some(m) = motion {
            if let Some(pop) = pending_op {
                let apply_count =
                    if matches!(m, crate::command::Motion::FileEnd) && actual_count.is_none() {
                        0
                    } else {
                        cnt
                    };
                return Some(Command::ApplyOperator {
                    op: pop,
                    target: OperatorTarget::Motion(m),
                    count: apply_count,
                    register: reg,
                });
            } else {
                return Some(Command::Motion {
                    motion: m,
                    count: actual_count,
                });
            }
        }

        if let Some(new_op) = op {
            if mode == Mode::Visual || mode == Mode::VisualLine || mode == Mode::VisualBlock {
                return Some(Command::ApplyOperator {
                    op: new_op,
                    target: OperatorTarget::VisualSelection,
                    count: cnt,
                    register: reg,
                });
            } else if let Some(pop) = pending_op {
                if pop == new_op {
                    return Some(Command::ApplyOperator {
                        op: pop,
                        target: OperatorTarget::Line,
                        count: cnt,
                        register: reg,
                    });
                }
            } else {
                self.pending_op = Some(new_op);
                if cnt > 1 {
                    self.pre_count = Some(cnt);
                }
                self.pending_register = reg;
                self.refresh_display();
                return None;
            }
        }

        None
    }

    fn handle_text_object(
        &mut self,
        mode: Mode,
        kind: crate::command::TextObjectKind,
    ) -> Option<crate::command::Command> {
        use crate::command::{Command, OperatorTarget, TextObjectScope};
        let cnt = self.take_count();
        let reg = self.pending_register;
        let pending_op = self.pending_op;
        let scope = match self.pending_state {
            PendingState::AwaitingTextObject(s) => s,
            _ => TextObjectScope::Inner,
        };
        self.clear_pending();

        if let Some(pop) = pending_op {
            return Some(Command::ApplyOperator {
                op: pop,
                target: OperatorTarget::TextObject { scope, kind },
                count: cnt,
                register: reg,
            });
        } else if mode == Mode::Visual || mode == Mode::VisualLine {
            return Some(Command::SelectTextObject { scope, kind });
        }
        None
    }

    fn handle_direction(&mut self, dir: Direction) -> Option<Command> {
        let cnt = self.take_count();
        let reg = self.pending_register;
        let pending_op = self.pending_op;
        self.clear_pending();

        if let Some(op) = pending_op {
            Some(Command::ApplyOperator {
                op,
                target: OperatorTarget::Direction(dir),
                count: cnt,
                register: reg,
            })
        } else {
            Some(Command::Move { dir, count: cnt })
        }
    }

    pub fn map_global_search_nav(&mut self, event: KeyEvent) -> Option<crate::command::Command> {
        use crate::command::Command;

        self.clear_pending();
        let ctrl_only = event.modifiers.ctrl && !event.modifiers.alt && !event.modifiers.super_key;
        let alt_only = event.modifiers.alt && !event.modifiers.ctrl && !event.modifiers.super_key;
        let plain_or_shift = !event.modifiers.has_non_shift();

        match event.code {
            KeyCode::Esc => Some(Command::CloseGlobalSearch),
            KeyCode::Char('c' | 'C') if ctrl_only => Some(Command::CloseGlobalSearch),
            KeyCode::Char('q') if plain_or_shift && !event.modifiers.shift => {
                Some(Command::CloseGlobalSearch)
            }
            KeyCode::Char('i' | 'a' | '/') if plain_or_shift => {
                Some(Command::GlobalSearchSetNavMode(false))
            }
            KeyCode::Char('j') if (plain_or_shift && !event.modifiers.shift) || ctrl_only => {
                Some(Command::GlobalSearchMoveDown)
            }
            KeyCode::Char('J') if ctrl_only => Some(Command::GlobalSearchMoveDown),
            KeyCode::Down if !alt_only => Some(Command::GlobalSearchMoveDown),
            KeyCode::Char('n' | 'N') if ctrl_only => Some(Command::GlobalSearchMoveDown),
            KeyCode::Char('k') if (plain_or_shift && !event.modifiers.shift) || ctrl_only => {
                Some(Command::GlobalSearchMoveUp)
            }
            KeyCode::Char('K') if ctrl_only => Some(Command::GlobalSearchMoveUp),
            KeyCode::Up if !alt_only => Some(Command::GlobalSearchMoveUp),
            KeyCode::Char('p' | 'P') if ctrl_only => Some(Command::GlobalSearchMoveUp),
            KeyCode::PageDown => Some(Command::GlobalSearchPageDown),
            KeyCode::Char('d' | 'D') if ctrl_only => Some(Command::GlobalSearchPageDown),
            KeyCode::PageUp => Some(Command::GlobalSearchPageUp),
            KeyCode::Char('u' | 'U') if ctrl_only => Some(Command::GlobalSearchPageUp),
            KeyCode::Char('g') if plain_or_shift && !event.modifiers.shift => {
                Some(Command::GlobalSearchMoveTop)
            }
            KeyCode::Home if plain_or_shift => Some(Command::GlobalSearchMoveTop),
            KeyCode::Char('G') if plain_or_shift => Some(Command::GlobalSearchMoveBottom),
            KeyCode::Char('g') if plain_or_shift && event.modifiers.shift => {
                Some(Command::GlobalSearchMoveBottom)
            }
            KeyCode::End if plain_or_shift => Some(Command::GlobalSearchMoveBottom),
            KeyCode::Enter if plain_or_shift => Some(Command::GlobalSearchSelect { split: None }),
            KeyCode::Char('v') if (plain_or_shift && !event.modifiers.shift) || ctrl_only => {
                Some(Command::GlobalSearchSelect {
                    split: Some(crate::layout_tree::SplitAxis::Vertical),
                })
            }
            KeyCode::Char('V') if ctrl_only => Some(Command::GlobalSearchSelect {
                split: Some(crate::layout_tree::SplitAxis::Vertical),
            }),
            KeyCode::Char('s' | 'x') if (plain_or_shift && !event.modifiers.shift) || ctrl_only => {
                Some(Command::GlobalSearchSelect {
                    split: Some(crate::layout_tree::SplitAxis::Horizontal),
                })
            }
            KeyCode::Char('S' | 'X') if ctrl_only => Some(Command::GlobalSearchSelect {
                split: Some(crate::layout_tree::SplitAxis::Horizontal),
            }),
            KeyCode::Tab if plain_or_shift => Some(Command::GlobalSearchCycleFilter {
                reverse: event.modifiers.shift,
            }),
            KeyCode::BackTab => Some(Command::GlobalSearchCycleFilter { reverse: true }),
            KeyCode::Char('c') if plain_or_shift && !event.modifiers.shift => {
                Some(Command::GlobalSearchCycleCase)
            }
            KeyCode::Char('c' | 'C') if alt_only => Some(Command::GlobalSearchCycleCase),
            KeyCode::Char('t' | 'T' | 'i' | 'I') if ctrl_only => {
                Some(Command::GlobalSearchCycleCase)
            }
            KeyCode::Char('r') if plain_or_shift && !event.modifiers.shift => {
                Some(Command::GlobalSearchToggleRegex)
            }
            KeyCode::Char('r' | 'R') if alt_only || ctrl_only => {
                Some(Command::GlobalSearchToggleRegex)
            }
            KeyCode::Char('h') if plain_or_shift && !event.modifiers.shift => {
                Some(Command::GlobalSearchToggleHidden)
            }
            KeyCode::Char('h' | 'H') if alt_only || ctrl_only => {
                Some(Command::GlobalSearchToggleHidden)
            }
            _ => None,
        }
    }

    pub fn map(&mut self, mode: Mode, event: KeyEvent) -> Option<crate::command::Command> {
        use crate::command::{
            CharFindKind, Command, Direction, InsertPosition, Motion, Operator, OperatorTarget,
            TextObjectKind, TextObjectScope, ViewportAlign, VisualKind,
        };
        use crate::search::SearchDirection;

        match mode {
            Mode::Insert | Mode::Command | Mode::Search | Mode::GlobalSearch => {
                self.clear_pending();
            }
            Mode::Terminal => {
                if self.pending_state != PendingState::None
                    || self.pre_count.is_some()
                    || self.pending_op.is_some()
                    || self.post_count.is_some()
                    || self.pending_register.is_some()
                {
                    self.pre_count = None;
                    self.pending_op = None;
                    self.post_count = None;
                    self.pending_register = None;
                    self.pending_state = PendingState::None;
                    self.refresh_display();
                }
            }
            _ => {
                if self.terminal_escape_prefix {
                    self.terminal_escape_prefix = false;
                    self.refresh_display();
                }
            }
        }

        match mode {
            Mode::Terminal => {
                let is_ctrl_only =
                    event.modifiers.ctrl && !event.modifiers.alt && !event.modifiers.super_key;
                if self.terminal_escape_prefix {
                    self.terminal_escape_prefix = false;
                    self.refresh_display();
                    if is_ctrl_only
                        && matches!(
                            event.code,
                            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char(' ')
                        )
                    {
                        return Some(Command::ExitTerminalMode);
                    }
                    return Some(Command::SendTerminalKey(event));
                }

                if is_ctrl_only && matches!(event.code, KeyCode::Char(' ') | KeyCode::Char('\0')) {
                    return Some(Command::ExitTerminalMode);
                }
                if is_ctrl_only && event.code == KeyCode::Char('\\') {
                    self.terminal_escape_prefix = true;
                    self.refresh_display();
                    return None;
                }
                Some(Command::SendTerminalKey(event))
            }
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
                    KeyCode::Left => Some(Command::PromptMoveLeft),
                    KeyCode::Right => Some(Command::PromptMoveRight),
                    KeyCode::Home => Some(Command::PromptMoveHome),
                    KeyCode::End => Some(Command::PromptMoveEnd),
                    KeyCode::Delete => Some(Command::PromptDelete),
                    KeyCode::Up => Some(Command::PromptHistoryPrev),
                    KeyCode::Down => Some(Command::PromptHistoryNext),
                    KeyCode::Tab if !event.modifiers.shift => {
                        Some(Command::PromptComplete { reverse: false })
                    }
                    KeyCode::Tab if event.modifiers.shift => {
                        Some(Command::PromptComplete { reverse: true })
                    }
                    KeyCode::BackTab => Some(Command::PromptComplete { reverse: true }),
                    KeyCode::Char(c) => Some(Command::CommandPushChar(c)),
                    _ => None,
                }
            }

            Mode::GitSidebar => {
                if let KeyCode::Char(c) = event.code
                    && c.is_ascii_digit()
                {
                    if c == '0' && self.pre_count.is_none() {
                        // nothing
                    } else {
                        let val = c.to_digit(10).unwrap() as usize;
                        self.pre_count = Some(self.pre_count.unwrap_or(0) * 10 + val);
                        self.refresh_display();
                        return None;
                    }
                }
                let count = self.pre_count.unwrap_or(1).max(1);

                match self.pending_state {
                    PendingState::PrefixG => {
                        self.clear_pending();
                        if event.code == KeyCode::Char('g') {
                            return Some(Command::GitJumpTop);
                        }
                        return None;
                    }
                    PendingState::Leader => {
                        self.clear_pending();
                        if !event.modifiers.has_non_shift()
                            && (event.code == KeyCode::Char('D')
                                || (event.modifiers.shift && event.code == KeyCode::Char('d')))
                        {
                            return Some(Command::DetachClient);
                        }
                        if event.code == KeyCode::Char('g') {
                            return Some(Command::ToggleGit);
                        }
                        if event.code == KeyCode::Char('e') {
                            return Some(Command::ToggleExplorer);
                        }
                        if event.code == KeyCode::Char('a') {
                            return Some(Command::ToggleAgentsPanel);
                        }
                        if event.code == KeyCode::Char('w') {
                            return Some(Command::ToggleWorkspacesSidebar);
                        }
                        return None;
                    }
                    _ => {}
                }

                match event.code {
                    KeyCode::Char(c) if c == self.leader && !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::Leader;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('H') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CycleSidebarTab { next: false })
                    }
                    KeyCode::Char('L') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CycleSidebarTab { next: true })
                    }
                    KeyCode::Char('g') if !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::PrefixG;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('j') | KeyCode::Down => {
                        self.clear_pending();
                        Some(Command::GitMove { down: true, count })
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        self.clear_pending();
                        Some(Command::GitMove { down: false, count })
                    }
                    KeyCode::Char('G') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitJumpBottom)
                    }
                    KeyCode::Char('d') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::GitHalfPage { down: true })
                    }
                    KeyCode::Char('u') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::GitHalfPage { down: false })
                    }
                    KeyCode::Char('s') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStage)
                    }
                    KeyCode::Char('m') | KeyCode::Char('i') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStartComment)
                    }
                    KeyCode::Char('t') | KeyCode::Char(' ') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitToggleCommentResolved)
                    }
                    KeyCode::Char('D') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStartDeleteComment)
                    }
                    KeyCode::Char('u') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitUnstage)
                    }
                    KeyCode::Char('S') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStageAll)
                    }
                    KeyCode::Char('U') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitUnstageAll)
                    }
                    KeyCode::Char('x') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStartDiscard)
                    }
                    KeyCode::Char('c') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStartCommit)
                    }
                    KeyCode::Char('R') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitRefresh)
                    }
                    KeyCode::Char('/') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::SidebarFilterStart)
                    }
                    KeyCode::Tab if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitToggleView)
                    }
                    KeyCode::Enter | KeyCode::Char('o') => {
                        self.clear_pending();
                        Some(Command::GitOpenSelected)
                    }
                    KeyCode::Char('l') => {
                        if event.modifiers.ctrl || !event.modifiers.has_non_shift() {
                            self.clear_pending();
                            return Some(Command::FocusGitDiff);
                        }
                        self.clear_pending();
                        None
                    }
                    KeyCode::Char('q') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CloseGit)
                    }
                    _ => {
                        self.clear_pending();
                        None
                    }
                }
            }
            Mode::GitDiff => {
                if let KeyCode::Char(c) = event.code
                    && c.is_ascii_digit()
                {
                    if c == '0' && self.pre_count.is_none() {
                        // nothing
                    } else {
                        let val = c.to_digit(10).unwrap() as usize;
                        self.pre_count = Some(self.pre_count.unwrap_or(0) * 10 + val);
                        self.refresh_display();
                        return None;
                    }
                }
                let count = self.pre_count.unwrap_or(1).max(1);

                match self.pending_state {
                    PendingState::PrefixG => {
                        self.clear_pending();
                        if event.code == KeyCode::Char('g') {
                            return Some(Command::GitJumpTop);
                        }
                        return None;
                    }
                    PendingState::PrefixZ => {
                        self.clear_pending();
                        match event.code {
                            KeyCode::Char('z') => {
                                return Some(Command::GitAlignViewport(ViewportAlign::Center));
                            }
                            KeyCode::Char('t') => {
                                return Some(Command::GitAlignViewport(ViewportAlign::Top));
                            }
                            KeyCode::Char('b') => {
                                return Some(Command::GitAlignViewport(ViewportAlign::Bottom));
                            }
                            _ => return None,
                        }
                    }
                    PendingState::BracketOpen => {
                        self.clear_pending();
                        match event.code {
                            KeyCode::Char('h') | KeyCode::Char('c') => {
                                return Some(Command::GitJumpHunk { next: false });
                            }
                            KeyCode::Char('f') => {
                                return Some(Command::GitJumpFile { next: false });
                            }
                            KeyCode::Char('m') => {
                                return Some(Command::GitJumpComment { next: false });
                            }
                            _ => return None,
                        }
                    }
                    PendingState::BracketClose => {
                        self.clear_pending();
                        match event.code {
                            KeyCode::Char('h') | KeyCode::Char('c') => {
                                return Some(Command::GitJumpHunk { next: true });
                            }
                            KeyCode::Char('f') => return Some(Command::GitJumpFile { next: true }),
                            KeyCode::Char('m') => {
                                return Some(Command::GitJumpComment { next: true });
                            }
                            _ => return None,
                        }
                    }
                    PendingState::Leader => {
                        self.clear_pending();
                        if !event.modifiers.has_non_shift()
                            && (event.code == KeyCode::Char('D')
                                || (event.modifiers.shift && event.code == KeyCode::Char('d')))
                        {
                            return Some(Command::DetachClient);
                        }
                        if event.code == KeyCode::Char('g') {
                            return Some(Command::ToggleGit);
                        }
                        if event.code == KeyCode::Char('e') {
                            return Some(Command::ToggleExplorer);
                        }
                        if event.code == KeyCode::Char('a') {
                            return Some(Command::ToggleAgentsPanel);
                        }
                        if event.code == KeyCode::Char('w') {
                            return Some(Command::ToggleWorkspacesSidebar);
                        }
                        return None;
                    }
                    _ => {}
                }

                match event.code {
                    KeyCode::Char(c) if c == self.leader && !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::Leader;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('g') if !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::PrefixG;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('z') if !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::PrefixZ;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('[') if !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::BracketOpen;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char(']') if !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::BracketClose;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('j') | KeyCode::Down => {
                        self.clear_pending();
                        Some(Command::GitMove { down: true, count })
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        self.clear_pending();
                        Some(Command::GitMove { down: false, count })
                    }
                    KeyCode::Char('G') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitJumpBottom)
                    }
                    KeyCode::Char('d') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::GitHalfPage { down: true })
                    }
                    KeyCode::Char('u') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::GitHalfPage { down: false })
                    }
                    KeyCode::Char('f') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::GitPage { down: true })
                    }
                    KeyCode::Char('b') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::GitPage { down: false })
                    }
                    KeyCode::Char('H') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitScreenPos(ViewportAlign::Top))
                    }
                    KeyCode::Char('M') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitScreenPos(ViewportAlign::Center))
                    }
                    KeyCode::Char('L') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitScreenPos(ViewportAlign::Bottom))
                    }
                    KeyCode::Char('h') | KeyCode::Left => {
                        if event.modifiers.ctrl {
                            self.clear_pending();
                            Some(Command::FocusGitSidebar)
                        } else {
                            self.clear_pending();
                            Some(Command::GitHorizontalScroll(-4))
                        }
                    }
                    KeyCode::Char('l') | KeyCode::Right => {
                        self.clear_pending();
                        Some(Command::GitHorizontalScroll(4))
                    }
                    KeyCode::Char('0') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitLineStart)
                    }
                    KeyCode::Char('$') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitLineEnd)
                    }
                    KeyCode::Char('y') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitYankLine)
                    }
                    KeyCode::Char('s') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStage)
                    }
                    KeyCode::Char('m') | KeyCode::Char('i') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStartComment)
                    }
                    KeyCode::Char('t') | KeyCode::Char(' ') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitToggleCommentResolved)
                    }
                    KeyCode::Char('D') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStartDeleteComment)
                    }
                    KeyCode::Char('u') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitUnstage)
                    }
                    KeyCode::Char('S') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStageAll)
                    }
                    KeyCode::Char('U') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitUnstageAll)
                    }
                    KeyCode::Char('x') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStartDiscard)
                    }
                    KeyCode::Char('c') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitStartCommit)
                    }
                    KeyCode::Char('R') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitRefresh)
                    }
                    KeyCode::Tab if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::GitToggleView)
                    }
                    KeyCode::Enter => {
                        self.clear_pending();
                        Some(Command::GitOpenSelected)
                    }
                    KeyCode::Char('q') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CloseGit)
                    }
                    _ => {
                        self.clear_pending();
                        None
                    }
                }
            }
            Mode::Explorer => {
                if let KeyCode::Char(c) = event.code
                    && c.is_ascii_digit()
                {
                    if c == '0' && self.pre_count.is_none() {
                        // nothing
                    } else {
                        let val = c.to_digit(10).unwrap() as usize;
                        self.pre_count = Some(self.pre_count.unwrap_or(0) * 10 + val);
                        self.refresh_display();
                        return None;
                    }
                }

                let count = self.pre_count.unwrap_or(1).max(1);

                match self.pending_state {
                    PendingState::PrefixG => {
                        self.clear_pending();
                        if event.code == KeyCode::Char('g') {
                            return Some(Command::ExplorerJumpTop);
                        }
                        return None;
                    }
                    PendingState::Leader => {
                        self.clear_pending();
                        if !event.modifiers.has_non_shift()
                            && (event.code == KeyCode::Char('D')
                                || (event.modifiers.shift && event.code == KeyCode::Char('d')))
                        {
                            return Some(Command::DetachClient);
                        }
                        if event.code == KeyCode::Char('e') {
                            return Some(Command::ToggleExplorer);
                        }
                        if event.code == KeyCode::Char('g') {
                            return Some(Command::ToggleGit);
                        }
                        if event.code == KeyCode::Char('a') {
                            return Some(Command::ToggleAgentsPanel);
                        }
                        if event.code == KeyCode::Char('w') {
                            return Some(Command::ToggleWorkspacesSidebar);
                        }
                        return None;
                    }
                    _ => {}
                }

                match event.code {
                    KeyCode::Char(c) if c == self.leader && !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::Leader;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('H') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CycleSidebarTab { next: false })
                    }
                    KeyCode::Char('L') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CycleSidebarTab { next: true })
                    }
                    KeyCode::Char('g') if !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::PrefixG;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('j') | KeyCode::Down => {
                        self.clear_pending();
                        Some(Command::ExplorerMove { down: true, count })
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        self.clear_pending();
                        Some(Command::ExplorerMove { down: false, count })
                    }
                    KeyCode::Char('G') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerJumpBottom)
                    }
                    KeyCode::Char('d') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::ExplorerHalfPage { down: true })
                    }
                    KeyCode::Char('u') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::ExplorerHalfPage { down: false })
                    }
                    KeyCode::Enter | KeyCode::Right => {
                        self.clear_pending();
                        Some(Command::ExplorerOpen { split: None })
                    }
                    KeyCode::Char('l') => {
                        if event.modifiers.ctrl {
                            self.clear_pending();
                            return Some(Command::FocusEditor);
                        } else if !event.modifiers.has_non_shift() {
                            self.clear_pending();
                            return Some(Command::ExplorerOpen { split: None });
                        }
                        self.clear_pending();
                        None
                    }
                    KeyCode::Char('h') | KeyCode::Left => {
                        self.clear_pending();
                        Some(Command::ExplorerCollapseOrParent)
                    }
                    KeyCode::Char('v') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerOpen {
                            split: Some(crate::layout_tree::SplitAxis::Vertical),
                        })
                    }
                    KeyCode::Char('s') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerOpen {
                            split: Some(crate::layout_tree::SplitAxis::Horizontal),
                        })
                    }
                    KeyCode::Char('.') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerToggleHidden)
                    }
                    KeyCode::Char('R') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerRefresh)
                    }
                    KeyCode::Char('/') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::SidebarFilterStart)
                    }
                    KeyCode::Char('a') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerStartCreate)
                    }
                    KeyCode::Char('r') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerStartRename)
                    }
                    KeyCode::Char('d') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerStartDelete)
                    }
                    KeyCode::Char('y') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerCopy)
                    }
                    KeyCode::Char('x') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerCut)
                    }
                    KeyCode::Char('p') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerPaste)
                    }
                    KeyCode::Char('Y') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ExplorerCopyRelativePath)
                    }
                    KeyCode::Char('q') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CloseExplorer)
                    }

                    KeyCode::Esc => {
                        self.clear_pending();
                        Some(Command::FocusEditor)
                    }
                    _ => {
                        self.clear_pending();
                        None
                    }
                }
            }
            Mode::AgentsSidebar => {
                if self.pending_state == PendingState::Leader {
                    self.clear_pending();
                    if !event.modifiers.has_non_shift()
                        && (event.code == KeyCode::Char('D')
                            || (event.modifiers.shift && event.code == KeyCode::Char('d')))
                    {
                        return Some(Command::DetachClient);
                    }
                    return match event.code {
                        KeyCode::Char('a') => Some(Command::ToggleAgentsPanel),
                        KeyCode::Char('e') => Some(Command::ToggleExplorer),
                        KeyCode::Char('g') => Some(Command::ToggleGit),
                        KeyCode::Char('w') => Some(Command::ToggleWorkspacesSidebar),
                        _ => None,
                    };
                }

                match event.code {
                    KeyCode::Char(c) if c == self.leader && !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::Leader;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('H') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CycleSidebarTab { next: false })
                    }
                    KeyCode::Char('L') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CycleSidebarTab { next: true })
                    }
                    KeyCode::Char('j') | KeyCode::Down if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsMoveDown)
                    }
                    KeyCode::Char('k') | KeyCode::Up if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsMoveUp)
                    }
                    KeyCode::Enter if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsOpenSelected)
                    }
                    KeyCode::Char('n') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsNewTerminal)
                    }
                    KeyCode::Char('a') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsPromptNewAgent)
                    }
                    KeyCode::Char('r') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsPromptRename)
                    }
                    KeyCode::Char('R') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsRestartSelected)
                    }
                    KeyCode::Char('x') | KeyCode::Char('d') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsPromptKill)
                    }
                    KeyCode::Char('f') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsCycleFilter)
                    }
                    KeyCode::Char('/') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::SidebarFilterStart)
                    }
                    KeyCode::Tab if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::AgentsToggleScope)
                    }
                    KeyCode::Char('l') | KeyCode::Char('L') if event.modifiers.ctrl => {
                        self.clear_pending();
                        Some(Command::AgentsFocusEditor)
                    }
                    KeyCode::Char('q') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ToggleAgentsPanel)
                    }
                    KeyCode::Esc => {
                        self.clear_pending();
                        Some(Command::ToggleAgentsPanel)
                    }
                    _ => {
                        self.clear_pending();
                        None
                    }
                }
            }
            Mode::WorkspacesSidebar => {
                if let KeyCode::Char(c) = event.code
                    && c.is_ascii_digit()
                    && !event.modifiers.has_non_shift()
                {
                    if c == '0' && self.pre_count.is_none() {
                        // nothing
                    } else {
                        let val = c.to_digit(10).unwrap() as usize;
                        self.pre_count = Some(
                            self.pre_count
                                .unwrap_or(0)
                                .saturating_mul(10)
                                .saturating_add(val),
                        );
                        self.refresh_display();
                        return None;
                    }
                }
                let count = self.pre_count.unwrap_or(1).max(1);

                match self.pending_state {
                    PendingState::PrefixG => {
                        self.clear_pending();
                        if event.code == KeyCode::Char('g') {
                            return Some(Command::WorkspacesSidebarJumpTop);
                        }
                        return None;
                    }
                    PendingState::Leader => {
                        self.clear_pending();
                        if !event.modifiers.has_non_shift()
                            && (event.code == KeyCode::Char('D')
                                || (event.modifiers.shift && event.code == KeyCode::Char('d')))
                        {
                            return Some(Command::DetachClient);
                        }
                        return match event.code {
                            KeyCode::Char('w') => Some(Command::ToggleWorkspacesSidebar),
                            KeyCode::Char('e') => Some(Command::ToggleExplorer),
                            KeyCode::Char('g') => Some(Command::ToggleGit),
                            KeyCode::Char('a') => Some(Command::ToggleAgentsPanel),
                            _ => None,
                        };
                    }
                    _ => {}
                }

                match event.code {
                    KeyCode::Char(c) if c == self.leader && !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::Leader;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('g') if !event.modifiers.has_non_shift() => {
                        self.pending_state = PendingState::PrefixG;
                        self.refresh_display();
                        None
                    }
                    KeyCode::Char('G') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesSidebarJumpBottom)
                    }
                    KeyCode::Char('H') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CycleSidebarTab { next: false })
                    }
                    KeyCode::Char('L') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::CycleSidebarTab { next: true })
                    }
                    KeyCode::Char('j') | KeyCode::Down if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesSidebarMove { down: true, count })
                    }
                    KeyCode::Char('k') | KeyCode::Up if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesSidebarMove { down: false, count })
                    }
                    KeyCode::Enter if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesSidebarSelect)
                    }
                    KeyCode::Char('l') => {
                        self.clear_pending();
                        if event.modifiers.ctrl {
                            Some(Command::FocusEditor)
                        } else if !event.modifiers.has_non_shift() {
                            Some(Command::WorkspacesSidebarSelect)
                        } else {
                            None
                        }
                    }
                    KeyCode::Char('a') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesPromptAddFolder)
                    }
                    KeyCode::Char('w') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesPromptNewWorktree)
                    }
                    KeyCode::Char('r') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesPromptRename)
                    }
                    KeyCode::Char('p') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesTogglePin)
                    }
                    KeyCode::Char('/') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::SidebarFilterStart)
                    }
                    KeyCode::Char('x') | KeyCode::Char('d') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::WorkspacesPromptRemove)
                    }
                    KeyCode::Char('q') if !event.modifiers.has_non_shift() => {
                        self.clear_pending();
                        Some(Command::ToggleWorkspacesSidebar)
                    }
                    KeyCode::Esc => {
                        self.clear_pending();
                        Some(Command::FocusEditor)
                    }
                    _ => {
                        self.clear_pending();
                        None
                    }
                }
            }
            Mode::Picker => match event.code {
                KeyCode::Esc => Some(Command::ClosePicker),
                KeyCode::Enter => Some(Command::PickerSelect { split: None }),
                KeyCode::Tab if !event.modifiers.has_non_shift() => {
                    Some(Command::PickerCycleFilter)
                }
                KeyCode::Char('v') if event.modifiers.ctrl => Some(Command::PickerSelect {
                    split: Some(crate::layout_tree::SplitAxis::Vertical),
                }),
                KeyCode::Char('s') if event.modifiers.ctrl => Some(Command::PickerPersist),
                KeyCode::Char('x') if event.modifiers.ctrl => Some(Command::PickerSelect {
                    split: Some(crate::layout_tree::SplitAxis::Horizontal),
                }),
                KeyCode::Up => Some(Command::PickerMoveUp),
                KeyCode::Char('p') if event.modifiers.ctrl => Some(Command::PickerMoveUp),
                KeyCode::Down => Some(Command::PickerMoveDown),
                KeyCode::Char('n') if event.modifiers.ctrl => Some(Command::PickerMoveDown),
                KeyCode::Backspace => Some(Command::PickerBackspace),
                KeyCode::Char(c) if !event.modifiers.has_non_shift() => {
                    Some(Command::PickerPushChar(c))
                }
                _ => None,
            },
            Mode::LspPicker => match event.code {
                KeyCode::Esc => Some(Command::LspPickerClose),
                KeyCode::Char('q') if !event.modifiers.has_non_shift() => {
                    Some(Command::LspPickerClose)
                }
                KeyCode::Enter => Some(Command::LspPickerConfirm),
                KeyCode::Tab if !event.modifiers.has_non_shift() => {
                    Some(Command::LspPickerToggleScope)
                }
                KeyCode::Up => Some(Command::LspPickerMoveUp),
                KeyCode::Char('p') if event.modifiers.ctrl => Some(Command::LspPickerMoveUp),
                KeyCode::Char('k') if !event.modifiers.has_non_shift() => {
                    Some(Command::LspPickerMoveUp)
                }
                KeyCode::Down => Some(Command::LspPickerMoveDown),
                KeyCode::Char('n') if event.modifiers.ctrl => Some(Command::LspPickerMoveDown),
                KeyCode::Char('j') if !event.modifiers.has_non_shift() => {
                    Some(Command::LspPickerMoveDown)
                }
                _ => None,
            },
            Mode::GlobalSearch => {
                let ctrl_only =
                    event.modifiers.ctrl && !event.modifiers.alt && !event.modifiers.super_key;
                let alt_only =
                    event.modifiers.alt && !event.modifiers.ctrl && !event.modifiers.super_key;
                match event.code {
                    KeyCode::Esc => Some(Command::GlobalSearchSetNavMode(true)),
                    KeyCode::Char('c' | 'C') if ctrl_only => Some(Command::CloseGlobalSearch),
                    KeyCode::Enter if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchSelect { split: None })
                    }
                    KeyCode::Char('v' | 'V') if ctrl_only => Some(Command::GlobalSearchSelect {
                        split: Some(crate::layout_tree::SplitAxis::Vertical),
                    }),
                    KeyCode::Char('s' | 'S' | 'x' | 'X') if ctrl_only => {
                        Some(Command::GlobalSearchSelect {
                            split: Some(crate::layout_tree::SplitAxis::Horizontal),
                        })
                    }
                    KeyCode::Up if alt_only => Some(Command::GlobalSearchHistoryPrev),
                    KeyCode::Down if alt_only => Some(Command::GlobalSearchHistoryNext),
                    KeyCode::Up => Some(Command::GlobalSearchMoveUp),
                    KeyCode::Char('p' | 'P' | 'k' | 'K') if ctrl_only => {
                        Some(Command::GlobalSearchMoveUp)
                    }
                    KeyCode::Down => Some(Command::GlobalSearchMoveDown),
                    KeyCode::Char('n' | 'N' | 'j' | 'J') if ctrl_only => {
                        Some(Command::GlobalSearchMoveDown)
                    }
                    KeyCode::PageUp => Some(Command::GlobalSearchPageUp),
                    KeyCode::Char('u' | 'U') if ctrl_only => Some(Command::GlobalSearchPageUp),
                    KeyCode::PageDown => Some(Command::GlobalSearchPageDown),
                    KeyCode::Char('d' | 'D') if ctrl_only => Some(Command::GlobalSearchPageDown),
                    KeyCode::Tab if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchCycleFilter {
                            reverse: event.modifiers.shift,
                        })
                    }
                    KeyCode::BackTab => Some(Command::GlobalSearchCycleFilter { reverse: true }),
                    KeyCode::Char('c' | 'C') if alt_only => Some(Command::GlobalSearchCycleCase),
                    KeyCode::Char('t' | 'T' | 'i' | 'I') if ctrl_only => {
                        Some(Command::GlobalSearchCycleCase)
                    }
                    KeyCode::Char('r' | 'R') if alt_only || ctrl_only => {
                        Some(Command::GlobalSearchToggleRegex)
                    }
                    KeyCode::Char('h' | 'H') if alt_only || ctrl_only => {
                        Some(Command::GlobalSearchToggleHidden)
                    }
                    KeyCode::Left if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchCursorLeft)
                    }
                    KeyCode::Right if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchCursorRight)
                    }
                    KeyCode::Home if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchCursorHome)
                    }
                    KeyCode::Char('a' | 'A') if ctrl_only => Some(Command::GlobalSearchCursorHome),
                    KeyCode::End if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchCursorEnd)
                    }
                    KeyCode::Char('e' | 'E') if ctrl_only => Some(Command::GlobalSearchCursorEnd),
                    KeyCode::Backspace if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchBackspace)
                    }
                    KeyCode::Delete if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchDelete)
                    }
                    KeyCode::Char(c) if !event.modifiers.has_non_shift() => {
                        Some(Command::GlobalSearchPushChar(c))
                    }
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
                    KeyCode::Left => Some(Command::PromptMoveLeft),
                    KeyCode::Right => Some(Command::PromptMoveRight),
                    KeyCode::Home => Some(Command::PromptMoveHome),
                    KeyCode::End => Some(Command::PromptMoveEnd),
                    KeyCode::Delete => Some(Command::PromptDelete),
                    KeyCode::Up => Some(Command::PromptHistoryPrev),
                    KeyCode::Down => Some(Command::PromptHistoryNext),
                    KeyCode::Char(c) => Some(Command::SearchPushChar(c)),
                    _ => None,
                }
            }
            Mode::Normal | Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
                if event.modifiers.has_non_shift() && !event.modifiers.ctrl {
                    self.clear_pending();
                    return None;
                }
                if event.modifiers.ctrl {
                    // fallthrough to ctrl match block
                } else if event.modifiers.has_non_shift() {
                    self.clear_pending();
                    return None;
                }

                if event.modifiers.ctrl {
                    match event.code {
                        KeyCode::Char('h') | KeyCode::Char('H') => {
                            self.clear_pending();
                            return Some(Command::FocusPane(Direction::Left));
                        }
                        KeyCode::Char('j') | KeyCode::Char('J') => {
                            self.clear_pending();
                            return Some(Command::FocusPane(Direction::Down));
                        }
                        KeyCode::Char('k') | KeyCode::Char('K') => {
                            self.clear_pending();
                            return Some(Command::FocusPane(Direction::Up));
                        }
                        KeyCode::Char('l') | KeyCode::Char('L') => {
                            self.clear_pending();
                            return Some(Command::FocusPane(Direction::Right));
                        }
                        KeyCode::Char('w') | KeyCode::Char('W') => {
                            if self.pending_state == PendingState::Window {
                                self.clear_pending();
                                return Some(Command::FocusNextPane);
                            }
                            self.pending_state = PendingState::Window;
                            self.refresh_display();
                            return None;
                        }
                        KeyCode::Char('v') | KeyCode::Char('V') => {
                            self.clear_pending();
                            if mode == Mode::VisualBlock {
                                return Some(Command::ExitVisual);
                            }
                            return Some(Command::EnterVisual(VisualKind::Block));
                        }
                        KeyCode::Char('r') | KeyCode::Char('R') => {
                            self.clear_pending();
                            return Some(Command::Redo);
                        }
                        KeyCode::Char('d') | KeyCode::Char('D') => {
                            let cnt = self.total_count();
                            self.clear_pending();
                            return Some(Command::Motion {
                                motion: Motion::HalfPageDown,
                                count: cnt,
                            });
                        }
                        KeyCode::Char('u') | KeyCode::Char('U') => {
                            let cnt = self.total_count();
                            self.clear_pending();
                            return Some(Command::Motion {
                                motion: Motion::HalfPageUp,
                                count: cnt,
                            });
                        }
                        KeyCode::Char('f') | KeyCode::Char('F') => {
                            let cnt = self.total_count();
                            self.clear_pending();
                            return Some(Command::Motion {
                                motion: Motion::PageDown,
                                count: cnt,
                            });
                        }
                        KeyCode::Char('b') | KeyCode::Char('B') => {
                            let cnt = self.total_count();
                            self.clear_pending();
                            return Some(Command::Motion {
                                motion: Motion::PageUp,
                                count: cnt,
                            });
                        }
                        KeyCode::Char('o') | KeyCode::Char('O') => {
                            self.clear_pending();
                            return Some(Command::JumpListStep { forward: false });
                        }
                        KeyCode::Char('i') | KeyCode::Char('I') => {
                            self.clear_pending();
                            return Some(Command::JumpListStep { forward: true });
                        }
                        KeyCode::Char('a') | KeyCode::Char('A') => {
                            let cnt = self.total_count().unwrap_or(1);
                            self.clear_pending();
                            return Some(Command::AdjustNumber {
                                delta: 1,
                                count: cnt,
                            });
                        }
                        KeyCode::Char('x') | KeyCode::Char('X') => {
                            let cnt = self.total_count().unwrap_or(1);
                            self.clear_pending();
                            return Some(Command::AdjustNumber {
                                delta: -1,
                                count: cnt,
                            });
                        }
                        KeyCode::Char('6') | KeyCode::Char('^') | KeyCode::Char('\x1e') => {
                            self.clear_pending();
                            return Some(Command::AlternateBuffer);
                        }
                        _ => {
                            self.clear_pending();
                            return None;
                        }
                    }
                }

                if event.code == KeyCode::Esc {
                    self.clear_pending();
                    if mode == Mode::Visual || mode == Mode::VisualLine || mode == Mode::VisualBlock
                    {
                        return Some(Command::ExitVisual);
                    }
                }

                if self.pending_state == PendingState::None {
                    match event.code {
                        KeyCode::Left => return self.handle_direction(Direction::Left),
                        KeyCode::Down => return self.handle_direction(Direction::Down),
                        KeyCode::Up => return self.handle_direction(Direction::Up),
                        KeyCode::Right => return self.handle_direction(Direction::Right),
                        KeyCode::PageUp => {
                            return self.handle_action(mode, Some(Motion::PageUp), None, None);
                        }
                        KeyCode::PageDown => {
                            return self.handle_action(mode, Some(Motion::PageDown), None, None);
                        }
                        _ => {}
                    }
                }

                let c = match event.code {
                    KeyCode::Char(c) => {
                        if event.modifiers.shift && c.is_ascii_lowercase() {
                            c.to_ascii_uppercase()
                        } else {
                            c
                        }
                    }

                    _ => {
                        self.clear_pending();
                        return None;
                    }
                };

                match self.pending_state {
                    PendingState::Window => {
                        let steps = self.take_count().clamp(1, u16::MAX as usize) as u16;
                        self.clear_pending();
                        match c {
                            'h' => return Some(Command::FocusPane(Direction::Left)),
                            'j' => return Some(Command::FocusPane(Direction::Down)),
                            'k' => return Some(Command::FocusPane(Direction::Up)),
                            'l' => return Some(Command::FocusPane(Direction::Right)),
                            'w' => return Some(Command::FocusNextPane),
                            'v' => {
                                return Some(Command::SplitPane {
                                    axis: crate::layout_tree::SplitAxis::Vertical,
                                    path: None,
                                });
                            }
                            's' => {
                                return Some(Command::SplitPane {
                                    axis: crate::layout_tree::SplitAxis::Horizontal,
                                    path: None,
                                });
                            }
                            'q' | 'c' => return Some(Command::ClosePane { force: false }),
                            'o' => return Some(Command::CloseOtherPanes),
                            'z' => return Some(Command::ToggleZoomPane),
                            'T' => return Some(Command::BreakPaneToTab),
                            '>' => {
                                return Some(Command::ResizePane {
                                    axis: crate::layout_tree::SplitAxis::Vertical,
                                    grow: true,
                                    steps,
                                });
                            }
                            '<' => {
                                return Some(Command::ResizePane {
                                    axis: crate::layout_tree::SplitAxis::Vertical,
                                    grow: false,
                                    steps,
                                });
                            }
                            '+' => {
                                return Some(Command::ResizePane {
                                    axis: crate::layout_tree::SplitAxis::Horizontal,
                                    grow: true,
                                    steps,
                                });
                            }
                            '-' => {
                                return Some(Command::ResizePane {
                                    axis: crate::layout_tree::SplitAxis::Horizontal,
                                    grow: false,
                                    steps,
                                });
                            }
                            '=' => return Some(Command::EqualizePanes),
                            _ => return None,
                        }
                    }
                    PendingState::Leader => {
                        if c == 'D' {
                            self.clear_pending();
                            return Some(Command::DetachClient);
                        }
                        if mode != Mode::Normal {
                            self.clear_pending();
                            return None;
                        }
                        match c {
                            'a' => {
                                self.clear_pending();
                                return Some(Command::ToggleAgentsPanel);
                            }
                            'b' => {
                                self.clear_pending();
                                return Some(Command::OpenPicker(
                                    crate::picker::PickerKind::Buffers,
                                ));
                            }
                            'c' => {
                                self.clear_pending();
                                return Some(Command::TabNew { path: None });
                            }
                            'd' => {
                                self.clear_pending();
                                return Some(Command::OpenDiagnostics);
                            }
                            'e' => {
                                self.clear_pending();
                                return Some(Command::ToggleExplorer);
                            }
                            'g' => {
                                self.clear_pending();
                                return Some(Command::ToggleGit);
                            }
                            'w' => {
                                self.clear_pending();
                                return Some(Command::ToggleWorkspacesSidebar);
                            }
                            't' => {
                                self.clear_pending();
                                return Some(Command::OpenTerminal {
                                    command: None,
                                    as_agent: false,
                                    split: None,
                                });
                            }
                            'T' => {
                                self.clear_pending();
                                return Some(Command::TabTerm {
                                    command: None,
                                    as_agent: false,
                                });
                            }
                            'z' => {
                                self.clear_pending();
                                return Some(Command::ToggleZoomPane);
                            }
                            'v' => {
                                self.clear_pending();
                                return Some(Command::SplitPane {
                                    axis: crate::layout_tree::SplitAxis::Vertical,
                                    path: None,
                                });
                            }
                            's' => {
                                self.clear_pending();
                                return Some(Command::SplitPane {
                                    axis: crate::layout_tree::SplitAxis::Horizontal,
                                    path: None,
                                });
                            }
                            'q' => {
                                self.clear_pending();
                                return Some(Command::ClosePane { force: false });
                            }
                            'h' => {
                                self.clear_pending();
                                return Some(Command::PrevTab);
                            }
                            'l' => {
                                self.clear_pending();
                                return Some(Command::NextTab);
                            }
                            '1'..='9' => {
                                self.clear_pending();
                                return Some(Command::SelectTabByIndex(
                                    (c as usize) - ('0' as usize),
                                ));
                            }
                            'f' => {
                                self.pending_state = PendingState::LeaderFind;
                                self.refresh_display();
                                return None;
                            }
                            _ => {
                                self.clear_pending();
                                return None;
                            }
                        }
                    }
                    PendingState::LeaderFind => {
                        self.clear_pending();
                        match c {
                            'f' => {
                                return Some(Command::OpenPicker(crate::picker::PickerKind::Files));
                            }
                            'b' => {
                                return Some(Command::OpenPicker(
                                    crate::picker::PickerKind::Buffers,
                                ));
                            }
                            'g' => {
                                return Some(Command::OpenGlobalSearch {
                                    initial_query: None,
                                });
                            }
                            'w' => {
                                return Some(Command::OpenPicker(
                                    crate::picker::PickerKind::Workspaces,
                                ));
                            }
                            _ => return None,
                        }
                    }
                    PendingState::AwaitingMarkSet => {
                        self.clear_pending();
                        if c.is_ascii_lowercase() {
                            return Some(Command::SetMark(c));
                        }
                        return None;
                    }
                    PendingState::AwaitingMarkJump { exact_col } => {
                        self.clear_pending();
                        if c.is_ascii_lowercase() {
                            return Some(Command::JumpToMark { mark: c, exact_col });
                        }
                        return None;
                    }
                    PendingState::PendingIndent { outdent } => {
                        let cnt = self.take_count();
                        self.clear_pending();
                        let trigger_char = if outdent { '<' } else { '>' };
                        if c == trigger_char {
                            return Some(Command::IndentLines {
                                outdent,
                                count: cnt,
                                visual: false,
                            });
                        } else {
                            return None;
                        }
                    }
                    PendingState::AwaitingRegister => {
                        self.pending_register = Some(c);
                        self.pending_state = PendingState::None;
                        self.refresh_display();
                        return None;
                    }
                    PendingState::AwaitingReplace => {
                        let cnt = self.take_count();
                        self.clear_pending();
                        return Some(Command::ReplaceChar { ch: c, count: cnt });
                    }
                    PendingState::AwaitingCharFind(kind) => {
                        return self.handle_action(
                            mode,
                            Some(Motion::CharFind { kind, target: c }),
                            None,
                            None,
                        );
                    }
                    PendingState::AwaitingTextObject(_) => {
                        let kind = match c {
                            'w' => TextObjectKind::Word,
                            'W' => TextObjectKind::BigWord,
                            '"' => TextObjectKind::DoubleQuote,
                            '\'' => TextObjectKind::SingleQuote,
                            '`' => TextObjectKind::Backtick,
                            '(' | ')' | 'b' => TextObjectKind::Paren,
                            '[' | ']' => TextObjectKind::Bracket,
                            '{' | '}' | 'B' => TextObjectKind::Brace,
                            _ => {
                                self.clear_pending();
                                return None;
                            }
                        };
                        return self.handle_text_object(mode, kind);
                    }
                    PendingState::PrefixG => match c {
                        'j' => {
                            let count = self.take_count();
                            self.clear_pending();
                            return Some(Command::MoveVisualLine { down: true, count });
                        }
                        'k' => {
                            let count = self.take_count();
                            self.clear_pending();
                            return Some(Command::MoveVisualLine { down: false, count });
                        }
                        'v' => {
                            self.clear_pending();
                            return Some(Command::ReselectVisual);
                        }
                        'g' => {
                            return self.handle_action(mode, Some(Motion::FileStart), None, None);
                        }

                        'e' => {
                            return self.handle_action(
                                mode,
                                Some(Motion::WordEndBackward),
                                None,
                                None,
                            );
                        }
                        'p' => {
                            let cnt = self.take_count();
                            let reg = self.pending_register;
                            self.clear_pending();
                            return Some(Command::Paste {
                                before: false,
                                count: cnt,
                                register: reg,
                                move_cursor_after: true,
                            });
                        }
                        'P' => {
                            let cnt = self.take_count();
                            let reg = self.pending_register;
                            self.clear_pending();
                            return Some(Command::Paste {
                                before: true,
                                count: cnt,
                                register: reg,
                                move_cursor_after: true,
                            });
                        }
                        'd' => {
                            self.clear_pending();
                            return Some(Command::LspGotoDefinition);
                        }
                        'D' => {
                            self.clear_pending();
                            return Some(Command::LspGotoDeclaration);
                        }
                        'i' => {
                            self.clear_pending();
                            return Some(Command::LspGotoImplementation);
                        }
                        'y' => {
                            self.clear_pending();
                            return Some(Command::LspGotoTypeDefinition);
                        }
                        'r' => {
                            self.clear_pending();
                            return Some(Command::LspReferences);
                        }
                        'f' => {
                            self.clear_pending();
                            return Some(Command::OpenTerminalFileLink);
                        }
                        '_' => {
                            return self.handle_action(
                                mode,
                                Some(Motion::LineLastNonBlank),
                                None,
                                None,
                            );
                        }
                        't' => {
                            let count = self.total_count();
                            self.clear_pending();
                            if let Some(n) = count {
                                return Some(Command::SelectTabByIndex(n));
                            }
                            return Some(Command::NextTab);
                        }
                        'T' => {
                            self.clear_pending();
                            return Some(Command::PrevTab);
                        }

                        _ => {
                            self.clear_pending();
                            return None;
                        }
                    },
                    PendingState::PrefixZ => {
                        let cmd = match c {
                            'z' => Some(Command::AlignViewport(ViewportAlign::Center)),
                            't' => Some(Command::AlignViewport(ViewportAlign::Top)),
                            'b' => Some(Command::AlignViewport(ViewportAlign::Bottom)),
                            _ => None,
                        };
                        self.clear_pending();
                        return cmd;
                    }

                    PendingState::BracketOpen => {
                        self.clear_pending();
                        match c {
                            'a' => return Some(Command::JumpUrgentAgent { next: false }),
                            'b' => return Some(Command::PrevBuffer),
                            'c' => return Some(Command::JumpPromptZone { next: false }),
                            'm' => return Some(Command::TermCommentJump { forward: false }),
                            'd' => return Some(Command::LspPrevDiagnostic),
                            't' => return Some(Command::PrevTab),
                            'w' => return Some(Command::PrevWorkspace),
                            _ => return None,
                        }
                    }
                    PendingState::BracketClose => {
                        self.clear_pending();
                        match c {
                            'a' => return Some(Command::JumpUrgentAgent { next: true }),
                            'b' => return Some(Command::NextBuffer),
                            'c' => return Some(Command::JumpPromptZone { next: true }),
                            'm' => return Some(Command::TermCommentJump { forward: true }),
                            'd' => return Some(Command::LspNextDiagnostic),
                            't' => return Some(Command::NextTab),
                            'w' => return Some(Command::NextWorkspace),
                            _ => return None,
                        }
                    }
                    PendingState::None => {}
                }

                if c.is_ascii_digit() {
                    let d = c.to_digit(10).unwrap() as usize;
                    if d == 0 && self.pre_count.is_none() && self.post_count.is_none() {
                        return self.handle_action(mode, Some(Motion::LineStart), None, None);
                    } else {
                        self.push_digit(d);
                        return None;
                    }
                }

                match c {
                    'K' => {
                        self.clear_pending();
                        Some(Command::LspHover)
                    }
                    '"' => {
                        self.pending_state = PendingState::AwaitingRegister;
                        self.refresh_display();
                        None
                    }
                    'r' => {
                        self.pending_state = PendingState::AwaitingReplace;
                        self.refresh_display();
                        None
                    }
                    'f' => {
                        self.pending_state =
                            PendingState::AwaitingCharFind(CharFindKind::FindForward);
                        self.refresh_display();
                        None
                    }
                    'F' => {
                        self.pending_state =
                            PendingState::AwaitingCharFind(CharFindKind::FindBackward);
                        self.refresh_display();
                        None
                    }
                    't' => {
                        self.pending_state =
                            PendingState::AwaitingCharFind(CharFindKind::TillForward);
                        self.refresh_display();
                        None
                    }
                    c if c == self.leader
                        && self.pending_state == PendingState::None
                        && self.pending_op.is_none()
                        && self.pre_count.is_none()
                        && matches!(
                            mode,
                            Mode::Normal | Mode::Visual | Mode::VisualLine | Mode::VisualBlock
                        ) =>
                    {
                        self.pending_state = PendingState::Leader;
                        self.refresh_display();
                        None
                    }
                    'T' => {
                        self.pending_state =
                            PendingState::AwaitingCharFind(CharFindKind::TillBackward);
                        self.refresh_display();
                        None
                    }
                    'i' if self.pending_op.is_some()
                        || mode == Mode::Visual
                        || mode == Mode::VisualLine
                        || mode == Mode::VisualBlock =>
                    {
                        self.pending_state =
                            PendingState::AwaitingTextObject(TextObjectScope::Inner);
                        self.refresh_display();
                        None
                    }
                    'a' if self.pending_op.is_some()
                        || mode == Mode::Visual
                        || mode == Mode::VisualLine
                        || mode == Mode::VisualBlock =>
                    {
                        self.pending_state =
                            PendingState::AwaitingTextObject(TextObjectScope::Around);
                        self.refresh_display();
                        None
                    }
                    'g' => {
                        self.pending_state = PendingState::PrefixG;
                        self.refresh_display();
                        None
                    }
                    'z' => {
                        if self.pending_op.is_some() {
                            self.clear_pending();
                            return None;
                        }
                        self.pending_state = PendingState::PrefixZ;
                        self.refresh_display();
                        None
                    }
                    '[' => {
                        if self.pending_op.is_some() {
                            self.clear_pending();
                            return None;
                        }
                        self.pending_state = PendingState::BracketOpen;
                        self.refresh_display();
                        None
                    }
                    ']' => {
                        if self.pending_op.is_some() {
                            self.clear_pending();
                            return None;
                        }
                        self.pending_state = PendingState::BracketClose;
                        self.refresh_display();
                        None
                    }

                    'w' => self.handle_action(mode, Some(Motion::WordForward), None, None),
                    '{' => self.handle_action(mode, Some(Motion::ParagraphBackward), None, None),
                    '}' => self.handle_action(mode, Some(Motion::ParagraphForward), None, None),
                    'H' => self.handle_action(mode, Some(Motion::ScreenTop), None, None),
                    'M' => self.handle_action(mode, Some(Motion::ScreenMiddle), None, None),
                    'L' => self.handle_action(mode, Some(Motion::ScreenBottom), None, None),
                    '*' => {
                        self.clear_pending();
                        Some(Command::SearchWordUnderCursor { backward: false })
                    }
                    '#' => {
                        self.clear_pending();
                        Some(Command::SearchWordUnderCursor { backward: true })
                    }
                    'm' => {
                        self.pending_state = PendingState::AwaitingMarkSet;
                        self.refresh_display();
                        None
                    }
                    '\'' => {
                        self.pending_state = PendingState::AwaitingMarkJump { exact_col: false };
                        self.refresh_display();
                        None
                    }
                    '`' => {
                        self.pending_state = PendingState::AwaitingMarkJump { exact_col: true };
                        self.refresh_display();
                        None
                    }
                    '>' => {
                        if mode == Mode::Visual
                            || mode == Mode::VisualLine
                            || mode == Mode::VisualBlock
                        {
                            let cnt = self.take_count();
                            self.clear_pending();
                            Some(Command::IndentLines {
                                outdent: false,
                                count: cnt,
                                visual: true,
                            })
                        } else {
                            self.pending_state = PendingState::PendingIndent { outdent: false };
                            self.refresh_display();
                            None
                        }
                    }
                    '<' => {
                        if mode == Mode::Visual
                            || mode == Mode::VisualLine
                            || mode == Mode::VisualBlock
                        {
                            let cnt = self.take_count();
                            self.clear_pending();
                            Some(Command::IndentLines {
                                outdent: true,
                                count: cnt,
                                visual: true,
                            })
                        } else {
                            self.pending_state = PendingState::PendingIndent { outdent: true };
                            self.refresh_display();
                            None
                        }
                    }

                    'b' => self.handle_action(mode, Some(Motion::WordBackward), None, None),
                    'e' => self.handle_action(mode, Some(Motion::WordEnd), None, None),
                    'W' => self.handle_action(mode, Some(Motion::BigWordForward), None, None),
                    'B' => self.handle_action(mode, Some(Motion::BigWordBackward), None, None),
                    'E' => self.handle_action(mode, Some(Motion::BigWordEnd), None, None),
                    '^' => self.handle_action(mode, Some(Motion::LineFirstNonBlank), None, None),
                    '$' => self.handle_action(mode, Some(Motion::LineEnd), None, None),
                    '%' => self.handle_action(mode, Some(Motion::MatchBracket), None, None),
                    ';' => self.handle_action(
                        mode,
                        Some(Motion::RepeatCharFind { reverse: false }),
                        None,
                        None,
                    ),
                    ',' => self.handle_action(
                        mode,
                        Some(Motion::RepeatCharFind { reverse: true }),
                        None,
                        None,
                    ),
                    'G' => self.handle_action(mode, Some(Motion::FileEnd), None, None),
                    'd' => self.handle_action(mode, None, Some(Operator::Delete), None),
                    'c' => self.handle_action(mode, None, Some(Operator::Change), None),
                    'y' => self.handle_action(mode, None, Some(Operator::Yank), None),
                    '=' => self.handle_action(mode, None, Some(Operator::Format), None),
                    'h' => self.handle_direction(Direction::Left),
                    'j' => self.handle_direction(Direction::Down),
                    'k' => self.handle_direction(Direction::Up),
                    'l' => self.handle_direction(Direction::Right),
                    'x' => {
                        let cnt = self.take_count();
                        let reg = self.pending_register;
                        self.clear_pending();
                        if mode == Mode::Visual
                            || mode == Mode::VisualLine
                            || mode == Mode::VisualBlock
                        {
                            return Some(Command::ApplyOperator {
                                op: Operator::Delete,
                                target: OperatorTarget::VisualSelection,
                                count: cnt,
                                register: reg,
                            });
                        }
                        Some(Command::DeleteCharUnderCursor {
                            count: cnt,
                            register: reg,
                        })
                    }
                    'D' => {
                        let cnt = self.take_count();
                        let reg = self.pending_register;
                        self.clear_pending();
                        Some(Command::ApplyOperator {
                            op: Operator::Delete,
                            target: OperatorTarget::Motion(Motion::LineEnd),
                            count: cnt,
                            register: reg,
                        })
                    }
                    'C' => {
                        let cnt = self.take_count();
                        let reg = self.pending_register;
                        self.clear_pending();
                        Some(Command::ApplyOperator {
                            op: Operator::Change,
                            target: OperatorTarget::Motion(Motion::LineEnd),
                            count: cnt,
                            register: reg,
                        })
                    }
                    'Y' => {
                        let cnt = self.take_count();
                        let reg = self.pending_register;
                        self.clear_pending();
                        Some(Command::ApplyOperator {
                            op: Operator::Yank,
                            target: OperatorTarget::Line,
                            count: cnt,
                            register: reg,
                        })
                    }
                    's' => {
                        let cnt = self.take_count();
                        let reg = self.pending_register;
                        self.clear_pending();
                        Some(Command::SubstituteChar {
                            count: cnt,
                            register: reg,
                        })
                    }
                    'S' => {
                        let cnt = self.take_count();
                        let reg = self.pending_register;
                        self.clear_pending();
                        Some(Command::ApplyOperator {
                            op: Operator::Change,
                            target: OperatorTarget::Line,
                            count: cnt,
                            register: reg,
                        })
                    }
                    '~' => {
                        let cnt = self.take_count();
                        self.clear_pending();
                        Some(Command::ToggleCase { count: cnt })
                    }
                    'J' => {
                        let cnt = self.take_count();
                        self.clear_pending();
                        Some(Command::JoinLines { count: cnt })
                    }
                    '.' => {
                        let cnt = self.total_count();
                        self.clear_pending();
                        Some(Command::RepeatLastEdit { count: cnt })
                    }
                    'p' => {
                        let cnt = self.take_count();
                        let reg = self.pending_register;
                        self.clear_pending();
                        Some(Command::Paste {
                            before: false,
                            count: cnt,
                            register: reg,
                            move_cursor_after: false,
                        })
                    }
                    'P' => {
                        let cnt = self.take_count();
                        let reg = self.pending_register;
                        self.clear_pending();
                        Some(Command::Paste {
                            before: true,
                            count: cnt,
                            register: reg,
                            move_cursor_after: false,
                        })
                    }
                    'u' => {
                        self.clear_pending();
                        Some(Command::Undo)
                    }
                    'i' => {
                        self.clear_pending();
                        Some(Command::EnterInsertMode(InsertPosition::BeforeCursor))
                    }
                    'I' => {
                        self.clear_pending();
                        if mode == Mode::VisualBlock {
                            Some(Command::VisualBlockInsert { append: false })
                        } else {
                            Some(Command::EnterInsertMode(InsertPosition::LineStartNonBlank))
                        }
                    }
                    'a' => {
                        self.clear_pending();
                        Some(Command::EnterInsertMode(InsertPosition::AfterCursor))
                    }
                    'A' => {
                        self.clear_pending();
                        if mode == Mode::VisualBlock {
                            Some(Command::VisualBlockInsert { append: true })
                        } else {
                            Some(Command::EnterInsertMode(InsertPosition::LineEnd))
                        }
                    }
                    'o' => {
                        self.clear_pending();
                        if mode == Mode::Visual
                            || mode == Mode::VisualLine
                            || mode == Mode::VisualBlock
                        {
                            Some(Command::SwapVisualAnchor)
                        } else {
                            Some(Command::EnterInsertMode(InsertPosition::OpenBelow))
                        }
                    }
                    'O' => {
                        self.clear_pending();
                        Some(Command::EnterInsertMode(InsertPosition::OpenAbove))
                    }
                    'v' => {
                        self.clear_pending();
                        if mode == Mode::Visual {
                            return Some(Command::ExitVisual);
                        }
                        Some(Command::EnterVisual(VisualKind::Char))
                    }
                    'V' => {
                        self.clear_pending();
                        if mode == Mode::VisualLine {
                            return Some(Command::ExitVisual);
                        }
                        Some(Command::EnterVisual(VisualKind::Line))
                    }
                    ':' => {
                        self.clear_pending();
                        Some(Command::EnterCommandMode)
                    }
                    '/' => {
                        self.clear_pending();
                        Some(Command::EnterSearch(SearchDirection::Forward))
                    }
                    '?' => {
                        self.clear_pending();
                        Some(Command::EnterSearch(SearchDirection::Backward))
                    }
                    'n' => {
                        self.clear_pending();
                        Some(Command::SearchNext { reverse: false })
                    }
                    'N' => {
                        self.clear_pending();
                        Some(Command::SearchNext { reverse: true })
                    }
                    _ => {
                        self.clear_pending();
                        None
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn equals_operator_maps_double_equals_motion_and_visual() {
        let mut km = KeyMapper::new(' ');
        let ch = |c| KeyEvent::plain(KeyCode::Char(c));

        // == maps to Format Line
        assert_eq!(km.map(Mode::Normal, ch('=')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('=')),
            Some(Command::ApplyOperator {
                op: Operator::Format,
                target: OperatorTarget::Line,
                count: 1,
                register: None,
            })
        );

        // 2== maps to Format Line count 2
        assert_eq!(km.map(Mode::Normal, ch('2')), None);
        assert_eq!(km.map(Mode::Normal, ch('=')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('=')),
            Some(Command::ApplyOperator {
                op: Operator::Format,
                target: OperatorTarget::Line,
                count: 2,
                register: None,
            })
        );

        // gg=G maps to FileStart then Format FileEnd
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('g')),
            Some(Command::Motion {
                motion: Motion::FileStart,
                count: None
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('=')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('G')),
            Some(Command::ApplyOperator {
                op: Operator::Format,
                target: OperatorTarget::Motion(Motion::FileEnd),
                count: 0,
                register: None,
            })
        );

        // Visual = maps to Format VisualSelection
        assert_eq!(
            km.map(Mode::Visual, ch('=')),
            Some(Command::ApplyOperator {
                op: Operator::Format,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: None,
            })
        );
    }

    #[test]
    fn maps_m4_1_motions_and_commands() {
        let mut mapper = KeyMapper::new(' ');

        let ctrl = |c| {
            KeyEvent::new(
                KeyCode::Char(c),
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
            )
        };
        let plain = |c| KeyEvent::plain(KeyCode::Char(c));

        // Single keys
        assert_eq!(
            mapper.map(Mode::Normal, plain('{')),
            Some(Command::Motion {
                motion: Motion::ParagraphBackward,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, plain('}')),
            Some(Command::Motion {
                motion: Motion::ParagraphForward,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, plain('H')),
            Some(Command::Motion {
                motion: Motion::ScreenTop,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, plain('M')),
            Some(Command::Motion {
                motion: Motion::ScreenMiddle,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, plain('L')),
            Some(Command::Motion {
                motion: Motion::ScreenBottom,
                count: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, plain('*')),
            Some(Command::SearchWordUnderCursor { backward: false })
        );
        assert_eq!(
            mapper.map(Mode::Normal, plain('#')),
            Some(Command::SearchWordUnderCursor { backward: true })
        );
        assert_eq!(
            mapper.map(Mode::Normal, ctrl('o')),
            Some(Command::JumpListStep { forward: false })
        );
        assert_eq!(
            mapper.map(Mode::Normal, ctrl('i')),
            Some(Command::JumpListStep { forward: true })
        );
        assert_eq!(
            mapper.map(Mode::Normal, ctrl('a')),
            Some(Command::AdjustNumber { delta: 1, count: 1 })
        );
        assert_eq!(
            mapper.map(Mode::Normal, ctrl('x')),
            Some(Command::AdjustNumber {
                delta: -1,
                count: 1
            })
        );

        // Operators & motions
        mapper.map(Mode::Normal, plain('d'));
        assert_eq!(
            mapper.map(Mode::Normal, plain('}')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Motion(Motion::ParagraphForward),
                count: 1,
                register: None
            })
        );

        mapper.map(Mode::Normal, plain('y'));
        assert_eq!(
            mapper.map(Mode::Normal, plain('{')),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::Motion(Motion::ParagraphBackward),
                count: 1,
                register: None
            })
        );

        // Marks
        mapper.map(Mode::Normal, plain('m'));
        assert_eq!(
            mapper.map(Mode::Normal, plain('a')),
            Some(Command::SetMark('a'))
        );

        mapper.map(Mode::Normal, plain('\''));
        assert_eq!(
            mapper.map(Mode::Normal, plain('b')),
            Some(Command::JumpToMark {
                mark: 'b',
                exact_col: false
            })
        );

        mapper.map(Mode::Normal, plain('`'));
        assert_eq!(
            mapper.map(Mode::Normal, plain('c')),
            Some(Command::JumpToMark {
                mark: 'c',
                exact_col: true
            })
        );

        // Test pending display for mark jumps
        mapper.map(Mode::Normal, plain('\''));
        assert_eq!(mapper.pending_display, "'");
        mapper.clear_pending();

        mapper.map(Mode::Normal, plain('`'));
        assert_eq!(mapper.pending_display, "`");
        mapper.clear_pending();

        // Indents
        mapper.map(Mode::Normal, plain('>'));
        assert_eq!(
            mapper.map(Mode::Normal, plain('>')),
            Some(Command::IndentLines {
                outdent: false,
                count: 1,
                visual: false
            })
        );

        mapper.map(Mode::Normal, plain('3'));
        mapper.map(Mode::Normal, plain('<'));
        assert_eq!(
            mapper.map(Mode::Normal, plain('<')),
            Some(Command::IndentLines {
                outdent: true,
                count: 3,
                visual: false
            })
        );

        // Visual keys
        assert_eq!(
            mapper.map(Mode::Visual, plain('>')),
            Some(Command::IndentLines {
                outdent: false,
                count: 1,
                visual: true
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, plain('<')),
            Some(Command::IndentLines {
                outdent: true,
                count: 1,
                visual: true
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, plain(':')),
            Some(Command::EnterCommandMode)
        );

        // g_
        mapper.map(Mode::Normal, plain('g'));
        assert_eq!(
            mapper.map(Mode::Normal, plain('_')),
            Some(Command::Motion {
                motion: Motion::LineLastNonBlank,
                count: None
            })
        );

        mapper.map(Mode::Normal, plain('d'));
        mapper.map(Mode::Normal, plain('g'));
        assert_eq!(
            mapper.map(Mode::Normal, plain('_')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Motion(Motion::LineLastNonBlank),
                count: 1,
                register: None
            })
        );
    }

    use crate::command::{CharFindKind, TextObjectKind, TextObjectScope, ViewportAlign};
    #[test]
    fn maps_m4_motions_char_find_viewport_and_quick_edits() {
        let mut km = KeyMapper::new(' ');

        // W/B/E/^/%/;/,/Ctrl+f/Ctrl+b -> Motion(...)
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('W'))),
            Some(Command::Motion {
                motion: Motion::BigWordForward,
                count: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('B'))),
            Some(Command::Motion {
                motion: Motion::BigWordBackward,
                count: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('E'))),
            Some(Command::Motion {
                motion: Motion::BigWordEnd,
                count: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('^'))),
            Some(Command::Motion {
                motion: Motion::LineFirstNonBlank,
                count: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('%'))),
            Some(Command::Motion {
                motion: Motion::MatchBracket,
                count: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(';'))),
            Some(Command::Motion {
                motion: Motion::RepeatCharFind { reverse: false },
                count: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(','))),
            Some(Command::Motion {
                motion: Motion::RepeatCharFind { reverse: true },
                count: None
            })
        );
        assert_eq!(
            km.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('f'), Modifiers::CTRL)
            ),
            Some(Command::Motion {
                motion: Motion::PageDown,
                count: None
            })
        );
        assert_eq!(
            km.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('b'), Modifiers::CTRL)
            ),
            Some(Command::Motion {
                motion: Motion::PageUp,
                count: None
            })
        );

        // g+e -> Motion(WordEndBackward); z+z/z+t/z+b -> AlignViewport(...)
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('e'))),
            Some(Command::Motion {
                motion: Motion::WordEndBackward,
                count: None
            })
        );

        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('z'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('z'))),
            Some(Command::AlignViewport(ViewportAlign::Center))
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('z'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('t'))),
            Some(Command::AlignViewport(ViewportAlign::Top))
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('z'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('b'))),
            Some(Command::AlignViewport(ViewportAlign::Bottom))
        );

        // f+')' -> Motion(CharFind(FindForward, ')')); 2+f+',' -> count Some(2)
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('f'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(')'))),
            Some(Command::Motion {
                motion: Motion::CharFind {
                    kind: CharFindKind::FindForward,
                    target: ')'
                },
                count: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('2'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('f'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(','))),
            Some(Command::Motion {
                motion: Motion::CharFind {
                    kind: CharFindKind::FindForward,
                    target: ','
                },
                count: Some(2)
            })
        );

        // d+f+')' -> ApplyOperator(Delete, Motion(CharFind(FindForward, ')')), count: 1, register: None)
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('f'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(')'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Motion(Motion::CharFind {
                    kind: CharFindKind::FindForward,
                    target: ')'
                }),
                count: 1,
                register: None
            })
        );

        // ~ / 3~ -> ToggleCase { count }; r+'X' / 2r'X' -> ReplaceChar { ch: 'X', count }; J / 3J -> JoinLines
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('~'))),
            Some(Command::ToggleCase { count: 1 })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('3'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('~'))),
            Some(Command::ToggleCase { count: 3 })
        );

        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('r'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('X'))),
            Some(Command::ReplaceChar { ch: 'X', count: 1 })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('2'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('r'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('X'))),
            Some(Command::ReplaceChar { ch: 'X', count: 2 })
        );

        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('J'))),
            Some(Command::JoinLines { count: 1 })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('3'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('J'))),
            Some(Command::JoinLines { count: 3 })
        );

        // . / 3. -> RepeatLastEdit { count: None / Some(3) }
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('.'))),
            Some(Command::RepeatLastEdit { count: None })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('3'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('.'))),
            Some(Command::RepeatLastEdit { count: Some(3) })
        );

        // D -> d$, C -> c$, Y -> yy, s -> SubstituteChar, S -> cc
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('D'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Motion(Motion::LineEnd),
                count: 1,
                register: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('C'))),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::Motion(Motion::LineEnd),
                count: 1,
                register: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('Y'))),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::Line,
                count: 1,
                register: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('s'))),
            Some(Command::SubstituteChar {
                count: 1,
                register: None
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('S'))),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::Line,
                count: 1,
                register: None
            })
        );
    }

    #[test]
    fn maps_text_objects_and_named_or_clipboard_registers() {
        let mut km = KeyMapper::new(' ');

        // c+i+w -> ApplyOperator(Change, TextObject(Inner, Word), 1, None)
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('c'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('i'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::TextObject {
                    scope: TextObjectScope::Inner,
                    kind: TextObjectKind::Word
                },
                count: 1,
                register: None
            })
        );

        // d+a+'"' -> ApplyOperator(Delete, TextObject(Around, DoubleQuote), 1, None)
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('a'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('"'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::TextObject {
                    scope: TextObjectScope::Around,
                    kind: TextObjectKind::DoubleQuote
                },
                count: 1,
                register: None
            })
        );

        // y+i+'{' / y+i+'B' -> ApplyOperator(Yank, TextObject(Inner, Brace), 1, None)
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('y'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('i'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('{'))),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::TextObject {
                    scope: TextObjectScope::Inner,
                    kind: TextObjectKind::Brace
                },
                count: 1,
                register: None
            })
        );

        // Visual: v then i+w -> SelectTextObject(Inner, Word); ~ -> ToggleCase { count: 1 }
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::EnterVisual(VisualKind::Char))
        );
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('i'))),
            None
        );
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::SelectTextObject {
                scope: TextObjectScope::Inner,
                kind: TextObjectKind::Word
            })
        );
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('~'))),
            Some(Command::ToggleCase { count: 1 })
        );

        // "+yy -> ApplyOperator(Yank, Line, 1, Some('+')); "ap -> Paste { before: false, count: 1, register: Some('a') }
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('"'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('+'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('y'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('y'))),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::Line,
                count: 1,
                register: Some('+')
            })
        );

        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('"'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('a'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('p'))),
            Some(Command::Paste {
                before: false,
                count: 1,
                register: Some('a'),
                move_cursor_after: false,
            })
        );

        // "Adw -> ApplyOperator(Delete, Motion(WordForward), 1, Some('A'))
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('"'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('A'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('d'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Motion(Motion::WordForward),
                count: 1,
                register: Some('A')
            })
        );

        // Visual "+y -> ApplyOperator(Yank, VisualSelection, 1, Some('+'))
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('"'))),
            None
        );
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('+'))),
            None
        );
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('y'))),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: Some('+')
            })
        );
    }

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
            Some(Command::DeleteCharUnderCursor {
                count: 1,
                register: None
            })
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
                count: 1,
                register: None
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
    fn maps_m4_2_visual_block_and_prompt_keys() {
        let mut km = KeyMapper::new(' ');

        // Ctrl+v
        let ctrl_v = KeyEvent::new(KeyCode::Char('v'), Modifiers::CTRL);
        assert_eq!(
            km.map(Mode::Normal, ctrl_v),
            Some(Command::EnterVisual(VisualKind::Block))
        );
        assert_eq!(
            km.map(Mode::Visual, ctrl_v),
            Some(Command::EnterVisual(VisualKind::Block))
        );
        assert_eq!(
            km.map(Mode::VisualLine, ctrl_v),
            Some(Command::EnterVisual(VisualKind::Block))
        );
        assert_eq!(km.map(Mode::VisualBlock, ctrl_v), Some(Command::ExitVisual));

        // o
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('o'))),
            Some(Command::SwapVisualAnchor)
        );
        assert_eq!(
            km.map(Mode::VisualLine, KeyEvent::plain(KeyCode::Char('o'))),
            Some(Command::SwapVisualAnchor)
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('o'))),
            Some(Command::SwapVisualAnchor)
        );

        // gv
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::ReselectVisual)
        );

        // VisualBlock I, A, d, y, c, ~, r, >, <, :
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('I'))),
            Some(Command::VisualBlockInsert { append: false })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('A'))),
            Some(Command::VisualBlockInsert { append: true })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('d'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: None
            })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('y'))),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: None
            })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('c'))),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: None
            })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('~'))),
            Some(Command::ToggleCase { count: 1 })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('r'))),
            None // pending replace
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('X'))),
            Some(Command::ReplaceChar { ch: 'X', count: 1 })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('>'))),
            Some(Command::IndentLines {
                outdent: false,
                count: 1,
                visual: true
            })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char('<'))),
            Some(Command::IndentLines {
                outdent: true,
                count: 1,
                visual: true
            })
        );
        assert_eq!(
            km.map(Mode::VisualBlock, KeyEvent::plain(KeyCode::Char(':'))),
            Some(Command::EnterCommandMode)
        );

        // Prompt keys in Mode::Command
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::Left)),
            Some(Command::PromptMoveLeft)
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::Right)),
            Some(Command::PromptMoveRight)
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::Home)),
            Some(Command::PromptMoveHome)
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::End)),
            Some(Command::PromptMoveEnd)
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::Delete)),
            Some(Command::PromptDelete)
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::Up)),
            Some(Command::PromptHistoryPrev)
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::Down)),
            Some(Command::PromptHistoryNext)
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::Tab)),
            Some(Command::PromptComplete { reverse: false })
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::new(KeyCode::Tab, Modifiers::SHIFT)),
            Some(Command::PromptComplete { reverse: true })
        );
        assert_eq!(
            km.map(Mode::Command, KeyEvent::plain(KeyCode::BackTab)),
            Some(Command::PromptComplete { reverse: true })
        );

        // Prompt keys in Mode::Search
        assert_eq!(
            km.map(Mode::Search, KeyEvent::plain(KeyCode::Left)),
            Some(Command::PromptMoveLeft)
        );
        assert_eq!(
            km.map(Mode::Search, KeyEvent::plain(KeyCode::Right)),
            Some(Command::PromptMoveRight)
        );
        assert_eq!(
            km.map(Mode::Search, KeyEvent::plain(KeyCode::Home)),
            Some(Command::PromptMoveHome)
        );
        assert_eq!(
            km.map(Mode::Search, KeyEvent::plain(KeyCode::End)),
            Some(Command::PromptMoveEnd)
        );
        assert_eq!(
            km.map(Mode::Search, KeyEvent::plain(KeyCode::Delete)),
            Some(Command::PromptDelete)
        );
        assert_eq!(
            km.map(Mode::Search, KeyEvent::plain(KeyCode::Up)),
            Some(Command::PromptHistoryPrev)
        );
        assert_eq!(
            km.map(Mode::Search, KeyEvent::plain(KeyCode::Down)),
            Some(Command::PromptHistoryNext)
        );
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
            Some(Command::FocusPane(Direction::Left))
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
                KeyEvent::new(KeyCode::Char('l'), Modifiers::SUPER)
            ),
            None
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Left)),
            Some(Command::Move {
                dir: Direction::Left,
                count: 1,
            })
        );
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::F(1))),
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
                count: 6,
                register: None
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
                count: 1,
                register: None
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
                count: 3,
                register: None
            })
        );

        // cw -> ApplyOperator { op: Change, target: Motion(WordForward), count: 1 }
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('c')));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::Motion(Motion::WordForward),
                count: 1,
                register: None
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
                count: 1,
                register: None,
                move_cursor_after: false,
            })
        );
        mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('2')));
        assert_eq!(
            mapper.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('p'))),
            Some(Command::Paste {
                before: false,
                count: 2,
                register: None,
                move_cursor_after: false,
            })
        );
        assert_eq!(
            mapper.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('P'), Modifiers::SHIFT)
            ),
            Some(Command::Paste {
                before: true,
                count: 1,
                register: None,
                move_cursor_after: false,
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
                count: 1,
                register: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('x'))),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('y'))),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: None
            })
        );
        assert_eq!(
            mapper.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('c'))),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::VisualSelection,
                count: 1,
                register: None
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

    #[test]
    fn normal_mode_maps_leader_and_picker_keys() {
        // Default space leader
        let mut km = KeyMapper::new(' ');
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' '))),
            None
        );
        assert_eq!(km.pending_keys(), Some("<SPC>"));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::SplitPane {
                axis: crate::layout_tree::SplitAxis::Vertical,
                path: None
            })
        );

        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' ')));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('s'))),
            Some(Command::SplitPane {
                axis: crate::layout_tree::SplitAxis::Horizontal,
                path: None
            })
        );

        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' ')));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('q'))),
            Some(Command::ClosePane { force: false })
        );

        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' ')));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('f'))),
            None
        );
        assert_eq!(km.pending_keys(), Some("<SPC>f"));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('f'))),
            Some(Command::OpenPicker(crate::picker::PickerKind::Files))
        );

        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' ')));
        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('f')));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('b'))),
            Some(Command::OpenPicker(crate::picker::PickerKind::Buffers))
        );

        // Invalid leader sequence cleanly cancels
        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' ')));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('x'))),
            None
        );
        assert_eq!(km.pending_keys(), None);

        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' ')));
        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('f')));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('x'))),
            None
        );
        assert_eq!(km.pending_keys(), None);

        // Custom leader
        let mut km = KeyMapper::new(',');
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(','))),
            None
        );
        assert_eq!(km.pending_keys(), Some(","));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::SplitPane {
                axis: crate::layout_tree::SplitAxis::Vertical,
                path: None
            })
        );

        km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(',')));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('f'))),
            None
        );
        assert_eq!(km.pending_keys(), Some(",f"));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('b'))),
            Some(Command::OpenPicker(crate::picker::PickerKind::Buffers))
        );

        // Space is ignored as leader here
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' '))),
            None
        );

        // Ctrl+h/j/k/l
        let mut km = KeyMapper::new(' ');
        assert_eq!(
            km.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('h'), Modifiers::CTRL)
            ),
            Some(Command::FocusPane(Direction::Left))
        );
        assert_eq!(
            km.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('j'), Modifiers::CTRL)
            ),
            Some(Command::FocusPane(Direction::Down))
        );
        assert_eq!(
            km.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('k'), Modifiers::CTRL)
            ),
            Some(Command::FocusPane(Direction::Up))
        );
        assert_eq!(
            km.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('l'), Modifiers::CTRL)
            ),
            Some(Command::FocusPane(Direction::Right))
        );

        // Ctrl+w
        assert_eq!(
            km.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL)
            ),
            None
        );
        assert_eq!(km.pending_keys(), Some("^W"));
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::SplitPane {
                axis: crate::layout_tree::SplitAxis::Vertical,
                path: None
            })
        );

        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('s'))),
            Some(Command::SplitPane {
                axis: crate::layout_tree::SplitAxis::Horizontal,
                path: None
            })
        );

        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('q'))),
            Some(Command::ClosePane { force: false })
        );

        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('c'))),
            Some(Command::ClosePane { force: false })
        );

        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('o'))),
            Some(Command::CloseOtherPanes)
        );

        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('h'))),
            Some(Command::FocusPane(Direction::Left))
        );
        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::FocusPane(Direction::Down))
        );
        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('k'))),
            Some(Command::FocusPane(Direction::Up))
        );
        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('l'))),
            Some(Command::FocusPane(Direction::Right))
        );

        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('w'))),
            Some(Command::FocusNextPane)
        );

        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(
            km.map(
                Mode::Normal,
                KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL)
            ),
            Some(Command::FocusNextPane)
        );

        km.map(
            Mode::Normal,
            KeyEvent::new(KeyCode::Char('w'), Modifiers::CTRL),
        );
        assert_eq!(km.map(Mode::Normal, KeyEvent::plain(KeyCode::Esc)), None);
        assert_eq!(km.pending_keys(), None);

        // Mode::Picker
        assert_eq!(
            km.map(Mode::Picker, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::ClosePicker)
        );
        assert_eq!(
            km.map(Mode::Picker, KeyEvent::plain(KeyCode::Enter)),
            Some(Command::PickerSelect { split: None })
        );
        assert_eq!(
            km.map(
                Mode::Picker,
                KeyEvent::new(KeyCode::Char('v'), Modifiers::CTRL)
            ),
            Some(Command::PickerSelect {
                split: Some(crate::layout_tree::SplitAxis::Vertical)
            })
        );
        assert_eq!(
            km.map(
                Mode::Picker,
                KeyEvent::new(KeyCode::Char('s'), Modifiers::CTRL)
            ),
            Some(Command::PickerPersist)
        );
        assert_eq!(
            km.map(
                Mode::Picker,
                KeyEvent::new(KeyCode::Char('x'), Modifiers::CTRL)
            ),
            Some(Command::PickerSelect {
                split: Some(crate::layout_tree::SplitAxis::Horizontal)
            })
        );
        assert_eq!(
            km.map(Mode::Picker, KeyEvent::plain(KeyCode::Up)),
            Some(Command::PickerMoveUp)
        );
        assert_eq!(
            km.map(
                Mode::Picker,
                KeyEvent::new(KeyCode::Char('p'), Modifiers::CTRL)
            ),
            Some(Command::PickerMoveUp)
        );
        assert_eq!(
            km.map(Mode::Picker, KeyEvent::plain(KeyCode::Down)),
            Some(Command::PickerMoveDown)
        );
        assert_eq!(
            km.map(
                Mode::Picker,
                KeyEvent::new(KeyCode::Char('n'), Modifiers::CTRL)
            ),
            Some(Command::PickerMoveDown)
        );
        assert_eq!(
            km.map(Mode::Picker, KeyEvent::plain(KeyCode::Backspace)),
            Some(Command::PickerBackspace)
        );
        assert_eq!(
            km.map(Mode::Picker, KeyEvent::plain(KeyCode::Char('a'))),
            Some(Command::PickerPushChar('a'))
        );
    }

    #[test]
    fn test_keymapper_explorer() {
        let mut km = KeyMapper::new(' ');

        // <leader>e in Normal mode
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char(' '))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('e'))),
            Some(Command::ToggleExplorer)
        );

        // Mode::Explorer
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char(' '))),
            None
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('e'))),
            Some(Command::ToggleExplorer)
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('q'))),
            Some(Command::CloseExplorer)
        );

        // FocusEditor
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::FocusEditor)
        );
        assert_eq!(
            km.map(
                Mode::Explorer,
                KeyEvent::new(KeyCode::Char('l'), Modifiers::CTRL)
            ),
            Some(Command::FocusEditor)
        );

        // j/k
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::ExplorerMove {
                down: true,
                count: 1
            })
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('k'))),
            Some(Command::ExplorerMove {
                down: false,
                count: 1
            })
        );

        // counts 3j, 2k
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('3'))),
            None
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::ExplorerMove {
                down: true,
                count: 3
            })
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('2'))),
            None
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('k'))),
            Some(Command::ExplorerMove {
                down: false,
                count: 2
            })
        );

        // gg/G
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('g'))),
            Some(Command::ExplorerJumpTop)
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('G'))),
            Some(Command::ExplorerJumpBottom)
        );

        // half page
        assert_eq!(
            km.map(
                Mode::Explorer,
                KeyEvent::new(KeyCode::Char('d'), Modifiers::CTRL)
            ),
            Some(Command::ExplorerHalfPage { down: true })
        );
        assert_eq!(
            km.map(
                Mode::Explorer,
                KeyEvent::new(KeyCode::Char('u'), Modifiers::CTRL)
            ),
            Some(Command::ExplorerHalfPage { down: false })
        );

        // open
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Enter)),
            Some(Command::ExplorerOpen { split: None })
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('l'))),
            Some(Command::ExplorerOpen { split: None })
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Right)),
            Some(Command::ExplorerOpen { split: None })
        );

        // collapse/parent
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('h'))),
            Some(Command::ExplorerCollapseOrParent)
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Left)),
            Some(Command::ExplorerCollapseOrParent)
        );

        // splits
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('v'))),
            Some(Command::ExplorerOpen {
                split: Some(crate::layout_tree::SplitAxis::Vertical)
            })
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('s'))),
            Some(Command::ExplorerOpen {
                split: Some(crate::layout_tree::SplitAxis::Horizontal)
            })
        );

        // other
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('.'))),
            Some(Command::ExplorerToggleHidden)
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('R'))),
            Some(Command::ExplorerRefresh)
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('a'))),
            Some(Command::ExplorerStartCreate)
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('r'))),
            Some(Command::ExplorerStartRename)
        );
        assert_eq!(
            km.map(Mode::Explorer, KeyEvent::plain(KeyCode::Char('d'))),
            Some(Command::ExplorerStartDelete)
        );
    }

    #[test]
    fn test_keymapper_gj_gk() {
        let mut km = KeyMapper::new(' ');

        // gj
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::MoveVisualLine {
                down: true,
                count: 1
            })
        );

        // 3gj
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('3'))),
            None
        );
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Char('j'))),
            Some(Command::MoveVisualLine {
                down: true,
                count: 3
            })
        );

        // gk
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Char('k'))),
            Some(Command::MoveVisualLine {
                down: false,
                count: 1
            })
        );

        // 2gk
        assert_eq!(
            km.map(Mode::VisualLine, KeyEvent::plain(KeyCode::Char('2'))),
            None
        );
        assert_eq!(
            km.map(Mode::VisualLine, KeyEvent::plain(KeyCode::Char('g'))),
            None
        );
        assert_eq!(
            km.map(Mode::VisualLine, KeyEvent::plain(KeyCode::Char('k'))),
            Some(Command::MoveVisualLine {
                down: false,
                count: 2
            })
        );
    }

    #[test]
    fn test_git_modes() {
        use crate::command::ViewportAlign;
        let mut k = KeyMapper::new(' ');

        // GitSidebar
        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('j'), Modifiers::NONE)
            ),
            Some(Command::GitMove {
                down: true,
                count: 1
            })
        );
        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('2'), Modifiers::NONE)
            ),
            None
        );
        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('k'), Modifiers::NONE)
            ),
            Some(Command::GitMove {
                down: false,
                count: 2
            })
        );

        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('g'), Modifiers::NONE)
            ),
            None
        );
        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('g'), Modifiers::NONE)
            ),
            Some(Command::GitJumpTop)
        );
        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('G'), Modifiers::NONE)
            ),
            Some(Command::GitJumpBottom)
        );

        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('s'), Modifiers::NONE)
            ),
            Some(Command::GitStage)
        );
        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('c'), Modifiers::NONE)
            ),
            Some(Command::GitStartCommit)
        );

        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char(' '), Modifiers::NONE)
            ),
            None
        );
        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Char('e'), Modifiers::NONE)
            ),
            Some(Command::ToggleExplorer)
        );

        // GitDiff
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(
                    KeyCode::Char('d'),
                    Modifiers {
                        ctrl: true,
                        ..Modifiers::NONE
                    }
                )
            ),
            Some(Command::GitHalfPage { down: true })
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('H'), Modifiers::NONE)
            ),
            Some(Command::GitScreenPos(ViewportAlign::Top))
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('z'), Modifiers::NONE)
            ),
            None
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('t'), Modifiers::NONE)
            ),
            Some(Command::GitAlignViewport(ViewportAlign::Top))
        );

        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('['), Modifiers::NONE)
            ),
            None
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('h'), Modifiers::NONE)
            ),
            Some(Command::GitJumpHunk { next: false })
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char(']'), Modifiers::NONE)
            ),
            None
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('c'), Modifiers::NONE)
            ),
            Some(Command::GitJumpHunk { next: true })
        );

        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('['), Modifiers::NONE)
            ),
            None
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('m'), Modifiers::NONE)
            ),
            Some(Command::GitJumpComment { next: false })
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char(']'), Modifiers::NONE)
            ),
            None
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('m'), Modifiers::NONE)
            ),
            Some(Command::GitJumpComment { next: true })
        );

        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('m'), Modifiers::NONE)
            ),
            Some(Command::GitStartComment)
        );
        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('i'), Modifiers::NONE)
            ),
            Some(Command::GitStartComment)
        );

        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('t'), Modifiers::NONE)
            ),
            Some(Command::GitToggleCommentResolved)
        );
        let mut k2 = KeyMapper::new(',');
        assert_eq!(
            k2.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char(' '), Modifiers::NONE)
            ),
            Some(Command::GitToggleCommentResolved)
        );

        assert_eq!(
            k.map(
                Mode::GitDiff,
                KeyEvent::new(KeyCode::Char('D'), Modifiers::NONE)
            ),
            Some(Command::GitStartDeleteComment)
        );
        assert_eq!(
            k.map(
                Mode::GitSidebar,
                KeyEvent::new(KeyCode::Tab, Modifiers::NONE)
            ),
            Some(Command::GitToggleView)
        );
        assert_eq!(
            k.map(Mode::GitDiff, KeyEvent::new(KeyCode::Tab, Modifiers::NONE)),
            Some(Command::GitToggleView)
        );
    }

    #[test]
    fn maps_operator_with_directions_arrows_and_gp() {
        let mut km = KeyMapper::default();
        let ch = |c| KeyEvent::plain(KeyCode::Char(c));

        // dj, dk, dh, dl
        assert_eq!(km.map(Mode::Normal, ch('d')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('j')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Direction(Direction::Down),
                count: 1,
                register: None,
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('d')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('k')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Direction(Direction::Up),
                count: 1,
                register: None,
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('d')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('h')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Direction(Direction::Left),
                count: 1,
                register: None,
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('d')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('l')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Direction(Direction::Right),
                count: 1,
                register: None,
            })
        );

        // Counts: d2j -> 2, 2dj -> 2, 2d3j -> 6, "a2d3j -> 6 with reg 'a'
        assert_eq!(km.map(Mode::Normal, ch('d')), None);
        assert_eq!(km.map(Mode::Normal, ch('2')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('j')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Direction(Direction::Down),
                count: 2,
                register: None,
            })
        );

        assert_eq!(km.map(Mode::Normal, ch('2')), None);
        assert_eq!(km.map(Mode::Normal, ch('d')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('j')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Direction(Direction::Down),
                count: 2,
                register: None,
            })
        );

        assert_eq!(km.map(Mode::Normal, ch('"')), None);
        assert_eq!(km.map(Mode::Normal, ch('a')), None);
        assert_eq!(km.map(Mode::Normal, ch('2')), None);
        assert_eq!(km.map(Mode::Normal, ch('d')), None);
        assert_eq!(km.map(Mode::Normal, ch('3')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('j')),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Direction(Direction::Down),
                count: 6,
                register: Some('a'),
            })
        );

        // cj, ck, yj, yk
        assert_eq!(km.map(Mode::Normal, ch('c')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('j')),
            Some(Command::ApplyOperator {
                op: Operator::Change,
                target: OperatorTarget::Direction(Direction::Down),
                count: 1,
                register: None,
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('y')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('k')),
            Some(Command::ApplyOperator {
                op: Operator::Yank,
                target: OperatorTarget::Direction(Direction::Up),
                count: 1,
                register: None,
            })
        );

        // Arrow keys in Normal, Visual, and with operators
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Down)),
            Some(Command::Move {
                dir: Direction::Down,
                count: 1,
            })
        );
        assert_eq!(km.map(Mode::Visual, ch('3')), None);
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::Right)),
            Some(Command::Move {
                dir: Direction::Right,
                count: 3,
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('d')), None);
        assert_eq!(km.map(Mode::Normal, ch('2')), None);
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::Up)),
            Some(Command::ApplyOperator {
                op: Operator::Delete,
                target: OperatorTarget::Direction(Direction::Up),
                count: 2,
                register: None,
            })
        );

        // gp, gP, 2gp, "a2gp
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('p')),
            Some(Command::Paste {
                before: false,
                count: 1,
                register: None,
                move_cursor_after: true,
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('P')),
            Some(Command::Paste {
                before: true,
                count: 1,
                register: None,
                move_cursor_after: true,
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('"')), None);
        assert_eq!(km.map(Mode::Normal, ch('a')), None);
        assert_eq!(km.map(Mode::Normal, ch('2')), None);
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('p')),
            Some(Command::Paste {
                before: false,
                count: 2,
                register: Some('a'),
                move_cursor_after: true,
            })
        );
    }

    #[test]
    fn maps_tabline_task_tab_switching_keys() {
        let mut km = KeyMapper::default();
        let ch = |c: char| KeyEvent::plain(KeyCode::Char(c));

        // <leader>h -> PrevTab, <leader>l -> NextTab
        assert_eq!(km.map(Mode::Normal, ch(' ')), None);
        assert_eq!(km.map(Mode::Normal, ch('h')), Some(Command::PrevTab));
        assert_eq!(km.map(Mode::Normal, ch(' ')), None);
        assert_eq!(km.map(Mode::Normal, ch('l')), Some(Command::NextTab));

        // <leader>1..9 -> SelectTabByIndex(1..=9)
        for n in 1..=9usize {
            let digit = char::from_digit(n as u32, 10).unwrap();
            assert_eq!(km.map(Mode::Normal, ch(' ')), None);
            assert_eq!(
                km.map(Mode::Normal, ch(digit)),
                Some(Command::SelectTabByIndex(n))
            );
        }

        // gt -> NextTab, gT -> PrevTab
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(km.map(Mode::Normal, ch('t')), Some(Command::NextTab));
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(km.map(Mode::Normal, ch('T')), Some(Command::PrevTab));

        // {count}gt -> SelectTabByIndex(count)
        assert_eq!(km.map(Mode::Normal, ch('2')), None);
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('t')),
            Some(Command::SelectTabByIndex(2))
        );

        assert_eq!(km.map(Mode::Normal, ch('1')), None);
        assert_eq!(km.map(Mode::Normal, ch('2')), None);
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('t')),
            Some(Command::SelectTabByIndex(12))
        );

        // Plain gt again after counted gt has no leftover count
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(km.map(Mode::Normal, ch('t')), Some(Command::NextTab));

        // Custom leader works too
        let mut custom = KeyMapper::new(',');
        assert_eq!(custom.map(Mode::Normal, ch(',')), None);
        assert_eq!(custom.map(Mode::Normal, ch('h')), Some(Command::PrevTab));
        assert_eq!(custom.map(Mode::Normal, ch(',')), None);
        assert_eq!(
            custom.map(Mode::Normal, ch('3')),
            Some(Command::SelectTabByIndex(3))
        );
    }

    #[test]
    fn maps_terminal_mode_escapes_and_passthrough_and_normal_terminal_bindings() {
        let mut km = KeyMapper::new(' ');
        let plain = |c| KeyEvent::plain(KeyCode::Char(c));
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), Modifiers::CTRL);

        // Ctrl+Space immediately exits Mode::Terminal
        assert_eq!(
            km.map(Mode::Terminal, ctrl(' ')),
            Some(Command::ExitTerminalMode)
        );
        assert_eq!(km.pending_keys(), None);

        // Ctrl+\ followed by Ctrl+n exits Mode::Terminal
        assert_eq!(km.map(Mode::Terminal, ctrl('\\')), None);
        assert_eq!(km.pending_keys(), Some("^\\"));
        assert_eq!(
            km.map(Mode::Terminal, ctrl('n')),
            Some(Command::ExitTerminalMode)
        );
        assert_eq!(km.pending_keys(), None);

        // Ctrl+\ followed by Ctrl+\ forwards Ctrl+\ and clears prefix
        assert_eq!(km.map(Mode::Terminal, ctrl('\\')), None);
        assert_eq!(
            km.map(Mode::Terminal, ctrl('\\')),
            Some(Command::SendTerminalKey(ctrl('\\')))
        );
        assert_eq!(km.pending_keys(), None);

        // Ctrl+\ followed by another key forwards that key and clears prefix
        assert_eq!(km.map(Mode::Terminal, ctrl('\\')), None);
        assert_eq!(
            km.map(Mode::Terminal, plain('a')),
            Some(Command::SendTerminalKey(plain('a')))
        );
        assert_eq!(km.pending_keys(), None);

        // Ctrl+h/j/k/l are NEVER stolen in Mode::Terminal
        for c in ['h', 'j', 'k', 'l'] {
            assert_eq!(
                km.map(Mode::Terminal, ctrl(c)),
                Some(Command::SendTerminalKey(ctrl(c)))
            );
        }

        // Plain keys, Esc, and Enter pass straight through in Mode::Terminal
        assert_eq!(
            km.map(Mode::Terminal, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::SendTerminalKey(KeyEvent::plain(KeyCode::Esc)))
        );
        assert_eq!(
            km.map(Mode::Terminal, KeyEvent::plain(KeyCode::Enter)),
            Some(Command::SendTerminalKey(KeyEvent::plain(KeyCode::Enter)))
        );

        // Mode::Normal prompt-zone navigation ]c / [c
        assert_eq!(km.map(Mode::Normal, plain(']')), None);
        assert_eq!(km.pending_keys(), Some("]"));
        assert_eq!(
            km.map(Mode::Normal, plain('c')),
            Some(Command::JumpPromptZone { next: true })
        );
        assert_eq!(km.map(Mode::Normal, plain('[')), None);
        assert_eq!(km.pending_keys(), Some("["));
        assert_eq!(
            km.map(Mode::Normal, plain('c')),
            Some(Command::JumpPromptZone { next: false })
        );

        // Mode::Normal terminal comment navigation ]m / [m
        assert_eq!(km.map(Mode::Normal, plain(']')), None);
        assert_eq!(km.pending_keys(), Some("]"));
        assert_eq!(
            km.map(Mode::Normal, plain('m')),
            Some(Command::TermCommentJump { forward: true })
        );
        assert_eq!(km.map(Mode::Normal, plain('[')), None);
        assert_eq!(km.pending_keys(), Some("["));
        assert_eq!(
            km.map(Mode::Normal, plain('m')),
            Some(Command::TermCommentJump { forward: false })
        );

        // Pending operator + '[' or ']' cancels cleanly instead of entering bracket mode
        assert_eq!(km.map(Mode::Normal, plain('d')), None);
        assert_eq!(km.map(Mode::Normal, plain('[')), None);
        assert_eq!(km.pending_keys(), None);
        assert_eq!(km.map(Mode::Normal, plain('d')), None);
        assert_eq!(km.map(Mode::Normal, plain(']')), None);
        assert_eq!(km.pending_keys(), None);

        // Mode::Normal <leader>t opens a terminal
        assert_eq!(km.map(Mode::Normal, plain(' ')), None);
        assert_eq!(
            km.map(Mode::Normal, plain('t')),
            Some(Command::OpenTerminal {
                command: None,
                as_agent: false,
                split: None,
            })
        );
    }

    #[test]
    fn maps_agents_sidebar_and_picker_tab_filter_keys() {
        let mut km = KeyMapper::new(' ');
        let plain = |c| KeyEvent::plain(KeyCode::Char(c));
        let ctrl = |c| {
            KeyEvent::new(
                KeyCode::Char(c),
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
            )
        };

        // <leader>a in Normal mode -> ToggleAgentsPanel
        assert_eq!(km.map(Mode::Normal, plain(' ')), None);
        assert_eq!(
            km.map(Mode::Normal, plain('a')),
            Some(Command::ToggleAgentsPanel)
        );

        // Mode::AgentsSidebar keys
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('j')),
            Some(Command::AgentsMoveDown)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, KeyEvent::plain(KeyCode::Down)),
            Some(Command::AgentsMoveDown)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('k')),
            Some(Command::AgentsMoveUp)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, KeyEvent::plain(KeyCode::Up)),
            Some(Command::AgentsMoveUp)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, KeyEvent::plain(KeyCode::Enter)),
            Some(Command::AgentsOpenSelected)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('n')),
            Some(Command::AgentsNewTerminal)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('a')),
            Some(Command::AgentsPromptNewAgent)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('r')),
            Some(Command::AgentsPromptRename)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('R')),
            Some(Command::AgentsRestartSelected)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('x')),
            Some(Command::AgentsPromptKill)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('d')),
            Some(Command::AgentsPromptKill)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('f')),
            Some(Command::AgentsCycleFilter)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, ctrl('l')),
            Some(Command::AgentsFocusEditor)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('q')),
            Some(Command::ToggleAgentsPanel)
        );
        assert_eq!(
            km.map(Mode::AgentsSidebar, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::ToggleAgentsPanel)
        );
        // <leader>a inside AgentsSidebar toggles closed
        assert_eq!(km.map(Mode::AgentsSidebar, plain(' ')), None);
        assert_eq!(
            km.map(Mode::AgentsSidebar, plain('a')),
            Some(Command::ToggleAgentsPanel)
        );

        // Mode::Picker Tab -> PickerCycleFilter
        assert_eq!(
            km.map(Mode::Picker, KeyEvent::plain(KeyCode::Tab)),
            Some(Command::PickerCycleFilter)
        );
    }

    #[test]
    fn maps_page_up_and_page_down_in_normal_visual_and_terminal_modes() {
        let mut km = KeyMapper::default();
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::PageUp)),
            Some(Command::Motion {
                motion: Motion::PageUp,
                count: None,
            })
        );
        assert_eq!(
            km.map(Mode::Normal, KeyEvent::plain(KeyCode::PageDown)),
            Some(Command::Motion {
                motion: Motion::PageDown,
                count: None,
            })
        );
        assert_eq!(
            km.map(Mode::Visual, KeyEvent::plain(KeyCode::PageUp)),
            Some(Command::Motion {
                motion: Motion::PageUp,
                count: None,
            })
        );
        let shift_pgup = KeyEvent::new(KeyCode::PageUp, Modifiers::SHIFT);
        assert_eq!(
            km.map(Mode::Terminal, shift_pgup),
            Some(Command::SendTerminalKey(shift_pgup))
        );
        let plain_pgdn = KeyEvent::plain(KeyCode::PageDown);
        assert_eq!(
            km.map(Mode::Terminal, plain_pgdn),
            Some(Command::SendTerminalKey(plain_pgdn))
        );
    }

    #[test]
    fn maps_leader_fg_and_global_search_modal_keys() {
        let mut km = KeyMapper::default();
        let plain = |c| KeyEvent::plain(KeyCode::Char(c));
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), Modifiers::CTRL);
        let alt = |c| KeyEvent::new(KeyCode::Char(c), Modifiers::ALT);

        // <leader>fg opens GlobalSearch
        assert_eq!(km.map(Mode::Normal, plain(' ')), None);
        assert_eq!(km.map(Mode::Normal, plain('f')), None);
        assert_eq!(
            km.map(Mode::Normal, plain('g')),
            Some(Command::OpenGlobalSearch {
                initial_query: None,
            })
        );

        // Modal 2-step Esc (typing -> nav mode) & select
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Esc)),
            Some(Command::GlobalSearchSetNavMode(true))
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('c')),
            Some(Command::CloseGlobalSearch)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Enter)),
            Some(Command::GlobalSearchSelect { split: None })
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('v')),
            Some(Command::GlobalSearchSelect {
                split: Some(crate::layout_tree::SplitAxis::Vertical),
            })
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('s')),
            Some(Command::GlobalSearchSelect {
                split: Some(crate::layout_tree::SplitAxis::Horizontal),
            })
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('x')),
            Some(Command::GlobalSearchSelect {
                split: Some(crate::layout_tree::SplitAxis::Horizontal),
            })
        );

        // List navigation & paging
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Up)),
            Some(Command::GlobalSearchMoveUp)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('p')),
            Some(Command::GlobalSearchMoveUp)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Down)),
            Some(Command::GlobalSearchMoveDown)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('n')),
            Some(Command::GlobalSearchMoveDown)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::PageUp)),
            Some(Command::GlobalSearchPageUp)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('u')),
            Some(Command::GlobalSearchPageUp)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::PageDown)),
            Some(Command::GlobalSearchPageDown)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('d')),
            Some(Command::GlobalSearchPageDown)
        );

        // Filter & mode toggles
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Tab)),
            Some(Command::GlobalSearchCycleFilter { reverse: false })
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::BackTab)),
            Some(Command::GlobalSearchCycleFilter { reverse: true })
        );
        assert_eq!(
            km.map(
                Mode::GlobalSearch,
                KeyEvent::new(KeyCode::Tab, Modifiers::SHIFT)
            ),
            Some(Command::GlobalSearchCycleFilter { reverse: true })
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, alt('c')),
            Some(Command::GlobalSearchCycleCase)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('t')),
            Some(Command::GlobalSearchCycleCase)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, alt('r')),
            Some(Command::GlobalSearchToggleRegex)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('r')),
            Some(Command::GlobalSearchToggleRegex)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, alt('h')),
            Some(Command::GlobalSearchToggleHidden)
        );

        // Prompt cursor editing & history
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Left)),
            Some(Command::GlobalSearchCursorLeft)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Right)),
            Some(Command::GlobalSearchCursorRight)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Home)),
            Some(Command::GlobalSearchCursorHome)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::End)),
            Some(Command::GlobalSearchCursorEnd)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Backspace)),
            Some(Command::GlobalSearchBackspace)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, KeyEvent::plain(KeyCode::Delete)),
            Some(Command::GlobalSearchDelete)
        );
        assert_eq!(
            km.map(
                Mode::GlobalSearch,
                KeyEvent::new(KeyCode::Up, Modifiers::ALT)
            ),
            Some(Command::GlobalSearchHistoryPrev)
        );
        assert_eq!(
            km.map(
                Mode::GlobalSearch,
                KeyEvent::new(KeyCode::Down, Modifiers::ALT)
            ),
            Some(Command::GlobalSearchHistoryNext)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, plain('z')),
            Some(Command::GlobalSearchPushChar('z'))
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('j')),
            Some(Command::GlobalSearchMoveDown)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('k')),
            Some(Command::GlobalSearchMoveUp)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('i')),
            Some(Command::GlobalSearchCycleCase)
        );
        assert_eq!(
            km.map(Mode::GlobalSearch, ctrl('h')),
            Some(Command::GlobalSearchToggleHidden)
        );
    }

    #[test]
    fn global_search_nav_mode_key_mappings() {
        let mut km = KeyMapper::default();
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), Modifiers::CTRL);
        let plain = |c| KeyEvent::plain(KeyCode::Char(c));

        // Navigation
        assert_eq!(
            km.map_global_search_nav(plain('j')),
            Some(Command::GlobalSearchMoveDown)
        );
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::Down)),
            Some(Command::GlobalSearchMoveDown)
        );
        assert_eq!(
            km.map_global_search_nav(plain('k')),
            Some(Command::GlobalSearchMoveUp)
        );
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::Up)),
            Some(Command::GlobalSearchMoveUp)
        );
        assert_eq!(
            km.map_global_search_nav(ctrl('d')),
            Some(Command::GlobalSearchPageDown)
        );
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::PageDown)),
            Some(Command::GlobalSearchPageDown)
        );
        assert_eq!(
            km.map_global_search_nav(ctrl('u')),
            Some(Command::GlobalSearchPageUp)
        );
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::PageUp)),
            Some(Command::GlobalSearchPageUp)
        );
        assert_eq!(
            km.map_global_search_nav(plain('g')),
            Some(Command::GlobalSearchMoveTop)
        );
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::Home)),
            Some(Command::GlobalSearchMoveTop)
        );
        assert_eq!(
            km.map_global_search_nav(plain('G')),
            Some(Command::GlobalSearchMoveBottom)
        );
        assert_eq!(
            km.map_global_search_nav(KeyEvent::new(KeyCode::Char('G'), Modifiers::SHIFT)),
            Some(Command::GlobalSearchMoveBottom)
        );
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::End)),
            Some(Command::GlobalSearchMoveBottom)
        );

        // Open / splits
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::Enter)),
            Some(Command::GlobalSearchSelect { split: None })
        );
        assert_eq!(
            km.map_global_search_nav(plain('v')),
            Some(Command::GlobalSearchSelect {
                split: Some(crate::layout_tree::SplitAxis::Vertical),
            })
        );
        assert_eq!(
            km.map_global_search_nav(plain('s')),
            Some(Command::GlobalSearchSelect {
                split: Some(crate::layout_tree::SplitAxis::Horizontal),
            })
        );

        // Filters & toggles
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::Tab)),
            Some(Command::GlobalSearchCycleFilter { reverse: false })
        );
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::BackTab)),
            Some(Command::GlobalSearchCycleFilter { reverse: true })
        );
        assert_eq!(
            km.map_global_search_nav(plain('c')),
            Some(Command::GlobalSearchCycleCase)
        );
        assert_eq!(
            km.map_global_search_nav(plain('r')),
            Some(Command::GlobalSearchToggleRegex)
        );
        assert_eq!(
            km.map_global_search_nav(plain('h')),
            Some(Command::GlobalSearchToggleHidden)
        );

        // Return to typing mode
        assert_eq!(
            km.map_global_search_nav(plain('i')),
            Some(Command::GlobalSearchSetNavMode(false))
        );
        assert_eq!(
            km.map_global_search_nav(plain('a')),
            Some(Command::GlobalSearchSetNavMode(false))
        );
        assert_eq!(
            km.map_global_search_nav(plain('/')),
            Some(Command::GlobalSearchSetNavMode(false))
        );

        // Close modal
        assert_eq!(
            km.map_global_search_nav(KeyEvent::plain(KeyCode::Esc)),
            Some(Command::CloseGlobalSearch)
        );
        assert_eq!(
            km.map_global_search_nav(plain('q')),
            Some(Command::CloseGlobalSearch)
        );
        assert_eq!(
            km.map_global_search_nav(ctrl('c')),
            Some(Command::CloseGlobalSearch)
        );
    }
}

#[cfg(test)]
mod lsp_key_tests {
    use super::*;

    #[test]
    fn maps_lsp_normal_and_picker_bindings() {
        let mut km = KeyMapper::default();
        let ch = |c| KeyEvent::plain(KeyCode::Char(c));
        let key = |k| KeyEvent::plain(k);
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), Modifiers::CTRL);

        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('d')),
            Some(Command::LspGotoDefinition)
        );
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('D')),
            Some(Command::LspGotoDeclaration)
        );
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('i')),
            Some(Command::LspGotoImplementation)
        );
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('y')),
            Some(Command::LspGotoTypeDefinition)
        );
        assert_eq!(km.map(Mode::Normal, ch('g')), None);
        assert_eq!(km.map(Mode::Normal, ch('r')), Some(Command::LspReferences));
        assert_eq!(km.map(Mode::Normal, ch('K')), Some(Command::LspHover));
        assert_eq!(km.map(Mode::Normal, ch('[')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('d')),
            Some(Command::LspPrevDiagnostic)
        );
        assert_eq!(km.map(Mode::Normal, ch(']')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('d')),
            Some(Command::LspNextDiagnostic)
        );
        assert_eq!(km.map(Mode::Normal, ch(' ')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('d')),
            Some(Command::OpenDiagnostics)
        );

        assert_eq!(
            km.map(Mode::LspPicker, ch('j')),
            Some(Command::LspPickerMoveDown)
        );
        assert_eq!(
            km.map(Mode::LspPicker, key(KeyCode::Down)),
            Some(Command::LspPickerMoveDown)
        );
        assert_eq!(
            km.map(Mode::LspPicker, ctrl('n')),
            Some(Command::LspPickerMoveDown)
        );
        assert_eq!(
            km.map(Mode::LspPicker, ch('k')),
            Some(Command::LspPickerMoveUp)
        );
        assert_eq!(
            km.map(Mode::LspPicker, key(KeyCode::Up)),
            Some(Command::LspPickerMoveUp)
        );
        assert_eq!(
            km.map(Mode::LspPicker, ctrl('p')),
            Some(Command::LspPickerMoveUp)
        );
        assert_eq!(
            km.map(Mode::LspPicker, key(KeyCode::Tab)),
            Some(Command::LspPickerToggleScope)
        );
        assert_eq!(
            km.map(Mode::LspPicker, key(KeyCode::Enter)),
            Some(Command::LspPickerConfirm)
        );
        assert_eq!(
            km.map(Mode::LspPicker, key(KeyCode::Esc)),
            Some(Command::LspPickerClose)
        );
        assert_eq!(
            km.map(Mode::LspPicker, ch('q')),
            Some(Command::LspPickerClose)
        );
    }

    #[test]
    fn key_mapper_leader_fw_and_bracket_w() {
        let mut km = KeyMapper::new(' ');
        let ch = |c: char| KeyEvent::new(KeyCode::Char(c), Modifiers::NONE);

        assert_eq!(km.map(Mode::Normal, ch(' ')), None);
        assert_eq!(km.map(Mode::Normal, ch('f')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('w')),
            Some(Command::OpenPicker(crate::picker::PickerKind::Workspaces))
        );

        assert_eq!(km.map(Mode::Normal, ch(']')), None);
        assert_eq!(km.map(Mode::Normal, ch('w')), Some(Command::NextWorkspace));

        assert_eq!(km.map(Mode::Normal, ch('[')), None);
        assert_eq!(km.map(Mode::Normal, ch('w')), Some(Command::PrevWorkspace));
    }

    #[test]
    fn workspaces_sidebar_ignores_modified_digits_and_saturates_count() {
        let mut km = KeyMapper::new(' ');
        let ctrl2 = KeyEvent::new(KeyCode::Char('2'), Modifiers::CTRL);
        let alt3 = KeyEvent::new(KeyCode::Char('3'), Modifiers::ALT);
        let j = KeyEvent::new(KeyCode::Char('j'), Modifiers::NONE);

        assert_eq!(km.map(Mode::WorkspacesSidebar, ctrl2), None);
        assert_eq!(
            km.map(Mode::WorkspacesSidebar, j),
            Some(Command::WorkspacesSidebarMove {
                down: true,
                count: 1
            })
        );

        assert_eq!(km.map(Mode::WorkspacesSidebar, alt3), None);
        assert_eq!(
            km.map(Mode::WorkspacesSidebar, j),
            Some(Command::WorkspacesSidebarMove {
                down: true,
                count: 1
            })
        );

        // Plain digits still accumulate a count and saturate without overflowing.
        for _ in 0..25 {
            assert_eq!(
                km.map(
                    Mode::WorkspacesSidebar,
                    KeyEvent::new(KeyCode::Char('9'), Modifiers::NONE)
                ),
                None
            );
        }
        assert_eq!(
            km.map(Mode::WorkspacesSidebar, j),
            Some(Command::WorkspacesSidebarMove {
                down: true,
                count: usize::MAX
            })
        );
    }

    #[test]
    fn maps_task_tab_window_zoom_resize_bracket_and_alternate_buffer_keys() {
        let mut km = KeyMapper::new(' ');
        let ch = |c: char| KeyEvent::new(KeyCode::Char(c), Modifiers::NONE);
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), Modifiers::CTRL);

        // Leader bindings
        assert_eq!(km.map(Mode::Normal, ch(' ')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('c')),
            Some(Command::TabNew { path: None })
        );
        assert_eq!(km.map(Mode::Normal, ch(' ')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('T')),
            Some(Command::TabTerm {
                command: None,
                as_agent: false
            })
        );
        assert_eq!(km.map(Mode::Normal, ch(' ')), None);
        assert_eq!(km.map(Mode::Normal, ch('z')), Some(Command::ToggleZoomPane));
        assert_eq!(km.map(Mode::Normal, ch(' ')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('b')),
            Some(Command::OpenPicker(crate::picker::PickerKind::Buffers))
        );

        // Bracket bindings
        assert_eq!(km.map(Mode::Normal, ch(']')), None);
        assert_eq!(km.map(Mode::Normal, ch('t')), Some(Command::NextTab));
        assert_eq!(km.map(Mode::Normal, ch('[')), None);
        assert_eq!(km.map(Mode::Normal, ch('t')), Some(Command::PrevTab));
        assert_eq!(km.map(Mode::Normal, ch(']')), None);
        assert_eq!(km.map(Mode::Normal, ch('b')), Some(Command::NextBuffer));
        assert_eq!(km.map(Mode::Normal, ch('[')), None);
        assert_eq!(km.map(Mode::Normal, ch('b')), Some(Command::PrevBuffer));

        // Window zoom / break / equalize / resize
        assert_eq!(km.map(Mode::Normal, ctrl('w')), None);
        assert_eq!(km.map(Mode::Normal, ch('z')), Some(Command::ToggleZoomPane));
        assert_eq!(km.map(Mode::Normal, ctrl('w')), None);
        assert_eq!(km.map(Mode::Normal, ch('T')), Some(Command::BreakPaneToTab));
        assert_eq!(km.map(Mode::Normal, ctrl('w')), None);
        assert_eq!(km.map(Mode::Normal, ch('=')), Some(Command::EqualizePanes));

        assert_eq!(km.map(Mode::Normal, ctrl('w')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('>')),
            Some(Command::ResizePane {
                axis: crate::layout_tree::SplitAxis::Vertical,
                grow: true,
                steps: 1,
            })
        );
        assert_eq!(km.map(Mode::Normal, ch('3')), None);
        assert_eq!(km.map(Mode::Normal, ctrl('w')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('>')),
            Some(Command::ResizePane {
                axis: crate::layout_tree::SplitAxis::Vertical,
                grow: true,
                steps: 3,
            })
        );
        assert_eq!(km.map(Mode::Normal, ctrl('w')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('<')),
            Some(Command::ResizePane {
                axis: crate::layout_tree::SplitAxis::Vertical,
                grow: false,
                steps: 1,
            })
        );
        assert_eq!(km.map(Mode::Normal, ctrl('w')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('+')),
            Some(Command::ResizePane {
                axis: crate::layout_tree::SplitAxis::Horizontal,
                grow: true,
                steps: 1,
            })
        );
        assert_eq!(km.map(Mode::Normal, ctrl('w')), None);
        assert_eq!(
            km.map(Mode::Normal, ch('-')),
            Some(Command::ResizePane {
                axis: crate::layout_tree::SplitAxis::Horizontal,
                grow: false,
                steps: 1,
            })
        );

        // Alternate buffer Ctrl+6 / Ctrl+^ / Ctrl+\x1e
        assert_eq!(
            km.map(Mode::Normal, ctrl('6')),
            Some(Command::AlternateBuffer)
        );
        assert_eq!(
            km.map(Mode::Normal, ctrl('^')),
            Some(Command::AlternateBuffer)
        );
        assert_eq!(
            km.map(Mode::Normal, ctrl('\x1e')),
            Some(Command::AlternateBuffer)
        );
    }
}
