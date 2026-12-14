//! Bounded, provider-independent tool requests for career chat.
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{
    collections::VecDeque,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
pub enum Call {
    SearchJobs,
    FindFiles { query: String },
    ReadFile { path: String },
}

pub fn request(text: &str) -> Option<Result<Call>> {
    let json = text.trim().strip_prefix("```get-hired-tool\n")?;
    Some(
        json.trim_end()
            .strip_suffix("```")
            .context("Incomplete tool request")
            .and_then(|json| serde_json::from_str(json).context("Invalid tool request")),
    )
}

pub fn asks_for_jobs(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    let text = text
        .strip_prefix("please ")
        .or_else(|| text.strip_prefix("can you "))
        .or_else(|| text.strip_prefix("could you "))
        .unwrap_or(&text);
    let words: Vec<_> = text.split(|c: char| !c.is_alphanumeric()).collect();
    let opening = words.iter().take(7);
    ["search", "find", "look", "discover"].contains(&words[0])
        && !opening
            .clone()
            .any(|w| matches!(*w, "file" | "files" | "folder" | "directory"))
        && opening
            .clone()
            .any(|w| matches!(*w, "job" | "jobs" | "openings" | "roles" | "opportunities"))
}

const MAX_FILE_BYTES: u64 = 8_192;

pub struct Files {
    root: PathBuf,
}

impl Files {
    pub fn grant(path: &str) -> Result<Self> {
        let root = crate::profile::resume_path(path)?.canonicalize()?;
        anyhow::ensure!(root.is_dir(), "Choose a directory");
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn approved_path(&self, relative: &str) -> Result<PathBuf> {
        let mut path = self.root.clone();
        for component in Path::new(relative).components() {
            let Component::Normal(part) = component else {
                anyhow::bail!("Use a relative path inside the allowed directory");
            };
            anyhow::ensure!(
                !part.to_string_lossy().starts_with('.'),
                "Hidden paths are excluded"
            );
            path.push(part);
            anyhow::ensure!(
                !fs::symlink_metadata(&path)?.is_symlink(),
                "Symbolic links are excluded"
            );
        }
        let path = path.canonicalize()?;
        anyhow::ensure!(
            path.starts_with(&self.root) && path.is_file(),
            "Select a file inside the allowed directory"
        );
        Ok(path)
    }

    pub fn find(&self, query: &str) -> Result<Vec<String>> {
        let query = query.trim().to_lowercase();
        anyhow::ensure!(
            !query.is_empty() && query.len() <= 200,
            "Enter a short filename search"
        );
        let mut queue = VecDeque::from([(self.root.clone(), 0)]);
        let mut remaining = 2000;
        let mut matches = Vec::new();
        while let Some((directory, depth)) = queue.pop_front() {
            let Ok(entries) = fs::read_dir(directory) else {
                continue;
            };
            for entry in entries {
                if remaining == 0 || matches.len() == 20 {
                    return Ok(matches);
                }
                remaining -= 1;
                let Ok(entry) = entry else { continue };
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') {
                    continue;
                }
                if kind.is_dir() && depth < 5 && !matches!(name.as_ref(), "target" | "node_modules")
                {
                    queue.push_back((entry.path(), depth + 1));
                } else if kind.is_file() && name.to_lowercase().contains(&query) {
                    let path = entry.path();
                    if let Ok(relative) = path.strip_prefix(&self.root) {
                        matches.push(relative.to_string_lossy().into_owned());
                    }
                }
            }
        }
        Ok(matches)
    }

    pub fn read_text(&self, relative: &str) -> Result<String> {
        let path = self.approved_path(relative)?;
        anyhow::ensure!(
            crate::terminal_ui::is_interactive(),
            "Reading file contents requires confirmation in an interactive terminal"
        );
        println!(
            "\nFile requested for sharing\n{}",
            path.display().to_string().escape_debug()
        );
        let choice = crate::terminal_ui::choose(
            "Share this file with the configured chat model?",
            &[("1", "Keep private"), ("2", "Share text once")],
            0,
        )?;
        anyhow::ensure!(choice == Some(1), "File contents were kept private");
        anyhow::ensure!(
            path == self.approved_path(relative)?,
            "The file changed during confirmation"
        );
        let file = fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() <= MAX_FILE_BYTES as usize,
            "Select a text file smaller than 8 KiB"
        );
        let text = String::from_utf8(bytes).context("Only UTF-8 text files are supported")?;
        anyhow::ensure!(!text.contains('\0'), "Only text files are supported");
        Ok(text)
    }
}

pub fn visible(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_allowlisted_tool_blocks_and_search_requests() {
        assert!(matches!(
            request("```get-hired-tool\n{\"tool\":\"search_jobs\"}\n```"),
            Some(Ok(Call::SearchJobs))
        ));
        assert!(request("```get-hired-tool\n{\"tool\":\"shell\"}\n```")
            .unwrap()
            .is_err());
        assert!(asks_for_jobs("search for jobs acc to my profile now"));
        assert!(!asks_for_jobs("Explain how to search for jobs"));
        assert!(!asks_for_jobs("Find the file with jobs from last week"));
    }

    #[test]
    fn file_grant_excludes_hidden_and_outside_paths() {
        let root = std::env::temp_dir().join(format!("get-hired-files-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("resume.txt"), "public").unwrap();
        fs::write(root.join(".resume.txt"), "private").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hosts", root.join("outside.txt")).unwrap();
        let files = Files::grant(root.to_str().unwrap()).unwrap();
        assert_eq!(files.find("resume").unwrap(), ["resume.txt"]);
        for denied in ["../resume.txt", ".resume.txt", "outside.txt"] {
            assert!(files.approved_path(denied).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
