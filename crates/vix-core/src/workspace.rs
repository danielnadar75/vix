use crate::app::{Cursor, JumpList, LastVisual, Viewport};
use crate::buffer::Buffer;
use crate::history::History;
use crate::layout_tree::{DocId, PaneId, SplitNode, TabId};
use crate::osc::AgentState;
use crate::syntax::{LanguageId, SyntaxState};
use crate::terminal_buf::{BufferKind, TerminalSession};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug)]
pub struct Document {
    pub id: DocId,
    pub buffer: Buffer,
    pub buffer_generation: u64,
    pub history: History,
    pub marks: HashMap<char, (usize, usize)>,
    pub has_ever_edited: bool,
    pub last_cursor: (usize, usize),
    pub syntax: Option<SyntaxState>,
    pub language_override: Option<Option<LanguageId>>,
    pub terminal: Option<TerminalSession>,
    pub lsp_attached_server: Option<String>,
}

impl Document {
    pub fn new(id: DocId, buffer: Buffer) -> Self {
        Self {
            id,
            buffer,
            buffer_generation: 0,
            history: History::new(),
            marks: HashMap::new(),
            has_ever_edited: false,
            last_cursor: (0, 0),
            syntax: None,
            language_override: None,
            terminal: None,
            lsp_attached_server: None,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }
}

#[derive(Debug, Clone)]
pub struct Pane {
    pub id: PaneId,
    pub doc_id: DocId,
    pub alternate_doc: Option<DocId>,
    pub cursor: Cursor,
    pub viewport: Viewport,
    pub jump_list: JumpList,
    pub visual_anchor: Option<(usize, usize)>,
    pub last_visual: Option<LastVisual>,
    pub last_visual_lines: Option<(usize, usize)>,
}

impl Pane {
    pub fn new(id: PaneId, doc_id: DocId) -> Self {
        Self {
            id,
            doc_id,
            alternate_doc: None,
            cursor: Cursor::default(),
            viewport: Viewport::default(),
            jump_list: JumpList::default(),
            visual_anchor: None,
            last_visual: None,
            last_visual_lines: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkspaceTab {
    pub id: TabId,
    pub custom_title: Option<String>,
    pub layout: SplitNode,
    pub active_pane: PaneId,
    pub zoomed_pane: Option<PaneId>,
    pub preview_pane: Option<PaneId>,
    pub preview_doc: Option<DocId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabSummary {
    pub id: TabId,
    pub index: usize,
    pub display_name: String,
    pub is_custom_title: bool,
    pub is_active: bool,
    pub pane_count: usize,
    pub is_zoomed: bool,
    pub is_dirty: bool,
    pub is_preview: bool,
    pub primary_kind: BufferKind,
    pub agent_status: Option<AgentState>,
    pub needs_attention: bool,
    pub exited: Option<i32>,
}

pub struct BufferSummary {
    pub id: DocId,
    pub display_name: String,
    pub is_dirty: bool,
    pub is_active: bool,
    pub is_read_only: bool,
    pub is_preview: bool,
    pub kind: BufferKind,
    pub agent_status: Option<AgentState>,
    pub needs_attention: bool,
    pub exited: Option<i32>,
}

pub struct PaneView<'a> {
    pub id: PaneId,
    pub doc_id: DocId,
    pub buffer: &'a Buffer,
    pub cursor: &'a Cursor,
    pub viewport: &'a Viewport,
    pub is_dirty: bool,
    pub is_active: bool,
    pub is_preview: bool,
    pub show_welcome: bool,
    pub terminal: Option<&'a TerminalSession>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_document_new() {
        let buffer = Buffer::empty();
        let doc = Document::new(DocId(1), buffer);
        assert_eq!(doc.id, DocId(1));
    }

    #[test]
    fn test_pane_new() {
        let pane = Pane::new(PaneId(1), DocId(1));
        assert_eq!(pane.id, PaneId(1));
        assert_eq!(pane.doc_id, DocId(1));
    }

    #[test]
    fn workspace_tab_and_pane_alternate_doc_defaults() {
        let pane = Pane::new(PaneId(1), DocId(1));
        assert_eq!(pane.alternate_doc, None);

        let tab_id = TabId(1);
        let json = serde_json::to_string(&tab_id).unwrap();
        let round_trip: TabId = serde_json::from_str(&json).unwrap();
        assert_eq!(round_trip, tab_id);

        let tab = WorkspaceTab {
            id: tab_id,
            custom_title: None,
            layout: crate::layout_tree::SplitNode::Leaf(PaneId(1)),
            active_pane: PaneId(1),
            zoomed_pane: None,
            preview_pane: None,
            preview_doc: None,
        };
        assert_eq!(tab.id, TabId(1));
        assert_eq!(tab.custom_title, None);
        assert_eq!(tab.active_pane, PaneId(1));
        assert_eq!(tab.zoomed_pane, None);
        assert_eq!(tab.preview_pane, None);
        assert_eq!(tab.preview_doc, None);
    }
}
