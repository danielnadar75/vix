use std::path::{Path, PathBuf};

pub fn path_to_uri(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let path_str = path.to_str()?;
    let mut s = String::from("file://");
    for byte in path_str.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                s.push(byte as char);
            }
            _ => {
                s.push_str(&format!("%{:02X}", byte));
            }
        }
    }
    Some(s)
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    if !uri.starts_with("file://") {
        return None;
    }
    let rest = &uri["file://".len()..];
    let encoded = if let Some(slash_idx) = rest.find('/') {
        let host = &rest[..slash_idx];
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            return None;
        }
        &rest[slash_idx..]
    } else {
        rest
    };
    let mut bytes = Vec::new();
    let mut chars = encoded.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let h1 = chars.next()?.to_digit(16)?;
            let h2 = chars.next()?.to_digit(16)?;
            bytes.push(((h1 << 4) | h2) as u8);
        } else {
            let mut buf = [0; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }
    let decoded = String::from_utf8(bytes).ok()?;
    Some(PathBuf::from(decoded))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn round_trips_spaces_unicode_percent_and_rejects_non_file() {
        let original = Path::new("/tmp/my dir/café #1%20.rs");
        let uri = path_to_uri(original).unwrap();
        let path = uri_to_path(&uri).unwrap();
        assert_eq!(original, path);
        assert_eq!(uri_to_path("https://example.com/a.rs"), None);
        assert_eq!(
            uri_to_path("file://localhost/tmp/a.rs").unwrap(),
            Path::new("/tmp/a.rs")
        );
        assert_eq!(uri_to_path("file://remote-host/tmp/a.rs"), None);
    }
}
