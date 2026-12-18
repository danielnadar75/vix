use crate::app::Cursor;
use crate::buffer::Buffer;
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

use crate::key::Mode;

fn clamp_cursor(buffer: &Buffer, cursor: &mut Cursor, mode: Mode) {
    let max_line = buffer.line_count().saturating_sub(1);
    if cursor.line > max_line {
        cursor.line = max_line;
    }
    let count = buffer.line_grapheme_count(cursor.line);
    let max_col = match mode {
        Mode::Insert => count,
        _ => count.saturating_sub(1),
    };
    if cursor.col > max_col {
        cursor.col = max_col;
    }
    cursor.desired_display_col = buffer.display_col_for_grapheme(cursor.line, cursor.col);
}

pub fn normalize_to_lf_only(text: &str) -> String {
    text.replace("\r\n", "\n").replace("\r", "\n")
}

pub fn apply_lsp_text_edits(
    buffer: &mut Buffer,
    history: &mut History,
    cursor: &mut Cursor,
    edits: &[LspTextEdit],
    enc: PositionEncoding,
    mode: Mode,
) -> Result<bool, FormatError> {
    if edits.is_empty() {
        return Ok(false);
    }

    let mut parsed_edits = Vec::with_capacity(edits.len());
    for edit in edits {
        if edit.range.start.line > edit.range.end.line
            || (edit.range.start.line == edit.range.end.line
                && edit.range.start.character > edit.range.end.character)
        {
            return Err(FormatError::Io("Reversed LSP edit range".to_string()));
        }
        let start_char = lsp_pos_to_char_idx(buffer.rope(), edit.range.start.clone(), enc);
        let end_char = lsp_pos_to_char_idx(buffer.rope(), edit.range.end.clone(), enc);
        if start_char > end_char {
            return Err(FormatError::Io("Reversed LSP edit range".to_string()));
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
        let normalized = normalize_to_lf_only(text);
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
        let normalized = normalize_to_lf_only(&text);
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

    clamp_cursor(buffer, cursor, mode);

    history.commit_group(cursor.clone());
    Ok(true)
}

pub fn apply_full_text_replacement(
    buffer: &mut Buffer,
    history: &mut History,
    cursor: &mut Cursor,
    formatted: &str,
    mode: Mode,
) -> bool {
    let formatted = normalize_to_lf_only(formatted);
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

    clamp_cursor(buffer, cursor, mode);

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
    mode: Mode,
) -> Result<bool, FormatError> {
    let rope = buffer.rope().clone();
    let mut new_lines = Vec::new();
    let mut current_indent: usize = 0;

    let mut in_string = false;
    let mut in_backtick = false;
    let mut in_raw_string: Option<usize> = None;
    let mut block_comment_depth: usize = 0;
    let mut escape_next = false;
    let mut estimated_output_len = 0usize;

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

        let started_in_literal = in_string || in_backtick || in_raw_string.is_some();

        let trimmed = if started_in_literal {
            line_str.as_str()
        } else {
            line_str.trim_start()
        };

        let mut line_indent = current_indent;
        if !started_in_literal && block_comment_depth == 0 && trimmed.starts_with('}') {
            line_indent = current_indent.saturating_sub(1);
        }

        if line_idx >= start_line {
            let separator_bytes = usize::from(!new_lines.is_empty());
            if started_in_literal {
                estimated_output_len = estimated_output_len
                    .checked_add(line_str.len())
                    .and_then(|x| x.checked_add(separator_bytes))
                    .ok_or(FormatError::OutputTooLarge)?;
                if estimated_output_len > MAX_BRACE_INDENT_BYTES {
                    return Err(FormatError::OutputTooLarge);
                }
                new_lines.push(line_str.clone());
            } else if trimmed.is_empty() {
                estimated_output_len = estimated_output_len
                    .checked_add(separator_bytes)
                    .ok_or(FormatError::OutputTooLarge)?;
                if estimated_output_len > MAX_BRACE_INDENT_BYTES {
                    return Err(FormatError::OutputTooLarge);
                }
                new_lines.push(String::new());
            } else {
                let indent_spaces = line_indent
                    .checked_mul(tab_width)
                    .ok_or(FormatError::OutputTooLarge)?;
                estimated_output_len = estimated_output_len
                    .checked_add(indent_spaces)
                    .and_then(|x| x.checked_add(trimmed.len()))
                    .and_then(|x| x.checked_add(separator_bytes))
                    .ok_or(FormatError::OutputTooLarge)?;
                if estimated_output_len > MAX_BRACE_INDENT_BYTES {
                    return Err(FormatError::OutputTooLarge);
                }
                new_lines.push(format!("{}{}", " ".repeat(indent_spaces), trimmed));
            }
        }

        let chars: Vec<char> = trimmed.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];

            if block_comment_depth > 0 {
                if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                    block_comment_depth += 1;
                    i += 2;
                    continue;
                }
                if c == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    block_comment_depth -= 1;
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }

            if let Some(hashes) = in_raw_string {
                if c == '"' {
                    let mut matched = 0;
                    while matched < hashes
                        && i + 1 + matched < chars.len()
                        && chars[i + 1 + matched] == '#'
                    {
                        matched += 1;
                    }
                    if matched == hashes {
                        in_raw_string = None;
                        i += 1 + hashes;
                        continue;
                    }
                }
                i += 1;
                continue;
            }

            if escape_next {
                escape_next = false;
                i += 1;
                continue;
            }

            if in_backtick {
                if c == '\\' {
                    escape_next = true;
                } else if c == '`' {
                    in_backtick = false;
                }
                i += 1;
                continue;
            }
            if in_string {
                if c == '\\' {
                    escape_next = true;
                } else if c == '"' {
                    in_string = false;
                }
                i += 1;
                continue;
            }

            // Detect Rust raw strings: r"...", r#"..."#, br#"..."#
            if c == 'r'
                && (i == 0
                    || (!chars[i - 1].is_alphanumeric() && chars[i - 1] != '_')
                    || (chars[i - 1] == 'b'
                        && (i == 1 || (!chars[i - 2].is_alphanumeric() && chars[i - 2] != '_'))))
            {
                let mut j = i + 1;
                while j < chars.len() && chars[j] == '#' {
                    j += 1;
                }
                if j < chars.len() && chars[j] == '"' {
                    in_raw_string = Some(j - (i + 1));
                    i = j + 1;
                    continue;
                }
            }

            if c == '"' {
                in_string = true;
            } else if c == '`' {
                in_backtick = true;
            } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                break;
            } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                block_comment_depth += 1;
                i += 2;
                continue;
            } else if c == '{' {
                current_indent += 1;
            } else if c == '}' {
                current_indent = current_indent.saturating_sub(1);
            }
            i += 1;
        }
    }

    let start_char = rope.line_to_char(start_line);
    let end_char = if end_line + 1 < rope.len_lines() {
        rope.line_to_char(end_line + 1)
    } else {
        rope.len_chars()
    };

    let old_text = rope.slice(start_char..end_char).to_string();
    let mut new_text = new_lines.join("\n");
    if old_text.ends_with('\n') {
        new_text.push('\n');
    }

    if old_text == new_text {
        return Ok(false);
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

    clamp_cursor(buffer, cursor, mode);
    history.commit_group(cursor.clone());
    Ok(true)
}

