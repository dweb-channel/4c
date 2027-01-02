use super::super::wake;
use super::folders::update_folders;
use super::{QUIET, attend, other, own_handle, with_store};
use cccc_core::HomeLayout;
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::shared_workspace_v2::history::{self, To};
use cccc_core::shared_workspace_v2::resolve::{self, Keep, OpenConflict};
use std::io;

const SHOWN_DIFF: usize = 128 * 1024;
const SHOWN_CHANGES: usize = 50;
const SHOWN_FILES: usize = 20;
pub(super) const SHOWN_CONFLICTS: usize = 100;

/// Both versions of one conflict, compared.
pub fn compare_conflict(
    home: &HomeLayout,
    group_id: &str,
    id: &str,
) -> io::Result<serde_json::Value> {
    let (conflict, diff) = with_store(home, group_id, |store, _| {
        resolve::compare(store, id).map_err(other)
    })?;
    let mut value = conflict_json(&conflict);
    let (diff, truncated) = shown(diff);
    value["truncated"] = serde_json::json!(truncated);
    value["diff"] = serde_json::json!(diff);
    Ok(value)
}

/// A comparison as far as it is shown, and whether something was left out.
fn shown(diff: Option<String>) -> (Option<String>, bool) {
    let long = diff.as_ref().is_some_and(|d| d.len() > SHOWN_DIFF);
    let diff = diff.map(|mut diff| {
        diff.truncate(diff.floor_char_boundary(SHOWN_DIFF));
        diff
    });
    (diff, long)
}

fn kind(kind: history::Kind) -> &'static str {
    match kind {
        history::Kind::Added => "added",
        history::Kind::Changed => "changed",
        history::Kind::Deleted => "deleted",
        history::Kind::Kept => "kept",
    }
}

/// Changes in the shared folder, newest first.
pub fn folder_history(
    home: &HomeLayout,
    group_id: &str,
    before: Option<&str>,
    merges: bool,
    limit: usize,
) -> io::Result<serde_json::Value> {
    let page = with_store(home, group_id, |store, _| {
        history::history(store, before, merges, limit.clamp(1, SHOWN_CHANGES)).map_err(other)
    })?;
    let changes: Vec<_> = page
        .changes
        .into_iter()
        .map(|change| {
            let files: Vec<_> = change
                .files
                .iter()
                .take(SHOWN_FILES)
                .map(|f| serde_json::json!({"path": f.path, "change": kind(f.kind), "latest": f.latest}))
                .collect();
            serde_json::json!({
                "id": change.id,
                "author": change.author,
                "agent": change.agent,
                "received_at": change.received_at,
                "kind": if change.merged { "merge" } else { "edit" },
                "files": files,
                "file_count": change.files.len(),
                "changed_since": change.files.iter().filter(|f| !f.latest).count(),
            })
        })
        .collect();
    Ok(serde_json::json!({
        "changes": changes, "next": page.next, "version": page.version,
    }))
}

/// One file of one change.
pub fn folder_change(
    home: &HomeLayout,
    group_id: &str,
    id: &str,
    path: &str,
) -> io::Result<serde_json::Value> {
    let detail = with_store(home, group_id, |store, _| {
        history::change(store, id, path).map_err(other)
    })?;
    let (diff, truncated) = shown(detail.diff);
    let other = detail.other.map(|other| {
        let (diff, truncated) = shown(other.diff);
        serde_json::json!({
            "author": other.author,
            "agent": other.agent,
            "deleted": other.deleted,
            "diff": diff,
            "truncated": truncated,
        })
    });
    Ok(serde_json::json!({
        "path": detail.file.path,
        "change": kind(detail.file.kind),
        "latest": detail.file.latest,
        "diff": diff,
        "truncated": truncated,
        "now": detail.now,
        "other": other,
    }))
}

/// Bring back an earlier version for everyone. Returns how many files that changed.
pub fn folder_restore(
    home: &HomeLayout,
    group_id: &str,
    id: &str,
    path: Option<&str>,
    to: To,
    now: Option<&str>,
) -> io::Result<usize> {
    let identity = InstanceIdentity::load(home)?;
    // Edits that are not saved yet merge with it instead of getting lost.
    update_folders(home, group_id, QUIET, None)?;
    let files = with_store(home, group_id, |store, _| {
        let author = own_handle(store, &identity)?;
        history::restore(store, &identity, &author, id, path, to, now).map_err(other)
    })?;
    update_folders(home, group_id, QUIET, None)?;
    attend(home, group_id);
    wake(home);
    Ok(files)
}

pub(super) fn conflict_json(conflict: &OpenConflict) -> serde_json::Value {
    let record = &conflict.record;
    serde_json::json!({
        "id": record.id,
        "kind": record.kind,
        "path": record.chosen.path,
        "other_path": record.other.path,
        // What the person sees now, sent back with their choice.
        "now": conflict.seen(),
        "author": record.chosen.origin.author,
        "agent": record.chosen.origin.agent,
        "other_author": record.other.origin.author,
        "other_agent": record.other.origin.agent,
        "other_deleted": record.other.entry.is_none(),
        "same": conflict.is_same(),
        "can_swap": conflict.can_swap(),
        "can_keep_both": conflict.can_keep_both(),
    })
}

/// Settle one conflict for everyone.
pub fn resolve_conflict(
    home: &HomeLayout,
    group_id: &str,
    id: &str,
    seen: Option<&str>,
    keep: Keep,
) -> io::Result<()> {
    let identity = InstanceIdentity::load(home)?;
    with_store(home, group_id, |store, _| {
        let author = own_handle(store, &identity)?;
        resolve::resolve(store, &identity, &author, id, seen, keep).map_err(other)
    })?;
    update_folders(home, group_id, QUIET, None)?;
    attend(home, group_id);
    wake(home);
    Ok(())
}
