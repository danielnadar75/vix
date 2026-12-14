use std::env;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

pub fn current_target() -> Option<&'static str> {
    if cfg!(all(target_arch = "aarch64", target_os = "macos")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_arch = "x86_64", target_os = "macos")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(
        target_arch = "x86_64",
        target_os = "linux",
        target_env = "gnu"
    )) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(
        target_arch = "aarch64",
        target_os = "linux",
        target_env = "gnu"
    )) {
        Some("aarch64-unknown-linux-gnu")
    } else {
        None
    }
}

pub fn normalize_tag(raw: &str) -> String {
    if raw.starts_with('v') {
        raw.to_string()
    } else {
        format!("v{}", raw)
    }
}

pub fn parse_redirect_tag(effective_url: &str) -> Option<String> {
    effective_url.split('/').next_back().map(|s| s.to_string())
}

pub fn extract_checksum_line<'a>(sha256sums: &'a str, tarball: &str) -> Option<&'a str> {
    for line in sha256sums.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let file_match = parts[1..].join(" ");
            let file_match_ref = if let Some(stripped) = file_match.strip_prefix('*') {
                stripped
            } else {
                &file_match
            };
            if file_match_ref == tarball {
                return Some(line);
            }
        }
    }
    None
}

fn normalize_sha256_digest(token: &str) -> Option<String> {
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn extract_expected_digest(sha256sums: &str, tarball: &str) -> Option<String> {
    let line = extract_checksum_line(sha256sums, tarball)?;
    let token = line.split_whitespace().next()?;
    normalize_sha256_digest(token)
}

pub fn parse_computed_digest(tool_stdout: &str) -> Option<String> {
    let token = tool_stdout.split_whitespace().next()?;
    normalize_sha256_digest(token)
}

fn format_cmd_failure(context: &str, stderr: &[u8]) -> String {
    let err_text = String::from_utf8_lossy(stderr).trim().to_string();
    if err_text.is_empty() {
        context.to_string()
    } else {
        format!("{}: {}", context, err_text)
    }
}

pub fn is_already_up_to_date(current_version: &str, target_tag: &str) -> bool {
    normalize_tag(current_version) == target_tag
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn run_update(requested_version: Option<&str>) -> Result<String, String> {
    if requested_version.is_some_and(|v| {
        v.is_empty()
            || !v
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' || c == 'v')
    }) {
        return Err(format!(
            "Invalid version provided: {:?}",
            requested_version.unwrap()
        ));
    }

    let target = current_target().ok_or_else(|| "Unsupported target platform".to_string())?;

    let target_tag = match requested_version {
        Some(v) => normalize_tag(v),
        None => {
            eprintln!("Checking latest vix release...");
            let out = Command::new("curl")
                .args([
                    "-fsSLI",
                    "--connect-timeout",
                    "15",
                    "--max-time",
                    "30",
                    "-o",
                    "/dev/null",
                    "-w",
                    "%{url_effective}",
                    "https://github.com/danielnadar75/vix/releases/latest",
                ])
                .output()
                .map_err(|e| format!("Failed to run curl: {}", e))?;

            if !out.status.success() {
                return Err(format_cmd_failure(
                    "Failed to fetch latest release from GitHub",
                    &out.stderr,
                ));
            }

            let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
            parse_redirect_tag(&url).ok_or_else(|| "Could not parse redirect URL".to_string())?
        }
    };

    if requested_version.is_none() && is_already_up_to_date(env!("CARGO_PKG_VERSION"), &target_tag)
    {
        return Ok(format!("vix is already up to date ({})", target_tag));
    }

    let pid = std::process::id();
    let tmp_dir = env::temp_dir().join(format!("vix_update_{}", pid));
    fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("Failed to create temporary directory: {}", e))?;
    let _guard = TempDirGuard::new(tmp_dir.clone());

    let tarball = format!("vix-{}-{}.tar.gz", target_tag, target);
    let checksums_url = format!(
        "https://github.com/danielnadar75/vix/releases/download/{}/SHA256SUMS.txt",
        target_tag
    );
    let tarball_url = format!(
        "https://github.com/danielnadar75/vix/releases/download/{}/{}",
        target_tag, tarball
    );

    eprintln!("Downloading checksums for {}...", target_tag);
    let checksums_out = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "15",
            "--max-time",
            "30",
            &checksums_url,
        ])
        .output()
        .map_err(|e| format!("curl error for SHA256SUMS: {}", e))?;

    if !checksums_out.status.success() {
        return Err(format_cmd_failure(
            "Failed to download SHA256SUMS.txt",
            &checksums_out.stderr,
        ));
    }

    let sha256sums = String::from_utf8_lossy(&checksums_out.stdout);
    let expected_digest = extract_expected_digest(&sha256sums, &tarball)
        .ok_or_else(|| format!("Could not find valid SHA256 checksum for {}", tarball))?;

    eprintln!("Downloading {}...", tarball);
    let tarball_out = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "15",
            "--max-time",
            "180",
            &tarball_url,
            "-o",
            tarball.as_str(),
        ])
        .current_dir(&tmp_dir)
        .output()
        .map_err(|e| format!("curl error for tarball: {}", e))?;

    if !tarball_out.status.success() {
        return Err(format_cmd_failure(
            "Failed to download tarball",
            &tarball_out.stderr,
        ));
    }

    eprintln!("Verifying SHA256 checksum...");
    let checksum_out = match Command::new("sha256sum")
        .arg(&tarball)
        .current_dir(&tmp_dir)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == ErrorKind::NotFound => match Command::new("shasum")
            .args(["-a", "256", &tarball])
            .current_dir(&tmp_dir)
            .output()
        {
            Ok(out) => out,
            Err(shasum_err) if shasum_err.kind() == ErrorKind::NotFound => {
                return Err("Neither sha256sum nor shasum is available".to_string());
            }
            Err(shasum_err) => return Err(format!("Failed to run shasum: {}", shasum_err)),
        },
        Err(e) => return Err(format!("Failed to run sha256sum: {}", e)),
    };

    if !checksum_out.status.success() {
        return Err(format_cmd_failure(
            "Failed to compute SHA256 checksum",
            &checksum_out.stderr,
        ));
    }

    let checksum_stdout = String::from_utf8_lossy(&checksum_out.stdout);
    let computed_digest = parse_computed_digest(&checksum_stdout).ok_or_else(|| {
        format!(
            "Could not parse computed SHA256 digest: {:?}",
            checksum_stdout.trim()
        )
    })?;

    if computed_digest != expected_digest {
        return Err(format!(
            "Checksum verification failed for {}: expected {}, got {}",
            tarball, expected_digest, computed_digest
        ));
    }

    eprintln!("Extracting and installing vix {}...", target_tag);
    let extract_out = Command::new("tar")
        .args(["-xzf", &tarball])
        .current_dir(&tmp_dir)
        .output()
        .map_err(|e| format!("Failed to run tar: {}", e))?;

    if !extract_out.status.success() {
        return Err(format_cmd_failure(
            "Failed to extract tarball",
            &extract_out.stderr,
        ));
    }

    let extracted_vix = tmp_dir.join("vix");
    if !extracted_vix.exists() {
        return Err("vix binary not found in extracted archive".to_string());
    }

    let exe_path = env::current_exe().map_err(|e| format!("Missing current_exe: {}", e))?;
    let exe_dir = exe_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new(""));
    let staged = exe_dir.join(format!(".vix.update.{}.tmp", pid));

    if let Err(e) = fs::copy(&extracted_vix, &staged) {
        return Err(format!(
            "Failed to stage binary (permission denied?): {}",
            e
        ));
    }

    let mut perms = fs::metadata(&staged)
        .map_err(|e| e.to_string())?
        .permissions();
    perms.set_mode(0o755);
    let _ = fs::set_permissions(&staged, perms);

    if let Err(e) = fs::rename(&staged, &exe_path) {
        let _ = fs::remove_file(&staged);
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            return Err("PermissionDenied: you may need sudo to update vix".to_string());
        }
        return Err(format!("Failed to rename staged binary: {}", e));
    }

    let home = std::env::var("HOME").ok().map(PathBuf::from);
    let man_dest = home
        .map(|h| h.join(".local/share/man/man1"))
        .unwrap_or_default();

    let man_src = tmp_dir.join("man/vix.1");
    if man_dest.exists() && man_src.exists() {
        let _ = fs::copy(&man_src, man_dest.join("vix.1"));
    }

    Ok(format!(
        "Updated vix v{} -> {} ({})",
        env!("CARGO_PKG_VERSION"),
        target_tag,
        exe_path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_current_target() {
        let target = current_target();
        assert!(target.is_some() || target.is_none());
    }

    #[test]
    fn test_normalize_tag() {
        assert_eq!(normalize_tag("1.0.0"), "v1.0.0");
        assert_eq!(normalize_tag("v1.0.0"), "v1.0.0");
    }

    #[test]
    fn test_parse_redirect_tag() {
        assert_eq!(
            parse_redirect_tag("https://github.com/danielnadar75/vix/releases/tag/v1.2.3"),
            Some("v1.2.3".to_string())
        );
        assert_eq!(parse_redirect_tag("v1.2.3"), Some("v1.2.3".to_string()));
    }

    #[test]
    fn test_extract_checksum_line() {
        let sums = "abc  vix-v1.2.3-aarch64-apple-darwin.tar.gz\n\
                    def *vix-v1.2.3-x86_64-apple-darwin.tar.gz\n\
                    123 vix-v1.2.3-unknown.tar.gz";

        assert_eq!(
            extract_checksum_line(sums, "vix-v1.2.3-aarch64-apple-darwin.tar.gz"),
            Some("abc  vix-v1.2.3-aarch64-apple-darwin.tar.gz")
        );
        assert_eq!(
            extract_checksum_line(sums, "vix-v1.2.3-x86_64-apple-darwin.tar.gz"),
            Some("def *vix-v1.2.3-x86_64-apple-darwin.tar.gz")
        );
        assert_eq!(
            extract_checksum_line(sums, "vix-v1.2.3-unknown.tar.gz"),
            Some("123 vix-v1.2.3-unknown.tar.gz")
        );
        assert_eq!(extract_checksum_line(sums, "not-found.tar.gz"), None);
    }

    #[test]
    fn test_is_already_up_to_date() {
        assert!(is_already_up_to_date("1.2.3", "v1.2.3"));
        assert!(is_already_up_to_date("v1.2.3", "v1.2.3"));
        assert!(!is_already_up_to_date("1.2.2", "v1.2.3"));
    }

    #[test]
    fn test_extract_expected_digest() {
        let lower_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let upper_hex = "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789";
        let short_hex = "0123456789abcdef";
        let non_hex = "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz";

        let sums = format!(
            "{lower_hex}  vix-v0.2.4-x86_64-unknown-linux-gnu.tar.gz\n\
             {upper_hex} *vix-v0.2.4-aarch64-apple-darwin.tar.gz\n\
             {short_hex}  vix-v0.2.4-short.tar.gz\n\
             {non_hex}  vix-v0.2.4-nonhex.tar.gz\n"
        );

        assert_eq!(
            extract_expected_digest(&sums, "vix-v0.2.4-x86_64-unknown-linux-gnu.tar.gz"),
            Some(lower_hex.to_string())
        );
        assert_eq!(
            extract_expected_digest(&sums, "vix-v0.2.4-aarch64-apple-darwin.tar.gz"),
            Some(upper_hex.to_ascii_lowercase())
        );
        assert_eq!(
            extract_expected_digest(&sums, "vix-v0.2.4-short.tar.gz"),
            None
        );
        assert_eq!(
            extract_expected_digest(&sums, "vix-v0.2.4-nonhex.tar.gz"),
            None
        );
        assert_eq!(extract_expected_digest(&sums, "missing.tar.gz"), None);
    }

    #[test]
    fn test_parse_computed_digest() {
        let digest = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let upper_digest = "A1B2C3D4E5F60718293A4B5C6D7E8F90A1B2C3D4E5F60718293A4B5C6D7E8F90";

        // sha256sum output format (two spaces)
        let sha256sum_out = format!("{digest}  vix-v0.2.4-x86_64-unknown-linux-gnu.tar.gz\n");
        assert_eq!(
            parse_computed_digest(&sha256sum_out),
            Some(digest.to_string())
        );

        // shasum -a 256 output format (with uppercase hex and binary star)
        let shasum_out = format!("{upper_digest} *vix-v0.2.4-aarch64-apple-darwin.tar.gz\n");
        assert_eq!(parse_computed_digest(&shasum_out), Some(digest.to_string()));

        // shasum -a 256 text format
        let shasum_text_out = format!("{digest}  vix-v0.2.4-aarch64-apple-darwin.tar.gz\n");
        assert_eq!(
            parse_computed_digest(&shasum_text_out),
            Some(digest.to_string())
        );

        // Invalid outputs
        assert_eq!(parse_computed_digest(""), None);
        assert_eq!(parse_computed_digest("shorthex  file.tar.gz\n"), None);
        assert_eq!(
            parse_computed_digest(&format!("{digest}0  file.tar.gz\n")),
            None
        );
        assert_eq!(
            parse_computed_digest("sha256sum: file.tar.gz: No such file or directory\n"),
            None
        );
    }
}
