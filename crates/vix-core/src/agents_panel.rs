//! Unified `Agents & Terminals` left-dock sidebar state (`<leader>a`).
//!
//! Keeps AI agent sessions pinned at the top sorted by attention urgency
//! (`Blocked` -> `Error` -> `Working` -> `Done` -> `Idle`) with plain
//! terminal sessions listed underneath.

use crate::layout_tree::DocId;
use crate::osc::{AgentState, AttentionKind};
use crate::prompt::{PromptState, SidebarFilterState};
use crate::terminal_buf::BufferKind;
use crate::workspace_hub::WorkspaceId;
use serde::{Deserialize, Serialize};

/// Scope for the unified Global Agent Inbox (`<leader>a`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InboxScope {
    #[default]
    AllWorkspaces,
    CurrentWorkspace,
}

impl InboxScope {
    /// Toggle `AllWorkspaces <-> CurrentWorkspace`.
    pub fn toggle(self) -> Self {
        match self {
            Self::AllWorkspaces => Self::CurrentWorkspace,
            Self::CurrentWorkspace => Self::AllWorkspaces,
        }
    }

    /// Human-readable label for sidebar headers and status hints.
    pub fn label(self) -> &'static str {
        match self {
            Self::AllWorkspaces => "All WS",
            Self::CurrentWorkspace => "This WS",
        }
    }
}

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
    pub workspace_id: WorkspaceId,
    pub workspace_name: String,
    pub is_current_workspace: bool,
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
    Rename {
        workspace_id: WorkspaceId,
        doc_id: DocId,
    },
    ConfirmKill {
        workspace_id: WorkspaceId,
        doc_id: DocId,
        title: String,
    },
}

/// Shared section rank matching the 3 headers rendered in the Inbox sidebar:
/// - `0`: waiting for input (`Blocked`, `Error`, or `needs_attention`)
/// - `1`: active (`Working`)
/// - `2`: idle (`Done`, `Idle`)
pub fn inbox_section_rank(status: AgentState, needs_attention: bool) -> u8 {
    if needs_attention || matches!(status, AgentState::Blocked | AgentState::Error) {
        0
    } else if matches!(status, AgentState::Working) {
        1
    } else {
        2
    }
}

pub(crate) fn urgency_sort_key(e: &SessionEntry) -> (u8, u8, bool, bool, &str, usize) {
    (
        inbox_section_rank(e.status, e.needs_attention),
        e.status.sort_rank(),
        !e.needs_attention,
        !e.is_current_workspace,
        e.workspace_name.as_str(),
        e.doc_id.0,
    )
}

/// Active prompt state inside the `Agents & Terminals` sidebar.
#[derive(Debug, Clone)]
pub struct AgentsPanelPrompt {
    pub kind: AgentsPanelPromptKind,
    pub prompt: PromptState,
}

