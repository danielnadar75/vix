use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::app::{
    AppState, AttentionToast, DispatchOutcome, MessageKind, PendingWorkspaceAction, SidebarKind,
    read_git_head_branch,
};
use crate::buffer::{Buffer, expand_tilde};
use crate::command::Command;
use crate::config::Config;
use crate::key::{KeyCode, KeyEvent, Mode, Modifiers};
use crate::layout_persistence::{
    load_workspace_layout, remove_workspace_layout, save_workspace_layout,
};
use crate::osc::sha256_hex;
use crate::picker::{PickerItem, PickerKind};
use crate::prompt::PromptState;

const STORE_VERSION: u32 = 1;
const MAX_UNPINNED_RECORDS: usize = 25;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WorkspaceId(pub String);

impl WorkspaceId {
    pub fn from_path(canonical_root: &Path) -> Self {
        let digest = sha256_hex(canonical_root.to_string_lossy().as_bytes());
        Self(format!("ws_{}", &digest[..8]))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceKind {
    Local,
    Worktree { parent_repo: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub id: WorkspaceId,
    pub name: String,
    pub root_dir: PathBuf,
    pub kind: WorkspaceKind,
    pub branch_hint: Option<String>,
    pub pinned: bool,
    pub last_opened_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RecentWorkspaceEntry {
    pub id: WorkspaceId,
    pub name: String,
    pub root_dir: PathBuf,
    pub branch_hint: Option<String>,
    pub waiting_count: usize,
    pub is_active: bool,
    pub is_live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GlobalAttentionToast {
    pub workspace_id: WorkspaceId,
    pub workspace_name: String,
    pub toast: AttentionToast,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum HubDaemonRequest {
    DetachActiveClient,
    KillServer { force: bool },
}

#[derive(Debug, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    records: Vec<WorkspaceRecord>,
}

/// Returns the default path for persisting `workspaces.json`.
///
/// Precedence:
/// 1. `$VIX_STATE_DIR/vix/workspaces.json` (if set and non-empty)
/// 2. `$XDG_STATE_HOME/vix/workspaces.json` (if set and non-empty)
/// 3. `$HOME/.local/state/vix/workspaces.json` (if set and non-empty)
pub fn default_workspaces_store_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("VIX_STATE_DIR")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir).join("vix").join("workspaces.json"));
    }
    if let Ok(dir) = std::env::var("XDG_STATE_HOME")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir).join("vix").join("workspaces.json"));
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return Some(
            PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("vix")
                .join("workspaces.json"),
        );
    }
    None
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn canonicalize_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn workspace_display_name(root: &Path) -> String {
    root.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| root.display().to_string())
}

pub fn short_tilde_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
        && let Ok(rel) = path.strip_prefix(Path::new(&home))
    {
        if rel.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

fn detect_workspace_kind(root: &Path) -> WorkspaceKind {
    let dot_git = root.join(".git");
    if !dot_git.is_file() {
        return WorkspaceKind::Local;
    }
    let Ok(content) = fs::read_to_string(&dot_git) else {
        return WorkspaceKind::Local;
    };
    let Some(first_line) = content.lines().next() else {
        return WorkspaceKind::Local;
    };
    let Some(rest) = first_line.trim().strip_prefix("gitdir:") else {
        return WorkspaceKind::Local;
    };
    let target = rest.trim();
    if target.is_empty() {
        return WorkspaceKind::Local;
    }
    let raw_gitdir = PathBuf::from(target);
    let abs_gitdir = if raw_gitdir.is_absolute() {
        raw_gitdir
    } else {
        root.join(raw_gitdir)
    };
    let gitdir = canonicalize_or_self(&abs_gitdir);

    for ancestor in gitdir.ancestors() {
        if ancestor.file_name().and_then(|n| n.to_str()) == Some("worktrees")
            && let Some(dot_git_dir) = ancestor.parent()
            && dot_git_dir.file_name().and_then(|n| n.to_str()) == Some(".git")
            && let Some(main_repo) = dot_git_dir.parent()
        {
            return WorkspaceKind::Worktree {
                parent_repo: canonicalize_or_self(main_repo),
            };
        }
    }

    WorkspaceKind::Local
}

fn build_record(root: &Path, existing: Option<&WorkspaceRecord>) -> WorkspaceRecord {
    let canon = canonicalize_or_self(root);
    let id = WorkspaceId::from_path(&canon);
    let name = existing
        .map(|r| r.name.clone())
        .unwrap_or_else(|| workspace_display_name(&canon));
    let pinned = existing.is_some_and(|r| r.pinned);
    let kind = detect_workspace_kind(&canon);
    let branch_hint = read_git_head_branch(&canon);
    WorkspaceRecord {
        id,
        name,
        root_dir: canon,
        kind,
        branch_hint,
        pinned,
        last_opened_unix: current_unix_secs(),
    }
}

fn cap_records(records: &mut Vec<WorkspaceRecord>, open_order: &[WorkspaceId]) {
    let mut cold_unpinned: Vec<(usize, u64, &str)> = records
        .iter()
        .enumerate()
        .filter(|(_, rec)| !rec.pinned && !open_order.contains(&rec.id))
        .map(|(idx, rec)| (idx, rec.last_opened_unix, rec.name.as_str()))
        .collect();
    if cold_unpinned.len() <= MAX_UNPINNED_RECORDS {
        return;
    }
    cold_unpinned.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(b.2)));
    let mut evicted = vec![false; records.len()];
    for &(idx, _, _) in &cold_unpinned[MAX_UNPINNED_RECORDS..] {
        evicted[idx] = true;
    }
    let mut idx = 0;
    records.retain(|_| {
        let keep = !evicted[idx];
        idx += 1;
        keep
    });
}

fn load_records(store_path: &Path) -> (Vec<WorkspaceRecord>, Option<String>) {
    let raw = match fs::read_to_string(store_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(e) => {
            return (
                Vec::new(),
                Some(format!(
                    "Failed to read workspaces store '{}': {e}",
                    store_path.display()
                )),
            );
        }
    };
    let parsed = match serde_json::from_str::<StoreFile>(&raw) {
        Ok(p) => p,
        Err(e) => {
            return (
                Vec::new(),
                Some(format!(
                    "Corrupt workspaces store '{}' (starting fresh): {e}",
                    store_path.display()
                )),
            );
        }
    };
    if parsed.version != STORE_VERSION {
        return (
            Vec::new(),
            Some(format!(
                "Unsupported workspaces store version {} in '{}' (expected {})",
                parsed.version,
                store_path.display(),
                STORE_VERSION
            )),
        );
    }
    (parsed.records, None)
}

fn persist_records(store_path: &Path, records: &[WorkspaceRecord]) -> Result<(), String> {
    if let Some(parent) = store_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create '{}': {e}", parent.display()))?;
    }
    let payload = StoreFile {
        version: STORE_VERSION,
        records: records.to_vec(),
    };
    let json = serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("Failed to serialize workspaces store: {e}"))?;

    let file_name = store_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("workspaces.json");
    let tmp_path = store_path.with_file_name(format!("{file_name}.tmp.{}", std::process::id()));

    let write_res = (|| -> Result<(), String> {
        let mut file = File::create(&tmp_path)
            .map_err(|e| format!("Failed to create '{}': {e}", tmp_path.display()))?;
        file.write_all(json.as_bytes())
            .map_err(|e| format!("Failed to write '{}': {e}", tmp_path.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed to sync '{}': {e}", tmp_path.display()))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(e) = fs::rename(&tmp_path, store_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to rename '{}' to '{}': {e}",
            tmp_path.display(),
            store_path.display()
        ));
    }

    Ok(())
}

fn sync_shared_state(from: &AppState, to: &mut AppState) {
    to.theme_name = from.theme_name.clone();
    to.icon_style = from.icon_style.clone();
    to.tabline = from.tabline;
    to.transparent_bg = from.transparent_bg;
    to.relative_number = from.relative_number;
    to.wrap = from.wrap;
    to.syntax_enabled = from.syntax_enabled;
    to.clipboard = from.clipboard.clone();
    to.registers = from.registers.clone();
    to.global_search_history = from.global_search_history.clone();
    to.search_prompt = PromptState::with_history(from.search_prompt.history().to_vec());
    to.search.query = from.search.query.clone();
    to.search.direction = from.search.direction;
    to.search.active_direction = from.search.active_direction;
    to.search.whole_word = from.search.whole_word;
    to.search.recompute_confirmed(&to.buffer);
}

pub struct WorkspaceHub {
    config: Config,
    store_path: Option<PathBuf>,
    persist_enabled: bool,
    records: Vec<WorkspaceRecord>,
    open_order: Vec<WorkspaceId>,
    active_id: WorkspaceId,
    active: AppState,
    parked: BTreeMap<WorkspaceId, AppState>,
    layout_load_failed: HashSet<WorkspaceId>,
    global_toast: Option<GlobalAttentionToast>,
    daemon_mode: bool,
    pending_daemon_request: Option<HubDaemonRequest>,
    pub daemon_bootstrap_unattached: bool,
    pub ephemeral_ids: HashSet<WorkspaceId>,
}

impl WorkspaceHub {
    pub fn from_single(state: AppState) -> Self {
        let config = state.to_config_snapshot();
        let record = build_record(&state.root_dir, None);
        let id = record.id.clone();
        let mut hub = Self {
            config,
            store_path: None,
            persist_enabled: false,
            records: vec![record],
            open_order: vec![id.clone()],
            active_id: id,
            active: state,
            parked: BTreeMap::new(),
            layout_load_failed: HashSet::new(),
            global_toast: None,
            daemon_mode: false,
            pending_daemon_request: None,
            daemon_bootstrap_unattached: false,
            ephemeral_ids: HashSet::new(),
        };
        hub.sync_active_ui_snapshot();
        hub
    }

    pub fn open_startup(
        initial_state: AppState,
        config: Config,
        store_path: Option<PathBuf>,
        persist_startup: bool,
    ) -> Self {
        let (mut records, load_warning) = store_path
            .as_deref()
            .map(load_records)
            .unwrap_or_else(|| (Vec::new(), None));

        let canon_root = canonicalize_or_self(&initial_state.root_dir);
        let initial_id = WorkspaceId::from_path(&canon_root);
        let existing_idx = records.iter().position(|r| r.id == initial_id);
        let existing_clone = existing_idx.map(|i| records[i].clone());
        let record = build_record(&canon_root, existing_clone.as_ref());
        let open_order = vec![initial_id.clone()];
        let should_persist_startup = persist_startup || existing_idx.is_some();

        if let Some(idx) = existing_idx {
            records[idx] = record;
        } else if persist_startup {
            records.push(record);
        }
        cap_records(&mut records, &open_order);

        let mut hub = Self {
            config,
            store_path,
            persist_enabled: persist_startup,
            records,
            open_order,
            active_id: initial_id,
            active: initial_state,
            parked: BTreeMap::new(),
            layout_load_failed: HashSet::new(),
            global_toast: None,
            daemon_mode: false,
            pending_daemon_request: None,
            daemon_bootstrap_unattached: false,
            ephemeral_ids: HashSet::new(),
        };
        if let Some(warn) = load_warning {
            hub.active.set_message(MessageKind::Error, warn);
        }
        if should_persist_startup {
            hub.save_records_to_store();
        }
        if let Some(path) = hub.store_path.clone()
            && hub.active.can_restore_startup_layout()
        {
            let was_explorer_mode =
                hub.active.mode == Mode::Explorer && hub.active.explorer.visible;
            match load_workspace_layout(&path, &hub.active_id) {
                Ok(Some(persisted)) => {
                    hub.layout_load_failed.remove(&hub.active_id);
                    hub.active.apply_persisted_layout(persisted);
                    if was_explorer_mode {
                        hub.active.mode = Mode::Explorer;
                    }
                }
                Ok(None) => {
                    hub.layout_load_failed.remove(&hub.active_id);
                }
                Err(warn) => {
                    hub.layout_load_failed.insert(hub.active_id.clone());
                    hub.report_persistence_error(warn);
                }
            }
        }
        hub.sync_active_ui_snapshot();
        hub
    }

    pub fn mark_daemon_bootstrap(&mut self) {
        self.daemon_bootstrap_unattached = true;
        self.ephemeral_ids.insert(self.active_id.clone());
    }

    pub fn clear_daemon_bootstrap_on_bare_attach(&mut self) {
        self.daemon_bootstrap_unattached = false;
    }

    pub fn attach_workspace(
        &mut self,
        dir: &Path,
        persist_record: bool,
    ) -> Result<WorkspaceId, String> {
        if !dir.is_dir() {
            return Err("target is not a directory".to_string());
        }
        let canon = canonicalize_or_self(dir);
        let target_id = WorkspaceId::from_path(&canon);
        let mut drop_bootstrap_id = None;
        if self.daemon_bootstrap_unattached {
            self.daemon_bootstrap_unattached = false;
            if target_id != self.active_id
                && self.parked.is_empty()
                && !self.active.any_doc_dirty()
                && !self.active.has_live_terminals()
            {
                drop_bootstrap_id = Some(self.active_id.clone());
            }
        }

        let already_registered = self.records.iter().any(|r| r.id == target_id);
        if persist_record || already_registered {
            if self.store_path.is_some() {
                self.persist_enabled = true;
            }
            self.add_and_switch(&canon)?;
        } else {
            let was_enabled = self.persist_enabled;
            self.persist_enabled = false;
            self.add_and_switch(&canon)?;
            self.persist_enabled = was_enabled;
            self.ephemeral_ids.insert(target_id.clone());
        }

        if let Some(boot_id) = drop_bootstrap_id {
            self.parked.remove(&boot_id);
            self.open_order.retain(|id| id != &boot_id);
            if self.ephemeral_ids.remove(&boot_id) {
                self.records.retain(|r| r.id != boot_id);
            }
            self.sync_active_ui_snapshot();
        }

        Ok(self.active_id.clone())
    }

    pub fn active(&self) -> &AppState {
        &self.active
    }

    pub fn active_mut(&mut self) -> &mut AppState {
        &mut self.active
    }

    pub fn active_id(&self) -> &WorkspaceId {
        &self.active_id
    }

    pub fn records(&self) -> &[WorkspaceRecord] {
        &self.records
    }

    pub fn open_order(&self) -> &[WorkspaceId] {
        &self.open_order
    }

    pub fn parked_count(&self) -> usize {
        self.parked.len()
    }

    pub fn global_toast(&self) -> Option<&GlobalAttentionToast> {
        self.global_toast.as_ref()
    }

    pub fn clear_global_toast(&mut self) {
        self.global_toast = None;
    }

    pub fn set_daemon_mode(&mut self, enabled: bool) {
        self.daemon_mode = enabled;
        if !enabled {
            self.pending_daemon_request = None;
        }
    }

    pub fn is_daemon_mode(&self) -> bool {
        self.daemon_mode
    }

    pub fn take_daemon_request(&mut self) -> Option<HubDaemonRequest> {
        self.pending_daemon_request.take()
    }

    pub fn open_workspace_count(&self) -> usize {
        self.open_order.len()
    }

    fn app_state_session_counts(state: &AppState) -> (usize, usize, usize) {
        use crate::terminal_buf::BufferKind;
        let dirty = usize::from(state.is_dirty())
            + state.other_docs.values().filter(|d| d.is_dirty()).count();
        let mut live_agents = 0usize;
        let mut live_terms = 0usize;
        if let Some(session) = state.terminal.as_ref().filter(|s| s.is_live()) {
            match session.meta.kind {
                BufferKind::Agent => live_agents += 1,
                BufferKind::Terminal => live_terms += 1,
                BufferKind::File => {}
            }
        }
        for doc in state.other_docs.values() {
            if let Some(session) = doc.terminal.as_ref().filter(|s| s.is_live()) {
                match session.meta.kind {
                    BufferKind::Agent => live_agents += 1,
                    BufferKind::Terminal => live_terms += 1,
                    BufferKind::File => {}
                }
            }
        }
        (dirty, live_agents, live_terms)
    }

    fn app_state_urgent_agent_count(state: &AppState) -> usize {
        use crate::terminal_buf::{BufferKind, TerminalMeta};

        fn is_urgent_agent(meta: &TerminalMeta) -> bool {
            meta.kind == BufferKind::Agent
                && (meta.needs_attention
                    || matches!(
                        meta.status,
                        crate::osc::AgentState::Blocked | crate::osc::AgentState::Error
                    ))
        }

        let mut count = usize::from(
            state
                .terminal
                .as_ref()
                .is_some_and(|s| is_urgent_agent(&s.meta)),
        );
        count += state
            .other_docs
            .values()
            .filter(|doc| {
                doc.terminal
                    .as_ref()
                    .is_some_and(|s| is_urgent_agent(&s.meta))
            })
            .count();
        count
    }

    pub fn live_session_count(&self) -> usize {
        let (_, active_agents, active_terms) = Self::app_state_session_counts(&self.active);
        let parked_total: usize = self
            .parked
            .values()
            .map(|s| {
                let (_, agents, terms) = Self::app_state_session_counts(s);
                agents + terms
            })
            .sum();
        active_agents + active_terms + parked_total
    }

    pub fn any_dirty_or_live(&self) -> Option<String> {
        let mut reasons = Vec::new();
        for id in &self.open_order {
            let Some(state) = (if id == &self.active_id {
                Some(&self.active)
            } else {
                self.parked.get(id)
            }) else {
                continue;
            };
            let (dirty, live_agents, live_terms) = Self::app_state_session_counts(state);
            let live = live_agents + live_terms;
            if dirty == 0 && live == 0 {
                continue;
            }
            let ws_name = self.workspace_name_for(id);
            let detail = match (dirty > 0, live > 0) {
                (true, true) => {
                    format!("{dirty} unsaved buffer(s) & {live} live session(s)")
                }
                (true, false) => format!("{dirty} unsaved buffer(s)"),
                (false, true) => format!("{live} live session(s)"),
                (false, false) => continue,
            };
            reasons.push(format!("{ws_name} ({detail})"));
        }
        if reasons.is_empty() {
            None
        } else {
            Some(reasons.join(", "))
        }
    }

