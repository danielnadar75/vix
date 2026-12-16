use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewSide {
    New,
    Old,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewTargetKind {
    #[default]
    File,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub id: u64,
    pub file: String,
    pub line: usize,
    pub side: ReviewSide,
    pub line_text: String,
    pub author: String,
    pub body: String,
    pub resolved: bool,
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ReviewTargetKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered: Option<bool>,
}

impl ReviewComment {
    pub fn effective_kind(&self) -> ReviewTargetKind {
        self.kind.unwrap_or(ReviewTargetKind::File)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewStore {
    pub version: u32,
    pub next_id: u64,
    pub comments: Vec<ReviewComment>,
}

impl Default for ReviewStore {
    fn default() -> Self {
        Self {
            version: 1,
            next_id: 1,
            comments: Vec::new(),
        }
    }
}

impl ReviewStore {
    pub fn load(path: &Path) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(content) => serde_json::from_str(&content).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;

        let parent = path.parent().ok_or("Invalid path")?;
        let pid = std::process::id();
        let tmp_path = parent.join(format!(".vix-review.json.tmp.{}", pid));

        fs::write(&tmp_path, json).map_err(|e| e.to_string())?;

        match fs::rename(&tmp_path, path) {
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = fs::remove_file(&tmp_path);
                Err(e.to_string())
            }
        }
    }

    pub fn add(
        &mut self,
        mut file: String,
        line: usize,
        side: ReviewSide,
        line_text: String,
        author: String,
        body: String,
    ) -> &ReviewComment {
        file = file.replace('\\', "/");
        if file.starts_with("./") {
            file = file[2..].to_string();
        }

        let id = self.next_id;
        self.next_id += 1;

        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let comment = ReviewComment {
            id,
            file,
            line,
            side,
            line_text,
            author,
            body,
            resolved: false,
            created_at,
            kind: None,
            session_title: None,
            delivered: None,
        };

        self.comments.push(comment);
        self.comments.last().unwrap()
    }

    pub fn add_terminal_comment(
        &mut self,
        session_title: String,
        line: usize,
        line_text: String,
        body: String,
        author: String,
    ) -> &ReviewComment {
        let id = self.next_id;
        self.next_id += 1;

        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let file = format!("terminal:{session_title}");
        let comment = ReviewComment {
            id,
            file,
            line,
            side: ReviewSide::New,
            line_text,
            author,
            body,
            resolved: false,
            created_at,
            kind: Some(ReviewTargetKind::Terminal),
            session_title: Some(session_title),
            delivered: Some(false),
        };

        self.comments.push(comment);
        self.comments.last().unwrap()
    }

    pub fn set_delivered(&mut self, id: u64, delivered: bool) {
        if let Some(c) = self.comments.iter_mut().find(|c| c.id == id) {
            c.delivered = Some(delivered);
        }
    }

    pub fn edit_body(&mut self, id: u64, body: String) {
        if let Some(c) = self.comments.iter_mut().find(|c| c.id == id) {
            c.body = body;
        }
    }

    pub fn set_resolved(&mut self, id: u64, resolved: bool) {
        if let Some(c) = self.comments.iter_mut().find(|c| c.id == id) {
            c.resolved = resolved;
        }
    }

    pub fn toggle_resolved(&mut self, id: u64) {
        if let Some(c) = self.comments.iter_mut().find(|c| c.id == id) {
            c.resolved = !c.resolved;
        }
    }

    pub fn delete(&mut self, id: u64) {
        self.comments.retain(|c| c.id != id);
    }

    pub fn clear(&mut self, only_resolved: bool) {
        if only_resolved {
            self.comments.retain(|c| !c.resolved);
        } else {
            self.comments.clear();
        }
    }

    pub fn open_count_for_file(&self, file: &str) -> usize {
        let normalized = file.replace('\\', "/");
        let normalized = if let Some(stripped) = normalized.strip_prefix("./") {
            stripped
        } else {
            &normalized
        };
        self.comments
            .iter()
            .filter(|c| !c.resolved && c.file == normalized)
            .count()
    }

    pub fn open_count_total(&self) -> usize {
        self.comments.iter().filter(|c| !c.resolved).count()
    }

    pub fn get(&self, id: u64) -> Option<&ReviewComment> {
        self.comments.iter().find(|c| c.id == id)
    }
}

pub fn resolve_review_store_path(dir: &Path) -> Result<PathBuf, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .arg("rev-parse")
        .arg("--git-dir")
        .output()
        .map_err(|e| e.to_string())?;

    if !output.status.success() {
        return Err("Not a git repository".to_string());
    }

    let git_dir_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let git_dir_path = PathBuf::from(git_dir_str);

    let final_dir = if git_dir_path.is_absolute() {
        git_dir_path
    } else {
        dir.join(git_dir_path)
    };

    Ok(final_dir.join("vix-review.json"))
}

