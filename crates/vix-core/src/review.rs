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
        };

        self.comments.push(comment);
        self.comments.last().unwrap()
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
}
