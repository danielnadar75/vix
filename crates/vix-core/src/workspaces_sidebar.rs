//! Left-dock `Workspaces` sidebar state (`<leader>w`).
//!
//! Displays registered `Local` projects grouped with any linked `Worktree`
//! workspaces beneath their parent repository, and hosts interactive prompts
//! for adding folders, creating git worktrees, renaming, pinning, and removing
//! workspaces.

use std::path::PathBuf;

use crate::prompt::{PromptState, SidebarFilterState};
use crate::workspace_hub::{WorkspaceId, WorkspaceKind, WorkspaceRecord};
use crate::worktree::WorktreeBaseMode;

/// A single rendered row inside the `Workspaces` left-dock sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspacesSidebarItem {
    SectionHeader(String),
    WorkspaceRow {
        id: WorkspaceId,
        name: String,
        root_dir: PathBuf,
        kind: WorkspaceKind,
        branch_hint: Option<String>,
        pinned: bool,
        is_active: bool,
        is_live: bool,
        waiting_count: usize,
        group_repo: Option<String>,
    },
}

impl WorkspacesSidebarItem {
    pub fn is_selectable(&self) -> bool {
        matches!(self, Self::WorkspaceRow { .. })
    }

    pub fn workspace_id(&self) -> Option<&WorkspaceId> {
        match self {
            Self::SectionHeader(_) => None,
            Self::WorkspaceRow { id, .. } => Some(id),
        }
    }
}

/// Interactive prompt modes available inside the `Workspaces` sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspacesPromptKind {
    AddFolder,
    NewWorktree {
        main_checkout: PathBuf,
        head_branch: Option<String>,
        has_origin_main: bool,
        base_mode: WorktreeBaseMode,
    },
    Rename {
        id: WorkspaceId,
    },
    ConfirmRemoveLocal {
        id: WorkspaceId,
        name: String,
        force_warning: Option<String>,
    },
    ConfirmRemoveWorktree {
        id: WorkspaceId,
        name: String,
        path: PathBuf,
        confirm_dirty_delete: bool,
    },
}

/// Active prompt state inside the `Workspaces` sidebar.
#[derive(Debug, Clone)]
pub struct WorkspacesPrompt {
    pub kind: WorkspacesPromptKind,
    pub prompt: PromptState,
}

/// Cached snapshot of the last `rebuild()` call so live `/` filtering works standalone.
#[derive(Debug, Clone)]
struct WorkspacesSnapshot {
    records: Vec<WorkspaceRecord>,
    active_id: WorkspaceId,
    live_ids: Vec<WorkspaceId>,
    waiting_counts: Vec<(WorkspaceId, usize)>,
}

/// State of the `Workspaces` left-dock sidebar.
#[derive(Debug, Clone)]
pub struct WorkspacesSidebarState {
    pub rows: Vec<WorkspacesSidebarItem>,
    pub selected: usize,
    pub scroll: usize,
    pub viewport_height: usize,
    pub prompt: Option<WorkspacesPrompt>,
    pub filter: SidebarFilterState,
    cached_snapshot: Option<WorkspacesSnapshot>,
}