pub fn comments_to_json_pretty(comments: &[&ReviewComment]) -> Result<String, String> {
    serde_json::to_string_pretty(comments).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_review_store_ops() {
        let temp_dir = std::env::temp_dir().join(format!("vix-test-{}", std::process::id()));
        fs::create_dir_all(&temp_dir).unwrap();
        let store_path = temp_dir.join("store.json");

        let mut store = ReviewStore::load(&store_path).unwrap();
        assert_eq!(store.comments.len(), 0);

        store.add(
            "src/main.rs".to_string(),
            10,
            ReviewSide::New,
            "fn main() {".to_string(),
            "me".to_string(),
            "test body".to_string(),
        );
        store.add(
            "src/lib.rs".to_string(),
            20,
            ReviewSide::Old,
            "fn lib() {".to_string(),
            "me".to_string(),
            "test body 2".to_string(),
        );

        store.save(&store_path).unwrap();

        let mut store2 = ReviewStore::load(&store_path).unwrap();
        assert_eq!(store2.comments.len(), 2);
        assert_eq!(store2.open_count_total(), 2);
        assert_eq!(store2.open_count_for_file("src/main.rs"), 1);

        store2.edit_body(1, "new body".to_string());
        assert_eq!(store2.get(1).unwrap().body, "new body");

        store2.toggle_resolved(1);
        assert!(store2.get(1).unwrap().resolved);
        assert_eq!(store2.open_count_total(), 1);

        store2.set_resolved(1, false); // reopen
        assert!(!store2.get(1).unwrap().resolved);
        assert_eq!(store2.open_count_total(), 2);

        store2.toggle_resolved(1);

        store2.clear(true);
        assert_eq!(store2.comments.len(), 1);

        store2.delete(2);
        assert_eq!(store2.comments.len(), 0);

        fs::write(&store_path, "{invalid_json}").unwrap();
        assert!(ReviewStore::load(&store_path).is_err());

        fs::remove_dir_all(&temp_dir).unwrap();
    }

    #[test]
    fn test_resolve_git_dir() {
        let temp_dir = std::env::temp_dir().join(format!("vix-test-git-{}", std::process::id()));
        fs::create_dir_all(&temp_dir).unwrap();

        assert!(resolve_review_store_path(&temp_dir).is_err());

        Command::new("git")
            .arg("init")
            .current_dir(&temp_dir)
            .output()
            .unwrap();

        let path = resolve_review_store_path(&temp_dir).unwrap();
        assert!(path.ends_with(".git/vix-review.json") || path.ends_with(".git\\vix-review.json"));

        fs::remove_dir_all(&temp_dir).unwrap();
    }

    #[test]
    fn test_backward_compat_deserialization_and_terminal_comment_roundtrip() {
        let legacy_json = r#"{
  "version": 1,
  "next_id": 2,
  "comments": [
    {
      "id": 1,
      "file": "src/main.rs",
      "line": 42,
      "side": "new",
      "line_text": "let x = 1;",
      "author": "human",
      "body": "legacy file comment",
      "resolved": false,
      "created_at": 1700000000
    }
  ]
}"#;

        let mut store: ReviewStore = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(store.version, 1);
        assert_eq!(store.comments.len(), 1);
        let file_c = &store.comments[0];
        assert_eq!(file_c.effective_kind(), ReviewTargetKind::File);
        assert_eq!(file_c.kind, None);
        assert_eq!(file_c.session_title, None);
        assert_eq!(file_c.delivered, None);

        // Re-serializing legacy file comment omits optional terminal fields
        let file_json = serde_json::to_string(file_c).unwrap();
        assert!(!file_json.contains("\"kind\""));
        assert!(!file_json.contains("\"session_title\""));
        assert!(!file_json.contains("\"delivered\""));

        // Add terminal comment and verify fields + JSON round-trip
        let added_id = store
            .add_terminal_comment(
                "claude".to_string(),
                17,
                "error: borrow checker".to_string(),
                "Please fix lifetime here".to_string(),
                "human".to_string(),
            )
            .id;
        assert_eq!(added_id, 2);
        let term_c = store.get(added_id).unwrap();
        assert_eq!(term_c.file, "terminal:claude");
        assert_eq!(term_c.line, 17);
        assert_eq!(term_c.side, ReviewSide::New);
        assert_eq!(term_c.effective_kind(), ReviewTargetKind::Terminal);
        assert_eq!(term_c.kind, Some(ReviewTargetKind::Terminal));
        assert_eq!(term_c.session_title.as_deref(), Some("claude"));
        assert_eq!(term_c.delivered, Some(false));

        store.set_delivered(added_id, true);
        let serialized = serde_json::to_string_pretty(&store).unwrap();
        let loaded: ReviewStore = serde_json::from_str(&serialized).unwrap();
        assert_eq!(loaded.version, 1);
        assert_eq!(loaded.comments.len(), 2);
        assert_eq!(
            loaded.get(1).unwrap().effective_kind(),
            ReviewTargetKind::File
        );
        let loaded_term = loaded.get(2).unwrap();
        assert_eq!(loaded_term.effective_kind(), ReviewTargetKind::Terminal);
        assert_eq!(loaded_term.session_title.as_deref(), Some("claude"));
        assert_eq!(loaded_term.delivered, Some(true));
        assert_eq!(loaded_term.body, "Please fix lifetime here");
    }
}
