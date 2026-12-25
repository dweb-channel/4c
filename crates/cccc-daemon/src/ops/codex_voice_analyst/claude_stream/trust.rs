//! Whether the user trusts a workspace in Claude Code.
//!
//! `claude -p` never asks and runs the workspace's hooks and MCP servers all
//! the same, so CCCC checks Claude's own record before it starts one. The
//! record is only read; the user answers Claude's prompt in a terminal.
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `config_dir` is Claude's configuration directory for this launch.
pub(in crate::ops::codex_voice_analyst) fn trusted(
    environment: &BTreeMap<String, String>,
    config_dir: &Path,
    workspace: &Path,
) -> bool {
    let Some(record) = record(environment, config_dir) else {
        return false;
    };
    let Some(projects) = record["projects"].as_object() else {
        return false;
    };
    let folders = folders(workspace);
    projects.iter().any(|(path, project)| {
        project["hasTrustDialogAccepted"] == true
            && folders.iter().any(|folder| same_path(path, folder))
    })
}

fn record(environment: &BTreeMap<String, String>, config_dir: &Path) -> Option<Value> {
    let configured = |key: &str| environment.contains_key(key) || std::env::var_os(key).is_some();
    let beside = if configured("CLAUDE_CONFIG_DIR") {
        config_dir.to_path_buf()
    } else {
        // `~/.claude.json`, even when `~/.claude` links elsewhere.
        ["HOME", "USERPROFILE"]
            .into_iter()
            .find_map(|key| environment.get(key))
            .map(PathBuf::from)
            .or_else(|| config_dir.parent().map(Path::to_path_buf))?
    };
    let older = config_dir.join(".config.json");
    let path = if older.is_file() {
        older
    } else {
        beside.join(".claude.json")
    };
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn same_path(recorded: &str, folder: &Path) -> bool {
    let plain = |path: &str| path.replace('\\', "/").trim_end_matches('/').to_owned();
    let folder = cccc_runtime::compatible_path(folder);
    plain(recorded) == plain(&folder.to_string_lossy())
}

/// The folders whose trust covers `workspace`: up to the root of the
/// repository it is in, or, outside a repository, any folder above it. A
/// linked worktree is covered by its main checkout.
fn folders(workspace: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for folder in workspace.ancestors() {
        folders.push(folder.to_path_buf());
        let git = folder.join(".git");
        if git.exists() {
            folders.extend(main_checkout(&git));
            break;
        }
    }
    folders
}

fn main_checkout(git: &Path) -> Option<PathBuf> {
    let pointer = std::fs::read_to_string(git).ok()?;
    let directory = git
        .parent()?
        .join(pointer.strip_prefix("gitdir:")?.trim())
        .canonicalize()
        .ok()?;
    // Only a linked worktree has this file; a submodule is a repository of its own.
    let common = std::fs::read_to_string(directory.join("commondir")).ok()?;
    let common = directory.join(common.trim()).canonicalize().ok()?;
    (common.file_name()? == ".git").then(|| common.parent().map(Path::to_path_buf))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Folder {
        temp: tempfile::TempDir,
        root: PathBuf,
    }

    impl Folder {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("tempdir");
            let root = temp.path().canonicalize().expect("root");
            std::fs::create_dir(root.join("config")).expect("config");
            Self { temp, root }
        }

        fn folder(&self, name: &str) -> PathBuf {
            let path = self.root.join(name);
            std::fs::create_dir_all(&path).expect("folder");
            path
        }

        fn trusts(&self, recorded: &Path, accepted: bool, workspace: &Path) -> bool {
            let config = self.root.join("config");
            let projects = json!({"projects":{
                recorded.to_string_lossy():{"hasTrustDialogAccepted":accepted}}});
            std::fs::write(config.join(".claude.json"), projects.to_string()).expect("record");
            let environment = BTreeMap::from([(
                "CLAUDE_CONFIG_DIR".to_owned(),
                config.to_string_lossy().into_owned(),
            )]);
            trusted(&environment, &config, workspace)
        }
    }

    #[test]
    fn only_an_accepted_folder_at_or_above_the_workspace_counts() {
        let files = Folder::new();
        let parent = files.folder("work");
        let inner = files.folder("work/inner");
        assert!(files.trusts(&inner, true, &inner));
        assert!(files.trusts(&parent, true, &inner));
        assert!(!files.trusts(&inner, false, &inner));
        assert!(!files.trusts(&inner, true, &parent));
        assert!(!files.trusts(&files.root.join("wor"), true, &inner));
        std::fs::write(files.root.join("config/.claude.json"), "{broken").expect("record");
        assert!(!trusted(
            &BTreeMap::from([("CLAUDE_CONFIG_DIR".into(), "set".into())]),
            &files.root.join("config"),
            &inner
        ));
        drop(files.temp);
    }

    #[test]
    fn a_repository_needs_its_own_trust_and_shares_it_with_its_worktrees() {
        let files = Folder::new();
        let parent = files.folder("work");
        let repository = files.folder("work/repository");
        let inner = files.folder("work/repository/src");
        let worktree = files.folder("elsewhere/worktree");
        let admin = files.folder("work/repository/.git/worktrees/worktree");
        std::fs::write(admin.join("commondir"), "../..\n").expect("commondir");
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", admin.display()),
        )
        .expect("pointer");
        assert!(!files.trusts(&parent, true, &inner));
        assert!(files.trusts(&repository, true, &inner));
        assert!(files.trusts(&repository, true, &worktree));
        assert!(!files.trusts(&files.root.join("elsewhere"), true, &worktree));
    }
}