/// State of the `Agents & Terminals` left-dock sidebar.
#[derive(Debug, Clone)]
pub struct AgentsPanelState {
    pub filter: SessionFilter,
    pub filter_query: SidebarFilterState,
    pub scope: InboxScope,
    pub entries: Vec<SessionEntry>,
    pub selected: usize,
    pub scroll: usize,
    pub viewport_height: usize,
    pub prompt: Option<AgentsPanelPrompt>,
    all_summaries: Vec<SessionEntry>,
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
            filter_query: SidebarFilterState::new(),
            scope: InboxScope::AllWorkspaces,
            entries: Vec::new(),
            selected: 0,
            scroll: 0,
            viewport_height: 10,
            prompt: None,
            all_summaries: Vec::new(),
        }
    }

    /// Rebuild `entries` from all live/exited session summaries, applying
    /// `self.scope`, `self.filter`, `self.filter_query`, and blocked-first urgency sorting:
    ///
    /// - Agents section FIRST:
    ///   `(status.sort_rank(), !needs_attention, !is_current_workspace, workspace_name, doc_id.0)`
    /// - Terminals section SECOND:
    ///   `(!needs_attention, !is_current_workspace, workspace_name, doc_id.0)`
    pub fn rebuild(&mut self, summaries: &[SessionEntry]) {
        self.all_summaries = summaries.to_vec();
        self.apply_filter();
    }

    fn matches_query(&self, entry: &SessionEntry) -> bool {
        if !self.filter_query.has_query() {
            return true;
        }
        self.filter_query.matches(&entry.title)
            || self.filter_query.matches(&entry.workspace_name)
            || self.filter_query.matches(entry.status.label())
            || entry
                .status_msg
                .as_deref()
                .is_some_and(|msg| self.filter_query.matches(msg))
    }

    pub fn apply_filter(&mut self) {
        let previous_key = self
            .selected_entry()
            .map(|e| (e.workspace_id.clone(), e.doc_id));

        let mut agents: Vec<SessionEntry> = Vec::new();
        let mut terminals: Vec<SessionEntry> = Vec::new();

        for entry in &self.all_summaries {
            if self.scope == InboxScope::CurrentWorkspace && !entry.is_current_workspace {
                continue;
            }
            if !self.filter.matches(entry.kind) {
                continue;
            }
            if !self.matches_query(entry) {
                continue;
            }
            match entry.kind {
                BufferKind::Agent => agents.push(entry.clone()),
                BufferKind::Terminal => terminals.push(entry.clone()),
                BufferKind::File => {}
            }
        }

        agents.sort_by(|a, b| urgency_sort_key(a).cmp(&urgency_sort_key(b)));
        terminals.sort_by(|a, b| {
            (
                !a.needs_attention,
                !a.is_current_workspace,
                a.workspace_name.as_str(),
                a.doc_id.0,
            )
                .cmp(&(
                    !b.needs_attention,
                    !b.is_current_workspace,
                    b.workspace_name.as_str(),
                    b.doc_id.0,
                ))
        });

        self.entries.clear();
        self.entries.reserve(agents.len() + terminals.len());
        self.entries.extend(agents);
        self.entries.extend(terminals);

        if self.entries.is_empty() {
            self.selected = 0;
        } else if let Some((prev_ws, prev_id)) = previous_key {
            if let Some(pos) = self
                .entries
                .iter()
                .position(|e| e.workspace_id == prev_ws && e.doc_id == prev_id)
            {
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

    pub fn toggle_scope(&mut self) {
        self.scope = self.scope.toggle();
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
                    workspace_id: entry.workspace_id.clone(),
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
                    workspace_id: entry.workspace_id.clone(),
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
            workspace_id: WorkspaceId("ws_default1".to_string()),
            workspace_name: "default".to_string(),
            is_current_workspace: true,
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
            AgentsPanelPromptKind::Rename {
                workspace_id: WorkspaceId("ws_default1".to_string()),
                doc_id: DocId(5),
            }
        );
        assert_eq!(rename.prompt.input(), "session-5");

        panel.start_confirm_kill();
        assert_eq!(
            panel.prompt.as_ref().unwrap().kind,
            AgentsPanelPromptKind::ConfirmKill {
                workspace_id: WorkspaceId("ws_default1".to_string()),
                doc_id: DocId(5),
                title: "session-5".to_string(),
            }
        );
    }

    #[test]
    fn global_inbox_sorting_and_scope_toggle_preserves_workspace_doc_selection() {
        let ws_a = WorkspaceId("ws_aaaaaaaa".to_string());
        let ws_b = WorkspaceId("ws_bbbbbbbb".to_string());

        let mk = |ws: &WorkspaceId,
                  name: &str,
                  is_current: bool,
                  id: usize,
                  kind: BufferKind,
                  status: AgentState,
                  needs_attention: bool| SessionEntry {
            workspace_id: ws.clone(),
            workspace_name: name.to_string(),
            is_current_workspace: is_current,
            doc_id: DocId(id),
            kind,
            title: format!("{name}-{id}"),
            status,
            attention_kind: None,
            status_msg: None,
            progress: None,
            needs_attention,
            exited: None,
            resumable: false,
            is_active: false,
        };

        let summaries = vec![
            mk(
                &ws_b,
                "beta",
                false,
                1,
                BufferKind::Agent,
                AgentState::Blocked,
                true,
            ),
            mk(
                &ws_a,
                "alpha",
                true,
                2,
                BufferKind::Agent,
                AgentState::Blocked,
                true,
            ),
            mk(
                &ws_b,
                "beta",
                false,
                3,
                BufferKind::Agent,
                AgentState::Working,
                false,
            ),
            mk(
                &ws_a,
                "alpha",
                true,
                1,
                BufferKind::Agent,
                AgentState::Working,
                false,
            ),
            mk(
                &ws_b,
                "beta",
                false,
                4,
                BufferKind::Terminal,
                AgentState::Idle,
                false,
            ),
            mk(
                &ws_a,
                "alpha",
                true,
                5,
                BufferKind::Terminal,
                AgentState::Idle,
                false,
            ),
        ];

        let mut panel = AgentsPanelState::new();
        assert_eq!(panel.scope, InboxScope::AllWorkspaces);
        panel.rebuild(&summaries);

        // Agents sorted by (status.sort_rank(), !needs_attention, !is_current_workspace, workspace_name, doc_id.0)
        // Terminals after Agents.
        let keys: Vec<(&str, usize)> = panel
            .entries
            .iter()
            .map(|e| (e.workspace_name.as_str(), e.doc_id.0))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("alpha", 2),
                ("beta", 1),
                ("alpha", 1),
                ("beta", 3),
                ("alpha", 5),
                ("beta", 4),
            ]
        );

        // Select ("alpha", 1) — index 2 — then toggle scope to CurrentWorkspace.
        panel.move_down();
        panel.move_down();
        assert_eq!(
            panel.selected_entry().map(|e| (&e.workspace_id, e.doc_id)),
            Some((&ws_a, DocId(1)))
        );

        panel.toggle_scope();
        assert_eq!(panel.scope, InboxScope::CurrentWorkspace);
        panel.rebuild(&summaries);

        let cur_keys: Vec<(&str, usize)> = panel
            .entries
            .iter()
            .map(|e| (e.workspace_name.as_str(), e.doc_id.0))
            .collect();
        assert_eq!(cur_keys, vec![("alpha", 2), ("alpha", 1), ("alpha", 5)]);
        assert_eq!(
            panel.selected_entry().map(|e| (&e.workspace_id, e.doc_id)),
            Some((&ws_a, DocId(1)))
        );

        // Toggle back to AllWorkspaces; selection stays on ("alpha", 1).
        panel.toggle_scope();
        assert_eq!(panel.scope, InboxScope::AllWorkspaces);
        panel.rebuild(&summaries);
        assert_eq!(
            panel.selected_entry().map(|e| (&e.workspace_id, e.doc_id)),
            Some((&ws_a, DocId(1)))
        );
    }
}