    pub fn status_report(
        &self,
        socket_path: &Path,
        attached_clients: usize,
    ) -> crate::daemon::DaemonStatusReport {
        use crate::daemon::{DAEMON_PROTOCOL_VERSION, DaemonStatusReport, DaemonWorkspaceSummary};

        let mut workspaces = Vec::new();
        for id in &self.open_order {
            let state = if id == &self.active_id {
                Some(&self.active)
            } else {
                self.parked.get(id)
            };
            let rec = self.records.iter().find(|r| &r.id == id);
            let name = rec
                .map(|r| r.name.clone())
                .or_else(|| state.map(|s| workspace_display_name(&s.root_dir)))
                .unwrap_or_else(|| id.0.clone());
            let root_dir = rec
                .map(|r| r.root_dir.clone())
                .or_else(|| state.map(|s| s.root_dir.clone()))
                .unwrap_or_default();
            let (tab_count, dirty_buffer_count, live_agent_count, live_terminal_count, urgent) =
                if let Some(s) = state {
                    let (dirty, agents, terms) = Self::app_state_session_counts(s);
                    (
                        s.tab_count(),
                        dirty,
                        agents,
                        terms,
                        Self::app_state_urgent_agent_count(s),
                    )
                } else {
                    (0, 0, 0, 0, 0)
                };
            workspaces.push(DaemonWorkspaceSummary {
                id: id.0.clone(),
                name,
                root_dir,
                is_active: id == &self.active_id,
                is_open: state.is_some(),
                tab_count,
                dirty_buffer_count,
                live_agent_count,
                live_terminal_count,
                urgent_agent_count: urgent,
            });
        }

        for rec in &self.records {
            if self.open_order.contains(&rec.id) {
                continue;
            }
            workspaces.push(DaemonWorkspaceSummary {
                id: rec.id.0.clone(),
                name: rec.name.clone(),
                root_dir: rec.root_dir.clone(),
                is_active: false,
                is_open: false,
                tab_count: 0,
                dirty_buffer_count: 0,
                live_agent_count: 0,
                live_terminal_count: 0,
                urgent_agent_count: 0,
            });
        }

        DaemonStatusReport {
            protocol_version: DAEMON_PROTOCOL_VERSION,
            binary_version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            socket_path: socket_path.to_path_buf(),
            attached_clients,
            workspaces,
        }
    }

    fn workspace_name_for(&self, id: &WorkspaceId) -> String {
        self.records
            .iter()
            .find(|r| &r.id == id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| id.0.clone())
    }

    fn report_persistence_error(&mut self, err: String) {
        let already_error = self
            .active
            .message
            .as_ref()
            .is_some_and(|m| m.kind == MessageKind::Error);
        if !already_error {
            self.active.set_message(MessageKind::Error, err);
        }
    }

    fn save_records_to_store(&mut self) {
        if let Some(path) = self.store_path.clone() {
            let records_to_save: Vec<WorkspaceRecord> = self
                .records
                .iter()
                .filter(|r| !self.ephemeral_ids.contains(&r.id))
                .cloned()
                .collect();
            if let Err(e) = persist_records(&path, &records_to_save) {
                self.report_persistence_error(e);
            }
        }
    }

    fn should_persist_layout_for(&self, id: &WorkspaceId, state: &AppState) -> bool {
        self.store_path.is_some()
            && !state.single_file_launch
            && !self.layout_load_failed.contains(id)
            && (self.persist_enabled || self.records.iter().any(|r| &r.id == id))
    }

    fn save_active_layout(&mut self) -> Result<(), String> {
        if !self.should_persist_layout_for(&self.active_id, &self.active) {
            return Ok(());
        }
        let Some(store_path) = self.store_path.clone() else {
            return Ok(());
        };
        let layout = self.active.export_persisted_layout();
        if let Err(err) = save_workspace_layout(&store_path, &self.active_id, &layout) {
            self.report_persistence_error(err.clone());
            return Err(err);
        }
        Ok(())
    }

    pub fn save_all_layouts(&mut self) -> Result<(), String> {
        let Some(store_path) = self.store_path.clone() else {
            return Ok(());
        };
        let mut first_err: Option<String> = None;
        if self.should_persist_layout_for(&self.active_id, &self.active) {
            let layout = self.active.export_persisted_layout();
            if let Err(err) = save_workspace_layout(&store_path, &self.active_id, &layout) {
                first_err = Some(err);
            }
        }
        for (id, state) in &self.parked {
            if self.should_persist_layout_for(id, state) {
                let layout = state.export_persisted_layout();
                if let Err(err) = save_workspace_layout(&store_path, id, &layout)
                    && first_err.is_none()
                {
                    first_err = Some(err);
                }
            }
        }
        if let Some(err) = first_err {
            self.report_persistence_error(err.clone());
            return Err(err);
        }
        Ok(())
    }

    fn save_records_if_enabled(&mut self) {
        if !self.persist_enabled {
            return;
        }
        self.save_records_to_store();
    }

    fn upsert_record(&mut self, dir: &Path) -> WorkspaceRecord {
        let canon = canonicalize_or_self(dir);
        let id = WorkspaceId::from_path(&canon);
        let existing_idx = self.records.iter().position(|r| r.id == id);
        let existing_clone = existing_idx.map(|i| self.records[i].clone());
        let record = build_record(&canon, existing_clone.as_ref());
        if let Some(idx) = existing_idx {
            self.records[idx] = record.clone();
        } else {
            self.records.push(record.clone());
        }
        cap_records(&mut self.records, &self.open_order);
        self.save_records_if_enabled();
        record
    }

    pub fn switch_to_id(&mut self, id: &WorkspaceId) -> Result<(), String> {
        if &self.active_id == id {
            self.sync_active_ui_snapshot();
            return Ok(());
        }

        let cold_root = if self.parked.contains_key(id) {
            None
        } else {
            let Some(record) = self.records.iter().find(|r| &r.id == id).cloned() else {
                return Err(format!("Unknown workspace '{}'", id.0));
            };
            if !record.root_dir.is_dir() {
                return Err(format!(
                    "Workspace directory does not exist: '{}'",
                    record.root_dir.display()
                ));
            }
            Some(record.root_dir)
        };

        let outgoing_save_res = self.save_active_layout();

        let mut cold_load_warning: Option<String> = None;
        let next_state = if let Some(mut state) = self.parked.remove(id) {
            sync_shared_state(&self.active, &mut state);
            if self.active.single_file_launch && !self.config.tabline_explicit {
                state.tabline = self.config.tabline || state.tab_count() > 1;
            }
            state
        } else {
            let root_dir = cold_root.expect("validated cold workspace root");
            let mut fresh = AppState::new_in(root_dir, vec![Buffer::empty()], &self.config);
            sync_shared_state(&self.active, &mut fresh);
            if self.active.single_file_launch && !self.config.tabline_explicit {
                fresh.tabline = self.config.tabline;
            }
            if let Some(store_path) = self.store_path.clone() {
                match load_workspace_layout(&store_path, id) {
                    Ok(Some(persisted)) => {
                        self.layout_load_failed.remove(id);
                        fresh.apply_persisted_layout(persisted);
                    }
                    Ok(None) => {
                        self.layout_load_failed.remove(id);
                    }
                    Err(warn) => {
                        self.layout_load_failed.insert(id.clone());
                        cold_load_warning = Some(warn);
                    }
                }
            }
            fresh
        };

        let old_id = std::mem::replace(&mut self.active_id, id.clone());
        let old_state = std::mem::replace(&mut self.active, next_state);
        self.parked.insert(old_id, old_state);
        if let Err(err) = outgoing_save_res {
            self.report_persistence_error(err);
        }
        if let Some(warn) = cold_load_warning {
            self.report_persistence_error(warn);
        }

        if !self.open_order.contains(id) {
            self.open_order.push(id.clone());
        }

        if let Some(rec) = self.records.iter_mut().find(|r| &r.id == id) {
            rec.last_opened_unix = current_unix_secs();
            rec.branch_hint = read_git_head_branch(&rec.root_dir);
        }
        cap_records(&mut self.records, &self.open_order);
        self.save_records_if_enabled();

        if self
            .global_toast
            .as_ref()
            .is_some_and(|t| &t.workspace_id == id)
        {
            self.global_toast = None;
        }

        self.sync_active_ui_snapshot();
        Ok(())
    }

    pub fn add_and_switch(&mut self, dir: &Path) -> Result<WorkspaceId, String> {
        if self.store_path.is_some() {
            self.persist_enabled = true;
        }
        self.ephemeral_ids.remove(&WorkspaceId::from_path(dir));
        if !dir.is_dir() {
            return Err(format!("Not a directory: '{}'", dir.display()));
        }
        let record = self.upsert_record(dir);
        let id = record.id;
        self.switch_to_id(&id)?;
        Ok(id)
    }

    pub fn create_worktree_and_switch(
        &mut self,
        repo_cwd: &Path,
        branch: &str,
        base_ref: Option<&str>,
        spawn_agent: bool,
    ) -> Result<WorkspaceId, String> {
        if self.store_path.is_some() {
            self.persist_enabled = true;
        }
        let info = crate::worktree::inspect_worktree_repo(repo_cwd)?;
        let wt_path =
            crate::worktree::create_git_worktree_with_info(repo_cwd, &info, branch, base_ref)?;
        let mut record = self.upsert_record(&wt_path);
        record.kind = WorkspaceKind::Worktree {
            parent_repo: info.main_checkout.clone(),
        };
        if let Some(rec) = self.records.iter_mut().find(|r| r.id == record.id) {
            rec.kind = record.kind.clone();
        }
        self.save_records_if_enabled();
        let id = record.id;
        self.switch_to_id(&id)?;
        if spawn_agent {
            self.active.explorer.visible = false;
            self.active.explorer.prompt = None;
            self.active.git.active = false;
            self.active.git.prompt = None;
            self.active.workspaces_sidebar.prompt = None;
            self.active.sidebar = SidebarKind::Agents;
            self.active.refresh_agents_panel();
            self.active.mode = Mode::AgentsSidebar;
            self.active.agents_panel.start_new_agent();
            self.active.key_mapper.clear_pending();
        }
        Ok(id)
    }

