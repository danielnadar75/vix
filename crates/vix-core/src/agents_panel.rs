//! Unified `Agents & Terminals` left-dock sidebar state (`<leader>a`).
//!
//! Keeps AI agent sessions pinned at the top sorted by attention urgency
//! (`Blocked` -> `Error` -> `Working` -> `Done` -> `Idle`) with plain
//! terminal sessions listed underneath.

use crate::layout_tree::DocId;
use crate::osc::{AgentState, AttentionKind};
use crate::prompt::PromptState;
use crate::terminal_buf::BufferKind;
use serde::{Deserialize, Serialize};

/// Filter mode for the unified `Agents & Terminals` sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SessionFilter {
    #[default]
    All,
    Agents,
    Terminals,
}

impl SessionFilter {
    /// Cycle `All -> Agents -> Terminals -> All`.
    pub fn cycle(self) -> Self {
        match self {
            Self::All => Self::Agents,
            Self::Agents => Self::Terminals,
            Self::Terminals => Self::All,
        }
    }

    /// Human-readable label for sidebar headers and status hints.
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Agents => "Agents",
            Self::Terminals => "Terminals",
        }
    }

    /// Returns `true` if a session of `kind` should appear under this filter.
    pub fn matches(self, kind: BufferKind) -> bool {
        match self {
            Self::All => matches!(kind, BufferKind::Agent | BufferKind::Terminal),
            Self::Agents => kind == BufferKind::Agent,
            Self::Terminals => kind == BufferKind::Terminal,
        }
    }
}

/// Snapshot of a single agent or terminal session displayed in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEntry {
    pub doc_id: DocId,
    pub kind: BufferKind,
    pub title: String,
    pub status: AgentState,
    pub attention_kind: Option<AttentionKind>,
    pub status_msg: Option<String>,
    pub progress: Option<u8>,
    pub needs_attention: bool,
    pub exited: Option<i32>,
    pub resumable: bool,
    pub is_active: bool,
}

/// Interactive prompt modes available inside the `Agents & Terminals` sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentsPanelPromptKind {
    NewAgent,
    Rename { doc_id: DocId },
    ConfirmKill { doc_id: DocId, title: String },
}

/// Active prompt state inside the `Agents & Terminals` sidebar.
#[derive(Debug, Clone)]
pub struct AgentsPanelPrompt {
    pub kind: AgentsPanelPromptKind,
    pub prompt: PromptState,
}

/// State of the unified `Agents & Terminals` left-dock sidebar.
#[derive(Debug, Clone)]
pub struct AgentsPanelState {
    pub filter: SessionFilter,
    pub entries: Vec<SessionEntry>,
    pub selected: usize,
    pub scroll: usize,
    pub viewport_height: usize,
    pub prompt: Option<AgentsPanelPrompt>,
}

impl Default for AgentsPanelState {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentsPanelState {
    pub fn new() -> Self {
        Self {
            filter: SessionFilter::All,
            entries: Vec::new(),
            selected: 0,
            scroll: 0,
            viewport_height: 10,
            prompt: None,
        }
    }

    /// Rebuild `entries` from all live/exited session summaries, applying
    /// `self.filter` and blocked-first urgency sorting:
    ///
    /// - Agents section FIRST: `(status.sort_rank(), !needs_attention, doc_id.0)`
    /// - Terminals section SECOND: `(!needs_attention, doc_id.0)`
    pub fn rebuild(&mut self, summaries: &[SessionEntry]) {
        let previous_doc_id = self.selected_entry().map(|e| e.doc_id);

        let mut agents: Vec<SessionEntry> = Vec::new();
        let mut terminals: Vec<SessionEntry> = Vec::new();

        for entry in summaries {
            if !self.filter.matches(entry.kind) {
                continue;
            }
            match entry.kind {
                BufferKind::Agent => agents.push(entry.clone()),
                BufferKind::Terminal => terminals.push(entry.clone()),
                BufferKind::File => {}
            }
        }

        agents.sort_by_key(|a| (a.status.sort_rank(), !a.needs_attention, a.doc_id.0));
        terminals.sort_by_key(|t| (!t.needs_attention, t.doc_id.0));

        self.entries.clear();
        self.entries.reserve(agents.len() + terminals.len());
        self.entries.extend(agents);
        self.entries.extend(terminals);

        if self.entries.is_empty() {
            self.selected = 0;
        } else if let Some(prev_id) = previous_doc_id {
            if let Some(pos) = self.entries.iter().position(|e| e.doc_id == prev_id) {
                self.selected = pos;
            } else {
                self.selected = self.selected.min(self.entries.len() - 1);
            }
        } else {
            self.selected = self.selected.min(self.entries.len() - 1);
        }

        self.ensure_selected_visible();
    }

