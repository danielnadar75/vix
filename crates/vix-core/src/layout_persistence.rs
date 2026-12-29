use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::layout_tree::SplitAxis;
use crate::terminal_buf::BufferKind;
use crate::workspace_hub::WorkspaceId;

pub const LAYOUT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PersistedSessionKind {
    Terminal,
    Agent,
}

impl PersistedSessionKind {
    pub fn from_buffer_kind(kind: BufferKind) -> Self {
        match kind {
            BufferKind::Agent => Self::Agent,
            BufferKind::Terminal | BufferKind::File => Self::Terminal,
        }
    }

    pub fn into_buffer_kind(self) -> BufferKind {
        match self {
            Self::Agent => BufferKind::Agent,
            Self::Terminal => BufferKind::Terminal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PersistedPane {
    File {
        path: Option<PathBuf>,
        line: usize,
        col: usize,
    },
    Terminal {
        session_kind: PersistedSessionKind,
        cwd: PathBuf,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        custom_name: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PersistedSplitNode {
    Leaf(PersistedPane),
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<PersistedSplitNode>,
        second: Box<PersistedSplitNode>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedTab {
    pub custom_title: Option<String>,
    pub layout: PersistedSplitNode,
    pub active_pane_index: usize,
    pub zoomed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedWorkspaceLayout {
    pub version: u32,
    pub active_tab: usize,
    pub tabs: Vec<PersistedTab>,
}

/// Resolve the per-workspace layout JSON path (`<store_dir>/layouts/<ws_id>.json`).
pub fn layout_file_path_for_store(store_path: &Path, ws_id: &WorkspaceId) -> PathBuf {
    let base_dir = store_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    base_dir.join("layouts").join(format!("{}.json", ws_id.0))
}

/// Atomically persist `layout` to `<store_dir>/layouts/<ws_id>.json`.
pub fn save_workspace_layout(
    store_path: &Path,
    ws_id: &WorkspaceId,
    layout: &PersistedWorkspaceLayout,
) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    let target_path = layout_file_path_for_store(store_path, ws_id);
    let layouts_dir = target_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(layouts_dir)
        .map_err(|e| format!("Failed to create '{}': {e}", layouts_dir.display()))?;

    let json = serde_json::to_string_pretty(layout)
        .map_err(|e| format!("Failed to serialize workspace layout: {e}"))?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = layouts_dir.join(format!(
        ".{}.json.tmp.{}.{nanos}.{seq}",
        ws_id.0,
        std::process::id()
    ));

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

    if let Err(e) = fs::rename(&tmp_path, &target_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to rename '{}' to '{}': {e}",
            tmp_path.display(),
            target_path.display()
        ));
    }

    Ok(())
}

/// Load `<store_dir>/layouts/<ws_id>.json`, returning `Ok(None)` when absent or
/// `Err(warning)` when unreadable, corrupt, or from an unsupported schema version.
pub fn load_workspace_layout(
    store_path: &Path,
    ws_id: &WorkspaceId,
) -> Result<Option<PersistedWorkspaceLayout>, String> {
    let target_path = layout_file_path_for_store(store_path, ws_id);
    let raw = match fs::read_to_string(&target_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "Failed to read workspace layout '{}': {e}",
                target_path.display()
            ));
        }
    };

    let raw_val = serde_json::from_str::<serde_json::Value>(&raw)
        .map_err(|e| format!("Corrupt workspace layout '{}': {e}", target_path.display()))?;

    if let Some(version) = raw_val.get("version").and_then(serde_json::Value::as_u64)
        && version != u64::from(LAYOUT_VERSION)
    {
        return Err(format!(
            "Unsupported workspace layout version {version} in '{}' (expected {LAYOUT_VERSION})",
            target_path.display()
        ));
    }

    let parsed = serde_json::from_value::<PersistedWorkspaceLayout>(raw_val)
        .map_err(|e| format!("Corrupt workspace layout '{}': {e}", target_path.display()))?;

    if parsed.version != LAYOUT_VERSION {
        return Err(format!(
            "Unsupported workspace layout version {} in '{}' (expected {LAYOUT_VERSION})",
            parsed.version,
            target_path.display()
        ));
    }

    Ok(Some(parsed))
}

/// Remove `<store_dir>/layouts/<ws_id>.json` if present (`NotFound` is a clean no-op).
pub fn remove_workspace_layout(store_path: &Path, ws_id: &WorkspaceId) -> Result<(), String> {
    let target_path = layout_file_path_for_store(store_path, ws_id);
    match fs::remove_file(&target_path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "Failed to remove workspace layout '{}': {e}",
            target_path.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LAYOUT_VERSION, PersistedPane, PersistedSplitNode, PersistedTab, PersistedWorkspaceLayout,
        layout_file_path_for_store, load_workspace_layout, remove_workspace_layout,
        save_workspace_layout,
    };
    use crate::app::AppState;
    use crate::buffer::Buffer;
    use crate::command::Command;
    use crate::config::Config;
    use crate::layout_tree::{SplitAxis, SplitNode};
    use crate::terminal_buf::{BufferKind, TerminalSession};
    use crate::workspace_hub::WorkspaceId;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "vix_layout_persist_{label}_{}_{nanos}_{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trip_multi_tab_splits_zoom_cursors_and_terminal_placeholders() {
        let tmp = make_temp_dir("round_trip");
        let root = tmp.join("project");
        let src_dir = root.join("src");
        let sub_dir = root.join("sub_agent");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&sub_dir).unwrap();

