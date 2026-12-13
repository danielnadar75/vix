use std::io::Write;

const BASE64_CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();

    for &[b0, b1, b2] in chunks {
        out.push(BASE64_CHARS[(b0 >> 2) as usize] as char);
        out.push(BASE64_CHARS[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(BASE64_CHARS[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        out.push(BASE64_CHARS[(b2 & 0x3f) as usize] as char);
    }

    match *remainder {
        [b0] => {
            out.push(BASE64_CHARS[(b0 >> 2) as usize] as char);
            out.push(BASE64_CHARS[((b0 & 0x03) << 4) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [b0, b1] => {
            out.push(BASE64_CHARS[(b0 >> 2) as usize] as char);
            out.push(BASE64_CHARS[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
            out.push(BASE64_CHARS[((b1 & 0x0f) << 2) as usize] as char);
            out.push('=');
        }
        _ => {}
    }

    out
}

pub fn format_osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", encode_base64(text.as_bytes()))
}

pub fn write_osc52<W: Write>(writer: &mut W, text: &str) -> std::io::Result<()> {
    let seq = format_osc52(text);
    writer.write_all(seq.as_bytes())?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_vectors_and_utf8() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(
            encode_base64("hello 世界 🚀".as_bytes()),
            "aGVsbG8g5LiW55WMIPCfmoA="
        );
    }

    #[test]
    fn format_and_write_osc52_emits_valid_sequence() {
        assert_eq!(format_osc52("vix"), "\x1b]52;c;dml4\x07");

        let mut buf = Vec::new();
        write_osc52(&mut buf, "vix").unwrap();
        assert_eq!(String::from_utf8(buf).unwrap(), "\x1b]52;c;dml4\x07");
    }

    #[test]
    fn format_osc52_empty_and_multiline() {
        assert_eq!(format_osc52(""), "\x1b]52;c;\x07");
        assert_eq!(
            format_osc52("line1\nline2"),
            "\x1b]52;c;bGluZTEKbGluZTI=\x07"
        );
    }
}
