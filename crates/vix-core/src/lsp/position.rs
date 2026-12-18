use super::protocol::LspPosition;
use ropey::Rope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionEncoding {
    Utf8,
    Utf16,
}

pub fn rope_pos_to_lsp(
    rope: &Rope,
    line: usize,
    char_col: usize,
    enc: PositionEncoding,
) -> LspPosition {
    let line = line.min(rope.len_lines().saturating_sub(1));
    let line_slice = rope.line(line);
    let char_col = char_col.min(line_slice.len_chars());

    let character = match enc {
        PositionEncoding::Utf8 => line_slice.char_to_byte(char_col) as u32,
        PositionEncoding::Utf16 => line_slice.char_to_utf16_cu(char_col) as u32,
    };

    LspPosition {
        line: line as u32,
        character,
    }
}

pub fn lsp_pos_to_rope_char(
    rope: &Rope,
    pos: LspPosition,
    enc: PositionEncoding,
) -> (usize, usize) {
    let line = (pos.line as usize).min(rope.len_lines().saturating_sub(1));
    let line_slice = rope.line(line);

    // Compute the slice excluding trailing \n or \r\n
    let mut clean_len_chars = line_slice.len_chars();
    if clean_len_chars > 0 && line_slice.char(clean_len_chars - 1) == '\n' {
        clean_len_chars -= 1;
        if clean_len_chars > 0 && line_slice.char(clean_len_chars - 1) == '\r' {
            clean_len_chars -= 1;
        }
    }
    let clean_len_bytes = line_slice.char_to_byte(clean_len_chars);
    let clean_len_utf16 = line_slice.char_to_utf16_cu(clean_len_chars);

    let char_col = match enc {
        PositionEncoding::Utf8 => {
            let byte_idx = (pos.character as usize).min(clean_len_bytes);
            line_slice.byte_to_char(byte_idx)
        }
        PositionEncoding::Utf16 => {
            let cu_idx = (pos.character as usize).min(clean_len_utf16);
            line_slice.utf16_cu_to_char(cu_idx)
        }
    };

    (line, char_col)
}

pub fn lsp_pos_to_char_idx(rope: &Rope, pos: LspPosition, enc: PositionEncoding) -> usize {
    let (line, char_col) = lsp_pos_to_rope_char(rope, pos, enc);
    rope.line_to_char(line) + char_col
}

#[cfg(test)]
mod tests {
    use super::*;
    use ropey::Rope;

    #[test]
    fn utf8_and_utf16_emoji_cjk_crlf_and_oob_clamp() {
        let text = "let s = \"👋界\";\r\n";
        let rope = Rope::from_str(text);

        let lsp_pos_utf8 = rope_pos_to_lsp(&rope, 0, 9, PositionEncoding::Utf8); // pointing to 👋
        let lsp_pos_utf16 = rope_pos_to_lsp(&rope, 0, 9, PositionEncoding::Utf16);

        // Assertions for emoji 👋 (1 char, 4 UTF-8 bytes, 2 UTF-16 CUs)
        // 👋 starts at char 9, which is byte 9, utf16 9.
        assert_eq!(lsp_pos_utf8.character, 9);
        assert_eq!(lsp_pos_utf16.character, 9);

        let lsp_pos_utf8_end = rope_pos_to_lsp(&rope, 0, 10, PositionEncoding::Utf8); // pointing to 界
        let lsp_pos_utf16_end = rope_pos_to_lsp(&rope, 0, 10, PositionEncoding::Utf16);

        assert_eq!(lsp_pos_utf8_end.character, 13);
        assert_eq!(lsp_pos_utf16_end.character, 11);

        // out of bounds clamp
        let clamp_rope = lsp_pos_to_rope_char(
            &rope,
            LspPosition {
                line: 999,
                character: 999,
            },
            PositionEncoding::Utf8,
        );
        assert_eq!(clamp_rope, (1, 0)); // "let s = \"👋界\";\r\n" -> line 0 is 13 chars, line 1 is empty. 

        let rope2 = Rope::from_str("abc\nnext");
        assert_eq!(
            lsp_pos_to_rope_char(
                &rope2,
                LspPosition {
                    line: 0,
                    character: 999
                },
                PositionEncoding::Utf8
            ),
            (0, 3)
        );
        assert_eq!(
            lsp_pos_to_char_idx(
                &rope2,
                LspPosition {
                    line: 0,
                    character: 999
                },
                PositionEncoding::Utf8
            ),
            3
        );
        let rope3 = Rope::from_str("abc\r\nnext");
        assert_eq!(
            lsp_pos_to_rope_char(
                &rope3,
                LspPosition {
                    line: 0,
                    character: 999
                },
                PositionEncoding::Utf8
            ),
            (0, 3)
        );
        assert_eq!(
            lsp_pos_to_char_idx(
                &rope3,
                LspPosition {
                    line: 0,
                    character: 999
                },
                PositionEncoding::Utf8
            ),
            3
        );
    }

    #[test]
    fn test_large_line_position() {
        let text = "a".repeat(3000) + "\n";
        let rope = Rope::from_str(&text);
        let clamp_rope = lsp_pos_to_rope_char(
            &rope,
            LspPosition {
                line: 0,
                character: 2100,
            },
            PositionEncoding::Utf8,
        );
        assert_eq!(clamp_rope, (0, 2100));
        
        let clamp_rope_oob = lsp_pos_to_rope_char(
            &rope,
            LspPosition {
                line: 0,
                character: 9999,
            },
            PositionEncoding::Utf8,
        );
        assert_eq!(clamp_rope_oob, (0, 3000));
    }
}
