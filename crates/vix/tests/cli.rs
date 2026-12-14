use std::env;
use std::fs;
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
    assert!(stdout.contains("review"));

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

#[test]
fn test_review_cli_e2e() {
    let temp_dir = std::env::temp_dir().join(format!("vix-e2e-test-{}", std::process::id()));
    fs::create_dir_all(&temp_dir).unwrap();

    Command::new("git")
        .arg("init")
        .current_dir(&temp_dir)
        .output()
        .unwrap();

    let vix = env!("CARGO_BIN_EXE_vix");

    // 1. Add
    let out = Command::new(vix)
        .args([
            "review",
            "add",
            "file.rs:42",
            "hello world",
            "--author",
            "test-agent",
        ])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 2. List --json
    let out = Command::new(vix)
        .args(["review", "list", "--json"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let json_str = String::from_utf8(out.stdout).unwrap();
    assert!(json_str.contains("hello world"));

    // 3. Resolve
    let out = Command::new(vix)
        .args(["review", "resolve", "1"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 4. List (empty)
    let out = Command::new(vix)
        .args(["review", "list"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("No open review comments."));

    // 5. List --all
    let out = Command::new(vix)
        .args(["review", "list", "--all"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("hello world"));

    // 6. Reopen
    let out = Command::new(vix)
        .args(["review", "reopen", "1"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 7. Delete
    let out = Command::new(vix)
        .args(["review", "delete", "1"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 8. Clear
    let out = Command::new(vix)
        .args(["review", "clear", "--resolved"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 9. Path
    let out = Command::new(vix)
        .args(["review", "path"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 10. Help
    let out = Command::new(vix)
        .args(["review", "--help"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert!(out.status.success());

    // 11. Invalid args
    let out = Command::new(vix)
        .args(["review", "invalid-subcmd"])
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));

    fs::remove_dir_all(&temp_dir).unwrap();
}
