use super::super::wake;
use super::history_api::{SHOWN_CONFLICTS, conflict_json};
use super::{
    QUIET, Running, attend, checkouts_path, drafts, has_folder, lock, merges, other, own_handle,
    pace, root, slot, with_history, with_store,
};
use cccc_core::fs::{read_json, write_secret_json};
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::shared_group::SharedGroupStore;
use cccc_core::shared_group::join_key::validate_group_id;
use cccc_core::shared_workspace_v2::checkout::{self, Checkout, Deletions, Options, Report, Step};
use cccc_core::shared_workspace_v2::resolve;
use cccc_core::shared_workspace_v2::store::WorkspaceStore;
use cccc_core::shared_workspace_v2::{DeleteGuardReason, WorkspaceCutoffs};
use cccc_core::{GroupStore, HomeLayout};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Keep `folder` in step with the Group's shared folder from now on.
pub fn add_folder(home: &HomeLayout, group_id: &str, agent: &str, folder: &Path) -> io::Result<()> {
    add(home, group_id, agent, folder, Vec::new())
}

/// `base` is the version that the files in the folder build on.
fn add(
    home: &HomeLayout,
    group_id: &str,
    agent: &str,
    folder: &Path,
    base: Vec<String>,
) -> io::Result<()> {
    validate_group_id(group_id)?;
    std::fs::create_dir_all(folder)?;
    let folder = folder.canonicalize()?;
    let slot = slot(home, group_id);
    let _guard = lock(&slot);
    let path = checkouts_path(home, group_id);
    let mut list: Vec<Checkout> = if path.try_exists()? {
        read_json(&path)?
    } else {
        Vec::new()
    };
    if let Some(found) = list
        .iter()
        .find(|c| c.root.starts_with(&folder) || folder.starts_with(&c.root))
    {
        if found.root == folder && found.agent == agent {
            return Ok(());
        }
        return Err(other("this folder is already part of the shared folder"));
    }
    if list.iter().any(|c| c.agent == agent) {
        return Err(other("this agent already has a folder"));
    }
    list.push(Checkout {
        agent: agent.to_owned(),
        root: folder,
        base_heads: base,
    });
    write_secret_json(&path, &list)?;
    attend(home, group_id);
    Ok(())
}

#[must_use]
pub fn has_agent_folder(home: &HomeLayout, group_id: &str, agent: &str) -> bool {
    read_json::<Vec<Checkout>>(&checkouts_path(home, group_id))
        .is_ok_and(|list| list.iter().any(|c| c.agent == agent))
}

/// Local to one sharing generation. An inactive draft is an archive, not
/// evidence that migration has to start over.
pub(super) fn retired_drafts(
    home: &HomeLayout,
    group_id: &str,
) -> io::Result<BTreeMap<String, PathBuf>> {
    validate_group_id(group_id)?;
    match read_json(&root(home, group_id).join("retired_drafts.json")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        other => other,
    }
}

/// A registered checkout always takes precedence over this receipt, including
/// after an interruption between the receipt and the checkout-list write.
pub fn draft_retired(
    home: &HomeLayout,
    group_id: &str,
    agent: &str,
    folder: &Path,
) -> io::Result<bool> {
    let Some(saved) = retired_drafts(home, group_id)?.remove(agent) else {
        return Ok(false);
    };
    Ok(saved == folder.canonicalize()?)
}

/// All agents in this reconciliation use one normal background pass. Never
/// scan the whole project synchronously for each draft.
pub fn finish_agent_folders(home: &HomeLayout, group_id: &str, agents: BTreeSet<String>) {
    let slot = slot(home, group_id);
    let mut slot = lock(&slot);
    if !agents.is_subset(&slot.retiring) {
        attend(home, group_id);
    }
    slot.retiring = agents;
    // sync_group already schedules a pass. If it ran before the request
    // arrived, the wake above makes the next round pick it up.
}

/// Go on with an agent folder of the earlier version. `head` is the last version that was
/// uploaded from it.
pub fn continue_draft(
    home: &HomeLayout,
    group_id: &str,
    agent: &str,
    folder: &Path,
    head: &str,
) -> io::Result<()> {
    ready(home, group_id)?;
    // Without a sure base every difference counts as an edit made here. That may ask more,
    // but never undoes what others did.
    let base = drafts(home, group_id)?
        .list
        .remove(agent)
        .filter(|draft| draft.head == head)
        .map(|draft| draft.base);
    let base: Vec<String> = base.into_iter().collect();
    if !base.is_empty() {
        with_store(home, group_id, |store, _| {
            checkout::fill(store, folder, &base).map_err(other)
        })?;
    }
    add(home, group_id, agent, folder, base)?;
    wake(home);
    Ok(())
}

