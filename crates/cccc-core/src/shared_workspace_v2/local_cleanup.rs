//! Safe local inspection and non-following cleanup of a member's managed
//! `CCCC_HOME/workspaces/<wire>` directory before deleting a shared Group.
//!
//! Deletion checks ask "what can be proved to exist elsewhere?" — anything that
//! sync intentionally skips (`.git`, `.cccc-*` temp backups, `.gitignore`d files
//! and folders, symlinks, or unfinished `.cccc/conflicts/*/merged` results) may
//! be the only copy on this machine and is listed and fingerprinted.
use super::types::Tree;
use crate::HomeLayout;
use crate::shared_group::join_key::validate_group_id;
use crate::workspace_names::shared_path;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsyncedKind {
    File,
    Dir,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsyncedReason {
    Unsaved,
    UnreachedOwner,
    Ignored,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UnsyncedItem {
    pub path: String,
    pub kind: UnsyncedKind,
    pub reason: UnsyncedReason,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalWorkspaceAudit {
    pub items: Vec<UnsyncedItem>,
    pub fingerprint: String,
}

/// Resolve `CCCC_HOME/workspaces/<wire_id>` only if it exists, is a real directory
/// (never a symlink), and canonicalizes directly under `CCCC_HOME/workspaces`.
/// Any user-chosen external directory (`add_folder`) or symlink returns `None`.
#[must_use]
pub fn managed_workspace_dir(home: &HomeLayout, wire_id: &str) -> Option<PathBuf> {
    if validate_group_id(wire_id).is_err() {
        return None;
    }
    let root = home.root().join("workspaces");
    let root_meta = fs::symlink_metadata(&root).ok()?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return None;
    }
    let target = root.join(wire_id);
    let target_meta = fs::symlink_metadata(&target).ok()?;
    if target_meta.file_type().is_symlink() || !target_meta.is_dir() {
        return None;
    }
    let canon_root = fs::canonicalize(&root).ok()?;
    let canon_target = fs::canonicalize(&target).ok()?;
    if canon_target.parent() != Some(canon_root.as_path()) || !canon_target.starts_with(&canon_root)
    {
        return None;
    }
    Some(canon_target)
}

/// Inspect `managed_dir` (`CCCC_HOME/workspaces/<wire_id>`) for anything that has no
/// confirmed copy elsewhere (unsaved edits/deletions, `.git`, `.cccc-*` temp files,
/// unfinished `.cccc/conflicts/*/merged` results, `.gitignore`-excluded files/folders,
/// skipped files/symlinks, or untracked folders) and compute a file-only fingerprint
/// so a later delete can detect any filesystem change made in the meantime.
pub fn inspect_managed_dir(
    managed_dir: &Path,
    checkout_baselines: &BTreeMap<PathBuf, Tree>,
    has_folder_store: bool,
) -> io::Result<LocalWorkspaceAudit> {
    let mut items = Vec::new();
    let mut fp = Sha256::new();
    fp.update(b"cccc.managed_workspace.v2\0");

    let entries = sorted_dir_entries(managed_dir)?;
    let only_project_subdir = entries.len() == 1
        && entries[0].file_name() == "project"
        && entries[0]
            .file_type()
            .is_ok_and(|t| t.is_dir() && !t.is_symlink());

    for entry in entries {
        let name = entry.file_name();
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        let display_name = name.to_string_lossy().into_owned();

        if name == ".cccc" && meta.is_dir() && !meta.file_type().is_symlink() {
            inspect_cccc_dir(&path, "", &mut items, &mut fp)?;
            continue;
        }
        if meta.file_type().is_symlink() {
            record_meta_fp(&mut fp, &display_name, "link", &meta);
            items.push(UnsyncedItem {
                path: display_name,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Ignored,
            });
            continue;
        }
        if meta.is_file() {
            let hash = hash_file_no_link(&path)?;
            record_file_fp(&mut fp, &display_name, &meta, &hash);
            items.push(UnsyncedItem {
                path: display_name,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Unsaved,
            });
            continue;
        }
        if !meta.is_dir() {
            record_meta_fp(&mut fp, &display_name, "other", &meta);
            items.push(UnsyncedItem {
                path: display_name,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Ignored,
            });
            continue;
        }

        let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let display_prefix = if only_project_subdir {
            String::new()
        } else {
            display_name.clone()
        };
        if has_folder_store && let Some(baseline) = checkout_baselines.get(&canon) {
            scan_checkout_dir(&path, &display_prefix, baseline, &mut items, &mut fp)?;
        } else {
            let has_content = fingerprint_untracked_dir(&path, &display_name, &mut items, &mut fp)?;
            if has_content {
                items.push(UnsyncedItem {
                    path: format!("{display_name}/"),
                    kind: UnsyncedKind::Dir,
                    reason: UnsyncedReason::Unsaved,
                });
            }
        }
    }

    items.sort();
    items.dedup();
    Ok(LocalWorkspaceAudit {
        items,
        fingerprint: format!("{:x}", fp.finalize()),
    })
}

/// Inspect a `.cccc` metadata directory: internal copies (`base`/`ours`/`theirs`, etc.)
/// can be deleted safely, but an unfinished `.cccc/conflicts/*/merged` entry may hold
/// an agent's unsaved merge work and must be listed and fingerprinted.
fn inspect_cccc_dir(
    cccc_dir: &Path,
    display_prefix: &str,
    items: &mut Vec<UnsyncedItem>,
    fp: &mut Sha256,
) -> io::Result<()> {
    let conflicts_dir = cccc_dir.join("conflicts");
    let Ok(conflicts_meta) = fs::symlink_metadata(&conflicts_dir) else {
        return Ok(());
    };
    if conflicts_meta.file_type().is_symlink() || !conflicts_meta.is_dir() {
        return Ok(());
    }
    for entry in sorted_dir_entries(&conflicts_dir)? {
        let entry_path = entry.path();
        let Ok(entry_meta) = fs::symlink_metadata(&entry_path) else {
            continue;
        };
        if entry_meta.file_type().is_symlink() || !entry_meta.is_dir() {
            continue;
        }
        let merged = entry_path.join("merged");
        let Ok(merged_meta) = fs::symlink_metadata(&merged) else {
            continue;
        };
        let conflict_name = entry.file_name().to_string_lossy().into_owned();
        let rel = format!(".cccc/conflicts/{conflict_name}/merged");
        let display = format_display(display_prefix, &rel);
        if merged_meta.file_type().is_symlink() {
            record_meta_fp(fp, &display, "link", &merged_meta);
            items.push(UnsyncedItem {
                path: display,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Ignored,
            });
        } else if merged_meta.is_dir() {
            record_meta_fp(fp, &display, "dir", &merged_meta);
            let _ = fingerprint_dir_meta_all(&merged, &display, fp)?;
            items.push(UnsyncedItem {
                path: format!("{display}/"),
                kind: UnsyncedKind::Dir,
                reason: UnsyncedReason::Unsaved,
            });
        } else if merged_meta.is_file() {
            let hash = hash_file_no_link(&merged)?;
            record_file_fp(fp, &display, &merged_meta, &hash);
            items.push(UnsyncedItem {
                path: display,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Unsaved,
            });
        }
    }
    Ok(())
}

fn scan_checkout_dir(
    root: &Path,
    display_prefix: &str,
    baseline: &Tree,
    items: &mut Vec<UnsyncedItem>,
    fp: &mut Sha256,
) -> io::Result<()> {
    let mut seen_shared = std::collections::BTreeSet::new();
    let mut rules = Vec::new();
    walk_checkout(
        root,
        "",
        display_prefix,
        baseline,
        &mut rules,
        &mut seen_shared,
        items,
        fp,
    )?;
    for path in baseline.keys() {
        if shared_path(path, false) && !seen_shared.contains(path) {
            fp.update(b"deleted\0");
            fp.update(display_prefix.as_bytes());
            fp.update(b"\0");
            fp.update(path.as_bytes());
            fp.update(b"\0");
            items.push(UnsyncedItem {
                path: format_display(display_prefix, path),
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Unsaved,
            });
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn walk_checkout(
    dir: &Path,
    rel_prefix: &str,
    display_prefix: &str,
    baseline: &Tree,
    rules: &mut Vec<Gitignore>,
    seen_shared: &mut std::collections::BTreeSet<String>,
    items: &mut Vec<UnsyncedItem>,
    fp: &mut Sha256,
) -> io::Result<()> {
    let entries = sorted_dir_entries(dir)?;
    let pushed_gitignore = entries.iter().any(|e| e.file_name() == ".gitignore");
    if pushed_gitignore {
        let mut builder = GitignoreBuilder::new(dir);
        let _ = builder.add(dir.join(".gitignore"));
        rules.push(builder.build().unwrap_or_else(|_| Gitignore::empty()));
    }

    for entry in entries {
        let name = entry.file_name();
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;

        // Only `.cccc` is internal metadata (and still check `.cccc/conflicts/*/merged`).
        // `.git` and `.cccc-*` temp files are NOT skipped because sync never copies them.
        if name == ".cccc" && meta.is_dir() && !meta.file_type().is_symlink() {
            let sub_prefix = if rel_prefix.is_empty() {
                display_prefix.to_owned()
            } else {
                format_display(display_prefix, rel_prefix)
            };
            inspect_cccc_dir(&path, &sub_prefix, items, fp)?;
            continue;
        }

        let Some(name_utf8) = name.to_str() else {
            let rel = join_rel(rel_prefix, &name.to_string_lossy());
            record_meta_fp(fp, &format_display(display_prefix, &rel), "non_utf8", &meta);
            items.push(UnsyncedItem {
                path: format_display(display_prefix, &rel),
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Ignored,
            });
            continue;
        };
        let rel = join_rel(rel_prefix, name_utf8);
        let display = format_display(display_prefix, &rel);

        if meta.file_type().is_symlink() {
            record_meta_fp(fp, &display, "link", &meta);
            items.push(UnsyncedItem {
                path: display,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Ignored,
            });
            continue;
        }

        let is_dir = meta.is_dir();

        // `.git` (directory or file at any depth) is never synced and may hold local commits,
        // branches, or stashes; always list as a single row and include in the fingerprint.
        if name_utf8 == ".git" {
            if is_dir {
                record_meta_fp(fp, &display, "git_dir", &meta);
                let _ = fingerprint_dir_meta_all(&path, &display, fp)?;
                items.push(UnsyncedItem {
                    path: format!("{display}/"),
                    kind: UnsyncedKind::Dir,
                    reason: UnsyncedReason::Ignored,
                });
            } else {
                let hash = hash_file_no_link(&path).unwrap_or_default();
                record_file_fp(fp, &display, &meta, &hash);
                items.push(UnsyncedItem {
                    path: display,
                    kind: UnsyncedKind::File,
                    reason: UnsyncedReason::Ignored,
                });
            }
            continue;
        }

        // `.cccc-*` temp files (e.g. `.cccc-old-*` from interrupted replacements) may be
        // the only remaining copy of a replaced file; always list and fingerprint them.
        if name_utf8.starts_with(super::place::PRIVATE) {
            if is_dir {
                record_meta_fp(fp, &display, "dir", &meta);
                let _ = fingerprint_dir_meta_all(&path, &display, fp)?;
                items.push(UnsyncedItem {
                    path: format!("{display}/"),
                    kind: UnsyncedKind::Dir,
                    reason: UnsyncedReason::Ignored,
                });
            } else {
                let hash = hash_file_no_link(&path).unwrap_or_default();
                record_file_fp(fp, &display, &meta, &hash);
                items.push(UnsyncedItem {
                    path: display,
                    kind: UnsyncedKind::File,
                    reason: UnsyncedReason::Ignored,
                });
            }
            continue;
        }

        let git_ignored = is_git_ignored(rules, &path, is_dir);
        let tracked_in_base = is_tracked(baseline, &rel);

        if is_dir {
            if (git_ignored && !tracked_in_base) || !shared_path(&rel, true) {
                // Collapse ignored/generated directories (e.g. `node_modules/`, `target/`)
                // into one row, while still fingerprinting `.git`, `.cccc-*`, and
                // `.cccc/conflicts/*/merged` inside them.
                let has_content = fingerprint_untracked_dir(&path, &display, items, fp)?;
                if has_content {
                    items.push(UnsyncedItem {
                        path: format!("{display}/"),
                        kind: UnsyncedKind::Dir,
                        reason: UnsyncedReason::Ignored,
                    });
                }
                continue;
            }
            walk_checkout(
                &path,
                &rel,
                display_prefix,
                baseline,
                rules,
                seen_shared,
                items,
                fp,
            )?;
            continue;
        }

        if !meta.is_file() {
            record_meta_fp(fp, &display, "special", &meta);
            items.push(UnsyncedItem {
                path: display,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Ignored,
            });
            continue;
        }

        let excluded_vendor = rel.split('/').any(|p| p.eq_ignore_ascii_case("vendor"))
            && !baseline.contains_key(&rel);
        if (git_ignored && !tracked_in_base) || !shared_path(&rel, false) || excluded_vendor {
            let hash = hash_file_no_link(&path).unwrap_or_default();
            record_file_fp(fp, &display, &meta, &hash);
            items.push(UnsyncedItem {
                path: display,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Ignored,
            });
            continue;
        }

        seen_shared.insert(rel.clone());
        let hash = hash_file_no_link(&path)?;
        record_file_fp(fp, &display, &meta, &hash);
        if baseline.get(&rel).is_none_or(|entry| entry.blob != hash) {
            items.push(UnsyncedItem {
                path: display,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::Unsaved,
            });
        }
    }

    if pushed_gitignore {
        rules.pop();
    }
    Ok(())
}

/// Walk an ignored/untracked directory using metadata only (no symlinks followed)
/// so large trees like `node_modules` stay fast while any file edit changes the
/// fingerprint. `.git` and `.cccc-*` inside are included; `.cccc` inspects
/// `conflicts/*/merged` rather than being skipped blindly.
fn fingerprint_untracked_dir(
    dir: &Path,
    prefix: &str,
    items: &mut Vec<UnsyncedItem>,
    fp: &mut Sha256,
) -> io::Result<bool> {
    let mut has_content = false;
    let mut stack = vec![(dir.to_path_buf(), prefix.to_owned())];
    while let Some((current, rel_prefix)) = stack.pop() {
        let entries = sorted_dir_entries(&current)?;
        for entry in entries {
            let name = entry.file_name();
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if name == ".cccc" && meta.is_dir() && !meta.file_type().is_symlink() {
                let before = items.len();
                inspect_cccc_dir(&path, &rel_prefix, items, fp)?;
                if items.len() > before {
                    has_content = true;
                }
                continue;
            }
            let label = format!("{rel_prefix}/{}", name.to_string_lossy());
            has_content = true;
            if meta.file_type().is_symlink() {
                record_meta_fp(fp, &label, "link", &meta);
            } else if meta.is_dir() {
                record_meta_fp(fp, &label, "dir", &meta);
                stack.push((path, label));
            } else {
                record_meta_fp(fp, &label, "file", &meta);
            }
        }
    }
    Ok(has_content)
}

/// Walk every entry under `dir` (such as `.git/`) into the fingerprint without following symlinks.
fn fingerprint_dir_meta_all(dir: &Path, prefix: &str, fp: &mut Sha256) -> io::Result<bool> {
    let mut has_content = false;
    let mut stack = vec![(dir.to_path_buf(), prefix.to_owned())];
    while let Some((current, rel_prefix)) = stack.pop() {
        for entry in sorted_dir_entries(&current)? {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            let label = format!("{rel_prefix}/{}", entry.file_name().to_string_lossy());
            has_content = true;
            if meta.file_type().is_symlink() {
                record_meta_fp(fp, &label, "link", &meta);
            } else if meta.is_dir() {
                record_meta_fp(fp, &label, "dir", &meta);
                stack.push((path, label));
            } else {
                record_meta_fp(fp, &label, "file", &meta);
            }
        }
    }
    Ok(has_content)
}

/// Safely remove `CCCC_HOME/workspaces/<wire_id>` without following any symlinks.
/// Symlinks inside the directory are unlinked without touching their targets.
pub fn remove_managed_dir_no_follow(home: &HomeLayout, wire_id: &str) -> io::Result<()> {
    let Some(target) = managed_workspace_dir(home, wire_id) else {
        return Ok(());
    };
    remove_dir_recursive_no_follow(&target)
}

fn remove_dir_recursive_no_follow(dir: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to follow symlinked workspace directory",
        ));
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let child_meta = fs::symlink_metadata(&path)?;
        if child_meta.file_type().is_symlink() || !child_meta.is_dir() {
            fs::remove_file(&path)?;
        } else {
            remove_dir_recursive_no_follow(&path)?;
        }
    }
    fs::remove_dir(dir)
}

fn sorted_dir_entries(dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        entries.push(entry?);
    }
    entries.sort_by_key(|e| e.file_name());
    Ok(entries)
}

fn is_git_ignored(rules: &[Gitignore], path: &Path, is_dir: bool) -> bool {
    let mut matched = false;
    for rule in rules {
        match rule.matched(path, is_dir) {
            ignore::Match::Ignore(_) => matched = true,
            ignore::Match::Whitelist(_) => matched = false,
            ignore::Match::None => {}
        }
    }
    matched
}

fn is_tracked(baseline: &Tree, rel: &str) -> bool {
    if baseline.contains_key(rel) {
        return true;
    }
    let prefix = format!("{rel}/");
    baseline.keys().any(|k| k.starts_with(&prefix))
}

fn join_rel(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

fn format_display(prefix: &str, rel: &str) -> String {
    if prefix.is_empty() {
        rel.to_owned()
    } else {
        format!("{prefix}/{rel}")
    }
}

fn hash_file_no_link(path: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed());
    }
    let mut file = options.open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 32 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn record_file_fp(fp: &mut Sha256, label: &str, meta: &fs::Metadata, hash: &str) {
    record_meta_fp(fp, label, "file", meta);
    fp.update(hash.as_bytes());
    fp.update(b"\0");
}

fn record_meta_fp(fp: &mut Sha256, label: &str, kind: &str, meta: &fs::Metadata) {
    fp.update(kind.as_bytes());
    fp.update(b"\0");
    fp.update(label.as_bytes());
    fp.update(b"\0");
    fp.update(meta.len().to_le_bytes());
    if let Ok(modified) = meta.modified()
        && let Ok(dur) = modified.duration_since(UNIX_EPOCH)
    {
        fp.update(dur.as_secs().to_le_bytes());
        fp.update(dur.subsec_nanos().to_le_bytes());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        fp.update(meta.ctime().to_le_bytes());
        fp.update(meta.ctime_nsec().to_le_bytes());
    }
    fp.update(b"\0");
}

#[cfg(test)]
fn blob_hash(bytes: &[u8]) -> String {
    crate::shared_group::sha256_hex(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared_workspace_v2::types::FileEntry;
    use std::process::Command;

    fn test_home() -> (tempfile::TempDir, HomeLayout) {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init");
        (temp, home)
    }

    #[test]
    fn clean_checkout_with_internal_cccc_dir_has_no_unsynced_items() {
        let (_temp, home) = test_home();
        let wire_id = "g_clean";
        let project = home.root().join("workspaces").join(wire_id).join("project");
        fs::create_dir_all(project.join(".cccc/conflicts/c1")).unwrap();
        fs::write(project.join("README.md"), b"hello").unwrap();
        fs::write(project.join(".cccc/conflicts/c1/base"), b"base").unwrap();
        fs::write(project.join(".cccc/conflicts/c1/ours"), b"ours").unwrap();

        let mut baseline = Tree::new();
        baseline.insert(
            "README.md".into(),
            FileEntry {
                blob: blob_hash(b"hello"),
                executable: false,
            },
        );
        let managed = managed_workspace_dir(&home, wire_id).expect("managed");
        let mut baselines = BTreeMap::new();
        baselines.insert(fs::canonicalize(&project).unwrap(), baseline);

        let audit = inspect_managed_dir(&managed, &baselines, true).unwrap();
        assert!(audit.items.is_empty(), "{:?}", audit.items);
    }

    #[test]
    fn real_git_repo_and_nested_git_file_are_listed_collapsed_and_fingerprinted() {
        let (_temp, home) = test_home();
        let wire_id = "g_git";
        let project = home.root().join("workspaces").join(wire_id).join("project");
        fs::create_dir_all(project.join("sub")).unwrap();
        fs::write(project.join("README.md"), b"synced\n").unwrap();

        let run_git = |args: &[&str]| {
            let status = Command::new("git")
                .args(args)
                .current_dir(&project)
                .env("GIT_AUTHOR_NAME", "Tester")
                .env("GIT_AUTHOR_EMAIL", "tester@example.com")
                .env("GIT_COMMITTER_NAME", "Tester")
                .env("GIT_COMMITTER_EMAIL", "tester@example.com")
                .status()
                .expect("run git");
            assert!(status.success(), "git {args:?} failed");
        };
        run_git(&["init"]);
        run_git(&["add", "README.md"]);
        run_git(&["commit", "-m", "local commit"]);
        // Also simulate a submodule / worktree `.git` file at a nested level.
        fs::write(project.join("sub/.git"), b"gitdir: ../.git/modules/sub\n").unwrap();

        let mut baseline = Tree::new();
        baseline.insert(
            "README.md".into(),
            FileEntry {
                blob: blob_hash(b"synced\n"),
                executable: false,
            },
        );
        let managed = managed_workspace_dir(&home, wire_id).expect("managed");
        let mut baselines = BTreeMap::new();
        baselines.insert(fs::canonicalize(&project).unwrap(), baseline);

        let before = inspect_managed_dir(&managed, &baselines, true).unwrap();
        let paths: Vec<&str> = before.items.iter().map(|i| i.path.as_str()).collect();
        assert!(
            paths.contains(&".git/"),
            "must collapse .git dir: {paths:?}"
        );
        assert!(
            paths.contains(&"sub/.git"),
            "must list nested .git file: {paths:?}"
        );
        assert!(
            !paths
                .iter()
                .any(|p| p.starts_with(".git/") && *p != ".git/"),
            ".git directory must be collapsed into one row: {paths:?}"
        );

        // Creating a local git branch mutates `.git` and must change the fingerprint.
        run_git(&["branch", "local-only-branch"]);
        let after = inspect_managed_dir(&managed, &baselines, true).unwrap();
        assert_ne!(before.fingerprint, after.fingerprint);
    }

    #[test]
    fn lists_cccc_temp_backups_and_unfinished_conflict_merged_including_under_ignored_dirs() {
        let (_temp, home) = test_home();
        let wire_id = "g_special";
        let project = home.root().join("workspaces").join(wire_id).join("project");
        fs::create_dir_all(project.join(".cccc/conflicts/c1")).unwrap();
        fs::create_dir_all(project.join("node_modules/.cccc/conflicts/c2")).unwrap();
        fs::write(project.join(".gitignore"), b"node_modules/\n").unwrap();
        fs::write(project.join(".cccc-old-backup"), b"replaced original").unwrap();
        fs::write(project.join(".cccc/conflicts/c1/merged"), b"agent merge").unwrap();
        fs::write(
            project.join("node_modules/.cccc/conflicts/c2/merged"),
            b"nested merge",
        )
        .unwrap();
        fs::write(project.join("node_modules/.cccc-old-nm"), b"nm backup").unwrap();

        let mut baseline = Tree::new();
        baseline.insert(
            ".gitignore".into(),
            FileEntry {
                blob: blob_hash(b"node_modules/\n"),
                executable: false,
            },
        );
        let managed = managed_workspace_dir(&home, wire_id).expect("managed");
        let mut baselines = BTreeMap::new();
        baselines.insert(fs::canonicalize(&project).unwrap(), baseline);

        let before = inspect_managed_dir(&managed, &baselines, true).unwrap();
        let paths: Vec<&str> = before.items.iter().map(|i| i.path.as_str()).collect();
        assert!(paths.contains(&".cccc-old-backup"), "{paths:?}");
        assert!(paths.contains(&".cccc/conflicts/c1/merged"), "{paths:?}");
        assert!(
            paths.contains(&"node_modules/.cccc/conflicts/c2/merged"),
            "{paths:?}"
        );
        assert!(paths.contains(&"node_modules/"), "{paths:?}");

        // Changing the unfinished merged file must change the fingerprint.
        fs::write(project.join(".cccc/conflicts/c1/merged"), b"edited merge").unwrap();
        let after = inspect_managed_dir(&managed, &baselines, true).unwrap();
        assert_ne!(before.fingerprint, after.fingerprint);
    }

    #[test]
    fn collapses_ignored_dirs_lists_env_and_unsaved_edits_and_detects_later_changes() {
        let (_temp, home) = test_home();
        let wire_id = "g_dirty";
        let project = home.root().join("workspaces").join(wire_id).join("project");
        fs::create_dir_all(project.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(project.join("target/debug")).unwrap();
        fs::write(project.join(".gitignore"), b"node_modules/\ntarget/\n").unwrap();
        fs::write(project.join("node_modules/pkg/a.js"), b"1").unwrap();
        fs::write(project.join("node_modules/pkg/b.js"), b"2").unwrap();
        fs::write(project.join("target/debug/bin"), b"3").unwrap();
        fs::write(project.join(".env"), b"SECRET=1").unwrap();
        fs::write(project.join("main.rs"), b"edited").unwrap();

        let mut baseline = Tree::new();
        baseline.insert(
            ".gitignore".into(),
            FileEntry {
                blob: blob_hash(b"node_modules/\ntarget/\n"),
                executable: false,
            },
        );
        baseline.insert(
            "main.rs".into(),
            FileEntry {
                blob: blob_hash(b"original"),
                executable: false,
            },
        );
        let managed = managed_workspace_dir(&home, wire_id).expect("managed");
        let mut baselines = BTreeMap::new();
        baselines.insert(fs::canonicalize(&project).unwrap(), baseline);

        let before = inspect_managed_dir(&managed, &baselines, true).unwrap();
        let paths: Vec<&str> = before.items.iter().map(|i| i.path.as_str()).collect();
        assert!(paths.contains(&"node_modules/"), "{paths:?}");
        assert!(paths.contains(&"target/"), "{paths:?}");
        assert!(paths.contains(&".env"), "{paths:?}");
        assert!(paths.contains(&"main.rs"), "{paths:?}");
        assert!(
            !paths
                .iter()
                .any(|p| p.contains("a.js") || p.contains("b.js")),
            "ignored directory must collapse into a single row: {paths:?}"
        );

        fs::write(project.join("extra.txt"), b"new file").unwrap();
        let after = inspect_managed_dir(&managed, &baselines, true).unwrap();
        assert_ne!(before.fingerprint, after.fingerprint);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_root_and_unlinks_internal_symlinks_without_deleting_external_files() {
        let (temp, home) = test_home();
        let external = temp.path().join("external_project");
        fs::create_dir_all(&external).unwrap();
        fs::write(external.join("precious.txt"), b"do not delete").unwrap();

        let workspaces = home.root().join("workspaces");
        fs::create_dir_all(&workspaces).unwrap();
        std::os::unix::fs::symlink(&external, workspaces.join("g_link")).unwrap();
        assert!(managed_workspace_dir(&home, "g_link").is_none());
        remove_managed_dir_no_follow(&home, "g_link").unwrap();
        assert!(external.join("precious.txt").is_file());

        let real = workspaces.join("g_real");
        fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&external, real.join("ext_link")).unwrap();
        remove_managed_dir_no_follow(&home, "g_real").unwrap();
        assert!(!real.exists());
        assert_eq!(
            fs::read(external.join("precious.txt")).unwrap(),
            b"do not delete"
        );
    }
}