    pub fn rename_workspace(&mut self, id: &WorkspaceId, name: &str) -> Result<(), String> {
        if self.store_path.is_some() {
            self.persist_enabled = true;
        }
        self.ephemeral_ids.remove(id);
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Workspace name cannot be empty".to_string());
        }
        let Some(rec) = self.records.iter_mut().find(|r| &r.id == id) else {
            return Err(format!("Unknown workspace '{}'", id.0));
        };
        rec.name = trimmed.to_string();
        self.save_records_if_enabled();
        self.sync_active_ui_snapshot();
        Ok(())
    }

    pub fn toggle_pin_workspace(&mut self, id: &WorkspaceId) -> Result<bool, String> {
        if self.store_path.is_some() {
            self.persist_enabled = true;
        }
        self.ephemeral_ids.remove(id);
        let Some(rec) = self.records.iter_mut().find(|r| &r.id == id) else {
            return Err(format!("Unknown workspace '{}'", id.0));
        };
        rec.pinned = !rec.pinned;
        let pinned = rec.pinned;
        cap_records(&mut self.records, &self.open_order);
        self.save_records_if_enabled();
        self.sync_active_ui_snapshot();
        Ok(pinned)
    }

    fn workspace_dirty_or_live_warning(&self, id: &WorkspaceId) -> Option<String> {
        let state = if id == &self.active_id {
            Some(&self.active)
        } else {
            self.parked.get(id)
        }?;
        let dirty = state.any_doc_dirty();
        let live = state.has_live_terminals();
        match (dirty, live) {
            (true, true) => Some("unsaved buffers & live sessions".to_string()),
            (true, false) => Some("unsaved buffers".to_string()),
            (false, true) => Some("live sessions".to_string()),
            (false, false) => None,
        }
    }

    pub fn flush_pending_workspace_action(&mut self) {
        if self.active.pending_workspace_action.is_some() {
            let _ = self.resolve_pending_workspace_action(DispatchOutcome::Continue);
        }
    }

    pub fn sync_viewport_area(&mut self, terminal_area: crate::layout_tree::LayoutRect) {
        self.active.sync_viewport_area(terminal_area);
    }

    pub fn build_ui_frame(
        &self,
        terminal_area: crate::layout_tree::LayoutRect,
    ) -> crate::ui_frame::UiFrame {
        crate::ui_frame::build_hub_ui_frame(self, terminal_area)
    }

    pub fn route_mouse_event(
        &mut self,
        m: crate::key::MouseEvent,
        terminal_area: crate::layout_tree::LayoutRect,
        drag: &mut crate::ui_layout::MouseDragState,
    ) -> bool {
        let prev_ws_id = self.active_id.clone();
        let dirty = self.active.route_mouse_event(m, terminal_area, drag);
        self.flush_pending_workspace_action();
        let ws_changed = self.active_id != prev_ws_id;
        if ws_changed || self.active.has_modal_prompt() {
            *drag = crate::ui_layout::MouseDragState::default();
        }
        dirty || ws_changed
    }

    pub fn unregister_workspace(&mut self, id: &WorkspaceId) -> Result<(), String> {
        if self.store_path.is_some() {
            self.persist_enabled = true;
        }
        if self.records.len() <= 1 && &self.active_id == id {
            return Err("Cannot remove the only remaining workspace".to_string());
        }
        if &self.active_id == id {
            let next_id = self
                .open_order
                .iter()
                .find(|wid| *wid != id)
                .or_else(|| self.records.iter().map(|r| &r.id).find(|wid| *wid != id))
                .cloned()
                .ok_or_else(|| "No other workspace available".to_string())?;
            self.switch_to_id(&next_id)?;
        }
        self.parked.remove(id);
        self.layout_load_failed.remove(id);
        self.open_order.retain(|wid| wid != id);
        self.records.retain(|r| &r.id != id);
        if self
            .global_toast
            .as_ref()
            .is_some_and(|t| &t.workspace_id == id)
        {
            self.global_toast = None;
        }
        if let Some(store_path) = self.store_path.clone()
            && let Err(err) = remove_workspace_layout(&store_path, id)
        {
            self.report_persistence_error(err);
        }
        self.save_records_if_enabled();
        self.sync_active_ui_snapshot();
        Ok(())
    }

    pub fn remove_worktree_workspace(
        &mut self,
        id: &WorkspaceId,
        path: &Path,
        force: bool,
    ) -> Result<(), String> {
        let parent_repo = self
            .records
            .iter()
            .find(|r| &r.id == id)
            .and_then(|r| match &r.kind {
                WorkspaceKind::Worktree { parent_repo } => Some(parent_repo.clone()),
                WorkspaceKind::Local => None,
            })
            .ok_or_else(|| "Selected workspace is not a git worktree".to_string())?;

        let is_switchable = |id: &WorkspaceId| -> bool {
            self.parked.contains_key(id)
                || self
                    .records
                    .iter()
                    .find(|r| &r.id == id)
                    .is_some_and(|r| r.root_dir.is_dir())
        };
        let fallback_id = if &self.active_id == id {
            let fb = self
                .records
                .iter()
                .find(|r| r.root_dir == parent_repo && &r.id != id && is_switchable(&r.id))
                .map(|r| r.id.clone())
                .or_else(|| {
                    self.open_order
                        .iter()
                        .find(|wid| *wid != id && is_switchable(wid))
                        .cloned()
                })
                .or_else(|| {
                    self.records
                        .iter()
                        .map(|r| &r.id)
                        .find(|wid| *wid != id && is_switchable(wid))
                        .cloned()
                });
            if fb.is_none() {
                return Err("Cannot delete the only available workspace".to_string());
            }
            fb
        } else {
            None
        };

        // Run git worktree remove BEFORE switching away so dirty-worktree errors
        // keep the user in the current workspace with WorkspacesSidebar focused.
        crate::worktree::remove_git_worktree(&parent_repo, path, force)?;

        if let Some(next_id) = fallback_id {
            self.switch_to_id(&next_id)?;
        }
        self.parked.remove(id);
        self.layout_load_failed.remove(id);
        self.open_order.retain(|wid| wid != id);
        self.records.retain(|r| &r.id != id);
        if self
            .global_toast
            .as_ref()
            .is_some_and(|t| &t.workspace_id == id)
        {
            self.global_toast = None;
        }
        if let Some(store_path) = self.store_path.clone()
            && let Err(err) = remove_workspace_layout(&store_path, id)
        {
            self.report_persistence_error(err);
        }
        self.save_records_if_enabled();
        self.sync_active_ui_snapshot();
        Ok(())
    }

    pub fn switch_or_add(&mut self, target: &str) -> Result<WorkspaceId, String> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err("Workspace target cannot be empty".to_string());
        }
        if let Some(id) = self
            .records
            .iter()
            .find(|r| r.id.0 == trimmed)
            .map(|r| r.id.clone())
        {
            self.switch_to_id(&id)?;
            return Ok(id);
        }
        let needle = trimmed.to_ascii_lowercase();
        if let Some(id) = self
            .records
            .iter()
            .find(|r| r.name.to_ascii_lowercase() == needle)
            .map(|r| r.id.clone())
        {
            self.switch_to_id(&id)?;
            return Ok(id);
        }

        let expanded = expand_tilde(Path::new(trimmed));
        let resolved = if expanded.is_absolute() {
            expanded
        } else {
            self.active.root_dir.join(expanded)
        };
        if resolved.is_dir() {
            return self.add_and_switch(&resolved);
        }
        Err(format!("Workspace not found: '{trimmed}'"))
    }

    pub fn next_workspace(&mut self) -> bool {
        if self.open_order.len() <= 1 {
            return false;
        }
        let cur_idx = self
            .open_order
            .iter()
            .position(|id| id == &self.active_id)
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % self.open_order.len();
        let next_id = self.open_order[next_idx].clone();
        self.switch_to_id(&next_id).is_ok()
    }

    pub fn prev_workspace(&mut self) -> bool {
        if self.open_order.len() <= 1 {
            return false;
        }
        let cur_idx = self
            .open_order
            .iter()
            .position(|id| id == &self.active_id)
            .unwrap_or(0);
        let prev_idx = if cur_idx == 0 {
            self.open_order.len() - 1
        } else {
            cur_idx - 1
        };
        let prev_id = self.open_order[prev_idx].clone();
        self.switch_to_id(&prev_id).is_ok()
    }

    pub fn close_active_workspace(&mut self, force: bool) -> DispatchOutcome {
        if !force {
            if self.active.any_doc_dirty() {
                self.active.set_message(
                    MessageKind::Error,
                    "E37: No write since last change (add ! to override)",
                );
                return DispatchOutcome::Continue;
            }
            if self.active.has_live_terminals() {
                self.active.set_message(
                    MessageKind::Error,
                    "Live terminal/agent session active (add ! to force close)",
                );
                return DispatchOutcome::Continue;
            }
        }

        if self.open_order.len() <= 1 {
            let _ = self.save_all_layouts();
            return DispatchOutcome::Quit;
        }

        let cur_idx = self
            .open_order
            .iter()
            .position(|id| id == &self.active_id)
            .unwrap_or(0);
        let closing_id = self.open_order.remove(cur_idx);
        let next_idx = cur_idx.min(self.open_order.len() - 1);
        let next_id = self.open_order[next_idx].clone();

        if let Some(mut next_state) = self.parked.remove(&next_id) {
            let save_res = self.save_active_layout();
            sync_shared_state(&self.active, &mut next_state);
            if self.active.single_file_launch && !self.config.tabline_explicit {
                next_state.tabline = self.config.tabline || next_state.tab_count() > 1;
            }
            let _dropped = std::mem::replace(&mut self.active, next_state);
            self.active_id = next_id;
            if let Err(err) = save_res {
                self.report_persistence_error(err);
            }
        } else {
            self.open_order.insert(cur_idx, closing_id);
            return DispatchOutcome::Continue;
        }

        if self
            .global_toast
            .as_ref()
            .is_some_and(|t| t.workspace_id == closing_id || t.workspace_id == self.active_id)
        {
            self.global_toast = None;
        }

        self.sync_active_ui_snapshot();
        DispatchOutcome::Continue
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> DispatchOutcome {
        if key.modifiers == Modifiers::NONE
            && let KeyCode::Char(c @ '1'..='5') = key.code
            && self.active.mode == Mode::Normal
            && self.active.show_welcome()
            && !self.active.key_mapper_has_pending()
        {
            let index = (c as usize) - ('0' as usize);
            if index <= self.active.recent_workspaces_snapshot.len() {
                return self.dispatch(Command::OpenRecentWorkspace { index });
            }
        }
        let prev_mode = self.active.mode;
        let outcome = self.active.handle_key(key);
        if prev_mode != Mode::Picker
            && self.active.mode == Mode::Picker
            && self
                .active
                .picker()
                .is_some_and(|p| p.kind == PickerKind::Workspaces)
        {
            self.sync_active_ui_snapshot();
            let items = self.active.workspace_picker_entries.clone();
            self.active.refresh_workspaces_picker(items);
        }
        self.resolve_pending_workspace_action(outcome)
    }

    pub fn dispatch(&mut self, command: Command) -> DispatchOutcome {
        if matches!(command, Command::OpenPicker(PickerKind::Workspaces)) {
            self.sync_active_ui_snapshot();
        }
        let outcome = self.active.dispatch(command);
        self.resolve_pending_workspace_action(outcome)
    }

    fn park_active_and_switch_next(&mut self) -> DispatchOutcome {
        let parked_name = self.workspace_name_for(&self.active_id);
        let cur_idx = self
            .open_order
            .iter()
            .position(|id| id == &self.active_id)
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % self.open_order.len();
        let next_id = self.open_order[next_idx].clone();
        if next_id == self.active_id {
            let _ = self.save_all_layouts();
            return DispatchOutcome::Quit;
        }
        if self.switch_to_id(&next_id).is_ok() {
            let has_error = self
                .active
                .message
                .as_ref()
                .is_some_and(|m| m.kind == MessageKind::Error);
            if !has_error {
                self.active.set_message(
                    MessageKind::Info,
                    format!(
                        "Parked workspace '{parked_name}' (live session running · use :qa to quit all)"
                    ),
                );
            }
        }
        DispatchOutcome::Continue
    }

    fn quit_or_park_active(&mut self, force: bool) -> DispatchOutcome {
        if !force && self.active.any_doc_dirty() {
            self.active.set_message(
                MessageKind::Error,
                "E37: No write since last change (add ! to override)",
            );
            return DispatchOutcome::Continue;
        }
        if self.parked.is_empty() {
            if self.daemon_mode && !force && self.active.has_live_terminals() {
                self.active.set_message(
                    MessageKind::Error,
                    "Live terminal/agent session active — press <leader>D (:detach) to keep running, or :q! to kill",
                );
                return DispatchOutcome::Continue;
            }
            let _ = self.save_all_layouts();
            return DispatchOutcome::Quit;
        }
        if !force && self.active.has_live_terminals() {
            return self.park_active_and_switch_next();
        }
        self.close_active_workspace(force)
    }

    fn resolve_pending_workspace_action(&mut self, outcome: DispatchOutcome) -> DispatchOutcome {
        let Some(action) = self.active.pending_workspace_action.take() else {
            if outcome == DispatchOutcome::Quit {
                if !self.parked.is_empty() || self.daemon_mode {
                    return self.quit_or_park_active(false);
                }
                let _ = self.save_all_layouts();
            }
            return outcome;
        };
        match action {
            PendingWorkspaceAction::Switch { target } => {
                if let Err(err) = self.switch_or_add(&target) {
                    self.active.set_message(MessageKind::Error, err);
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::Add { path } => {
                let expanded = expand_tilde(&path);
                let resolved = if expanded.is_absolute() {
                    expanded
                } else {
                    self.active.root_dir.join(expanded)
                };
                if let Err(err) = self.add_and_switch(&resolved) {
                    self.active.set_message(MessageKind::Error, err);
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::Next => {
                self.next_workspace();
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::Prev => {
                self.prev_workspace();
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::Close { force } => self.close_active_workspace(force),
            PendingWorkspaceAction::OpenRecent { index } => {
                if index >= 1
                    && let Some(entry) = self
                        .active
                        .recent_workspaces_snapshot
                        .get(index - 1)
                        .cloned()
                    && let Err(err) = self.switch_to_id(&entry.id)
                {
                    self.active.set_message(MessageKind::Error, err);
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::CreateWorktree {
                branch,
                base,
                spawn_agent,
            } => {
                let cwd = self.active.root_dir.clone();
                if let Err(err) =
                    self.create_worktree_and_switch(&cwd, &branch, base.as_deref(), spawn_agent)
                {
                    self.active.set_message(MessageKind::Error, err);
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::QuitOrPark { force } => self.quit_or_park_active(force),
            PendingWorkspaceAction::QuitAll { force } => self.quit_all(force),
            PendingWorkspaceAction::WriteQuitAll => self.write_quit_all(),
            PendingWorkspaceAction::ReloadConfig { path } => {
                let res = if let Some(p) = path {
                    Config::load_from_path(&p).and_then(|cfg_opt| {
                        cfg_opt.ok_or_else(|| {
                            crate::config::ConfigError::Io(std::io::Error::new(
                                std::io::ErrorKind::NotFound,
                                "File not found",
                            ))
                        })
                    })
                } else {
                    Config::load_default()
                };
                match res {
                    Ok(cfg) => {
                        self.reload_config(&cfg);
                        self.active
                            .set_message(MessageKind::Info, "Config reloaded");
                    }
                    Err(e) => {
                        self.active.set_message(MessageKind::Error, e.to_string());
                    }
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::SwitchById { id } => {
                if let Err(err) = self.switch_to_id(&id) {
                    self.active.set_message(MessageKind::Error, err);
                } else {
                    self.active.mode = Mode::Normal;
                    self.active.key_mapper.clear_pending();
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::RenameWorkspace { id, name } => {
                if let Err(err) = self.rename_workspace(&id, &name) {
                    self.active.set_message(MessageKind::Error, err);
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::TogglePinWorkspace { id } => {
                match self.toggle_pin_workspace(&id) {
                    Ok(pinned) => {
                        let msg = if pinned {
                            "Pinned workspace"
                        } else {
                            "Unpinned workspace"
                        };
                        self.active.set_message(MessageKind::Info, msg);
                    }
                    Err(err) => {
                        self.active.set_message(MessageKind::Error, err);
                    }
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::RemoveLocalWorkspace { id, force } => {
                if !force && let Some(warning) = self.workspace_dirty_or_live_warning(&id) {
                    let name = self.workspace_name_for(&id);
                    self.active.sidebar = SidebarKind::Workspaces;
                    self.active.explorer.visible = false;
                    self.active.mode = Mode::WorkspacesSidebar;
                    self.active
                        .workspaces_sidebar
                        .start_confirm_remove_local_with_warning(
                            id,
                            name.clone(),
                            Some(warning.clone()),
                        );
                    self.active.set_message(
                        MessageKind::Error,
                        format!("Workspace '{name}' has {warning} — press y to discard & remove"),
                    );
                    return DispatchOutcome::Continue;
                }
                if let Err(err) = self.unregister_workspace(&id) {
                    self.active.set_message(MessageKind::Error, err);
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::RemoveWorktreeWorkspace { id, path, force } => {
                if !force && let Some(warning) = self.workspace_dirty_or_live_warning(&id) {
                    let name = self.workspace_name_for(&id);
                    self.active.sidebar = SidebarKind::Workspaces;
                    self.active.explorer.visible = false;
                    self.active.mode = Mode::WorkspacesSidebar;
                    self.active
                        .workspaces_sidebar
                        .start_confirm_remove_worktree(id, name.clone(), path, true);
                    self.active.set_message(
                        MessageKind::Error,
                        format!("Worktree '{name}' has {warning} — press D/y to force delete"),
                    );
                    return DispatchOutcome::Continue;
                }
                if let Err(err) = self.remove_worktree_workspace(&id, &path, force) {
                    let lower = err.to_ascii_lowercase();
                    if !force
                        && (lower.contains("modified or untracked")
                            || lower.contains("--force")
                            || lower.contains("dirty"))
                    {
                        let name = self.workspace_name_for(&id);
                        self.active.sidebar = SidebarKind::Workspaces;
                        self.active.explorer.visible = false;
                        self.active.mode = Mode::WorkspacesSidebar;
                        self.active
                            .workspaces_sidebar
                            .start_confirm_remove_worktree(id, name, path, true);
                    }
                    self.active.set_message(MessageKind::Error, err);
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::AgentsOpenSession {
                workspace_id,
                doc_id,
            } => {
                if let Err(err) = self.jump_to_session(&workspace_id, doc_id) {
                    self.active.set_message(MessageKind::Error, err);
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::AgentsRenameSession {
                workspace_id,
                doc_id,
                name,
            } => {
                if workspace_id == self.active_id {
                    let _ = self.active.dispatch(Command::RenameSession {
                        doc_id: Some(doc_id),
                        name,
                    });
                } else if let Some(parked) = self.parked.get_mut(&workspace_id) {
                    let _ = parked.dispatch(Command::RenameSession {
                        doc_id: Some(doc_id),
                        name,
                    });
                }
                self.sync_active_ui_snapshot();
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::AgentsKillSession {
                workspace_id,
                doc_id,
            } => {
                if workspace_id == self.active_id {
                    let _ = self.active.dispatch(Command::KillTerminal {
                        doc_id: Some(doc_id),
                    });
                } else if let Some(parked) = self.parked.get_mut(&workspace_id) {
                    let _ = parked.dispatch(Command::KillTerminal {
                        doc_id: Some(doc_id),
                    });
                }
                if self
                    .global_toast
                    .as_ref()
                    .is_some_and(|t| t.workspace_id == workspace_id && t.toast.doc_id == doc_id)
                {
                    self.global_toast = None;
                }
                self.sync_active_ui_snapshot();
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::AgentsRestartSession {
                workspace_id,
                doc_id,
            } => {
                if workspace_id != self.active_id
                    && let Err(err) = self.switch_to_id(&workspace_id)
                {
                    self.active.set_message(MessageKind::Error, err);
                    return DispatchOutcome::Continue;
                }
                self.active.restart_terminal_doc(doc_id, true, false);
                self.sync_active_ui_snapshot();
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::AgentsRefreshGlobalInbox => {
                self.rebuild_global_inbox();
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::JumpUrgentAgent { next } => {
                self.jump_urgent_agent(next);
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::DetachClient => {
                if self.daemon_mode {
                    let _ = self.save_all_layouts();
                    self.pending_daemon_request = Some(HubDaemonRequest::DetachActiveClient);
                } else {
                    self.active.set_message(
                        MessageKind::Info,
                        "Not attached to vixd (running standalone — use :q to quit)",
                    );
                }
                DispatchOutcome::Continue
            }
            PendingWorkspaceAction::KillServer { force } => {
                if self.daemon_mode {
                    self.pending_daemon_request = Some(HubDaemonRequest::KillServer { force });
                } else {
                    self.active.set_message(
                        MessageKind::Info,
                        "Not attached to vixd (running standalone — use :qa to quit)",
                    );
                }
                DispatchOutcome::Continue
            }
        }
    }

    pub fn quit_all(&mut self, force: bool) -> DispatchOutcome {
        if !force {
            if let Some(buf_name) = self.active.first_dirty_buffer_name() {
                let ws_name = self.workspace_name_for(&self.active_id);
                self.active.set_message(
                    MessageKind::Error,
                    format!(
                        "E37: Unsaved changes in workspace '{ws_name}' ({buf_name}) — <leader>fw to review or :qa! to override"
                    ),
                );
                return DispatchOutcome::Continue;
            }
            let parked_dirty = self.parked.iter().find_map(|(id, state)| {
                state
                    .first_dirty_buffer_name()
                    .map(|buf_name| (self.workspace_name_for(id), buf_name))
            });
            if let Some((ws_name, buf_name)) = parked_dirty {
                self.active.set_message(
                    MessageKind::Error,
                    format!(
                        "E37: Unsaved changes in workspace '{ws_name}' ({buf_name}) — <leader>fw to review or :qa! to override"
                    ),
                );
                return DispatchOutcome::Continue;
            }
            if self.daemon_mode && self.live_session_count() > 0 {
                self.active.set_message(
                    MessageKind::Error,
                    "Live terminal/agent session active — press <leader>D (:detach) to keep running, or :qa! to kill",
                );
                return DispatchOutcome::Continue;
            }
        }
        let _ = self.save_all_layouts();
        DispatchOutcome::Quit
    }

    pub fn write_quit_all(&mut self) -> DispatchOutcome {
        let has_unnamed_dirty = |state: &AppState| -> bool {
            (state.is_dirty() && state.buffer.path().is_none())
                || state
                    .other_docs
                    .values()
                    .any(|doc| doc.is_dirty() && doc.buffer.path().is_none())
        };
        if has_unnamed_dirty(&self.active) {
            self.active
                .set_message(MessageKind::Error, "E32: No file name");
            return DispatchOutcome::Continue;
        }
        if let Some(id) = self
            .parked
            .iter()
            .find(|(_, s)| has_unnamed_dirty(s))
            .map(|(id, _)| id.clone())
        {
            let ws_name = self.workspace_name_for(&id);
            self.active.set_message(
                MessageKind::Error,
                format!("E32: No file name in workspace '{ws_name}'"),
            );
            return DispatchOutcome::Continue;
        }

        let _ = self.active.dispatch(Command::WriteAll);
        if self.active.any_doc_dirty() {
            return DispatchOutcome::Continue;
        }

        let mut first_parked_failure: Option<(String, String)> = None;
        for (id, state) in &mut self.parked {
            let _ = state.dispatch(Command::WriteAll);
            if state.any_doc_dirty() && first_parked_failure.is_none() {
                let ws_name = self
                    .records
                    .iter()
                    .find(|r| &r.id == id)
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| id.0.clone());
                let err = state
                    .message
                    .as_ref()
                    .filter(|m| m.kind == MessageKind::Error)
                    .map(|m| m.text.clone())
                    .unwrap_or_else(|| {
                        let buf_name = state
                            .first_dirty_buffer_name()
                            .unwrap_or_else(|| "[unnamed]".to_string());
                        format!("E37: Failed to write '{buf_name}'")
                    });
                first_parked_failure = Some((ws_name, err));
            }
        }

        if let Some((ws_name, err)) = first_parked_failure {
            self.active
                .set_message(MessageKind::Error, format!("Workspace '{ws_name}': {err}"));
            return DispatchOutcome::Continue;
        }
        if self.daemon_mode && self.live_session_count() > 0 {
            self.active.set_message(
                MessageKind::Error,
                "All buffers written; live terminal/agent session active — press <leader>D (:detach) to keep running, or :qa! to kill",
            );
            return DispatchOutcome::Continue;
        }
        let _ = self.save_all_layouts();
        DispatchOutcome::Quit
    }

    pub fn reload_config(&mut self, config: &Config) {
        self.config = config.clone();
        self.active.apply_config(config);
        for state in self.parked.values_mut() {
            state.apply_config(config);
        }
        self.sync_active_ui_snapshot();
    }

    pub fn needs_background_poll(&self) -> bool {
        self.active.needs_background_poll()
            || self.parked.values().any(|s| s.needs_background_poll())
    }

    pub fn poll_background(&mut self) -> bool {
        let mut dirty = self.active.poll_background();
        let mut promoted_toast: Option<GlobalAttentionToast> = None;

        for (id, state) in &mut self.parked {
            if state.poll_background_as_parked() {
                dirty = true;
            }
            if let Some(toast) = state.attention_toast.take() {
                dirty = true;
                let ws_name = self
                    .records
                    .iter()
                    .find(|r| &r.id == id)
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| id.0.clone());
                promoted_toast = Some(GlobalAttentionToast {
                    workspace_id: id.clone(),
                    workspace_name: ws_name,
                    toast,
                });
            }
        }

        if let Some(toast) = promoted_toast {
            self.global_toast = Some(toast);
        }
        if dirty {
            self.sync_active_ui_snapshot();
            if matches!(
                self.active.pending_workspace_action,
                Some(PendingWorkspaceAction::AgentsRefreshGlobalInbox)
            ) {
                self.active.pending_workspace_action = None;
                self.rebuild_global_inbox();
            } else if self.active.sidebar == SidebarKind::Agents
                && self.active.agents_panel.scope == crate::agents_panel::InboxScope::AllWorkspaces
            {
                self.rebuild_global_inbox();
            }
        }
        dirty
    }

    fn collect_all_session_entries(&self) -> Vec<crate::agents_panel::SessionEntry> {
        let mut entries = self.active.session_entries_for(
            &self.active_id,
            &self.workspace_name_for(&self.active_id),
            true,
        );
        for (id, state) in &self.parked {
            let ws_name = self.workspace_name_for(id);
            entries.extend(state.session_entries_for(id, &ws_name, false));
        }
        entries
    }

    pub fn rebuild_global_inbox(&mut self) {
        let entries = self.collect_all_session_entries();
        self.active.agents_panel.rebuild(&entries);
    }

    pub fn jump_to_session(
        &mut self,
        workspace_id: &WorkspaceId,
        doc_id: crate::layout_tree::DocId,
    ) -> Result<(), String> {
        if workspace_id != &self.active_id {
            self.switch_to_id(workspace_id)?;
        }
        self.active.focus_or_switch_to_doc(doc_id);
        self.active.clear_attention_for_active_doc();
        if self
            .global_toast
            .as_ref()
            .is_some_and(|t| &t.workspace_id == workspace_id && t.toast.doc_id == doc_id)
        {
            self.global_toast = None;
        }
        if !self.active.enter_live_terminal_mode() {
            self.active.mode = Mode::Normal;
            self.active.key_mapper.clear_pending();
        }
        self.sync_active_ui_snapshot();
        Ok(())
    }

    pub fn jump_urgent_agent(&mut self, next: bool) -> bool {
        use crate::osc::AgentState;
        use crate::terminal_buf::BufferKind;

        let all = self.collect_all_session_entries();

        let mut candidates: Vec<_> = all
            .iter()
            .filter(|e| {
                (e.kind == BufferKind::Agent
                    && matches!(e.status, AgentState::Blocked | AgentState::Error))
                    || e.needs_attention
            })
            .cloned()
            .collect();
        if candidates.is_empty() {
            candidates = all
                .into_iter()
                .filter(|e| e.kind == BufferKind::Agent && e.status == AgentState::Working)
                .collect();
        }
        if candidates.is_empty() {
            self.active
                .set_message(MessageKind::Info, "No urgent or working agents");
            return false;
        }

        candidates.sort_by(|a, b| {
            (
                crate::agents_panel::inbox_section_rank(a.status, a.needs_attention),
                a.status.sort_rank(),
                a.workspace_name.as_str(),
                a.workspace_id.0.as_str(),
                a.doc_id.0,
            )
                .cmp(&(
                    crate::agents_panel::inbox_section_rank(b.status, b.needs_attention),
                    b.status.sort_rank(),
                    b.workspace_name.as_str(),
                    b.workspace_id.0.as_str(),
                    b.doc_id.0,
                ))
        });

        let target_idx = if let Some(pos) = candidates
            .iter()
            .position(|e| e.workspace_id == self.active_id && e.doc_id == self.active.active_doc)
        {
            if next {
                (pos + 1) % candidates.len()
            } else {
                (pos + candidates.len() - 1) % candidates.len()
            }
        } else {
            0
        };

        let target = &candidates[target_idx];
        let ws_id = target.workspace_id.clone();
        let doc_id = target.doc_id;
        self.jump_to_session(&ws_id, doc_id).is_ok()
    }

    pub fn sync_active_ui_snapshot(&mut self) {
        let active_name = self.workspace_name_for(&self.active_id);
        self.active.workspace_display_name = active_name;
        self.active.workspace_slot_pos = if self.open_order.len() > 1 {
            let pos = self
                .open_order
                .iter()
                .position(|id| id == &self.active_id)
                .unwrap_or(0);
            Some((pos + 1, self.open_order.len()))
        } else {
            None
        };
        self.active.cross_workspace_urgent_count = self
            .parked
            .values()
            .map(|s| s.urgent_session_count(true))
            .sum();
        self.active.in_workspace_hub = true;
        self.active.has_parked_workspaces = !self.parked.is_empty();
        let mut recent_records: Vec<&WorkspaceRecord> = self.records.iter().collect();
        recent_records.sort_by(|a, b| {
            b.last_opened_unix
                .cmp(&a.last_opened_unix)
                .then_with(|| a.name.cmp(&b.name))
        });
        self.active.recent_workspaces_snapshot = recent_records
            .into_iter()
            .map(|r| {
                let is_active = r.id == self.active_id;
                let parked_state = self.parked.get(&r.id);
                let is_live = is_active || parked_state.is_some();
                let waiting_count = if is_active {
                    self.active.urgent_session_count(false)
                } else if let Some(s) = parked_state {
                    s.urgent_session_count(true)
                } else {
                    0
                };
                RecentWorkspaceEntry {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    root_dir: r.root_dir.clone(),
                    branch_hint: r.branch_hint.clone(),
                    waiting_count,
                    is_active,
                    is_live,
                }
            })
            .collect();

        let mut sorted_records: Vec<(&WorkspaceRecord, bool, bool, usize)> = self
            .records
            .iter()
            .map(|r| {
                let is_active = r.id == self.active_id;
                let parked_state = self.parked.get(&r.id);
                let is_live = is_active || parked_state.is_some();
                let waiting_count = if is_active {
                    self.active.urgent_session_count(false)
                } else if let Some(s) = parked_state {
                    s.urgent_session_count(true)
                } else {
                    0
                };
                (r, is_active, is_live, waiting_count)
            })
            .collect();

        sorted_records.sort_by(|a, b| {
            let tier =
                |&(r, is_active, _is_live, waiting): &(&WorkspaceRecord, bool, bool, usize)| {
                    if waiting > 0 {
                        0u8
                    } else if is_active {
                        1u8
                    } else if r.pinned {
                        2u8
                    } else {
                        3u8
                    }
                };
            tier(a)
                .cmp(&tier(b))
                .then_with(|| b.3.cmp(&a.3))
                .then_with(|| b.0.last_opened_unix.cmp(&a.0.last_opened_unix))
                .then_with(|| a.0.name.cmp(&b.0.name))
        });

        self.active.workspace_picker_entries = sorted_records
            .into_iter()
            .map(|(record, is_active, is_live, waiting_count)| {
                let short_path = short_tilde_path(&record.root_dir);
                let label = format!("{}  {}", record.name, short_path);
                let mut badge_parts: Vec<String> = Vec::new();
                if waiting_count > 0 {
                    badge_parts.push(format!("[WAIT {waiting_count}]"));
                } else if is_live {
                    badge_parts.push("[LIVE]".to_string());
                }
                if let Some(branch) = record.branch_hint.as_deref()
                    && !branch.is_empty()
                {
                    badge_parts.push(branch.to_string());
                }
                if is_active {
                    badge_parts.push("*".to_string());
                }

                let state_ref = if is_active {
                    Some(&self.active)
                } else {
                    self.parked.get(&record.id)
                };
                let (open_buffers, sessions) = if let Some(s) = state_ref {
                    let summaries = s.buffer_summaries();
                    let session_count = summaries
                        .iter()
                        .filter(|b| {
                            matches!(
                                b.kind,
                                crate::terminal_buf::BufferKind::Agent
                                    | crate::terminal_buf::BufferKind::Terminal
                            )
                        })
                        .count();
                    (summaries.len(), session_count)
                } else {
                    (0, 0)
                };
                let branch_label = record.branch_hint.as_deref().unwrap_or("-");
                let status_label = if is_live { "Live" } else { "Cold" };
                let detail = format!(
                    "Path: {short_path}\nBranch: {branch_label}\nStatus: {status_label}\nOpen buffers: {open_buffers}\nSessions: {sessions}"
                );

                PickerItem {
                    label,
                    path: None,
                    doc_id: None,
                    badge: badge_parts.join(" "),
                    kind_tag: None,
                    workspace_id: Some(record.id.0.clone()),
                    detail: Some(detail),
                }
            })
            .collect();

        let mut live_ids: Vec<WorkspaceId> = Vec::with_capacity(self.parked.len() + 1);
        live_ids.push(self.active_id.clone());
        live_ids.extend(self.parked.keys().cloned());

        let mut waiting_counts: Vec<(WorkspaceId, usize)> = Vec::new();
        let active_wait = self.active.urgent_session_count(false);
        if active_wait > 0 {
            waiting_counts.push((self.active_id.clone(), active_wait));
        }
        for (id, state) in &self.parked {
            let count = state.urgent_session_count(true);
            if count > 0 {
                waiting_counts.push((id.clone(), count));
            }
        }

        self.active.workspaces_sidebar.rebuild(
            &self.records,
            &self.active_id,
            &live_ids,
            &waiting_counts,
        );
        self.rebuild_global_inbox();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Buffer;
    use crate::command::{Command, InsertPosition, Operator, OperatorTarget};
    use crate::layout_tree::SplitAxis;
    use crate::osc::sha256_hex;
    use crate::terminal_buf::{BufferKind, TerminalSession};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("vix_ws_hub_{label}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn workspace_id_is_deterministic_8_hex_prefix() {
        let path = Path::new("/tmp/vix-example-repo");
        let id1 = WorkspaceId::from_path(path);
        let id2 = WorkspaceId::from_path(path);
        assert_eq!(id1, id2);
        let expected = format!("ws_{}", &sha256_hex(path.to_string_lossy().as_bytes())[..8]);
        assert_eq!(id1.0, expected);
        assert_eq!(id1.0.len(), 11);
    }

    #[test]
    fn cold_records_load_without_allocating_parked_appstate_and_activate_on_switch() {
        let tmp = make_temp_dir("cold");
        let ws_a = tmp.join("alpha");
        let ws_b = tmp.join("beta");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();
        let store = tmp.join("workspaces.json");

        let ws_b_canon = fs::canonicalize(&ws_b).unwrap();
        let ws_b_id = WorkspaceId::from_path(&ws_b_canon);
        let seed_json = serde_json::json!({
            "version": 1,
            "records": [{
                "id": ws_b_id.0,
                "name": "beta",
                "root_dir": ws_b_canon,
                "kind": "Local",
                "branch_hint": "main",
                "pinned": false,
                "last_opened_unix": 12345
            }]
        });
        fs::write(&store, serde_json::to_string_pretty(&seed_json).unwrap()).unwrap();

        let cfg = Config::default();
        let state_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::open_startup(state_a, cfg, Some(store), true);

        assert_eq!(hub.records().len(), 2);
        assert_eq!(hub.open_order().len(), 1);
        assert_eq!(hub.parked_count(), 0);
        assert!(hub.active().in_workspace_hub);
        assert!(!hub.active().has_parked_workspaces);

        hub.switch_to_id(&ws_b_id).unwrap();
        assert_eq!(hub.active_id(), &ws_b_id);
        assert_eq!(hub.open_order().len(), 2);
        assert_eq!(hub.parked_count(), 1);
        assert!(hub.active().has_parked_workspaces);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn switching_workspaces_parks_live_state_and_syncs_theme_registers_and_search_history() {
        let tmp = make_temp_dir("sync");
        let ws_a = tmp.join("alpha");
        let ws_b = tmp.join("beta");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();

        let file_a = ws_a.join("a.txt");
        fs::write(&file_a, "shared_yank\nsecond line\n").unwrap();
        let buf_a = Buffer::from_file(&file_a).unwrap();

        let cfg = Config::default();
        let state_a = AppState::new_in(ws_a.clone(), vec![buf_a], &cfg);
        let mut hub = WorkspaceHub::from_single(state_a);
        let id_a = hub.active_id().clone();

        // Yank "shared_yank" line, split window, move cursor, and set theme + search history in WS A.
        hub.active_mut().theme_name = "gruvbox".to_string();
        hub.active_mut()
            .global_search_history
            .push("needle_ws_a".to_string());
        hub.active_mut().dispatch(Command::ApplyOperator {
            op: Operator::Yank,
            target: OperatorTarget::Line,
            count: 1,
            register: None,
        });
        hub.active_mut().dispatch(Command::SplitPane {
            axis: SplitAxis::Vertical,
            path: None,
        });
        let pane_count_a = hub.active().pane_count();
        assert_eq!(pane_count_a, 2);

        // Add and switch to WS B.
        let id_b = hub.add_and_switch(&ws_b).unwrap();
        assert_ne!(id_a, id_b);
        assert_eq!(hub.active().theme_name, "gruvbox");
        assert_eq!(
            hub.active().global_search_history,
            vec!["needle_ws_a".to_string()]
        );

        // Paste in WS B should insert "shared_yank".
        hub.active_mut().dispatch(Command::Paste {
            before: false,
            count: 1,
            register: None,
            move_cursor_after: false,
        });
        let text_b = hub
            .active()
            .buffer
            .slice_chars(0, hub.active().buffer.len_chars());
        assert!(text_b.contains("shared_yank"), "got: {text_b:?}");

        // Switch back to WS A; split layout, cursor, and undo history stay intact.
        hub.switch_to_id(&id_a).unwrap();
        assert_eq!(hub.active().pane_count(), 2);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn atomic_persistence_caps_unpinned_at_25_and_preserves_pinned_and_recovers_from_corrupt_json()
    {
        let tmp = make_temp_dir("persist");
        let store = tmp.join("workspaces.json");

        // Corrupt JSON recovery.
        fs::write(&store, "{not valid json!!!").unwrap();
        let seed_ws = tmp.join("pinned_repo");
        fs::create_dir_all(&seed_ws).unwrap();
        let cfg = Config::default();
        let state = AppState::new_in(seed_ws.clone(), vec![Buffer::empty()], &cfg);
        let hub = WorkspaceHub::open_startup(state, cfg.clone(), Some(store.clone()), true);
        assert_eq!(hub.records().len(), 1);

        // Seed 1 pinned + 30 unpinned records into workspaces.json and reload + add one more.
        let mut records = Vec::new();
        let pinned_canon = fs::canonicalize(&seed_ws).unwrap();
        records.push(WorkspaceRecord {
            id: WorkspaceId::from_path(&pinned_canon),
            name: "pinned_repo".to_string(),
            root_dir: pinned_canon.clone(),
            kind: WorkspaceKind::Local,
            branch_hint: None,
            pinned: true,
            last_opened_unix: 1,
        });
        for i in 0..30u64 {
            let p = tmp.join(format!("repo_{i:02}"));
            fs::create_dir_all(&p).unwrap();
            let c = fs::canonicalize(&p).unwrap();
            records.push(WorkspaceRecord {
                id: WorkspaceId::from_path(&c),
                name: format!("repo_{i:02}"),
                root_dir: c,
                kind: WorkspaceKind::Local,
                branch_hint: None,
                pinned: false,
                last_opened_unix: 100 + i,
            });
        }
        let json = serde_json::json!({ "version": 1, "records": records });
        fs::write(&store, serde_json::to_string_pretty(&json).unwrap()).unwrap();

        let state2 = AppState::new_in(seed_ws.clone(), vec![Buffer::empty()], &cfg);
        let mut hub2 = WorkspaceHub::open_startup(state2, cfg, Some(store.clone()), true);
        let extra = tmp.join("extra_repo");
        fs::create_dir_all(&extra).unwrap();
        hub2.add_and_switch(&extra).unwrap();

        let pinned_count = hub2.records().iter().filter(|r| r.pinned).count();
        let unpinned_count = hub2.records().iter().filter(|r| !r.pinned).count();
        assert_eq!(pinned_count, 1);
        assert_eq!(unpinned_count, 25);

        let raw = fs::read_to_string(&store).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["records"].as_array().unwrap().len(), 26);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn non_persistent_startup_runs_in_memory_without_polluting_workspaces_json() {
        let tmp = make_temp_dir("non_persist");
        let ws = tmp.join("scratch");
        fs::create_dir_all(&ws).unwrap();
        let store = tmp.join("workspaces.json");

        let cfg = Config::default();
        let state = AppState::new_in(ws.clone(), vec![Buffer::empty()], &cfg);
        let hub = WorkspaceHub::open_startup(state, cfg, Some(store.clone()), false);
        assert_eq!(hub.open_order().len(), 1);
        assert!(!store.exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn quit_and_quit_all_and_write_quit_all_enforce_cross_workspace_dirty_and_live_session_guards()
    {
        let tmp = make_temp_dir("guards");
        let ws_a = tmp.join("alpha");
        let ws_b = tmp.join("beta");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();

        let file_a = ws_a.join("dirty.txt");
        fs::write(&file_a, "initial\n").unwrap();
        let buf_a = Buffer::from_file(&file_a).unwrap();

        let cfg = Config::default();
        let state_a = AppState::new_in(ws_a.clone(), vec![buf_a], &cfg);
        let mut hub = WorkspaceHub::from_single(state_a);

        // Dirty buffer in WS A.
        hub.active_mut()
            .dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        hub.active_mut().dispatch(Command::InsertChar('X'));
        hub.active_mut().dispatch(Command::ExitInsertMode);
        assert!(hub.active().is_dirty());

        // Switch to clean WS B.
        hub.add_and_switch(&ws_b).unwrap();
        assert!(!hub.active().is_dirty());

        // quit_all(false) must be blocked naming WS A and dirty.txt.
        let outcome = hub.quit_all(false);
        assert_eq!(outcome, DispatchOutcome::Continue);
        let msg = hub.active().message.as_ref().unwrap().text.clone();
        assert!(
            msg.contains("E37: Unsaved changes in workspace"),
            "msg={msg}"
        );
        assert!(msg.contains("alpha"), "msg={msg}");
        assert!(msg.contains("dirty.txt"), "msg={msg}");

        // write_quit_all() writes WS A's file and returns Quit.
        assert_eq!(hub.write_quit_all(), DispatchOutcome::Quit);
        let on_disk = fs::read_to_string(&file_a).unwrap();
        assert!(on_disk.starts_with("Xinitial"), "on_disk={on_disk:?}");

        // Re-dirty WS A, switch to WS B, and verify quit_all(true) forces quit.
        let id_a = hub.open_order()[0].clone();
        let id_b = hub.open_order()[1].clone();
        hub.switch_to_id(&id_a).unwrap();
        hub.active_mut()
            .dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        hub.active_mut().dispatch(Command::InsertChar('Y'));
        hub.active_mut().dispatch(Command::ExitInsertMode);
        hub.switch_to_id(&id_b).unwrap();
        assert_eq!(hub.quit_all(true), DispatchOutcome::Quit);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn poll_background_promotes_parked_attention_toast_to_global_toast_and_updates_urgent_count() {
        let tmp = make_temp_dir("poll");
        let ws_a = tmp.join("alpha");
        let ws_b = tmp.join("beta");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();

        let cfg = Config::default();
        let state_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(state_a);
        let id_a = hub.active_id().clone();

        let mut session = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        session.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=Approve command?\x07");
        hub.active_mut().attach_terminal_session(session, None);

        // Switch to WS B and poll background.
        hub.add_and_switch(&ws_b).unwrap();
        assert!(hub.poll_background());
        assert_eq!(hub.active().cross_workspace_urgent_count, 1);

        let gtoast = hub.global_toast().expect("expected global toast");
        assert_eq!(gtoast.workspace_id, id_a);
        assert_eq!(gtoast.workspace_name, "alpha");
        assert!(
            gtoast.toast.message.contains("Approve command"),
            "toast={:?}",
            gtoast.toast
        );

        hub.clear_global_toast();
        assert!(hub.global_toast().is_none());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_git_worktree_kind() {
        let tmp = make_temp_dir("worktree");
        let main_repo = tmp.join("main-repo");
        let wt_gitdir = main_repo.join(".git").join("worktrees").join("feat-x");
        let wt_dir = tmp.join("feat-x");
        fs::create_dir_all(&wt_gitdir).unwrap();
        fs::create_dir_all(&wt_dir).unwrap();
        fs::write(
            wt_dir.join(".git"),
            format!("gitdir: {}\n", wt_gitdir.display()),
        )
        .unwrap();

        let kind = detect_workspace_kind(&wt_dir);
        let expected_parent = fs::canonicalize(&main_repo).unwrap();
        assert_eq!(
            kind,
            WorkspaceKind::Worktree {
                parent_repo: expected_parent
            }
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn write_quit_all_propagates_parked_write_failure_to_active_message() {
        let tmp = make_temp_dir("wqa_err");
        let ws_a = tmp.join("alpha");
        let ws_b = tmp.join("beta");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();

        let sub_dir = ws_a.join("gone");
        fs::create_dir_all(&sub_dir).unwrap();
        let file_a = sub_dir.join("note.txt");
        fs::write(&file_a, "initial\n").unwrap();
        let buf_a = Buffer::from_file(&file_a).unwrap();

        let cfg = Config::default();
        let state_a = AppState::new_in(ws_a.clone(), vec![buf_a], &cfg);
        let mut hub = WorkspaceHub::from_single(state_a);

        // Make WS A dirty and remove its parent directory so WriteAll fails.
        hub.active_mut()
            .dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        hub.active_mut().dispatch(Command::InsertChar('Z'));
        hub.active_mut().dispatch(Command::ExitInsertMode);
        fs::remove_dir_all(&sub_dir).unwrap();

        // Switch to clean WS B and invoke write_quit_all().
        hub.add_and_switch(&ws_b).unwrap();
        let outcome = hub.write_quit_all();
        assert_eq!(outcome, DispatchOutcome::Continue);

        let msg = hub
            .active()
            .message
            .as_ref()
            .expect("expected error message on active workspace");
        assert_eq!(msg.kind, MessageKind::Error);
        assert!(msg.text.contains("alpha"), "msg={}", msg.text);
        assert!(msg.text.contains("note.txt"), "msg={}", msg.text);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn close_active_workspace_syncs_shared_state_to_next_workspace() {
        let tmp = make_temp_dir("close_sync");
        let ws_a = tmp.join("alpha");
        let ws_b = tmp.join("beta");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();

        let file_b = ws_b.join("b.txt");
        fs::write(&file_b, "closing_yank\n").unwrap();
        let buf_b = Buffer::from_file(&file_b).unwrap();

        let cfg = Config::default();
        let state_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(state_a);
        let id_a = hub.active_id().clone();

        hub.add_and_switch(&ws_b).unwrap();
        hub.active_mut().buffer = buf_b;

        hub.active_mut().theme_name = "tokyonight".to_string();
        hub.active_mut()
            .global_search_history
            .push("from_closed_ws".to_string());
        hub.active_mut().clipboard = "unnamedplus".to_string();
        hub.active_mut().dispatch(Command::ApplyOperator {
            op: Operator::Yank,
            target: OperatorTarget::Line,
            count: 1,
            register: None,
        });

        assert_eq!(hub.close_active_workspace(true), DispatchOutcome::Continue);
        assert_eq!(hub.active_id(), &id_a);
        assert_eq!(hub.active().theme_name, "tokyonight");
        assert_eq!(
            hub.active().global_search_history,
            vec!["from_closed_ws".to_string()]
        );
        assert_eq!(hub.active().clipboard, "unnamedplus");

        hub.active_mut().dispatch(Command::Paste {
            before: false,
            count: 1,
            register: None,
            move_cursor_after: false,
        });
        let text_a = hub
            .active()
            .buffer
            .slice_chars(0, hub.active().buffer.len_chars());
        assert!(text_a.contains("closing_yank"), "got: {text_a:?}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn workspace_hub_e2e_picker_ex_brackets_welcome_and_ex_quit_guards() {
        use crate::key::{KeyCode, KeyEvent, Modifiers};

        let ch = |c: char| KeyEvent::new(KeyCode::Char(c), Modifiers::NONE);
        let enter = KeyEvent::new(KeyCode::Enter, Modifiers::NONE);

        let send_text = |hub: &mut WorkspaceHub, s: &str| {
            let mut last = DispatchOutcome::Continue;
            for c in s.chars() {
                last = hub.handle_key(ch(c));
            }
            last
        };

        let tmp = make_temp_dir("e2e_task3");
        let ws1 = tmp.join("ws1");
        let ws2 = tmp.join("ws2");
        let ws3 = tmp.join("ws3");
        let ws4 = tmp.join("ws4");
        for d in [&ws1, &ws2, &ws3, &ws4] {
            fs::create_dir_all(d).unwrap();
        }
        let store_path = tmp.join("workspaces.json");
        let cfg = Config::default();

        // Pre-seed ws4 as a cold record in store
        let cold_rec = build_record(&ws4, None);
        let cold_id = cold_rec.id.clone();
        persist_records(&store_path, &[cold_rec]).unwrap();

        let state1 = AppState::new_in(ws1.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::open_startup(state1, cfg.clone(), Some(store_path), true);
        let id1 = hub.active_id().clone();
        let id2 = hub.add_and_switch(&ws2).unwrap();
        let id3 = hub.add_and_switch(&ws3).unwrap();
        hub.switch_to_id(&id1).unwrap();
        assert_eq!(hub.open_order(), &[id1.clone(), id2.clone(), id3.clone()]);

        // <Space>fw, type "ws4", press Enter -> activates cold ws4
        assert_eq!(hub.handle_key(ch(' ')), DispatchOutcome::Continue);
        assert_eq!(hub.handle_key(ch('f')), DispatchOutcome::Continue);
        assert_eq!(hub.handle_key(ch('w')), DispatchOutcome::Continue);
        assert_eq!(
            hub.active().picker().map(|p| p.kind()),
            Some(crate::picker::PickerKind::Workspaces)
        );
        send_text(&mut hub, "ws4");
        assert_eq!(hub.handle_key(enter), DispatchOutcome::Continue);
        assert_eq!(hub.active_id(), &cold_id);
        assert_eq!(
            hub.open_order(),
            &[id1.clone(), id2.clone(), id3.clone(), cold_id.clone()]
        );

        // ]w / [w cycles live open workspaces in stable open_order without ping-ponging
        send_text(&mut hub, "]w");
        assert_eq!(hub.active_id(), &id1);
        send_text(&mut hub, "]w");
        assert_eq!(hub.active_id(), &id2);
        send_text(&mut hub, "]w");
        assert_eq!(hub.active_id(), &id3);
        send_text(&mut hub, "]w");
        assert_eq!(hub.active_id(), &cold_id);
        send_text(&mut hub, "[w");
        assert_eq!(hub.active_id(), &id3);
        send_text(&mut hub, "]w");
        assert_eq!(hub.active_id(), &cold_id);

        // :ws close<Enter> -> closes ws4 and focuses remaining live workspace
        send_text(&mut hub, ":ws close");
        assert_eq!(hub.handle_key(enter), DispatchOutcome::Continue);
        assert!(!hub.open_order().contains(&cold_id));
        assert_eq!(hub.active_id(), &id3);

        // Dirty a buffer in ws2, switch to ws1, :qa<Enter> -> Continue with E37 naming ws2
        hub.switch_to_id(&id2).unwrap();
        let file2 = ws2.join("notes.txt");
        fs::write(&file2, "hello\n").unwrap();
        hub.active_mut().buffer = Buffer::from_file(&file2).unwrap();
        hub.active_mut().dispatch(Command::InsertChar('x'));
        assert!(hub.active().any_doc_dirty());

        hub.switch_to_id(&id1).unwrap();
        send_text(&mut hub, ":qa");
        assert_eq!(hub.handle_key(enter), DispatchOutcome::Continue);
        let msg = hub.active().message.as_ref().expect("E37 message");
        assert_eq!(msg.kind, MessageKind::Error);
        assert!(msg.text.contains("E37"), "got: {}", msg.text);
        assert!(msg.text.contains("ws2"), "got: {}", msg.text);
        assert!(
            msg.text
                .contains("<leader>fw to review or :qa! to override"),
            "got: {}",
            msg.text
        );

        // :qa!<Enter> -> Quit
        send_text(&mut hub, ":qa!");
        assert_eq!(hub.handle_key(enter), DispatchOutcome::Quit);

        // Welcome quick-open: on fresh startup state where show_welcome() == true,
        // pressing '2' opens recent workspace #2; after entering text (show_welcome() == false),
        // pressing '2' then 'j' moves down 2 lines.
        let fresh_state = AppState::new_in(ws1.clone(), vec![Buffer::empty()], &cfg);
        assert!(fresh_state.show_welcome());
        let mut hub2 = WorkspaceHub::from_single(fresh_state);
        hub2.add_and_switch(&ws2).unwrap();
        hub2.switch_to_id(&id1).unwrap();
        assert!(hub2.active().show_welcome());
        assert!(hub2.active().recent_workspaces_snapshot.len() >= 2);
        let expected_ws2 = hub2.active().recent_workspaces_snapshot[1].id.clone();
        assert_eq!(hub2.handle_key(ch('2')), DispatchOutcome::Continue);
        assert_eq!(hub2.active_id(), &expected_ws2);

        hub2.active_mut().buffer = Buffer::from_text("line0\nline1\nline2\nline3\n", None);
        hub2.active_mut().has_ever_edited = true;
        hub2.active_mut().cursor.line = 0;
        assert!(!hub2.active().show_welcome());
        assert_eq!(hub2.handle_key(ch('2')), DispatchOutcome::Continue);
        assert_eq!(hub2.handle_key(ch('j')), DispatchOutcome::Continue);
        assert_eq!(hub2.active().cursor.line, 2);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn save_and_quit_in_second_workspace_closes_only_active_and_preserves_parked_edits() {
        let tmp = make_temp_dir("wq_parked_guard");
        let ws1 = tmp.join("ws1");
        let ws2 = tmp.join("ws2");
        fs::create_dir_all(&ws1).unwrap();
        fs::create_dir_all(&ws2).unwrap();
        let file1 = ws1.join("a.txt");
        let file2 = ws2.join("b.txt");
        fs::write(&file1, "alpha\n").unwrap();
        fs::write(&file2, "beta\n").unwrap();

        let cfg = Config::default();
        let state1 = AppState::new_in(ws1.clone(), vec![Buffer::from_file(&file1).unwrap()], &cfg);
        let mut hub = WorkspaceHub::from_single(state1);
        let id1 = hub.active_id().clone();
        hub.active_mut().dispatch(Command::InsertChar('!'));
        assert!(hub.active().any_doc_dirty());

        let id2 = hub.add_and_switch(&ws2).unwrap();
        assert_eq!(hub.active_id(), &id2);
        hub.active_mut().buffer = Buffer::from_file(&file2).unwrap();
        hub.active_mut().dispatch(Command::InsertChar('X'));
        assert!(hub.active().any_doc_dirty());

        // :wq in WS 2 must save WS 2, close WS 2, and activate WS 1 (NOT quit vix).
        for c in ":wq".chars() {
            assert_eq!(
                hub.handle_key(KeyEvent::new(KeyCode::Char(c), Modifiers::NONE)),
                DispatchOutcome::Continue
            );
        }
        let enter = KeyEvent::new(KeyCode::Enter, Modifiers::NONE);
        assert_eq!(hub.handle_key(enter), DispatchOutcome::Continue);
        assert_eq!(hub.active_id(), &id1);
        assert!(hub.active().any_doc_dirty());
        assert_eq!(hub.open_order(), &[id1]);
        assert!(fs::read_to_string(&file2).unwrap().starts_with('X'));

        let _ = fs::remove_dir_all(&tmp);
    }

    fn init_git_repo(dir: &Path) {
        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .expect("git command");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run(&["init", "-b", "main"]);
        fs::write(dir.join("README.md"), "hello\n").unwrap();
        run(&["add", "README.md"]);
        run(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "init",
        ]);
    }

    #[test]
    fn symmetric_sidebar_switching_and_hl_cycling() {
        let tmp = make_temp_dir("sidebar_cycle");
        let repo = tmp.join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_git_repo(&repo);

        let cfg = Config::default();
        let state = AppState::new_in(repo.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(state);

        let ch = |c: char| KeyEvent::plain(KeyCode::Char(c));

        // <leader>w opens WorkspacesSidebar
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));
        assert_eq!(hub.active().sidebar, SidebarKind::Workspaces);
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);

        // <leader>e switches directly to Explorer without closing
        hub.handle_key(ch(' '));
        hub.handle_key(ch('e'));
        assert_eq!(hub.active().sidebar, SidebarKind::Files);
        assert_eq!(hub.active().mode, Mode::Explorer);
        assert!(hub.active().explorer.visible);

        // H cycles back to WorkspacesSidebar
        hub.handle_key(ch('H'));
        assert_eq!(hub.active().sidebar, SidebarKind::Workspaces);
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);

        // L cycles Workspaces -> Files -> Git -> Agents -> Workspaces
        hub.handle_key(ch('L'));
        assert_eq!(hub.active().sidebar, SidebarKind::Files);
        assert_eq!(hub.active().mode, Mode::Explorer);

        hub.handle_key(ch('L'));
        assert_eq!(hub.active().sidebar, SidebarKind::Git);
        assert_eq!(hub.active().mode, Mode::GitSidebar);

        hub.handle_key(ch('L'));
        assert_eq!(hub.active().sidebar, SidebarKind::Agents);
        assert_eq!(hub.active().mode, Mode::AgentsSidebar);

        hub.handle_key(ch('L'));
        assert_eq!(hub.active().sidebar, SidebarKind::Workspaces);
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);

        // Esc focuses editor while keeping Workspaces sidebar open
        hub.handle_key(KeyEvent::plain(KeyCode::Esc));
        assert_eq!(hub.active().sidebar, SidebarKind::Workspaces);
        assert_eq!(hub.active().mode, Mode::Normal);

        // Re-focus via <leader>w -> focuses Workspaces sidebar first, then closes on 2nd press
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));
        assert_eq!(hub.active().sidebar, SidebarKind::Workspaces);
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));
        assert_eq!(hub.active().sidebar, SidebarKind::None);
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));
        assert_eq!(hub.active().sidebar, SidebarKind::Workspaces);
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);

        // Ctrl+l focuses editor while keeping Workspaces sidebar open
        hub.handle_key(KeyEvent::new(KeyCode::Char('l'), Modifiers::CTRL));
        assert_eq!(hub.active().sidebar, SidebarKind::Workspaces);
        assert_eq!(hub.active().mode, Mode::Normal);

        // <leader>w focuses Workspaces sidebar when unfocused, then closes when focused
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));
        assert_eq!(hub.active().sidebar, SidebarKind::Workspaces);
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));
        assert_eq!(hub.active().sidebar, SidebarKind::None);
        assert_eq!(hub.active().mode, Mode::Normal);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn single_workspace_quit_with_cold_records_and_live_terminal_quits() {
        let tmp = make_temp_dir("single_ws_q_cold");
        let ws1 = tmp.join("ws1");
        let ws2 = tmp.join("ws2");
        fs::create_dir_all(&ws1).unwrap();
        fs::create_dir_all(&ws2).unwrap();
        let store = tmp.join("workspaces.json");
        let cold_rec = build_record(&ws2, None);
        persist_records(&store, &[cold_rec]).unwrap();

        let cfg = Config::default();
        let state1 = AppState::new_in(ws1.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::open_startup(state1, cfg, Some(store), true);
        assert_eq!(hub.parked_count(), 0);
        assert!(hub.records().len() >= 2);

        let term = crate::terminal_buf::TerminalSession::new_headless(
            80,
            24,
            "zsh",
            crate::terminal_buf::BufferKind::Terminal,
        );
        hub.active_mut().terminal = Some(term);
        assert!(hub.active().has_live_terminals());

        let outcome = hub.dispatch(Command::Quit { force: false });
        assert_eq!(outcome, DispatchOutcome::Quit);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sync_shared_state_recomputes_search_matches_in_destination_workspace() {
        let tmp = make_temp_dir("sync_search_recompute");
        let ws1 = tmp.join("ws1");
        let ws2 = tmp.join("ws2");
        fs::create_dir_all(&ws1).unwrap();
        fs::create_dir_all(&ws2).unwrap();

        let cfg = Config::default();
        let state1 = AppState::new_in(
            ws1.clone(),
            vec![Buffer::from_text("foo one\nbar two\n", None)],
            &cfg,
        );
        let mut hub = WorkspaceHub::from_single(state1);
        let id1 = hub.active_id().clone();
        let id2 = hub.add_and_switch(&ws2).unwrap();
        hub.active_mut().buffer = Buffer::from_text("alpha foo\nbeta foo\nbar end\n", None);
        {
            let active = hub.active_mut();
            active.search.query = "foo".to_string();
            active.search.highlighted = true;
            active.search.recompute_confirmed(&active.buffer);
            assert_eq!(active.search.matches.len(), 2);
        }

        // Search for "bar" in ws1, then switch back to ws2 and verify matches recomputed for "bar".
        hub.switch_to_id(&id1).unwrap();
        {
            let active = hub.active_mut();
            active.search.query = "bar".to_string();
            active.search.highlighted = true;
            active.search.recompute_confirmed(&active.buffer);
        }
        hub.switch_to_id(&id2).unwrap();
        assert_eq!(hub.active().search.query, "bar");
        assert_eq!(hub.active().search.matches.len(), 1);
        assert_eq!(hub.active().search.matches[0].line, 2);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn workspaces_sidebar_prompts_add_rename_pin_worktree_and_remove() {
        let tmp = make_temp_dir("sidebar_prompts");
        let repo = tmp.join("repo");
        let extra = tmp.join("extra_proj");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&extra).unwrap();
        init_git_repo(&repo);

        // Seed refs/remotes/origin/main so Tab can toggle Head <-> OriginMain
        let out = std::process::Command::new("git")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .arg("-C")
            .arg(&repo)
            .args(["update-ref", "refs/remotes/origin/main", "HEAD"])
            .output()
            .unwrap();
        assert!(out.status.success());

        let cfg = Config::default();
        let state = AppState::new_in(repo.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(state);
        let repo_id = hub.active_id().clone();

        let ch = |c: char| KeyEvent::plain(KeyCode::Char(c));
        let enter = KeyEvent::plain(KeyCode::Enter);
        let tab = KeyEvent::plain(KeyCode::Tab);
        let esc = KeyEvent::plain(KeyCode::Esc);
        let backspace = KeyEvent::plain(KeyCode::Backspace);

        // Open WorkspacesSidebar
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);

        // 'a' -> AddFolder prompt (has_modal_prompt == true)
        hub.handle_key(ch('a'));
        assert!(hub.active().has_modal_prompt());
        while !hub
            .active()
            .workspaces_sidebar
            .prompt
            .as_ref()
            .unwrap()
            .prompt
            .input()
            .is_empty()
        {
            hub.handle_key(backspace);
        }
        for c in extra.display().to_string().chars() {
            hub.handle_key(ch(c));
        }
        hub.handle_key(enter);
        assert!(!hub.active().has_modal_prompt());
        assert_eq!(hub.records().len(), 2);
        let extra_id = hub.active_id().clone();
        assert_ne!(extra_id, repo_id);

        // Re-open WorkspacesSidebar, rename extra_proj via 'r'
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));
        hub.active_mut().workspaces_sidebar.jump_top();
        // Ensure extra_id is selected
        if hub.active().workspaces_sidebar.selected_workspace_id() != Some(&extra_id) {
            hub.handle_key(ch('j'));
        }
        assert_eq!(
            hub.active().workspaces_sidebar.selected_workspace_id(),
            Some(&extra_id)
        );
        hub.handle_key(ch('r'));
        assert!(hub.active().has_modal_prompt());
        while !hub
            .active()
            .workspaces_sidebar
            .prompt
            .as_ref()
            .unwrap()
            .prompt
            .input()
            .is_empty()
        {
            hub.handle_key(backspace);
        }
        for c in "renamed-extra".chars() {
            hub.handle_key(ch(c));
        }
        hub.handle_key(enter);
        assert_eq!(
            hub.records()
                .iter()
                .find(|r| r.id == extra_id)
                .unwrap()
                .name,
            "renamed-extra"
        );

        // 'p' toggles pin on selected workspace
        hub.handle_key(ch('p'));
        assert!(
            hub.records()
                .iter()
                .find(|r| r.id == extra_id)
                .unwrap()
                .pinned
        );

        // Switch back to repo (still in WorkspacesSidebar from before we added extra)
        hub.switch_to_id(&repo_id).unwrap();
        if hub.active().mode != Mode::WorkspacesSidebar {
            hub.handle_key(ch(' '));
            hub.handle_key(ch('w'));
        }
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);

        // 'w' -> NewWorktree modal -> Tab toggles base_mode -> Ctrl+a creates & opens NewAgent prompt
        hub.handle_key(ch('w'));
        assert!(hub.active().has_modal_prompt());
        match &hub
            .active()
            .workspaces_sidebar
            .prompt
            .as_ref()
            .unwrap()
            .kind
        {
            crate::workspaces_sidebar::WorkspacesPromptKind::NewWorktree {
                base_mode,
                has_origin_main,
                ..
            } => {
                assert_eq!(*base_mode, crate::worktree::WorktreeBaseMode::Head);
                assert!(*has_origin_main);
            }
            other => panic!("expected NewWorktree prompt, got {other:?}"),
        }
        hub.handle_key(tab);
        match &hub
            .active()
            .workspaces_sidebar
            .prompt
            .as_ref()
            .unwrap()
            .kind
        {
            crate::workspaces_sidebar::WorkspacesPromptKind::NewWorktree { base_mode, .. } => {
                assert_eq!(*base_mode, crate::worktree::WorktreeBaseMode::OriginMain);
            }
            other => panic!("expected NewWorktree prompt, got {other:?}"),
        }
        for c in "feat/sidebar-wt".chars() {
            hub.handle_key(ch(c));
        }
        hub.handle_key(KeyEvent::new(KeyCode::Char('a'), Modifiers::CTRL));
        assert_eq!(hub.active().sidebar, SidebarKind::Agents);
        assert_eq!(hub.active().mode, Mode::AgentsSidebar);
        assert_eq!(
            hub.active().agents_panel.prompt.as_ref().map(|p| &p.kind),
            Some(&crate::agents_panel::AgentsPanelPromptKind::NewAgent)
        );
        let wt_id = hub.active_id().clone();
        let wt_path = hub
            .records()
            .iter()
            .find(|r| r.id == wt_id)
            .unwrap()
            .root_dir
            .clone();
        assert!(wt_path.is_dir());

        // Cancel NewAgent prompt and open WorkspacesSidebar
        hub.handle_key(esc);
        hub.handle_key(ch(' '));
        hub.handle_key(ch('w'));

        // Select extra_id and unregister via 'x' then 'u' (or 'y')
        hub.active_mut().workspaces_sidebar.jump_top();
        while hub.active().workspaces_sidebar.selected_workspace_id() != Some(&extra_id) {
            hub.handle_key(ch('j'));
        }
        hub.handle_key(ch('x'));
        assert!(hub.active().has_modal_prompt());
        hub.handle_key(ch('y'));
        assert!(hub.records().iter().all(|r| r.id != extra_id));
        assert!(extra.is_dir(), "unregister must keep local dir on disk");

        // Select wt_id and delete worktree via 'x' then 'D'
        hub.active_mut().workspaces_sidebar.jump_top();
        while hub.active().workspaces_sidebar.selected_workspace_id() != Some(&wt_id) {
            hub.handle_key(ch('j'));
        }
        hub.handle_key(ch('x'));
        assert!(hub.active().has_modal_prompt());
        hub.handle_key(ch('D'));
        assert!(hub.records().iter().all(|r| r.id != wt_id));
        assert!(!wt_path.exists(), "delete worktree should remove directory");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn global_inbox_open_rename_kill_and_urgent_jump_across_workspaces() {
        let tmp = make_temp_dir("global_inbox");
        let ws_a = tmp.join("alpha");
        let ws_b = tmp.join("beta");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();

        let cfg = Config::default();
        let state_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(state_a);
        let id_a = hub.active_id().clone();

        // Attach a working agent in WS A (gets DocId(1)).
        let mut sess_a = TerminalSession::new_headless(80, 24, "claude-a", BufferKind::Agent);
        sess_a.feed_bytes(b"\x1b]7501;state=working:msg=Compiling\x07");
        hub.active_mut().attach_terminal_session(sess_a, None);
        let doc_a = hub.active().active_doc;
        hub.active_mut().dispatch(Command::ExitTerminalMode);

        // Create WS B and attach a blocked agent in WS B (also gets DocId(1)!).
        let id_b = hub.add_and_switch(&ws_b).unwrap();
        let mut sess_b = TerminalSession::new_headless(80, 24, "claude-b", BufferKind::Agent);
        sess_b.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=Run tests?\x07");
        hub.active_mut().attach_terminal_session(sess_b, None);
        let doc_b = hub.active().active_doc;
        assert_eq!(doc_a, doc_b, "both workspaces should share the same DocId");

        // Switch back to WS A; poll background promotes WS B's toast to global_toast.
        hub.switch_to_id(&id_a).unwrap();
        let _ = hub.poll_background();
        assert_eq!(
            hub.global_toast().map(|t| &t.workspace_id),
            Some(&id_b),
            "expected global toast from parked WS B"
        );

        let ch = |c: char| KeyEvent::plain(KeyCode::Char(c));
        let enter = KeyEvent::plain(KeyCode::Enter);
        let tab = KeyEvent::plain(KeyCode::Tab);

        // Open Global Agent Inbox (<leader>a). Blocked session in WS B must be pinned first!
        hub.handle_key(ch(' '));
        hub.handle_key(ch('a'));
        assert_eq!(hub.active().mode, Mode::AgentsSidebar);
        assert_eq!(
            hub.active().agents_panel.scope,
            crate::agents_panel::InboxScope::AllWorkspaces
        );
        assert_eq!(hub.active().agents_panel.entries.len(), 2);
        assert_eq!(hub.active().agents_panel.entries[0].workspace_id, id_b);
        assert_eq!(hub.active().agents_panel.entries[0].doc_id, doc_b);
        assert!(!hub.active().agents_panel.entries[0].is_current_workspace);

        // Tab toggles scope to CurrentWorkspace and back.
        hub.handle_key(tab);
        assert_eq!(
            hub.active().agents_panel.scope,
            crate::agents_panel::InboxScope::CurrentWorkspace
        );
        assert_eq!(hub.active().agents_panel.entries.len(), 1);
        assert_eq!(hub.active().agents_panel.entries[0].workspace_id, id_a);

        hub.handle_key(tab);
        assert_eq!(
            hub.active().agents_panel.scope,
            crate::agents_panel::InboxScope::AllWorkspaces
        );
        assert_eq!(hub.active().agents_panel.entries.len(), 2);

        // Select WS B's blocked session (index 0) and rename it via 'r'.
        hub.active_mut().agents_panel.selected = 0;
        hub.handle_key(ch('r'));
        assert_eq!(
            hub.active().agents_panel.prompt.as_ref().map(|p| &p.kind),
            Some(&crate::agents_panel::AgentsPanelPromptKind::Rename {
                workspace_id: id_b.clone(),
                doc_id: doc_b,
            })
        );
        // Clear existing prompt input and type "beta-renamed"
        while !hub
            .active()
            .agents_panel
            .prompt
            .as_ref()
            .unwrap()
            .prompt
            .input()
            .is_empty()
        {
            hub.handle_key(KeyEvent::plain(KeyCode::Backspace));
        }
        for c in "beta-renamed".chars() {
            hub.handle_key(ch(c));
        }
        hub.handle_key(enter);

        // Verify ONLY parked WS B's session was renamed; active WS A's session is untouched!
        assert_eq!(
            hub.parked
                .get(&id_b)
                .unwrap()
                .terminal
                .as_ref()
                .unwrap()
                .meta
                .display_title(),
            "beta-renamed"
        );
        assert_eq!(
            hub.active().terminal.as_ref().unwrap().meta.display_title(),
            "claude-a"
        );

        // Enter on parked WS B's blocked session swaps workspace, focuses pane, clears attention & global_toast.
        hub.active_mut().agents_panel.selected = 0;
        assert_eq!(hub.active().agents_panel.entries[0].workspace_id, id_b);
        hub.handle_key(enter);
        assert_eq!(hub.active_id(), &id_b);
        assert_eq!(hub.active().active_doc, doc_b);
        assert!(!hub.active().terminal.as_ref().unwrap().meta.needs_attention);
        assert!(hub.global_toast().is_none());

        // Switch back to WS A, re-mark WS B's agent as blocked, and test ]a urgent jump from Normal mode.
        hub.active_mut().dispatch(Command::ExitTerminalMode);
        hub.switch_to_id(&id_a).unwrap();
        hub.active_mut().mode = Mode::Normal;
        hub.parked
            .get_mut(&id_b)
            .unwrap()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=Again?\x07");

        hub.handle_key(ch(']'));
        hub.handle_key(ch('a'));
        assert_eq!(
            hub.active_id(),
            &id_b,
            "]a should jump directly to blocked WS B"
        );
        assert_eq!(hub.active().active_doc, doc_b);

        // Now kill parked WS B's session from WS A's Agents sidebar ('x' -> 'y') and verify WS A's DocId(1) survives!
        hub.active_mut().dispatch(Command::ExitTerminalMode);
        hub.switch_to_id(&id_a).unwrap();
        // WS A was parked with sidebar == Agents, so close then reopen with <leader>a to focus it.
        if hub.active().sidebar == SidebarKind::Agents {
            hub.handle_key(ch(' '));
            hub.handle_key(ch('a'));
        }
        hub.handle_key(ch(' '));
        hub.handle_key(ch('a'));
        assert_eq!(hub.active().mode, Mode::AgentsSidebar);
        // Select WS B's session.
        let b_pos = hub
            .active()
            .agents_panel
            .entries
            .iter()
            .position(|e| e.workspace_id == id_b && e.doc_id == doc_b)
            .expect("WS B session should be in global inbox");
        hub.active_mut().agents_panel.selected = b_pos;
        hub.handle_key(ch('x'));
        hub.handle_key(ch('y'));
        assert!(
            hub.parked.get(&id_b).unwrap().terminal.is_none(),
            "parked WS B session should be killed"
        );
        assert!(
            hub.active().terminal.is_some(),
            "active WS A session must remain alive"
        );
        assert_eq!(
            hub.active().terminal.as_ref().unwrap().meta.display_title(),
            "claude-a"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bracket_prev_urgent_agent_cycles_in_reverse_across_workspaces() {
        let tmp = make_temp_dir("prev_urgent");
        let ws_a = tmp.join("alpha");
        let ws_b = tmp.join("beta");
        let ws_c = tmp.join("gamma");
        for d in [&ws_a, &ws_b, &ws_c] {
            fs::create_dir_all(d).unwrap();
        }

        let cfg = Config::default();
        let state_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(state_a);
        let id_a = hub.active_id().clone();

        // WS A: blocked agent
        let mut sess_a = TerminalSession::new_headless(80, 24, "claude-a", BufferKind::Agent);
        sess_a.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=A?\x07");
        hub.active_mut().attach_terminal_session(sess_a, None);
        hub.active_mut().dispatch(Command::ExitTerminalMode);

        // WS B: blocked agent
        let id_b = hub.add_and_switch(&ws_b).unwrap();
        let mut sess_b = TerminalSession::new_headless(80, 24, "claude-b", BufferKind::Agent);
        sess_b.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=B?\x07");
        hub.active_mut().attach_terminal_session(sess_b, None);
        hub.active_mut().dispatch(Command::ExitTerminalMode);

        // WS C: blocked agent
        let id_c = hub.add_and_switch(&ws_c).unwrap();
        let mut sess_c = TerminalSession::new_headless(80, 24, "claude-c", BufferKind::Agent);
        sess_c.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=C?\x07");
        hub.active_mut().attach_terminal_session(sess_c, None);
        hub.active_mut().dispatch(Command::ExitTerminalMode);

        // Starting on WS C (active -> sorted first among same-rank urgent agents),
        // `[a` wraps backward to WS B (alphabetically last non-current: alpha < beta).
        let ch = |c: char| KeyEvent::plain(KeyCode::Char(c));
        hub.active_mut().mode = Mode::Normal;
        hub.handle_key(ch('['));
        hub.handle_key(ch('a'));
        assert_eq!(
            hub.active_id(),
            &id_b,
            "[a from WS C should wrap backward to WS B"
        );

        // From WS B (now current), keep WS A and WS C blocked and jump backward again via command.
        hub.active_mut().dispatch(Command::ExitTerminalMode);
        hub.active_mut().mode = Mode::Normal;
        hub.parked
            .get_mut(&id_c)
            .unwrap()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=C2?\x07");
        hub.parked
            .get_mut(&id_a)
            .unwrap()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=A2?\x07");
        hub.active_mut()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=B2?\x07");

        // Workspace-independent cyclic order across all 3 blocked workspaces:
        // verify forward (]a) visits all 3 distinct workspaces before wrapping.
        hub.active_mut().dispatch(Command::ExitTerminalMode);
        hub.active_mut().mode = Mode::Normal;
        hub.parked
            .get_mut(&id_c)
            .unwrap()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=C2?\x07");
        hub.parked
            .get_mut(&id_a)
            .unwrap()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=A2?\x07");
        hub.active_mut()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=B2?\x07");

        let start = hub.active_id().clone();
        let mut visited_fwd = vec![start.clone()];
        for _ in 0..2 {
            hub.active_mut().dispatch(Command::ExitTerminalMode);
            hub.dispatch(Command::JumpUrgentAgent { next: true });
            visited_fwd.push(hub.active_id().clone());
        }
        let distinct_fwd: std::collections::BTreeSet<_> = visited_fwd.iter().collect();
        assert_eq!(
            distinct_fwd.len(),
            3,
            "]a must visit all 3 blocked workspaces without ping-ponging: {visited_fwd:?}"
        );
        // One more ]a wraps back to start.
        hub.active_mut().dispatch(Command::ExitTerminalMode);
        hub.dispatch(Command::JumpUrgentAgent { next: true });
        assert_eq!(hub.active_id(), &start);

        // Reverse ([a) visits all 3 distinct workspaces in reverse before wrapping.
        let mut visited_rev = vec![start.clone()];
        for _ in 0..2 {
            hub.active_mut().dispatch(Command::ExitTerminalMode);
            hub.dispatch(Command::JumpUrgentAgent { next: false });
            visited_rev.push(hub.active_id().clone());
        }
        let distinct_rev: std::collections::BTreeSet<_> = visited_rev.iter().collect();
        assert_eq!(
            distinct_rev.len(),
            3,
            "[a must visit all 3 blocked workspaces in reverse: {visited_rev:?}"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn unregister_parked_workspace_with_unsaved_buffer_prompts_before_dropping() {
        let tmp = make_temp_dir("unregister-dirty-prompt");
        let dir_a = tmp.join("alpha");
        let dir_b = tmp.join("beta");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();

        let state_a = AppState::new_in(dir_a.clone(), vec![Buffer::empty()], &Config::default());
        let mut hub = WorkspaceHub::from_single(state_a);
        let id_b = hub.add_and_switch(&dir_b).unwrap();
        hub.active_mut()
            .dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        hub.active_mut().dispatch(Command::InsertChar('X'));
        hub.active_mut().dispatch(Command::ExitInsertMode);
        assert!(hub.active().any_doc_dirty());

        // Switch back to alpha so beta is parked with unsaved edits.
        let id_a = hub
            .records()
            .iter()
            .find(|r| r.id != id_b)
            .unwrap()
            .id
            .clone();
        hub.switch_to_id(&id_a).unwrap();

        // Attempting non-forced removal of parked beta must install a force-warning prompt.
        hub.active_mut().pending_workspace_action =
            Some(PendingWorkspaceAction::RemoveLocalWorkspace {
                id: id_b.clone(),
                force: false,
            });
        hub.flush_pending_workspace_action();

        assert!(
            hub.records().iter().any(|r| r.id == id_b),
            "parked dirty workspace must not be dropped without confirmation"
        );
        assert_eq!(hub.active().mode, Mode::WorkspacesSidebar);
        assert!(matches!(
            hub.active().workspaces_sidebar.prompt.as_ref().map(|p| &p.kind),
            Some(crate::workspaces_sidebar::WorkspacesPromptKind::ConfirmRemoveLocal {
                id,
                force_warning: Some(_),
                ..
            }) if id == &id_b
        ));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn remove_worktree_refuses_when_only_other_record_is_missing_cold_path() {
        let tmp = make_temp_dir("wt-missing-cold-fallback");
        let repo = tmp.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let git_cmd = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{:?} failed", args);
        };
        git_cmd(&repo, &["init", "-b", "main"]);
        fs::write(repo.join("README.md"), "hi\n").unwrap();
        git_cmd(&repo, &["add", "README.md"]);
        git_cmd(
            &repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "init",
            ],
        );

        let canon_repo = fs::canonicalize(&repo).unwrap();
        let state = AppState::new_in(
            canon_repo.clone(),
            vec![Buffer::empty()],
            &Config::default(),
        );
        let mut hub = WorkspaceHub::from_single(state);
        let wt_id = hub
            .create_worktree_and_switch(&canon_repo, "feat/cold-guard", None, false)
            .expect("create worktree");
        let wt_path = hub.active().root_dir.clone();

        // Replace all other records with a missing cold workspace path.
        let missing_dir = tmp.join("does-not-exist");
        let wt_rec = hub
            .records()
            .iter()
            .find(|r| r.id == wt_id)
            .cloned()
            .unwrap();
        hub.parked.clear();
        hub.open_order = vec![wt_id.clone()];
        hub.records = vec![
            wt_rec,
            WorkspaceRecord {
                id: WorkspaceId("ws_missing0".to_string()),
                name: "missing".to_string(),
                root_dir: missing_dir,
                kind: WorkspaceKind::Local,
                branch_hint: None,
                pinned: false,
                last_opened_unix: 0,
            },
        ];

        let err = hub
            .remove_worktree_workspace(&wt_id, &wt_path, true)
            .expect_err("must refuse deleting active worktree when only fallback is missing");
        assert!(
            err.to_ascii_lowercase().contains("available"),
            "unexpected error: {err}"
        );
        assert!(
            wt_path.is_dir(),
            "worktree directory must NOT be deleted when fallback cannot be switched to"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn poll_background_preserves_all_workspaces_inbox_entries_when_active_emits_output() {
        let tmp = make_temp_dir("poll-bg-global-inbox");
        let dir_a = tmp.join("alpha");
        let dir_b = tmp.join("beta");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();

        let state_a = AppState::new_in(dir_a.clone(), vec![Buffer::empty()], &Config::default());
        let mut hub = WorkspaceHub::from_single(state_a);
        let id_a = hub.active_id().clone();
        let mut sess_a = TerminalSession::new_headless(80, 24, "agent-a", BufferKind::Agent);
        sess_a.feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=A?\x07");
        hub.active_mut().attach_terminal_session(sess_a, None);

        let _id_b = hub.add_and_switch(&dir_b).unwrap();
        let mut sess_b = TerminalSession::new_headless(80, 24, "agent-b", BufferKind::Agent);
        sess_b.feed_bytes(b"\x1b]7501;state=working:msg=B\x07");
        hub.active_mut().attach_terminal_session(sess_b, None);
        hub.active_mut().sidebar = SidebarKind::Agents;
        hub.active_mut().agents_panel.scope = crate::agents_panel::InboxScope::AllWorkspaces;
        hub.rebuild_global_inbox();
        assert!(
            hub.active()
                .agents_panel
                .entries
                .iter()
                .any(|e| e.workspace_id == id_a),
            "expected parked workspace A entry before poll"
        );

        // Simulate active terminal requesting a refresh (as poll_terminals_inner/RenameSession do).
        hub.active_mut().pending_workspace_action =
            Some(PendingWorkspaceAction::AgentsRefreshGlobalInbox);
        hub.active_mut()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"hello\r\n");
        let _ = hub.poll_background();

        assert!(
            hub.active()
                .agents_panel
                .entries
                .iter()
                .any(|e| e.workspace_id == id_a),
            "poll_background must preserve parked workspace A entry in AllWorkspaces inbox"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn workspaces_sidebar_preserves_registration_order_across_switches_and_cap_eviction() {
        let tmp = make_temp_dir("sidebar_stable_order");
        let dir_a = tmp.join("ws_alpha");
        let dir_b = tmp.join("ws_beta");
        let dir_c = tmp.join("ws_gamma");
        for d in [&dir_a, &dir_b, &dir_c] {
            fs::create_dir_all(d).unwrap();
        }
        let cfg = Config::default();
        let initial = AppState::new_in(dir_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(initial);
        let id_a = hub.active_id().clone();
        let id_b = hub.add_and_switch(&dir_b).unwrap();
        let id_c = hub.add_and_switch(&dir_c).unwrap();

        // Set deterministic timestamps where gamma > beta > alpha.
        for (id, ts) in [(&id_a, 100u64), (&id_b, 200u64), (&id_c, 300u64)] {
            if let Some(rec) = hub.records.iter_mut().find(|r| &r.id == id) {
                rec.last_opened_unix = ts;
            }
        }
        // Switch between gamma and beta so MRU updates.
        hub.switch_to_id(&id_c).unwrap();
        hub.switch_to_id(&id_b).unwrap();
        if let Some(rec) = hub.records.iter_mut().find(|r| r.id == id_c) {
            rec.last_opened_unix = 500;
        }
        if let Some(rec) = hub.records.iter_mut().find(|r| r.id == id_b) {
            rec.last_opened_unix = 400;
        }
        hub.sync_active_ui_snapshot();

        let sidebar_ids = |h: &WorkspaceHub| -> Vec<WorkspaceId> {
            h.active()
                .workspaces_sidebar
                .rows
                .iter()
                .filter_map(|r| r.workspace_id().cloned())
                .collect()
        };

        // Sidebar rows MUST stay in registration order [alpha, beta, gamma].
        assert_eq!(
            sidebar_ids(&hub),
            vec![id_a.clone(), id_b.clone(), id_c.clone()]
        );

        // Pinning gamma puts it first, preserving relative order of unpinned [alpha, beta].
        hub.toggle_pin_workspace(&id_c).unwrap();
        assert_eq!(
            sidebar_ids(&hub),
            vec![id_c.clone(), id_a.clone(), id_b.clone()]
        );

        // Unpin gamma and verify <leader>fw picker still orders MRU first within unpinned tier
        // (active beta is tier 1; unpinned gamma (ts=500) precedes alpha (ts=100)).
        hub.toggle_pin_workspace(&id_c).unwrap();
        assert_eq!(
            sidebar_ids(&hub),
            vec![id_a.clone(), id_b.clone(), id_c.clone()]
        );
        let picker_names: Vec<&str> = hub
            .active()
            .workspace_picker_entries
            .iter()
            .map(|item| item.label.split_whitespace().next().unwrap_or(""))
            .collect();
        assert_eq!(picker_names, vec!["ws_beta", "ws_gamma", "ws_alpha"]);

        // Welcome screen recent list also remains MRU ordered (gamma 500, beta 400, alpha 100).
        let recent_ids: Vec<WorkspaceId> = hub
            .active()
            .recent_workspaces_snapshot
            .iter()
            .map(|e| e.id.clone())
            .collect();
        assert_eq!(recent_ids, vec![id_c.clone(), id_b.clone(), id_a.clone()]);

        // Verify cap_records over MAX_UNPINNED_RECORDS + 3 evicts only the oldest cold unpinned
        // entries without shuffling surviving slots.
        let mut records = Vec::new();
        let open_id = WorkspaceId("ws_open".to_string());
        records.push(WorkspaceRecord {
            id: open_id.clone(),
            name: "open".to_string(),
            root_dir: PathBuf::from("/tmp/open"),
            kind: WorkspaceKind::Local,
            branch_hint: None,
            pinned: false,
            last_opened_unix: 1,
        });
        let total_cold = MAX_UNPINNED_RECORDS + 3;
        for i in 0..total_cold {
            // Deliberately non-monotonic timestamps: i == 0, 1, 2 are oldest (ts 10, 11, 12)
            // and the rest have shuffled timestamps > 100 so sorting would reorder them.
            let ts = match i {
                0 => 10,
                1 => 11,
                2 => 12,
                _ => 1000 - (i as u64) * 7,
            };
            records.push(WorkspaceRecord {
                id: WorkspaceId(format!("ws_{i:02}")),
                name: format!("repo_{i:02}"),
                root_dir: PathBuf::from(format!("/tmp/repo_{i:02}")),
                kind: WorkspaceKind::Local,
                branch_hint: None,
                pinned: false,
                last_opened_unix: ts,
            });
        }
        let expected_surviving: Vec<String> = std::iter::once("ws_open".to_string())
            .chain((3..total_cold).map(|i| format!("ws_{i:02}")))
            .collect();
        cap_records(&mut records, std::slice::from_ref(&open_id));
        let actual_ids: Vec<String> = records.into_iter().map(|r| r.id.0).collect();
        assert_eq!(actual_ids, expected_surviving);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cross_tab_agent_session_jump_switches_to_owning_tab_and_focuses_pane() {
        use crate::layout_tree::SplitAxis;
        use crate::terminal_buf::{BufferKind, TerminalSession};

        let tmp = make_temp_dir("cross_tab_agent_jump");
        let dir_a = tmp.join("ws_a");
        let dir_b = tmp.join("ws_b");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        let file_a = dir_a.join("a.rs");
        fs::write(&file_a, "fn a() {}\n").unwrap();

        let cfg = Config::default();
        let (buf_a, _) = Buffer::open_or_new(&file_a).unwrap();
        let initial = AppState::new_in(dir_a.clone(), vec![buf_a], &cfg);
        let mut hub = WorkspaceHub::from_single(initial);
        let ws_a = hub.active_id().clone();

        // In Workspace A: Tab 2 hosts a headless Agent + a zoomed sibling file split; Tab 3 has 2 splits.
        let mut agent = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        agent.meta.title = Some("reviewer".to_string());
        let (_tab2_id, agent_doc) = hub.active_mut().attach_terminal_session_in_new_tab(agent);
        let agent_pane = hub.active().active_pane;
        hub.dispatch(Command::SplitPane {
            axis: SplitAxis::Vertical,
            path: Some(file_a.clone()),
        });
        hub.dispatch(Command::ToggleZoomPane);
        assert!(hub.active().is_active_pane_zoomed());

        hub.dispatch(Command::TabNew { path: None });
        hub.dispatch(Command::SplitPane {
            axis: SplitAxis::Horizontal,
            path: None,
        });
        assert_eq!(hub.active().tab_count(), 3);
        assert_eq!(hub.active().active_tab_index(), 3);
        assert_eq!(hub.active().pane_count(), 2);

        // Switch to Workspace B.
        let _ws_b = hub.add_and_switch(&dir_b).unwrap();
        assert_ne!(hub.active_id(), &ws_a);

        // Mark Workspace A's agent as Blocked + needs_attention while parked.
        hub.parked
            .get_mut(&ws_a)
            .unwrap()
            .other_docs
            .get_mut(&agent_doc)
            .unwrap()
            .terminal
            .as_mut()
            .unwrap()
            .feed_bytes(b"\x1b]7501;state=blocked:kind=permission:msg=Approve?\x07");

        // JumpUrgentAgent switches to Workspace A, activates Tab 2, unzooms it, and focuses agent_pane.
        hub.dispatch(Command::JumpUrgentAgent { next: true });
        assert_eq!(hub.active_id(), &ws_a);
        assert_eq!(hub.active().active_tab_index(), 2);
        assert_eq!(hub.active().active_pane, agent_pane);
        assert_eq!(hub.active().active_doc, agent_doc);
        assert!(!hub.active().is_active_pane_zoomed());
        assert_eq!(hub.active().tab_summaries()[2].pane_count, 2);

        // Also verify direct jump_to_session from Tab 3 jumps back to Tab 2's agent_pane.
        hub.dispatch(Command::SelectTabByIndex(3));
        assert_eq!(hub.active().active_tab_index(), 3);
        hub.jump_to_session(&ws_a, agent_doc).unwrap();
        assert_eq!(hub.active().active_tab_index(), 2);
        assert_eq!(hub.active().active_pane, agent_pane);
        assert_eq!(hub.active().tab_summaries()[2].pane_count, 2);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn workspace_hub_startup_switch_single_file_isolation_and_unregister_cleanup() {
        use crate::layout_persistence::layout_file_path_for_store;
        use crate::layout_tree::{SplitAxis, SplitNode};

        let tmp = make_temp_dir("hub_layout_persist");
        let ws_a = tmp.join("ws_alpha");
        let ws_b = tmp.join("ws_beta");
        fs::create_dir_all(ws_a.join("src")).unwrap();
        fs::create_dir_all(ws_b.join("src")).unwrap();
        let file_a1 = ws_a.join("src").join("one.rs");
        let file_a2 = ws_a.join("src").join("two.rs");
        let only_rs = ws_a.join("src").join("only.rs");
        let file_b1 = ws_b.join("src").join("lib.rs");
        fs::write(&file_a1, "fn one() {}\n").unwrap();
        fs::write(&file_a2, "fn two() {}\n").unwrap();
        fs::write(&only_rs, "fn only() {}\n").unwrap();
        fs::write(&file_b1, "pub fn b() {}\n").unwrap();

        let store_path = tmp.join("state").join("workspaces.json");
        let cfg = Config::default();

        // Session 1: open_startup on ws_a, create 2 Task Tabs + vertical split (ratio adjusted via ResizePane),
        // switch to ws_b (create 3 Task Tabs), dispatch QuitAll { force: true }.
        let init_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub1 =
            WorkspaceHub::open_startup(init_a, cfg.clone(), Some(store_path.clone()), true);
        let id_a = hub1.active_id().clone();

        hub1.dispatch(Command::OpenFile {
            path: file_a1.clone(),
            force: false,
        });
        hub1.dispatch(Command::SplitPane {
            axis: SplitAxis::Vertical,
            path: Some(file_a2.clone()),
        });
        hub1.dispatch(Command::ResizePane {
            axis: SplitAxis::Vertical,
            grow: true,
            steps: 1,
        });
        let saved_ratio_a = match &hub1.active().layout {
            SplitNode::Split {
                axis: SplitAxis::Vertical,
                ratio,
                ..
            } => *ratio,
            other => panic!("expected vertical split in ws_a Tab 1, got {other:?}"),
        };
        assert!((saved_ratio_a - 0.45).abs() < 1e-5);
        hub1.dispatch(Command::TabNew { path: None });
        assert_eq!(hub1.active().tab_count(), 2);

        let id_b = hub1.add_and_switch(&ws_b).unwrap();
        hub1.dispatch(Command::OpenFile {
            path: file_b1.clone(),
            force: false,
        });
        hub1.dispatch(Command::TabNew { path: None });
        hub1.dispatch(Command::TabNew { path: None });
        assert_eq!(hub1.active().tab_count(), 3);

        let out_qa = hub1.dispatch(Command::QuitAll { force: true });
        assert_eq!(out_qa, DispatchOutcome::Quit);

        let layout_path_a = layout_file_path_for_store(&store_path, &id_a);
        let layout_path_b = layout_file_path_for_store(&store_path, &id_b);
        assert!(
            layout_path_a.is_file(),
            "layouts/<id_a>.json must exist after QuitAll"
        );
        assert!(
            layout_path_b.is_file(),
            "layouts/<id_b>.json must exist after QuitAll"
        );
        let saved_json_a_before = fs::read_to_string(&layout_path_a).unwrap();

        // Session 2: single-file launch (`vix src/only.rs` with single_file_launch = true) in ws_a.
        // Must NOT load ws_a's 2-tab layout, and quitting must NOT overwrite layouts/<id_a>.json!
        let (only_buf, _) = Buffer::open_or_new(&only_rs).unwrap();
        let mut single_state = AppState::new_in(ws_a.clone(), vec![only_buf], &cfg);
        single_state.single_file_launch = true;
        single_state.tabline = false;
        let mut hub2 =
            WorkspaceHub::open_startup(single_state, cfg.clone(), Some(store_path.clone()), true);
        assert_eq!(hub2.active().tab_count(), 1);
        assert!(!hub2.active().tabline);
        assert_eq!(
            hub2.active()
                .buffer
                .path()
                .and_then(|p| fs::canonicalize(p).ok()),
            Some(fs::canonicalize(&only_rs).unwrap())
        );
        let out_q = hub2.dispatch(Command::Quit { force: false });
        assert_eq!(out_q, DispatchOutcome::Quit);
        assert_eq!(
            fs::read_to_string(&layout_path_a).unwrap(),
            saved_json_a_before,
            "single_file_launch quit must NOT overwrite existing layouts/<id_a>.json"
        );

        // Also verify editing + `:wq` (`SaveAndQuit`) in single_file_launch mode never clobbers layouts/<id_a>.json!
        let (only_buf2, _) = Buffer::open_or_new(&only_rs).unwrap();
        let mut single_wq = AppState::new_in(ws_a.clone(), vec![only_buf2], &cfg);
        single_wq.single_file_launch = true;
        single_wq.tabline = false;
        let mut hub2_wq =
            WorkspaceHub::open_startup(single_wq, cfg.clone(), Some(store_path.clone()), true);
        hub2_wq
            .active_mut()
            .dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        hub2_wq.active_mut().dispatch(Command::InsertChar('/'));
        hub2_wq.active_mut().dispatch(Command::InsertChar('/'));
        hub2_wq.active_mut().dispatch(Command::ExitInsertMode);
        let out_wq = hub2_wq.dispatch(Command::SaveAndQuit { path: None });
        assert_eq!(out_wq, DispatchOutcome::Quit);
        assert_eq!(
            fs::read_to_string(&layout_path_a).unwrap(),
            saved_json_a_before,
            "single_file_launch :wq must NOT overwrite existing layouts/<id_a>.json"
        );

        // Session 3: normal `vix` launch in ws_a restores 2 Task Tabs + split ratio,
        // cold-switching to ws_b restores 3 Task Tabs, and unregister_workspace(&id_b) deletes layouts/<id_b>.json!
        let normal_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub3 =
            WorkspaceHub::open_startup(normal_a, cfg.clone(), Some(store_path.clone()), true);
        assert_eq!(hub3.active().tab_count(), 2);
        hub3.dispatch(Command::SelectTabByIndex(1));
        let restored_ratio_a = match &hub3.active().layout {
            SplitNode::Split {
                axis: SplitAxis::Vertical,
                ratio,
                ..
            } => *ratio,
            other => panic!("expected restored vertical split in ws_a Tab 1, got {other:?}"),
        };
        assert!((restored_ratio_a - saved_ratio_a).abs() < 1e-5);

        // Also verify `vix .` (Explorer visible on startup) restores tabs while preserving Explorer open!
        let mut dir_state = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        dir_state.open_explorer_at(fs::canonicalize(&ws_a).unwrap());
        let hub_dir =
            WorkspaceHub::open_startup(dir_state, cfg.clone(), Some(store_path.clone()), true);
        assert_eq!(hub_dir.active().tab_count(), 2);
        assert!(hub_dir.active().explorer.visible);
        assert_eq!(hub_dir.active().sidebar, SidebarKind::Files);

        // Cold-switch to ws_b restores ws_b's 3 Task Tabs.
        hub3.switch_to_id(&id_b).unwrap();
        assert_eq!(hub3.active().tab_count(), 3);

        // Unregister ws_b deletes layouts/<id_b>.json and switches back to ws_a.
        hub3.unregister_workspace(&id_b).unwrap();
        assert_eq!(hub3.active_id(), &id_a);
        assert!(
            !layout_path_b.exists(),
            "unregister_workspace must delete layouts/<id_b>.json"
        );

        // Corrupt layouts/<id_a>.json on startup surfaces MessageKind::Error and keeps clean 1-tab workspace.
        fs::write(&layout_path_a, "{broken json").unwrap();
        let corrupt_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let hub_corrupt =
            WorkspaceHub::open_startup(corrupt_a, cfg.clone(), Some(store_path.clone()), true);
        assert_eq!(hub_corrupt.active().tab_count(), 1);
        assert!(
            hub_corrupt
                .active()
                .message
                .as_ref()
                .is_some_and(|m| m.kind == MessageKind::Error)
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn failed_layout_load_preserves_saved_layout_across_quit_and_switch() {
        let tmp = make_temp_dir("layout_load_failed_preserved");
        let ws_a = tmp.join("ws_a");
        let ws_b = tmp.join("ws_b");
        let ws_c = tmp.join("ws_c");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();
        fs::create_dir_all(&ws_c).unwrap();

        let store_path = tmp.join("state").join("workspaces.json");
        let cfg = Config::default();

        // Register ws_a and ws_b in workspaces.json first.
        let init_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut seed_hub =
            WorkspaceHub::open_startup(init_a, cfg.clone(), Some(store_path.clone()), true);
        let id_a = seed_hub.active_id().clone();
        let id_b = seed_hub.add_and_switch(&ws_b).unwrap();
        drop(seed_hub);

        let layout_path_a =
            crate::layout_persistence::layout_file_path_for_store(&store_path, &id_a);
        let layout_path_b =
            crate::layout_persistence::layout_file_path_for_store(&store_path, &id_b);
        fs::create_dir_all(layout_path_a.parent().unwrap()).unwrap();

        let v99_bytes = r#"{"version": 99, "active_tab": 0, "tabs": [{"future_field": true}]}"#;
        let corrupt_bytes = "{corrupt json that must not be overwritten";
        fs::write(&layout_path_a, v99_bytes).unwrap();
        fs::write(&layout_path_b, corrupt_bytes).unwrap();

        // Startup on ws_a hits unsupported version 99 -> surfaces warning.
        let start_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub =
            WorkspaceHub::open_startup(start_a, cfg.clone(), Some(store_path.clone()), true);
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.kind == MessageKind::Error && m.text.contains("99"))
        );

        // Add fresh ws_c (no layout file yet -> Ok(None)) and open a 2nd tab; switching away from ws_a
        // must NOT overwrite layouts/<id_a>.json!
        let id_c = hub.add_and_switch(&ws_c).unwrap();
        assert_eq!(
            fs::read_to_string(&layout_path_a).unwrap(),
            v99_bytes,
            "switching away from ws_a after version-99 load failure must preserve layouts/<id_a>.json"
        );
        hub.dispatch(Command::TabNew { path: None });
        assert_eq!(hub.active().tab_count(), 2);

        // Cold-switch to ws_b: saves ws_c's 2 tabs normally, fails to load ws_b's corrupt JSON with warning.
        hub.switch_to_id(&id_b).unwrap();
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.kind == MessageKind::Error && m.text.contains("Corrupt"))
        );

        // Quit all: must NOT overwrite ws_a or ws_b, while ws_c's new layout file IS saved!
        let out = hub.dispatch(Command::QuitAll { force: true });
        assert_eq!(out, DispatchOutcome::Quit);
        assert_eq!(
            fs::read_to_string(&layout_path_a).unwrap(),
            v99_bytes,
            "quitting after version-99 load failure must preserve layouts/<id_a>.json"
        );
        assert_eq!(
            fs::read_to_string(&layout_path_b).unwrap(),
            corrupt_bytes,
            "quitting after corrupt JSON cold-switch must preserve layouts/<id_b>.json"
        );
        let saved_c = crate::layout_persistence::load_workspace_layout(&store_path, &id_c)
            .expect("ws_c layout loads cleanly")
            .expect("brand-new Ok(None) workspace ws_c must persist its layout");
        assert_eq!(saved_c.tabs.len(), 2);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn layout_save_failure_propagates_on_workspace_close_park_and_save_all() {
        let tmp = make_temp_dir("layout_save_failure");
        let ws_a = tmp.join("ws_a");
        let ws_b = tmp.join("ws_b");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();

        let store_path = tmp.join("state").join("workspaces.json");
        let cfg = Config::default();

        let init_a = AppState::new_in(ws_a.clone(), vec![Buffer::empty()], &cfg);
        let mut hub =
            WorkspaceHub::open_startup(init_a, cfg.clone(), Some(store_path.clone()), true);
        let id_a = hub.active_id().clone();
        let id_b = hub.add_and_switch(&ws_b).unwrap();
        assert_eq!(hub.active_id(), &id_b);

        // Replace `<store_dir>/layouts` directory with a regular file so `create_dir_all` fails
        // deterministically on every POSIX user (including root).
        let layouts_blocker = store_path.parent().unwrap().join("layouts");
        let _ = fs::remove_dir_all(&layouts_blocker);
        fs::write(&layouts_blocker, "not-a-directory").unwrap();

        // 1. save_all_layouts() returns Err(...) AND sets MessageKind::Error on active workspace.
        hub.active_mut().message = None;
        let save_all_err = hub
            .save_all_layouts()
            .expect_err("regular file at layouts/ must fail save_all_layouts");
        assert!(!save_all_err.is_empty());
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.kind == MessageKind::Error)
        );

        // 2. Parking active workspace with a live session (`:q`) preserves outgoing save error
        // instead of overwriting it with "Parked workspace ...".
        let live_term = crate::terminal_buf::TerminalSession::new_headless(
            80,
            24,
            "sh",
            crate::terminal_buf::BufferKind::Terminal,
        );
        hub.active_mut().attach_terminal_session(live_term, None);
        hub.active_mut().dispatch(Command::ExitTerminalMode);
        hub.active_mut().message = None;
        let out_park = hub.dispatch(Command::Quit { force: false });
        assert_eq!(out_park, DispatchOutcome::Continue);
        assert_eq!(hub.active_id(), &id_a);
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.kind == MessageKind::Error),
            "parking workspace when outgoing layout save fails must preserve MessageKind::Error, got: {:?}",
            hub.active().message
        );

        // 3. close_active_workspace preserves MessageKind::Error on the surviving active workspace.
        hub.active_mut().message = None;
        let out_close = hub.close_active_workspace(true);
        assert_eq!(out_close, DispatchOutcome::Continue);
        assert_eq!(hub.active_id(), &id_b);
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.kind == MessageKind::Error),
            "close_active_workspace must propagate outgoing layout save failure onto surviving workspace, got: {:?}",
            hub.active().message
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn leader_big_d_and_ex_detach_kill_server_commands_route_cleanly_in_standalone_and_daemon_modes()
     {
        use crate::command::{ExCommand, parse_ex_command};
        use crate::daemon::DAEMON_PROTOCOL_VERSION;
        use crate::key::{KeyCode, KeyEvent, KeyMapper, Mode, Modifiers};

        let tmp = make_temp_dir("daemon_cmds");
        let ws = tmp.join("repo");
        fs::create_dir_all(&ws).unwrap();

        // 1. Ex parser coverage for :detach / :det and :kill-server[!] / :killserver[!]
        assert_eq!(parse_ex_command("detach"), Ok(ExCommand::Detach));
        assert_eq!(parse_ex_command("det"), Ok(ExCommand::Detach));
        assert!(parse_ex_command("detach extra").is_err());
        assert_eq!(
            parse_ex_command("kill-server"),
            Ok(ExCommand::KillServer { force: false })
        );
        assert_eq!(
            parse_ex_command("killserver"),
            Ok(ExCommand::KillServer { force: false })
        );
        assert_eq!(
            parse_ex_command("kill-server!"),
            Ok(ExCommand::KillServer { force: true })
        );
        assert_eq!(
            parse_ex_command("killserver!"),
            Ok(ExCommand::KillServer { force: true })
        );
        assert!(parse_ex_command("kill-server extra").is_err());

        // 2. <leader>D maps to Command::DetachClient across Normal/Visual and all sidebars/diff.
        for mode in [
            Mode::Normal,
            Mode::Visual,
            Mode::VisualLine,
            Mode::VisualBlock,
            Mode::Explorer,
            Mode::GitSidebar,
            Mode::GitDiff,
            Mode::AgentsSidebar,
            Mode::WorkspacesSidebar,
        ] {
            let mut km = KeyMapper::new(' ');
            assert_eq!(
                km.map(mode, KeyEvent::plain(KeyCode::Char(' '))),
                None,
                "leader prefix in {mode:?}"
            );
            assert_eq!(
                km.map(mode, KeyEvent::new(KeyCode::Char('D'), Modifiers::SHIFT)),
                Some(Command::DetachClient),
                "<Space>D with SHIFT in {mode:?}"
            );

            assert_eq!(km.map(mode, KeyEvent::plain(KeyCode::Char(' '))), None);
            assert_eq!(
                km.map(mode, KeyEvent::plain(KeyCode::Char('D'))),
                Some(Command::DetachClient),
                "<Space>D plain in {mode:?}"
            );
        }

        // 3. Standalone WorkspaceHub (daemon_mode == false): Continue + clear status message, never quits.
        let cfg = Config::default();
        let state = AppState::new_in(ws.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(state);
        assert!(!hub.is_daemon_mode());
        assert_eq!(hub.take_daemon_request(), None);

        assert_eq!(
            hub.handle_key(KeyEvent::plain(KeyCode::Char(' '))),
            DispatchOutcome::Continue
        );
        assert_eq!(
            hub.handle_key(KeyEvent::new(KeyCode::Char('D'), Modifiers::SHIFT)),
            DispatchOutcome::Continue
        );
        assert_eq!(hub.take_daemon_request(), None);
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.text.contains("standalone")),
            "msg={:?}",
            hub.active().message
        );

        hub.active_mut().message = None;
        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("det".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(hub.take_daemon_request(), None);
        assert!(hub.active().message.is_some());

        hub.active_mut().message = None;
        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("kill-server".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(hub.take_daemon_request(), None);
        assert!(hub.active().message.is_some());

        // 4. Daemon WorkspaceHub (daemon_mode == true): queues HubDaemonRequest and guards last-workspace :q.
        hub.set_daemon_mode(true);
        assert!(hub.is_daemon_mode());

        assert_eq!(
            hub.handle_key(KeyEvent::plain(KeyCode::Char(' '))),
            DispatchOutcome::Continue
        );
        assert_eq!(
            hub.handle_key(KeyEvent::plain(KeyCode::Char('D'))),
            DispatchOutcome::Continue
        );
        assert_eq!(
            hub.take_daemon_request(),
            Some(HubDaemonRequest::DetachActiveClient)
        );
        assert_eq!(hub.take_daemon_request(), None);

        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("detach".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(
            hub.take_daemon_request(),
            Some(HubDaemonRequest::DetachActiveClient)
        );

        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("kill-server".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(
            hub.take_daemon_request(),
            Some(HubDaemonRequest::KillServer { force: false })
        );

        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("kill-server!".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(
            hub.take_daemon_request(),
            Some(HubDaemonRequest::KillServer { force: true })
        );

        // Attach a live headless agent session on the sole open workspace.
        assert_eq!(hub.any_dirty_or_live(), None);
        let live_agent = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        hub.active_mut().attach_terminal_session(live_agent, None);
        hub.active_mut().dispatch(Command::ExitTerminalMode);

        assert_eq!(hub.open_workspace_count(), 1);
        assert_eq!(hub.live_session_count(), 1);
        assert!(hub.any_dirty_or_live().is_some());

        let sock_path = Path::new("/tmp/vix-1000/vixd.sock");
        let report = hub.status_report(sock_path, 2);
        assert_eq!(report.protocol_version, DAEMON_PROTOCOL_VERSION);
        assert_eq!(report.socket_path, sock_path);
        assert_eq!(report.attached_clients, 2);
        assert_eq!(report.workspaces.len(), 1);
        assert!(report.workspaces[0].is_active);
        assert!(report.workspaces[0].is_open);
        assert_eq!(report.workspaces[0].live_agent_count, 1);
        assert_eq!(report.workspaces[0].live_terminal_count, 0);

        // Non-force :q, <leader>q, and :qa on the last open workspace with a live session warn instead of killing it.
        hub.active_mut().message = None;
        let out_q = hub.dispatch(Command::ExecuteExCommand("q".to_string()));
        assert_eq!(out_q, DispatchOutcome::Continue);
        assert_eq!(hub.live_session_count(), 1);
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.text.contains("session") || m.text.contains("detach")),
            "expected live-session warning on :q in daemon mode, got: {:?}",
            hub.active().message
        );

        hub.active_mut().message = None;
        assert_eq!(
            hub.dispatch(Command::ClosePane { force: false }),
            DispatchOutcome::Continue
        );
        assert_eq!(hub.live_session_count(), 1);

        hub.active_mut().message = None;
        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("qa".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(hub.live_session_count(), 1);

        // Open a file alongside the live background agent (which moves to `other_docs`),
        // dirty it, and verify `:wq` and `:wqa` write to disk while keeping `Continue`
        // and preserving the live session in `daemon_mode`.
        let tracked_file = ws.join("notes.txt");
        fs::write(&tracked_file, "v1\n").unwrap();
        assert_eq!(
            hub.dispatch(Command::OpenFile {
                path: tracked_file.clone(),
                force: false,
            }),
            DispatchOutcome::Continue
        );
        hub.dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        hub.dispatch(Command::InsertChar('A'));
        hub.dispatch(Command::ExitInsertMode);
        assert!(hub.active().is_dirty());

        hub.active_mut().message = None;
        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("wq".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(fs::read_to_string(&tracked_file).unwrap(), "Av1\n");
        assert!(!hub.active().any_doc_dirty());
        assert_eq!(hub.live_session_count(), 1);
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.text.contains("session") || m.text.contains("detach")),
            "expected live-session warning on :wq in daemon mode, got: {:?}",
            hub.active().message
        );

        hub.dispatch(Command::EnterInsertMode(InsertPosition::BeforeCursor));
        hub.dispatch(Command::InsertChar('B'));
        hub.dispatch(Command::ExitInsertMode);
        assert!(hub.active().is_dirty());

        hub.active_mut().message = None;
        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("wqa".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(fs::read_to_string(&tracked_file).unwrap(), "BAv1\n");
        assert!(!hub.active().any_doc_dirty());
        assert_eq!(hub.live_session_count(), 1);
        assert!(
            hub.active()
                .message
                .as_ref()
                .is_some_and(|m| m.text.contains("session") || m.text.contains("detach")),
            "expected live-session warning on :wqa in daemon mode, got: {:?}",
            hub.active().message
        );

        assert_eq!(
            hub.dispatch(Command::SaveAndQuit { path: None }),
            DispatchOutcome::Continue
        );
        assert_eq!(
            hub.dispatch(Command::ExecuteExCommand("xa".to_string())),
            DispatchOutcome::Continue
        );
        assert_eq!(hub.live_session_count(), 1);

        // Force :q! still quits cleanly when explicitly requested.
        let out_q_force = hub.dispatch(Command::ExecuteExCommand("q!".to_string()));
        assert_eq!(out_q_force, DispatchOutcome::Quit);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detach_clears_terminal_copy_mode_selection_and_status_report_filters_urgent_agents() {
        use crate::command::Command;
        use crate::daemon::DAEMON_PROTOCOL_VERSION;
        use crate::key::{KeyCode, KeyEvent, Mode, Modifiers};
        use crate::terminal_buf::{BufferKind, TerminalSession};

        let tmp = make_temp_dir("detach_copy_sel");
        let ws_active = tmp.join("ws_active");
        let ws_parked = tmp.join("ws_parked");
        fs::create_dir_all(&ws_active).unwrap();
        fs::create_dir_all(&ws_parked).unwrap();

        let cfg = Config::default();
        let state = AppState::new_in(ws_active.clone(), vec![Buffer::empty()], &cfg);
        let mut hub = WorkspaceHub::from_single(state);
        hub.set_daemon_mode(true);

        let mut active_agent = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        active_agent.meta.status = crate::osc::AgentState::Blocked;
        hub.active_mut().attach_terminal_session(active_agent, None);

        let mut copy_term = TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Terminal);
        copy_term.feed_bytes(b"copy mode selection text\r\n");
        copy_term.meta.needs_attention = true;
        hub.active_mut().attach_terminal_session(copy_term, None);
        hub.active_mut().dispatch(Command::ExitTerminalMode);
        assert_eq!(hub.active().mode, Mode::Normal);

        hub.handle_key(KeyEvent::plain(KeyCode::Char('v')));
        hub.handle_key(KeyEvent::plain(KeyCode::Char('l')));
        assert_eq!(hub.active().mode, Mode::Visual);
        assert!(
            hub.active()
                .terminal
                .as_ref()
                .unwrap()
                .vi_selection_abs_row_range()
                .is_some(),
            "expected active terminal Copy-Mode visual selection before <leader>D"
        );
        let snap_before = hub.active().terminal.as_ref().unwrap().snapshot();
        assert!(
            snap_before.cells.iter().flatten().any(|c| c.selected),
            "expected selected cells in snapshot before <leader>D"
        );

        hub.handle_key(KeyEvent::plain(KeyCode::Char(' ')));
        hub.handle_key(KeyEvent::new(KeyCode::Char('D'), Modifiers::SHIFT));
        assert_eq!(
            hub.take_daemon_request(),
            Some(HubDaemonRequest::DetachActiveClient)
        );
        assert_eq!(hub.active().mode, Mode::Normal);
        assert_eq!(
            hub.active()
                .terminal
                .as_ref()
                .unwrap()
                .vi_selection_abs_row_range(),
            None,
            "<leader>D must clear TerminalSession Copy-Mode selection"
        );
        let snap_after = hub.active().terminal.as_ref().unwrap().snapshot();
        assert!(
            !snap_after.cells.iter().flatten().any(|c| c.selected),
            "snapshot must have zero selected cells after <leader>D"
        );

        // Add parked workspace with both an urgent Agent and an urgent Terminal.
        let ws_active_id = hub.active_id().clone();
        let ws_parked_id = hub.add_and_switch(&ws_parked).unwrap();
        let mut parked_agent = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        parked_agent.meta.status = crate::osc::AgentState::Error;
        hub.active_mut().attach_terminal_session(parked_agent, None);
        let mut parked_shell =
            TerminalSession::new_headless(80, 24, "/bin/sh", BufferKind::Terminal);
        parked_shell.meta.needs_attention = true;
        hub.active_mut().attach_terminal_session(parked_shell, None);
        hub.switch_to_id(&ws_active_id).unwrap();

        let report = hub.status_report(Path::new("/tmp/vix-1000/vixd.sock"), 1);
        assert_eq!(report.protocol_version, DAEMON_PROTOCOL_VERSION);
        let active_summary = report
            .workspaces
            .iter()
            .find(|w| w.id == ws_active_id.0)
            .expect("active workspace summary");
        assert_eq!(active_summary.live_agent_count, 1);
        assert_eq!(active_summary.live_terminal_count, 1);
        assert_eq!(
            active_summary.urgent_agent_count, 1,
            "urgent BufferKind::Terminal must not inflate active urgent_agent_count"
        );
        let parked_summary = report
            .workspaces
            .iter()
            .find(|w| w.id == ws_parked_id.0)
            .expect("parked workspace summary");
        assert_eq!(parked_summary.live_agent_count, 1);
        assert_eq!(parked_summary.live_terminal_count, 1);
        assert_eq!(
            parked_summary.urgent_agent_count, 1,
            "urgent BufferKind::Terminal must not inflate parked urgent_agent_count"
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