impl Default for WorkspacesSidebarState {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspacesSidebarState {
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            selected: 0,
            scroll: 0,
            viewport_height: 12,
            prompt: None,
            filter: SidebarFilterState::new(),
            cached_snapshot: None,
        }
    }

    pub fn rebuild(
        &mut self,
        records: &[WorkspaceRecord],
        active_id: &WorkspaceId,
        live_ids: &[WorkspaceId],
        waiting_counts: &[(WorkspaceId, usize)],
    ) {
        self.cached_snapshot = Some(WorkspacesSnapshot {
            records: records.to_vec(),
            active_id: active_id.clone(),
            live_ids: live_ids.to_vec(),
            waiting_counts: waiting_counts.to_vec(),
        });
        self.apply_filter();
    }

    fn matches_workspace(&self, rec: &WorkspaceRecord, group_repo: Option<&str>) -> bool {
        if !self.filter.has_query() {
            return true;
        }
        self.filter.matches(&rec.name)
            || rec
                .branch_hint
                .as_deref()
                .is_some_and(|b| self.filter.matches(b))
            || group_repo.is_some_and(|g| self.filter.matches(g))
            || self.filter.matches(&rec.root_dir.to_string_lossy())
    }

    pub fn apply_filter(&mut self) {
        let Some(snapshot) = self.cached_snapshot.clone() else {
            return;
        };
        let previous_id = self.selected_workspace_id().cloned();
        let is_live = |id: &WorkspaceId| snapshot.live_ids.iter().any(|live| live == id);
        let waiting_for = |id: &WorkspaceId| -> usize {
            snapshot
                .waiting_counts
                .iter()
                .find(|(wid, _)| wid == id)
                .map(|(_, c)| *c)
                .unwrap_or(0)
        };

        let mut locals: Vec<&WorkspaceRecord> = snapshot
            .records
            .iter()
            .filter(|r| matches!(r.kind, WorkspaceKind::Local))
            .collect();
        locals.sort_by_key(|a| std::cmp::Reverse(a.pinned));

        let mut worktrees_by_parent: std::collections::BTreeMap<PathBuf, Vec<&WorkspaceRecord>> =
            std::collections::BTreeMap::new();
        for rec in &snapshot.records {
            if let WorkspaceKind::Worktree { parent_repo } = &rec.kind {
                worktrees_by_parent
                    .entry(parent_repo.clone())
                    .or_default()
                    .push(rec);
            }
        }
        for group in worktrees_by_parent.values_mut() {
            group.sort_by_key(|a| std::cmp::Reverse(a.pinned));
        }

        let repo_display = |path: &std::path::Path| -> String {
            path.file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| path.display().to_string())
        };

        self.rows.clear();
        let mut project_rows: Vec<WorkspacesSidebarItem> = Vec::new();

        for local in locals {
            if self.matches_workspace(local, None) {
                project_rows.push(WorkspacesSidebarItem::WorkspaceRow {
                    id: local.id.clone(),
                    name: local.name.clone(),
                    root_dir: local.root_dir.clone(),
                    kind: local.kind.clone(),
                    branch_hint: local.branch_hint.clone(),
                    pinned: local.pinned,
                    is_active: local.id == snapshot.active_id,
                    is_live: is_live(&local.id),
                    waiting_count: waiting_for(&local.id),
                    group_repo: None,
                });
            }

            if let Some(children) = worktrees_by_parent.remove(&local.root_dir) {
                let parent_name = local.name.clone();
                for wt in children {
                    if self.matches_workspace(wt, Some(&parent_name)) {
                        project_rows.push(WorkspacesSidebarItem::WorkspaceRow {
                            id: wt.id.clone(),
                            name: wt.name.clone(),
                            root_dir: wt.root_dir.clone(),
                            kind: wt.kind.clone(),
                            branch_hint: wt.branch_hint.clone(),
                            pinned: wt.pinned,
                            is_active: wt.id == snapshot.active_id,
                            is_live: is_live(&wt.id),
                            waiting_count: waiting_for(&wt.id),
                            group_repo: Some(parent_name.clone()),
                        });
                    }
                }
            }
        }

        if !project_rows.is_empty() {
            self.rows
                .push(WorkspacesSidebarItem::SectionHeader("PROJECTS".to_string()));
            self.rows.extend(project_rows);
        }

        for (parent_path, children) in worktrees_by_parent {
            let repo_name = repo_display(&parent_path);
            let mut orphan_rows: Vec<WorkspacesSidebarItem> = Vec::new();
            for wt in children {
                if self.matches_workspace(wt, Some(&repo_name)) {
                    orphan_rows.push(WorkspacesSidebarItem::WorkspaceRow {
                        id: wt.id.clone(),
                        name: wt.name.clone(),
                        root_dir: wt.root_dir.clone(),
                        kind: wt.kind.clone(),
                        branch_hint: wt.branch_hint.clone(),
                        pinned: wt.pinned,
                        is_active: wt.id == snapshot.active_id,
                        is_live: is_live(&wt.id),
                        waiting_count: waiting_for(&wt.id),
                        group_repo: Some(repo_name.clone()),
                    });
                }
            }
            if !orphan_rows.is_empty() {
                self.rows.push(WorkspacesSidebarItem::SectionHeader(format!(
                    "WORKTREES · {repo_name}"
                )));
                self.rows.extend(orphan_rows);
            }
        }

        if let Some(prev) = previous_id
            && let Some(pos) = self
                .rows
                .iter()
                .position(|r| r.workspace_id() == Some(&prev))
        {
            self.selected = pos;
        } else if let Some(first_idx) = self.rows.iter().position(|r| r.is_selectable()) {
            let clamped = self.selected.min(self.rows.len().saturating_sub(1));
            if self.rows.get(clamped).is_some_and(|r| r.is_selectable()) {
                self.selected = clamped;
            } else if let Some(next_sel) = self
                .rows
                .iter()
                .enumerate()
                .skip(clamped)
                .find(|(_, r)| r.is_selectable())
                .map(|(i, _)| i)
            {
                self.selected = next_sel;
            } else if let Some(prev_sel) = self
                .rows
                .iter()
                .enumerate()
                .take(clamped)
                .rev()
                .find(|(_, r)| r.is_selectable())
                .map(|(i, _)| i)
            {
                self.selected = prev_sel;
            } else {
                self.selected = first_idx;
            }
        } else {
            self.selected = 0;
        }

        self.ensure_selected_visible();
    }

    pub fn set_viewport_height(&mut self, height: usize) {
        self.viewport_height = height;
        self.ensure_selected_visible();
    }

    pub fn ensure_selected_visible(&mut self) {
        if self.rows.is_empty() {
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

    pub fn selected_row(&self) -> Option<&WorkspacesSidebarItem> {
        self.rows.get(self.selected).filter(|r| r.is_selectable())
    }

    pub fn selected_workspace_id(&self) -> Option<&WorkspaceId> {
        self.selected_row().and_then(|r| r.workspace_id())
    }

    pub fn move_down(&mut self, count: usize) {
        let steps = count.max(1);
        for _ in 0..steps {
            if let Some(next) = self
                .rows
                .iter()
                .enumerate()
                .skip(self.selected.saturating_add(1))
                .find(|(_, r)| r.is_selectable())
                .map(|(i, _)| i)
            {
                self.selected = next;
            } else {
                break;
            }
        }
        self.ensure_selected_visible();
    }

    pub fn move_up(&mut self, count: usize) {
        let steps = count.max(1);
        for _ in 0..steps {
            if let Some(prev) = self
                .rows
                .iter()
                .enumerate()
                .take(self.selected)
                .rev()
                .find(|(_, r)| r.is_selectable())
                .map(|(i, _)| i)
            {
                self.selected = prev;
            } else {
                break;
            }
        }
        self.ensure_selected_visible();
    }

    pub fn jump_top(&mut self) {
        if let Some(first) = self.rows.iter().position(|r| r.is_selectable()) {
            self.selected = first;
            self.ensure_selected_visible();
        }
    }

    pub fn jump_bottom(&mut self) {
        if let Some(last) = self.rows.iter().rposition(|r| r.is_selectable()) {
            self.selected = last;
            self.ensure_selected_visible();
        }
    }

    pub fn start_add_folder(&mut self, initial_dir: &std::path::Path) {
        let mut prompt = PromptState::new();
        let seed = {
            let s = initial_dir.display().to_string();
            if s.ends_with('/') { s } else { format!("{s}/") }
        };
        prompt.open(&seed);
        self.prompt = Some(WorkspacesPrompt {
            kind: WorkspacesPromptKind::AddFolder,
            prompt,
        });
    }

    pub fn start_new_worktree(
        &mut self,
        main_checkout: PathBuf,
        head_branch: Option<String>,
        has_origin_main: bool,
    ) {
        self.prompt = Some(WorkspacesPrompt {
            kind: WorkspacesPromptKind::NewWorktree {
                main_checkout,
                head_branch,
                has_origin_main,
                base_mode: WorktreeBaseMode::Head,
            },
            prompt: PromptState::new(),
        });
    }

    pub fn start_rename(&mut self, id: WorkspaceId, current_name: &str) {
        let mut prompt = PromptState::new();
        prompt.open(current_name);
        self.prompt = Some(WorkspacesPrompt {
            kind: WorkspacesPromptKind::Rename { id },
            prompt,
        });
    }

    pub fn start_confirm_remove_local(&mut self, id: WorkspaceId, name: String) {
        self.start_confirm_remove_local_with_warning(id, name, None);
    }

    pub fn start_confirm_remove_local_with_warning(
        &mut self,
        id: WorkspaceId,
        name: String,
        force_warning: Option<String>,
    ) {
        self.prompt = Some(WorkspacesPrompt {
            kind: WorkspacesPromptKind::ConfirmRemoveLocal {
                id,
                name,
                force_warning,
            },
            prompt: PromptState::new(),
        });
    }

    pub fn start_confirm_remove_worktree(
        &mut self,
        id: WorkspaceId,
        name: String,
        path: PathBuf,
        confirm_dirty_delete: bool,
    ) {
        self.prompt = Some(WorkspacesPrompt {
            kind: WorkspacesPromptKind::ConfirmRemoveWorktree {
                id,
                name,
                path,
                confirm_dirty_delete,
            },
            prompt: PromptState::new(),
        });
    }

    pub fn cancel_prompt(&mut self) {
        self.prompt = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_local(id: &str, name: &str, path: &str, pinned: bool, ts: u64) -> WorkspaceRecord {
        WorkspaceRecord {
            id: WorkspaceId(id.to_string()),
            name: name.to_string(),
            root_dir: PathBuf::from(path),
            kind: WorkspaceKind::Local,
            branch_hint: Some("main".to_string()),
            pinned,
            last_opened_unix: ts,
        }
    }

    fn mk_worktree(
        id: &str,
        name: &str,
        path: &str,
        parent_repo: &str,
        branch: &str,
        ts: u64,
    ) -> WorkspaceRecord {
        WorkspaceRecord {
            id: WorkspaceId(id.to_string()),
            name: name.to_string(),
            root_dir: PathBuf::from(path),
            kind: WorkspaceKind::Worktree {
                parent_repo: PathBuf::from(parent_repo),
            },
            branch_hint: Some(branch.to_string()),
            pinned: false,
            last_opened_unix: ts,
        }
    }

    #[test]
    fn groups_worktrees_under_parent_repo_and_preserves_selection_across_rebuild() {
        let mut records = vec![
            mk_local("ws_alpha", "alpha", "/tmp/alpha", false, 10),
            mk_local("ws_beta", "beta", "/tmp/beta", true, 5),
            mk_worktree(
                "ws_wt1",
                "alpha-feat",
                "/tmp/alpha/.worktrees/feat",
                "/tmp/alpha",
                "feat/a",
                12,
            ),
            mk_worktree(
                "ws_orphan",
                "orphan-wt",
                "/tmp/gamma/.worktrees/fix",
                "/tmp/gamma",
                "fix/b",
                8,
            ),
        ];
        let active_id = WorkspaceId("ws_alpha".to_string());
        let live_ids = vec![active_id.clone(), WorkspaceId("ws_wt1".to_string())];
        let waiting = vec![(WorkspaceId("ws_wt1".to_string()), 2usize)];

        let mut sidebar = WorkspacesSidebarState::new();
        sidebar.rebuild(&records, &active_id, &live_ids, &waiting);

        // Expect PROJECTS header, pinned beta, alpha, then alpha's worktree nested under it
        // with group_repo = Some("alpha"), then orphan worktree under its own repo section.
        let ids: Vec<Option<&str>> = sidebar
            .rows
            .iter()
            .map(|r| r.workspace_id().map(|id| id.0.as_str()))
            .collect();
        assert_eq!(
            ids,
            vec![
                None,
                Some("ws_beta"),
                Some("ws_alpha"),
                Some("ws_wt1"),
                None,
                Some("ws_orphan"),
            ]
        );

        match &sidebar.rows[3] {
            WorkspacesSidebarItem::WorkspaceRow {
                group_repo,
                waiting_count,
                is_live,
                ..
            } => {
                assert_eq!(group_repo.as_deref(), Some("alpha"));
                assert_eq!(*waiting_count, 2);
                assert!(*is_live);
            }
            other => panic!("expected WorkspaceRow, got {other:?}"),
        }

        // Move down to ws_wt1, skipping headers
        sidebar.jump_top();
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_beta")
        );
        sidebar.move_down(2);
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_wt1")
        );

        // Pin alpha so ordering changes; selection must stay on ws_wt1.
        records[0].pinned = true;
        records[0].last_opened_unix = 100;
        sidebar.rebuild(&records, &active_id, &live_ids, &waiting);
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_wt1")
        );

        // Move down 1 lands on ws_beta; move down 1 more skips orphan header to ws_orphan.
        sidebar.move_down(1);
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_beta")
        );
        sidebar.move_down(1);
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_orphan")
        );

        // Move up skips header back to ws_beta.
        sidebar.move_up(1);
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_beta")
        );

        // jump_bottom lands on last selectable row.
        sidebar.jump_bottom();
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_orphan")
        );
    }

    #[test]
    fn rebuild_clamps_selection_when_selected_row_removed() {
        let mut records = vec![
            mk_local("ws_a", "a", "/tmp/a", false, 2),
            mk_local("ws_b", "b", "/tmp/b", false, 1),
        ];
        let active_id = WorkspaceId("ws_a".to_string());
        let mut sidebar = WorkspacesSidebarState::new();
        sidebar.rebuild(&records, &active_id, std::slice::from_ref(&active_id), &[]);
        sidebar.jump_bottom();
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_b")
        );

        records.pop();
        sidebar.rebuild(&records, &active_id, std::slice::from_ref(&active_id), &[]);
        assert_eq!(
            sidebar.selected_workspace_id().map(|id| id.0.as_str()),
            Some("ws_a")
        );
    }

    #[test]
    fn rebuild_preserves_slice_order_within_pinned_and_unpinned_ignoring_last_opened() {
        let records = vec![
            mk_local("ws_alpha", "alpha", "/tmp/alpha", false, 10),
            mk_local("ws_beta", "beta", "/tmp/beta", false, 300),
            mk_local("ws_gamma", "gamma", "/tmp/gamma", false, 200),
            mk_local("ws_pin_a", "pin_a", "/tmp/pin_a", true, 5),
            mk_local("ws_pin_b", "pin_b", "/tmp/pin_b", true, 500),
        ];
        let active_id = WorkspaceId("ws_alpha".to_string());
        let mut sidebar = WorkspacesSidebarState::new();
        sidebar.rebuild(&records, &active_id, std::slice::from_ref(&active_id), &[]);

        let ids: Vec<&str> = sidebar
            .rows
            .iter()
            .filter_map(|r| r.workspace_id().map(|id| id.0.as_str()))
            .collect();
        assert_eq!(
            ids,
            vec!["ws_pin_a", "ws_pin_b", "ws_alpha", "ws_beta", "ws_gamma"]
        );
    }
}
