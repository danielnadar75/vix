#![allow(clippy::collapsible_if)]
#![allow(clippy::needless_range_loop)]
#![allow(clippy::unnecessary_map_or)]
use crate::layout_tree::DocId;
use crate::terminal_buf::BufferKind;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PickerBufferFilter {
    #[default]
    All,
    Files,
    Agents,
    Terminals,
}

impl PickerBufferFilter {
    pub fn cycle(self) -> Self {
        match self {
            Self::All => Self::Files,
            Self::Files => Self::Agents,
            Self::Agents => Self::Terminals,
            Self::Terminals => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Files => "Files",
            Self::Agents => "Agents",
            Self::Terminals => "Terminals",
        }
    }

    pub fn matches(self, kind: Option<BufferKind>) -> bool {
        match self {
            Self::All => true,
            Self::Files => kind == Some(BufferKind::File),
            Self::Agents => kind == Some(BufferKind::Agent),
            Self::Terminals => kind == Some(BufferKind::Terminal),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PickerKind {
    Files,
    Buffers,
    Themes,
    Languages,
    Workspaces,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerItem {
    pub label: String,
    pub path: Option<PathBuf>,
    pub doc_id: Option<DocId>,
    pub badge: String,
    pub kind_tag: Option<BufferKind>,
    pub workspace_id: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredItem {
    pub item_idx: usize,
    pub score: i32,
    pub matched_indices: Vec<usize>,
}

fn char_bonus(cand_chars: &[char], idx: usize) -> i32 {
    let mut bonus = 0;
    if idx == 0 {
        bonus += 12;
    } else {
        let prev = cand_chars[idx - 1];
        if prev == '/' || prev == '\\' || prev == '_' || prev == '-' || prev == '.' || prev == ' ' {
            bonus += 10;
        } else if cand_chars[idx].is_uppercase() && prev.is_lowercase() {
            bonus += 6;
        }
    }
    bonus
}

pub fn fuzzy_match(query: &str, candidate: &str) -> Option<(i32, Vec<usize>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }

    let cand_chars: Vec<char> = candidate.chars().collect();
    let query_chars: Vec<char> = query.chars().collect();
    let cand_len = cand_chars.len();
    let query_len = query_chars.len();

    if query_len > cand_len {
        return None;
    }

    if cand_len > 256 {
        let mut qi = 0;
        let mut indices = Vec::with_capacity(query_len);
        let mut score = -(cand_len as i32);
        let mut prev_ci = None;
        for (ci, &c) in cand_chars.iter().enumerate() {
            if qi < query_len && c.to_lowercase().eq(query_chars[qi].to_lowercase()) {
                indices.push(ci);
                score += char_bonus(&cand_chars, ci);
                if prev_ci.map_or(false, |p| p + 1 == ci) {
                    score += 15;
                }
                prev_ci = Some(ci);
                qi += 1;
                if qi == query_len {
                    break;
                }
            }
        }
        if qi == query_len {
            return Some((score, indices));
        } else {
            return None;
        }
    }

    let mut dp = vec![vec![None; cand_len]; query_len];

    for ci in 0..cand_len {
        if cand_chars[ci]
            .to_lowercase()
            .eq(query_chars[0].to_lowercase())
        {
            dp[0][ci] = Some((char_bonus(&cand_chars, ci), None));
        }
    }

    for qi in 1..query_len {
        for ci in qi..cand_len {
            if cand_chars[ci]
                .to_lowercase()
                .eq(query_chars[qi].to_lowercase())
            {
                let mut best_score = i32::MIN;
                let mut best_prev = None;

                let bonus = char_bonus(&cand_chars, ci);

                for (idx, &item) in dp[qi - 1][(qi - 1)..ci].iter().enumerate() {
                    let prev_ci = idx + (qi - 1);
                    if let Some((prev_score, _)) = item {
                        let mut transition = 0;
                        if prev_ci + 1 == ci {
                            transition = 15;
                        }
                        let total = prev_score + bonus + transition;
                        if total > best_score {
                            best_score = total;
                            best_prev = Some(prev_ci);
                        }
                    }
                }

                if best_score != i32::MIN {
                    dp[qi][ci] = Some((best_score, best_prev));
                }
            }
        }
    }

    let mut best_final_score = i32::MIN;
    let mut best_final_ci = None;
    for (idx, &item) in dp[query_len - 1][(query_len - 1)..cand_len]
        .iter()
        .enumerate()
    {
        let ci = idx + (query_len - 1);
        if let Some((score, _)) = item {
            if score > best_final_score {
                best_final_score = score;
                best_final_ci = Some(ci);
            }
        }
    }

    if let Some(mut curr_ci) = best_final_ci {
        let mut indices = Vec::with_capacity(query_len);
        let mut curr_qi = query_len - 1;
        let score = best_final_score - (cand_len as i32);

        loop {
            indices.push(curr_ci);
            if curr_qi == 0 {
                break;
            }
            curr_ci = dp[curr_qi][curr_ci].unwrap().1.unwrap();
            curr_qi -= 1;
        }
        indices.reverse();
        return Some((score, indices));
    }

    None
}

pub fn collect_project_files(root: &Path, max_files: usize) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if files.len() >= max_files {
            break;
        }

        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut valid_entries: Vec<_> = entries.flatten().collect();
            valid_entries.sort_by_key(|a| a.file_name());

            let mut dirs_to_push = Vec::new();

            for entry in valid_entries {
                if files.len() >= max_files {
                    break;
                }

                if let Ok(ft) = entry.file_type() {
                    if ft.is_symlink() {
                        continue;
                    }

                    let path = entry.path();
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

                    if ft.is_dir() {
                        if name == ".git"
                            || name == "target"
                            || name == "node_modules"
                            || name == ".superpowers"
                        {
                            continue;
                        }
                        dirs_to_push.push(path);
                    } else if ft.is_file() {
                        if let Ok(rel) = path.strip_prefix(root) {
                            files.push(rel.to_path_buf());
                        }
                    }
                }
            }

            for d in dirs_to_push.into_iter().rev() {
                stack.push(d);
            }
        }
    }

    files.sort();
    files
}

pub struct PickerState {
    pub kind: PickerKind,
    pub query: String,
    pub filter: PickerBufferFilter,
    pub all_items: Vec<PickerItem>,
    pub filtered: Vec<FilteredItem>,
    pub selected: usize,
}

impl PickerState {
    fn refilter(&mut self) {
        self.filtered.clear();
        for (idx, item) in self.all_items.iter().enumerate() {
            if self.kind == PickerKind::Buffers && !self.filter.matches(item.kind_tag) {
                continue;
            }
            if let Some((score, matched_indices)) = fuzzy_match(&self.query, &item.label) {
                self.filtered.push(FilteredItem {
                    item_idx: idx,
                    score,
                    matched_indices,
                });
            }
        }
        self.filtered.sort_by(|a, b| {
            b.score.cmp(&a.score).then_with(|| {
                if self.kind == PickerKind::Workspaces {
                    a.item_idx.cmp(&b.item_idx)
                } else {
                    self.all_items[a.item_idx]
                        .label
                        .cmp(&self.all_items[b.item_idx].label)
                }
            })
        });
        if self.filtered.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.filtered.len() {
            self.selected = self.filtered.len() - 1;
        }
    }

