use crate::command::ViewportAlign;
use crate::prompt::{PromptState, SidebarFilterState};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const READ_ONLY_COMMIT_MSG: &str = "Read-only commit view (press Tab for Working Tree)";
pub const UNTRACKED_PREVIEW_MAX_BYTES: usize = 65_536;
pub const UNTRACKED_PREVIEW_MAX_LINES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitSection {
    Staged,
    Unstaged,
    Untracked,
    Committed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum GitViewMode {
    #[default]
    WorkingTree,
    Commits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommitEntry {
    pub sha: String,
    pub short_sha: String,
    pub subject: String,
    pub author: String,
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrackedPreview {
    pub is_binary: bool,
    pub lines: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitFileEntry {
    pub path: String,
    pub status_char: char,
    pub section: GitSection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitSidebarItem {
    Header {
        title: String,
        count: usize,
        section: GitSection,
    },
    File(GitFileEntry),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
    Meta,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitDiffLine {
    pub kind: DiffLineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHunk {
    pub header: String,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub lines: Vec<GitDiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitDiffFile {
    pub path: String,
    pub old_path: Option<String>,
    pub section: GitSection,
    pub raw_header_lines: Vec<String>,
    pub additions: usize,
    pub deletions: usize,
    pub hunks: Vec<GitHunk>,
    pub is_binary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffDisplayRowKind {
    FileHeader {
        file_idx: usize,
    },
    HunkHeader {
        file_idx: usize,
        hunk_idx: usize,
    },
    Line {
        file_idx: usize,
        hunk_idx: usize,
        line_idx: usize,
    },
    Comment {
        comment_id: u64,
    },
    Blank,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffDisplayRow {
    pub kind: DiffDisplayRowKind,
    pub path: String,
    pub section: GitSection,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitDiscardTarget {
    File {
        path: String,
        section: GitSection,
    },
    Hunk {
        path: String,
        hunk_header: String,
        patch: String,
    },
}

#[derive(Debug, Clone)]
pub enum GitPromptKind {
    Commit,
    Discard(GitDiscardTarget),
    AddComment {
        file: String,
        line: usize,
        side: crate::ReviewSide,
        line_text: String,
    },
    EditComment {
        comment_id: u64,
    },
    DeleteComment {
        comment_id: u64,
    },
}

#[derive(Debug, Clone)]
pub struct GitPrompt {
    pub kind: GitPromptKind,
    pub prompt: PromptState,
}

#[derive(Debug, Clone, Default)]
pub struct GitState {
    pub repo_root: Option<PathBuf>,
    pub branch: String,
    pub active: bool,

    pub sidebar_items: Vec<GitSidebarItem>,
    pub sidebar_selected: usize,
    pub sidebar_scroll: usize,
    pub sidebar_height: usize,

    pub diff_files: Vec<GitDiffFile>,
    pub diff_rows: Vec<DiffDisplayRow>,
    pub diff_cursor: usize,
    pub diff_scroll: usize,
    pub diff_scroll_x: usize,
    pub diff_height: usize,
    pub diff_width: usize,

    pub total_additions: usize,
    pub total_deletions: usize,
    pub prompt: Option<GitPrompt>,
    pub filter: SidebarFilterState,

    pub review_path: Option<PathBuf>,
    pub review: crate::ReviewStore,

    pub view_mode: GitViewMode,
    pub commits: Vec<GitCommitEntry>,
    pub commit_selected: usize,
    pub commit_scroll: usize,
    pub loaded_commit_sha: Option<String>,

    all_sidebar_items: Vec<GitSidebarItem>,
    all_commits: Vec<GitCommitEntry>,
}

impl GitState {
    pub fn set_viewport_sizes(
        &mut self,
        sidebar_height: usize,
        diff_width: usize,
        diff_height: usize,
    ) {
        self.sidebar_height = sidebar_height;
        self.diff_width = diff_width;
        self.diff_height = diff_height;
    }
}

pub fn read_untracked_preview(
    path: &Path,
    max_bytes: usize,
    max_lines: usize,
) -> Option<UntrackedPreview> {
    use std::io::Read;

    let file = std::fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(max_bytes.min(8192));
    let bytes_read = file
        .take(max_bytes.saturating_add(1) as u64)
        .read_to_end(&mut buf)
        .ok()?;

    let hit_byte_limit = bytes_read > max_bytes;
    if hit_byte_limit {
        buf.truncate(max_bytes);
    }

    if buf.contains(&0u8) {
        return Some(UntrackedPreview {
            is_binary: true,
            lines: Vec::new(),
            truncated: hit_byte_limit,
        });
    }

    let text = String::from_utf8_lossy(&buf);
    let mut lines = Vec::new();
    let mut hit_line_limit = false;
    for line in text.lines() {
        if lines.len() >= max_lines {
            hit_line_limit = true;
            break;
        }
        lines.push(line.to_string());
    }

    Some(UntrackedPreview {
        is_binary: false,
        lines,
        truncated: hit_byte_limit || hit_line_limit,
    })
}

pub fn parse_commit_log(out: &str) -> Vec<GitCommitEntry> {
    let mut commits = Vec::new();
    for line in out.lines() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\x1f');
        let Some(sha) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let short_sha = parts.next().map(str::trim).unwrap_or("");
        let subject = parts.next().map(str::trim).unwrap_or("");
        let author = parts.next().map(str::trim).unwrap_or("");
        let date = parts.next().map(str::trim).unwrap_or("");
        commits.push(GitCommitEntry {
            sha: sha.to_string(),
            short_sha: short_sha.to_string(),
            subject: subject.to_string(),
            author: author.to_string(),
            date: date.to_string(),
        });
    }
    commits
}

pub fn parse_porcelain_status(out: &str) -> Vec<GitFileEntry> {
    let mut entries = Vec::new();
    for line in out.lines() {
        if line.len() < 3 {
            continue;
        }
        let mut chars = line.chars();
        let x = chars.next().unwrap();
        let y = chars.next().unwrap();
        let path_str = &line[3..];

        let path = if let Some(idx) = path_str.find(" -> ") {
            path_str[idx + 4..].to_string()
        } else {
            path_str.to_string()
        };

        if x == '?' && y == '?' {
            entries.push(GitFileEntry {
                path: path.clone(),
                status_char: '?',
                section: GitSection::Untracked,
            });
        } else {
            if x != ' ' && x != '?' {
                entries.push(GitFileEntry {
                    path: path.clone(),
                    status_char: x,
                    section: GitSection::Staged,
                });
            }
            if y != ' ' && y != '?' {
                entries.push(GitFileEntry {
                    path: path.clone(),
                    status_char: y,
                    section: GitSection::Unstaged,
                });
            }
        }
    }
    entries
}

pub fn parse_unified_diff(out: &str, section: GitSection) -> Vec<GitDiffFile> {
    let mut files = Vec::new();
    let mut current_file: Option<GitDiffFile> = None;
    let mut current_hunk: Option<GitHunk> = None;

    let flush_hunk = |f: &mut GitDiffFile, h: &mut Option<GitHunk>| {
        if let Some(hunk) = h.take() {
            f.hunks.push(hunk);
        }
    };

    let flush_file =
        |files: &mut Vec<GitDiffFile>, f: &mut Option<GitDiffFile>, h: &mut Option<GitHunk>| {
            if let Some(mut file) = f.take() {
                flush_hunk(&mut file, h);
                files.push(file);
            }
        };

    let lines = out.lines().peekable();
    for line in lines {
        if line.starts_with("diff --git ") {
            flush_file(&mut files, &mut current_file, &mut current_hunk);
            let mut file = GitDiffFile {
                path: String::new(),
                old_path: None,
                section,
                raw_header_lines: Vec::new(),
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
                is_binary: false,
            };
            file.raw_header_lines.push(line.to_string());
            let parts: Vec<&str> = line.split(" b/").collect();
            if parts.len() >= 2 {
                file.path = parts.last().unwrap().to_string();
            }
            current_file = Some(file);
        } else if let Some(f) = &mut current_file {
            if current_hunk.is_none() && !line.starts_with("@@ ") {
                f.raw_header_lines.push(line.to_string());
                if line.starts_with("Binary files ") && line.ends_with(" differ") {
                    f.is_binary = true;
                }
                if let Some(stripped) = line.strip_prefix("rename from ") {
                    f.old_path = Some(stripped.to_string());
                }
                if let Some(stripped) = line.strip_prefix("rename to ") {
                    f.path = stripped.to_string();
                }
                if let Some(stripped) = line.strip_prefix("--- a/") {
                    f.old_path = Some(stripped.to_string());
                    if f.path.is_empty() {
                        f.path = stripped.to_string();
                    }
                }
                if let Some(stripped) = line.strip_prefix("+++ b/") {
                    f.path = stripped.to_string();
                }
            } else if let Some(stripped) = line.strip_prefix("@@ ") {
                if let Some(rel_end) = stripped.find(" @@") {
                    flush_hunk(f, &mut current_hunk);
                    let end_idx = rel_end + 3;
                    let header = line[..end_idx + 3].to_string();
                    let parts: Vec<&str> = stripped[..rel_end].split(' ').collect();
                    let parse_range = |s: &str| -> (usize, usize) {
                        let s = s.get(1..).unwrap_or("");
                        if let Some(comma) = s.find(',') {
                            (
                                s[..comma].parse().unwrap_or(1),
                                s[comma + 1..].parse().unwrap_or(1),
                            )
                        } else {
                            (s.parse().unwrap_or(1), 1)
                        }
                    };
                    let (old_start, old_count) =
                        parts.first().map(|s| parse_range(s)).unwrap_or((1, 1));
                    let (new_start, new_count) =
                        parts.get(1).map(|s| parse_range(s)).unwrap_or((1, 1));
                    current_hunk = Some(GitHunk {
                        header,
                        old_start,
                        old_count,
                        new_start,
                        new_count,
                        lines: Vec::new(),
                    });
                }
            } else if let Some(h) = &mut current_hunk {
                let kind = if line.starts_with('+') {
                    f.additions += 1;
                    DiffLineKind::Added
                } else if line.starts_with('-') {
                    f.deletions += 1;
                    DiffLineKind::Removed
                } else if line.starts_with('\\') {
                    DiffLineKind::Meta
                } else {
                    DiffLineKind::Context
                };

                let (old_line, new_line) = match kind {
                    DiffLineKind::Added => {
                        let nl = h.new_start
                            + h.lines
                                .iter()
                                .filter(|l| {
                                    l.kind == DiffLineKind::Added || l.kind == DiffLineKind::Context
                                })
                                .count();
                        (None, Some(nl))
                    }
                    DiffLineKind::Removed => {
                        let ol = h.old_start
                            + h.lines
                                .iter()
                                .filter(|l| {
                                    l.kind == DiffLineKind::Removed
                                        || l.kind == DiffLineKind::Context
                                })
                                .count();
                        (Some(ol), None)
                    }
                    DiffLineKind::Context => {
                        let nl = h.new_start
                            + h.lines
                                .iter()
                                .filter(|l| {
                                    l.kind == DiffLineKind::Added || l.kind == DiffLineKind::Context
                                })
                                .count();
                        let ol = h.old_start
                            + h.lines
                                .iter()
                                .filter(|l| {
                                    l.kind == DiffLineKind::Removed
                                        || l.kind == DiffLineKind::Context
                                })
                                .count();
                        (Some(ol), Some(nl))
                    }
                    DiffLineKind::Meta => (None, None),
                };

                h.lines.push(GitDiffLine {
                    kind,
                    old_line,
                    new_line,
                    text: line.to_string(),
                });
            }
        }
    }
    flush_file(&mut files, &mut current_file, &mut current_hunk);
    files
}

pub fn build_hunk_patch(file: &GitDiffFile, hunk: &GitHunk) -> String {
    let mut patch = String::new();
    for line in &file.raw_header_lines {
        patch.push_str(line);
        patch.push('\n');
    }
    patch.push_str(&hunk.header);
    patch.push('\n');
    for line in &hunk.lines {
        patch.push_str(&line.text);
        if !line.text.ends_with('\n') {
            patch.push('\n');
        }
    }
    patch
}

impl GitState {
    pub fn open_from(&mut self, dir: &Path) -> Result<(), String> {
        let out = Command::new("git")
            .current_dir(dir)
            .args([
                "rev-parse",
                "--show-toplevel",
                "--git-dir",
                "--abbrev-ref",
                "HEAD",
            ])
            .output()
            .map_err(|e| e.to_string())?;

        let (repo_root, git_dir_raw, branch) = if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let mut lines = stdout.lines().map(str::trim);
            let root = lines
                .next()
                .filter(|s| !s.is_empty())
                .ok_or("Not a git repository")?;
            let git_dir = lines
                .next()
                .filter(|s| !s.is_empty())
                .ok_or("Not a git repository")?;
            let branch = lines.next().filter(|s| !s.is_empty()).unwrap_or("HEAD");
            (
                PathBuf::from(root),
                PathBuf::from(git_dir),
                branch.to_string(),
            )
        } else {
            let fallback = Command::new("git")
                .current_dir(dir)
                .args(["rev-parse", "--show-toplevel", "--git-dir"])
                .output()
                .map_err(|e| e.to_string())?;
            if !fallback.status.success() {
                return Err("Not a git repository".to_string());
            }
            let stdout = String::from_utf8_lossy(&fallback.stdout);
            let mut lines = stdout.lines().map(str::trim);
            let root = lines
                .next()
                .filter(|s| !s.is_empty())
                .ok_or("Not a git repository")?;
            let git_dir = lines
                .next()
                .filter(|s| !s.is_empty())
                .ok_or("Not a git repository")?;

            let branch = Command::new("git")
                .current_dir(dir)
                .args(["symbolic-ref", "--short", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "HEAD".to_string());

            (PathBuf::from(root), PathBuf::from(git_dir), branch)
        };

        let resolved_git_dir = if git_dir_raw.is_absolute() {
            git_dir_raw
        } else {
            dir.join(git_dir_raw)
        };

        self.repo_root = Some(repo_root);
        self.review_path = Some(resolved_git_dir.join("vix-review.json"));
        self.branch = branch;
        self.view_mode = GitViewMode::WorkingTree;
        self.loaded_commit_sha = None;
        self.active = true;
        self.refresh()
    }

    pub fn refresh(&mut self) -> Result<(), String> {
        if self.view_mode == GitViewMode::Commits {
            return self.refresh_commits();
        }

        let root = self.repo_root.as_ref().ok_or("No repo root")?.clone();
        let existing_review_path = self.review_path.clone();

        let (status_res, cached_res, unstaged_res, loaded_review_path, loaded_review) =
            std::thread::scope(|s| {
                let root_ref = &root;
                let t_status = s.spawn(move || {
                    Command::new("git")
                        .current_dir(root_ref)
                        .args(["status", "--porcelain=v1", "-uall"])
                        .output()
                        .map_err(|e| e.to_string())
                });
                let t_cached = s.spawn(move || {
                    Command::new("git")
                        .current_dir(root_ref)
                        .args(["diff", "--cached", "--no-color", "--no-ext-diff"])
                        .output()
                        .map_err(|e| e.to_string())
                });
                let t_unstaged = s.spawn(move || {
                    Command::new("git")
                        .current_dir(root_ref)
                        .args(["diff", "--no-color", "--no-ext-diff"])
                        .output()
                        .map_err(|e| e.to_string())
                });

                let (resolved_review_path, review) = if let Some(path) = existing_review_path {
                    let store = crate::ReviewStore::load(&path).unwrap_or_default();
                    (Some(path), store)
                } else if let Ok(path) = crate::resolve_review_store_path(root_ref) {
                    let store = crate::ReviewStore::load(&path).unwrap_or_default();
                    (Some(path), store)
                } else {
                    (None, crate::ReviewStore::default())
                };

                let status_res = t_status
                    .join()
                    .map_err(|_| "Git status worker thread panicked".to_string())
                    .and_then(|r| r);
                let cached_res = t_cached
                    .join()
                    .map_err(|_| "Git cached diff worker thread panicked".to_string())
                    .and_then(|r| r);
                let unstaged_res = t_unstaged
                    .join()
                    .map_err(|_| "Git unstaged diff worker thread panicked".to_string())
                    .and_then(|r| r);

                (
                    status_res,
                    cached_res,
                    unstaged_res,
                    resolved_review_path,
                    review,
                )
            });

        if let Some(path) = loaded_review_path {
            self.review_path = Some(path);
        }
        self.review = loaded_review;

        let status = status_res?;
        let diff_cached = cached_res?;
        let diff_unstaged = unstaged_res?;

        let entries = parse_porcelain_status(&String::from_utf8_lossy(&status.stdout));

        let mut diff_files = parse_unified_diff(
            &String::from_utf8_lossy(&diff_cached.stdout),
            GitSection::Staged,
        );

        diff_files.extend(parse_unified_diff(
            &String::from_utf8_lossy(&diff_unstaged.stdout),
            GitSection::Unstaged,
        ));

        for entry in &entries {
            if entry.section == GitSection::Untracked {
                let path = root.join(&entry.path);
                let mut file = GitDiffFile {
                    path: entry.path.clone(),
                    old_path: None,
                    section: GitSection::Untracked,
                    raw_header_lines: vec![
                        format!("diff --git a/{} b/{}", entry.path, entry.path),
                        "new file mode 100644".to_string(),
                        "--- /dev/null".to_string(),
                        format!("+++ b/{}", entry.path),
                    ],
                    additions: 0,
                    deletions: 0,
                    hunks: Vec::new(),
                    is_binary: false,
                };

                match read_untracked_preview(
                    &path,
                    UNTRACKED_PREVIEW_MAX_BYTES,
                    UNTRACKED_PREVIEW_MAX_LINES,
                ) {
                    Some(preview) if preview.is_binary => {
                        file.is_binary = true;
                    }
                    Some(preview) => {
                        let mut lines = Vec::with_capacity(preview.lines.len());
                        for (i, line) in preview.lines.into_iter().enumerate() {
                            lines.push(GitDiffLine {
                                kind: DiffLineKind::Added,
                                old_line: None,
                                new_line: Some(i + 1),
                                text: format!("+{}", line),
                            });
                            file.additions += 1;
                        }
                        if !lines.is_empty() {
                            file.hunks.push(GitHunk {
                                header: format!("@@ -0,0 +1,{} @@", lines.len()),
                                old_start: 0,
                                old_count: 0,
                                new_start: 1,
                                new_count: lines.len(),
                                lines,
                            });
                        }
                    }
                    None => {
                        file.is_binary = true;
                    }
                }
                diff_files.push(file);
            }
        }

        self.diff_files = diff_files;
        self.total_additions = self.diff_files.iter().map(|f| f.additions).sum();
        self.total_deletions = self.diff_files.iter().map(|f| f.deletions).sum();

        self.build_sidebar(entries);
        self.build_diff_rows();

        Ok(())
    }

    pub fn selected_commit(&self) -> Option<&GitCommitEntry> {
        self.commits.get(self.commit_selected)
    }

    pub fn toggle_view_mode(&mut self) -> Result<(), String> {
        match self.view_mode {
            GitViewMode::WorkingTree => {
                self.view_mode = GitViewMode::Commits;
                self.diff_cursor = 0;
                self.diff_scroll = 0;
                self.diff_scroll_x = 0;
                self.refresh_commits()
            }
            GitViewMode::Commits => {
                self.view_mode = GitViewMode::WorkingTree;
                self.loaded_commit_sha = None;
                self.diff_cursor = 0;
                self.diff_scroll = 0;
                self.diff_scroll_x = 0;
                self.refresh()
            }
        }
    }

    pub fn refresh_commits(&mut self) -> Result<(), String> {
        let root = self.repo_root.as_ref().ok_or("No repo root")?.clone();
        let existing_review_path = self.review_path.clone();

        let (log_res, loaded_review_path, loaded_review) = std::thread::scope(|s| {
            let root_ref = &root;
            let t_log = s.spawn(move || {
                Command::new("git")
                    .current_dir(root_ref)
                    .args(["log", "-n", "40", "--format=%H%x1f%h%x1f%s%x1f%an%x1f%cr"])
                    .output()
                    .map_err(|e| e.to_string())
            });

            let (resolved_review_path, review) = if let Some(path) = existing_review_path {
                let store = crate::ReviewStore::load(&path).unwrap_or_default();
                (Some(path), store)
            } else if let Ok(path) = crate::resolve_review_store_path(root_ref) {
                let store = crate::ReviewStore::load(&path).unwrap_or_default();
                (Some(path), store)
            } else {
                (None, crate::ReviewStore::default())
            };

            let log_res = t_log
                .join()
                .map_err(|_| "Git log worker thread panicked".to_string())
                .and_then(|r| r);

            (log_res, resolved_review_path, review)
        });

        if let Some(path) = loaded_review_path {
            self.review_path = Some(path);
        }
        self.review = loaded_review;

        let log_out = log_res?;
        if !log_out.status.success() {
            self.all_commits.clear();
            self.commits.clear();
            self.commit_selected = 0;
            self.commit_scroll = 0;
            self.loaded_commit_sha = None;
            self.diff_files.clear();
            self.diff_rows.clear();
            self.total_additions = 0;
            self.total_deletions = 0;
            return Ok(());
        }

        self.all_commits = parse_commit_log(&String::from_utf8_lossy(&log_out.stdout));
        self.apply_filter();

        if let Some(sha) = self.selected_commit().map(|c| c.sha.clone()) {
            self.load_commit_diff(&sha)?;
        } else {
            self.loaded_commit_sha = None;
            self.diff_files.clear();
            self.diff_rows.clear();
            self.total_additions = 0;
            self.total_deletions = 0;
        }

        Ok(())
    }

    pub fn load_selected_commit_diff(&mut self) -> Result<(), String> {
        let Some(sha) = self.selected_commit().map(|c| c.sha.clone()) else {
            self.loaded_commit_sha = None;
            self.diff_files.clear();
            self.diff_rows.clear();
            self.total_additions = 0;
            self.total_deletions = 0;
            return Ok(());
        };
        self.load_commit_diff(&sha)
    }

    pub fn load_commit_diff(&mut self, sha: &str) -> Result<(), String> {
        let root = self.repo_root.as_ref().ok_or("No repo root")?.clone();
        let output = Command::new("git")
            .current_dir(&root)
            .args([
                "show",
                "--no-color",
                "--no-ext-diff",
                "--format=",
                "-m",
                "--first-parent",
                sha,
            ])
            .output()
            .map_err(|e| e.to_string())?;

        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }

        let diff_files = parse_unified_diff(
            &String::from_utf8_lossy(&output.stdout),
            GitSection::Committed,
        );
        self.diff_files = diff_files;
        self.total_additions = self.diff_files.iter().map(|f| f.additions).sum();
        self.total_deletions = self.diff_files.iter().map(|f| f.deletions).sum();
        self.loaded_commit_sha = Some(sha.to_string());
        self.diff_cursor = 0;
        self.diff_scroll = 0;
        self.diff_scroll_x = 0;
        self.build_diff_rows();
        Ok(())
    }

    fn build_sidebar(&mut self, entries: Vec<GitFileEntry>) {
        let mut items = Vec::new();
        let staged: Vec<_> = entries
            .iter()
            .filter(|e| e.section == GitSection::Staged)
            .cloned()
            .collect();
        let unstaged: Vec<_> = entries
            .iter()
            .filter(|e| e.section == GitSection::Unstaged)
            .cloned()
            .collect();
        let untracked: Vec<_> = entries
            .iter()
            .filter(|e| e.section == GitSection::Untracked)
            .cloned()
            .collect();

        if !staged.is_empty() {
            items.push(GitSidebarItem::Header {
                title: "Staged Changes".to_string(),
                count: staged.len(),
                section: GitSection::Staged,
            });
            for e in staged {
                items.push(GitSidebarItem::File(e));
            }
        }
        if !unstaged.is_empty() {
            items.push(GitSidebarItem::Header {
                title: "Unstaged Changes".to_string(),
                count: unstaged.len(),
                section: GitSection::Unstaged,
            });
            for e in unstaged {
                items.push(GitSidebarItem::File(e));
            }
        }
        if !untracked.is_empty() {
            items.push(GitSidebarItem::Header {
                title: "Untracked Files".to_string(),
                count: untracked.len(),
                section: GitSection::Untracked,
            });
            for e in untracked {
                items.push(GitSidebarItem::File(e));
            }
        }

        self.all_sidebar_items = items;
        self.apply_filter();
    }

    pub fn apply_filter(&mut self) {
        let old_selected_file = self
            .selected_sidebar_file()
            .map(|e| (e.section, e.path.clone()));
        let mut filtered_items = Vec::new();
        let mut staged = Vec::new();
        let mut unstaged = Vec::new();
        let mut untracked = Vec::new();

        for item in &self.all_sidebar_items {
            if let GitSidebarItem::File(file) = item
                && self.filter.matches(&file.path)
            {
                match file.section {
                    GitSection::Staged => staged.push(file.clone()),
                    GitSection::Unstaged => unstaged.push(file.clone()),
                    GitSection::Untracked => untracked.push(file.clone()),
                    GitSection::Committed => {}
                }
            }
        }

        if !staged.is_empty() {
            filtered_items.push(GitSidebarItem::Header {
                title: "Staged Changes".to_string(),
                count: staged.len(),
                section: GitSection::Staged,
            });
            for e in staged {
                filtered_items.push(GitSidebarItem::File(e));
            }
        }
        if !unstaged.is_empty() {
            filtered_items.push(GitSidebarItem::Header {
                title: "Unstaged Changes".to_string(),
                count: unstaged.len(),
                section: GitSection::Unstaged,
            });
            for e in unstaged {
                filtered_items.push(GitSidebarItem::File(e));
            }
        }
        if !untracked.is_empty() {
            filtered_items.push(GitSidebarItem::Header {
                title: "Untracked Files".to_string(),
                count: untracked.len(),
                section: GitSection::Untracked,
            });
            for e in untracked {
                filtered_items.push(GitSidebarItem::File(e));
            }
        }

        self.sidebar_items = filtered_items;
        self.sidebar_selected = 0;

        if let Some((section, path)) = old_selected_file {
            if let Some(idx) = self.sidebar_items.iter().position(|i| match i {
                GitSidebarItem::File(f) => f.section == section && f.path == path,
                _ => false,
            }) {
                self.sidebar_selected = idx;
            } else if let Some(idx) = self.sidebar_items.iter().position(|i| match i {
                GitSidebarItem::File(f) => f.path == path,
                _ => false,
            }) {
                self.sidebar_selected = idx;
            } else {
                self.sidebar_move(true, 0);
            }
        } else {
            self.sidebar_move(true, 0);
        }
        if self.sidebar_selected < self.sidebar_scroll {
            self.sidebar_scroll = self.sidebar_selected;
        } else if self.sidebar_height > 0
            && self.sidebar_selected >= self.sidebar_scroll + self.sidebar_height
        {
            self.sidebar_scroll = self.sidebar_selected + 1 - self.sidebar_height;
        }

        let prev_sha = self.selected_commit().map(|c| c.sha.clone());
        self.commits = self
            .all_commits
            .iter()
            .filter(|c| {
                self.filter.matches(&c.short_sha)
                    || self.filter.matches(&c.sha)
                    || self.filter.matches(&c.subject)
                    || self.filter.matches(&c.author)
            })
            .cloned()
            .collect();

        if self.commits.is_empty() {
            self.commit_selected = 0;
            self.commit_scroll = 0;
            if self.view_mode == GitViewMode::Commits {
                self.loaded_commit_sha = None;
                self.diff_files.clear();
                self.diff_rows.clear();
                self.diff_cursor = 0;
                self.diff_scroll = 0;
                self.total_additions = 0;
                self.total_deletions = 0;
            }
            return;
        }

        if let Some(sha) = prev_sha
            && let Some(idx) = self.commits.iter().position(|c| c.sha == sha)
        {
            self.commit_selected = idx;
        } else if self.commit_selected >= self.commits.len() {
            self.commit_selected = self.commits.len().saturating_sub(1);
        }
        if self.commit_selected < self.commit_scroll {
            self.commit_scroll = self.commit_selected;
        } else if self.sidebar_height > 0
            && self.commit_selected >= self.commit_scroll + self.sidebar_height
        {
            self.commit_scroll = self.commit_selected + 1 - self.sidebar_height;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_all_sidebar_items_for_test(&mut self, items: Vec<GitSidebarItem>) {
        self.all_sidebar_items = items;
        self.apply_filter();
    }

    #[cfg(test)]
    pub(crate) fn set_all_commits_for_test(&mut self, commits: Vec<GitCommitEntry>) {
        self.all_commits = commits;
        self.apply_filter();
    }

    fn build_diff_rows(&mut self) {
        let mut rows = Vec::new();
        for (f_idx, file) in self.diff_files.iter().enumerate() {
            let file_comments: Vec<_> = self
                .review
                .comments
                .iter()
                .filter(|c| c.file == file.path)
                .collect();
            let mut placed_comments = std::collections::HashSet::new();

            let file_header_idx = rows.len();
            rows.push(DiffDisplayRow {
                kind: DiffDisplayRowKind::FileHeader { file_idx: f_idx },
                path: file.path.clone(),
                section: file.section,
                old_line: None,
                new_line: None,
            });

            for (h_idx, hunk) in file.hunks.iter().enumerate() {
                rows.push(DiffDisplayRow {
                    kind: DiffDisplayRowKind::HunkHeader {
                        file_idx: f_idx,
                        hunk_idx: h_idx,
                    },
                    path: file.path.clone(),
                    section: file.section,
                    old_line: None,
                    new_line: None,
                });
                for (l_idx, line) in hunk.lines.iter().enumerate() {
                    rows.push(DiffDisplayRow {
                        kind: DiffDisplayRowKind::Line {
                            file_idx: f_idx,
                            hunk_idx: h_idx,
                            line_idx: l_idx,
                        },
                        path: file.path.clone(),
                        section: file.section,
                        old_line: line.old_line,
                        new_line: line.new_line,
                    });

                    // Add matching comments
                    for comment in &file_comments {
                        let matches = match comment.side {
                            crate::ReviewSide::New => {
                                (line.kind == DiffLineKind::Added
                                    || line.kind == DiffLineKind::Context)
                                    && line.new_line == Some(comment.line)
                            }
                            crate::ReviewSide::Old => {
                                line.kind == DiffLineKind::Removed
                                    && line.old_line == Some(comment.line)
                            }
                        };
                        if matches && placed_comments.insert(comment.id) {
                            rows.push(DiffDisplayRow {
                                kind: DiffDisplayRowKind::Comment {
                                    comment_id: comment.id,
                                },
                                path: file.path.clone(),
                                section: file.section,
                                old_line: None,
                                new_line: None,
                            });
                        }
                    }
                }
            }

            // Place remaining unplaced comments under FileHeader
            let mut insert_idx = file_header_idx + 1;
            for comment in &file_comments {
                if !placed_comments.contains(&comment.id) {
                    rows.insert(
                        insert_idx,
                        DiffDisplayRow {
                            kind: DiffDisplayRowKind::Comment {
                                comment_id: comment.id,
                            },
                            path: file.path.clone(),
                            section: file.section,
                            old_line: None,
                            new_line: None,
                        },
                    );
                    insert_idx += 1;
                }
            }

            rows.push(DiffDisplayRow {
                kind: DiffDisplayRowKind::Blank,
                path: file.path.clone(),
                section: file.section,
                old_line: None,
                new_line: None,
            });
        }
        self.diff_rows = rows;
        if self.diff_cursor >= self.diff_rows.len() {
            self.diff_cursor = self.diff_rows.len().saturating_sub(1);
        }
    }

    pub fn stage_file(&mut self, path: &str) -> Result<String, String> {
        if self.view_mode == GitViewMode::Commits {
            return Err(READ_ONLY_COMMIT_MSG.to_string());
        }
        let root = self.repo_root.as_ref().ok_or("No repo root")?;
        let output = Command::new("git")
            .current_dir(root)
            .args(["add", "--", path])
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        self.refresh()?;
        Ok(format!("Staged {}", path))
    }

    pub fn unstage_file(&mut self, path: &str) -> Result<String, String> {
        if self.view_mode == GitViewMode::Commits {
            return Err(READ_ONLY_COMMIT_MSG.to_string());
        }
        let root = self.repo_root.as_ref().ok_or("No repo root")?;
        let output = Command::new("git")
            .current_dir(root)
            .args(["restore", "--staged", "--", path])
            .output()
            .map_err(|e| e.to_string())?;

        if !output.status.success() {
            let rm_out = Command::new("git")
                .current_dir(root)
                .args(["rm", "--cached", "-q", "--", path])
                .output()
                .map_err(|e| e.to_string())?;
            if !rm_out.status.success() {
                return Err(String::from_utf8_lossy(&rm_out.stderr).into_owned());
            }
        }
        self.refresh()?;
        Ok(format!("Unstaged {}", path))
    }

    pub fn stage_all(&mut self) -> Result<String, String> {
        if self.view_mode == GitViewMode::Commits {
            return Err(READ_ONLY_COMMIT_MSG.to_string());
        }
        let root = self.repo_root.as_ref().ok_or("No repo root")?;
        let output = Command::new("git")
            .current_dir(root)
            .args(["add", "."])
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        self.refresh()?;
        Ok("Staged all changes".to_string())
    }

    pub fn unstage_all(&mut self) -> Result<String, String> {
        if self.view_mode == GitViewMode::Commits {
            return Err(READ_ONLY_COMMIT_MSG.to_string());
        }
        let root = self.repo_root.as_ref().ok_or("No repo root")?;
        let output = Command::new("git")
            .current_dir(root)
            .args(["reset"])
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            let rm_out = Command::new("git")
                .current_dir(root)
                .args(["rm", "--cached", "-r", "-q", "."])
                .output()
                .map_err(|e| e.to_string())?;
            if !rm_out.status.success() {
                return Err(String::from_utf8_lossy(&rm_out.stderr).into_owned());
            }
        }
        self.refresh()?;
        Ok("Unstaged all changes".to_string())
    }
    pub fn stage_current_hunk(&mut self) -> Result<String, String> {
        if self.view_mode == GitViewMode::Commits {
            return Err(READ_ONLY_COMMIT_MSG.to_string());
        }
        if self.diff_rows.is_empty() {
            return Err("No diff selected".to_string());
        }
        let row = &self.diff_rows[self.diff_cursor];

        let (f_idx, h_idx) = match row.kind {
            DiffDisplayRowKind::Line {
                file_idx, hunk_idx, ..
            } => (file_idx, Some(hunk_idx)),
            DiffDisplayRowKind::HunkHeader { file_idx, hunk_idx } => (file_idx, Some(hunk_idx)),
            DiffDisplayRowKind::FileHeader { file_idx } => (file_idx, None),
            _ => return Err("Cannot stage blank line".to_string()),
        };

        let file_path = self.diff_files[f_idx].path.clone();
        let section = self.diff_files[f_idx].section;
        if section == GitSection::Committed {
            return Err(READ_ONLY_COMMIT_MSG.to_string());
        }
        let patch = h_idx.map(|idx| {
            build_hunk_patch(&self.diff_files[f_idx], &self.diff_files[f_idx].hunks[idx])
        });

        if section == GitSection::Staged {
            return Err("Already staged".to_string());
        }

        if section == GitSection::Untracked {
            return self.stage_file(&file_path);
        }

        if let Some(p) = patch {
            self.apply_patch(&p, false)?;
            self.refresh()?;
            Ok(format!("Staged hunk in {}", file_path))
        } else {
            self.stage_file(&file_path)
        }
    }

    pub fn unstage_current_hunk(&mut self) -> Result<String, String> {
        if self.view_mode == GitViewMode::Commits {
            return Err(READ_ONLY_COMMIT_MSG.to_string());
        }
        if self.diff_rows.is_empty() {
            return Err("No diff selected".to_string());
        }
        let row = &self.diff_rows[self.diff_cursor];

        let (f_idx, h_idx) = match row.kind {
            DiffDisplayRowKind::Line {
                file_idx, hunk_idx, ..
            } => (file_idx, Some(hunk_idx)),
            DiffDisplayRowKind::HunkHeader { file_idx, hunk_idx } => (file_idx, Some(hunk_idx)),
            DiffDisplayRowKind::FileHeader { file_idx } => (file_idx, None),
            _ => return Err("Cannot unstage blank line".to_string()),
        };

        let file_path = self.diff_files[f_idx].path.clone();
        let section = self.diff_files[f_idx].section;
        if section == GitSection::Committed {
            return Err(READ_ONLY_COMMIT_MSG.to_string());
        }
        let patch = h_idx.map(|idx| {
            build_hunk_patch(&self.diff_files[f_idx], &self.diff_files[f_idx].hunks[idx])
        });

        if section != GitSection::Staged {
            return Err("Not staged".to_string());
        }

        if let Some(p) = patch {
            self.apply_patch(&p, true)?;
            self.refresh()?;
            Ok(format!("Unstaged hunk in {}", file_path))
        } else {
            self.unstage_file(&file_path)
        }
    }

    fn apply_patch(&self, patch: &str, reverse: bool) -> Result<(), String> {
        use std::io::Write;
        let root = self.repo_root.as_ref().ok_or("No repo root")?;
        let mut child = Command::new("git")
            .current_dir(root)
            .args(if reverse {
                &["apply", "--cached", "--unidiff-zero", "--reverse", "-"][..]
            } else {
                &["apply", "--cached", "--unidiff-zero", "-"][..]
            })
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(patch.as_bytes())
                .map_err(|e| e.to_string())?;
        }

        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        Ok(())
    }

    pub fn prepare_discard_sidebar(&mut self) -> bool {
        if self.view_mode == GitViewMode::Commits {
            return false;
        }
        if let Some(file) = self.selected_sidebar_file() {
            self.prompt = Some(GitPrompt {
                kind: GitPromptKind::Discard(GitDiscardTarget::File {
                    path: file.path.clone(),
                    section: file.section,
                }),
                prompt: PromptState::new(),
            });
            true
        } else {
            false
        }
    }

    pub fn prepare_discard_hunk(&mut self) -> bool {
        if self.view_mode == GitViewMode::Commits {
            return false;
        }
        if self.diff_rows.is_empty() {
            return false;
        }
        let row = &self.diff_rows[self.diff_cursor];

        let (f_idx, h_idx) = match row.kind {
            DiffDisplayRowKind::Line {
                file_idx, hunk_idx, ..
            } => (file_idx, Some(hunk_idx)),
            DiffDisplayRowKind::HunkHeader { file_idx, hunk_idx } => (file_idx, Some(hunk_idx)),
            DiffDisplayRowKind::FileHeader { file_idx } => (file_idx, None),
            _ => return false,
        };

        let file = &self.diff_files[f_idx];
        if file.section == GitSection::Committed {
            return false;
        }
        if file.section == GitSection::Untracked {
            self.prompt = Some(GitPrompt {
                kind: GitPromptKind::Discard(GitDiscardTarget::File {
                    path: file.path.clone(),
                    section: file.section,
                }),
                prompt: PromptState::new(),
            });
            return true;
        }

        if let Some(hunk_idx) = h_idx {
            let hunk = &file.hunks[hunk_idx];
            let patch = build_hunk_patch(file, hunk);
            self.prompt = Some(GitPrompt {
                kind: GitPromptKind::Discard(GitDiscardTarget::Hunk {
                    path: file.path.clone(),
                    hunk_header: hunk.header.clone(),
                    patch,
                }),
                prompt: PromptState::new(),
            });
            true
        } else {
            self.prompt = Some(GitPrompt {
                kind: GitPromptKind::Discard(GitDiscardTarget::File {
                    path: file.path.clone(),
                    section: file.section,
                }),
                prompt: PromptState::new(),
            });
            true
        }
    }

    pub fn confirm_discard(&mut self) -> Result<String, String> {
        let prompt = self.prompt.take().ok_or("No prompt")?;
        let target = match prompt.kind {
            GitPromptKind::Discard(t) => t,
            _ => return Err("Not a discard prompt".to_string()),
        };

        let root = self.repo_root.as_ref().ok_or("No repo root")?;

        match target {
            GitDiscardTarget::File { path, section } => {
                match section {
                    GitSection::Untracked => {
                        std::fs::remove_file(root.join(&path)).map_err(|e| e.to_string())?;
                    }
                    GitSection::Unstaged => {
                        let out = Command::new("git")
                            .current_dir(root)
                            .args(["checkout", "--", &path])
                            .output()
                            .map_err(|e| e.to_string())?;
                        if !out.status.success() {
                            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
                        }
                    }
                    GitSection::Committed => {
                        return Err(READ_ONLY_COMMIT_MSG.to_string());
                    }
                    GitSection::Staged => {
                        let out = Command::new("git")
                            .current_dir(root)
                            .args(["restore", "--staged", "--", &path])
                            .output()
                            .map_err(|e| e.to_string())?;
                        if !out.status.success() {
                            let rm_out = Command::new("git")
                                .current_dir(root)
                                .args(["rm", "--cached", "-q", "--", &path])
                                .output()
                                .map_err(|e| e.to_string())?;
                            if !rm_out.status.success() {
                                return Err(String::from_utf8_lossy(&rm_out.stderr).into_owned());
                            }
                        }
                        let checkout_out = Command::new("git")
                            .current_dir(root)
                            .args(["checkout", "--", &path])
                            .output()
                            .map_err(|e| e.to_string())?;
                        if !checkout_out.status.success() {
                            let _ = std::fs::remove_file(root.join(&path));
                        }
                    }
                }
                self.refresh()?;
                Ok(format!("Discarded {}", path))
            }
            GitDiscardTarget::Hunk { path, patch, .. } => {
                use std::io::Write;
                let mut child = Command::new("git")
                    .current_dir(root)
                    .args(["apply", "--reverse", "--unidiff-zero", "-"])
                    .stdin(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|e| e.to_string())?;

                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(patch.as_bytes())
                        .map_err(|e| e.to_string())?;
                }

                let output = child.wait_with_output().map_err(|e| e.to_string())?;
                if !output.status.success() {
                    return Err(String::from_utf8_lossy(&output.stderr).into_owned());
                }
                self.refresh()?;
                Ok(format!("Discarded hunk in {}", path))
            }
        }
    }

    pub fn open_commit_prompt(&mut self) {
        self.prompt = Some(GitPrompt {
            kind: GitPromptKind::Commit,
            prompt: PromptState::new(),
        });
    }

    pub fn confirm_commit(&mut self) -> Result<String, String> {
        let msg = match self.prompt.as_ref().map(|p| &p.kind) {
            Some(GitPromptKind::Commit) => self.prompt.as_ref().unwrap().prompt.input().to_string(),
            _ => return Err("Not a commit prompt".to_string()),
        };

        if msg.trim().is_empty() {
            return Err("Commit message cannot be empty".to_string());
        }

        let _ = self.prompt.take();

        let root = self.repo_root.as_ref().ok_or("No repo root")?;
        let output = Command::new("git")
            .current_dir(root)
            .args(["commit", "-m", &msg])
            .output()
            .map_err(|e| e.to_string())?;

        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        self.refresh()?;
        Ok("Committed successfully".to_string())
    }

    pub fn cancel_prompt(&mut self) {
        self.prompt = None;
    }
    pub fn sidebar_move(&mut self, down: bool, count: usize) {
        if self.view_mode == GitViewMode::Commits {
            if self.commits.is_empty() {
                return;
            }
            if down {
                self.commit_selected = self
                    .commit_selected
                    .saturating_add(count)
                    .min(self.commits.len().saturating_sub(1));
            } else {
                self.commit_selected = self.commit_selected.saturating_sub(count);
            }
            if self.commit_selected < self.commit_scroll {
                self.commit_scroll = self.commit_selected;
            } else if self.sidebar_height > 0
                && self.commit_selected >= self.commit_scroll + self.sidebar_height
            {
                self.commit_scroll = self.commit_selected - self.sidebar_height + 1;
            }
            return;
        }

        if self.sidebar_items.is_empty() {
            return;
        }
        for _ in 0..count {
            if down {
                if self.sidebar_selected < self.sidebar_items.len() - 1 {
                    self.sidebar_selected += 1;
                }
            } else {
                if self.sidebar_selected > 0 {
                    self.sidebar_selected -= 1;
                }
            }
        }
        if down {
            while self.sidebar_selected < self.sidebar_items.len()
                && matches!(
                    self.sidebar_items[self.sidebar_selected],
                    GitSidebarItem::Header { .. }
                )
            {
                self.sidebar_selected += 1;
            }
            if self.sidebar_selected >= self.sidebar_items.len() {
                self.sidebar_selected = self.sidebar_items.len().saturating_sub(1);
                while self.sidebar_selected > 0
                    && matches!(
                        self.sidebar_items[self.sidebar_selected],
                        GitSidebarItem::Header { .. }
                    )
                {
                    self.sidebar_selected -= 1;
                }
            }
        } else {
            while self.sidebar_selected > 0
                && matches!(
                    self.sidebar_items[self.sidebar_selected],
                    GitSidebarItem::Header { .. }
                )
            {
                self.sidebar_selected -= 1;
            }
            if matches!(
                self.sidebar_items[self.sidebar_selected],
                GitSidebarItem::Header { .. }
            ) {
                self.sidebar_selected = 0;
                while self.sidebar_selected < self.sidebar_items.len()
                    && matches!(
                        self.sidebar_items[self.sidebar_selected],
                        GitSidebarItem::Header { .. }
                    )
                {
                    self.sidebar_selected += 1;
                }
            }
        }
        self.sidebar_selected = self
            .sidebar_selected
            .min(self.sidebar_items.len().saturating_sub(1));

        if self.sidebar_selected < self.sidebar_scroll {
            self.sidebar_scroll = self.sidebar_selected;
        } else if self.sidebar_selected >= self.sidebar_scroll + self.sidebar_height
            && self.sidebar_height > 0
        {
            self.sidebar_scroll = self.sidebar_selected - self.sidebar_height + 1;
        }
    }

    pub fn sidebar_jump_top(&mut self) {
        if self.view_mode == GitViewMode::Commits {
            self.commit_selected = 0;
            self.commit_scroll = 0;
            return;
        }
        self.sidebar_selected = 0;
        self.sidebar_move(true, 0);
    }

    pub fn sidebar_jump_bottom(&mut self) {
        if self.view_mode == GitViewMode::Commits {
            self.commit_selected = self.commits.len().saturating_sub(1);
            if self.sidebar_height > 0
                && self.commit_selected >= self.commit_scroll + self.sidebar_height
            {
                self.commit_scroll = self.commit_selected - self.sidebar_height + 1;
            }
            return;
        }
        self.sidebar_selected = self.sidebar_items.len().saturating_sub(1);
        self.sidebar_move(false, 0);
    }

    pub fn sidebar_half_page(&mut self, down: bool) {
        let half = self.sidebar_height / 2;
        self.sidebar_move(down, half.max(1));
    }

    pub fn selected_sidebar_file(&self) -> Option<&GitFileEntry> {
        if let Some(GitSidebarItem::File(f)) = self.sidebar_items.get(self.sidebar_selected) {
            Some(f)
        } else {
            None
        }
    }

    pub fn sync_diff_to_selected_file(&mut self) {
        if self.view_mode == GitViewMode::Commits {
            if let Some(sha) = self.selected_commit().map(|c| c.sha.clone())
                && self.loaded_commit_sha.as_deref() != Some(sha.as_str())
            {
                let _ = self.load_commit_diff(&sha);
            }
            return;
        }
        if let Some(file) = self.selected_sidebar_file()
            && let Some(idx) = self
                .diff_rows
                .iter()
                .position(|r| r.path == file.path && r.section == file.section)
        {
            self.diff_cursor = idx;
            self.diff_align_viewport(ViewportAlign::Center);
        }
    }

    pub fn diff_move(&mut self, down: bool, count: usize) {
        if self.diff_rows.is_empty() {
            return;
        }
        for _ in 0..count {
            if down {
                if self.diff_cursor < self.diff_rows.len() - 1 {
                    self.diff_cursor += 1;
                }
            } else {
                if self.diff_cursor > 0 {
                    self.diff_cursor -= 1;
                }
            }
        }
        self.diff_align_viewport(ViewportAlign::Center);
    }

    pub fn diff_jump_top(&mut self) {
        self.diff_cursor = 0;
        self.diff_align_viewport(ViewportAlign::Top);
    }

    pub fn diff_jump_bottom(&mut self) {
        self.diff_cursor = self.diff_rows.len().saturating_sub(1);
        self.diff_align_viewport(ViewportAlign::Bottom);
    }

    pub fn diff_half_page(&mut self, down: bool) {
        let half = self.diff_height / 2;
        self.diff_move(down, half.max(1));
    }

    pub fn diff_page(&mut self, down: bool) {
        let page = self.diff_height.saturating_sub(2);
        self.diff_move(down, page.max(1));
    }

    pub fn diff_screen_pos(&mut self, pos: ViewportAlign) {
        match pos {
            ViewportAlign::Top => {
                self.diff_cursor = self.diff_scroll;
            }
            ViewportAlign::Center => {
                let mid = self.diff_scroll + self.diff_height / 2;
                self.diff_cursor = mid.min(self.diff_rows.len().saturating_sub(1));
            }
            ViewportAlign::Bottom => {
                let end = self.diff_scroll + self.diff_height.saturating_sub(1);
                self.diff_cursor = end.min(self.diff_rows.len().saturating_sub(1));
            }
        }
    }

    pub fn diff_align_viewport(&mut self, align: ViewportAlign) {
        if self.diff_rows.is_empty() {
            return;
        }
        match align {
            ViewportAlign::Top => {
                self.diff_scroll = self.diff_cursor;
            }
            ViewportAlign::Center => {
                let half = self.diff_height / 2;
                self.diff_scroll = self.diff_cursor.saturating_sub(half);
            }
            ViewportAlign::Bottom => {
                self.diff_scroll = self
                    .diff_cursor
                    .saturating_sub(self.diff_height.saturating_sub(1));
            }
        }

        if self.diff_cursor < self.diff_scroll {
            self.diff_scroll = self.diff_cursor;
        } else if self.diff_cursor >= self.diff_scroll + self.diff_height && self.diff_height > 0 {
            self.diff_scroll = self.diff_cursor - self.diff_height + 1;
        }
    }

    pub fn diff_scroll_horizontal(&mut self, delta: isize) {
        if delta < 0 {
            self.diff_scroll_x = self.diff_scroll_x.saturating_sub(delta.unsigned_abs());
        } else {
            self.diff_scroll_x = self.diff_scroll_x.saturating_add(delta as usize);
        }
    }

    pub fn diff_scroll_x_start(&mut self) {
        self.diff_scroll_x = 0;
    }

    pub fn diff_scroll_x_end(&mut self) {
        self.diff_scroll_x = 1000;
    }

    pub fn diff_jump_hunk(&mut self, next: bool) {
        if self.diff_rows.is_empty() {
            return;
        }
        let mut curr = self.diff_cursor;
        loop {
            if next {
                if curr >= self.diff_rows.len() - 1 {
                    break;
                }
                curr += 1;
            } else {
                if curr == 0 {
                    break;
                }
                curr -= 1;
            }

            match &self.diff_rows[curr].kind {
                DiffDisplayRowKind::HunkHeader { .. } => {
                    self.diff_cursor = curr;
                    self.diff_align_viewport(ViewportAlign::Center);
                    return;
                }
                DiffDisplayRowKind::FileHeader { file_idx }
                    if self.diff_files[*file_idx].hunks.is_empty() =>
                {
                    self.diff_cursor = curr;
                    self.diff_align_viewport(ViewportAlign::Center);
                    return;
                }
                _ => {}
            }
        }
    }

    pub fn diff_jump_file(&mut self, next: bool) {
        if self.diff_rows.is_empty() {
            return;
        }
        let mut curr = self.diff_cursor;
        loop {
            if next {
                if curr >= self.diff_rows.len() - 1 {
                    break;
                }
                curr += 1;
            } else {
                if curr == 0 {
                    break;
                }
                curr -= 1;
            }

            if matches!(
                &self.diff_rows[curr].kind,
                DiffDisplayRowKind::FileHeader { .. }
            ) {
                self.diff_cursor = curr;
                self.diff_align_viewport(ViewportAlign::Center);
                return;
            }
        }
    }

    pub fn current_diff_location(&self) -> Option<(PathBuf, usize)> {
        if self.diff_rows.is_empty() {
            return None;
        }
        let row = &self.diff_rows[self.diff_cursor];
        let root = self.repo_root.as_ref()?;
        let path = root.join(&row.path);
        let line = row.new_line.or(row.old_line).unwrap_or(1);
        Some((path, line))
    }

    pub fn current_diff_line_text(&self) -> Option<String> {
        if self.diff_rows.is_empty() {
            return None;
        }
        let row = &self.diff_rows[self.diff_cursor];
        match row.kind {
            DiffDisplayRowKind::Line {
                file_idx,
                hunk_idx,
                line_idx,
            } => Some(
                self.diff_files[file_idx].hunks[hunk_idx].lines[line_idx]
                    .text
                    .clone(),
            ),
            _ => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::SystemTime;
    use std::time::UNIX_EPOCH;

    #[test]
    fn test_parse_porcelain_status() {
        let out = " M src/main.rs\n?? foo.txt\nR  old -> new\n";
        let entries = parse_porcelain_status(out);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].path, "src/main.rs");
        assert_eq!(entries[0].section, GitSection::Unstaged);
        assert_eq!(entries[1].path, "foo.txt");
        assert_eq!(entries[1].section, GitSection::Untracked);
        assert_eq!(entries[2].path, "new");
        assert_eq!(entries[2].section, GitSection::Staged);
    }

    #[test]
    fn test_parse_unified_diff() {
        let out = "\
diff --git a/test b/test
--- a/test
+++ b/test
@@ -1,1 +1,1 @@
-old
+new
";
        let files = parse_unified_diff(out, GitSection::Unstaged);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "test");
        assert_eq!(files[0].hunks.len(), 1);
        assert_eq!(files[0].hunks[0].lines.len(), 2);
    }

    #[test]
    fn test_git_repo_operations() {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vix_test_{}", id));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.as_path();

        Command::new("git")
            .current_dir(path)
            .args(["init"])
            .output()
            .unwrap();
        Command::new("git")
            .current_dir(path)
            .args(["config", "user.name", "Test"])
            .output()
            .unwrap();
        Command::new("git")
            .current_dir(path)
            .args(["config", "user.email", "test@test.com"])
            .output()
            .unwrap();
        Command::new("git")
            .current_dir(path)
            .args(["config", "commit.gpgsign", "false"])
            .output()
            .unwrap();

        fs::write(path.join("file1"), "line1\nline2\n").unwrap();
        Command::new("git")
            .current_dir(path)
            .args(["add", "file1"])
            .output()
            .unwrap();
        Command::new("git")
            .current_dir(path)
            .args(["commit", "-m", "init"])
            .output()
            .unwrap();

        fs::write(path.join("file1"), "line1_mod\nline2\nline3\n").unwrap();
        fs::write(path.join("file2"), "untracked").unwrap();

        let mut state = GitState::default();
        state.open_from(path).unwrap();

        assert_eq!(state.sidebar_items.len(), 4); // 2 headers, 2 files
        assert_eq!(state.diff_files.len(), 2);

        // Stage file1
        state.stage_file("file1").unwrap();
        assert_eq!(
            state
                .diff_files
                .iter()
                .filter(|f| f.section == GitSection::Staged && f.path == "file1")
                .count(),
            1
        );

        // Unstage file1
        state.unstage_file("file1").unwrap();
        assert_eq!(
            state
                .diff_files
                .iter()
                .filter(|f| f.section == GitSection::Unstaged && f.path == "file1")
                .count(),
            1
        );

        // Stage all
        state.stage_all().unwrap();
        assert_eq!(
            state
                .diff_files
                .iter()
                .filter(|f| f.section == GitSection::Staged)
                .count(),
            2
        );

        // Unstage all
        state.unstage_all().unwrap();
        assert_eq!(
            state
                .diff_files
                .iter()
                .filter(|f| f.section == GitSection::Unstaged || f.section == GitSection::Untracked)
                .count(),
            2
        );

        // Discard file2
        state.sidebar_selected = state
            .sidebar_items
            .iter()
            .position(|i| match i {
                GitSidebarItem::File(f) => f.path == "file2",
                _ => false,
            })
            .unwrap();
        assert!(state.prepare_discard_sidebar());
        state.confirm_discard().unwrap();
        assert!(!path.join("file2").exists());

        // Test empty commit message
        state.stage_file("file1").unwrap();
        state.open_commit_prompt();
        state.prompt.as_mut().unwrap().prompt.open("");
        assert_eq!(
            state.confirm_commit(),
            Err("Commit message cannot be empty".to_string())
        );
        assert!(state.prompt.is_some()); // Prompt should remain open

        state.prompt.as_mut().unwrap().prompt.open("   ");
        assert_eq!(
            state.confirm_commit(),
            Err("Commit message cannot be empty".to_string())
        );
        assert!(state.prompt.is_some()); // Prompt should remain open

        // Commit file1
        state.prompt.as_mut().unwrap().prompt.open("test commit");
        state.confirm_commit().unwrap();

        let log = Command::new("git")
            .current_dir(path)
            .args(["log", "--oneline"])
            .output()
            .unwrap();
        let log_out = String::from_utf8_lossy(&log.stdout);
        assert!(log_out.contains("test commit"));
        let _ = fs::remove_dir_all(dir);
    }
}

impl GitState {
    pub fn open_comment_prompt(&mut self) -> Result<(), String> {
        if self.diff_rows.is_empty() {
            return Err("No diff available".to_string());
        }
        let row = &self.diff_rows[self.diff_cursor];
        match row.kind {
            DiffDisplayRowKind::Comment { comment_id } => {
                let comment = self.comment_by_id(comment_id).ok_or("Comment not found")?;
                let mut prompt = PromptState::default();
                prompt.open(&comment.body);
                self.prompt = Some(GitPrompt {
                    kind: GitPromptKind::EditComment { comment_id },
                    prompt,
                });
            }
            DiffDisplayRowKind::Line {
                file_idx,
                hunk_idx,
                line_idx,
            } => {
                let file = &self.diff_files[file_idx];
                let line = &file.hunks[hunk_idx].lines[line_idx];
                let (side, line_num) = match line.kind {
                    DiffLineKind::Removed => (crate::ReviewSide::Old, line.old_line.unwrap_or(0)),
                    _ => (crate::ReviewSide::New, line.new_line.unwrap_or(0)),
                };
                self.prompt = Some(GitPrompt {
                    kind: GitPromptKind::AddComment {
                        file: file.path.clone(),
                        line: line_num,
                        side,
                        line_text: line.text.clone(),
                    },
                    prompt: PromptState::default(),
                });
            }
            DiffDisplayRowKind::FileHeader { file_idx } => {
                let file = &self.diff_files[file_idx];
                self.prompt = Some(GitPrompt {
                    kind: GitPromptKind::AddComment {
                        file: file.path.clone(),
                        line: 1,
                        side: crate::ReviewSide::New,
                        line_text: "".to_string(),
                    },
                    prompt: PromptState::default(),
                });
            }
            DiffDisplayRowKind::HunkHeader { file_idx, hunk_idx } => {
                let file = &self.diff_files[file_idx];
                let hunk = &file.hunks[hunk_idx];
                self.prompt = Some(GitPrompt {
                    kind: GitPromptKind::AddComment {
                        file: file.path.clone(),
                        line: hunk.new_start,
                        side: crate::ReviewSide::New,
                        line_text: "".to_string(),
                    },
                    prompt: PromptState::default(),
                });
            }
            DiffDisplayRowKind::Blank => {
                return Err("Cannot add comment on blank line".to_string());
            }
        }
        Ok(())
    }

    pub fn confirm_comment_prompt(&mut self) -> Result<String, String> {
        let prompt = self.prompt.take().ok_or("No prompt active")?;
        let body = prompt.prompt.input().trim().to_string();
        if body.is_empty() {
            self.prompt = Some(prompt);
            return Err("Comment cannot be empty".to_string());
        }

        let new_comment_id = match prompt.kind {
            GitPromptKind::AddComment {
                file,
                line,
                side,
                line_text,
            } => {
                let c = self
                    .review
                    .add(file, line, side, line_text, "human".to_string(), body);
                c.id
            }
            GitPromptKind::EditComment { comment_id } => {
                self.review.edit_body(comment_id, body);
                comment_id
            }
            _ => return Err("Invalid prompt kind for comment".to_string()),
        };

        if let Some(ref path) = self.review_path {
            self.review.save(path)?;
        }

        self.build_diff_rows();

        // Select the comment row
        if let Some(pos) = self.diff_rows.iter().position(|r| match r.kind {
            DiffDisplayRowKind::Comment { comment_id } => comment_id == new_comment_id,
            _ => false,
        }) {
            self.diff_cursor = pos;
        }

        Ok("Comment saved".to_string())
    }

    pub fn toggle_current_comment_resolved(&mut self) -> Result<String, String> {
        if self.diff_rows.is_empty() {
            return Err("No diff available".to_string());
        }
        if let DiffDisplayRowKind::Comment { comment_id } = self.diff_rows[self.diff_cursor].kind {
            self.review.toggle_resolved(comment_id);
            if let Some(ref path) = self.review_path {
                self.review.save(path)?;
            }
            self.build_diff_rows();
            Ok("Comment resolved status toggled".to_string())
        } else {
            Err("Not on a comment".to_string())
        }
    }

    pub fn prepare_delete_current_comment(&mut self) -> bool {
        if self.diff_rows.is_empty() {
            return false;
        }
        if let DiffDisplayRowKind::Comment { comment_id } = self.diff_rows[self.diff_cursor].kind {
            self.prompt = Some(GitPrompt {
                kind: GitPromptKind::DeleteComment { comment_id },
                prompt: PromptState::default(),
            });
            true
        } else {
            false
        }
    }

    pub fn confirm_delete_comment(&mut self) -> Result<String, String> {
        let prompt = self.prompt.take().ok_or("No prompt active")?;
        match prompt.kind {
            GitPromptKind::DeleteComment { comment_id } => {
                self.review.delete(comment_id);
                if let Some(ref path) = self.review_path {
                    self.review.save(path)?;
                }
                self.build_diff_rows();
                Ok("Comment deleted".to_string())
            }
            _ => Err("Invalid prompt kind for delete".to_string()),
        }
    }

    pub fn diff_jump_comment(&mut self, next: bool) {
        if self.diff_rows.is_empty() {
            return;
        }
        let len = self.diff_rows.len();
        let mut idx = self.diff_cursor;
        loop {
            if next {
                idx = (idx + 1) % len;
            } else {
                idx = (idx + len - 1) % len;
            }
            if idx == self.diff_cursor {
                break; // No other comments
            }
            if let DiffDisplayRowKind::Comment { .. } = self.diff_rows[idx].kind {
                self.diff_cursor = idx;
                self.diff_align_viewport(ViewportAlign::Center);
                break;
            }
        }
    }

    pub fn comment_by_id(&self, id: u64) -> Option<&crate::ReviewComment> {
        self.review.get(id)
    }
}

#[cfg(test)]
mod git_tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_git_state_review_comments() {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_micros();
        let temp_dir = std::env::temp_dir().join(format!("vix_test_review_{}", timestamp));
        fs::create_dir_all(&temp_dir).unwrap();

        Command::new("git")
            .arg("init")
            .current_dir(&temp_dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "commit.gpgsign", "false"])
            .current_dir(&temp_dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(&temp_dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@test.com"])
            .current_dir(&temp_dir)
            .output()
            .unwrap();

        let file_path = temp_dir.join("test.txt");
        fs::write(&file_path, "line1\nline2\nline3\n").unwrap();

        Command::new("git")
            .args(["add", "test.txt"])
            .current_dir(&temp_dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "Initial"])
            .current_dir(&temp_dir)
            .output()
            .unwrap();

        fs::write(&file_path, "line1\nmodified2\nline3\nadded4\n").unwrap();

        let mut state = GitState::default();
        state.open_from(&temp_dir).unwrap();

        let mut row_idx = state
            .diff_rows
            .iter()
            .position(|r| {
                if let DiffDisplayRowKind::Line {
                    file_idx: _,
                    hunk_idx: _,
                    line_idx,
                } = r.kind
                {
                    let f = &state.diff_files[0];
                    let l = &f.hunks[0].lines[line_idx];
                    l.kind == DiffLineKind::Removed && l.old_line == Some(2)
                } else {
                    false
                }
            })
            .unwrap();

        state.diff_cursor = row_idx;
        state.open_comment_prompt().unwrap();

        let mut prompt = state.prompt.take().unwrap();
        prompt.prompt.open("This is an old line comment");
        state.prompt = Some(prompt);
        state.confirm_comment_prompt().unwrap();

        row_idx = state
            .diff_rows
            .iter()
            .position(|r| {
                if let DiffDisplayRowKind::Line {
                    file_idx: _,
                    hunk_idx: _,
                    line_idx,
                } = r.kind
                {
                    let f = &state.diff_files[0];
                    let l = &f.hunks[0].lines[line_idx];
                    l.kind == DiffLineKind::Added && l.new_line == Some(4)
                } else {
                    false
                }
            })
            .unwrap();

        state.diff_cursor = row_idx;
        state.open_comment_prompt().unwrap();

        let mut prompt2 = state.prompt.take().unwrap();
        prompt2.prompt.open("This is a new line comment");
        state.prompt = Some(prompt2);
        state.confirm_comment_prompt().unwrap();

        // Verify git status doesn't see vix-review.json
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&temp_dir)
            .output()
            .unwrap();
        let status_out = String::from_utf8_lossy(&status.stdout);
        assert!(!status_out.contains("vix-review.json"));

        let review_file = temp_dir.join(".git").join("vix-review.json");
        assert!(review_file.exists());

        // Reload
        let mut state2 = GitState::default();
        state2.open_from(&temp_dir).unwrap();
        assert_eq!(state2.review.comments.len(), 2);

        // Edit
        let comment_row_idx = state2
            .diff_rows
            .iter()
            .position(|r| matches!(r.kind, DiffDisplayRowKind::Comment { .. }))
            .unwrap();
        state2.diff_cursor = comment_row_idx;
        state2.open_comment_prompt().unwrap();
        let mut prompt3 = state2.prompt.take().unwrap();
        prompt3.prompt.open("Edited body");
        state2.prompt = Some(prompt3);
        state2.confirm_comment_prompt().unwrap();

        let c_id = match state2.diff_rows[state2.diff_cursor].kind {
            DiffDisplayRowKind::Comment { comment_id } => comment_id,
            _ => panic!("Expected comment"),
        };
        assert_eq!(state2.review.get(c_id).unwrap().body, "Edited body");

        // Toggle
        state2.toggle_current_comment_resolved().unwrap();
        assert!(state2.review.get(c_id).unwrap().resolved);

        // Jump
        let initial_cursor = state2.diff_cursor;
        state2.diff_jump_comment(true);
        assert_ne!(initial_cursor, state2.diff_cursor);
        state2.diff_jump_comment(false);
        assert_eq!(initial_cursor, state2.diff_cursor);

        // Delete
        state2.prepare_delete_current_comment();
        state2.confirm_delete_comment().unwrap();
        assert_eq!(state2.review.comments.len(), 1);

        // Orphan
        let mut file_comments = state2.review.comments.clone();
        file_comments[0].line = 999;
        state2.review.comments = file_comments;
        state2.build_diff_rows();

        let orphan_row_idx = state2
            .diff_rows
            .iter()
            .position(|r| matches!(r.kind, DiffDisplayRowKind::Comment { .. }))
            .unwrap();
        assert_eq!(
            state2.diff_rows[orphan_row_idx - 1].kind,
            DiffDisplayRowKind::FileHeader { file_idx: 0 }
        );

        fs::remove_dir_all(&temp_dir).unwrap();
    }

    #[test]
    fn test_read_untracked_preview_text_truncation_and_binary() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "vix_untracked_preview_{}_{}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).unwrap();

        // 1. Normal text file
        let small = dir.join("small.txt");
        fs::write(&small, "alpha\nbeta\ngamma\n").unwrap();
        let prev = read_untracked_preview(
            &small,
            UNTRACKED_PREVIEW_MAX_BYTES,
            UNTRACKED_PREVIEW_MAX_LINES,
        )
        .unwrap();
        assert!(!prev.is_binary);
        assert!(!prev.truncated);
        assert_eq!(prev.lines, vec!["alpha", "beta", "gamma"]);

        // 2. >64 KiB file triggers byte cap without loading entire file
        let big = dir.join("big.txt");
        let big_content = "x".repeat(UNTRACKED_PREVIEW_MAX_BYTES + 4096);
        fs::write(&big, &big_content).unwrap();
        let prev_big = read_untracked_preview(
            &big,
            UNTRACKED_PREVIEW_MAX_BYTES,
            UNTRACKED_PREVIEW_MAX_LINES,
        )
        .unwrap();
        assert!(!prev_big.is_binary);
        assert!(prev_big.truncated);
        assert_eq!(prev_big.lines.len(), 1);
        assert_eq!(prev_big.lines[0].len(), UNTRACKED_PREVIEW_MAX_BYTES);

        // 3. >500-line file triggers line cap
        let many_lines = dir.join("many.txt");
        let mut s = String::new();
        for i in 0..700 {
            s.push_str(&format!("line {}\n", i));
        }
        fs::write(&many_lines, &s).unwrap();
        let prev_many = read_untracked_preview(
            &many_lines,
            UNTRACKED_PREVIEW_MAX_BYTES,
            UNTRACKED_PREVIEW_MAX_LINES,
        )
        .unwrap();
        assert!(!prev_many.is_binary);
        assert!(prev_many.truncated);
        assert_eq!(prev_many.lines.len(), UNTRACKED_PREVIEW_MAX_LINES);

        // 4. NUL-byte binary detection
        let bin = dir.join("blob.bin");
        fs::write(&bin, b"PNG\x89\x00\x01\x02hello").unwrap();
        let prev_bin = read_untracked_preview(
            &bin,
            UNTRACKED_PREVIEW_MAX_BYTES,
            UNTRACKED_PREVIEW_MAX_LINES,
        )
        .unwrap();
        assert!(prev_bin.is_binary);
        assert!(prev_bin.lines.is_empty());

        // 5. Missing file returns None
        assert!(read_untracked_preview(&dir.join("missing.txt"), 1024, 10).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_open_from_unborn_head_and_parallel_refresh_deterministic_order() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("vix_unborn_head_{}_{}", std::process::id(), id));
        fs::create_dir_all(&dir).unwrap();

        // Non-git directory fails cleanly
        let mut non_git = GitState::default();
        assert!(non_git.open_from(&dir).is_err());

        // Fresh git init with 0 commits (unborn HEAD)
        Command::new("git")
            .args(["init"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@test.com"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "commit.gpgsign", "false"])
            .current_dir(&dir)
            .output()
            .unwrap();
        fs::write(dir.join("untracked.txt"), "hello\n").unwrap();

        let mut state = GitState::default();
        state.open_from(&dir).unwrap();
        assert!(state.active);
        assert!(!state.branch.is_empty());
        assert_eq!(
            state.review_path,
            Some(dir.join(".git").join("vix-review.json"))
        );
        assert_eq!(state.diff_files.len(), 1);
        assert_eq!(state.diff_files[0].section, GitSection::Untracked);

        // Make an initial commit, then create Staged + Unstaged + Untracked changes
        fs::write(dir.join("a.txt"), "a1\n").unwrap();
        fs::write(dir.join("b.txt"), "b1\n").unwrap();
        Command::new("git")
            .args(["add", "a.txt", "b.txt"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "initial"])
            .current_dir(&dir)
            .output()
            .unwrap();

        fs::write(dir.join("a.txt"), "a1\na2_staged\n").unwrap();
        Command::new("git")
            .args(["add", "a.txt"])
            .current_dir(&dir)
            .output()
            .unwrap();
        fs::write(dir.join("b.txt"), "b1\nb2_unstaged\n").unwrap();
        fs::write(dir.join("c.txt"), "c_untracked\n").unwrap();

        let mut state2 = GitState::default();
        state2.open_from(&dir).unwrap();
        let sections: Vec<(GitSection, String)> = state2
            .diff_files
            .iter()
            .map(|f| (f.section, f.path.clone()))
            .collect();
        assert_eq!(sections[0], (GitSection::Staged, "a.txt".to_string()));
        assert_eq!(sections[1], (GitSection::Unstaged, "b.txt".to_string()));
        assert!(
            sections[2..]
                .iter()
                .all(|(s, _)| *s == GitSection::Untracked)
        );
        assert!(
            sections
                .iter()
                .any(|(s, p)| *s == GitSection::Untracked && p == "c.txt")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_commit_log_and_commits_view_workflow() {
        let log_sample = "abcdef1234567890\x1fabcdef1\x1ffeat: add parser\x1fAlice\x1f2 hours ago\n\n1111222233334444\x1f1111222\x1ffix: edge case\x1fBob\x1f1 day ago\n";
        let parsed = parse_commit_log(log_sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].short_sha, "abcdef1");
        assert_eq!(parsed[0].subject, "feat: add parser");
        assert_eq!(parsed[0].author, "Alice");
        assert_eq!(parsed[0].date, "2 hours ago");
        assert_eq!(parsed[1].short_sha, "1111222");

        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("vix_commits_view_{}_{}", std::process::id(), id));
        fs::create_dir_all(&dir).unwrap();

        Command::new("git")
            .args(["init"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@test.com"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "commit.gpgsign", "false"])
            .current_dir(&dir)
            .output()
            .unwrap();

        fs::write(dir.join("first.rs"), "fn first() {}\n").unwrap();
        Command::new("git")
            .args(["add", "first.rs"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "first commit"])
            .current_dir(&dir)
            .output()
            .unwrap();

        fs::write(dir.join("second.rs"), "fn second() {}\n").unwrap();
        Command::new("git")
            .args(["add", "second.rs"])
            .current_dir(&dir)
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "second commit"])
            .current_dir(&dir)
            .output()
            .unwrap();

        let mut state = GitState::default();
        state.open_from(&dir).unwrap();
        assert_eq!(state.view_mode, GitViewMode::WorkingTree);
        assert!(state.diff_files.is_empty());

        // Toggle into Commits view
        state.toggle_view_mode().unwrap();
        assert_eq!(state.view_mode, GitViewMode::Commits);
        assert_eq!(state.commits.len(), 2);
        assert_eq!(state.commits[0].subject, "second commit");
        assert_eq!(state.commits[1].subject, "first commit");
        assert_eq!(state.diff_files.len(), 1);
        assert_eq!(state.diff_files[0].path, "second.rs");
        assert_eq!(state.diff_files[0].section, GitSection::Committed);

        // Read-only guards block staging/unstaging/discarding
        assert_eq!(
            state.stage_file("second.rs"),
            Err(READ_ONLY_COMMIT_MSG.to_string())
        );
        assert_eq!(
            state.unstage_file("second.rs"),
            Err(READ_ONLY_COMMIT_MSG.to_string())
        );
        assert_eq!(state.stage_all(), Err(READ_ONLY_COMMIT_MSG.to_string()));
        assert_eq!(state.unstage_all(), Err(READ_ONLY_COMMIT_MSG.to_string()));
        assert_eq!(
            state.stage_current_hunk(),
            Err(READ_ONLY_COMMIT_MSG.to_string())
        );
        assert_eq!(
            state.unstage_current_hunk(),
            Err(READ_ONLY_COMMIT_MSG.to_string())
        );
        assert!(!state.prepare_discard_sidebar());
        assert!(!state.prepare_discard_hunk());

        // Navigate sidebar down to older commit and sync diff
        state.sidebar_move(true, 1);
        state.sync_diff_to_selected_file();
        assert_eq!(state.commit_selected, 1);
        assert_eq!(state.diff_files[0].path, "first.rs");
        assert_eq!(state.diff_files[0].section, GitSection::Committed);

        // Review comments work in Commits view
        let line_row = state
            .diff_rows
            .iter()
            .position(|r| matches!(r.kind, DiffDisplayRowKind::Line { .. }))
            .unwrap();
        state.diff_cursor = line_row;
        state.open_comment_prompt().unwrap();
        state
            .prompt
            .as_mut()
            .unwrap()
            .prompt
            .open("Commit review note");
        state.confirm_comment_prompt().unwrap();
        assert_eq!(state.review.open_count_total(), 1);

        // Toggle back to WorkingTree
        state.toggle_view_mode().unwrap();
        assert_eq!(state.view_mode, GitViewMode::WorkingTree);

        let _ = fs::remove_dir_all(&dir);
    }
}