/// A member's folder waits for everything the owner started with. An older or empty version
/// would look like something to work on.
pub fn ready(home: &HomeLayout, group_id: &str) -> io::Result<()> {
    let own = InstanceIdentity::load(home)?.public_key_b64;
    let start = drafts(home, group_id)?.start;
    let arrived = with_history(home, group_id, |store| {
        let engine = store.engine();
        Ok(engine.roster().owner_key == own || engine.knows(&start))
    })?;
    if arrived {
        Ok(())
    } else {
        Err(other("the shared folder is still arriving"))
    }
}

/// Give an agent its own folder, or bring it up to date, before the agent starts.
pub fn open_agent_folder(
    home: &HomeLayout,
    group_id: &str,
    agent: &str,
    folder: &Path,
) -> io::Result<()> {
    if !active_agents(home, group_id)?.contains(agent) {
        return Err(other("this agent is not active"));
    }
    // A conversation explicitly returning to its draft keeps it active.
    lock(&slot(home, group_id)).retiring.remove(agent);
    let new = !has_agent_folder(home, group_id, agent);
    if new {
        ready(home, group_id)?;
        add_folder(home, group_id, agent, folder)?;
    }
    attend(home, group_id);
    let reports = update_folders(home, group_id, QUIET, None)?;
    match reports.into_iter().find(|(name, _)| name == agent) {
        Some((_, Err(error))) => Err(other(error)),
        Some((
            _,
            Ok(Report {
                step:
                    Step::Held(
                        DeleteGuardReason::AllFilesDeleted { .. }
                        | DeleteGuardReason::WorkspaceMissing { .. },
                    ),
                ..
            }),
        )) => Err(other(
            "the agent folder is empty or missing; restore it or confirm the deletion",
        )),
        // An agent goes on with its own unfinished work, but never starts in a new folder
        // that is not filled.
        Some((_, Ok(report))) if !new || report.step == Step::Current => Ok(()),
        _ => Err(other("the agent folder is not ready")),
    }
}

/// Agents that may write here now. A stopped or removed agent keeps its files and place.
fn active_agents(home: &HomeLayout, group_id: &str) -> io::Result<BTreeSet<String>> {
    let id = SharedGroupStore::new(home, group_id)?.local_id()?;
    let group = GroupStore::new(home.clone())?.load(&id)?;
    Ok(cccc_core::actors::visible(&group)
        .filter(|a| a.enabled)
        .map(|a| a.id.clone())
        .chain(["user".to_owned()])
        .collect())
}

/// The owner fixes the last save of every removed member that counts, like the last message
/// in the chat. Members pass this on, so later saves count nowhere. Whoever opens the history
/// does this first, so nothing that arrives after the removal can still count.
pub(super) fn end_removed(home: &HomeLayout, store: &mut WorkspaceStore) -> io::Result<()> {
    let engine = store.engine();
    let roster = engine.roster();
    let ended = |handle: &str| {
        engine
            .cutoffs()
            .and_then(|c| c.cutoff_for(handle))
            .is_some()
    };
    let mut removed = roster.members.iter().filter(|m| m.removed.is_some());
    if removed.all(|m| ended(&m.handle)) {
        return Ok(());
    }
    let identity = InstanceIdentity::load(home)?;
    if roster.owner_key != identity.public_key_b64 {
        return Ok(());
    }
    let (epoch, mut last) = engine
        .cutoffs()
        .map(|c| (c.epoch, c.final_seqs.clone()))
        .unwrap_or_default();
    let seqs = engine.author_seqs();
    for member in roster.members.iter().filter(|m| m.removed.is_some()) {
        let seq = seqs.get(&member.handle).copied().unwrap_or(0);
        last.entry(member.handle.clone()).or_insert(seq);
    }
    let mut next = WorkspaceCutoffs::create(roster, epoch + 1, last);
    next.sign(&identity).map_err(other)?;
    let engine = store.engine_mut();
    engine.apply_workspace_cutoffs(next).map_err(other)?;
    store.persist()
}