    pub fn new(kind: PickerKind, items: Vec<PickerItem>) -> Self {
        let mut state = Self {
            kind,
            query: String::new(),
            filter: PickerBufferFilter::All,
            all_items: items,
            filtered: Vec::new(),
            selected: 0,
        };
        state.refilter();
        state
    }

    pub fn cycle_filter(&mut self) {
        if self.kind != PickerKind::Buffers {
            return;
        }
        self.filter = self.filter.cycle();
        self.selected = 0;
        self.refilter();
    }

    pub fn filter(&self) -> PickerBufferFilter {
        self.filter
    }

    pub fn push_char(&mut self, c: char) {
        self.query.push(c);
        self.refilter();
    }

    pub fn backspace(&mut self) {
        self.query.pop();
        self.refilter();
    }

    pub fn move_up(&mut self) {
        let len = self.filtered.len();
        if len > 0 {
            self.selected = (self.selected + len - 1) % len;
        }
    }

    pub fn move_down(&mut self) {
        let len = self.filtered.len();
        if len > 0 {
            self.selected = (self.selected + 1) % len;
        }
    }

    pub fn selected_item(&self) -> Option<&PickerItem> {
        self.filtered
            .get(self.selected)
            .map(|f| &self.all_items[f.item_idx])
    }

    pub fn filtered(&self) -> &[FilteredItem] {
        &self.filtered
    }

