use crate::buffer::Buffer;
use crate::highlight::StyledSegment;
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VisualRow {
    pub line_idx: usize,
    pub is_first_row: bool,
    pub segments: Vec<StyledSegment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapRowSpan {
    pub start_col: usize,
    pub end_col: usize,
    pub display_width: usize,
}

pub fn wrap_line_grapheme_ranges(
    buffer: &Buffer,
    line_idx: usize,
    width: usize,
) -> Vec<WrapRowSpan> {
    let width = width.max(1);
    let line = buffer.line_str(line_idx);

    let mut spans = Vec::new();
    let mut current_span_start = 0;
    let mut current_span_used = 0;

    let graphemes = line.graphemes(true);
    let mut i = 0;

    for g in graphemes {
        let glyph_w = if g == "\t" {
            crate::buffer::TAB_WIDTH
        } else {
            UnicodeWidthStr::width(g)
        };

        if current_span_used > 0 && current_span_used + glyph_w > width {
            spans.push(WrapRowSpan {
                start_col: current_span_start,
                end_col: i,
                display_width: current_span_used,
            });
            current_span_start = i;
            current_span_used = glyph_w;
        } else {
            current_span_used += glyph_w;
        }
        i += 1;
    }

    spans.push(WrapRowSpan {
        start_col: current_span_start,
        end_col: i,
        display_width: current_span_used,
    });

    spans
}

pub fn cursor_visual_pos(
    buffer: &Buffer,
    line_idx: usize,
    col: usize,
    width: usize,
) -> (usize, usize) {
    let width = width.max(1);
    let spans = wrap_line_grapheme_ranges(buffer, line_idx, width);
    for (sub_row, span) in spans.iter().enumerate() {
        if col >= span.start_col && col < span.end_col {
            let mut screen_col = 0;
            let line = buffer.line_str(line_idx);
            for g in line
                .graphemes(true)
                .skip(span.start_col)
                .take(col - span.start_col)
            {
                let glyph_w = if g == "\t" {
                    crate::buffer::TAB_WIDTH
                } else {
                    UnicodeWidthStr::width(g)
                };
                screen_col += glyph_w;
            }
            return (sub_row, screen_col);
        }
    }

    let last_sub_row = spans.len().saturating_sub(1);
    let last_span = &spans[last_sub_row];
    if last_span.display_width >= width {
        (last_sub_row, width.saturating_sub(1))
    } else {
        (last_sub_row, last_span.display_width)
    }
}

pub fn col_for_visual_pos(
    buffer: &Buffer,
    line_idx: usize,
    sub_row: usize,
    target_screen_col: usize,
    width: usize,
) -> usize {
    let width = width.max(1);
    let spans = wrap_line_grapheme_ranges(buffer, line_idx, width);
    if sub_row >= spans.len() {
        return spans.last().map(|s| s.end_col).unwrap_or(0);
    }
    let span = &spans[sub_row];
    let line = buffer.line_str(line_idx);

    let mut screen_col = 0;

    for (current_col, g) in (span.start_col..).zip(
        line.graphemes(true)
            .skip(span.start_col)
            .take(span.end_col - span.start_col),
    ) {
        let glyph_w = if g == "\t" {
            crate::buffer::TAB_WIDTH
        } else {
            UnicodeWidthStr::width(g)
        };
        if screen_col + glyph_w > target_screen_col {
            return current_col;
        }
        screen_col += glyph_w;
    }

    if sub_row == spans.len() - 1 {
        span.end_col
    } else {
        span.end_col.saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wrap_ascii() {
        let buffer = Buffer::from_text("abcdef", None);
        let spans = wrap_line_grapheme_ranges(&buffer, 0, 3);
        assert_eq!(spans.len(), 2);
        assert_eq!(
            spans[0],
            WrapRowSpan {
                start_col: 0,
                end_col: 3,
                display_width: 3
            }
        );
        assert_eq!(
            spans[1],
            WrapRowSpan {
                start_col: 3,
                end_col: 6,
                display_width: 3
            }
        );
    }

    #[test]
    fn test_wrap_empty() {
        let buffer = Buffer::empty();
        let spans = wrap_line_grapheme_ranges(&buffer, 0, 3);
        assert_eq!(spans.len(), 1);
        assert_eq!(
            spans[0],
            WrapRowSpan {
                start_col: 0,
                end_col: 0,
                display_width: 0
            }
        );
    }

    #[test]
    fn test_wrap_wide_char() {
        let buffer = Buffer::from_text("a🚀b", None);
        let spans = wrap_line_grapheme_ranges(&buffer, 0, 2);
        assert_eq!(spans.len(), 3);
        assert_eq!(
            spans[0],
            WrapRowSpan {
                start_col: 0,
                end_col: 1,
                display_width: 1
            }
        );
        assert_eq!(
            spans[1],
            WrapRowSpan {
                start_col: 1,
                end_col: 2,
                display_width: 2
            }
        );
        assert_eq!(
            spans[2],
            WrapRowSpan {
                start_col: 2,
                end_col: 3,
                display_width: 1
            }
        );
    }

    #[test]
    fn test_wrap_width_zero() {
        let buffer = Buffer::from_text("ab", None);
        let spans = wrap_line_grapheme_ranges(&buffer, 0, 0); // Should be clamped to 1
        assert_eq!(spans.len(), 2);
        assert_eq!(
            spans[0],
            WrapRowSpan {
                start_col: 0,
                end_col: 1,
                display_width: 1
            }
        );
        assert_eq!(
            spans[1],
            WrapRowSpan {
                start_col: 1,
                end_col: 2,
                display_width: 1
            }
        );
    }

    #[test]
    fn test_cursor_visual_pos() {
        let buffer = Buffer::from_text("abcdef", None);
        assert_eq!(cursor_visual_pos(&buffer, 0, 0, 3), (0, 0));
        assert_eq!(cursor_visual_pos(&buffer, 0, 2, 3), (0, 2));
        assert_eq!(cursor_visual_pos(&buffer, 0, 3, 3), (1, 0));
        assert_eq!(cursor_visual_pos(&buffer, 0, 6, 3), (1, 2)); // EOL clamped
    }

    #[test]
    fn test_col_for_visual_pos() {
        let buffer = Buffer::from_text("abcdef", None);
        assert_eq!(col_for_visual_pos(&buffer, 0, 0, 0, 3), 0);
        assert_eq!(col_for_visual_pos(&buffer, 0, 0, 2, 3), 2);
        assert_eq!(col_for_visual_pos(&buffer, 0, 0, 5, 3), 2); // clamped to row max
        assert_eq!(col_for_visual_pos(&buffer, 0, 1, 0, 3), 3);
        assert_eq!(col_for_visual_pos(&buffer, 0, 1, 2, 3), 5);
        assert_eq!(col_for_visual_pos(&buffer, 0, 1, 5, 3), 6); // EOL
    }
}
