use crate::syntax::LanguageId;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguagePreset {
    pub server_group: &'static str,
    pub lsp_language_id: &'static str,
    pub cmd: &'static [&'static str],
    pub root_markers: &'static [&'static str],
    pub formatter: &'static [&'static str],
    pub brace_indent: bool,
}

pub fn preset_for(lang: LanguageId) -> LanguagePreset {
    match lang {
        LanguageId::Rust => LanguagePreset {
            server_group: "rust",
            lsp_language_id: "rust",
            cmd: &["rust-analyzer"],
            root_markers: &["Cargo.toml", "Cargo.lock"],
            formatter: &["rustfmt"],
            brace_indent: true,
        },
        LanguageId::Go => LanguagePreset {
            server_group: "go",
            lsp_language_id: "go",
            cmd: &["gopls"],
            root_markers: &["go.work", "go.mod"],
            formatter: &["gofmt"],
            brace_indent: true,
        },
        LanguageId::TypeScript | LanguageId::Tsx | LanguageId::JavaScript => LanguagePreset {
            server_group: "typescript",
            lsp_language_id: match lang {
                LanguageId::TypeScript => "typescript",
                LanguageId::Tsx => "typescriptreact",
                LanguageId::JavaScript => "javascript",
                _ => unreachable!(),
            },
            cmd: &["typescript-language-server", "--stdio"],
            root_markers: &["tsconfig.json", "jsconfig.json", "package.json"],
            formatter: &["prettier", "--stdin-filepath", "{file}"],
            brace_indent: true,
        },
        LanguageId::Python => LanguagePreset {
            server_group: "python",
            lsp_language_id: "python",
            cmd: &["pyright-langserver", "--stdio"],
            root_markers: &["pyproject.toml", "setup.py", "requirements.txt", ".git"],
            formatter: &["black", "-"],
            brace_indent: false,
        },
        LanguageId::C => LanguagePreset {
            server_group: "c",
            lsp_language_id: "c",
            cmd: &["clangd"],
            root_markers: &["compile_commands.json", "CMakeLists.txt", ".git"],
            formatter: &["clang-format"],
            brace_indent: true,
        },
        LanguageId::Bash => LanguagePreset {
            server_group: "bash",
            lsp_language_id: "shellscript",
            cmd: &["bash-language-server", "start"],
            root_markers: &[".git"],
            formatter: &["shfmt", "-i", "2"],
            brace_indent: false,
        },
        LanguageId::Json => LanguagePreset {
            server_group: "json",
            lsp_language_id: "json",
            cmd: &["vscode-json-language-server", "--stdio"],
            root_markers: &[".git"],
            formatter: &["prettier", "--stdin-filepath", "{file}"],
            brace_indent: true,
        },
        LanguageId::Yaml => LanguagePreset {
            server_group: "yaml",
            lsp_language_id: "yaml",
            cmd: &["yaml-language-server", "--stdio"],
            root_markers: &[".git"],
            formatter: &["prettier", "--stdin-filepath", "{file}"],
            brace_indent: false,
        },
        LanguageId::Toml => LanguagePreset {
            server_group: "toml",
            lsp_language_id: "toml",
            cmd: &["taplo", "lsp", "stdio"],
            root_markers: &[".git"],
            formatter: &["taplo", "format", "-"],
            brace_indent: false,
        },
        LanguageId::Markdown => LanguagePreset {
            server_group: "markdown",
            lsp_language_id: "markdown",
            cmd: &["marksman", "server"],
            root_markers: &[".git"],
            formatter: &["prettier", "--stdin-filepath", "{file}"],
            brace_indent: false,
        },
    }
}