    pub fn item(&self, idx: usize) -> Option<&PickerItem> {
        self.all_items.get(idx)
    }

    pub fn total_count(&self) -> usize {
        self.all_items.len()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn kind(&self) -> PickerKind {
        self.kind
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn test_fuzzy_match() {
        assert_eq!(fuzzy_match("", "anything"), Some((0, vec![])));

        let (_, indices1) = fuzzy_match("main", "main").unwrap();
        assert_eq!(indices1, vec![0, 1, 2, 3]);

        let (_, indices2) = fuzzy_match("MaIn", "main").unwrap();
        assert_eq!(indices2, vec![0, 1, 2, 3]);

        let (_, indices3) = fuzzy_match("mn", "main").unwrap();
        assert_eq!(indices3, vec![0, 3]);

        let (score4, _) = fuzzy_match("main", "src/main.rs").unwrap();
        let (score5, _) = fuzzy_match("main", "modules/a/i/n").unwrap();
        assert!(
            score4 > score5,
            "boundary match should score higher than scattered match"
        );

        assert_eq!(fuzzy_match("xyz", "main"), None);
    }

    #[test]
    fn test_collect_project_files() {
        let temp = std::env::temp_dir().join("vix_test_collect");
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();

        fs::create_dir_all(temp.join(".git")).unwrap();
        fs::write(temp.join(".git/config"), "").unwrap();

        fs::create_dir_all(temp.join("src")).unwrap();
        fs::write(temp.join("src/main.rs"), "").unwrap();
        fs::write(temp.join("src/lib.rs"), "").unwrap();

        fs::create_dir_all(temp.join("target/debug")).unwrap();
        fs::write(temp.join("target/debug/vix"), "").unwrap();

        let files = collect_project_files(&temp, 100);

        // Cleanup
        let _ = fs::remove_dir_all(&temp);

        assert_eq!(files.len(), 2);
        assert!(files.contains(&PathBuf::from("src/main.rs")));
        assert!(files.contains(&PathBuf::from("src/lib.rs")));
        // Verify sorted
        let mut sorted_files = files.clone();
        sorted_files.sort();
        assert_eq!(files, sorted_files);
    }

    #[test]
    fn test_picker_state() {
        let items = vec![
            PickerItem {
                label: "src/main.rs".into(),
                path: None,
                doc_id: None,
                badge: "".into(),
                kind_tag: None,
                workspace_id: None,
                detail: None,
            },
            PickerItem {
                label: "src/lib.rs".into(),
                path: None,
                doc_id: None,
                badge: "".into(),
                kind_tag: None,
                workspace_id: None,
                detail: None,
            },
            PickerItem {
                label: "Cargo.toml".into(),
                path: None,
                doc_id: None,
                badge: "".into(),
                kind_tag: None,
                workspace_id: None,
                detail: None,
            },
        ];

        let mut state = PickerState::new(PickerKind::Files, items);
        assert_eq!(state.total_count(), 3);
        assert_eq!(state.filtered().len(), 3);

        state.push_char('m');
        assert_eq!(state.query(), "m");
        assert_eq!(state.filtered().len(), 2); // main.rs, Cargo.toml

        state.push_char('a');
        assert_eq!(state.query(), "ma");
        assert_eq!(state.filtered().len(), 1); // main.rs

        state.backspace();
        assert_eq!(state.query(), "m");
        assert_eq!(state.filtered().len(), 2);

        // Test move_down wrapping
        state.selected = 0;
        state.move_down();
        assert_eq!(state.selected_index(), 1);
        state.move_down();
        assert_eq!(state.selected_index(), 0); // wrap

        // Test move_up wrapping
        state.move_up();
        assert_eq!(state.selected_index(), 1);
    }

    #[test]
    fn test_buffer_picker_type_filter_and_fuzzy_scoring() {
        let items = vec![
            PickerItem {
                label: "1: main.rs".into(),
                path: None,
                doc_id: Some(DocId(1)),
                badge: "*".into(),
                kind_tag: Some(BufferKind::File),
                workspace_id: None,
                detail: None,
            },
            PickerItem {
                label: "2: claude".into(),
                path: None,
                doc_id: Some(DocId(2)),
                badge: "[BLOCKED]".into(),
                kind_tag: Some(BufferKind::Agent),
                workspace_id: None,
                detail: None,
            },
            PickerItem {
                label: "3: zsh".into(),
                path: None,
                doc_id: Some(DocId(3)),
                badge: "[TERM]".into(),
                kind_tag: Some(BufferKind::Terminal),
                workspace_id: None,
                detail: None,
            },
        ];

        let mut state = PickerState::new(PickerKind::Buffers, items);
        assert_eq!(state.filter(), PickerBufferFilter::All);
        assert_eq!(state.filtered().len(), 3);

        state.cycle_filter();
        assert_eq!(state.filter(), PickerBufferFilter::Files);
        assert_eq!(state.filtered().len(), 1);
        assert_eq!(state.selected_item().unwrap().doc_id, Some(DocId(1)));

        state.cycle_filter();
        assert_eq!(state.filter(), PickerBufferFilter::Agents);
        assert_eq!(state.filtered().len(), 1);
        assert_eq!(state.selected_item().unwrap().doc_id, Some(DocId(2)));

        state.cycle_filter();
        assert_eq!(state.filter(), PickerBufferFilter::Terminals);
        assert_eq!(state.filtered().len(), 1);
        assert_eq!(state.selected_item().unwrap().doc_id, Some(DocId(3)));

        state.cycle_filter();
        assert_eq!(state.filter(), PickerBufferFilter::All);
        assert_eq!(state.filtered().len(), 3);

        // Non-buffer pickers ignore cycle_filter
        let mut files_picker = PickerState::new(PickerKind::Files, vec![]);
        files_picker.cycle_filter();
        assert_eq!(files_picker.filter(), PickerBufferFilter::All);
    }

    #[test]
    fn test_workspace_picker_preserves_input_order_on_score_ties() {
        let items = vec![
            PickerItem {
                label: "z-project  ~/z-project".into(),
                path: None,
                doc_id: None,
                badge: "[WAIT 1]".into(),
                kind_tag: None,
                workspace_id: Some("ws_z".into()),
                detail: None,
            },
            PickerItem {
                label: "a-project  ~/a-project".into(),
                path: None,
                doc_id: None,
                badge: "".into(),
                kind_tag: None,
                workspace_id: Some("ws_a".into()),
                detail: None,
            },
        ];
        let state = PickerState::new(PickerKind::Workspaces, items);
        assert_eq!(state.filtered().len(), 2);
        assert_eq!(
            state.all_items[state.filtered()[0].item_idx]
                .workspace_id
                .as_deref(),
            Some("ws_z")
        );
        assert_eq!(
            state.all_items[state.filtered()[1].item_idx]
                .workspace_id
                .as_deref(),
            Some("ws_a")
        );
    }
}