/// Save finished local edits and write other members' changes into every local folder.
pub(in super::super) fn update_folders(
    home: &HomeLayout,
    group_id: &str,
    quiet: Duration,
    decision: Option<(&str, Deletions<'_>)>,
) -> io::Result<Vec<(String, Result<Report, String>)>> {
    if SharedGroupStore::new(home, group_id)?.is_leaving() {
        // The files stay as they are.
        return Ok(Vec::new());
    }
    let identity = InstanceIdentity::load(home)?;
    let active = active_agents(home, group_id)?;
    with_store(home, group_id, |store, slot| {
        let author = own_handle(store, &identity)?;
        let path = checkouts_path(home, group_id);
        let mut list: Vec<Checkout> = read_json(&path)?;
        let before = list.clone();
        let mut reports = Vec::new();
        let mut finished = BTreeMap::new();
        for item in list.iter_mut().filter(|c| active.contains(&c.agent)) {
            let decision = decision.filter(|(agent, _)| *agent == item.agent);
            let options = Options {
                // Another agent may be in the middle of an edit.
                quiet: decision.map_or(quiet, |_| Duration::ZERO),
                deletions: decision.map_or(Deletions::Hold, |(_, deletions)| deletions),
            };
            let watch = slot.watches.entry(item.root.clone()).or_default();
            // One unreadable folder must not stop the others.
            let report = checkout::step(store, &identity, &author, item, watch, &options);
            if slot.retiring.contains(&item.agent)
                && item.agent != "user"
                && report.as_ref().is_ok_and(|r| r.step == Step::Current)
            {
                finished.insert(item.agent.clone(), item.root.clone());
            }
            reports.push((item.agent.clone(), report.map_err(|e| e.to_string())));
        }
        if list != before || !finished.is_empty() {
            store.persist()?;
            if !finished.is_empty() {
                let mut receipts = retired_drafts(home, group_id)?;
                receipts.extend(finished.clone());
                write_secret_json(&root(home, group_id).join("retired_drafts.json"), &receipts)?;
                list.retain(|c| !finished.contains_key(&c.agent));
            }
            write_secret_json(&path, &list)?;
            for (agent, folder) in &finished {
                slot.retiring.remove(agent);
                slot.watches.remove(folder);
            }
        }
        slot.last = reports
            .iter()
            .filter(|(name, _)| !finished.contains_key(name))
            .cloned()
            .collect();
        Ok(reports)
    })
}

/// What the person sees: each folder, why one is waiting, and open conflicts.
pub fn folder_status(home: &HomeLayout, group_id: &str) -> io::Result<serde_json::Value> {
    attend(home, group_id);
    if !has_folder(home, group_id) {
        return Ok(serde_json::json!({
            "started": false, "folders": [], "to_update": super::members_to_update(home, group_id)?,
        }));
    }
    let list: Vec<Checkout> = read_json(&checkouts_path(home, group_id))?;
    let (main, conflicts) = with_store(home, group_id, |store, _| {
        let main = store.engine_mut().head_state().map_err(other)?;
        Ok((main, resolve::open_conflicts(store).map_err(other)?))
    })?;
    let last = lock(&slot(home, group_id)).last.clone();
    let merging = merges::merging(home, group_id)?;
    let choose = merges::left_to_people(home, group_id, &conflicts)?;
    let folders: Vec<_> = list
        .iter()
        .map(|item| {
            let (state, detail) = match last.get(&item.agent) {
                None => ("starting", serde_json::Value::Null),
                Some(Err(error)) => ("error", serde_json::json!(error)),
                Some(Ok(report)) => match &report.step {
                    Step::Current => ("current", serde_json::Value::Null),
                    Step::Editing => ("editing", serde_json::Value::Null),
                    Step::Held(reason) => {
                        let mut detail = held(reason);
                        detail["id"] = serde_json::json!(report.missing);
                        ("held", detail)
                    }
                    Step::Blocked(path) => ("blocked", serde_json::json!(path)),
                },
            };
            let skipped = match last.get(&item.agent) {
                Some(Ok(report)) => serde_json::json!(report.skipped),
                _ => serde_json::json!([]),
            };
            serde_json::json!({
                "agent": item.agent, "path": item.root, "state": state, "detail": detail,
                "skipped": skipped, "up_to_date": item.base_heads == main.heads,
            })
        })
        .collect();
    Ok(serde_json::json!({
        "started": true,
        "folders": folders,
        "files": main.tree.len(),
        "version": main.tree_hash,
        "conflicts": conflicts.iter().take(SHOWN_CONFLICTS).map(|c| {
            let mut value = conflict_json(c);
            value["merging"] = serde_json::json!(merging.get(&c.record.id));
            // Agents settle the others.
            value["choose"] = serde_json::json!(choose.contains(&c.record.id));
            value
        }).collect::<Vec<_>>(),
        "conflict_count": conflicts.len(),
        "paused": main.paused_authors.keys().collect::<Vec<_>>(),
    }))
}

/// How many choices wait for the person here. `None` while the folder is busy, so nobody
/// waits for a long update.
#[must_use]
pub fn waiting_decisions(home: &HomeLayout, group_id: &str) -> Option<usize> {
    if !has_folder(home, group_id) {
        return Some(0);
    }
    let slot = slot(home, group_id);
    let mut slot = slot.try_lock().ok()?;
    let held = slot
        .last
        .values()
        .filter(|r| matches!(r, Ok(report) if matches!(report.step, Step::Held(_))))
        .count();
    // Not opened yet: the first background pass does that.
    let store = slot.store.as_mut()?;
    let open = resolve::open_conflicts(store).ok()?;
    if open.is_empty() {
        return Some(held);
    }
    Some(held + merges::left_to_people(home, group_id, &open).ok()?.len())
}

fn held(reason: &DeleteGuardReason) -> serde_json::Value {
    match reason {
        DeleteGuardReason::WorkspaceMissing { .. } => serde_json::json!({"missing": true}),
        DeleteGuardReason::AllFilesDeleted { previous_count } => {
            serde_json::json!({"deleted": previous_count, "of": previous_count})
        }
        DeleteGuardReason::MassDelete {
            deleted_count,
            previous_count,
            sample_paths,
        } => serde_json::json!({
            "deleted": deleted_count, "of": previous_count, "examples": sample_paths,
        }),
    }
}

/// The person decided about the files missing from this folder: they go for everyone, or
/// come back.
pub fn decide_deletions(
    home: &HomeLayout,
    group_id: &str,
    agent: &str,
    decision: Deletions<'_>,
) -> io::Result<()> {
    update_folders(home, group_id, QUIET, Some((agent, decision)))?;
    if decision == Deletions::Restore {
        // Look again, so the status is right at once.
        update_folders(home, group_id, QUIET, None)?;
    }
    attend(home, group_id);
    wake(home);
    Ok(())
}

/// Background pass for one Group. Never more than one at a time, and rarer while idle.
pub(in super::super) fn spawn_update(home: &HomeLayout, group_id: &str) {
    if !has_folder(home, group_id) {
        return;
    }
    let Some(started) = pace(home, group_id, |pace| pace.start(Instant::now())) else {
        return;
    };
    let Some(running) = Running::start(home, group_id, None) else {
        return;
    };
    let (home, group_id) = (home.clone(), group_id.to_owned());
    tokio::task::spawn_blocking(move || {
        let _running = running;
        let idle = background_pass(&home, &group_id);
        pace(&home, &group_id, |pace| {
            pace.finish(started, idle, Instant::now());
        });
    });
}

/// Returns whether there was nothing to do, and nothing to wait for.
pub(super) fn background_pass(home: &HomeLayout, group_id: &str) -> bool {
    let reports = match update_folders(home, group_id, QUIET, None) {
        Ok(reports) => reports,
        Err(error) => {
            tracing::warn!(%error, group_id, "could not update the shared folder");
            return false;
        }
    };
    if reports
        .iter()
        .any(|(_, r)| r.as_ref().is_ok_and(|r| r.saved.is_some()))
    {
        wake(home);
    }
    let mut idle = true;
    for (agent, report) in reports {
        match report {
            Ok(report) => {
                idle &= report.step == Step::Current
                    && report.saved.is_none()
                    && report.updated.is_empty();
            }
            Err(error) => {
                idle = false;
                tracing::warn!(group_id, agent, error, "could not update a shared folder");
            }
        }
    }
    match merges::run(home, group_id, merges::TURN, QUIET, merges::look) {
        // Agents that merge a file are followed closely.
        Ok(false) => idle && !merges::any(home, group_id),
        Ok(true) => {
            wake(home);
            false
        }
        Err(error) => {
            tracing::warn!(%error, group_id, "could not have a conflict merged");
            false
        }
    }
}
