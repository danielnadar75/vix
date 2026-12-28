use crate::app::{Cursor, JumpList, LastVisual, Viewport};
use crate::buffer::Buffer;
use crate::history::History;
use crate::layout_tree::{DocId, PaneId};
use crate::osc::AgentState;
use crate::syntax::{LanguageId, SyntaxState};
use crate::terminal_buf::{BufferKind, TerminalSession};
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
            cursor: Cursor::default(),
            viewport: Viewport::default(),
            jump_list: JumpList::default(),
            visual_anchor: None,
            last_visual: None,
            last_visual_lines: None,
        }
    }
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
}