    pub fn set_viewport_height(&mut self, height: usize) {
        self.viewport_height = height;
        self.ensure_selected_visible();
    }

    pub fn ensure_selected_visible(&mut self) {
        if self.entries.is_empty() {
            self.scroll = 0;
            return;
        }
        if self.viewport_height == 0 {
            return;
        }
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + self.viewport_height {
            self.scroll = self
                .selected
                .saturating_sub(self.viewport_height.saturating_sub(1));
        }
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
        self.ensure_selected_visible();
    }

    pub fn move_down(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        self.selected = (self.selected + 1).min(self.entries.len() - 1);
        self.ensure_selected_visible();
    }

    pub fn selected_entry(&self) -> Option<&SessionEntry> {
        self.entries.get(self.selected)
    }

    pub fn cycle_filter(&mut self) {
        self.filter = self.filter.cycle();
    }

    pub fn start_new_agent(&mut self) {
        self.prompt = Some(AgentsPanelPrompt {
            kind: AgentsPanelPromptKind::NewAgent,
            prompt: PromptState::new(),
        });
    }

    pub fn start_rename(&mut self) {
        if let Some(entry) = self.selected_entry() {
            let mut prompt = PromptState::new();
            prompt.open(&entry.title);
            self.prompt = Some(AgentsPanelPrompt {
                kind: AgentsPanelPromptKind::Rename {
                    doc_id: entry.doc_id,
                },
                prompt,
            });
        }
    }

    pub fn start_confirm_kill(&mut self) {
        if let Some(entry) = self.selected_entry() {
            self.prompt = Some(AgentsPanelPrompt {
                kind: AgentsPanelPromptKind::ConfirmKill {
                    doc_id: entry.doc_id,
                    title: entry.title.clone(),
                },
                prompt: PromptState::new(),
            });
        }
    }

    pub fn cancel_prompt(&mut self) {
        self.prompt = None;
    }

