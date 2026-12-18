use crate::app::Cursor;
use crate::buffer::{Buffer, LineEnding};
use crate::history::{EditOp, History};
use crate::lsp::position::{PositionEncoding, lsp_pos_to_char_idx};
use crate::lsp::protocol::LspTextEdit;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    OverlappingEdits,
    EmptyCommand,
    NotFound(String),
    NonZeroExit {
        exit_code: Option<i32>,
        stderr: String,
    },
    TimedOut(u64),
    OutputTooLarge,
    InvalidUtf8,
    Io(String),
}

fn clamp_cursor(buffer: &Buffer, cursor: &mut Cursor) {
    let max_line = buffer.line_count().saturating_sub(1);
    if cursor.line > max_line {
        cursor.line = max_line;
    }
    let max_col = buffer.rope().line(cursor.line).len_chars();
    if cursor.col > max_col {
        cursor.col = max_col;
    }
}

pub fn normalize_line_endings(text: &str, ending: LineEnding) -> String {
    let t = text.replace("\r\n", "\n");
    match ending {
        LineEnding::Lf => t,
        LineEnding::Crlf => t.replace("\n", "\r\n"),
    }
}

pub fn apply_lsp_text_edits(
    buffer: &mut Buffer,
    history: &mut History,
    cursor: &mut Cursor,
    edits: &[LspTextEdit],
    enc: PositionEncoding,
) -> Result<bool, FormatError> {
    if edits.is_empty() {
        return Ok(false);
    }

    let mut parsed_edits = Vec::with_capacity(edits.len());
    for edit in edits {
        let mut start_char = lsp_pos_to_char_idx(buffer.rope(), edit.range.start.clone(), enc);
        let mut end_char = lsp_pos_to_char_idx(buffer.rope(), edit.range.end.clone(), enc);
        if start_char > end_char {
            std::mem::swap(&mut start_char, &mut end_char);
        }
        parsed_edits.push((start_char, end_char, edit.new_text.clone()));
    }

    parsed_edits.sort_by_key(|a| a.0);

    for i in 1..parsed_edits.len() {
        if parsed_edits[i - 1].1 > parsed_edits[i].0 {
            return Err(FormatError::OverlappingEdits);
        }
    }

    let mut will_change = false;
    for (start_char, end_char, text) in &parsed_edits {
        let normalized = normalize_line_endings(text, buffer.line_ending());
        let existing = buffer.rope().slice(*start_char..*end_char).to_string();
        if existing != normalized {
            will_change = true;
            break;
        }
    }

    if !will_change {
        return Ok(false);
    }

    history.begin_group(cursor.clone());

    for (start_char, end_char, text) in parsed_edits.into_iter().rev() {
        let normalized = normalize_line_endings(&text, buffer.line_ending());
        let existing = buffer.rope().slice(start_char..end_char).to_string();

        if normalized == existing {
            continue;
        }

        if end_char > start_char {
            let op = EditOp::Delete {
                char_idx: start_char,
                text: existing,
            };
            buffer.apply_edit(&op);
            history.record_op(op, cursor.clone(), cursor.clone());
        }

        if !normalized.is_empty() {
            let op = EditOp::Insert {
                char_idx: start_char,
                text: normalized,
            };
            buffer.apply_edit(&op);
            history.record_op(op, cursor.clone(), cursor.clone());
        }
    }

    clamp_cursor(buffer, cursor);

    history.commit_group(cursor.clone());
    Ok(true)
}

pub fn apply_full_text_replacement(
    buffer: &mut Buffer,
    history: &mut History,
    cursor: &mut Cursor,
    formatted: &str,
) -> bool {
    let formatted = normalize_line_endings(formatted, buffer.line_ending());
    let current = buffer.rope().to_string();

    if current == formatted {
        return false;
    }

    let current_chars: Vec<char> = current.chars().collect();
    let formatted_chars: Vec<char> = formatted.chars().collect();

    let mut prefix_len = 0;
    while prefix_len < current_chars.len()
        && prefix_len < formatted_chars.len()
        && current_chars[prefix_len] == formatted_chars[prefix_len]
    {
        prefix_len += 1;
    }

    let mut suffix_len = 0;
    while suffix_len < current_chars.len() - prefix_len
        && suffix_len < formatted_chars.len() - prefix_len
        && current_chars[current_chars.len() - 1 - suffix_len]
            == formatted_chars[formatted_chars.len() - 1 - suffix_len]
    {
        suffix_len += 1;
    }

    let delete_start = prefix_len;
    let delete_end = current_chars.len() - suffix_len;
    let insert_text: String = formatted_chars[prefix_len..formatted_chars.len() - suffix_len]
        .iter()
        .collect();
    let deleted_text: String = current_chars[delete_start..delete_end].iter().collect();

    history.begin_group(cursor.clone());

    if delete_end > delete_start {
        let op = EditOp::Delete {
            char_idx: delete_start,
            text: deleted_text,
        };
        buffer.apply_edit(&op);
        history.record_op(op, cursor.clone(), cursor.clone());
    }
    if !insert_text.is_empty() {
        let op = EditOp::Insert {
            char_idx: delete_start,
            text: insert_text,
        };
        buffer.apply_edit(&op);
        history.record_op(op, cursor.clone(), cursor.clone());
    }

    clamp_cursor(buffer, cursor);

    history.commit_group(cursor.clone());
    true
}