pub fn resolve_project_root(
    file_path: &Path,
    markers: &[String],
    workspace_root: &Path,
) -> PathBuf {
    let mut current = file_path.parent();
    let mut best_match = None;
    let mut best_marker_index = usize::MAX;
    let mut best_is_cargo_workspace = false;

    while let Some(dir) = current {
        let is_workspace_root = dir == workspace_root;

        for (i, marker) in markers.iter().enumerate() {
            let marker_path = dir.join(marker);
            if marker_path.exists() {
                let mut is_cargo_workspace = false;

                if marker == "Cargo.toml" {
                    let content = std::fs::read_to_string(&marker_path).unwrap_or_default();
                    if content.contains("[workspace]") {
                        is_cargo_workspace = true;
                    }
                }

                let update = if best_match.is_none() || is_cargo_workspace {
                    true
                } else if best_is_cargo_workspace {
                    false
                } else {
                    i <= best_marker_index
                };

                if update {
                    best_match = Some(dir.to_path_buf());
                    best_marker_index = i;
                    best_is_cargo_workspace = is_cargo_workspace;
                }
            }
        }

        let git_dir = dir.join(".git");
        let has_git = git_dir.exists();
        if has_git && best_match.is_none() {
            best_match = Some(dir.to_path_buf());
        }

        if has_git || is_workspace_root {
            break;
        }

        current = dir.parent();
    }

    best_match.unwrap_or_else(|| {
        file_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    })
}

pub fn is_external_dependency_path(path: &Path) -> bool {
    let path_str = path.to_string_lossy();
    path_str.contains("/.cargo/registry/")
        || path_str.contains("/node_modules/")
        || path_str.contains("/pkg/mod/")
        || path_str.starts_with("/usr/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;

    #[test]
    fn nested_cargo_workspace_picks_outermost_root() {
        let dir = env::temp_dir().join(format!(
            "vix_lsp_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();

        let repo = dir.join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::write(repo.join("Cargo.toml"), "[workspace]").unwrap();
        let sub = repo.join("crates").join("sub");
        fs::create_dir_all(sub.join("src")).unwrap();
        fs::write(sub.join("Cargo.toml"), "[package]").unwrap();
        fs::write(sub.join("src").join("lib.rs"), "").unwrap();

        let markers = vec!["Cargo.toml".to_string()];
        let root = resolve_project_root(&sub.join("src").join("lib.rs"), &markers, &dir);
        assert_eq!(root, repo);

        // Also verifies go.work beats nested go.mod
        fs::write(repo.join("go.work"), "").unwrap();
        fs::write(sub.join("go.mod"), "").unwrap();
        let go_markers = vec!["go.work".to_string(), "go.mod".to_string()];
        let go_root = resolve_project_root(&sub.join("src").join("lib.rs"), &go_markers, &dir);
        assert_eq!(go_root, repo);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn nested_identical_markers_pick_outermost_and_stop_at_git() {
        let dir = env::temp_dir().join(format!(
            "vix_lsp_test2_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();

        // Marker above .git (should be ignored)
        let parent = dir.join("parent");
        fs::create_dir_all(&parent).unwrap();
        fs::write(parent.join("package.json"), "{}").unwrap();

        let repo = parent.join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::write(repo.join("package.json"), "{}").unwrap();

        let sub = repo.join("packages").join("web");
        fs::create_dir_all(sub.join("src")).unwrap();
        fs::write(sub.join("package.json"), "{}").unwrap();
        fs::write(sub.join("src").join("app.ts"), "").unwrap();

        let markers = vec!["package.json".to_string()];
        let root = resolve_project_root(&sub.join("src").join("app.ts"), &markers, &dir);

        // Picks repo/ (outermost below .git), NOT parent/ (above .git), NOT packages/web/ (inner)
        assert_eq!(root, repo);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn detects_external_dependency_path() {
        assert!(is_external_dependency_path(Path::new(
            "/tmp/some/.cargo/registry/src/github.com/foo"
        )));
        assert!(is_external_dependency_path(Path::new(
            "/tmp/project/node_modules/lodash/index.js"
        )));
        assert!(is_external_dependency_path(Path::new(
            "/tmp/go/pkg/mod/github.com/foo"
        )));
        assert!(is_external_dependency_path(Path::new(
            "/usr/include/stdio.h"
        )));
        assert!(!is_external_dependency_path(Path::new(
            "/home/user/my_project/src/main.rs"
        )));
    }
}