        let main_rs = src_dir.join("main.rs");
        let lib_rs = src_dir.join("lib.rs");
        fs::write(
            &main_rs,
            "fn zero() {}\nfn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\nfn five() {}\n",
        )
        .unwrap();
        fs::write(&lib_rs, "pub mod a;\npub mod b;\npub mod c;\n").unwrap();

        let canon_root = fs::canonicalize(&root).unwrap();
        let canon_main = fs::canonicalize(&main_rs).unwrap();
        let canon_lib = fs::canonicalize(&lib_rs).unwrap();
        let canon_sub = fs::canonicalize(&sub_dir).unwrap();

        let cfg = Config::default();
        let mut app = AppState::new_in(canon_root.clone(), vec![Buffer::empty()], &cfg);

        // Tab 1: left pane = headless Agent session (title: "claude", launch_cwd: sub_dir),
        // right pane = src/main.rs at (line: 4, col: 2), active & zoomed, custom_title: "agent + code".
        let mut agent = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        agent.meta.title = Some("claude".to_string());
        agent.meta.launch_cwd = Some(canon_sub.clone());
        agent.meta.cwd = Some(canon_sub.clone());
        app.attach_terminal_session(agent, None);
        app.dispatch(Command::ExitTerminalMode);

        app.dispatch(Command::TabRename("agent + code".to_string()));
        app.dispatch(Command::SplitPane {
            axis: SplitAxis::Vertical,
            path: Some(canon_main.clone()),
        });
        app.cursor.line = 4;
        app.cursor.col = 2;
        app.cursor.desired_display_col = app.buffer.display_col_for_grapheme(4, 2);
        app.dispatch(Command::ToggleZoomPane);
        assert!(app.has_zoomed_pane());
        assert_eq!(app.cursor.line, 4);
        assert_eq!(app.cursor.col, 2);