pub fn format_range_brace_indent(
    buffer: &mut Buffer,
    history: &mut History,
    cursor: &mut Cursor,
    start_line: usize,
    end_line: usize,
    tab_width: usize,
) -> bool {
    let rope = buffer.rope().clone();
    let mut new_lines = Vec::new();
    let mut current_indent: usize = 0;

    let mut in_string = false;
    let mut escape_next = false;

    for line_idx in 0..=end_line {
        if line_idx >= rope.len_lines() {
            break;
        }
        let line_slice = rope.line(line_idx);
        let mut line_str = line_slice.to_string();
        if line_str.ends_with("\r\n") {
            line_str.truncate(line_str.len() - 2);
        } else if line_str.ends_with('\n') {
            line_str.truncate(line_str.len() - 1);
        }

        let trimmed = line_str.trim_start();

        let mut line_indent = current_indent;
        if trimmed.starts_with('}') {
            line_indent = current_indent.saturating_sub(1);
        }

        if line_idx >= start_line {
            if trimmed.is_empty() {
                new_lines.push(String::new());
            } else {
                new_lines.push(format!(
                    "{}{}",
                    " ".repeat(line_indent * tab_width),
                    trimmed
                ));
            }
        }

        let mut in_comment = false;
        let chars: Vec<char> = trimmed.chars().collect();
        for i in 0..chars.len() {
            let c = chars[i];

            if in_comment {
                continue;
            }
            if escape_next {
                escape_next = false;
                continue;
            }

            if in_string {
                if c == '\\' {
                    escape_next = true;
                } else if c == '"' {
                    in_string = false;
                }
                continue;
            }

            if c == '"' {
                in_string = true;
            } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                in_comment = true;
            } else if c == '{' {
                current_indent += 1;
            } else if c == '}' {
                current_indent = current_indent.saturating_sub(1);
            }
        }
    }

    let start_char = rope.line_to_char(start_line);
    let end_char = if end_line + 1 < rope.len_lines() {
        rope.line_to_char(end_line + 1)
    } else {
        rope.len_chars()
    };

    let old_text = rope.slice(start_char..end_char).to_string();
    let ending = match buffer.line_ending() {
        LineEnding::Crlf => "\r\n",
        LineEnding::Lf => "\n",
    };

    let mut new_text = new_lines.join(ending);
    if old_text.ends_with(ending) {
        new_text.push_str(ending);
    } else if old_text.ends_with('\n') {
        new_text.push('\n');
    }

    if old_text == new_text {
        return false;
    }

    history.begin_group(cursor.clone());

    let op_del = EditOp::Delete {
        char_idx: start_char,
        text: old_text,
    };
    buffer.apply_edit(&op_del);
    history.record_op(op_del, cursor.clone(), cursor.clone());

    let op_ins = EditOp::Insert {
        char_idx: start_char,
        text: new_text,
    };
    buffer.apply_edit(&op_ins);
    history.record_op(op_ins, cursor.clone(), cursor.clone());

    clamp_cursor(buffer, cursor);
    history.commit_group(cursor.clone());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::protocol::{LspPosition, LspRange};

    fn get_crlf_string(buffer: &Buffer) -> String {
        let s = buffer.rope().to_string();
        if buffer.line_ending() == LineEnding::Crlf {
            let s = if !s.ends_with('\n') {
                format!("{}\n", s)
            } else {
                s
            };
            s.replace('\n', "\r\n")
        } else {
            s
        }
    }

    #[test]
    fn apply_lsp_edits_preserves_crlf_emoji_and_single_undo_round_trip() {
        let text = "fn main() {\r\nlet s = \"👋\";\r\n}\r\n";
        let mut buffer = Buffer::from_text(text, None);
        assert_eq!(buffer.line_ending(), LineEnding::Crlf);
        let mut history = History::new();
        let mut cursor = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };

        let edits = vec![
            LspTextEdit {
                range: LspRange {
                    start: LspPosition {
                        line: 1,
                        character: 4,
                    },
                    end: LspPosition {
                        line: 1,
                        character: 5,
                    },
                },
                new_text: "str".to_string(),
            },
            LspTextEdit {
                range: LspRange {
                    start: LspPosition {
                        line: 1,
                        character: 13,
                    },
                    end: LspPosition {
                        line: 1,
                        character: 13,
                    },
                },
                new_text: " // hi".to_string(),
            },
        ];

        let modified = apply_lsp_text_edits(
            &mut buffer,
            &mut history,
            &mut cursor,
            &edits,
            PositionEncoding::Utf16,
        )
        .unwrap();
        assert!(modified);

        let formatted = get_crlf_string(&buffer);
        assert_eq!(formatted, "fn main() {\r\nlet str = \"👋\"; // hi\r\n}\r\n");

        history.undo(&mut buffer);
        assert_eq!(get_crlf_string(&buffer), text);

        history.redo(&mut buffer);
        assert_eq!(
            get_crlf_string(&buffer),
            "fn main() {\r\nlet str = \"👋\"; // hi\r\n}\r\n"
        );
    }

    #[test]
    fn apply_lsp_edits_rejects_overlapping_ranges_without_mutating() {
        let text = "abcdef";
        let mut buffer = Buffer::from_text(text, None);
        let mut history = History::new();
        let mut cursor = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };

        let edits = vec![
            LspTextEdit {
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 0,
                    },
                    end: LspPosition {
                        line: 0,
                        character: 5,
                    },
                },
                new_text: "x".to_string(),
            },
            LspTextEdit {
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 3,
                    },
                    end: LspPosition {
                        line: 0,
                        character: 8,
                    },
                },
                new_text: "y".to_string(),
            },
        ];

        let res = apply_lsp_text_edits(
            &mut buffer,
            &mut history,
            &mut cursor,
            &edits,
            PositionEncoding::Utf8,
        );
        assert_eq!(res, Err(FormatError::OverlappingEdits));
        assert_eq!(buffer.rope().to_string(), "abcdef");
        assert!(!history.is_dirty());
    }

    #[test]
    fn apply_full_text_replacement_is_noop_when_identical() {
        let text = "identical\ntext\n";
        let mut buffer = Buffer::from_text(text, None);
        let mut history = History::new();
        let mut cursor = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };

        let modified = apply_full_text_replacement(
            &mut buffer,
            &mut history,
            &mut cursor,
            "identical\ntext\n",
        );
        assert!(!modified);
        assert!(!history.is_dirty());
    }

    #[test]
    fn apply_full_text_replacement_cjk_emoji_safe() {
        let text = "// 👋 界\nlet x=1;\n";
        let formatted = "// 👋 界\nlet x = 1;\n";
        let mut buffer = Buffer::from_text(text, None);
        let mut history = History::new();
        let mut cursor = Cursor {
            line: 1,
            col: 0,
            desired_display_col: 0,
        };

        let modified =
            apply_full_text_replacement(&mut buffer, &mut history, &mut cursor, formatted);
        assert!(modified);
        assert_eq!(buffer.rope().to_string(), formatted);

        history.undo(&mut buffer);
        assert_eq!(buffer.rope().to_string(), text);
        history.redo(&mut buffer);
        assert_eq!(buffer.rope().to_string(), formatted);
    }

    #[test]
    fn brace_indent_formats_nested_blocks_and_respects_strings_comments() {
        let text = "fn f() {\nif a {\nx();\n}\n}";
        let mut buffer = Buffer::from_text(text, None);
        let mut history = History::new();
        let mut cursor = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };

        let modified = format_range_brace_indent(&mut buffer, &mut history, &mut cursor, 0, 4, 4);
        assert!(modified);
        assert_eq!(
            buffer.rope().to_string(),
            "fn f() {\n    if a {\n        x();\n    }\n}"
        );

        history.undo(&mut buffer);
        assert_eq!(buffer.rope().to_string(), text);
    }
}
