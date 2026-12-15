use crate::buffer::Buffer;
use crate::command::{CharFindKind, TextObjectKind, TextObjectScope};
use crate::register::TextRange;
use unicode_segmentation::UnicodeSegmentation;

fn get_char(buffer: &Buffer, line: usize, col: usize) -> Option<char> {
    let s = buffer.line_str(line);
    s.chars().nth(col)
}

fn next_pos(buffer: &Buffer, line: usize, col: usize) -> Option<(usize, usize)> {
    let s = buffer.line_str(line);
    let count = s.chars().count();
    if col + 1 < count {
        Some((line, col + 1))
    } else if line + 1 < buffer.line_count() {
        Some((line + 1, 0))
    } else {
        None
    }
}

fn prev_pos(buffer: &Buffer, line: usize, col: usize) -> Option<(usize, usize)> {
    if col > 0 {
        Some((line, col - 1))
    } else if line > 0 {
        let count = buffer.line_str(line - 1).chars().count();
        let _c = if count > 0 && buffer.line_str(line - 1).ends_with('\n') {
            count.saturating_sub(2)
        } else {
            count.saturating_sub(1)
        };

        Some((line - 1, count.saturating_sub(1)))
    } else {
        None
    }
}

pub fn big_word_forward(
    buffer: &Buffer,
    mut line: usize,
    mut col: usize,
    count: usize,
) -> (usize, usize) {
    for _ in 0..count {
        loop {
            let ch = get_char(buffer, line, col).unwrap_or('\n');
            if ch.is_whitespace() {
                break;
            }
            if let Some((l, c)) = next_pos(buffer, line, col) {
                let changed_line = l != line;
                line = l;
                col = c;
                if changed_line {
                    break;
                }
            } else {
                break;
            }
        }
        loop {
            let ch = get_char(buffer, line, col).unwrap_or('\n');
            if !ch.is_whitespace() {
                break;
            }
            if let Some((l, c)) = next_pos(buffer, line, col) {
                line = l;
                col = c;
            } else {
                break;
            }
        }
    }
    (line, col)
}

pub fn big_word_backward(
    buffer: &Buffer,
    mut line: usize,
    mut col: usize,
    count: usize,
) -> (usize, usize) {
    for _ in 0..count {
        // Skip current whitespace
        while let Some((l, c)) = prev_pos(buffer, line, col) {
            let ch = get_char(buffer, l, c).unwrap_or('\n');
            if !ch.is_whitespace() {
                line = l;
                col = c;
                break;
            }
            line = l;
            col = c;
        }

        // Move to start of word
        while let Some((l, c)) = prev_pos(buffer, line, col) {
            let ch = get_char(buffer, l, c).unwrap_or('\n');
            if ch.is_whitespace() {
                break;
            }
            line = l;
            col = c;
        }
    }
    (line, col)
}