pub const MAX_FORMATTER_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_BRACE_INDENT_BYTES: usize = 16 * 1024 * 1024;

pub struct CliFormatJob {
    pub doc_id: crate::layout_tree::DocId,
    pub snapshot: (u64, u64),
    pub rx: std::sync::mpsc::Receiver<Result<String, FormatError>>,
}

pub fn has_explicit_cli_formatter(
    lang: crate::syntax::LanguageId,
    config: &crate::config::LspConfig,
) -> bool {
    matches!(
        config.language_config(lang).map(|c| &c.formatter),
        Some(crate::config::FormatterSetting::Custom(cmd)) if !cmd.is_empty()
    )
}

pub fn resolve_cli_formatter_argv(
    lang: crate::syntax::LanguageId,
    config: &crate::config::LspConfig,
    file_path: Option<&std::path::Path>,
) -> Option<Vec<String>> {
    let raw_cmd = match config.language_config(lang).map(|c| &c.formatter) {
        Some(crate::config::FormatterSetting::Custom(cmd)) => Some(cmd.clone()),
        Some(crate::config::FormatterSetting::Disabled) => return None,
        Some(crate::config::FormatterSetting::InheritPreset) | None => {
            let preset = crate::lsp::presets::preset_for(lang);
            if preset.formatter.is_empty() {
                return None;
            }
            Some(preset.formatter.iter().map(|s| s.to_string()).collect())
        }
    }?;

    if raw_cmd.is_empty() {
        return None;
    }

    let file_str = match file_path {
        Some(p) => {
            let s = p.to_string_lossy().into_owned();
            if p.is_relative() && s.starts_with('-') {
                format!("./{}", s)
            } else {
                s
            }
        }
        None => format!("stdin.{}", lang.name()),
    };

    Some(
        raw_cmd
            .into_iter()
            .map(|s| s.replace("{file}", &file_str))
            .collect(),
    )
}

