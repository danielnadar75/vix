use crate::{Buffer, Cursor};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum EditOp {
    Insert { char_idx: usize, text: String },
    Delete { char_idx: usize, text: String },
}

impl EditOp {
    pub fn invert(&self) -> Self {
        match self {
            EditOp::Insert { char_idx, text } => EditOp::Delete {
                char_idx: *char_idx,
                text: text.clone(),
            },
            EditOp::Delete { char_idx, text } => EditOp::Insert {
                char_idx: *char_idx,
                text: text.clone(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction {
    pub ops: Vec<EditOp>,
    pub before_cursor: Cursor,
    pub after_cursor: Cursor,
    pub revision_before: u64,
    pub revision_after: u64,
}

#[derive(Debug, Clone)]
struct ActiveGroup {
    before_cursor: Cursor,
    ops: Vec<EditOp>,
}

#[derive(Debug, Clone, Default)]
pub struct History {
    undo_stack: Vec<Transaction>,
    redo_stack: Vec<Transaction>,
    current_revision: u64,
    saved_revision: u64,
    revision_counter: u64,
    active_group: Option<ActiveGroup>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_dirty(&self) -> bool {
        if self
            .active_group
            .as_ref()
            .is_some_and(|g| !g.ops.is_empty())
        {
            return true;
        }
        self.current_revision != self.saved_revision
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.current_revision;
    }

    pub fn begin_group(&mut self, before_cursor: Cursor) {
        if let Some(group) = self.active_group.take()
            && !group.ops.is_empty()
        {
            self.revision_counter += 1;
            let tx = Transaction {
                ops: group.ops,
                before_cursor: group.before_cursor,
                after_cursor: before_cursor.clone(),
                revision_before: self.current_revision,
                revision_after: self.revision_counter,
            };
            self.current_revision = self.revision_counter;
            self.redo_stack.clear();
            self.undo_stack.push(tx);
        }
        self.active_group = Some(ActiveGroup {
            before_cursor,
            ops: Vec::new(),
        });
    }

    pub fn record_op(&mut self, op: EditOp, before_cursor: Cursor, after_cursor: Cursor) {
        if let Some(ref mut group) = self.active_group {
            group.ops.push(op);
            self.redo_stack.clear();
        } else {
            self.revision_counter += 1;
            let tx = Transaction {
                ops: vec![op],
                before_cursor,
                after_cursor,
                revision_before: self.current_revision,
                revision_after: self.revision_counter,
            };
            self.current_revision = self.revision_counter;
            self.redo_stack.clear();
            self.undo_stack.push(tx);
        }
    }

    pub fn commit_group(&mut self, final_cursor: Cursor) {
        if let Some(group) = self.active_group.take() {
            if group.ops.is_empty() {
                return;
            }
            self.revision_counter += 1;
            let tx = Transaction {
                ops: group.ops,
                before_cursor: group.before_cursor,
                after_cursor: final_cursor,
                revision_before: self.current_revision,
                revision_after: self.revision_counter,
            };
            self.current_revision = self.revision_counter;
            self.redo_stack.clear();
            self.undo_stack.push(tx);
        }
    }

    pub fn undo(&mut self, buffer: &mut Buffer) -> Option<Cursor> {
        self.active_group = None;
        let tx = self.undo_stack.pop()?;
        for op in tx.ops.iter().rev() {
            let inverted = op.invert();
            buffer.apply_edit(&inverted);
        }
        self.current_revision = tx.revision_before;
        let cursor = tx.before_cursor.clone();
        self.redo_stack.push(tx);
        Some(cursor)
    }

    pub fn redo(&mut self, buffer: &mut Buffer) -> Option<Cursor> {
        self.active_group = None;
        let tx = self.redo_stack.pop()?;
        for op in &tx.ops {
            buffer.apply_edit(op);
        }
        self.current_revision = tx.revision_after;
        let cursor = tx.after_cursor.clone();
        self.undo_stack.push(tx);
        Some(cursor)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn current_revision(&self) -> u64 {
        self.current_revision
    }

    pub fn saved_revision(&self) -> u64 {
        self.saved_revision
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_edit_undo_redo_and_serde_round_trip() {
        let mut buffer = Buffer::empty();
        let mut history = History::new();
        assert!(!history.is_dirty());

        let op = EditOp::Insert {
            char_idx: 0,
            text: "hi".to_string(),
        };
        buffer.apply_edit(&op);
        let before_cursor = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };
        let after_cursor = Cursor {
            line: 0,
            col: 2,
            desired_display_col: 2,
        };

        history.record_op(op.clone(), before_cursor.clone(), after_cursor.clone());
        assert_eq!(buffer.line_str(0), "hi");
        assert!(history.is_dirty());

        let restored_cursor = history.undo(&mut buffer);
        assert_eq!(restored_cursor, Some(before_cursor.clone()));
        assert_eq!(buffer.line_str(0), "");
        assert!(!history.is_dirty());

        let redo_cursor = history.redo(&mut buffer);
        assert_eq!(redo_cursor, Some(after_cursor.clone()));
        assert_eq!(buffer.line_str(0), "hi");
        assert!(history.is_dirty());

        // Serde round trip
        let json_insert = serde_json::to_string(&op).unwrap();
        let de_insert: EditOp = serde_json::from_str(&json_insert).unwrap();
        assert_eq!(de_insert, op);

        let del_op = EditOp::Delete {
            char_idx: 0,
            text: "hi".to_string(),
        };
        let json_del = serde_json::to_string(&del_op).unwrap();
        let de_del: EditOp = serde_json::from_str(&json_del).unwrap();
        assert_eq!(de_del, del_op);
    }

    #[test]
    fn insert_group_collapses_multiple_ops_into_single_undo_and_drops_empty_groups() {
        let mut buffer = Buffer::empty();
        let mut history = History::new();

        let c00 = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };
        history.begin_group(c00.clone());
        history.commit_group(c00.clone());
        assert_eq!(history.undo(&mut buffer), None);
        assert!(!history.is_dirty());

        history.begin_group(c00.clone());

        let op1 = EditOp::Insert {
            char_idx: 0,
            text: "a".to_string(),
        };
        buffer.apply_edit(&op1);
        history.record_op(
            op1,
            c00.clone(),
            Cursor {
                line: 0,
                col: 1,
                desired_display_col: 1,
            },
        );

        let op2 = EditOp::Insert {
            char_idx: 1,
            text: "b".to_string(),
        };
        buffer.apply_edit(&op2);
        history.record_op(
            op2,
            Cursor {
                line: 0,
                col: 1,
                desired_display_col: 1,
            },
            Cursor {
                line: 0,
                col: 2,
                desired_display_col: 2,
            },
        );

        let op3 = EditOp::Delete {
            char_idx: 1,
            text: "b".to_string(),
        };
        buffer.apply_edit(&op3);
        history.record_op(
            op3,
            Cursor {
                line: 0,
                col: 2,
                desired_display_col: 2,
            },
            Cursor {
                line: 0,
                col: 1,
                desired_display_col: 1,
            },
        );

        let op4 = EditOp::Insert {
            char_idx: 1,
            text: "c".to_string(),
        };
        buffer.apply_edit(&op4);
        history.record_op(
            op4,
            Cursor {
                line: 0,
                col: 1,
                desired_display_col: 1,
            },
            Cursor {
                line: 0,
                col: 2,
                desired_display_col: 2,
            },
        );

        let c01 = Cursor {
            line: 0,
            col: 1,
            desired_display_col: 1,
        };
        history.commit_group(c01.clone());

        assert_eq!(buffer.line_str(0), "ac");
        assert!(history.is_dirty());

        let undone = history.undo(&mut buffer);
        assert_eq!(undone, Some(c00.clone()));
        assert_eq!(buffer.line_str(0), "");

        let redone = history.redo(&mut buffer);
        assert_eq!(redone, Some(c01));
        assert_eq!(buffer.line_str(0), "ac");
    }

    #[test]
    fn new_edit_clears_redo_and_dirty_tracks_saved_revision_exactly() {
        let mut buffer = Buffer::empty();
        let mut history = History::new();

        // Edit 1 -> mark_saved() -> is_dirty() == false
        let op1 = EditOp::Insert {
            char_idx: 0,
            text: "hello".to_string(),
        };
        buffer.apply_edit(&op1);
        history.record_op(
            op1,
            Cursor::default(),
            Cursor {
                line: 0,
                col: 5,
                desired_display_col: 5,
            },
        );
        assert!(history.is_dirty());

        history.mark_saved();
        assert!(!history.is_dirty());

        // Edit 2 -> is_dirty() == true -> undo -> is_dirty() == false (back at saved_revision!)
        let op2 = EditOp::Insert {
            char_idx: 5,
            text: " world".to_string(),
        };
        buffer.apply_edit(&op2);
        history.record_op(
            op2,
            Cursor {
                line: 0,
                col: 5,
                desired_display_col: 5,
            },
            Cursor {
                line: 0,
                col: 11,
                desired_display_col: 11,
            },
        );
        assert!(history.is_dirty());

        history.undo(&mut buffer);
        assert_eq!(buffer.line_str(0), "hello");
        assert!(!history.is_dirty());

        // undo again (before saved_revision!) -> is_dirty() == true!
        history.undo(&mut buffer);
        assert_eq!(buffer.line_str(0), "");
        assert!(history.is_dirty());

        // redo -> is_dirty() == false
        history.redo(&mut buffer);
        assert_eq!(buffer.line_str(0), "hello");
        assert!(!history.is_dirty());

        // Edit 3 -> redo returns None (redo cleared)
        let op3 = EditOp::Insert {
            char_idx: 5,
            text: "!".to_string(),
        };
        buffer.apply_edit(&op3);
        history.record_op(
            op3,
            Cursor {
                line: 0,
                col: 5,
                desired_display_col: 5,
            },
            Cursor {
                line: 0,
                col: 6,
                desired_display_col: 6,
            },
        );
        assert!(history.is_dirty());
        assert_eq!(history.redo(&mut buffer), None);
    }

    #[test]
    fn revision_exact_save_edit_save_undo_is_dirty_true() {
        // Review Focus: :w -> edit -> :w -> u sets is_dirty() == true
        let mut buffer = Buffer::empty();
        let mut history = History::new();

        // :w on initial empty buffer
        history.mark_saved();
        assert!(!history.is_dirty());

        // edit
        let op = EditOp::Insert {
            char_idx: 0,
            text: "x".to_string(),
        };
        buffer.apply_edit(&op);
        history.record_op(
            op,
            Cursor::default(),
            Cursor {
                line: 0,
                col: 1,
                desired_display_col: 1,
            },
        );
        assert!(history.is_dirty());

        // :w after edit
        history.mark_saved();
        assert!(!history.is_dirty());

        // u (undo back to state before second save)
        let cursor = history.undo(&mut buffer);
        assert_eq!(cursor, Some(Cursor::default()));
        assert_eq!(buffer.line_str(0), "");
        // Should be dirty because current revision (0) != saved revision (1)
        assert!(history.is_dirty());
    }

    #[test]
    fn edit_op_invert_is_symmetric() {
        let op_ins = EditOp::Insert {
            char_idx: 42,
            text: "test text".to_string(),
        };
        assert_eq!(
            op_ins.invert(),
            EditOp::Delete {
                char_idx: 42,
                text: "test text".to_string()
            }
        );
        assert_eq!(op_ins.invert().invert(), op_ins);

        let op_del = EditOp::Delete {
            char_idx: 10,
            text: "foo\nbar".to_string(),
        };
        assert_eq!(
            op_del.invert(),
            EditOp::Insert {
                char_idx: 10,
                text: "foo\nbar".to_string()
            }
        );
        assert_eq!(op_del.invert().invert(), op_del);
    }

    #[test]
    fn empty_history_undo_and_redo_return_none() {
        let mut buffer = Buffer::empty();
        let mut history = History::new();
        assert_eq!(history.undo(&mut buffer), None);
        assert_eq!(history.redo(&mut buffer), None);
        assert!(!history.can_undo());
        assert!(!history.can_redo());
    }
}