        // Tab 2 (auto-titled): horizontal split of src/lib.rs at (line: 1, col: 0) and unnamed [No Name] buffer,
        // plus adjust horizontal split ratio.
        app.dispatch(Command::TabNew {
            path: Some(canon_lib.clone()),
        });
        app.cursor.line = 1;
        app.cursor.col = 0;
        app.cursor.desired_display_col = 0;
        app.dispatch(Command::SplitPane {
            axis: SplitAxis::Horizontal,
            path: None,
        });
        app.dispatch(Command::SwitchBuffer(1));
        assert_eq!(app.buffer.path(), None);
        app.dispatch(Command::ResizePane {
            axis: SplitAxis::Horizontal,
            grow: true,
            steps: 1,
        });
        let expected_tab2_ratio = match &app.layout {
            SplitNode::Split {
                axis: SplitAxis::Horizontal,
                ratio,
                ..
            } => *ratio,
            other => panic!("expected horizontal split in Tab 2, got {other:?}"),
        };
        assert!(
            (expected_tab2_ratio - 0.45).abs() < 1e-5,
            "growing bottom pane should adjust top/bottom ratio to 0.45, got {expected_tab2_ratio}"
        );

        // Switch back to Tab 1 so Tab 1 is active on save.
        app.dispatch(Command::SelectTabByIndex(1));
        assert_eq!(app.active_tab_index(), 1);
        assert!(app.has_zoomed_pane());

        let exported = app.export_persisted_layout();
        assert_eq!(exported.version, LAYOUT_VERSION);
        assert_eq!(exported.active_tab, 0);
        assert_eq!(exported.tabs.len(), 2);

        let store_path = tmp.join("state").join("workspaces.json");
        let ws_id = WorkspaceId("ws_test".to_string());
        let expected_layout_file = tmp.join("state").join("layouts").join("ws_test.json");
        assert_eq!(
            layout_file_path_for_store(&store_path, &ws_id),
            expected_layout_file
        );

        save_workspace_layout(&store_path, &ws_id, &exported).expect("atomic save succeeds");
        assert!(expected_layout_file.is_file());
        // Verify no leftover temp files remain in layouts/.
        let entries: Vec<_> = fs::read_dir(expected_layout_file.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1);

        let loaded = load_workspace_layout(&store_path, &ws_id)
            .expect("load succeeds")
            .expect("layout exists");
        assert_eq!(loaded, exported);

        let mut restored = AppState::new_in(canon_root.clone(), vec![Buffer::empty()], &cfg);
        assert!(restored.can_restore_startup_layout());
        // Pre-populate buffer marks on AppState and verify apply_persisted_layout clears them.
        restored.marks.insert('a', (2, 1));
        restored.marks.insert('z', (0, 0));
        restored.apply_persisted_layout(loaded);
        assert!(
            restored.marks.is_empty(),
            "apply_persisted_layout must clear pre-existing AppState buffer marks"
        );
        restored.dispatch(Command::JumpToMark {
            mark: 'a',
            exact_col: true,
        });
        assert_eq!(restored.cursor.line, 4);
        assert_eq!(restored.cursor.col, 2);

        assert_eq!(restored.tab_count(), 2);
        assert_eq!(restored.active_tab_index(), 1);
        assert_eq!(
            restored.tabs[0].custom_title.as_deref(),
            Some("agent + code")
        );
        assert!(restored.has_zoomed_pane());
        assert!(restored.is_active_pane_zoomed());
        assert_eq!(
            restored
                .buffer
                .path()
                .and_then(|p| fs::canonicalize(p).ok()),
            Some(canon_main.clone())
        );
        assert_eq!(restored.cursor.line, 4);
        assert_eq!(restored.cursor.col, 2);
        assert_eq!(restored.mode, crate::key::Mode::Normal);
        assert!(!restored.has_live_terminals());

