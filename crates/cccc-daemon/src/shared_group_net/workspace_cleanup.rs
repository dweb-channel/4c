//! Preview and safe cleanup of a member's managed `CCCC_HOME/workspaces/<wire>`
//! directory when deleting a shared Group.
use super::{departures, load_peers, shared_dir};
use cccc_core::HomeLayout;
use cccc_core::fs::read_json;
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::shared_group::SharedGroupStore;
use cccc_core::shared_workspace_v2::Tree;
use cccc_core::shared_workspace_v2::checkout::Checkout;
use cccc_core::shared_workspace_v2::local_cleanup::{
    self, UnsyncedItem, UnsyncedKind, UnsyncedReason,
};
use cccc_core::shared_workspace_v2::store::WorkspaceStore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;

const MAX_PREVIEW_ITEMS: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WorkspaceAction {
    /// Default when a caller omits the choice: keep the folder.
    #[default]
    Keep,
    /// Delete only if a fresh re-check confirms everything is synced and unchanged.
    Auto,
    /// Delete if a fresh re-check confirms nothing changed since the preview.
    Delete,
}

impl WorkspaceAction {
    pub(crate) fn parse(raw: Option<&str>) -> Result<Self, &'static str> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("keep") => Ok(Self::Keep),
            Some("auto") => Ok(Self::Auto),
            Some("delete") => Ok(Self::Delete),
            Some(_) => Err("workspace_action must be keep, auto, or delete"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DeleteWorkspacePreview {
    pub group_id: String,
    pub shared_member: bool,
    pub is_owner: bool,
    pub has_managed_workspace: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_path: Option<String>,
    pub safe_to_delete_workspace: bool,
    pub owner_reachable: bool,
    pub unsynced_total: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsynced_items: Vec<UnsyncedItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_fingerprint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorkspaceCleanupOutcome {
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl WorkspaceCleanupOutcome {
    fn none() -> Self {
        Self {
            status: "none",
            path: None,
            message: None,
        }
    }
}

/// Inspect a Group before deletion to tell the UI whether a member's managed
/// `CCCC_HOME/workspaces/<wire>` directory exists and has any unsynced content.
pub(crate) fn preview(home: &HomeLayout, local_id: &str) -> io::Result<DeleteWorkspacePreview> {
    let mut out = DeleteWorkspacePreview {
        group_id: local_id.to_owned(),
        ..Default::default()
    };
    let Some(store) = SharedGroupStore::for_local(home, local_id)? else {
        return Ok(out);
    };
    let Ok(roster) = store.roster() else {
        return Ok(out);
    };
    let Ok(identity) = InstanceIdentity::load(home) else {
        return Ok(out);
    };
    let wire_id = store.wire_id().to_owned();
    let is_owner = roster.owner_key == identity.public_key_b64;
    out.is_owner = is_owner;
    if is_owner {
        // Owner's managed workspace may hold the only merged result; keep it for now.
        return Ok(out);
    }
    let Some(own) = roster.member_by_key(&identity.public_key_b64) else {
        return Ok(out);
    };
    out.shared_member = true;

    let Some(managed_dir) = local_cleanup::managed_workspace_dir(home, &wire_id) else {
        return Ok(out);
    };
    out.has_managed_workspace = true;
    out.workspace_path = Some(managed_dir.to_string_lossy().into_owned());

    let folder_root = shared_dir(home).join(&wire_id).join("folder");
    let has_folder_store = folder_root.join("checkouts.json").is_file();

    let mut checkout_baselines = BTreeMap::<PathBuf, Tree>::new();
    let mut unreached_items = Vec::<UnsyncedItem>::new();
    let mut local_own_seq: u64 = 0;
    let mut owner_confirmed_seq: u64 = 0;
    let mut owner_reachable = true;
    let mut all_saves_reached_owner = true;

    if has_folder_store
        && let Ok(mut engine) = WorkspaceStore::read_engine(&folder_root, roster.clone())
    {
        if let Some((seq, local_id_hash)) = engine.author_heads().get(&own.handle).cloned() {
            local_own_seq = seq;
            if seq > 0 {
                let owner = roster.owner();
                let peers = load_peers(home, &wire_id);
                let owner_addrs = peers
                    .addresses
                    .get(&owner.handle)
                    .cloned()
                    .unwrap_or_default();
                match departures::query_owner_workspace_heads(
                    home,
                    &wire_id,
                    &owner.key,
                    &owner_addrs,
                ) {
                    Some(heads) => {
                        owner_reachable = true;
                        let confirmed = heads.get(&own.handle).is_some_and(|(oseq, oid)| {
                            *oseq > seq || (*oseq == seq && *oid == local_id_hash)
                        });
                        owner_confirmed_seq =
                            heads.get(&own.handle).map(|(oseq, _)| *oseq).unwrap_or(0);
                        if !confirmed {
                            all_saves_reached_owner = false;
                            collect_unreached_paths(
                                &engine,
                                &own.handle,
                                owner_confirmed_seq + 1,
                                &mut unreached_items,
                            );
                        }
                    }
                    None => {
                        owner_reachable = false;
                        all_saves_reached_owner = false;
                        collect_unreached_paths(&engine, &own.handle, 1, &mut unreached_items);
                    }
                }
            }
        }

        let checkouts: Vec<Checkout> =
            read_json(&folder_root.join("checkouts.json")).unwrap_or_default();
        let main_tree = engine.head_state().ok().map(|state| state.tree);
        for checkout in checkouts {
            let canon = std::fs::canonicalize(&checkout.root).unwrap_or(checkout.root.clone());
            if !canon.starts_with(&managed_dir) {
                continue;
            }
            let baseline = if checkout.base_heads.is_empty() {
                main_tree.clone()
            } else {
                engine
                    .tree_at_heads(&checkout.base_heads)
                    .ok()
                    .or_else(|| main_tree.clone())
            };
            if let Some(tree) = baseline {
                checkout_baselines.insert(canon, tree);
            }
        }
    }

    let audit =
        local_cleanup::inspect_managed_dir(&managed_dir, &checkout_baselines, has_folder_store)?;

    let mut combined = audit.items;
    combined.extend(unreached_items);
    combined.sort();
    combined.dedup_by(|a, b| a.path == b.path && a.kind == b.kind);

    let mut fp = Sha256::new();
    fp.update(audit.fingerprint.as_bytes());
    fp.update(b"\0");
    fp.update(local_own_seq.to_le_bytes());
    fp.update(owner_confirmed_seq.to_le_bytes());
    fp.update([u8::from(all_saves_reached_owner)]);
    let combined_fp = format!("{:x}", fp.finalize());

    out.owner_reachable = owner_reachable;
    out.unsynced_total = combined.len();
    out.safe_to_delete_workspace = all_saves_reached_owner && combined.is_empty();
    out.unsynced_items = combined.into_iter().take(MAX_PREVIEW_ITEMS).collect();
    out.workspace_fingerprint = Some(combined_fp);
    Ok(out)
}

fn collect_unreached_paths(
    engine: &cccc_core::shared_workspace_v2::WorkspaceEngine,
    author: &str,
    from_seq: u64,
    out: &mut Vec<UnsyncedItem>,
) {
    let mut paths = BTreeSet::<String>::new();
    let mut prev_tree: Option<&Tree> = from_seq
        .checked_sub(1)
        .filter(|&seq| seq > 0)
        .and_then(|seq| engine.author_save(author, seq))
        .and_then(|id| engine.record(id))
        .map(|rec| &rec.tree);
    for rec in engine.author_records(author, from_seq) {
        if let Some(prev) = prev_tree {
            for (path, entry) in &rec.tree {
                if prev.get(path) != Some(entry) {
                    paths.insert(path.clone());
                }
            }
            for path in prev.keys() {
                if !rec.tree.contains_key(path) {
                    paths.insert(path.clone());
                }
            }
        } else {
            for path in rec.tree.keys() {
                paths.insert(path.clone());
            }
        }
        prev_tree = Some(&rec.tree);
    }
    if paths.is_empty() {
        out.push(UnsyncedItem {
            path: "project/".into(),
            kind: UnsyncedKind::Dir,
            reason: UnsyncedReason::UnreachedOwner,
        });
    } else {
        for path in paths {
            out.push(UnsyncedItem {
                path,
                kind: UnsyncedKind::File,
                reason: UnsyncedReason::UnreachedOwner,
            });
        }
    }
}

/// Re-check and optionally delete a member's managed `CCCC_HOME/workspaces/<wire>`
/// directory after actors and sync have stopped, before `purge_local` removes `folder/`.
/// Never returns an error that would fail `group_delete`.
pub(crate) fn execute_after_stop(
    home: &HomeLayout,
    local_id: &str,
    action: WorkspaceAction,
    expected_fingerprint: Option<&str>,
) -> WorkspaceCleanupOutcome {
    let Ok(Some(store)) = SharedGroupStore::for_local(home, local_id) else {
        return WorkspaceCleanupOutcome::none();
    };
    let wire_id = store.wire_id().to_owned();
    let preview = match preview(home, local_id) {
        Ok(preview) => preview,
        Err(error) => {
            tracing::warn!(%error, group_id = local_id, "failed to re-check managed workspace before delete");
            return WorkspaceCleanupOutcome {
                status: "kept_changed",
                path: None,
                message: Some("Could not verify workspace files; kept folder safely.".into()),
            };
        }
    };
    if preview.is_owner {
        let managed = local_cleanup::managed_workspace_dir(home, &wire_id);
        return WorkspaceCleanupOutcome {
            status: if managed.is_some() {
                "kept_owner"
            } else {
                "none"
            },
            path: managed.map(|p| p.to_string_lossy().into_owned()),
            message: None,
        };
    }
    if !preview.shared_member || !preview.has_managed_workspace {
        return WorkspaceCleanupOutcome::none();
    }
    let path = preview.workspace_path.clone();

    match action {
        WorkspaceAction::Keep => WorkspaceCleanupOutcome {
            status: "kept",
            path,
            message: None,
        },
        WorkspaceAction::Auto => {
            let fingerprint_ok = expected_fingerprint
                .is_none_or(|expected| preview.workspace_fingerprint.as_deref() == Some(expected));
            if !preview.safe_to_delete_workspace || !fingerprint_ok {
                return WorkspaceCleanupOutcome {
                    status: "kept_changed",
                    path,
                    message: Some(
                        "Workspace files changed or have unsynced content; kept the folder.".into(),
                    ),
                };
            }
            delete_folder_best_effort(home, &wire_id, path)
        }
        WorkspaceAction::Delete => {
            let Some(expected) = expected_fingerprint.filter(|s| !s.trim().is_empty()) else {
                return WorkspaceCleanupOutcome {
                    status: "kept_changed",
                    path,
                    message: Some("Workspace verification token missing; kept the folder.".into()),
                };
            };
            if preview.workspace_fingerprint.as_deref() != Some(expected) {
                return WorkspaceCleanupOutcome {
                    status: "kept_changed",
                    path,
                    message: Some(
                        "Workspace files changed after confirmation; kept the folder.".into(),
                    ),
                };
            }
            delete_folder_best_effort(home, &wire_id, path)
        }
    }
}

fn delete_folder_best_effort(
    home: &HomeLayout,
    wire_id: &str,
    path: Option<String>,
) -> WorkspaceCleanupOutcome {
    match local_cleanup::remove_managed_dir_no_follow(home, wire_id) {
        Ok(()) => WorkspaceCleanupOutcome {
            status: "deleted",
            path,
            message: None,
        },
        Err(error) => {
            tracing::warn!(%error, wire_id, "failed to delete managed workspace directory");
            WorkspaceCleanupOutcome {
                status: "delete_failed",
                path,
                message: Some(format!(
                    "Group deleted, but folder could not be removed: {error}"
                )),
            }
        }
    }
}
