use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorktreeBaseMode {
    Head,
    OriginMain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeRepoInfo {
    pub main_checkout: PathBuf,
    pub git_common_dir: PathBuf,
    pub head_branch: Option<String>,
    pub has_origin_main: bool,
}

fn git_stdout(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let out = ProcessCommand::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .map_err(|e| format!("Failed to invoke git: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr.trim();
        if detail.is_empty() {
            return Err(format!("git {:?} exited with {}", args, out.status));
        }
        return Err(detail.to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn canonicalize_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn validate_ref_arg(label: &str, value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} cannot be empty"));
    }
    if trimmed.starts_with('-') {
        return Err(format!("{label} cannot start with '-': '{trimmed}'"));
    }
    if trimmed == "." || trimmed == ".." {
        return Err(format!("Invalid {label}: '{trimmed}'"));
    }
    Ok(trimmed.to_string())
}

fn validate_path_not_flag(path: &Path) -> Result<(), String> {
    let s = path.to_string_lossy();
    if s.starts_with('-') {
        return Err(format!("Worktree path cannot start with '-': '{s}'"));
    }
    Ok(())
}

fn parse_first_worktree_from_porcelain(porcelain: &str) -> Option<PathBuf> {
    porcelain
        .lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .map(|raw| canonicalize_or_self(Path::new(raw.trim_end_matches(['\r', '\n']))))
}

/// Inspects the git repository containing `cwd` to locate the main checkout,
/// shared git common directory, current HEAD branch (if attached), and whether
/// `refs/remotes/origin/main` exists.
pub fn inspect_worktree_repo(cwd: &Path) -> Result<WorktreeRepoInfo, String> {
    let porcelain = git_stdout(cwd, &["worktree", "list", "--porcelain"])?;
    let common_raw = git_stdout(
        cwd,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let git_common_dir = canonicalize_or_self(Path::new(common_raw.trim_end_matches(['\r', '\n'])));

    let main_checkout = match parse_first_worktree_from_porcelain(&porcelain) {
        Some(path) if path != git_common_dir => path,
        _ => {
            let git_dir_raw =
                git_stdout(cwd, &["rev-parse", "--path-format=absolute", "--git-dir"])?;
            let git_dir =
                canonicalize_or_self(Path::new(git_dir_raw.trim_end_matches(['\r', '\n'])));
            if git_dir != git_common_dir {
                return Err(
                    "Unable to determine main git worktree path from linked worktree".to_string(),
                );
            }
            let toplevel_raw = git_stdout(cwd, &["rev-parse", "--show-toplevel"])?;
            let toplevel =
                canonicalize_or_self(Path::new(toplevel_raw.trim_end_matches(['\r', '\n'])));
            if toplevel.as_os_str().is_empty() {
                return Err("Unable to determine main git worktree path".to_string());
            }
            toplevel
        }
    };

    let head_branch = ProcessCommand::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["symbolic-ref", "--quiet", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    let has_origin_main = ProcessCommand::new("git")
        .arg("-C")
        .arg(cwd)
        .args([
            "show-ref",
            "--verify",
            "--quiet",
            "refs/remotes/origin/main",
        ])
        .status()
        .is_ok_and(|s| s.success());

    Ok(WorktreeRepoInfo {
        main_checkout,
        git_common_dir,
        head_branch,
        has_origin_main,
    })
}

/// Converts a branch name into a safe directory slug under `<main_checkout>/.worktrees/`.
///
/// Replaces slashes and unsafe characters with `-`, collapses repeated dashes,
/// strips leading/trailing dashes, and rejects empty names, `.`/`..`, and leading
/// `-` flags.
pub fn sanitize_worktree_slug(branch: &str) -> Result<String, String> {
    let trimmed = branch.trim();
    if trimmed.is_empty() {
        return Err("Branch name cannot be empty".to_string());
    }
    if trimmed == "." || trimmed == ".." {
        return Err(format!("Invalid branch name: '{trimmed}'"));
    }
    if trimmed.starts_with('-') {
        return Err(format!("Branch name cannot start with '-': '{trimmed}'"));
    }

    let mut slug = String::with_capacity(trimmed.len());
    let mut prev_dash = false;
    for ch in trimmed.chars() {
        let keep = ch.is_alphanumeric() || ch == '_' || ch == '.';
        if keep {
            slug.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }

    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() || slug == "." || slug == ".." {
        return Err(format!("Invalid worktree slug derived from '{branch}'"));
    }
    Ok(slug)
}

/// Ensures `.worktrees/` is ignored by git in `main_checkout` via
/// `<git_common_dir>/info/exclude` without touching tracked `.gitignore`.
pub fn ensure_worktrees_excluded(
    git_common_dir: &Path,
    main_checkout: &Path,
) -> Result<(), String> {
    let is_worktrees_ignored = || {
        ProcessCommand::new("git")
            .arg("-C")
            .arg(main_checkout)
            .args(["check-ignore", "-q", ".worktrees/"])
            .status()
            .is_ok_and(|s| s.success())
    };
    if is_worktrees_ignored() {
        return Ok(());
    }

    let info_dir = git_common_dir.join("info");
    fs::create_dir_all(&info_dir)
        .map_err(|e| format!("Failed to create '{}': {e}", info_dir.display()))?;
    let exclude_path = info_dir.join("exclude");
    let mut updated = match fs::read(&exclude_path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            return Err(format!("Failed to read '{}': {e}", exclude_path.display()));
        }
    };

    if !updated.is_empty() && !updated.ends_with(b"\n") {
        updated.push(b'\n');
    }
    updated.extend_from_slice(b".worktrees/\n");
    fs::write(&exclude_path, updated)
        .map_err(|e| format!("Failed to write '{}': {e}", exclude_path.display()))?;
    if !is_worktrees_ignored() {
        return Err(
            "Unable to ignore '.worktrees/' (check for a negation rule in .gitignore)".to_string(),
        );
    }
    Ok(())
}

/// Creates a git worktree as a sibling under `<main_checkout>/.worktrees/<slug>`.
///
/// If `branch` already exists as a local branch (`refs/heads/<branch>`), omits
/// `-b` and checks out that branch. Otherwise creates a new branch starting at
/// `base_ref` (or `HEAD` when `None`), resolved in `cwd`.
pub fn create_git_worktree(
    cwd: &Path,
    branch: &str,
    base_ref: Option<&str>,
) -> Result<PathBuf, String> {
    let info = inspect_worktree_repo(cwd)?;
    create_git_worktree_with_info(cwd, &info, branch, base_ref)
}

/// Creates a git worktree using a previously inspected [`WorktreeRepoInfo`].
///
/// `cwd` is used to resolve `base_ref` (or `HEAD` when `None`) so creating a
/// new branch from a linked worktree bases it on that worktree's `HEAD`.
pub fn create_git_worktree_with_info(
    cwd: &Path,
    info: &WorktreeRepoInfo,
    branch: &str,
    base_ref: Option<&str>,
) -> Result<PathBuf, String> {
    let branch = validate_ref_arg("Branch name", branch)?;
    let base_ref = match base_ref {
        Some(raw) => Some(validate_ref_arg("Base ref", raw)?),
        None => None,
    };

    let slug = sanitize_worktree_slug(&branch)?;
    let worktrees_dir = info.main_checkout.join(".worktrees");
    fs::create_dir_all(&worktrees_dir)
        .map_err(|e| format!("Failed to create '{}': {e}", worktrees_dir.display()))?;
    ensure_worktrees_excluded(&info.git_common_dir, &info.main_checkout)?;

    let wt_path = worktrees_dir.join(&slug);
    validate_path_not_flag(&wt_path)?;
    if wt_path.exists() {
        return Err(format!(
            "Worktree path already exists: '{}'",
            wt_path.display()
        ));
    }

    let branch_ref = format!("refs/heads/{branch}");
    let branch_exists = ProcessCommand::new("git")
        .arg("-C")
        .arg(&info.main_checkout)
        .args(["show-ref", "--verify", "--quiet", &branch_ref])
        .status()
        .is_ok_and(|s| s.success());

    let resolved_base = if branch_exists {
        None
    } else {
        let target = base_ref.as_deref().unwrap_or("HEAD");
        let rev_expr = format!("{target}^{{commit}}");
        let sha = git_stdout(cwd, &["rev-parse", "--verify", &rev_expr])?;
        Some(sha.trim_end_matches(['\r', '\n']).to_string())
    };

    let mut cmd = ProcessCommand::new("git");
    cmd.arg("-C")
        .arg(&info.main_checkout)
        .args(["worktree", "add"]);
    if !branch_exists {
        cmd.arg("-b").arg(&branch);
    }
    cmd.arg("--").arg(&wt_path);
    if branch_exists {
        cmd.arg(&branch);
    } else if let Some(sha) = resolved_base.as_deref() {
        cmd.arg(sha);
    }

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to invoke git worktree add: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("git worktree add failed with {}", out.status)
        } else {
            detail.to_string()
        });
    }

    Ok(canonicalize_or_self(&wt_path))
}

/// Removes a linked git worktree from `main_checkout`.
/// Refuses to remove a dirty worktree unless `force == true`.
pub fn remove_git_worktree(
    main_checkout: &Path,
    wt_path: &Path,
    force: bool,
) -> Result<(), String> {
    validate_path_not_flag(wt_path)?;
    let mut cmd = ProcessCommand::new("git");
    cmd.arg("-C")
        .arg(main_checkout)
        .args(["worktree", "remove"]);
    if force {
        cmd.arg("--force");
    }
    cmd.arg("--").arg(wt_path);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to invoke git worktree remove: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("git worktree remove failed with {}", out.status)
        } else {
            detail.to_string()
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::app::{AppState, SidebarKind};
    use crate::buffer::Buffer;
    use crate::command::{Command, ExCommand, parse_ex_command};
    use crate::config::Config;
    use crate::key::Mode;
    use crate::workspace_hub::{WorkspaceHub, WorkspaceKind};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "vix-wt-test-{label}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn run_git(dir: &Path, args: &[&str]) -> std::process::Output {
        let out = ProcessCommand::new("git")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("failed to execute git");
        assert!(
            out.status.success(),
            "git {:?} failed in {}:\nstdout: {}\nstderr: {}",
            args,
            dir.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn init_repo_with_commit(dir: &Path) {
        run_git(dir, &["init", "-b", "main"]);
        fs::write(dir.join("README.md"), "hello\n").unwrap();
        run_git(dir, &["add", "README.md"]);
        run_git(
            dir,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "init",
            ],
        );
    }

    #[test]
    fn sanitize_worktree_slug_handles_slashes_unicode_and_rejects_dot_or_dash_flags() {
        assert_eq!(
            sanitize_worktree_slug("feat/m10a-ui").unwrap(),
            "feat-m10a-ui"
        );
        assert_eq!(
            sanitize_worktree_slug("fix/café/bar").unwrap(),
            "fix-café-bar"
        );
        assert_eq!(sanitize_worktree_slug("a//b\\c").unwrap(), "a-b-c");
        assert!(sanitize_worktree_slug("").is_err());
        assert!(sanitize_worktree_slug("   ").is_err());
        assert!(sanitize_worktree_slug(".").is_err());
        assert!(sanitize_worktree_slug("..").is_err());
        assert!(sanitize_worktree_slug("-b").is_err());
        assert!(sanitize_worktree_slug("--exec=sh").is_err());
    }

    #[test]
    fn create_worktree_from_main_and_from_linked_worktree_places_sibling_in_main_dot_worktrees_and_writes_info_exclude()
     {
        let tmp = TempDir::new("sibling");
        let repo = tmp.path.join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo_with_commit(&repo);

        let wt1 = create_git_worktree(&repo, "feat/one", None).expect("create wt1");
        let canon_repo = fs::canonicalize(&repo).unwrap();
        assert_eq!(wt1, canon_repo.join(".worktrees").join("feat-one"));
        assert!(wt1.is_dir());

        // main checkout stays completely clean and .gitignore is not created
        let status = run_git(&repo, &["status", "--porcelain"]);
        assert!(
            status.stdout.is_empty(),
            "expected clean status, got: {}",
            String::from_utf8_lossy(&status.stdout)
        );
        assert!(!repo.join(".gitignore").exists());

        let exclude = fs::read_to_string(repo.join(".git/info/exclude")).unwrap();
        assert!(
            exclude.lines().any(|l| l.trim() == ".worktrees/"),
            "expected .worktrees/ in info/exclude, got:\n{exclude}"
        );

        // Creating a second worktree while cwd is inside wt1 must still place it under main/.worktrees
        let wt2 = create_git_worktree(&wt1, "feat/two", None).expect("create wt2 from wt1");
        assert_eq!(wt2, canon_repo.join(".worktrees").join("feat-two"));
        assert!(wt2.is_dir());
        assert!(!wt1.join(".worktrees").exists());
    }

    #[test]
    fn inspect_and_create_worktree_supports_separate_git_dir_repo() {
        let tmp = TempDir::new("separate-git");
        let repo = tmp.path.join("repo");
        let git_dir = tmp.path.join("repo-git-dir");
        fs::create_dir_all(&repo).unwrap();

        let out = ProcessCommand::new("git")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "init",
                "-b",
                "main",
                "--separate-git-dir",
                git_dir.to_str().unwrap(),
                repo.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git init --separate-git-dir failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        fs::write(repo.join("README.md"), "separate\n").unwrap();
        run_git(&repo, &["add", "README.md"]);
        run_git(
            &repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "init",
            ],
        );

        let info = inspect_worktree_repo(&repo).expect("inspect separate git dir repo");
        assert_eq!(info.main_checkout, fs::canonicalize(&repo).unwrap());
        assert_eq!(info.git_common_dir, fs::canonicalize(&git_dir).unwrap());
        assert_eq!(info.head_branch.as_deref(), Some("main"));
        assert!(!info.has_origin_main);

        let wt = create_git_worktree(&repo, "feat/sep", None).expect("create wt in separate git");
        assert_eq!(
            wt,
            fs::canonicalize(&repo)
                .unwrap()
                .join(".worktrees")
                .join("feat-sep")
        );
        let status = run_git(&repo, &["status", "--porcelain"]);
        assert!(status.stdout.is_empty());
    }

    #[test]
    fn create_worktree_existing_branch_omits_b_and_remove_refuses_dirty_unless_forced() {
        let tmp = TempDir::new("existing-remove");
        let repo = tmp.path.join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo_with_commit(&repo);

        // Pre-create an existing branch
        run_git(&repo, &["branch", "existing/topic"]);

        let wt = create_git_worktree(&repo, "existing/topic", None)
            .expect("create worktree for existing branch");
        assert!(wt.is_dir());

        // Dirty the worktree
        fs::write(wt.join("dirty.txt"), "uncommitted\n").unwrap();
        assert!(
            remove_git_worktree(&repo, &wt, false).is_err(),
            "expected non-force remove of dirty worktree to fail"
        );
        assert!(wt.is_dir());

        remove_git_worktree(&repo, &wt, true).expect("force remove dirty worktree");
        assert!(!wt.exists());
    }

    #[test]
    fn workspace_hub_ws_wt_ex_command_creates_registers_and_switches_to_worktree() {
        assert_eq!(
            parse_ex_command("ws wt feat/hub-test"),
            Ok(ExCommand::WorkspaceWorktree {
                branch: "feat/hub-test".to_string(),
                base: None,
            })
        );
        assert_eq!(
            parse_ex_command("workspace wt feat/hub-test main"),
            Ok(ExCommand::WorkspaceWorktree {
                branch: "feat/hub-test".to_string(),
                base: Some("main".to_string()),
            })
        );

        let tmp = TempDir::new("hub-ws-wt");
        let repo = tmp.path.join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo_with_commit(&repo);
        let canon_repo = fs::canonicalize(&repo).unwrap();

        let state = AppState::new_in(
            canon_repo.clone(),
            vec![Buffer::empty()],
            &Config::default(),
        );
        let mut hub = WorkspaceHub::from_single(state);

        let wt_id = hub
            .create_worktree_and_switch(&canon_repo, "feat/hub-wt", None, true)
            .expect("create_worktree_and_switch");

        assert_eq!(hub.active_id(), &wt_id);
        let expected_wt = canon_repo.join(".worktrees").join("feat-hub-wt");
        assert_eq!(hub.active().root_dir, expected_wt);
        assert_eq!(hub.active().sidebar, SidebarKind::Agents);
        assert_eq!(hub.active().mode, Mode::AgentsSidebar);
        assert!(hub.active().agents_panel.prompt.is_some());

        let rec = hub
            .records()
            .iter()
            .find(|r| r.id == wt_id)
            .expect("worktree record registered");
        assert_eq!(
            rec.kind,
            WorkspaceKind::Worktree {
                parent_repo: canon_repo.clone(),
            }
        );

        // Ensure dispatch via Command::CreateWorktree also works
        hub.dispatch(Command::CreateWorktree {
            branch: "feat/hub-cmd".to_string(),
            base: Some("main".to_string()),
            spawn_agent: false,
        });
        assert_eq!(
            hub.active().root_dir,
            canon_repo.join(".worktrees").join("feat-hub-cmd")
        );
    }

    #[test]
    fn create_worktree_from_linked_worktree_bases_on_invoking_head() {
        let tmp = TempDir::new("stacked-wt");
        let repo = tmp.path.join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo_with_commit(&repo);
        let canon_repo = fs::canonicalize(&repo).unwrap();

        let main_head = String::from_utf8_lossy(&run_git(&repo, &["rev-parse", "HEAD"]).stdout)
            .trim()
            .to_string();

        let wt_a = create_git_worktree(&repo, "feat/a", None).expect("create wt_a");
        fs::write(wt_a.join("a.txt"), "commit inside wt_a\n").unwrap();
        run_git(&wt_a, &["add", "a.txt"]);
        run_git(
            &wt_a,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "wt_a commit",
            ],
        );
        let wt_a_head = String::from_utf8_lossy(&run_git(&wt_a, &["rev-parse", "HEAD"]).stdout)
            .trim()
            .to_string();
        assert_ne!(wt_a_head, main_head);

        let wt_stacked = create_git_worktree(&wt_a, "feat/stacked", None).expect("create stacked");
        assert_eq!(
            wt_stacked,
            canon_repo.join(".worktrees").join("feat-stacked")
        );
        let stacked_head =
            String::from_utf8_lossy(&run_git(&wt_stacked, &["rev-parse", "HEAD"]).stdout)
                .trim()
                .to_string();
        assert_eq!(stacked_head, wt_a_head);
    }

    #[test]
    fn ensure_worktrees_excluded_overrides_negation_and_preserves_raw_bytes() {
        let tmp = TempDir::new("exclude-negation");
        let repo = tmp.path.join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo_with_commit(&repo);

        let info = inspect_worktree_repo(&repo).expect("inspect repo");
        let exclude_path = info.git_common_dir.join("info").join("exclude");
        fs::create_dir_all(exclude_path.parent().unwrap()).unwrap();
        let initial = b"# \xff non-utf8 comment\n.worktrees/\n!.worktrees/\n";
        fs::write(&exclude_path, initial).unwrap();

        ensure_worktrees_excluded(&info.git_common_dir, &info.main_checkout)
            .expect("ensure_worktrees_excluded should re-append");

        let updated = fs::read(&exclude_path).unwrap();
        assert!(updated.starts_with(initial));
        assert!(updated.ends_with(b".worktrees/\n"));

        let check = ProcessCommand::new("git")
            .arg("-C")
            .arg(&info.main_checkout)
            .args(["check-ignore", "-q", ".worktrees/"])
            .status()
            .unwrap();
        assert!(check.success());
    }

    #[test]
    fn parse_first_worktree_preserves_trailing_space() {
        let porcelain = "worktree /tmp/repo with space \nHEAD abcdef\n";
        let parsed = parse_first_worktree_from_porcelain(porcelain).unwrap();
        assert_eq!(parsed, PathBuf::from("/tmp/repo with space "));
    }
}