        // Inspect left pane in Tab 1: exited BufferKind::Agent placeholder in canon_sub with "claude"
        // and custom_name == None (since it was auto-titled, not user-renamed).
        let tab1_panes = restored.layout.pane_ids();
        assert_eq!(tab1_panes.len(), 2);
        let left_pane_id = tab1_panes[0];
        let right_pane_id = tab1_panes[1];
        assert_eq!(restored.active_pane, right_pane_id);
        let left_doc_id = restored.other_panes[&left_pane_id].doc_id;
        let left_doc = &restored.other_docs[&left_doc_id];
        let left_buf_text = left_doc.buffer.line_str(0);
        assert!(
            left_buf_text.contains(":TermRestart"),
            "placeholder text should hint :TermRestart, got: {left_buf_text:?}"
        );
        assert!(
            !left_buf_text.contains(":RestartTerminal"),
            "placeholder text must not mention nonexistent :RestartTerminal: {left_buf_text:?}"
        );
        let left_term = left_doc
            .terminal
            .as_ref()
            .expect("left pane should be a restored terminal placeholder");
        assert_eq!(left_term.meta.kind, BufferKind::Agent);
        assert_eq!(left_term.meta.exited, Some(0));
        assert_eq!(
            left_term.meta.launch_cwd.as_deref(),
            Some(canon_sub.as_path())
        );
        assert_eq!(left_term.meta.custom_name, None);
        assert_eq!(left_term.meta.display_title(), "claude");
        assert!(left_term.is_vi_mode());
        assert!(left_doc.buffer.is_virtual());
        assert!(left_doc.buffer.is_read_only());

        // (a) Verify un-renamed restored placeholder keeps custom_name == None after restart()
        // so feeding an OSC 2 sequence dynamically updates display_title().
        {
            let left_term_mut = restored
                .other_docs
                .get_mut(&left_doc_id)
                .unwrap()
                .terminal
                .as_mut()
                .unwrap();
            left_term_mut.restart(80, 24, false).unwrap();
            assert!(left_term_mut.is_live());
            assert_eq!(left_term_mut.meta.kind, BufferKind::Agent);
            assert_eq!(
                left_term_mut.meta.launch_cwd.as_deref(),
                Some(canon_sub.as_path())
            );
            assert_eq!(left_term_mut.meta.custom_name, None);
            let _ = left_term_mut.feed_bytes(b"\x1b]2;dynamic-title\x07");
            assert_eq!(left_term_mut.meta.display_title(), "dynamic-title");
        }

        // (b) Verify a user-renamed session (custom_name = Some("pinned-agent")) preserves
        // custom_name across export -> save -> load -> apply_persisted_layout -> restart().
        let mut renamed_app = AppState::new_in(canon_root.clone(), vec![Buffer::empty()], &cfg);
        let mut pinned = TerminalSession::new_headless(80, 24, "claude", BufferKind::Agent);
        pinned.meta.title = Some("claude".to_string());
        pinned.meta.custom_name = Some("pinned-agent".to_string());
        pinned.meta.launch_cwd = Some(canon_sub.clone());
        pinned.meta.cwd = Some(canon_sub.clone());
        renamed_app.attach_terminal_session(pinned, None);
        renamed_app.dispatch(Command::ExitTerminalMode);

        let ws_pinned = WorkspaceId("ws_pinned".to_string());
        let exported_pinned = renamed_app.export_persisted_layout();
        save_workspace_layout(&store_path, &ws_pinned, &exported_pinned).unwrap();
        let loaded_pinned = load_workspace_layout(&store_path, &ws_pinned)
            .unwrap()
            .unwrap();
        assert_eq!(loaded_pinned, exported_pinned);

        let mut restored_pinned = AppState::new_in(canon_root.clone(), vec![Buffer::empty()], &cfg);
        restored_pinned.apply_persisted_layout(loaded_pinned);
        {
            let sess = restored_pinned
                .terminal
                .as_mut()
                .expect("active restored pane should be pinned-agent placeholder");
            assert_eq!(sess.meta.custom_name.as_deref(), Some("pinned-agent"));
            assert_eq!(sess.meta.display_title(), "pinned-agent");
            sess.restart(80, 24, false).unwrap();
            assert_eq!(sess.meta.custom_name.as_deref(), Some("pinned-agent"));
            let _ = sess.feed_bytes(b"\x1b]2;ignored-osc-title\x07");
            assert_eq!(sess.meta.display_title(), "pinned-agent");
        }
        drop(restored_pinned);
        remove_workspace_layout(&store_path, &ws_pinned).unwrap();