    pub fn agent_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.kind == BufferKind::Agent)
            .count()
    }

    pub fn terminal_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.kind == BufferKind::Terminal)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_entry(
        id: usize,
        kind: BufferKind,
        status: AgentState,
        needs_attention: bool,
    ) -> SessionEntry {
        SessionEntry {
            doc_id: DocId(id),
            kind,
            title: format!("session-{id}"),
            status,
            attention_kind: None,
            status_msg: None,
            progress: None,
            needs_attention,
            exited: None,
            resumable: false,
            is_active: false,
        }
    }

    #[test]
    fn session_filter_cycles_and_labels() {
        assert_eq!(SessionFilter::All.label(), "All");
        assert_eq!(SessionFilter::All.cycle(), SessionFilter::Agents);
        assert_eq!(SessionFilter::Agents.label(), "Agents");
        assert_eq!(SessionFilter::Agents.cycle(), SessionFilter::Terminals);
        assert_eq!(SessionFilter::Terminals.label(), "Terminals");
        assert_eq!(SessionFilter::Terminals.cycle(), SessionFilter::All);
    }

    #[test]
    fn blocked_first_sorting_and_agents_before_terminals() {
        let summaries = vec![
            mk_entry(1, BufferKind::Terminal, AgentState::Idle, false),
            mk_entry(2, BufferKind::Agent, AgentState::Idle, false),
            mk_entry(3, BufferKind::Agent, AgentState::Done, false),
            mk_entry(4, BufferKind::Agent, AgentState::Working, false),
            mk_entry(5, BufferKind::Agent, AgentState::Working, true),
            mk_entry(6, BufferKind::Agent, AgentState::Error, false),
            mk_entry(7, BufferKind::Agent, AgentState::Blocked, false),
            mk_entry(8, BufferKind::Agent, AgentState::Blocked, true),
            mk_entry(9, BufferKind::Terminal, AgentState::Idle, true),
            mk_entry(10, BufferKind::File, AgentState::Idle, false),
        ];

        let mut panel = AgentsPanelState::new();
        panel.rebuild(&summaries);

        let ids: Vec<usize> = panel.entries.iter().map(|e| e.doc_id.0).collect();
        // Agents first:
        //   Blocked + attention (8), Blocked (7), Error (6),
        //   Working + attention (5), Working (4), Done (3), Idle (2)
        // Terminals second:
        //   Terminal + attention (9), Terminal (1)
        // File (10) excluded.
        assert_eq!(ids, vec![8, 7, 6, 5, 4, 3, 2, 9, 1]);
        assert_eq!(panel.agent_count(), 7);
        assert_eq!(panel.terminal_count(), 2);
    }

    #[test]
    fn filter_cycling_filters_rebuild() {
        let summaries = vec![
            mk_entry(2, BufferKind::Agent, AgentState::Working, false),
            mk_entry(3, BufferKind::Terminal, AgentState::Idle, false),
            mk_entry(4, BufferKind::Agent, AgentState::Blocked, true),
        ];

        let mut panel = AgentsPanelState::new();
        panel.rebuild(&summaries);
        assert_eq!(panel.entries.len(), 3);

        panel.cycle_filter();
        assert_eq!(panel.filter, SessionFilter::Agents);
        panel.rebuild(&summaries);
        assert_eq!(
            panel.entries.iter().map(|e| e.doc_id.0).collect::<Vec<_>>(),
            vec![4, 2]
        );

        panel.cycle_filter();
        assert_eq!(panel.filter, SessionFilter::Terminals);
        panel.rebuild(&summaries);
        assert_eq!(
            panel.entries.iter().map(|e| e.doc_id.0).collect::<Vec<_>>(),
            vec![3]
        );

        panel.cycle_filter();
        assert_eq!(panel.filter, SessionFilter::All);
        panel.rebuild(&summaries);
        assert_eq!(panel.entries.len(), 3);
    }

    #[test]
    fn selection_preserved_across_resort_and_scrolls() {
        let mut summaries = vec![
            mk_entry(1, BufferKind::Agent, AgentState::Idle, false),
            mk_entry(2, BufferKind::Agent, AgentState::Idle, false),
            mk_entry(3, BufferKind::Terminal, AgentState::Idle, false),
            mk_entry(4, BufferKind::Terminal, AgentState::Idle, false),
        ];

        let mut panel = AgentsPanelState::new();
        panel.set_viewport_height(2);
        panel.rebuild(&summaries);

        panel.move_down();
        panel.move_down();
        assert_eq!(panel.selected, 2);
        assert_eq!(panel.selected_entry().unwrap().doc_id, DocId(3));
        assert_eq!(panel.scroll, 1);

        // Agent 2 flips to Blocked and moves above Agent 1; selection stays on DocId(3).
        summaries[1].status = AgentState::Blocked;
        summaries[1].needs_attention = true;
        panel.rebuild(&summaries);
        assert_eq!(panel.entries[0].doc_id, DocId(2));
        assert_eq!(panel.selected_entry().unwrap().doc_id, DocId(3));

        panel.move_up();
        panel.move_up();
        assert_eq!(panel.selected, 0);
        assert_eq!(panel.scroll, 0);
    }

    #[test]
    fn prompt_helpers_populate_state() {
        let summaries = vec![mk_entry(5, BufferKind::Agent, AgentState::Working, false)];
        let mut panel = AgentsPanelState::new();
        panel.rebuild(&summaries);

        panel.start_new_agent();
        assert_eq!(
            panel.prompt.as_ref().unwrap().kind,
            AgentsPanelPromptKind::NewAgent
        );
        panel.cancel_prompt();
        assert!(panel.prompt.is_none());

        panel.start_rename();
        let rename = panel.prompt.as_ref().unwrap();
        assert_eq!(
            rename.kind,
            AgentsPanelPromptKind::Rename { doc_id: DocId(5) }
        );
        assert_eq!(rename.prompt.input(), "session-5");

        panel.start_confirm_kill();
        assert_eq!(
            panel.prompt.as_ref().unwrap().kind,
            AgentsPanelPromptKind::ConfirmKill {
                doc_id: DocId(5),
                title: "session-5".to_string(),
            }
        );
    }
}