pub fn run_cli_formatter_sync(
    argv: &[String],
    input: &str,
    cwd: Option<&std::path::Path>,
    timeout: std::time::Duration,
) -> Result<String, FormatError> {
    run_cli_formatter_sync_internal(argv, input, cwd, timeout, MAX_FORMATTER_OUTPUT_BYTES)
}

#[cfg(unix)]
fn kill_process_group(pgid: u32) {
    if pgid == 0 {
        return;
    }
    let _ = std::process::Command::new("kill")
        .args(["-s", "KILL", "--", &format!("-{}", pgid)])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

pub(crate) fn run_cli_formatter_sync_internal(
    argv: &[String],
    input: &str,
    cwd: Option<&std::path::Path>,
    timeout: std::time::Duration,
    output_cap: usize,
) -> Result<String, FormatError> {
    if argv.is_empty() {
        return Err(FormatError::EmptyCommand);
    }
    let mut cmd = std::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(FormatError::NotFound(argv[0].clone()));
        }
        Err(e) => return Err(FormatError::Io(e.to_string())),
    };

    let mut stdin = child.stdin.take().unwrap();
    let input_owned = input.to_string();
    let (stdin_tx, stdin_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::Write;
        let res = stdin.write_all(input_owned.as_bytes());
        let _ = stdin_tx.send(res);
    });

    let mut stdout = child.stdout.take().unwrap();
    let (stdout_tx, stdout_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            if buf.len() > output_cap {
                let _ = stdout_tx.send(Err(FormatError::OutputTooLarge));
                return;
            }
            match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let space_left = output_cap.saturating_sub(buf.len());
                    let to_extend = n.min(space_left + 1);
                    buf.extend_from_slice(&chunk[..to_extend]);
                }
                Err(e) => {
                    let _ = stdout_tx.send(Err(FormatError::Io(e.to_string())));
                    return;
                }
            }
        }
        if buf.len() > output_cap {
            let _ = stdout_tx.send(Err(FormatError::OutputTooLarge));
        } else {
            let _ = stdout_tx.send(String::from_utf8(buf).map_err(|_| FormatError::InvalidUtf8));
        }
    });

    let mut stderr = child.stderr.take().unwrap();
    let (stderr_tx, stderr_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match stderr.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let space = 8192usize.saturating_sub(buf.len());
                    let to_extend = n.min(space);
                    buf.extend_from_slice(&chunk[..to_extend]);
                    // Keep reading and discarding until EOF to prevent SIGPIPE
                }
                Err(_) => break,
            }
        }
        let _ = stderr_tx.send(String::from_utf8_lossy(&buf).into_owned());
    });

    let mut stdout_result = None;
    let start = std::time::Instant::now();
    let status = loop {
        if stdout_result.is_none() {
            let received = stdout_rx.try_recv();
            if let Ok(res) = received {
                if matches!(res, Err(FormatError::OutputTooLarge)) {
                    #[cfg(unix)]
                    kill_process_group(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(FormatError::OutputTooLarge);
                }
                stdout_result = Some(res);
            }
        }

        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if start.elapsed() > timeout {
                    #[cfg(unix)]
                    kill_process_group(child.id());
                    let _ = child.kill(); // Fallback for direct child
                    let _ = child.wait();
                    return Err(FormatError::TimedOut(timeout.as_millis() as u64));
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(FormatError::Io(e.to_string()));
            }
        }
    };

    let deadline = start + timeout;
    let out = match stdout_result {
        Some(res) => res,
        None => {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            match stdout_rx.recv_timeout(remaining) {
                Ok(res) => res,
                Err(_) => {
                    #[cfg(unix)]
                    kill_process_group(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    Err(FormatError::TimedOut(timeout.as_millis() as u64))
                }
            }
        }
    };

    let out = match out {
        Ok(s) => s,
        Err(e) => {
            if matches!(e, FormatError::OutputTooLarge) {
                #[cfg(unix)]
                kill_process_group(child.id());
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(e);
        }
    };

    let err_str = {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        match stderr_rx.recv_timeout(remaining) {
            Ok(s) => s,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                #[cfg(unix)]
                kill_process_group(child.id());
                let _ = child.kill();
                let _ = child.wait();
                return Err(FormatError::TimedOut(timeout.as_millis() as u64));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => String::new(),
        }
    };

    if !status.success() {
        return Err(FormatError::NonZeroExit {
            exit_code: status.code(),
            stderr: err_str,
        });
    }

    // Reject exit-0 output if stdin write failed (e.g., BrokenPipe means the formatter didn't read all input).
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    match stdin_rx.recv_timeout(remaining) {
        Ok(Err(e)) => return Err(FormatError::Io(format!("stdin write failed: {}", e))),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            #[cfg(unix)]
            kill_process_group(child.id());
            let _ = child.kill();
            let _ = child.wait();
            return Err(FormatError::TimedOut(timeout.as_millis() as u64));
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            return Err(FormatError::Io("stdin thread disconnected".to_string()));
        }
        _ => {}
    }

    Ok(out)
}