        // Switch to Tab 2 and verify auto-title, horizontal split ratio, src/lib.rs cursor (1, 0), and unnamed buffer.
        restored.dispatch(Command::SelectTabByIndex(2));
        assert_eq!(restored.tabs[1].custom_title, None);
        let restored_tab2_ratio = match &restored.layout {
            SplitNode::Split {
                axis: SplitAxis::Horizontal,
                ratio,
                ..
            } => *ratio,
            other => panic!("expected horizontal split in restored Tab 2, got {other:?}"),
        };
        assert!((restored_tab2_ratio - expected_tab2_ratio).abs() < 1e-5);
        let tab2_panes = restored.layout.pane_ids();
        assert_eq!(tab2_panes.len(), 2);
        // Bottom pane was active in Tab 2 (unnamed [No Name] buffer); top pane is src/lib.rs at (1, 0).
        assert_eq!(restored.active_pane, tab2_panes[1]);
        assert_eq!(restored.buffer.path(), None);
        let top_pane = &restored.other_panes[&tab2_panes[0]];
        assert_eq!(top_pane.cursor.line, 1);
        assert_eq!(top_pane.cursor.col, 0);
        let top_doc = &restored.other_docs[&top_pane.doc_id];
        assert_eq!(
            top_doc.buffer.path().and_then(|p| fs::canonicalize(p).ok()),
            Some(canon_lib)
        );

        // Also verify canonical file deduplication: two splits viewing the same file share one DocId!
        let dedup_layout = PersistedWorkspaceLayout {
            version: LAYOUT_VERSION,
            active_tab: 0,
            tabs: vec![PersistedTab {
                custom_title: None,
                layout: PersistedSplitNode::Split {
                    axis: SplitAxis::Vertical,
                    ratio: 0.5,
                    first: Box::new(PersistedSplitNode::Leaf(PersistedPane::File {
                        path: Some(canon_main.clone()),
                        line: 1,
                        col: 0,
                    })),
                    second: Box::new(PersistedSplitNode::Leaf(PersistedPane::File {
                        path: Some(canon_root.join("src/../src/main.rs")),
                        line: 3,
                        col: 2,
                    })),
                },
                active_pane_index: 1,
                zoomed: false,
            }],
        };
        let mut dedup_state = AppState::new_in(canon_root, vec![Buffer::empty()], &cfg);
        dedup_state.apply_persisted_layout(dedup_layout);
        assert_eq!(
            dedup_state.doc_count(),
            1,
            "two panes pointing to the same canonical file must share a single DocId"
        );
        let dedup_panes = dedup_state.layout.pane_ids();
        assert_eq!(
            dedup_state.other_panes[&dedup_panes[0]].doc_id,
            dedup_state.active_doc
        );
        assert_eq!(dedup_state.other_panes[&dedup_panes[0]].cursor.line, 1);
        assert_eq!(dedup_state.cursor.line, 3);

