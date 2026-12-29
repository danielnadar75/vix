use crate::prompt::{PromptState, SidebarFilterState};
use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// Minimum interval between automatic filesystem fingerprint checks in `ExplorerState`.
pub const EXPLORER_FS_POLL_INTERVAL: Duration = Duration::from_millis(500);
/// Maximum filesystem entries inspected during a recursive `/` filter walk.
pub const MAX_FILTER_ENTRIES: usize = 10_000;
/// Maximum directory depth walked during a recursive `/` filter walk.
pub const MAX_FILTER_DEPTH: usize = 16;
/// Maximum directory depth allowed during recursive Explorer copy/move fallback.
const MAX_COPY_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerClipboard {
    pub path: PathBuf,
    pub is_dir: bool,
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplorerPasteOutcome {
    Copied {
        src: PathBuf,
        dest: PathBuf,
    },
    Moved {
        src: PathBuf,
        src_canon: Option<PathBuf>,
        dest: PathBuf,
        is_dir: bool,
    },
    NoopSamePath(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
    pub expanded: bool,
}

#[derive(Debug, Clone)]
pub enum ExplorerPromptKind {
    Create {
        parent_dir: PathBuf,
    },
    Rename {
        target: PathBuf,
        is_dir: bool,
    },
    Delete {
        target: PathBuf,
        name: String,
        is_dir: bool,
    },
}

#[derive(Debug, Clone)]
pub struct ExplorerPrompt {
    pub kind: ExplorerPromptKind,
    pub prompt: PromptState,
}

#[derive(Debug, Clone)]
pub struct ExplorerState {
    pub root: PathBuf,
    pub visible: bool,
    pub show_hidden: bool,
    pub entries: Vec<ExplorerEntry>,
    pub selected: usize,
    pub scroll_top: usize,
    pub viewport_height: usize,
    pub prompt: Option<ExplorerPrompt>,
    pub filter: SidebarFilterState,
    pub clipboard: Option<ExplorerClipboard>,
    pub expanded: HashSet<PathBuf>,
    filtered_watched_dirs: HashSet<PathBuf>,
    dir_fingerprint: u64,
    last_fs_poll: Option<Instant>,
}

impl ExplorerState {
    pub fn new(root: PathBuf) -> Self {
        let mut state = Self {
            root,
            visible: false,
            show_hidden: false,
            entries: Vec::new(),
            selected: 0,
            scroll_top: 0,
            viewport_height: 10,
            prompt: None,
            filter: SidebarFilterState::new(),
            clipboard: None,
            expanded: HashSet::new(),
            filtered_watched_dirs: HashSet::new(),
            dir_fingerprint: 0,
            last_fs_poll: None,
        };
        state.refresh();
        state
    }

    pub fn set_root(&mut self, root: PathBuf) {
        self.root = root;
        self.expanded.clear();
        self.filtered_watched_dirs.clear();
        self.filter.clear();
        self.clipboard = None;
        self.selected = 0;
        self.scroll_top = 0;
        self.refresh();
    }

    pub fn refresh(&mut self) {
        let previous_path = self.selected_entry().map(|e| e.path.clone());
        self.entries.clear();

        if self.filter.has_query() {
            let mut visited = 0usize;
            let mut direct_matches: Vec<PathBuf> = Vec::new();
            let mut entries = std::mem::take(&mut self.entries);
            let mut watched_dirs = HashSet::new();
            self.visit_filtered(
                &self.root,
                0,
                &mut entries,
                &mut direct_matches,
                &mut watched_dirs,
                &mut visited,
            );
            self.entries = entries;
            self.filtered_watched_dirs = watched_dirs;

            if let Some(prev) = previous_path
                && direct_matches.contains(&prev)
                && let Some(idx) = self.entries.iter().position(|e| e.path == prev)
            {
                self.selected = idx;
            } else if let Some(first_match) = direct_matches.first()
                && let Some(idx) = self.entries.iter().position(|e| &e.path == first_match)
            {
                self.selected = idx;
            } else {
                self.selected = 0;
            }

            self.ensure_selected_visible();
            self.dir_fingerprint = self.compute_dir_fingerprint();
            self.last_fs_poll = Some(Instant::now());
            return;
        }

        self.filtered_watched_dirs.clear();

        fn visit(
            dir: &Path,
            depth: usize,
            entries: &mut Vec<ExplorerEntry>,
            expanded: &HashSet<PathBuf>,
            show_hidden: bool,
        ) {
            let Ok(read_dir) = fs::read_dir(dir) else {
                return;
            };

            let mut children: Vec<_> = read_dir
                .filter_map(|e| e.ok())
                .filter(|e| {
                    let name = e.file_name();
                    let name_str = name.to_string_lossy();
                    show_hidden || !name_str.starts_with('.') || name_str == "." || name_str == ".."
                })
                .collect();

            children.sort_by(|a, b| {
                let a_is_dir = a.file_type().map(|t| t.is_dir()).unwrap_or(false);
                let b_is_dir = b.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if a_is_dir != b_is_dir {
                    return b_is_dir.cmp(&a_is_dir); // true > false, so dirs first
                }
                let a_name = a.file_name().to_string_lossy().to_string();
                let b_name = b.file_name().to_string_lossy().to_string();
                (a_name.to_lowercase(), a_name).cmp(&(b_name.to_lowercase(), b_name))
            });

            for child in children {
                let path = child.path();
                let name = child.file_name().to_string_lossy().to_string();
                // Filter out "." and ".." just in case
                if name == "." || name == ".." {
                    continue;
                }
                let is_dir = child.file_type().map(|t| t.is_dir()).unwrap_or(false);
                let is_expanded = expanded.contains(&path);

                entries.push(ExplorerEntry {
                    path: path.clone(),
                    name,
                    is_dir,
                    depth,
                    expanded: is_expanded,
                });

                if is_dir && is_expanded {
                    visit(&path, depth + 1, entries, expanded, show_hidden);
                }
            }
        }

        let dir_fingerprint = self.compute_dir_fingerprint();

        visit(
            &self.root,
            0,
            &mut self.entries,
            &self.expanded,
            self.show_hidden,
        );

        if let Some(prev) = previous_path {
            if let Some(idx) = self.entries.iter().position(|e| e.path == prev) {
                self.selected = idx;
            } else {
                self.selected = self.selected.min(self.entries.len().saturating_sub(1));
            }
        } else {
            self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        }

        self.ensure_selected_visible();
        self.dir_fingerprint = dir_fingerprint;
        self.last_fs_poll = Some(Instant::now());
    }

    fn visit_filtered(
        &self,
        dir: &Path,
        depth: usize,
        entries: &mut Vec<ExplorerEntry>,
        direct_matches: &mut Vec<PathBuf>,
        watched_dirs: &mut HashSet<PathBuf>,
        visited: &mut usize,
    ) -> bool {
        if *visited >= MAX_FILTER_ENTRIES || depth > MAX_FILTER_DEPTH {
            return false;
        }
        let Ok(read_dir) = fs::read_dir(dir) else {
            return false;
        };
        watched_dirs.insert(dir.to_path_buf());

        let mut children = Vec::new();
        for child_res in read_dir {
            if *visited >= MAX_FILTER_ENTRIES {
                break;
            }
            let Ok(entry) = child_res else {
                continue;
            };
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str == "." || name_str == ".." {
                continue;
            }
            if !self.show_hidden && (name_str == ".git" || name_str.starts_with('.')) {
                continue;
            }
            *visited += 1;
            children.push(entry);
        }

        children.sort_by_cached_key(|entry| {
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let name = entry.file_name().to_string_lossy().to_string();
            (!is_dir, name.to_lowercase(), name)
        });

        let mut any_match = false;
        for child in children {
            let path = child.path();
            let name = child.file_name().to_string_lossy().to_string();
            let is_dir = child.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let rel = path
                .strip_prefix(&self.root)
                .unwrap_or(&path)
                .to_string_lossy();
            let self_matches = self.filter.matches(&name) || self.filter.matches(&rel);

            let mut sub_entries = Vec::new();
            let mut sub_matches = Vec::new();
            let has_descendant_match = if is_dir && depth < MAX_FILTER_DEPTH {
                self.visit_filtered(
                    &path,
                    depth + 1,
                    &mut sub_entries,
                    &mut sub_matches,
                    watched_dirs,
                    visited,
                )
            } else {
                false
            };

            if self_matches || has_descendant_match {
                any_match = true;
                entries.push(ExplorerEntry {
                    path: path.clone(),
                    name,
                    is_dir,
                    depth,
                    expanded: is_dir && has_descendant_match,
                });
                if self_matches {
                    direct_matches.push(path);
                }
                entries.extend(sub_entries);
                direct_matches.extend(sub_matches);
            }
        }

        any_match
    }

    fn hash_dir_listing(
        hasher: &mut DefaultHasher,
        dir: &Path,
        listing: Option<&[(OsString, bool)]>,
    ) {
        dir.hash(hasher);
        match listing {
            Some(children) => {
                true.hash(hasher);
                children.len().hash(hasher);
                for (name, is_dir) in children {
                    name.hash(hasher);
                    is_dir.hash(hasher);
                }
            }
            None => {
                false.hash(hasher);
            }
        }
    }

    fn compute_dir_fingerprint(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.show_hidden.hash(&mut hasher);
        let has_query = self.filter.has_query();
        has_query.hash(&mut hasher);
        if has_query {
            self.filter.query().hash(&mut hasher);
        }

        let watch_set = if has_query {
            &self.filtered_watched_dirs
        } else {
            &self.expanded
        };

        let mut dirs: Vec<&Path> = Vec::with_capacity(1 + watch_set.len());
        dirs.push(&self.root);
        let mut watched_sorted: Vec<&PathBuf> = watch_set.iter().collect();
        watched_sorted.sort();
        for dir in watched_sorted {
            if dir != &self.root {
                dirs.push(dir.as_path());
            }
        }

        for dir in dirs {
            match fs::read_dir(dir) {
                Ok(read_dir) => {
                    let mut children: Vec<(OsString, bool)> = read_dir
                        .filter_map(|e| e.ok())
                        .filter(|e| {
                            let name = e.file_name();
                            let name_str = name.to_string_lossy();
                            if name_str == "." || name_str == ".." {
                                return false;
                            }
                            self.show_hidden || !name_str.starts_with('.')
                        })
                        .map(|e| {
                            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                            (e.file_name(), is_dir)
                        })
                        .collect();
                    children.sort();
                    Self::hash_dir_listing(&mut hasher, dir, Some(&children));
                }
                Err(_) => {
                    Self::hash_dir_listing(&mut hasher, dir, None);
                }
            }
        }

        hasher.finish()
    }

    /// Immediately checks `root` and expanded subdirectories for filesystem changes
    /// when Explorer is visible and no modal prompt is open.
    /// Returns `true` if changes were detected and `refresh()` ran.
    pub fn poll_fs_changes_now(&mut self) -> bool {
        if !self.visible || self.prompt.is_some() {
            return false;
        }
        let fp = self.compute_dir_fingerprint();
        if fp != self.dir_fingerprint {
            self.refresh();
            return true;
        }
        self.last_fs_poll = Some(Instant::now());
        false
    }

    /// Throttled wrapper around [`Self::poll_fs_changes_now`], skipping directory reads
    /// if fewer than `min_interval` has elapsed since the previous check.
    pub fn poll_fs_changes(&mut self, min_interval: Duration) -> bool {
        if !self.visible || self.prompt.is_some() {
            return false;
        }
        if self
            .last_fs_poll
            .is_some_and(|last| last.elapsed() < min_interval)
        {
            return false;
        }
        self.poll_fs_changes_now()
    }

    /// Returns how long to wait before the next throttled filesystem poll is due.
    pub fn time_until_next_fs_poll(&self, min_interval: Duration) -> Duration {
        self.last_fs_poll
            .map_or(Duration::ZERO, |t| min_interval.saturating_sub(t.elapsed()))
    }

    pub fn set_viewport_height(&mut self, height: usize) {
        self.viewport_height = height;
        self.ensure_selected_visible();
    }

    pub fn ensure_selected_visible(&mut self) {
        if self.entries.is_empty() {
            self.scroll_top = 0;
            return;
        }
        if self.selected < self.scroll_top {
            self.scroll_top = self.selected;
        } else if self.selected >= self.scroll_top + self.viewport_height {
            self.scroll_top = self
                .selected
                .saturating_sub(self.viewport_height.saturating_sub(1));
        }
    }

    pub fn move_down(&mut self, count: usize) {
        if self.entries.is_empty() {
            return;
        }
        self.selected = (self.selected + count).min(self.entries.len() - 1);
        self.ensure_selected_visible();
    }

    pub fn move_up(&mut self, count: usize) {
        self.selected = self.selected.saturating_sub(count);
        self.ensure_selected_visible();
    }

    pub fn jump_top(&mut self) {
        self.selected = 0;
        self.ensure_selected_visible();
    }

    pub fn jump_bottom(&mut self) {
        if !self.entries.is_empty() {
            self.selected = self.entries.len() - 1;
        }
        self.ensure_selected_visible();
    }

    pub fn half_page(&mut self, down: bool) {
        let half = self.viewport_height / 2;
        if down {
            self.move_down(half.max(1));
        } else {
            self.move_up(half.max(1));
        }
    }

    pub fn selected_entry(&self) -> Option<&ExplorerEntry> {
        self.entries.get(self.selected)
    }

    pub fn start_create(&mut self) {
        if let Some(entry) = self.selected_entry() {
            let parent = if entry.is_dir {
                entry.path.clone()
            } else {
                entry
                    .path
                    .parent()
                    .unwrap_or(std::path::Path::new(""))
                    .to_path_buf()
            };
            self.prompt = Some(ExplorerPrompt {
                kind: ExplorerPromptKind::Create { parent_dir: parent },
                prompt: crate::prompt::PromptState::new(),
            });
        } else {
            self.prompt = Some(ExplorerPrompt {
                kind: ExplorerPromptKind::Create {
                    parent_dir: self.root.clone(),
                },
                prompt: crate::prompt::PromptState::new(),
            });
        }
    }

    pub fn start_rename(&mut self) {
        if let Some(entry) = self.selected_entry() {
            let mut p = crate::prompt::PromptState::new();
            if let Some(name) = entry.path.file_name() {
                p.open(&name.to_string_lossy());
            }
            self.prompt = Some(ExplorerPrompt {
                kind: ExplorerPromptKind::Rename {
                    target: entry.path.clone(),
                    is_dir: entry.is_dir,
                },
                prompt: p,
            });
        }
    }

    pub fn start_delete(&mut self) {
        if let Some(entry) = self.selected_entry() {
            let name = entry
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            self.prompt = Some(ExplorerPrompt {
                kind: ExplorerPromptKind::Delete {
                    target: entry.path.clone(),
                    name,
                    is_dir: entry.is_dir,
                },
                prompt: crate::prompt::PromptState::new(),
            });
        }
    }

    pub fn toggle_expand_selected(&mut self) -> bool {
        if self.filter.has_query() {
            return self.selected_entry().is_some_and(|e| e.is_dir);
        }
        if let Some(entry) = self.selected_entry().filter(|e| e.is_dir) {
            let path = entry.path.clone();
            if self.expanded.contains(&path) {
                self.expanded.remove(&path);
            } else {
                self.expanded.insert(path);
            }
            self.refresh();
            return true;
        }
        false
    }

    pub fn collapse_or_parent(&mut self) {
        if let Some(entry) = self.selected_entry() {
            if entry.is_dir && entry.expanded && !self.filter.has_query() {
                let path = entry.path.clone();
                self.expanded.remove(&path);
                self.refresh();
            } else {
                let parent = entry.path.parent().map(|p| p.to_path_buf());
                if let Some(parent) = parent {
                    if parent != self.root && parent.starts_with(&self.root) {
                        self.select_path(&parent);
                    } else if parent == self.root {
                        self.select_path(&parent); // Handle root case
                    }
                }
            }
        }
    }

    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.refresh();
    }

    pub fn select_path(&mut self, path: &Path) {
        if let Some(idx) = self.entries.iter().position(|e| e.path == path) {
            self.selected = idx;
            self.ensure_selected_visible();
        }
    }

    pub fn target_parent_dir(&self) -> PathBuf {
        if let Some(entry) = self.selected_entry() {
            if entry.is_dir {
                entry.path.clone()
            } else {
                entry.path.parent().unwrap_or(&self.root).to_path_buf()
            }
        } else {
            self.root.clone()
        }
    }

    pub fn yank_selected(&mut self) -> Option<PathBuf> {
        let entry = self.selected_entry()?;
        let path = entry.path.clone();
        self.clipboard = Some(ExplorerClipboard {
            path: path.clone(),
            is_dir: entry.is_dir,
            cut: false,
        });
        Some(path)
    }

    pub fn cut_selected(&mut self) -> Option<PathBuf> {
        let entry = self.selected_entry()?;
        let path = entry.path.clone();
        self.clipboard = Some(ExplorerClipboard {
            path: path.clone(),
            is_dir: entry.is_dir,
            cut: true,
        });
        Some(path)
    }

    pub fn selected_relative_path(&self) -> Option<String> {
        let entry = self.selected_entry()?;
        let rel = entry.path.strip_prefix(&self.root).unwrap_or(&entry.path);
        let mut parts: Vec<String> = Vec::new();
        for comp in rel.components() {
            parts.push(comp.as_os_str().to_string_lossy().into_owned());
        }
        Some(parts.join("/"))
    }

    fn expand_ancestors_within_root(&mut self, dir: &Path) {
        let mut curr = Some(dir);
        while let Some(p) = curr {
            if p == self.root || p.starts_with(&self.root) {
                self.expanded.insert(p.to_path_buf());
            }
            if p == self.root {
                break;
            }
            curr = p.parent();
        }
    }

    fn rewrite_expanded_prefix(&mut self, old_path: &Path, new_path: &Path) {
        let mut new_expanded = HashSet::new();
        for p in self.expanded.drain() {
            if p == old_path {
                new_expanded.insert(new_path.to_path_buf());
            } else if let Ok(stripped) = p.strip_prefix(old_path) {
                new_expanded.insert(new_path.join(stripped));
            } else {
                new_expanded.insert(p);
            }
        }
        self.expanded = new_expanded;
    }

    fn path_occupied(path: &Path) -> bool {
        path.exists() || fs::symlink_metadata(path).is_ok()
    }

    fn next_copy_path(dest_dir: &Path, file_name: &std::ffi::OsStr, is_dir: bool) -> PathBuf {
        let candidate = dest_dir.join(file_name);
        if !Self::path_occupied(&candidate) {
            return candidate;
        }
        let name_str = file_name.to_string_lossy();
        let (stem, ext) = if is_dir {
            (name_str.as_ref(), None)
        } else {
            let p = Path::new(file_name);
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| name_str.clone().into_owned());
            let ext = p.extension().map(|e| e.to_string_lossy().into_owned());
            return Self::find_free_copy_name(dest_dir, &stem, ext.as_deref());
        };
        Self::find_free_copy_name(dest_dir, stem, ext)
    }

    fn find_free_copy_name(dest_dir: &Path, stem: &str, ext: Option<&str>) -> PathBuf {
        let mut n = 1usize;
        loop {
            let name = match (n, ext) {
                (1, Some(e)) => format!("{stem} copy.{e}"),
                (1, None) => format!("{stem} copy"),
                (k, Some(e)) => format!("{stem} copy {k}.{e}"),
                (k, None) => format!("{stem} copy {k}"),
            };
            let candidate = dest_dir.join(name);
            if !Self::path_occupied(&candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    fn copy_file_exclusive(src: &Path, dest: &Path) -> Result<(), String> {
        let mut src_file = fs::File::open(src).map_err(|e| e.to_string())?;
        let perms = src_file.metadata().ok().map(|m| m.permissions());
        let mut dest_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .map_err(|e| e.to_string())?;
        if let Err(err) = std::io::copy(&mut src_file, &mut dest_file) {
            drop(dest_file);
            let _ = fs::remove_file(dest);
            return Err(err.to_string());
        }
        if let Some(perms) = perms {
            let _ = fs::set_permissions(dest, perms);
        }
        Ok(())
    }

    fn copy_dir_recursive(src: &Path, dest: &Path, depth: usize) -> Result<(), String> {
        if depth > MAX_COPY_DEPTH {
            return Err("Directory nesting exceeds copy depth limit".into());
        }
        fs::create_dir(dest).map_err(|e| e.to_string())?;
        let result = (|| -> Result<(), String> {
            let entries = fs::read_dir(src).map_err(|e| e.to_string())?;
            for entry in entries {
                let entry = entry.map_err(|e| e.to_string())?;
                let child_src = entry.path();
                let meta = fs::symlink_metadata(&child_src).map_err(|e| e.to_string())?;
                let ft = meta.file_type();
                if ft.is_symlink() {
                    continue;
                }
                let child_dest = dest.join(entry.file_name());
                if ft.is_dir() {
                    Self::copy_dir_recursive(&child_src, &child_dest, depth + 1)?;
                } else if ft.is_file() {
                    Self::copy_file_exclusive(&child_src, &child_dest)?;
                }
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(dest);
        }
        result
    }

    fn copy_for_move_recursive(src: &Path, dest: &Path, depth: usize) -> Result<(), String> {
        if depth > MAX_COPY_DEPTH {
            return Err("Directory nesting exceeds copy depth limit".into());
        }
        let meta = fs::symlink_metadata(src).map_err(|e| e.to_string())?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            #[cfg(unix)]
            {
                let link_target = fs::read_link(src).map_err(|e| e.to_string())?;
                std::os::unix::fs::symlink(&link_target, dest).map_err(|e| e.to_string())?;
                return Ok(());
            }
            #[cfg(not(unix))]
            {
                return Err("Cross-device move of symlinks is unsupported".into());
            }
        }
        if ft.is_file() {
            return Self::copy_file_exclusive(src, dest);
        }
        if ft.is_dir() {
            fs::create_dir(dest).map_err(|e| e.to_string())?;
            let result = (|| -> Result<(), String> {
                let entries = fs::read_dir(src).map_err(|e| e.to_string())?;
                for entry in entries {
                    let entry = entry.map_err(|e| e.to_string())?;
                    let child_src = entry.path();
                    let child_dest = dest.join(entry.file_name());
                    Self::copy_for_move_recursive(&child_src, &child_dest, depth + 1)?;
                }
                Ok(())
            })();
            if result.is_err() {
                let _ = fs::remove_dir_all(dest);
            }
            return result;
        }
        Err("Unsupported special file in cross-device move".into())
    }

    pub fn paste(&mut self) -> Result<ExplorerPasteOutcome, String> {
        let clip = self.clipboard.clone().ok_or("Clipboard is empty")?;
        if !clip.path.exists() {
            self.clipboard = None;
            return Err("Source path no longer exists".into());
        }

        let dest_dir = self.target_parent_dir();
        if clip.is_dir {
            let same_or_descendant = match (clip.path.canonicalize(), dest_dir.canonicalize()) {
                (Ok(src_canon), Ok(dest_canon)) => {
                    dest_canon == src_canon || dest_canon.starts_with(&src_canon)
                }
                _ => dest_dir == clip.path || dest_dir.starts_with(&clip.path),
            };
            if same_or_descendant {
                return Err("Cannot copy/move directory into itself".into());
            }
        }

        let file_name = clip.path.file_name().ok_or("Source has no file name")?;

        if !clip.cut {
            let dest_path = Self::next_copy_path(&dest_dir, file_name, clip.is_dir);
            if clip.is_dir {
                Self::copy_dir_recursive(&clip.path, &dest_path, 0)?;
            } else {
                Self::copy_file_exclusive(&clip.path, &dest_path)?;
            }
            self.expand_ancestors_within_root(&dest_dir);
            self.refresh();
            self.select_path(&dest_path);
            Ok(ExplorerPasteOutcome::Copied {
                src: clip.path,
                dest: dest_path,
            })
        } else {
            let dest_path = dest_dir.join(file_name);
            if dest_path == clip.path {
                self.clipboard = None;
                return Ok(ExplorerPasteOutcome::NoopSamePath(dest_path));
            }
            let is_src_symlink = fs::symlink_metadata(&clip.path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false);
            let src_canon = if is_src_symlink {
                None
            } else {
                fs::canonicalize(&clip.path).ok()
            };

            let moved_via_hard_link = if !clip.is_dir && !is_src_symlink {
                match fs::hard_link(&clip.path, &dest_path) {
                    Ok(()) => {
                        fs::remove_file(&clip.path).map_err(|e| e.to_string())?;
                        true
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                        return Err("Destination already exists".into());
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::CrossesDevices => {
                        Self::copy_for_move_recursive(&clip.path, &dest_path, 0)?;
                        fs::remove_file(&clip.path).map_err(|e| e.to_string())?;
                        true
                    }
                    Err(_) => false,
                }
            } else {
                false
            };

            if !moved_via_hard_link {
                if Self::path_occupied(&dest_path) {
                    return Err("Destination already exists".into());
                }
                if let Err(err) = fs::rename(&clip.path, &dest_path) {
                    if err.kind() == std::io::ErrorKind::CrossesDevices {
                        Self::copy_for_move_recursive(&clip.path, &dest_path, 0)?;
                        if clip.is_dir && !is_src_symlink {
                            fs::remove_dir_all(&clip.path).map_err(|e| e.to_string())?;
                        } else {
                            fs::remove_file(&clip.path).map_err(|e| e.to_string())?;
                        }
                    } else {
                        return Err(err.to_string());
                    }
                }
            }

            self.clipboard = None;
            if clip.is_dir {
                self.rewrite_expanded_prefix(&clip.path, &dest_path);
            }
            self.expand_ancestors_within_root(&dest_dir);
            self.refresh();
            self.select_path(&dest_path);
            Ok(ExplorerPasteOutcome::Moved {
                src: clip.path,
                src_canon,
                dest: dest_path,
                is_dir: clip.is_dir,
            })
        }
    }

    pub fn open_create_prompt(&mut self) {
        let parent_dir = self.target_parent_dir();
        let mut prompt = PromptState::new();
        prompt.open("");
        self.prompt = Some(ExplorerPrompt {
            kind: ExplorerPromptKind::Create { parent_dir },
            prompt,
        });
    }

    pub fn open_rename_prompt(&mut self) -> bool {
        if let Some(entry) = self.selected_entry() {
            let target = entry.path.clone();
            let is_dir = entry.is_dir;
            let mut prompt = PromptState::new();
            prompt.open(&entry.name);
            self.prompt = Some(ExplorerPrompt {
                kind: ExplorerPromptKind::Rename { target, is_dir },
                prompt,
            });
            true
        } else {
            false
        }
    }

    pub fn open_delete_prompt(&mut self) -> bool {
        if let Some(entry) = self.selected_entry() {
            let target = entry.path.clone();
            let name = entry.name.clone();
            let is_dir = entry.is_dir;
            let mut prompt = PromptState::new();
            prompt.open("");
            self.prompt = Some(ExplorerPrompt {
                kind: ExplorerPromptKind::Delete {
                    target,
                    name,
                    is_dir,
                },
                prompt,
            });
            true
        } else {
            false
        }
    }

    pub fn cancel_prompt(&mut self) {
        self.prompt = None;
    }

    fn validate_name(name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Name cannot be empty".into());
        }
        if name == "." || name == ".." {
            return Err("Invalid name".into());
        }
        if name.contains('\0') {
            return Err("Name cannot contain NUL bytes".into());
        }
        if name.starts_with('/') || name.starts_with('\\') {
            return Err("Name cannot start with a slash".into());
        }
        let p = Path::new(name);
        for comp in p.components() {
            match comp {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err("Invalid path component".into());
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn confirm_create(&mut self) -> Result<PathBuf, String> {
        let prompt = self.prompt.take().ok_or("No prompt active")?;
        let ExplorerPromptKind::Create { parent_dir } = prompt.kind else {
            return Err("Not a create prompt".into());
        };

        let input = prompt.prompt.input().to_string();
        let input = input.trim();
        Self::validate_name(input)?;

        let is_dir = input.ends_with('/') || input.ends_with('\\');
        let new_path = parent_dir.join(input);

        if new_path.exists() {
            return Err("Path already exists".into());
        }

        if is_dir {
            fs::create_dir_all(&new_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = new_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&new_path)
                .map_err(|e| e.to_string())?;
        }

        // Expand intermediate dirs
        let mut curr = new_path.parent();
        while let Some(p) = curr {
            if p == self.root || p.starts_with(&self.root) {
                self.expanded.insert(p.to_path_buf());
            }
            if p == self.root {
                break;
            }
            curr = p.parent();
        }

        self.refresh();
        self.select_path(&new_path);
        Ok(new_path)
    }

    pub fn confirm_rename(&mut self) -> Result<(PathBuf, Option<PathBuf>, PathBuf), String> {
        let prompt = self.prompt.take().ok_or("No prompt active")?;
        let ExplorerPromptKind::Rename { target, is_dir } = prompt.kind else {
            return Err("Not a rename prompt".into());
        };

        let input = prompt.prompt.input().to_string();
        let input = input.trim();
        Self::validate_name(input)?;

        if input.contains('/') || input.contains('\\') {
            return Err("Rename cannot contain slashes".into());
        }

        let parent = target.parent().unwrap_or(&self.root);
        let new_path = parent.join(input);

        if new_path != target && new_path.exists() {
            return Err("Destination already exists".into());
        }

        let is_src_symlink = fs::symlink_metadata(&target)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let src_canon = if is_src_symlink {
            None
        } else {
            fs::canonicalize(&target).ok()
        };
        fs::rename(&target, &new_path).map_err(|e| e.to_string())?;

        if is_dir {
            self.rewrite_expanded_prefix(&target, &new_path);
        }

        self.refresh();
        self.select_path(&new_path);
        Ok((target, src_canon, new_path))
    }

    pub fn confirm_delete(&mut self) -> Result<PathBuf, String> {
        let prompt = self.prompt.take().ok_or("No prompt active")?;
        let ExplorerPromptKind::Delete { target, is_dir, .. } = prompt.kind else {
            return Err("Not a delete prompt".into());
        };

        if is_dir {
            fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
            // Remove target and subdirectories from expanded
            self.expanded
                .retain(|p| !(p == &target || p.starts_with(&target)));
        } else {
            fs::remove_file(&target).map_err(|e| e.to_string())?;
        }

        self.refresh();
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;

    fn setup_test_dir(name: &str) -> PathBuf {
        let mut path = env::temp_dir();
        path.push(format!("vix_explorer_test_{}", name));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn test_sorting_and_hidden() {
        let root = setup_test_dir("sorting");
        fs::create_dir(root.join("B_dir")).unwrap();
        fs::create_dir(root.join("a_dir")).unwrap();
        fs::File::create(root.join("Z_file")).unwrap();
        fs::File::create(root.join("y_file")).unwrap();
        fs::File::create(root.join(".hidden")).unwrap();

        let mut state = ExplorerState::new(root.clone());
        assert_eq!(state.entries.len(), 4);
        assert_eq!(state.entries[0].name, "a_dir");
        assert_eq!(state.entries[1].name, "B_dir");
        assert_eq!(state.entries[2].name, "y_file");
        assert_eq!(state.entries[3].name, "Z_file");

        state.toggle_hidden();
        assert_eq!(state.entries.len(), 5);
        // Exact order: a_dir, B_dir, .hidden, y_file, Z_file
        assert_eq!(state.entries[0].name, "a_dir");
        assert_eq!(state.entries[1].name, "B_dir");
        assert_eq!(state.entries[2].name, ".hidden");
        assert_eq!(state.entries[3].name, "y_file");
        assert_eq!(state.entries[4].name, "Z_file");
    }

    #[test]
    fn test_expand_collapse_and_movement() {
        let root = setup_test_dir("expand");
        fs::create_dir(root.join("dir1")).unwrap();
        fs::File::create(root.join("dir1").join("file1")).unwrap();
        fs::File::create(root.join("file2")).unwrap();

        let mut state = ExplorerState::new(root.clone());
        assert_eq!(state.entries.len(), 2);

        // Select dir1
        state.selected = 0;
        assert!(state.toggle_expand_selected());
        assert_eq!(state.entries.len(), 3);
        assert_eq!(state.entries[1].name, "file1");
        assert_eq!(state.entries[1].depth, 1);

        // Move down to file1
        state.move_down(1);
        assert_eq!(state.selected, 1);

        // Collapse or parent from file1 -> jumps to dir1
        state.collapse_or_parent();
        assert_eq!(state.selected, 0);

        // Collapse or parent from dir1 -> collapses dir1
        state.collapse_or_parent();
        assert_eq!(state.entries.len(), 2);
        assert!(!state.expanded.contains(&root.join("dir1")));
    }

    #[test]
    fn test_create_rename_delete() {
        let root = setup_test_dir("crud");
        let mut state = ExplorerState::new(root.clone());

        // Create file
        state.open_create_prompt();
        state.prompt.as_mut().unwrap().prompt.open("test.txt");
        let path = state.confirm_create().unwrap();
        assert!(path.exists());
        assert!(path.is_file());

        // Create nested dir
        state.open_create_prompt();
        state.prompt.as_mut().unwrap().prompt.open("nested/dir/");
        let path = state.confirm_create().unwrap();
        assert!(path.exists());
        assert!(path.is_dir());

        // Rename file
        state.select_path(&root.join("test.txt"));
        state.open_rename_prompt();
        state.prompt.as_mut().unwrap().prompt.open("renamed.txt");
        let (_, _, new_path) = state.confirm_rename().unwrap();
        assert!(new_path.exists());
        assert_eq!(new_path.file_name().unwrap(), "renamed.txt");

        // Delete file
        state.select_path(&root.join("renamed.txt"));
        state.open_delete_prompt();
        state.confirm_delete().unwrap();
        assert!(!root.join("renamed.txt").exists());
    }

    #[test]
    fn test_path_validation() {
        assert!(ExplorerState::validate_name("").is_err());
        assert!(ExplorerState::validate_name(".").is_err());
        assert!(ExplorerState::validate_name("..").is_err());
        assert!(ExplorerState::validate_name("../test").is_err());
        assert!(ExplorerState::validate_name("/etc/passwd").is_err());
        assert!(ExplorerState::validate_name("test\0").is_err());
        assert!(ExplorerState::validate_name("valid/path").is_ok());
    }

    #[test]
    fn test_scroll_clamping_and_movements() {
        let root = setup_test_dir("scroll_clamping");
        for i in 0..10 {
            fs::File::create(root.join(format!("file_{:02}.txt", i))).unwrap();
        }

        let mut state = ExplorerState::new(root.clone());
        assert_eq!(state.entries.len(), 10);
        state.set_viewport_height(3);

        // move_down
        state.move_down(1);
        assert_eq!(state.selected, 1);
        assert_eq!(state.scroll_top, 0);

        state.move_down(2); // 3
        assert_eq!(state.selected, 3);
        assert_eq!(state.scroll_top, 1); // viewport is 3, selected is 3, 3 - 3 + 1 = 1

        state.jump_bottom();
        assert_eq!(state.selected, 9);
        assert_eq!(state.scroll_top, 7); // 9 - 3 + 1 = 7

        state.jump_top();
        assert_eq!(state.selected, 0);
        assert_eq!(state.scroll_top, 0);

        state.half_page(true); // viewport 3 / 2 = 1
        assert_eq!(state.selected, 1);
        assert_eq!(state.scroll_top, 0);

        state.half_page(false);
        assert_eq!(state.selected, 0);
        assert_eq!(state.scroll_top, 0);

        state.set_viewport_height(4); // half = 2
        state.half_page(true);
        assert_eq!(state.selected, 2);
        assert_eq!(state.scroll_top, 0);

        state.move_up(1);
        assert_eq!(state.selected, 1);
        assert_eq!(state.scroll_top, 0);
    }

    #[test]
    fn test_collision_errors_create_rename() {
        let root = setup_test_dir("collision");
        fs::File::create(root.join("file1.txt")).unwrap();
        fs::write(root.join("file2.txt"), b"content2").unwrap();

        let mut state = ExplorerState::new(root.clone());

        // Create collision
        state.open_create_prompt();
        state.prompt.as_mut().unwrap().prompt.open("file1.txt");
        let res = state.confirm_create();
        assert!(res.is_err());
        assert_eq!(res.unwrap_err(), "Path already exists");

        // Rename collision
        state.select_path(&root.join("file1.txt"));
        state.open_rename_prompt();
        state.prompt.as_mut().unwrap().prompt.open("file2.txt");
        let res = state.confirm_rename();
        assert!(res.is_err());
        assert_eq!(res.unwrap_err(), "Destination already exists");
        assert_eq!(fs::read(root.join("file2.txt")).unwrap(), b"content2"); // Not clobbered
    }

    #[test]
    fn test_renaming_expanded_directory() {
        let root = setup_test_dir("rename_expanded");
        fs::create_dir(root.join("dir1")).unwrap();
        fs::create_dir(root.join("dir1").join("dir2")).unwrap();
        fs::File::create(root.join("dir1").join("dir2").join("file.txt")).unwrap();

        let mut state = ExplorerState::new(root.clone());
        state.select_path(&root.join("dir1"));
        state.toggle_expand_selected();
        state.select_path(&root.join("dir1").join("dir2"));
        state.toggle_expand_selected();

        assert!(state.expanded.contains(&root.join("dir1")));
        assert!(state.expanded.contains(&root.join("dir1").join("dir2")));

        state.select_path(&root.join("dir1"));
        state.open_rename_prompt();
        state.prompt.as_mut().unwrap().prompt.open("dir_renamed");
        state.confirm_rename().unwrap();

        assert!(!state.expanded.contains(&root.join("dir1")));
        assert!(state.expanded.contains(&root.join("dir_renamed")));
        assert!(
            state
                .expanded
                .contains(&root.join("dir_renamed").join("dir2"))
        );

        // Assert nested file is visible
        let file_entry = state.entries.iter().find(|e| e.name == "file.txt");
        assert!(file_entry.is_some());
        assert_eq!(
            file_entry.unwrap().path,
            root.join("dir_renamed").join("dir2").join("file.txt")
        );
    }

    #[test]
    fn test_deleting_recursive_directory() {
        let root = setup_test_dir("delete_recursive");
        fs::create_dir(root.join("dir1")).unwrap();
        fs::create_dir(root.join("dir1").join("dir2")).unwrap();
        fs::File::create(root.join("dir1").join("dir2").join("file.txt")).unwrap();

        let mut state = ExplorerState::new(root.clone());
        state.select_path(&root.join("dir1"));
        state.toggle_expand_selected();
        state.select_path(&root.join("dir1").join("dir2"));
        state.toggle_expand_selected();

        state.select_path(&root.join("dir1"));
        state.open_delete_prompt();
        state.confirm_delete().unwrap();

        assert!(!root.join("dir1").exists());
        assert!(!state.expanded.contains(&root.join("dir1")));
        assert!(!state.expanded.contains(&root.join("dir1").join("dir2")));
        assert!(
            !state
                .entries
                .iter()
                .any(|e| e.name == "dir1" || e.name == "dir2" || e.name == "file.txt")
        );
    }

    #[test]
    fn explorer_auto_refreshes_when_file_created_or_deleted_on_disk_while_visible() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);

        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "vix_explorer_auto_refresh_{}_{}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let _guard = TempDirGuard(root.clone());
        fs::create_dir(root.join("src")).unwrap();
        fs::File::create(root.join("keep.rs")).unwrap();
        fs::File::create(root.join("src").join("lib.rs")).unwrap();

        let mut state = ExplorerState::new(root.clone());
        state.visible = true;
        state.select_path(&root.join("src"));
        state.toggle_expand_selected();
        state.select_path(&root.join("keep.rs"));
        assert_eq!(state.selected_entry().unwrap().name, "keep.rs");

        // No change yet
        assert!(!state.poll_fs_changes_now());

        // Create file in root -> detected and preserves selection
        let new_root_file = root.join("new_from_term.rs");
        fs::File::create(&new_root_file).unwrap();
        assert!(state.poll_fs_changes_now());
        assert!(state.entries.iter().any(|e| e.path == new_root_file));
        assert_eq!(state.selected_entry().unwrap().name, "keep.rs");

        // Create file in expanded subdir src/ -> detected and preserves selection
        let new_sub_file = root.join("src").join("nested_from_term.rs");
        fs::File::create(&new_sub_file).unwrap();
        assert!(state.poll_fs_changes_now());
        assert!(state.entries.iter().any(|e| e.path == new_sub_file));
        assert_eq!(state.selected_entry().unwrap().name, "keep.rs");

        // Delete file -> detected and removed
        fs::remove_file(&new_sub_file).unwrap();
        assert!(state.poll_fs_changes_now());
        assert!(!state.entries.iter().any(|e| e.path == new_sub_file));

        // While prompt is open -> returns false and does not refresh
        fs::File::create(root.join("while_prompt.rs")).unwrap();
        state.open_create_prompt();
        assert!(!state.poll_fs_changes_now());
        assert!(!state.entries.iter().any(|e| e.name == "while_prompt.rs"));
        state.cancel_prompt();

        // While hidden -> returns false and does not refresh
        state.visible = false;
        assert!(!state.poll_fs_changes_now());
        assert!(!state.entries.iter().any(|e| e.name == "while_prompt.rs"));

        // Once visible again -> picks up the pending change
        state.visible = true;
        assert!(state.poll_fs_changes_now());
        assert!(state.entries.iter().any(|e| e.name == "while_prompt.rs"));

        // Throttled wrapper skips a second check before min_interval elapses
        let throttled_file = root.join("throttled.rs");
        fs::File::create(&throttled_file).unwrap();
        assert!(!state.poll_fs_changes(Duration::from_secs(60)));
        assert!(!state.entries.iter().any(|e| e.path == throttled_file));

        // Resetting last_fs_poll to None lets app.poll_terminals() pick up the change
        let mut app = crate::app::AppState::new(
            crate::buffer::Buffer::empty(),
            &crate::config::Config::default(),
        );
        app.explorer = state;
        app.explorer.last_fs_poll = None;
        assert!(app.poll_terminals());
        assert!(
            app.explorer
                .entries
                .iter()
                .any(|e| e.path == throttled_file)
        );
    }

    #[test]
    fn explorer_copy_paste_file_and_dir_with_collision_naming_and_self_guard() {
        let root = setup_test_dir("copy_paste_collision");
        fs::write(root.join("alpha.rs"), b"fn alpha() {}").unwrap();
        fs::write(root.join(".env"), b"SECRET=1").unwrap();
        fs::create_dir_all(root.join("pkg").join("sub")).unwrap();
        fs::write(root.join("pkg").join("mod.rs"), b"pub mod sub;").unwrap();
        fs::write(root.join("pkg").join("sub").join("leaf.rs"), b"// leaf").unwrap();
        fs::create_dir(root.join("dest")).unwrap();

        #[cfg(unix)]
        {
            let _ =
                std::os::unix::fs::symlink(root.join("alpha.rs"), root.join("pkg").join("link.rs"));
        }

        let mut state = ExplorerState::new(root.clone());

        // Copy alpha.rs and paste twice in same dir -> alpha copy.rs, alpha copy 2.rs
        state.select_path(&root.join("alpha.rs"));
        assert_eq!(state.yank_selected(), Some(root.join("alpha.rs")));
        let first = state.paste().unwrap();
        assert_eq!(
            first,
            ExplorerPasteOutcome::Copied {
                src: root.join("alpha.rs"),
                dest: root.join("alpha copy.rs"),
            }
        );
        assert_eq!(fs::read(root.join("alpha.rs")).unwrap(), b"fn alpha() {}");
        assert_eq!(
            fs::read(root.join("alpha copy.rs")).unwrap(),
            b"fn alpha() {}"
        );

        // Clipboard remains intact for repeated paste
        assert!(state.clipboard.is_some());
        state.select_path(&root.join("alpha.rs"));
        let second = state.paste().unwrap();
        assert_eq!(
            second,
            ExplorerPasteOutcome::Copied {
                src: root.join("alpha.rs"),
                dest: root.join("alpha copy 2.rs"),
            }
        );
        assert_eq!(
            fs::read(root.join("alpha copy 2.rs")).unwrap(),
            b"fn alpha() {}"
        );

        // Dangling symlink at `alpha copy.rs` must not be overwritten; advances to `alpha copy 2.rs`
        #[cfg(unix)]
        {
            fs::remove_file(root.join("alpha copy.rs")).unwrap();
            fs::remove_file(root.join("alpha copy 2.rs")).unwrap();
            std::os::unix::fs::symlink(
                root.join("nonexistent_target.rs"),
                root.join("alpha copy.rs"),
            )
            .unwrap();
            state.select_path(&root.join("alpha.rs"));
            let dangling_skip = state.paste().unwrap();
            assert_eq!(
                dangling_skip,
                ExplorerPasteOutcome::Copied {
                    src: root.join("alpha.rs"),
                    dest: root.join("alpha copy 2.rs"),
                }
            );
            assert!(fs::symlink_metadata(root.join("alpha copy.rs")).is_ok());
        }

        // Dotfile collision naming: .env -> .env copy
        state.toggle_hidden();
        state.select_path(&root.join(".env"));
        assert_eq!(state.yank_selected(), Some(root.join(".env")));
        let dot_copy = state.paste().unwrap();
        assert_eq!(
            dot_copy,
            ExplorerPasteOutcome::Copied {
                src: root.join(".env"),
                dest: root.join(".env copy"),
            }
        );

        // Copy pkg/ into dest/ -> copies nested files while skipping symlinks
        state.select_path(&root.join("pkg"));
        assert_eq!(state.yank_selected(), Some(root.join("pkg")));
        state.select_path(&root.join("dest"));
        let dir_copy = state.paste().unwrap();
        assert_eq!(
            dir_copy,
            ExplorerPasteOutcome::Copied {
                src: root.join("pkg"),
                dest: root.join("dest").join("pkg"),
            }
        );
        assert_eq!(
            fs::read(root.join("dest").join("pkg").join("mod.rs")).unwrap(),
            b"pub mod sub;"
        );
        assert_eq!(
            fs::read(root.join("dest").join("pkg").join("sub").join("leaf.rs")).unwrap(),
            b"// leaf"
        );
        #[cfg(unix)]
        {
            assert!(!root.join("dest").join("pkg").join("link.rs").exists());
        }

        // Self-copy guards: copy pkg/ into pkg/ or pkg/sub/ -> error
        state.select_path(&root.join("pkg"));
        assert_eq!(state.yank_selected(), Some(root.join("pkg")));
        assert_eq!(
            state.paste().unwrap_err(),
            "Cannot copy/move directory into itself"
        );
        state.toggle_expand_selected();
        state.select_path(&root.join("pkg").join("sub"));
        assert_eq!(
            state.paste().unwrap_err(),
            "Cannot copy/move directory into itself"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn moving_or_renaming_symlink_returns_none_src_canon_and_preserves_target_buffer() {
        let root = setup_test_dir("symlink_move_rename");
        let real_file = root.join("real.txt");
        let alias_link = root.join("alias.txt");
        let sub_dir = root.join("sub");
        fs::create_dir(&sub_dir).unwrap();
        fs::write(&real_file, b"hello").unwrap();
        std::os::unix::fs::symlink(&real_file, &alias_link).unwrap();

        let mut app = crate::app::AppState::new(
            crate::buffer::Buffer::from_file(&real_file).unwrap(),
            &crate::config::Config::default(),
        );
        app.explorer.set_root(root.clone());

        // Cut & paste symlink alias.txt into sub/
        app.explorer.select_path(&alias_link);
        app.explorer.cut_selected();
        app.explorer.select_path(&sub_dir);
        app.dispatch(crate::command::Command::ExplorerPaste);

        // Open buffer pointing to real.txt must remain untouched
        assert_eq!(app.buffer.path(), Some(real_file.as_path()));
        let moved_link = sub_dir.join("alias.txt");
        assert!(
            fs::symlink_metadata(&moved_link)
                .unwrap()
                .file_type()
                .is_symlink()
        );

        // Rename symlink sub/alias.txt -> sub/alias2.txt
        app.explorer.select_path(&moved_link);
        app.explorer.open_rename_prompt();
        app.explorer
            .prompt
            .as_mut()
            .unwrap()
            .prompt
            .open("alias2.txt");
        let (_, src_canon, new_link) = app.explorer.confirm_rename().unwrap();
        assert_eq!(src_canon, None);
        assert!(
            fs::symlink_metadata(&new_link)
                .unwrap()
                .file_type()
                .is_symlink()
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn filtered_explorer_watches_collapsed_dirs_and_preserves_expanded_set() {
        let root = setup_test_dir("filtered_watch");
        let collapsed = root.join("collapsed");
        fs::create_dir(&collapsed).unwrap();
        fs::write(collapsed.join("existing.rs"), b"fn a() {}").unwrap();

        let mut state = ExplorerState::new(root.clone());
        state.visible = true;
        assert!(state.expanded.is_empty());

        state.filter.start_editing();
        for ch in "needle".chars() {
            state.filter.prompt.push_char(ch);
        }
        state.refresh();

        // Nothing changed right after refresh -> false
        assert!(!state.poll_fs_changes_now());

        // Creating a matching file inside a collapsed dir is detected immediately
        let match_file = collapsed.join("needle.rs");
        fs::write(&match_file, b"fn needle() {}").unwrap();
        assert!(state.poll_fs_changes_now());
        assert!(state.entries.iter().any(|e| e.path == match_file));

        // toggle_expand_selected and collapse_or_parent must not mutate self.expanded while filtered
        state.select_path(&collapsed);
        assert!(state.toggle_expand_selected());
        assert!(state.expanded.is_empty());
        state.select_path(&match_file);
        state.collapse_or_parent();
        assert!(state.expanded.is_empty());
        assert_eq!(
            state.selected_entry().map(|e| e.path.as_path()),
            Some(collapsed.as_path())
        );

        let _ = fs::remove_dir_all(&root);
    }
}
