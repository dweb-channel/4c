//! What one Group occupies under `CCCC_HOME`, including browser data kept outside its
//! own directory.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::HomeLayout;
use crate::group::validate_group_id;

/// Browser data of exactly this Group. Shared sign-ins live beside these directories
/// under names that are not Group ids, so they can never be selected here.
fn browser_dirs(home: &HomeLayout, group_id: &str) -> io::Result<[PathBuf; 3]> {
    validate_group_id(group_id)?;
    Ok([
        "state/presentation_browser",
        "state/web_model_browser",
        "browser-profiles/web-model",
    ]
    .map(|parent| home.root().join(parent).join(group_id)))
}

/// Bytes on disk that deleting the Group frees. Unreadable entries count as zero, and
/// symlinks are never followed.
pub fn reclaimable_bytes(home: &HomeLayout, group_id: &str) -> io::Result<u64> {
    let browser = browser_dirs(home, group_id)?;
    let group = home.groups_dir().join(group_id);
    Ok(browser
        .iter()
        .chain([&group])
        .map(|dir| tree_bytes(dir))
        .sum())
}

/// Removes a deleted Group's browser data. Does nothing while the Group still exists.
/// A browser that is still closing may write again, so callers may repeat this.
pub fn remove_browser_data(home: &HomeLayout, group_id: &str) -> io::Result<()> {
    let dirs = browser_dirs(home, group_id)?;
    if home.groups_dir().join(group_id).try_exists()? {
        return Ok(());
    }
    let mut result = Ok(());
    for dir in dirs {
        if let Err(error) = fs::remove_dir_all(&dir)
            && error.kind() != io::ErrorKind::NotFound
        {
            result = Err(io::Error::new(
                error.kind(),
                format!("could not remove {}: {error}", dir.display()),
            ));
        }
    }
    result
}

fn tree_bytes(root: &Path) -> u64 {
    if !fs::symlink_metadata(root).is_ok_and(|metadata| metadata.is_dir()) {
        return 0;
    }
    let mut total = 0;
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            // `DirEntry::metadata` describes a symlink itself, not its target.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                pending.push(entry.path());
            } else {
                total += disk_bytes(&metadata);
            }
        }
    }
    total
}

#[cfg(unix)]
fn disk_bytes(metadata: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(metadata) * 512
}

#[cfg(not(unix))]
fn disk_bytes(metadata: &fs::Metadata) -> u64 {
    metadata.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GroupStore;

    #[test]
    fn only_a_deleted_groups_own_browser_data_is_removed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let doomed = store.create("doomed", "").expect("group").group_id;
        let kept = store.create("kept", "").expect("group").group_id;
        let file = |parent: &str, name: &str| {
            let dir = home.root().join(parent).join(name);
            fs::create_dir_all(&dir).expect("dir");
            fs::write(dir.join("data"), vec![1_u8; 64 * 1024]).expect("data");
            dir
        };
        let before = reclaimable_bytes(&home, &doomed).expect("size");
        let own = [
            file("state/presentation_browser", &doomed),
            file("state/web_model_browser", &doomed),
            file("browser-profiles/web-model", &doomed),
        ];
        let others = [
            file("state/presentation_browser", &kept),
            file("state/web_model_browser", "_shared"),
            file("state/web_model_browser", "window_placements"),
        ];
        assert!(reclaimable_bytes(&home, &doomed).expect("size") >= before + 3 * 64 * 1024);

        remove_browser_data(&home, &doomed).expect("existing Group");
        assert!(own.iter().all(|dir| dir.exists()), "the Group still exists");

        store.delete(&doomed).expect("delete");
        remove_browser_data(&home, &doomed).expect("remove");
        assert!(own.iter().all(|dir| !dir.exists()));
        assert!(others.iter().all(|dir| dir.join("data").exists()));
        remove_browser_data(&home, &doomed).expect("repeat");
        assert!(remove_browser_data(&home, "_shared").is_err());
        assert!(remove_browser_data(&home, "../g_escape").is_err());
    }
}
