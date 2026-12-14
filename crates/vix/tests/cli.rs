use std::env;
use std::process::Command;

fn get_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vix"))
}

#[test]
fn cli_help_and_version_exit_zero() {
    let output = get_bin().arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("USAGE:"));
    assert!(stdout.contains(":help"));
    assert!(stdout.contains(":set rnu"));
    assert!(stdout.contains("~/.vixrc"));
    assert!(stdout.contains("man vix"));
    assert!(stdout.contains("--log"));
    assert!(stdout.contains("VIX_LOG"));
    assert!(stdout.contains(":perf"));
    assert!(stdout.contains("--update"));
    assert!(stdout.contains("<leader>e"));

    let output = get_bin().arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn cli_missing_file_directory_and_invalid_utf8_exit_nonzero_with_stderr() {
    let dir = env::temp_dir();
    let output = get_bin().arg(&dir).arg("other.txt").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("directory") || stderr.contains("Is a directory"));

    let invalid_path = dir.join("invalid_utf8.txt");
    std::fs::write(&invalid_path, b"\xff\xff").unwrap();
    let output = get_bin().arg(&invalid_path).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("UTF-8") || stderr.contains("utf"));

    let output = get_bin().arg("-x").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Usage:"));
}

#[test]
fn cli_log_missing_value_exits_2() {
    let output = get_bin().arg("--log").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Usage:"));
}

#[test]
fn cli_update_empty_value_exits_2() {
    let output = get_bin().arg("--update=").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Usage:"));
}