pub fn spawn_cli_formatter_async(
    doc_id: crate::layout_tree::DocId,
    snapshot: (u64, u64),
    argv: Vec<String>,
    input: String,
    cwd: Option<std::path::PathBuf>,
    timeout: std::time::Duration,
) -> CliFormatJob {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let res = run_cli_formatter_sync(&argv, &input, cwd.as_deref(), timeout);
        let _ = tx.send(res);
    });
    CliFormatJob {
        doc_id,
        snapshot,
        rx,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_range_brace_indent_preserves_backticks() {
        let text = "function test() {\nconst a = `\n    hello\n  world`;\n}";
        let mut buffer = Buffer::from_text(text, None);
        let mut history = History::new();
        let mut cursor = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };

        let modified = format_range_brace_indent(
            &mut buffer,
            &mut history,
            &mut cursor,
            0,
            4,
            4,
            Mode::Normal,
        )
        .unwrap();
        assert!(modified);

        // leading spaces inside the backtick string should be preserved!
        assert_eq!(
            buffer.rope().to_string(),
            "function test() {\n    const a = `\n    hello\n  world`;\n}"
        );
    }

    #[test]
    fn brace_indent_preserves_rust_raw_strings_and_ignores_block_comments() {
        let raw_text = "fn f() {\n    let s = r#\"a\"\n  b\"#;\n}";
        let mut buf = Buffer::from_text(raw_text, None);
        let mut hist = History::new();
        let mut cur = Cursor::default();
        let _ = format_range_brace_indent(&mut buf, &mut hist, &mut cur, 2, 2, 4, Mode::Normal)
            .unwrap();
        assert_eq!(buf.rope().to_string(), raw_text);

        let comment_text = "fn f() {\n/* { */\nlet x = 1;\n}";
        let mut buf2 = Buffer::from_text(comment_text, None);
        let mut hist2 = History::new();
        let mut cur2 = Cursor::default();
        let modified =
            format_range_brace_indent(&mut buf2, &mut hist2, &mut cur2, 2, 2, 4, Mode::Normal)
                .unwrap();
        assert!(modified);
        assert_eq!(
            buf2.rope().to_string(),
            "fn f() {\n/* { */\n    let x = 1;\n}"
        );
    }

    #[test]
    fn apply_lsp_edits_rejects_reversed_range_without_mutating() {
        let mut buf = Buffer::from_text("abcdef\n", None);
        let mut hist = History::new();
        let mut cur = Cursor::default();
        let edits = vec![LspTextEdit {
            range: LspRange {
                start: LspPosition {
                    line: 0,
                    character: 4,
                },
                end: LspPosition {
                    line: 0,
                    character: 1,
                },
            },
            new_text: "X".to_string(),
        }];
        let res = apply_lsp_text_edits(
            &mut buf,
            &mut hist,
            &mut cur,
            &edits,
            PositionEncoding::Utf16,
            Mode::Normal,
        );
        assert!(res.is_err());
        assert_eq!(buf.rope().to_string(), "abcdef\n");
    }

    #[test]
    fn test_format_range_brace_indent_output_too_large() {
        let text = "{\na\n}";
        let mut buffer = Buffer::from_text(text, None);
        let mut history = History::new();
        let mut cursor = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };

        // to test the limit, we can just temporarily replace the limit in the test, but since it's hardcoded to 16MB, we just test that a huge tab_width triggers it without memory exhaustion
        let res = format_range_brace_indent(
            &mut buffer,
            &mut history,
            &mut cursor,
            0,
            2,
            MAX_BRACE_INDENT_BYTES,
            Mode::Normal,
        );
        assert!(matches!(res, Err(FormatError::OutputTooLarge)));
        assert_eq!(buffer.rope().to_string(), "{\na\n}");
    }

    #[test]
    fn cli_formatter_pipes_stdin_to_stdout_and_substitutes_file_token() {
        let argv = vec!["sh".to_string(), "-c".to_string(), "tr a-z A-Z".to_string()];
        let res = run_cli_formatter_sync(&argv, "hello\n", None, std::time::Duration::from_secs(1));
        assert_eq!(res, Ok("HELLO\n".to_string()));

        let mut config = crate::config::LspConfig::default();
        let lang_cfg = crate::config::LspLanguageConfig {
            enabled: true,
            cmd: None,
            root_markers: None,
            formatter: crate::config::FormatterSetting::Custom(vec![
                "myfmt".to_string(),
                "--file".to_string(),
                "{file}".to_string(),
                "; rm -rf /".to_string(),
            ]),
            format_on_save: None,
        };
        config
            .languages
            .insert(crate::syntax::LanguageId::Rust, lang_cfg);

        let resolved = resolve_cli_formatter_argv(
            crate::syntax::LanguageId::Rust,
            &config,
            Some(std::path::Path::new("/tmp/foo bar.rs")),
        )
        .unwrap();
        assert_eq!(resolved[2], "/tmp/foo bar.rs");
        assert_eq!(resolved[3], "; rm -rf /");
    }

    #[test]
    fn resolve_cli_formatter_prettier() {
        let config = crate::config::LspConfig::default();
        let resolved = resolve_cli_formatter_argv(
            crate::syntax::LanguageId::TypeScript,
            &config,
            Some(std::path::Path::new("app.ts")),
        )
        .unwrap();
        assert_eq!(
            resolved,
            vec![
                "prettier".to_string(),
                "--stdin-filepath".to_string(),
                "app.ts".to_string()
            ]
        );
    }

    #[test]
    fn resolve_cli_formatter_relative_dash_prefix() {
        let mut config = crate::config::LspConfig::default();
        config.languages.insert(
            crate::syntax::LanguageId::Rust,
            crate::config::LspLanguageConfig {
                enabled: true,
                cmd: None,
                root_markers: None,
                formatter: crate::config::FormatterSetting::Custom(vec![
                    "fmt".to_string(),
                    "{file}".to_string(),
                ]),
                format_on_save: None,
            },
        );
        let resolved = resolve_cli_formatter_argv(
            crate::syntax::LanguageId::Rust,
            &config,
            Some(std::path::Path::new("-evil.js")),
        )
        .unwrap();
        assert_eq!(resolved[1], "./-evil.js");
    }

    #[test]
    fn cli_formatter_times_out_kills_and_reaps_child() {
        let argv = vec!["sh".to_string(), "-c".to_string(), "sleep 5".to_string()];
        let t0 = std::time::Instant::now();
        let res = run_cli_formatter_sync(&argv, "", None, std::time::Duration::from_millis(120));
        let elapsed = t0.elapsed();

        assert!(matches!(res, Err(FormatError::TimedOut(_))));
        assert!(elapsed < std::time::Duration::from_millis(500));
    }

    #[test]
    fn cli_formatter_not_found() {
        let argv = vec!["__vix_nonexistent_formatter_bin__".to_string()];
        let res = run_cli_formatter_sync(&argv, "hi", None, std::time::Duration::from_secs(1));
        assert!(matches!(res, Err(FormatError::NotFound(_))));
    }

    #[test]
    fn cli_formatter_nonzero_exit_and_output_cap() {
        let argv = vec![
            "sh".to_string(),
            "-c".to_string(),
            "echo bad >&2; exit 2".to_string(),
        ];
        let res = run_cli_formatter_sync(&argv, "", None, std::time::Duration::from_secs(1));
        match res {
            Err(FormatError::NonZeroExit {
                exit_code: Some(2),
                stderr,
            }) => {
                assert!(stderr.contains("bad"));
            }
            _ => panic!("unexpected res: {:?}", res),
        }

        let argv2 = vec![
            "sh".to_string(),
            "-c".to_string(),
            "echo too big".to_string(),
        ];
        let res2 =
            run_cli_formatter_sync_internal(&argv2, "", None, std::time::Duration::from_secs(1), 5);
        assert!(matches!(res2, Err(FormatError::OutputTooLarge)));
    }

    use crate::buffer::LineEnding;
    use crate::lsp::protocol::{LspPosition, LspRange};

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
            Mode::Normal,
        )
        .unwrap();
        assert!(modified);

        // Verify in-memory Rope stays LF-only
        assert_eq!(
            buffer.rope().to_string(),
            "fn main() {\nlet str = \"👋\"; // hi\n}\n"
        );

        // Verify saving to a temp file writes exact

        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let temp_dir = std::env::temp_dir().join(format!("vix_crlf_test_{}_{}", pid, nanos));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let file_path = temp_dir.join("test.rs");
        buffer.save(Some(&file_path)).unwrap();
        let saved_content = std::fs::read_to_string(&file_path).unwrap();
        assert_eq!(
            saved_content,
            "fn main() {\r\nlet str = \"👋\"; // hi\r\n}\r\n"
        );

        history.undo(&mut buffer);
        assert_eq!(
            buffer.rope().to_string(),
            "fn main() {\nlet s = \"👋\";\n}\n"
        );

        history.redo(&mut buffer);
        assert_eq!(
            buffer.rope().to_string(),
            "fn main() {\nlet str = \"👋\"; // hi\n}\n"
        );
        let _ = std::fs::remove_dir_all(&temp_dir);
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
            Mode::Normal,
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
            Mode::Normal,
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

        let modified = apply_full_text_replacement(
            &mut buffer,
            &mut history,
            &mut cursor,
            formatted,
            Mode::Normal,
        );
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

        let modified = format_range_brace_indent(
            &mut buffer,
            &mut history,
            &mut cursor,
            0,
            4,
            4,
            Mode::Normal,
        )
        .unwrap();
        assert!(modified);
        assert_eq!(
            buffer.rope().to_string(),
            "fn f() {\n    if a {\n        x();\n    }\n}"
        );

        history.undo(&mut buffer);
        assert_eq!(buffer.rope().to_string(), text);
    }
}

