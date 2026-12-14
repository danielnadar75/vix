use std::fs;
use std::process::Command;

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