pub fn big_word_end(
    buffer: &Buffer,
    mut line: usize,
    mut col: usize,
    count: usize,
) -> (usize, usize) {
    for _ in 0..count {
        if let Some((l, c)) = next_pos(buffer, line, col) {
            line = l;
            col = c;
        } else {
            break;
        }

        loop {
            let ch = get_char(buffer, line, col).unwrap_or('\n');
            if !ch.is_whitespace() {
                break;
            }
            if let Some((l, c)) = next_pos(buffer, line, col) {
                line = l;
                col = c;
            } else {
                break;
            }
        }

        loop {
            let _ch = get_char(buffer, line, col).unwrap_or('\n');
            if let Some((l, c)) = next_pos(buffer, line, col) {
                let next_ch = get_char(buffer, l, c).unwrap_or('\n');
                if next_ch.is_whitespace() {
                    break;
                }
                line = l;
                col = c;
            } else {
                break;
            }
        }
    }
    (line, col)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WordClass {
    Whitespace,
    Word,
    Punctuation,
}

fn class_of_grapheme(g: &str) -> WordClass {
    if g.chars().all(|c| c.is_whitespace()) {
        WordClass::Whitespace
    } else if let Some(c) = g.chars().next() {
        if c.is_alphanumeric() || c == '_' {
            WordClass::Word
        } else {
            WordClass::Punctuation
        }
    } else {
        WordClass::Whitespace
    }
}

fn class_at(buffer: &Buffer, line: usize, col: usize) -> Option<WordClass> {
    buffer
        .line_str(line)
        .graphemes(true)
        .nth(col)
        .map(class_of_grapheme)
}

fn line_grapheme_count(buffer: &Buffer, line: usize) -> usize {
    buffer.line_str(line).graphemes(true).count()
}

fn step_prev_grapheme(buffer: &Buffer, line: usize, col: usize) -> Option<(usize, usize)> {
    if col > 0 {
        Some((line, col - 1))
    } else {
        let mut l = line;
        while l > 0 {
            l -= 1;
            let gc = line_grapheme_count(buffer, l);
            if gc > 0 {
                return Some((l, gc - 1));
            }
        }
        None
    }
}

pub fn word_end_backward(buffer: &Buffer, line: usize, col: usize, count: usize) -> (usize, usize) {
    let mut cl = line;
    let mut cc = col;

    for _ in 0..count.max(1) {
        let Some(current_cls) = class_at(buffer, cl, cc) else {
            return (0, 0);
        };

        let Some((mut nl, mut nc)) = step_prev_grapheme(buffer, cl, cc) else {
            return (0, 0);
        };

        if current_cls != WordClass::Whitespace
            && nl == cl
            && class_at(buffer, nl, nc).unwrap() == current_cls
        {
            while nl == cl && class_at(buffer, nl, nc).unwrap() == current_cls {
                if let Some((nnl, nnc)) = step_prev_grapheme(buffer, nl, nc) {
                    nl = nnl;
                    nc = nnc;
                } else {
                    return (0, 0);
                }
            }
        }

        loop {
            let Some(t_cls) = class_at(buffer, nl, nc) else {
                return (0, 0);
            };
            if t_cls != WordClass::Whitespace {
                cl = nl;
                cc = nc;
                break;
            }
            if let Some((pl, pc)) = step_prev_grapheme(buffer, nl, nc) {
                nl = pl;
                nc = pc;
            } else {
                return (0, 0);
            }
        }
    }
    (cl, cc)
}

pub fn find_matching_bracket(buffer: &Buffer, line: usize, col: usize) -> Option<(usize, usize)> {
    let pairs = [('(', ')'), ('[', ']'), ('{', '}')];

    let mut current_col = col;
    let mut found = None;

    while let Some(ch) = get_char(buffer, line, current_col) {
        for &(open, close) in &pairs {
            if ch == open {
                found = Some((open, close, 1));
                break;
            } else if ch == close {
                found = Some((close, open, -1));
                break;
            }
        }
        if found.is_some() {
            break;
        }
        current_col += 1;
    }

    if let Some((start_char, target_char, dir)) = found {
        let mut l = line;
        let mut c = current_col;
        let mut depth = 0;

        loop {
            let ch = get_char(buffer, l, c).unwrap_or('\n');
            if ch == start_char {
                depth += 1;
            } else if ch == target_char {
                depth -= 1;
                if depth == 0 {
                    return Some((l, c));
                }
            }

            if dir == 1 {
                if let Some((nl, nc)) = next_pos(buffer, l, c) {
                    l = nl;
                    c = nc;
                } else {
                    break;
                }
            } else {
                if let Some((nl, nc)) = prev_pos(buffer, l, c) {
                    l = nl;
                    c = nc;
                } else {
                    break;
                }
            }
        }
    }
    None
}

pub fn find_matching_bracket_bounded(
    buffer: &Buffer,
    line: usize,
    col: usize,
    max_line_span: usize,
) -> Option<(usize, usize)> {
    let line_count = buffer.line_count();
    if line_count == 0 || line >= line_count {
        return None;
    }

    let start_line_str = buffer.line_str(line);
    let start_graphemes: Vec<&str> = start_line_str.graphemes(true).collect();
    let &ch = start_graphemes.get(col)?;

    let (start_g, target_g, start_ch, target_ch, forward) = match ch {
        "(" => ("(", ")", '(', ')', true),
        ")" => (")", "(", ')', '(', false),
        "[" => ("[", "]", '[', ']', true),
        "]" => ("]", "[", ']', '[', false),
        "{" => ("{", "}", '{', '}', true),
        "}" => ("}", "{", '}', '{', false),
        _ => return None,
    };

    let min_line = line.saturating_sub(max_line_span);
    let max_line = line.saturating_add(max_line_span).min(line_count - 1);
    let mut depth = 1usize;

    if forward {
        for (c, &g) in start_graphemes.iter().enumerate().skip(col + 1) {
            if g == start_g {
                depth += 1;
            } else if g == target_g {
                depth -= 1;
                if depth == 0 {
                    return Some((line, c));
                }
            }
        }
        for l in (line + 1)..=max_line {
            let s = buffer.line_str(l);
            if !s.contains(start_ch) && !s.contains(target_ch) {
                continue;
            }
            for (c, g) in s.graphemes(true).enumerate() {
                if g == start_g {
                    depth += 1;
                } else if g == target_g {
                    depth -= 1;
                    if depth == 0 {
                        return Some((l, c));
                    }
                }
            }
        }
    } else {
        for c in (0..col).rev() {
            let g = start_graphemes[c];
            if g == start_g {
                depth += 1;
            } else if g == target_g {
                depth -= 1;
                if depth == 0 {
                    return Some((line, c));
                }
            }
        }
        for l in (min_line..line).rev() {
            let s = buffer.line_str(l);
            if !s.contains(start_ch) && !s.contains(target_ch) {
                continue;
            }
            let gs: Vec<&str> = s.graphemes(true).collect();
            for c in (0..gs.len()).rev() {
                let g = gs[c];
                if g == start_g {
                    depth += 1;
                } else if g == target_g {
                    depth -= 1;
                    if depth == 0 {
                        return Some((l, c));
                    }
                }
            }
        }
    }

    None
}

#[allow(clippy::needless_range_loop)]
pub fn find_char_on_line(
    buffer: &Buffer,
    line: usize,
    col: usize,
    kind: CharFindKind,
    target: char,
    count: usize,
) -> Option<usize> {
    let line_s = buffer.line_str(line);
    let graphemes: Vec<&str> = line_s.graphemes(true).collect();
    let target_str = target.to_string();
    let mut found = 0;

    match kind {
        CharFindKind::FindForward | CharFindKind::TillForward => {
            for idx in (col + 1)..graphemes.len() {
                if graphemes[idx] == target_str {
                    found += 1;
                    if found == count {
                        return if kind == CharFindKind::TillForward {
                            Some(idx - 1)
                        } else {
                            Some(idx)
                        };
                    }
                }
            }
        }
        CharFindKind::FindBackward | CharFindKind::TillBackward => {
            for idx in (0..col.min(graphemes.len())).rev() {
                if graphemes[idx] == target_str {
                    found += 1;
                    if found == count {
                        return if kind == CharFindKind::TillBackward {
                            Some(idx + 1)
                        } else {
                            Some(idx)
                        };
                    }
                }
            }
        }
    }
    None
}

pub fn resolve_text_object(
    buffer: &Buffer,
    line: usize,
    col: usize,
    scope: TextObjectScope,
    kind: TextObjectKind,
) -> Option<TextRange> {
    let line_str = buffer.line_str(line);
    let chars: Vec<&str> = line_str.graphemes(true).collect();

    match kind {
        TextObjectKind::Word | TextObjectKind::BigWord => {
            let is_word_char = |c: &str| {
                if kind == TextObjectKind::BigWord {
                    class_of_grapheme(c) != WordClass::Whitespace
                } else {
                    class_of_grapheme(c) == WordClass::Word
                }
            };
            let is_whitespace = |c: &str| class_of_grapheme(c) == WordClass::Whitespace;

            let mut start = col;
            let mut end = col;

            if start < chars.len() {
                let start_is_word = is_word_char(chars[start]);
                if !start_is_word && !is_whitespace(chars[start]) && kind == TextObjectKind::Word {
                    while start > 0
                        && !is_word_char(chars[start - 1])
                        && !is_whitespace(chars[start - 1])
                    {
                        start -= 1;
                    }
                    while end + 1 < chars.len()
                        && !is_word_char(chars[end + 1])
                        && !is_whitespace(chars[end + 1])
                    {
                        end += 1;
                    }
                } else if start_is_word {
                    while start > 0 && is_word_char(chars[start - 1]) {
                        start -= 1;
                    }
                    while end + 1 < chars.len() && is_word_char(chars[end + 1]) {
                        end += 1;
                    }
                } else {
                    while start > 0 && is_whitespace(chars[start - 1]) {
                        start -= 1;
                    }
                    while end + 1 < chars.len() && is_whitespace(chars[end + 1]) {
                        end += 1;
                    }
                }
            }

            if scope == TextObjectScope::Around
                && end + 1 < chars.len()
                && is_whitespace(chars[end + 1])
            {
                while end + 1 < chars.len() && is_whitespace(chars[end + 1]) {
                    end += 1;
                }
            }

            let start_char = buffer.char_idx_at(line, start);
            let end_char = buffer
                .grapheme_char_range(line, end)
                .map(|(_, e)| e)
                .unwrap_or_else(|| buffer.char_idx_at(line, end));
            Some(TextRange {
                start_line: line,
                start_col: start,
                end_line: line,
                end_col: end,
                start_char,
                end_char,
            })
        }
        TextObjectKind::DoubleQuote | TextObjectKind::SingleQuote | TextObjectKind::Backtick => {
            let q = match kind {
                TextObjectKind::DoubleQuote => "\"",
                TextObjectKind::SingleQuote => "'",
                TextObjectKind::Backtick => "`",
                _ => unreachable!(),
            };

            let mut qs = vec![];
            for (i, &c) in chars.iter().enumerate() {
                if c == q {
                    qs.push(i);
                }
            }

            for p in qs.chunks(2) {
                if p.len() == 2 && (p[0] <= col && col <= p[1] || p[0] > col) {
                    let (s, e) = if scope == TextObjectScope::Inner {
                        (p[0] + 1, p[1].saturating_sub(1))
                    } else {
                        (p[0], p[1])
                    };
                    if s <= e {
                        return Some(TextRange {
                            start_line: line,
                            start_col: s,
                            end_line: line,
                            end_col: e,
                            start_char: buffer.char_idx_at(line, s),
                            end_char: buffer
                                .grapheme_char_range(line, e)
                                .map(|(_, end_c)| end_c)
                                .unwrap_or_else(|| buffer.char_idx_at(line, e) + 1),
                        });
                    }
                }
            }
            None
        }
        TextObjectKind::Paren | TextObjectKind::Bracket | TextObjectKind::Brace => {
            let (open, close) = match kind {
                TextObjectKind::Paren => ('(', ')'),
                TextObjectKind::Bracket => ('[', ']'),
                TextObjectKind::Brace => ('{', '}'),
                _ => unreachable!(),
            };

            let mut s_l = line;
            let mut s_c = col;
            let mut depth = 0;
            let mut found_start = None;

            loop {
                let ch = get_char(buffer, s_l, s_c).unwrap_or('\n');
                if ch == close && (s_l, s_c) != (line, col) {
                    depth += 1;
                } else if ch == open {
                    if depth == 0 {
                        found_start = Some((s_l, s_c));
                        break;
                    }
                    depth -= 1;
                }
                if let Some((nl, nc)) = prev_pos(buffer, s_l, s_c) {
                    s_l = nl;
                    s_c = nc;
                } else {
                    break;
                }
            }

            if let Some((start_l, start_c)) = found_start {
                let mut e_l = start_l;
                let mut e_c = start_c;
                let mut depth = 0;
                let mut found_end = None;

                loop {
                    let ch = get_char(buffer, e_l, e_c).unwrap_or('\n');
                    if ch == open {
                        depth += 1;
                    } else if ch == close {
                        depth -= 1;
                        if depth == 0 {
                            found_end = Some((e_l, e_c));
                            break;
                        }
                    }
                    if let Some((nl, nc)) = next_pos(buffer, e_l, e_c) {
                        e_l = nl;
                        e_c = nc;
                    } else {
                        break;
                    }
                }

                if let Some((end_l, end_c)) = found_end {
                    let mut real_s_l = start_l;
                    let mut real_s_c = start_c;
                    let mut real_e_l = end_l;
                    let mut real_e_c = end_c;

                    if scope == TextObjectScope::Inner {
                        if let Some((nl, nc)) = next_pos(buffer, start_l, start_c) {
                            real_s_l = nl;
                            real_s_c = nc;
                        }
                        if let Some((nl, nc)) = prev_pos(buffer, end_l, end_c) {
                            real_e_l = nl;
                            real_e_c = nc;
                        }
                    }

                    let start_char = buffer.char_idx_at(real_s_l, real_s_c);
                    let end_char = buffer
                        .grapheme_char_range(real_e_l, real_e_c)
                        .map(|(_, end_c)| end_c)
                        .unwrap_or_else(|| buffer.char_idx_at(real_e_l, real_e_c) + 1);

                    if start_char <= end_char {
                        return Some(TextRange {
                            start_line: real_s_l,
                            start_col: real_s_c,
                            end_line: real_e_l,
                            end_col: real_e_c,
                            start_char,
                            end_char,
                        });
                    }
                }
            } else {
                // fall back to forward search for opener
                let mut e_l = line;
                let mut e_c = col;
                loop {
                    let ch = get_char(buffer, e_l, e_c).unwrap_or('\n');
                    if ch == open {
                        // restart from here
                        return resolve_text_object(buffer, e_l, e_c, scope, kind);
                    }
                    if let Some((nl, nc)) = next_pos(buffer, e_l, e_c) {
                        e_l = nl;
                        e_c = nc;
                    } else {
                        break;
                    }
                }
            }

            None
        }
    }
}

pub fn paragraph_backward(buffer: &Buffer, line: usize, count: usize) -> (usize, usize) {
    if buffer.line_count() == 0 {
        return (0, 0);
    }
    let mut current_line = line.min(buffer.line_count() - 1);
    let is_blank = |l: usize| buffer.line_str(l).trim().is_empty();

    for _ in 0..count.max(1) {
        if current_line == 0 {
            break;
        }
        // Step upward skipping any blank lines
        while current_line > 0 && is_blank(current_line) {
            current_line -= 1;
        }
        // Then skip non-blank lines until landing on a blank line (or line 0)
        while current_line > 0 && !is_blank(current_line) {
            current_line -= 1;
        }
    }
    (current_line, 0)
}

pub fn paragraph_forward(buffer: &Buffer, line: usize, count: usize) -> (usize, usize) {
    let line_count = buffer.line_count();
    if line_count == 0 {
        return (0, 0);
    }
    let last_line = line_count - 1;
    let mut current_line = line.min(last_line);
    let is_blank = |l: usize| buffer.line_str(l).trim().is_empty();

    for _ in 0..count.max(1) {
        if current_line >= last_line {
            break;
        }
        // Step downward skipping any blank lines
        while current_line < last_line && is_blank(current_line) {
            current_line += 1;
        }
        // Then skip non-blank lines until landing on a blank line (or last_line)
        while current_line < last_line && !is_blank(current_line) {
            current_line += 1;
        }
    }
    (current_line, 0)
}

pub fn line_last_non_blank_col(buffer: &Buffer, line: usize) -> usize {
    if line >= buffer.line_count() {
        return 0;
    }
    let line_str = buffer.line_str(line);
    let mut last_non_blank = None;
    for (idx, g) in line_str.graphemes(true).enumerate() {
        if !g.chars().all(|c| c.is_whitespace()) {
            last_non_blank = Some(idx);
        }
    }
    last_non_blank.unwrap_or(0)
}

pub fn word_under_cursor(buffer: &Buffer, line: usize, col: usize) -> Option<String> {
    if line >= buffer.line_count() {
        return None;
    }
    let line_str = buffer.line_str(line);
    let graphemes: Vec<&str> = line_str.graphemes(true).collect();
    if graphemes.is_empty() {
        return None;
    }

    let is_word_g = |g: &str| {
        g.chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    };

    if col < graphemes.len() && is_word_g(graphemes[col]) {
        let mut start = col;
        while start > 0 && is_word_g(graphemes[start - 1]) {
            start -= 1;
        }
        let mut end = col + 1;
        while end < graphemes.len() && is_word_g(graphemes[end]) {
            end += 1;
        }
        return Some(graphemes[start..end].concat());
    }

    let scan_start = col.min(graphemes.len());
    let first_word_idx = graphemes[scan_start..]
        .iter()
        .position(|g| is_word_g(g))
        .map(|rel| scan_start + rel)?;

    let mut end = first_word_idx + 1;
    while end < graphemes.len() && is_word_g(graphemes[end]) {
        end += 1;
    }
    Some(graphemes[first_word_idx..end].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Buffer;

    fn make_buffer(s: &str) -> Buffer {
        Buffer::from_text(s, None)
    }

    #[test]
    fn big_word_and_ge_motions_handle_punctuation_and_line_boundaries() {
        let buf2 = make_buffer("alpha beta\n  gamma_1! delta");
        assert_eq!(word_end_backward(&buf2, 1, 11, 1), (1, 9));
        assert_eq!(word_end_backward(&buf2, 1, 9, 1), (1, 8));
        assert_eq!(word_end_backward(&buf2, 1, 8, 1), (0, 9));
        assert_eq!(word_end_backward(&buf2, 0, 9, 1), (0, 4));

        let buf = make_buffer("foo.bar baz-qux\nend");

        assert_eq!(big_word_forward(&buf, 0, 0, 1), (0, 8));
        assert_eq!(big_word_forward(&buf, 0, 8, 1), (1, 0));

        assert_eq!(big_word_backward(&buf, 1, 0, 1), (0, 8));
        assert_eq!(big_word_backward(&buf, 0, 8, 1), (0, 0));

        assert_eq!(big_word_end(&buf, 0, 0, 1), (0, 6));
        assert_eq!(big_word_end(&buf, 0, 6, 1), (1, 2));

        assert_eq!(word_end_backward(&buf, 0, 8, 1), (0, 6));
        assert_eq!(word_end_backward(&buf, 0, 6, 1), (0, 3));
        assert_eq!(word_end_backward(&buf, 0, 3, 1), (0, 2));
        assert_eq!(word_end_backward(&buf, 1, 0, 1), (0, 14));
    }

    #[test]
    fn matching_bracket_handles_multiline_nesting_and_forward_scan() {
        let buf = make_buffer("fn f() {\n  if (a) { b }\n}");
        assert_eq!(find_matching_bracket(&buf, 0, 7), Some((2, 0)));
        assert_eq!(find_matching_bracket(&buf, 2, 0), Some((0, 7)));
        assert_eq!(find_matching_bracket(&buf, 1, 9), Some((1, 13)));
        assert_eq!(find_matching_bracket(&buf, 0, 0), Some((0, 5)));

        let buf2 = make_buffer("no brackets");
        assert_eq!(find_matching_bracket(&buf2, 0, 0), None);
    }

    #[test]
    fn char_find_multiline_missing_returns_none() {
        let buf = make_buffer("first line\nsecond line\nthird line");
        assert_eq!(
            find_char_on_line(&buf, 0, 0, CharFindKind::FindForward, 'z', 1),
            None
        );
        assert_eq!(
            find_char_on_line(&buf, 1, 0, CharFindKind::TillForward, 'z', 1),
            None
        );
        assert_eq!(
            find_char_on_line(&buf, 0, 8, CharFindKind::FindBackward, 'z', 1),
            None
        );
        assert_eq!(
            find_char_on_line(&buf, 1, 8, CharFindKind::TillBackward, 'z', 1),
            None
        );
    }

    #[test]
    fn char_find_f_f_t_t_with_counts_and_unicode() {
        let buf = make_buffer("a,b,界,d");
        assert_eq!(
            find_char_on_line(&buf, 0, 0, CharFindKind::FindForward, ',', 1),
            Some(1)
        );
        assert_eq!(
            find_char_on_line(&buf, 0, 0, CharFindKind::FindForward, ',', 2),
            Some(3)
        );
        assert_eq!(
            find_char_on_line(&buf, 0, 0, CharFindKind::TillForward, ',', 2),
            Some(2)
        );

        assert_eq!(
            find_char_on_line(&buf, 0, 6, CharFindKind::FindBackward, ',', 1),
            Some(5)
        );
        assert_eq!(
            find_char_on_line(&buf, 0, 6, CharFindKind::TillBackward, ',', 1),
            Some(6)
        );

        assert_eq!(
            find_char_on_line(&buf, 0, 6, CharFindKind::TillBackward, 'b', 1),
            Some(3)
        );

        assert_eq!(
            find_char_on_line(&buf, 0, 0, CharFindKind::FindForward, 'z', 1),
            None
        );
    }

    #[test]
    fn text_objects_word_bigword_quotes_and_nested_multiline_brackets() {
        let buf_mb = make_buffer("  界テスト  ");
        let r = resolve_text_object(&buf_mb, 0, 3, TextObjectScope::Inner, TextObjectKind::Word)
            .unwrap();
        assert_eq!(buf_mb.slice_chars(r.start_char, r.end_char), "界テスト");

        let buf_mb2 = make_buffer("say \"世界🚀\"");
        let r = resolve_text_object(
            &buf_mb2,
            0,
            5,
            TextObjectScope::Inner,
            TextObjectKind::DoubleQuote,
        )
        .unwrap();
        assert_eq!(buf_mb2.slice_chars(r.start_char, r.end_char), "世界🚀");

        let r = resolve_text_object(
            &buf_mb2,
            0,
            5,
            TextObjectScope::Around,
            TextObjectKind::DoubleQuote,
        )
        .unwrap();
        assert_eq!(buf_mb2.slice_chars(r.start_char, r.end_char), "\"世界🚀\"");

        let buf = make_buffer("  foo.bar  ");

        let r =
            resolve_text_object(&buf, 0, 2, TextObjectScope::Inner, TextObjectKind::Word).unwrap();
        assert_eq!(buf.slice_chars(r.start_char, r.end_char), "foo");

        let r =
            resolve_text_object(&buf, 0, 2, TextObjectScope::Around, TextObjectKind::Word).unwrap();
        assert_eq!(buf.slice_chars(r.start_char, r.end_char), "foo");

        let r = resolve_text_object(&buf, 0, 2, TextObjectScope::Inner, TextObjectKind::BigWord)
            .unwrap();
        assert_eq!(buf.slice_chars(r.start_char, r.end_char), "foo.bar");

        let r = resolve_text_object(&buf, 0, 2, TextObjectScope::Around, TextObjectKind::BigWord)
            .unwrap();
        assert_eq!(buf.slice_chars(r.start_char, r.end_char), "foo.bar  ");

        let buf2 = make_buffer("say \"hi there\" ok");
        let r = resolve_text_object(
            &buf2,
            0,
            6,
            TextObjectScope::Inner,
            TextObjectKind::DoubleQuote,
        )
        .unwrap();
        assert_eq!(buf2.slice_chars(r.start_char, r.end_char), "hi there");

        let r = resolve_text_object(
            &buf2,
            0,
            6,
            TextObjectScope::Around,
            TextObjectKind::DoubleQuote,
        )
        .unwrap();
        assert_eq!(buf2.slice_chars(r.start_char, r.end_char), "\"hi there\"");

        let r = resolve_text_object(
            &buf2,
            0,
            0,
            TextObjectScope::Inner,
            TextObjectKind::DoubleQuote,
        )
        .unwrap();
        assert_eq!(buf2.slice_chars(r.start_char, r.end_char), "hi there");

        let buf3 = make_buffer("fn f() {\n  if (a) { b }\n}");

        let r = resolve_text_object(&buf3, 1, 11, TextObjectScope::Inner, TextObjectKind::Brace)
            .unwrap();
        assert_eq!(buf3.slice_chars(r.start_char, r.end_char), " b ");

        let r = resolve_text_object(&buf3, 1, 11, TextObjectScope::Around, TextObjectKind::Brace)
            .unwrap();
        assert_eq!(buf3.slice_chars(r.start_char, r.end_char), "{ b }");

        let r = resolve_text_object(&buf3, 0, 7, TextObjectScope::Around, TextObjectKind::Brace)
            .unwrap();
        assert_eq!(
            buf3.slice_chars(r.start_char, r.end_char),
            "{\n  if (a) { b }\n}"
        );

        let r = resolve_text_object(&buf3, 1, 6, TextObjectScope::Inner, TextObjectKind::Paren)
            .unwrap();
        assert_eq!(buf3.slice_chars(r.start_char, r.end_char), "a");

        let r = resolve_text_object(&buf3, 1, 6, TextObjectScope::Around, TextObjectKind::Paren)
            .unwrap();
        assert_eq!(buf3.slice_chars(r.start_char, r.end_char), "(a)");

        let buf4 = make_buffer("hello");
        assert_eq!(
            resolve_text_object(
                &buf4,
                0,
                0,
                TextObjectScope::Inner,
                TextObjectKind::DoubleQuote
            ),
            None
        );
        assert_eq!(
            resolve_text_object(&buf4, 0, 0, TextObjectScope::Inner, TextObjectKind::Paren),
            None
        );
    }

    #[test]
    fn paragraph_backward_and_forward_handle_blank_lines_counts_and_clamping() {
        let text = "\
line 0
line 1

line 3
line 4


line 7
line 8";
        let buf = make_buffer(text);

        // Forward {}:
        // From line 4, count 1 -> blank line 5
        assert_eq!(paragraph_forward(&buf, 4, 1), (5, 0));
        // From line 4, count 2 -> skips blank line 6, goes through lines 7, 8 to EOF
        assert_eq!(paragraph_forward(&buf, 4, 2), (8, 0));
        // From blank line 5, count 1 -> skips blank line 6, goes through lines 7, 8 to EOF
        assert_eq!(paragraph_forward(&buf, 5, 1), (8, 0));
        // From EOF line 8, count 1 -> clamped to line 8
        assert_eq!(paragraph_forward(&buf, 8, 1), (8, 0));
        // From line 0, count 1 -> blank line 2
        assert_eq!(paragraph_forward(&buf, 0, 1), (2, 0));
        // From line 1, count 2 -> blank line 2, then blank line 5
        assert_eq!(paragraph_forward(&buf, 1, 2), (5, 0));

        // Backward {}:
        // From line 4, count 1 -> blank line 2
        assert_eq!(paragraph_backward(&buf, 4, 1), (2, 0));
        // From line 4, count 2 -> goes through lines 1, 0 to BOF
        assert_eq!(paragraph_backward(&buf, 4, 2), (0, 0));
        // From blank line 6, count 1 -> skips blank line 5, goes through 4, 3, lands at blank line 2
        assert_eq!(paragraph_backward(&buf, 6, 1), (2, 0));
        // From BOF line 0, count 1 -> clamped to line 0
        assert_eq!(paragraph_backward(&buf, 0, 1), (0, 0));

        // Buffer with only blank lines
        let blank_buf = make_buffer("\n\n\n");
        assert_eq!(paragraph_forward(&blank_buf, 0, 1), (2, 0));
        assert_eq!(paragraph_backward(&blank_buf, 2, 1), (0, 0));
    }

    #[test]
    fn line_last_non_blank_col_handles_trailing_whitespace_and_blank_lines() {
        let text = "hello world   \n   \n\tabc  def  \n\n";
        let buf = make_buffer(text);

        // Line 0: "hello world   " -> last non-blank 'd' at col 10
        assert_eq!(line_last_non_blank_col(&buf, 0), 10);
        // Line 1: "   " -> blank line returns 0
        assert_eq!(line_last_non_blank_col(&buf, 1), 0);
        // Line 2: "\tabc  def  " -> last non-blank 'f' at col 8
        assert_eq!(line_last_non_blank_col(&buf, 2), 8);
        // Line 3: "" -> 0
        assert_eq!(line_last_non_blank_col(&buf, 3), 0);
        // Line out of bounds
        assert_eq!(line_last_non_blank_col(&buf, 99), 0);
    }

    #[test]
    fn word_under_cursor_on_word_scanning_forward_and_none() {
        let buf = make_buffer("  let my_var = 42;\n   (foo_bar)\n   \n");

        // Cursor on word
        assert_eq!(word_under_cursor(&buf, 0, 6), Some("my_var".to_string()));
        assert_eq!(word_under_cursor(&buf, 0, 2), Some("let".to_string()));
        assert_eq!(word_under_cursor(&buf, 0, 15), Some("42".to_string()));

        // Cursor before word scanning forward
        // Col 0 is ' ' -> scans forward to 'let'
        assert_eq!(word_under_cursor(&buf, 0, 0), Some("let".to_string()));
        // Col 5 is ' ' -> scans forward to 'my_var'
        assert_eq!(word_under_cursor(&buf, 0, 5), Some("my_var".to_string()));
        // Col 3 on line 1 is '(' -> scans forward to 'foo_bar'
        assert_eq!(word_under_cursor(&buf, 1, 3), Some("foo_bar".to_string()));

        // No word forward on line
        assert_eq!(word_under_cursor(&buf, 0, 17), None); // at ';'
        assert_eq!(word_under_cursor(&buf, 2, 0), None); // blank line
        assert_eq!(word_under_cursor(&buf, 99, 0), None); // out of bounds line
    }

    #[test]
    fn find_matching_bracket_bounded_nested_multiline_unmatched_and_span() {
        let buf = make_buffer(
            "fn f(a: [u8; 2]) {\n  let x = (1 + (2 * 3));\n  if a[0] == 1 { return; }\n}",
        );

        // Does NOT scan forward when cursor is not on a bracket
        assert_eq!(find_matching_bracket_bounded(&buf, 0, 0, 100), None);
        assert_eq!(find_matching_bracket_bounded(&buf, 0, 1, 100), None);

        // Same-line parens and brackets
        assert_eq!(
            find_matching_bracket_bounded(&buf, 0, 4, 100),
            Some((0, 15))
        );
        assert_eq!(
            find_matching_bracket_bounded(&buf, 0, 15, 100),
            Some((0, 4))
        );
        assert_eq!(
            find_matching_bracket_bounded(&buf, 0, 8, 100),
            Some((0, 14))
        );
        assert_eq!(
            find_matching_bracket_bounded(&buf, 0, 14, 100),
            Some((0, 8))
        );

        // Nested parens on line 1: "  let x = (1 + (2 * 3));"
        assert_eq!(
            find_matching_bracket_bounded(&buf, 1, 10, 100),
            Some((1, 22))
        );
        assert_eq!(
            find_matching_bracket_bounded(&buf, 1, 22, 100),
            Some((1, 10))
        );
        assert_eq!(
            find_matching_bracket_bounded(&buf, 1, 15, 100),
            Some((1, 21))
        );
        assert_eq!(
            find_matching_bracket_bounded(&buf, 1, 21, 100),
            Some((1, 15))
        );

        // Multi-line nested braces: line 0 col 17 '{' matches line 3 col 0 '}' skipping line 2 '{' '}'
        assert_eq!(
            find_matching_bracket_bounded(&buf, 0, 17, 100),
            Some((3, 0))
        );
        assert_eq!(
            find_matching_bracket_bounded(&buf, 3, 0, 100),
            Some((0, 17))
        );

        // Exact max_line_span boundary (distance is 3 lines)
        assert_eq!(find_matching_bracket_bounded(&buf, 0, 17, 3), Some((3, 0)));
        assert_eq!(find_matching_bracket_bounded(&buf, 3, 0, 3), Some((0, 17)));
        // Beyond max_line_span (distance 3 > 2) returns None in both directions
        assert_eq!(find_matching_bracket_bounded(&buf, 0, 17, 2), None);
        assert_eq!(find_matching_bracket_bounded(&buf, 3, 0, 2), None);

        // max_line_span = 0 still matches on same line, not across lines
        assert_eq!(find_matching_bracket_bounded(&buf, 1, 10, 0), Some((1, 22)));
        assert_eq!(find_matching_bracket_bounded(&buf, 0, 17, 0), None);

        // Unmatched brackets return None
        let unmatched = make_buffer("((a)\n]foo{");
        assert_eq!(find_matching_bracket_bounded(&unmatched, 0, 0, 100), None);
        assert_eq!(
            find_matching_bracket_bounded(&unmatched, 0, 1, 100),
            Some((0, 3))
        );
        assert_eq!(find_matching_bracket_bounded(&unmatched, 1, 0, 100), None);
        assert_eq!(find_matching_bracket_bounded(&unmatched, 1, 4, 100), None);

        // Out-of-bounds line / col
        assert_eq!(find_matching_bracket_bounded(&buf, 99, 0, 100), None);
        assert_eq!(find_matching_bracket_bounded(&buf, 0, 99, 100), None);

        // Multi-codepoint grapheme cluster before brackets uses grapheme column indices
        let unicode_buf = make_buffer("e\u{0301}(x)");
        assert_eq!(
            find_matching_bracket_bounded(&unicode_buf, 0, 1, 100),
            Some((0, 3))
        );
        assert_eq!(
            find_matching_bracket_bounded(&unicode_buf, 0, 3, 100),
            Some((0, 1))
        );
    }
}