        remove_workspace_layout(&store_path, &ws_id).unwrap();
        assert!(!expected_layout_file.exists());
        assert_eq!(load_workspace_layout(&store_path, &ws_id).unwrap(), None);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn restore_clamps_shortened_files_handles_missing_dirs_and_rejects_corrupt_json() {
        let tmp = make_temp_dir("clamp_corrupt");
        let root = tmp.join("project");
        let src_dir = root.join("src");
        fs::create_dir_all(&src_dir).unwrap();

        let main_rs = src_dir.join("main.rs");
        fs::write(
            &main_rs,
            "fn l0() {}\nfn l1() {}\nfn l2() {}\nfn l3() {}\nfn l4_long() {}\n",
        )
        .unwrap();

        let cfg = Config::default();
        let (buf, _) = Buffer::open_or_new(&main_rs).unwrap();
        let mut app = AppState::new_in(root.clone(), vec![buf], &cfg);
        app.cursor.line = 4;
        app.cursor.col = 5;
        app.cursor.desired_display_col = 5;

        // Add a second split whose path's parent will fail Buffer::open_or_new (parent is a regular file: main.rs/nested.rs),
        // plus a third split inside a deleted directory (removed_dir/gone.rs).
        let mut persisted = app.export_persisted_layout();
        let bad_parent_path = main_rs.join("nested.rs");
        let missing_dir_path = root.join("removed_branch_dir").join("gone.rs");
        persisted.tabs[0].layout = PersistedSplitNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.6,
            first: Box::new(PersistedSplitNode::Leaf(PersistedPane::File {
                path: Some(main_rs.clone()),
                line: 4,
                col: 5,
            })),
            second: Box::new(PersistedSplitNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(PersistedSplitNode::Leaf(PersistedPane::File {
                    path: Some(bad_parent_path.clone()),
                    line: 20,
                    col: 10,
                })),
                second: Box::new(PersistedSplitNode::Leaf(PersistedPane::File {
                    path: Some(missing_dir_path),
                    line: 15,
                    col: 8,
                })),
            }),
        };
        persisted.tabs[0].active_pane_index = 0;

        // Shorten src/main.rs to 1 short line ("hi") BEFORE apply_persisted_layout!
        fs::write(&main_rs, "hi").unwrap();

        let mut restored = AppState::new_in(root.clone(), vec![Buffer::empty()], &cfg);
        restored.apply_persisted_layout(persisted);

        assert_eq!(restored.pane_count(), 3);
        assert_eq!(restored.buffer.line_count(), 1);
        assert_eq!(restored.cursor.line, 0);
        assert_eq!(restored.cursor.col, 1);
        assert_eq!(restored.cursor.desired_display_col, 1);

        // (a) Failed-open saved file (bad_parent_path: main.rs/nested.rs) exposes a restore warning message.
        assert!(
            restored.message.as_ref().is_some_and(|m| {
                m.kind == crate::app::MessageKind::Error
                    && m.text.contains("Layout restore warning: failed to open")
            }),
            "expected restore warning message for failed-open file, got: {:?}",
            restored.message
        );

        // Verify fallback panes also clamped to (0, 0) without panicking.
        let panes = restored.layout.pane_ids();
        let p_bad_parent = &restored.other_panes[&panes[1]];
        assert_eq!(p_bad_parent.cursor.line, 0);
        assert_eq!(p_bad_parent.cursor.col, 0);
        assert_eq!(
            restored.other_docs[&p_bad_parent.doc_id].buffer.path(),
            None
        );

        let p_missing_dir = &restored.other_panes[&panes[2]];
        assert_eq!(p_missing_dir.cursor.line, 0);
        assert_eq!(p_missing_dir.cursor.col, 0);

        // (b) Re-exporting the untouched fallback pane preserves Some(bad_parent_path) + (20, 10).
        let reexported = restored.export_persisted_layout();
        match &reexported.tabs[0].layout {
            PersistedSplitNode::Split { second, .. } => match second.as_ref() {
                PersistedSplitNode::Split { first, .. } => assert_eq!(
                    first.as_ref(),
                    &PersistedSplitNode::Leaf(PersistedPane::File {
                        path: Some(bad_parent_path.clone()),
                        line: 20,
                        col: 10,
                    })
                ),
                other => panic!("expected nested split, got {other:?}"),
            },
            other => panic!("expected outer split, got {other:?}"),
        }

        // (c) Editing the fallback pane replaces the saved entry cleanly; and two panes pointing
        // at the same failed canon_key preserve both panes until switched/edited.
        restored.focus_pane(panes[1]);
        restored.dispatch(Command::EnterInsertMode(
            crate::command::InsertPosition::BeforeCursor,
        ));
        restored.dispatch(Command::InsertChar('x'));
        restored.dispatch(Command::ExitInsertMode);
        let reexported_after_edit = restored.export_persisted_layout();
        match &reexported_after_edit.tabs[0].layout {
            PersistedSplitNode::Split { second, .. } => match second.as_ref() {
                PersistedSplitNode::Split { first, .. } => assert_eq!(
                    first.as_ref(),
                    &PersistedSplitNode::Leaf(PersistedPane::File {
                        path: None,
                        line: 0,
                        col: 0,
                    })
                ),
                other => panic!("expected nested split, got {other:?}"),
            },
            other => panic!("expected outer split, got {other:?}"),
        }

        // Also verify two panes pointing at the same failed canon_key both retain their saved entries,
        // and switching one pane to main.rs replaces only that pane's exported entry.
        let dup_failed_layout = PersistedWorkspaceLayout {
            version: LAYOUT_VERSION,
            active_tab: 0,
            tabs: vec![PersistedTab {
                custom_title: None,
                layout: PersistedSplitNode::Split {
                    axis: SplitAxis::Vertical,
                    ratio: 0.5,
                    first: Box::new(PersistedSplitNode::Leaf(PersistedPane::File {
                        path: Some(bad_parent_path.clone()),
                        line: 12,
                        col: 3,
                    })),
                    second: Box::new(PersistedSplitNode::Leaf(PersistedPane::File {
                        path: Some(bad_parent_path.clone()),
                        line: 34,
                        col: 7,
                    })),
                },
                active_pane_index: 0,
                zoomed: false,
            }],
        };
        let mut dup_restored = AppState::new_in(root.clone(), vec![Buffer::empty()], &cfg);
        dup_restored.apply_persisted_layout(dup_failed_layout.clone());
        assert_eq!(dup_restored.export_persisted_layout(), dup_failed_layout);
        dup_restored.dispatch(Command::OpenFile {
            path: main_rs.clone(),
            force: false,
        });
        let dup_after_switch = dup_restored.export_persisted_layout();
        match &dup_after_switch.tabs[0].layout {
            PersistedSplitNode::Split { first, second, .. } => {
                assert_eq!(
                    first.as_ref(),
                    &PersistedSplitNode::Leaf(PersistedPane::File {
                        path: Some(main_rs.clone()),
                        line: 0,
                        col: 0,
                    })
                );
                assert_eq!(
                    second.as_ref(),
                    &PersistedSplitNode::Leaf(PersistedPane::File {
                        path: Some(bad_parent_path),
                        line: 34,
                        col: 7,
                    })
                );
            }
            other => panic!("expected vertical split, got {other:?}"),
        }

        // Corrupt JSON and version: 99 must return Err(...) warning strings without panicking.
        let store_path = tmp.join("state").join("workspaces.json");
        let ws_corrupt = WorkspaceId("ws_corrupt".to_string());
        let corrupt_file = layout_file_path_for_store(&store_path, &ws_corrupt);
        fs::create_dir_all(corrupt_file.parent().unwrap()).unwrap();
        fs::write(&corrupt_file, "{not valid json!!!").unwrap();
        let err_corrupt = load_workspace_layout(&store_path, &ws_corrupt)
            .expect_err("corrupt JSON must return Err warning");
        assert!(!err_corrupt.is_empty());

        let ws_v99 = WorkspaceId("ws_v99".to_string());
        let v99_file = layout_file_path_for_store(&store_path, &ws_v99);
        fs::write(&v99_file, r#"{"version": 99, "active_tab": 0, "tabs": []}"#).unwrap();
        let err_v99 = load_workspace_layout(&store_path, &ws_v99)
            .expect_err("unsupported version 99 must return Err warning");
        assert!(err_v99.contains("99"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn restore_long_wrapped_line_on_zero_viewport_avoids_quadratic_work() {
        let tmp = make_temp_dir("long_wrapped_restore");
        let root = tmp.join("project");
        fs::create_dir_all(&root).unwrap();

        let long_file = root.join("long.txt");
        let content = "a".repeat(100_000);
        fs::write(&long_file, &content).unwrap();

        let layout = PersistedWorkspaceLayout {
            version: LAYOUT_VERSION,
            active_tab: 0,
            tabs: vec![PersistedTab {
                custom_title: None,
                layout: PersistedSplitNode::Leaf(PersistedPane::File {
                    path: Some(long_file),
                    line: 0,
                    col: 99_999,
                }),
                active_pane_index: 0,
                zoomed: false,
            }],
        };

        let cfg = Config::default();
        let mut restored = AppState::new_in(root, vec![Buffer::empty()], &cfg);
        restored.wrap = true;
        assert_eq!(restored.viewport.width, 0);
        assert_eq!(restored.viewport.height, 0);

        let start = std::time::Instant::now();
        restored.apply_persisted_layout(layout);
        assert_eq!(restored.cursor.line, 0);
        assert_eq!(restored.cursor.col, 99_999);

        let active = restored.active_pane;
        restored.set_pane_viewport_size(active, 80, 24);
        assert_eq!(restored.cursor.line, 0);
        assert_eq!(restored.cursor.col, 99_999);

        restored.set_pane_viewport_size(active, 1, 1);
        assert_eq!(restored.cursor.line, 0);
        assert_eq!(restored.cursor.col, 99_999);
        assert_eq!(restored.viewport.top_row_offset, 99_999);

        let elapsed = start.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(500),
            "restoring and sizing 100k-char wrapped line took {elapsed:?} (expected < 500ms)"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn split_depth_caps_at_max_split_depth_and_round_trips_json() {
        use crate::layout_tree::MAX_SPLIT_DEPTH;

        let tmp = make_temp_dir("max_split_depth");
        let root = tmp.join("project");
        fs::create_dir_all(&root).unwrap();
        let extra_file = root.join("extra.rs");
        fs::write(&extra_file, "fn extra() {}\n").unwrap();

        let cfg = Config::default();
        let mut app = AppState::new_in(root.clone(), vec![Buffer::empty()], &cfg);

        for i in 0..40 {
            let axis = if i % 2 == 0 {
                SplitAxis::Vertical
            } else {
                SplitAxis::Horizontal
            };
            app.dispatch(Command::SplitPane { axis, path: None });
        }

        assert_eq!(app.pane_count(), MAX_SPLIT_DEPTH + 1);
        assert_eq!(app.other_panes.len(), MAX_SPLIT_DEPTH);
        assert_eq!(app.doc_count(), 1);
        assert_eq!(
            app.layout.pane_depth(app.active_pane),
            Some(MAX_SPLIT_DEPTH)
        );
        assert!(
            app.message.as_ref().is_some_and(|m| {
                m.kind == crate::app::MessageKind::Error
                    && m.text.contains(&MAX_SPLIT_DEPTH.to_string())
            }),
            "expected max split depth error, got: {:?}",
            app.message
        );

        // Splitting with a new file path at max depth must also refuse before allocating a DocId.
        app.dispatch(Command::SplitPane {
            axis: SplitAxis::Vertical,
            path: Some(extra_file),
        });
        assert_eq!(app.doc_count(), 1);
        assert_eq!(app.pane_count(), MAX_SPLIT_DEPTH + 1);

        let store_path = tmp.join("state").join("workspaces.json");
        let ws_id = WorkspaceId("ws_deep".to_string());
        let exported = app.export_persisted_layout();
        save_workspace_layout(&store_path, &ws_id, &exported)
            .expect("saving MAX_SPLIT_DEPTH layout succeeds");
        let loaded = load_workspace_layout(&store_path, &ws_id)
            .expect("loading MAX_SPLIT_DEPTH layout succeeds within serde_json recursion limit")
            .expect("layout exists");
        assert_eq!(loaded, exported);

        let mut restored = AppState::new_in(root, vec![Buffer::empty()], &cfg);
        restored.apply_persisted_layout(loaded);
        assert_eq!(restored.pane_count(), MAX_SPLIT_DEPTH + 1);

        let _ = fs::remove_dir_all(&tmp);
    }
}