#[cfg(test)]
mod additional_tests {
    use super::*;

    #[test]
    fn brace_indent_multiline_string_corruption() {
        let text = "fn a() {\nlet s = \"multi\nline\nstring\";\n}";
        let mut buffer = Buffer::from_text(text, None);
        let mut history = History::new();
        let mut cursor = Cursor {
            line: 0,
            col: 0,
            desired_display_col: 0,
        };

        format_range_brace_indent(
            &mut buffer,
            &mut history,
            &mut cursor,
            0,
            4,
            4,
            Mode::Normal,
        )
        .unwrap();
        assert_eq!(
            buffer.rope().to_string(),
            "fn a() {\n    let s = \"multi\nline\nstring\";\n}"
        );
    }

    #[test]
    fn test_cli_formatter_rejects_partial_stdin() {
        // A command that exits 0 immediately without reading stdin
        let argv = vec!["true".to_string()];
        // Generate a large stdin so it blocks and triggers BrokenPipe
        let large_input = "a\n".repeat(100_000);
        let res = run_cli_formatter_sync_internal(
            &argv,
            &large_input,
            None,
            std::time::Duration::from_secs(2),
            MAX_FORMATTER_OUTPUT_BYTES,
        );
        assert!(matches!(res, Err(FormatError::Io(_))));
    }
}
