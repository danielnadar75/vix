use std::process::Command;
use std::env;

fn get_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vix"))
}

#[test]
fn cli_help_and_version_exit_zero() {
    // `--help` exits 0 and stdout mentions "vix" and "<path>"
    let output = get_bin().arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("vix"));
    assert!(stdout.contains("<path>"));

    // `--version` exits 0 and stdout contains env!("CARGO_PKG_VERSION")
    let output = get_bin().arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn cli_missing_file_directory_and_invalid_utf8_exit_nonzero_with_stderr() {
    // Missing path -> non-zero exit, non-empty stderr
    let missing_path = env::temp_dir().join(format!("vix_missing_file_{}.txt", std::process::id()));
    let output = get_bin().arg(&missing_path).output().unwrap();
    assert!(!output.status.success());
    assert!(!output.stderr.is_empty());

    // Directory path -> non-zero exit, stderr mentions directory
    let dir = env::temp_dir();
    let output = get_bin().arg(&dir).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("directory") || stderr.contains("Is a directory"));

    // Invalid UTF-8 file -> non-zero exit, stderr mentions UTF-8
    let invalid_path = dir.join("invalid_utf8.txt");
    std::fs::write(&invalid_path, b"\xff\xff").unwrap();
    let output = get_bin().arg(&invalid_path).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("UTF-8"));

    // Extra unexpected positional args (`vix a b`) -> non-zero exit with usage on stderr
    let output = get_bin().arg("a").arg("b").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Usage:"));
}
