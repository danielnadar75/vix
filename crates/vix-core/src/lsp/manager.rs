use crate::config::LspConfig;
use crate::layout_tree::DocId;
use crate::lsp::client::{ClientEvent, LspClient, LspRequestKind, ServerStatus};
use crate::lsp::presets::{is_external_dependency_path, preset_for, resolve_project_root};
use crate::lsp::protocol::LspDiagnostic;
use crate::lsp::uri::{path_to_uri, uri_to_path};
use crate::syntax::LanguageId;
use serde_json::Value as RequestParams;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub use crate::lsp::client::ClientEvent as ReExportedClientEvent;
pub use crate::lsp::client::ResolvedLocation;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LspRequestHandle {
    pub pool_key: String,
    pub generation: u64,
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LspManagerEvent {
    StatusNotice(String),
    DiagnosticsUpdated {
        path: PathBuf,
    },
    NavigationResult {
        doc_id: DocId,
        revision: u64,
        kind: LspRequestKind,
        locations: Vec<ResolvedLocation>,
    },
    HoverResult {
        doc_id: DocId,
        revision: u64,
        cursor: (usize, usize),
        markdown: String,
    },
    FormatResult {
        handle: LspRequestHandle,
        doc_id: DocId,
        revision: u64,
        edits: Vec<crate::lsp::protocol::LspTextEdit>,
        encoding: crate::lsp::position::PositionEncoding,
    },
    RequestFailed {
        handle: LspRequestHandle,
        doc_id: DocId,
        kind: LspRequestKind,
        message: String,
    },
}

pub struct DocState {
    pub path: PathBuf,
    pub uri: String,
    pub lang: LanguageId,
    pub lsp_language_id: String,
    pub pool_key: String,
    pub version: i32,
    pub last_synced_revision: u64,
    pub dirty_since: Option<Instant>,
}

pub struct PoolEntry {
    pub client: LspClient,
    pub cmd: Vec<String>,
    pub root_dir: PathBuf,
    pub server_name: String,
    pub generation: u64,
}

pub struct LspManager {
    config: LspConfig,
    workspace_root: PathBuf,
    pub pool: HashMap<String, PoolEntry>,
    docs: HashMap<DocId, DocState>,
    pub diagnostics: HashMap<PathBuf, Vec<LspDiagnostic>>,
    pub crash_info: HashMap<String, VecDeque<Instant>>,
    pending_events: Vec<LspManagerEvent>,
    canonical_cache: std::cell::RefCell<HashMap<PathBuf, PathBuf>>,
    next_generation: u64,
}

impl LspManager {
    pub fn new(config: LspConfig, workspace_root: PathBuf) -> Self {
        Self {
            config,
            workspace_root,
            pool: HashMap::new(),
            docs: HashMap::new(),
            diagnostics: HashMap::new(),
            crash_info: HashMap::new(),
            pending_events: Vec::new(),
            canonical_cache: std::cell::RefCell::new(HashMap::new()),
            next_generation: 1,
        }
    }

    fn alloc_generation(&mut self) -> u64 {
        let g = self.next_generation;
        self.next_generation += 1;
        g
    }

    pub fn config(&self) -> &LspConfig {
        &self.config
    }

    pub fn reload_config(&mut self, config: LspConfig) -> Vec<DocId> {
        self.config = config;
        let to_detach: Vec<DocId> = self
            .docs
            .iter()
            .filter_map(|(&doc_id, doc)| {
                let explicitly_disabled = self
                    .config
                    .languages
                    .get(&doc.lang)
                    .map(|l| !l.enabled)
                    .unwrap_or(false);
                if !self.config.is_enabled(doc.lang) || explicitly_disabled {
                    Some(doc_id)
                } else {
                    None
                }
            })
            .collect();

        for &doc_id in &to_detach {
            if let Some(doc) = self.docs.remove(&doc_id)
                && let Some(entry) = self.pool.get_mut(&doc.pool_key)
            {
                entry.client.cancel_requests_for_doc(doc_id);
                entry.client.send_did_close(&doc.uri);
            }
        }
        to_detach
    }

    pub fn document_uri(&self, doc_id: DocId) -> Option<&str> {
        self.docs.get(&doc_id).map(|d| d.uri.as_str())
    }

    pub fn document_path(&self, doc_id: DocId) -> Option<&Path> {
        self.docs.get(&doc_id).map(|d| d.path.as_path())
    }

    pub fn is_document_open_for(&self, doc_id: DocId, path: &Path, lang: LanguageId) -> bool {
        let Some(uri) = path_to_uri(path) else {
            return false;
        };
        let preset = preset_for(lang);
        if let Some(existing) = self.docs.get(&doc_id)
            && existing.uri == uri
            && existing.lsp_language_id == preset.lsp_language_id
            && let Some(entry) = self.pool.get(&existing.pool_key)
            && entry.client.status != ServerStatus::Stopped
        {
            return true;
        }
        false
    }

    pub fn doc_needs_flush(&self, doc_id: DocId, revision: u64) -> bool {
        if let Some(doc) = self.docs.get(&doc_id) {
            doc.dirty_since.is_some() || doc.last_synced_revision != revision
        } else {
            false
        }
    }

    pub fn has_active_work(&self) -> bool {
        !self.pending_events.is_empty()
            || self.pool.values().any(|c| {
                matches!(
                    c.client.status,
                    ServerStatus::Initializing | ServerStatus::Ready
                )
            })
    }

    pub fn ensure_document_open(
        &mut self,
        doc_id: DocId,
        path: &Path,
        lang: LanguageId,
        text: &str,
        revision: u64,
        attached_server: Option<&str>,
    ) -> Option<String> {
        let preset = preset_for(lang);
        let uri = path_to_uri(path)?;

        if let Some(existing) = self.docs.get(&doc_id)
            && existing.uri == uri
            && existing.lsp_language_id == preset.lsp_language_id
            && let Some(entry) = self.pool.get(&existing.pool_key)
            && entry.client.status != ServerStatus::Stopped
        {
            return Some(existing.pool_key.clone());
        }

        if let Some(key) = attached_server
            && self.pool.contains_key(key)
        {
            if let Some(entry) = self.pool.get_mut(key)
                && entry.client.status != ServerStatus::Stopped
                && !matches!(entry.client.status, ServerStatus::Unavailable(_))
                && !entry
                    .client
                    .send_did_open(&uri, preset.lsp_language_id, 1, text)
            {
                return None;
            }
            self.docs.insert(
                doc_id,
                DocState {
                    path: path.to_path_buf(),
                    uri,
                    lang,
                    lsp_language_id: preset.lsp_language_id.to_string(),
                    pool_key: key.to_string(),
                    version: 1,
                    last_synced_revision: revision,
                    dirty_since: None,
                },
            );
            return Some(key.to_string());
        }

        if !self.config.is_enabled(lang) {
            return None;
        }

        let _disabled_is_enabled = self
            .config
            .languages
            .get(&lang)
            .map(|l| l.enabled)
            .unwrap_or(true);
        if !_disabled_is_enabled {
            return None;
        }

        if is_external_dependency_path(path) {
            let mut found_key = None;
            for key in self.pool.keys() {
                if key.starts_with(preset.server_group) {
                    found_key = Some(key.clone());
                    break;
                }
            }
            {
                let key = found_key?;
                if let Some(entry) = self.pool.get_mut(&key)
                    && entry.client.status != ServerStatus::Stopped
                    && !matches!(entry.client.status, ServerStatus::Unavailable(_))
                    && !entry
                        .client
                        .send_did_open(&uri, preset.lsp_language_id, 1, text)
                {
                    return None;
                }
                self.docs.insert(
                    doc_id,
                    DocState {
                        path: path.to_path_buf(),
                        uri,
                        lang,
                        lsp_language_id: preset.lsp_language_id.to_string(),
                        pool_key: key.clone(),
                        version: 1,
                        last_synced_revision: revision,
                        dirty_since: None,
                    },
                );
                return Some(key);
            }
        }

        let lang_cfg = self.config.language_config(lang);
        let markers: Vec<String> = lang_cfg
            .and_then(|c| c.root_markers.clone())
            .unwrap_or_else(|| preset.root_markers.iter().map(|s| s.to_string()).collect());
        let root_dir = resolve_project_root(path, &markers, &self.workspace_root);
        let canonical_root = std::fs::canonicalize(&root_dir).unwrap_or(root_dir.clone());
        let pool_key = format!("{}::{}", preset.server_group, canonical_root.display());

        if !self.pool.contains_key(&pool_key) {
            let cmd: Vec<String> = lang_cfg
                .and_then(|c| c.cmd.clone())
                .unwrap_or_else(|| preset.cmd.iter().map(|s| s.to_string()).collect());
            let generation = self.alloc_generation();
            match LspClient::spawn(&cmd, &canonical_root, preset.server_group) {
                Ok(mut client) => {
                    client.send_did_open(&uri, preset.lsp_language_id, 1, text);
                    self.pool.insert(
                        pool_key.clone(),
                        PoolEntry {
                            client,
                            cmd: cmd.clone(),
                            root_dir: canonical_root.clone(),
                            server_name: preset.server_group.to_string(),
                            generation,
                        },
                    );
                }
                Err(e) => {
                    let reason = match e {
                        crate::lsp::client::SpawnError::NotFound(r) => r,
                        crate::lsp::client::SpawnError::IoError(r) => format!("IO Error: {}", r),
                    };
                    let mut client = LspClient::unavailable(reason.clone());
                    client.send_did_open(&uri, preset.lsp_language_id, 1, text);
                    self.pool.insert(
                        pool_key.clone(),
                        PoolEntry {
                            client,
                            cmd: cmd.clone(),
                            root_dir: canonical_root.clone(),
                            server_name: preset.server_group.to_string(),
                            generation,
                        },
                    );
                    self.pending_events
                        .push(LspManagerEvent::StatusNotice(format!(
                            "LSP Unavailable: {}",
                            reason
                        )));
                }
            }
        } else {
            if let Some(entry) = self.pool.get_mut(&pool_key)
                && entry.client.status != ServerStatus::Stopped
                && !matches!(entry.client.status, ServerStatus::Unavailable(_))
                && !entry
                    .client
                    .send_did_open(&uri, preset.lsp_language_id, 1, text)
            {
                return None;
            }
        }

        self.docs.insert(
            doc_id,
            DocState {
                path: path.to_path_buf(),
                uri,
                lang,
                lsp_language_id: preset.lsp_language_id.to_string(),
                pool_key: pool_key.clone(),
                version: 1,
                last_synced_revision: revision,
                dirty_since: None,
            },
        );

        Some(pool_key)
    }

    pub fn notify_document_changed(&mut self, doc_id: DocId, _revision: u64) {
        if let Some(doc) = self.docs.get_mut(&doc_id)
            && doc.dirty_since.is_none()
        {
            doc.dirty_since = Some(Instant::now());
        }
    }

    pub fn flush_document_changes(&mut self, doc_id: DocId, text: &str, revision: u64) -> bool {
        let Some(doc) = self.docs.get_mut(&doc_id) else {
            return false;
        };
        if revision == doc.last_synced_revision && doc.dirty_since.is_none() {
            return true;
        }
        let Some(entry) = self.pool.get_mut(&doc.pool_key) else {
            return false;
        };
        if entry.client.status != ServerStatus::Ready {
            return false;
        }
        let next_version = doc.version + 1;
        if entry.client.send_did_change(&doc.uri, next_version, text) {
            doc.version = next_version;
            doc.last_synced_revision = revision;
            doc.dirty_since = None;
            true
        } else {
            false
        }
    }

    pub fn notify_document_saved(&mut self, doc_id: DocId, text: &str, revision: u64) {
        if !self.flush_document_changes(doc_id, text, revision) {
            return;
        }
        if let Some(doc) = self.docs.get(&doc_id)
            && let Some(entry) = self.pool.get_mut(&doc.pool_key)
        {
            entry.client.send_did_save(&doc.uri);
        }
    }

    pub fn notify_document_closed(&mut self, doc_id: DocId) {
        if let Some(doc) = self.docs.remove(&doc_id)
            && let Some(entry) = self.pool.get_mut(&doc.pool_key)
        {
            entry.client.cancel_requests_for_doc(doc_id);
            entry.client.send_did_close(&doc.uri);
        }
    }

    pub fn send_request(
        &mut self,
        doc_id: DocId,
        revision: u64,
        kind: LspRequestKind,
        cursor: (usize, usize),
        params: RequestParams,
    ) -> Result<LspRequestHandle, String> {
        let doc = self
            .docs
            .get(&doc_id)
            .ok_or_else(|| "Doc not found".to_string())?;

        if doc.dirty_since.is_some() || revision != doc.last_synced_revision {
            return Err(
                "Document has unsynced edits; flush changes before sending LSP request".to_string(),
            );
        }

        let pool_key = doc.pool_key.clone();
        let entry = self
            .pool
            .get_mut(&pool_key)
            .ok_or_else(|| "Client not found".to_string())?;
        let generation = entry.generation;
        let (method, p) = match params.get("method") {
            Some(m) => (
                m.as_str().unwrap_or("").to_string(),
                params.get("params").cloned().unwrap_or_default(),
            ),
            None => {
                let default_method = match kind {
                    LspRequestKind::Definition => "textDocument/definition",
                    LspRequestKind::Declaration => "textDocument/declaration",
                    LspRequestKind::Implementation => "textDocument/implementation",
                    LspRequestKind::TypeDefinition => "textDocument/typeDefinition",
                    LspRequestKind::References => "textDocument/references",
                    LspRequestKind::Hover => "textDocument/hover",
                    LspRequestKind::Format => "textDocument/formatting",
                    LspRequestKind::RangeFormat => "textDocument/rangeFormatting",
                };
                (default_method.to_string(), params)
            }
        };

        let id = entry
            .client
            .send_request(doc_id, revision, kind, cursor, &method, p)?;
        Ok(LspRequestHandle {
            pool_key,
            generation,
            id,
        })
    }

    pub fn cancel_request(&mut self, handle: &LspRequestHandle) {
        if let Some(entry) = self.pool.get_mut(&handle.pool_key)
            && entry.generation == handle.generation
        {
            entry.client.cancel_request(handle.id);
        }
    }

    pub fn poll(
        &mut self,
        doc_text_lookup: impl Fn(DocId) -> Option<(String, u64)>,
    ) -> Vec<LspManagerEvent> {
        let mut events = Vec::new();
        let now = Instant::now();

        for (id, doc) in &mut self.docs {
            if let Some(since) = doc.dirty_since
                && now.duration_since(since) >= Duration::from_millis(150)
            {
                let is_ready_or_missing = match self.pool.get(&doc.pool_key) {
                    Some(entry) => entry.client.status == ServerStatus::Ready,
                    None => true,
                };
                if !is_ready_or_missing {
                    continue;
                }
                if let Some((text, rev)) = doc_text_lookup(*id)
                    && let Some(entry) = self.pool.get_mut(&doc.pool_key)
                {
                    let next_version = doc.version + 1;
                    if entry.client.send_did_change(&doc.uri, next_version, &text) {
                        doc.version = next_version;
                        doc.last_synced_revision = rev;
                        doc.dirty_since = None;
                    }
                }
            }
        }

        let mut to_restart = Vec::new();

        for (key, entry) in &mut self.pool {
            let client_events = entry.client.poll_events();
            for ev in client_events {
                match ev {
                    ClientEvent::StatusNotice(msg) => {
                        events.push(LspManagerEvent::StatusNotice(msg))
                    }
                    ClientEvent::Diagnostics {
                        uri,
                        mut diagnostics,
                    } => {
                        if let Some(path) = uri_to_path(&uri) {
                            let path = std::fs::canonicalize(&path).unwrap_or(path);
                            diagnostics.sort_by(|a, b| {
                                a.range
                                    .start
                                    .line
                                    .cmp(&b.range.start.line)
                                    .then(a.range.start.character.cmp(&b.range.start.character))
                                    .then(
                                        a.severity
                                            .map(|s| s as u8)
                                            .unwrap_or(255)
                                            .cmp(&b.severity.map(|s| s as u8).unwrap_or(255)),
                                    )
                            });
                            if diagnostics.len() > 500 {
                                diagnostics.truncate(500);
                            }
                            self.diagnostics.insert(path.clone(), diagnostics);
                            events.push(LspManagerEvent::DiagnosticsUpdated { path });
                        }
                    }
                    ClientEvent::NavigationResult {
                        doc_id,
                        revision,
                        kind,
                        locations,
                    } => {
                        events.push(LspManagerEvent::NavigationResult {
                            doc_id,
                            revision,
                            kind,
                            locations,
                        });
                    }
                    ClientEvent::HoverResult {
                        doc_id,
                        revision,
                        cursor,
                        markdown,
                    } => {
                        events.push(LspManagerEvent::HoverResult {
                            doc_id,
                            revision,
                            cursor,
                            markdown,
                        });
                    }
                    ClientEvent::FormatResult {
                        request_id,
                        doc_id,
                        revision,
                        edits,
                        encoding,
                    } => {
                        events.push(LspManagerEvent::FormatResult {
                            handle: LspRequestHandle {
                                pool_key: key.clone(),
                                generation: entry.generation,
                                id: request_id,
                            },
                            doc_id,
                            revision,
                            edits,
                            encoding,
                        });
                    }
                    ClientEvent::RequestFailed {
                        request_id,
                        doc_id,
                        kind,
                        message,
                    } => {
                        events.push(LspManagerEvent::RequestFailed {
                            handle: LspRequestHandle {
                                pool_key: key.clone(),
                                generation: entry.generation,
                                id: request_id,
                            },
                            doc_id,
                            kind,
                            message,
                        });
                    }
                    ClientEvent::Crashed(_) => {
                        let crashes = self.crash_info.entry(key.clone()).or_default();
                        crashes.push_back(now);
                        while let Some(front) = crashes.front() {
                            if now.duration_since(*front) > Duration::from_secs(60) {
                                crashes.pop_front();
                            } else {
                                break;
                            }
                        }
                        if crashes.len() <= 3 {
                            if !to_restart.contains(key) {
                                to_restart.push(key.clone());
                            }
                        } else {
                            entry.client.status =
                                ServerStatus::Failed("Crashed 4 times within 60s".to_string());
                        }
                    }
                }
            }
        }

        for key in to_restart {
            if let Some(mut entry) = self.pool.remove(&key) {
                if !entry.cmd.is_empty() {
                    match LspClient::spawn(&entry.cmd, &entry.root_dir, &entry.server_name) {
                        Ok(new_client) => {
                            entry.client = new_client;
                            entry.generation = self.alloc_generation();
                            for (id, doc) in &self.docs {
                                if doc.pool_key == key
                                    && let Some((text, _)) = doc_text_lookup(*id)
                                {
                                    entry.client.send_did_open(
                                        &doc.uri,
                                        &doc.lsp_language_id,
                                        1,
                                        &text,
                                    );
                                }
                            }
                            events.push(LspManagerEvent::StatusNotice(format!(
                                "LSP Restarted: {}",
                                entry.server_name
                            )));
                            self.pool.insert(key, entry);
                        }
                        Err(e) => {
                            entry.client.status =
                                ServerStatus::Failed(format!("Failed to respawn: {:?}", e));
                            self.pool.insert(key, entry);
                        }
                    }
                } else {
                    entry.client.status = ServerStatus::Failed("Crashed headless test".to_string());
                    self.pool.insert(key, entry);
                }
            }
        }

        events.append(&mut self.pending_events);
        events
    }

    pub fn insert_headless_client(
        &mut self,
        key: String,
        server_group: String,
        root_dir: PathBuf,
        client: LspClient,
    ) {
        let generation = self.alloc_generation();
        self.pool.insert(
            key,
            PoolEntry {
                client,
                cmd: Vec::new(),
                root_dir,
                server_name: server_group,
                generation,
            },
        );
    }

    // Additional methods required by Task 3
    pub fn diagnostics_for_path(&self, path: &Path) -> &[LspDiagnostic] {
        if self.diagnostics.is_empty() {
            return &[];
        }
        if let Some(diags) = self.diagnostics.get(path) {
            return diags.as_slice();
        }

        let mut cache = self.canonical_cache.borrow_mut();
        let canon = cache
            .entry(path.to_path_buf())
            .or_insert_with(|| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));

        self.diagnostics
            .get(canon)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn all_diagnostics(&self) -> Vec<(PathBuf, LspDiagnostic)> {
        let mut all = Vec::new();
        for (path, diags) in &self.diagnostics {
            for diag in diags {
                all.push((path.clone(), diag.clone()));
            }
        }
        all
    }

    pub fn diagnostic_counts(&self, path: &Path) -> (usize, usize) {
        if self.diagnostics.is_empty() {
            return (0, 0);
        }

        let mut errors = 0;
        let mut warnings = 0;

        let diags = if let Some(d) = self.diagnostics.get(path) {
            Some(d)
        } else {
            let mut cache = self.canonical_cache.borrow_mut();
            let canon = cache.entry(path.to_path_buf()).or_insert_with(|| {
                std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
            });
            self.diagnostics.get(canon)
        };

        if let Some(diags) = diags {
            for diag in diags {
                match diag.severity {
                    Some(crate::lsp::protocol::DiagnosticSeverity::Error) => errors += 1,
                    Some(crate::lsp::protocol::DiagnosticSeverity::Warning) => warnings += 1,
                    _ => {}
                }
            }
        }
        (errors, warnings)
    }

    pub fn server_status_for_doc(&self, doc_id: DocId) -> Option<(&str, ServerStatus)> {
        let doc = self.docs.get(&doc_id)?;
        let entry = self.pool.get(&doc.pool_key)?;
        Some((&doc.pool_key, entry.client.status.clone()))
    }

    pub fn info_report(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let _ = writeln!(out, "LSP Settings:");
        let _ = writeln!(out, "  format_on_save: {}", self.config.format_on_save);
        let _ = writeln!(out, "  diagnostics: {}", self.config.diagnostics);
        let mut enabled_langs = self
            .config
            .languages
            .iter()
            .filter(|(_, cfg)| cfg.enabled)
            .map(|(lang, _)| format!("{:?}", lang))
            .collect::<Vec<_>>();
        enabled_langs.sort();
        let _ = writeln!(out, "  enabled languages: {}", enabled_langs.join(", "));

        let _ = writeln!(out, "\nPooled Servers:");
        for (key, entry) in &self.pool {
            let _ = writeln!(out, "  Server: {} ({})", entry.server_name, key);
            let status_str = match &entry.client.status {
                crate::lsp::client::ServerStatus::Initializing => "Initializing".to_string(),
                crate::lsp::client::ServerStatus::Ready => "Ready".to_string(),
                crate::lsp::client::ServerStatus::Unavailable(e) => format!("Unavailable ({})", e),
                crate::lsp::client::ServerStatus::Failed(e) => format!("Failed ({})", e),
                crate::lsp::client::ServerStatus::Stopped => "Stopped".to_string(),
            };
            let _ = writeln!(out, "    Status: {}", status_str);
            if let Some(pid) = entry.client.pid() {
                let _ = writeln!(out, "    PID: {}", pid);
            }
            let _ = writeln!(out, "    Root: {}", entry.root_dir.display());
            let _ = writeln!(out, "    Encoding: {:?}", entry.client.encoding);

            let mut caps = Vec::new();
            if entry.client.capabilities.definition_provider == Some(true) {
                caps.push("definition");
            }
            if entry.client.capabilities.references_provider == Some(true) {
                caps.push("references");
            }
            if entry.client.capabilities.hover_provider == Some(true) {
                caps.push("hover");
            }
            if entry.client.capabilities.document_formatting_provider == Some(true) {
                caps.push("formatting");
            }
            if entry.client.capabilities.document_range_formatting_provider == Some(true) {
                caps.push("rangeFormatting");
            }
            let _ = writeln!(out, "    Capabilities: {}", caps.join(", "));

            let mut docs = Vec::new();
            for doc_state in self.docs.values() {
                if doc_state.pool_key == *key {
                    docs.push(doc_state.uri.clone());
                }
            }
            docs.sort();
            let _ = writeln!(out, "    Attached docs: {}", docs.join(", "));

            let stderr = entry.client.stderr_log();
            if !stderr.is_empty() {
                let _ = writeln!(out, "    Stderr (last {} lines):", stderr.len());
                for line in stderr {
                    let _ = writeln!(out, "      {}", line);
                }
            }
        }
        out
    }

    pub fn restart_for_doc(
        &mut self,
        doc_id: DocId,
        doc_text_lookup: impl Fn(DocId) -> Option<(String, u64)>,
    ) -> String {
        if let Some(doc) = self.docs.get(&doc_id) {
            let key = doc.pool_key.clone();
            if let Some(entry) = self.pool.get_mut(&key) {
                entry.client.shutdown();
                if let Some(crashes) = self.crash_info.get_mut(&key) {
                    crashes.clear();
                }

                if !entry.cmd.is_empty() {
                    match LspClient::spawn(&entry.cmd, &entry.root_dir, &entry.server_name) {
                        Ok(mut new_client) => {
                            for (&did, doc_state) in self.docs.iter_mut() {
                                if doc_state.pool_key == key
                                    && let Some((text, rev)) = doc_text_lookup(did)
                                {
                                    doc_state.version = 1;
                                    doc_state.last_synced_revision = rev;
                                    doc_state.dirty_since = None;
                                    new_client.send_did_open(
                                        &doc_state.uri,
                                        &doc_state.lsp_language_id,
                                        1,
                                        &text,
                                    );
                                }
                            }
                            entry.client = new_client;
                            entry.client.status = ServerStatus::Initializing;
                            entry.generation = self.next_generation;
                            self.next_generation += 1;
                            return format!("Restarted LSP server {}", entry.server_name);
                        }
                        Err(e) => {
                            let err_msg = format!("Failed to respawn: {:?}", e);
                            entry.client.status = ServerStatus::Failed(err_msg.clone());
                            return err_msg;
                        }
                    }
                }
                return "Restarted".to_string();
            }
        }
        "".to_string()
    }

    pub fn stop_for_doc(&mut self, doc_id: DocId, stop_all: bool) -> String {
        if stop_all {
            for entry in self.pool.values_mut() {
                entry.client.shutdown();
                entry.client.status = ServerStatus::Stopped;
            }
            self.diagnostics.clear();
            return "Stopped all".to_string();
        }

        if let Some(doc) = self.docs.get(&doc_id) {
            let key = doc.pool_key.clone();
            if let Some(entry) = self.pool.get_mut(&key) {
                entry.client.shutdown();
                entry.client.status = ServerStatus::Stopped;

                // remove from self.diagnostics any diagnostic paths owned by docs attached to key
                let mut paths_to_remove = Vec::new();
                for p in self.diagnostics.keys() {
                    if p.starts_with(&entry.root_dir) {
                        paths_to_remove.push(p.clone());
                    } else {
                        // also check if it's a doc in self.docs with the same key
                        for d in self.docs.values() {
                            if d.pool_key == key && &d.path == p {
                                paths_to_remove.push(p.clone());
                                break;
                            }
                        }
                    }
                }
                for p in paths_to_remove {
                    self.diagnostics.remove(&p);
                }
            }
            return "Stopped".to_string();
        }
        "".to_string()
    }

    pub fn shutdown_all(&mut self) {
        self.pool.clear(); // Drop will call shutdown
    }

    pub fn inject_mock_event(&mut self, server_key: &str, event: crate::lsp::client::ClientEvent) {
        if let Some(entry) = self.pool.get_mut(server_key) {
            entry.client.mock_events.push(event);
        }
    }

    pub fn server_key_for_doc(&self, doc_id: DocId) -> Option<&str> {
        self.docs.get(&doc_id).map(|d| d.pool_key.as_str())
    }

    pub fn mark_document_dirty(&mut self, doc_id: DocId) {
        if let Some(doc) = self.docs.get_mut(&doc_id)
            && doc.dirty_since.is_none()
        {
            doc.dirty_since = Some(std::time::Instant::now());
        }
    }

    pub fn position_encoding(&self, doc_id: DocId) -> crate::lsp::position::PositionEncoding {
        if let Some(doc) = self.docs.get(&doc_id)
            && let Some(entry) = self.pool.get(&doc.pool_key)
        {
            return entry.client.encoding;
        }
        crate::lsp::position::PositionEncoding::Utf16
    }

    pub fn server_supports_formatting(&self, doc_id: DocId, range: bool) -> bool {
        if let Some(doc) = self.docs.get(&doc_id)
            && let Some(entry) = self.pool.get(&doc.pool_key)
        {
            if range {
                return entry
                    .client
                    .capabilities
                    .document_range_formatting_provider
                    .unwrap_or(false);
            } else {
                return entry
                    .client
                    .capabilities
                    .document_formatting_provider
                    .unwrap_or(false);
            }
        }
        false
    }
}

impl Drop for LspManager {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::client::tests::{ChannelReader, ChannelWriter};
    use std::sync::mpsc;

    #[test]
    #[allow(unused_variables)]
    fn pools_by_workspace_root_and_attaches_external_dependency_without_spawning() {
        let (client_tx, server_rx) = mpsc::channel::<Vec<u8>>();
        let (server_tx, client_rx) = mpsc::channel::<Vec<u8>>();
        let _ = std::fs::create_dir_all("/tmp/workspace/src");
        let _ = std::fs::write("/tmp/workspace/Cargo.toml", "");
        let workspace_path = std::fs::canonicalize("/tmp/workspace").unwrap();
        let mut manager = LspManager::new(LspConfig::default(), workspace_path.clone());
        let reader = Box::new(ChannelReader {
            rx: client_rx,
            buffer: Vec::new(),
        });
        let writer = Box::new(ChannelWriter { tx: client_tx });
        let client = LspClient::from_headless_streams(
            reader,
            writer,
            workspace_path.clone(),
            "rust".to_string(),
        );

        let pool_key = format!("rust::{}", workspace_path.display());
        manager.insert_headless_client(
            pool_key.clone(),
            "rust".to_string(),
            workspace_path.clone(),
            client,
        );

        // Emulate ensure_document_open
        let path1 = Path::new("/tmp/workspace/src/lib.rs");
        manager.ensure_document_open(DocId(1), path1, LanguageId::Rust, "", 1, None);

        assert_eq!(manager.pool.len(), 1);

        let ext_path = Path::new(
            "/home/user/.cargo/registry/src/github.com-1ecc6299db9ec823/anyhow-1.0.44/src/lib.rs",
        );
        let attached = manager.ensure_document_open(
            DocId(2),
            ext_path,
            LanguageId::Rust,
            "",
            1,
            Some(&pool_key),
        );

        assert_eq!(attached, Some(pool_key.clone()));
        assert_eq!(manager.pool.len(), 1);
    }

    #[test]
    #[allow(unused_variables)]
    fn crash_backoff_stops_after_3_crashes_and_diagnostic_store_caps_at_500() {
        let (client_tx, server_rx) = mpsc::channel::<Vec<u8>>();
        let (server_tx, client_rx) = mpsc::channel::<Vec<u8>>();
        let ws_dir =
            std::env::temp_dir().join(format!("vix_lsp_crash_backoff_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws_dir);
        std::fs::create_dir_all(&ws_dir).unwrap();
        let file_path = ws_dir.join("src/lib.rs");
        let file_uri = crate::lsp::uri::path_to_uri(&file_path).unwrap();

        let mut manager = LspManager::new(LspConfig::default(), ws_dir.clone());
        let reader = Box::new(ChannelReader {
            rx: client_rx,
            buffer: Vec::new(),
        });
        let writer = Box::new(ChannelWriter { tx: client_tx });
        let mut client =
            LspClient::from_headless_streams(reader, writer, ws_dir.clone(), "rust".to_string());
        client.status = ServerStatus::Ready;
        let pool_key = format!("rust::{}", ws_dir.display());
        manager.insert_headless_client(
            pool_key.clone(),
            "rust".to_string(),
            ws_dir.clone(),
            client,
        );

        let mut diags_json = Vec::new();
        // Unsorted items
        for i in (0..600).rev() {
            diags_json.push(serde_json::json!({
                "range": {
                    "start": { "line": i, "character": 0 },
                    "end": { "line": i, "character": 1 }
                },
                "severity": 1,
                "message": format!("Error {}", i)
            }));
        }

        let notif = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": file_uri,
                "diagnostics": diags_json
            }
        });

        let body = serde_json::to_string(&notif).unwrap();
        let payload = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
        server_tx.send(payload.into_bytes()).unwrap();

        // 1st crash
        drop(server_tx);

        // Give it a real command so it restarts
        if let Some(entry) = manager.pool.get_mut(&pool_key) {
            entry.cmd = vec!["sh".to_string(), "-c".to_string(), "exit 1".to_string()];
        }

        // Poll until the diagnostics notification AND 1st crash (EOF) are processed.
        let path = file_path.as_path();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _events = manager.poll(|_| None);
            let restarted = manager
                .pool
                .get(&pool_key)
                .is_some_and(|e| matches!(e.client.status, ServerStatus::Initializing));
            if restarted && manager.diagnostics_for_path(path).len() == 500 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let diags = manager.diagnostics_for_path(path);
        assert_eq!(diags.len(), 500);
        assert_eq!(diags[0].range.start.line, 0);
        assert_eq!(diags[499].range.start.line, 499);

        let counts = manager.diagnostic_counts(path);
        assert_eq!(counts.0, 500);
        assert_eq!(counts.1, 0);

        assert!(matches!(
            manager.pool.get(&pool_key).unwrap().client.status,
            ServerStatus::Initializing
        ));

        // Wait for the remaining crashes (2nd, 3rd, and 4th -> Failed) with a bounded deadline.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            manager.poll(|_| None);
            if matches!(
                manager.pool.get(&pool_key).unwrap().client.status,
                ServerStatus::Failed(_)
            ) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let status = manager.pool.get(&pool_key).unwrap().client.status.clone();
        assert!(matches!(status, ServerStatus::Failed(_)));
        let _ = std::fs::remove_dir_all(&ws_dir);
    }

    #[test]
    fn stop_for_doc_preserves_pool_and_restart_for_doc_replays_did_open() {
        let temp_dir = std::env::temp_dir().join("vix_lsp_test_stop_restart");
        let _ = std::fs::create_dir_all(&temp_dir);
        let workspace_path = temp_dir.clone();

        let out_file = temp_dir.join("lsp_out.log");
        let _ = std::fs::remove_file(&out_file);

        let mut manager = LspManager::new(LspConfig::default(), workspace_path.clone());

        let doc_id = DocId(10);
        let path = workspace_path.join("src").join("main.rs");
        let uri = path_to_uri(&path).unwrap();

        // Spawn a real shell that echoes back the requests, so we can verify didOpen
        let script = format!(
            "#!/bin/sh\n\
            while read line; do\n\
              echo \"$line\" >> {}\n\
            done\n",
            out_file.display()
        );
        let script_path = temp_dir.join("fake_lsp.sh");
        std::fs::write(&script_path, script).unwrap();
        std::process::Command::new("chmod")
            .args(["+x", script_path.to_str().unwrap()])
            .status()
            .unwrap();

        let cmd = vec![script_path.to_str().unwrap().to_string()];

        let client = LspClient::spawn(&cmd, &workspace_path, "fake_lsp").unwrap();
        let pool_key = format!("fake_lsp::{}", workspace_path.display());

        manager.pool.insert(
            pool_key.clone(),
            PoolEntry {
                client,
                cmd: cmd.clone(),
                root_dir: workspace_path.clone(),
                server_name: "fake_lsp".to_string(),
                generation: 1,
            },
        );
        manager.docs.insert(
            doc_id,
            DocState {
                path: path.clone(),
                uri: uri.clone(),
                lang: LanguageId::Rust,
                lsp_language_id: "rust".to_string(),
                pool_key: pool_key.clone(),
                version: 1,
                last_synced_revision: 5,
                dirty_since: None,
            },
        );

        manager.diagnostics.insert(
            path.clone(),
            vec![LspDiagnostic {
                range: crate::lsp::protocol::LspRange {
                    start: crate::lsp::protocol::LspPosition {
                        line: 0,
                        character: 0,
                    },
                    end: crate::lsp::protocol::LspPosition {
                        line: 0,
                        character: 1,
                    },
                },
                severity: Some(crate::lsp::protocol::DiagnosticSeverity::Error),
                message: "Test error".to_string(),
            }],
        );

        // Step 2: stop_for_doc
        manager.stop_for_doc(doc_id, false);

        let status = manager.server_status_for_doc(doc_id);
        assert!(matches!(status, Some((_, ServerStatus::Stopped))));
        assert!(manager.diagnostics_for_path(&path).is_empty());
        assert!(manager.pool.contains_key(&pool_key));

        // Step 3: restart_for_doc
        manager.restart_for_doc(doc_id, |_| Some(("fn main() {}\n".to_string(), 7)));

        let status2 = manager.server_status_for_doc(doc_id);
        assert!(matches!(status2, Some((_, ServerStatus::Initializing))));

        let doc = manager.docs.get(&doc_id).unwrap();
        assert_eq!(doc.version, 1);
        assert_eq!(doc.last_synced_revision, 7);

        std::thread::sleep(Duration::from_millis(100));

        let out_content = std::fs::read_to_string(&out_file).unwrap_or_default();
        assert!(out_content.contains("initialize"));

        let _ = std::fs::remove_file(&out_file);
        let _ = std::fs::remove_file(&script_path);
    }
    #[test]
    fn test_finding_1_and_2() {
        let mut config = crate::config::LspConfig::default();
        let mut manager = LspManager::new(config.clone(), PathBuf::from("/"));
        assert!(
            manager
                .ensure_document_open(
                    crate::layout_tree::DocId(1),
                    Path::new("/a.rs"),
                    crate::syntax::LanguageId::Rust,
                    "",
                    1,
                    None
                )
                .is_none()
        );

        config.languages.insert(
            crate::syntax::LanguageId::Rust,
            crate::config::LspLanguageConfig {
                enabled: true,
                format_on_save: None,
                cmd: Some(vec!["my-custom-rust-analyzer".to_string()]),
                root_markers: Some(vec![".my-root".to_string()]),
                formatter: crate::config::FormatterSetting::InheritPreset,
            },
        );
        let mut manager2 = LspManager::new(config, PathBuf::from("/"));
        let key = manager2
            .ensure_document_open(
                crate::layout_tree::DocId(1),
                Path::new("/a.rs"),
                crate::syntax::LanguageId::Rust,
                "",
                1,
                None,
            )
            .unwrap();
        let entry = manager2.pool.get(&key).unwrap();
        assert_eq!(entry.cmd, vec!["my-custom-rust-analyzer".to_string()]);
    }

    #[test]
    fn test_finding_4_startup_edits_not_lost() {
        let mut config = crate::config::LspConfig::default();
        config.languages.insert(
            crate::syntax::LanguageId::Rust,
            crate::config::LspLanguageConfig {
                enabled: true,
                format_on_save: None,
                cmd: None,
                root_markers: None,
                formatter: crate::config::FormatterSetting::InheritPreset,
            },
        );
        let mut manager = LspManager::new(config, PathBuf::from("/"));
        manager.ensure_document_open(
            crate::layout_tree::DocId(1),
            Path::new("/a.rs"),
            crate::syntax::LanguageId::Rust,
            "",
            1,
            None,
        );
        manager.flush_document_changes(crate::layout_tree::DocId(1), "new text", 2);
        assert_ne!(
            manager
                .docs
                .get(&crate::layout_tree::DocId(1))
                .unwrap()
                .last_synced_revision,
            2
        );
    }

    #[test]
    fn reload_config_detaches_disabled_languages_and_keeps_enabled() {
        let mut cfg = LspConfig::default();
        cfg.languages.insert(
            LanguageId::Rust,
            crate::config::LspLanguageConfig {
                enabled: true,
                cmd: None,
                root_markers: None,
                formatter: crate::config::FormatterSetting::InheritPreset,
                format_on_save: None,
            },
        );
        cfg.languages.insert(
            LanguageId::Go,
            crate::config::LspLanguageConfig {
                enabled: true,
                cmd: None,
                root_markers: None,
                formatter: crate::config::FormatterSetting::InheritPreset,
                format_on_save: None,
            },
        );
        let mut manager = LspManager::new(cfg, PathBuf::from("/tmp"));
        let (tx1, _rx1) = mpsc::channel();
        let (_stx1, crx1) = mpsc::channel();
        let mut c1 = LspClient::from_headless_streams(
            Box::new(ChannelReader {
                rx: crx1,
                buffer: Vec::new(),
            }),
            Box::new(ChannelWriter { tx: tx1 }),
            PathBuf::from("/tmp"),
            "rust".to_string(),
        );
        c1.status = ServerStatus::Ready;
        manager.insert_headless_client(
            "rust::/tmp".to_string(),
            "rust".to_string(),
            PathBuf::from("/tmp"),
            c1,
        );

        let (tx2, _rx2) = mpsc::channel();
        let (_stx2, crx2) = mpsc::channel();
        let mut c2 = LspClient::from_headless_streams(
            Box::new(ChannelReader {
                rx: crx2,
                buffer: Vec::new(),
            }),
            Box::new(ChannelWriter { tx: tx2 }),
            PathBuf::from("/tmp"),
            "go".to_string(),
        );
        c2.status = ServerStatus::Ready;
        manager.insert_headless_client(
            "go::/tmp".to_string(),
            "go".to_string(),
            PathBuf::from("/tmp"),
            c2,
        );

        manager.ensure_document_open(
            DocId(1),
            Path::new("/tmp/a.rs"),
            LanguageId::Rust,
            "",
            0,
            Some("rust::/tmp"),
        );
        manager.ensure_document_open(
            DocId(2),
            Path::new("/tmp/b.go"),
            LanguageId::Go,
            "",
            0,
            Some("go::/tmp"),
        );

        let mut new_cfg = LspConfig::default();
        new_cfg.languages.insert(
            LanguageId::Rust,
            crate::config::LspLanguageConfig {
                enabled: false,
                cmd: None,
                root_markers: None,
                formatter: crate::config::FormatterSetting::InheritPreset,
                format_on_save: None,
            },
        );
        new_cfg.languages.insert(
            LanguageId::Go,
            crate::config::LspLanguageConfig {
                enabled: true,
                cmd: None,
                root_markers: None,
                formatter: crate::config::FormatterSetting::InheritPreset,
                format_on_save: None,
            },
        );
        let detached = manager.reload_config(new_cfg);
        assert_eq!(detached, vec![DocId(1)]);
        assert!(manager.document_uri(DocId(1)).is_none());
        assert!(manager.document_uri(DocId(2)).is_some());
    }

    #[test]
    fn ensure_document_open_rejects_relative_path_without_registering_empty_uri() {
        let mut cfg = LspConfig::default();
        cfg.languages.insert(
            LanguageId::Rust,
            crate::config::LspLanguageConfig {
                enabled: true,
                cmd: None,
                root_markers: None,
                formatter: crate::config::FormatterSetting::InheritPreset,
                format_on_save: None,
            },
        );
        let mut manager = LspManager::new(cfg, PathBuf::from("/tmp"));
        let res = manager.ensure_document_open(
            DocId(1),
            Path::new("relative/main.rs"),
            LanguageId::Rust,
            "",
            0,
            None,
        );
        assert!(res.is_none());
        assert!(manager.document_uri(DocId(1)).is_none());
    }

    #[test]
    fn cancel_request_scoped_to_connection_and_generation() {
        let mut manager = LspManager::new(LspConfig::default(), PathBuf::from("/tmp"));
        let (tx1, _rx1) = mpsc::channel();
        let (_stx1, crx1) = mpsc::channel();
        let mut c1 = LspClient::from_headless_streams(
            Box::new(ChannelReader {
                rx: crx1,
                buffer: Vec::new(),
            }),
            Box::new(ChannelWriter { tx: tx1 }),
            PathBuf::from("/tmp"),
            "rust".to_string(),
        );
        c1.status = ServerStatus::Ready;
        manager.insert_headless_client(
            "rust::/tmp".to_string(),
            "rust".to_string(),
            PathBuf::from("/tmp"),
            c1,
        );

        let (tx2, _rx2) = mpsc::channel();
        let (_stx2, crx2) = mpsc::channel();
        let mut c2 = LspClient::from_headless_streams(
            Box::new(ChannelReader {
                rx: crx2,
                buffer: Vec::new(),
            }),
            Box::new(ChannelWriter { tx: tx2 }),
            PathBuf::from("/tmp"),
            "go".to_string(),
        );
        c2.status = ServerStatus::Ready;
        manager.insert_headless_client(
            "go::/tmp".to_string(),
            "go".to_string(),
            PathBuf::from("/tmp"),
            c2,
        );

        manager.ensure_document_open(
            DocId(1),
            Path::new("/tmp/a.rs"),
            LanguageId::Rust,
            "",
            0,
            Some("rust::/tmp"),
        );
        manager.ensure_document_open(
            DocId(2),
            Path::new("/tmp/b.go"),
            LanguageId::Go,
            "",
            0,
            Some("go::/tmp"),
        );

        let h1 = manager
            .send_request(
                DocId(1),
                0,
                LspRequestKind::Format,
                (0, 0),
                serde_json::json!({}),
            )
            .unwrap();
        let h2 = manager
            .send_request(
                DocId(2),
                0,
                LspRequestKind::Format,
                (0, 0),
                serde_json::json!({}),
            )
            .unwrap();
        assert_eq!(h1.id, h2.id);

        // Cancelling h1 must NOT cancel h2 on the Go client.
        manager.cancel_request(&h1);
        assert!(manager.pool.get("go::/tmp").unwrap().client.pending_len() == 1);
        assert!(manager.pool.get("rust::/tmp").unwrap().client.pending_len() == 0);

        // Cancelling with a stale generation must NOT cancel h2 either.
        let mut stale = h2.clone();
        stale.generation += 99;
        manager.cancel_request(&stale);
        assert!(manager.pool.get("go::/tmp").unwrap().client.pending_len() == 1);
    }
}
