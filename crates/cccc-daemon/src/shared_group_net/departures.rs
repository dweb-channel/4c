//! Durable departure notifications when a member or owner deletes a shared Group.
//!
//! Deleting a local Group removes `state/shared_groups/<group_id>` immediately so the
//! UI clears without waiting on offline peers. Only the minimal metadata required to
//! notify the owner (for a leaving member) or active members (for a dissolving owner)
//! is persisted under `state/shared_groups/pending_departures/<wire_group_id>.json`
//! until confirmed, surviving daemon restarts.
use super::{
    Request, Response, advertised, call, due, host, key_bytes, load_peers, local_addresses,
    note_reach, relay_url, shared_dir, wake,
};
use cccc_core::HomeLayout;
use cccc_core::fs::{read_json, with_exclusive_lock, write_secret_json};
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::shared_group::join_key::{
    MAX_ADDRESSES, MAX_RELAYS, direct_address, validate_group_id,
};
use cccc_core::shared_group::{Roster, SharedGroupStore, VersionVector};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Upper bound for best-effort online catch-up before deleting the local replica.
const DELETE_BEST_EFFORT_BUDGET: Duration = Duration::from_millis(1500);
const DELETE_RPC_TIMEOUT: Duration = Duration::from_millis(800);
const DELETE_POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum PendingDeparture {
    /// A member deleted its local replica and still needs the owner to mark it removed.
    MemberLeave {
        group_id: String,
        owner_key: String,
        #[serde(default)]
        owner_addresses: Vec<String>,
        created_at: String,
    },
    /// The owner dissolved and deleted a shared Group and still needs active members
    /// to receive the signed terminal roster so their replicas turn read-only.
    OwnerDissolve {
        group_id: String,
        roster: Roster,
        /// Active non-owner member public keys -> last known direct and relay addresses.
        #[serde(default)]
        targets: BTreeMap<String, Vec<String>>,
        created_at: String,
    },
}

impl PendingDeparture {
    fn group_id(&self) -> &str {
        match self {
            Self::MemberLeave { group_id, .. } | Self::OwnerDissolve { group_id, .. } => group_id,
        }
    }
}

fn dir(home: &HomeLayout) -> PathBuf {
    shared_dir(home).join("pending_departures")
}

fn lock_path(home: &HomeLayout) -> PathBuf {
    shared_dir(home).join("pending_departures.lock")
}

fn record_path(home: &HomeLayout, group_id: &str) -> io::Result<PathBuf> {
    validate_group_id(group_id)?;
    Ok(dir(home).join(format!("{group_id}.json")))
}

type DepartureLocks = Mutex<BTreeMap<(PathBuf, String), Arc<tokio::sync::Mutex<()>>>>;

/// Per-(home, wire_group_id) mutex serializing an in-flight `Leave` RPC against a
/// concurrent `begin_join`, so a stale `Leave` never arrives after a fresh rejoin.
fn in_flight_lock(home: &HomeLayout, group_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<DepartureLocks> = OnceLock::new();
    LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .entry((home.root().to_path_buf(), group_id.to_owned()))
        .or_default()
        .clone()
}

#[cfg(test)]
pub(super) fn in_flight_lock_for_test(
    home: &HomeLayout,
    group_id: &str,
) -> Arc<tokio::sync::Mutex<()>> {
    in_flight_lock(home, group_id)
}

/// Wait for any in-flight `MemberLeave` request for `group_id` to settle, then clear
/// its durable record so a subsequent rejoin cannot race with or be kicked by it.
pub(super) fn cancel_member_leave_for_join(home: &HomeLayout, group_id: &str) {
    let lock = in_flight_lock(home, group_id);
    if let Some(_guard) = try_block_on(lock.lock()) {
        clear_member_leave(home, group_id);
        return;
    }
    if tokio::runtime::Handle::try_current().is_err() {
        let _guard = lock.blocking_lock();
        clear_member_leave(home, group_id);
        return;
    }
    clear_member_leave(home, group_id);
}

/// Query the owner's current shared-folder author heads (`Ask::State`) with a short
/// timeout. Used by workspace cleanup to verify whether local saved edits actually
/// reached the owner (a `Left` reply alone does not prove it).
pub(super) fn query_owner_workspace_heads(
    home: &HomeLayout,
    group_id: &str,
    owner_key_b64: &str,
    owner_addresses: &[String],
) -> Option<BTreeMap<String, (u64, String)>> {
    if host().is_none() || local_addresses(home).is_empty() {
        return None;
    }
    let owner_key = key_bytes(owner_key_b64)?;
    let req = Request::Workspace {
        group_id: group_id.to_owned(),
        ask: super::workspace::Ask::State,
    };
    let reply = try_block_on(tokio::time::timeout(
        DELETE_RPC_TIMEOUT,
        call(home, owner_key, owner_addresses, &req),
    ))?;
    match reply {
        Ok(Ok(Response::Workspace {
            reply: super::workspace::Reply::State { heads, .. },
        })) => Some(heads),
        _ => None,
    }
}

fn load_unlocked(home: &HomeLayout, group_id: &str) -> Option<PendingDeparture> {
    let path = record_path(home, group_id).ok()?;
    let record = read_json::<PendingDeparture>(&path).ok()?;
    (record.group_id() == group_id).then_some(record)
}

fn save_record(home: &HomeLayout, record: &PendingDeparture) -> io::Result<()> {
    let path = record_path(home, record.group_id())?;
    with_exclusive_lock(&lock_path(home), || write_secret_json(&path, record))
}

fn remove_record(home: &HomeLayout, group_id: &str) -> io::Result<()> {
    let path = record_path(home, group_id)?;
    with_exclusive_lock(&lock_path(home), || match std::fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    })
}

/// Remove a pending member departure if the user begins joining the same Group again
/// so an old departure notice can never remove the freshly rejoined member.
pub(super) fn clear_member_leave(home: &HomeLayout, group_id: &str) {
    let Ok(path) = record_path(home, group_id) else {
        return;
    };
    let _ = with_exclusive_lock(&lock_path(home), || {
        if matches!(
            read_json::<PendingDeparture>(&path),
            Ok(PendingDeparture::MemberLeave { .. })
        ) {
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    });
}

pub(super) fn list(home: &HomeLayout) -> Vec<PendingDeparture> {
    let Ok(entries) = std::fs::read_dir(dir(home)) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(record) = read_json::<PendingDeparture>(&entry.path()) else {
            continue;
        };
        if record_path(home, record.group_id()).ok().as_deref() == Some(entry.path().as_path()) {
            records.push(record);
        }
    }
    records
}

pub(super) fn has_any(home: &HomeLayout) -> bool {
    !list(home).is_empty()
}

/// Relay URLs embedded in pending departures so the endpoint can still reach the
/// owner or remaining members even after the user deleted their last shared Group.
pub(super) fn relay_hints(home: &HomeLayout) -> Vec<String> {
    let mut out = Vec::new();
    for record in list(home) {
        match record {
            PendingDeparture::MemberLeave {
                owner_addresses, ..
            } => out.extend(owner_addresses.iter().filter_map(|raw| relay_url(raw))),
            PendingDeparture::OwnerDissolve { targets, .. } => {
                for addrs in targets.values() {
                    out.extend(addrs.iter().filter_map(|raw| relay_url(raw)));
                }
            }
        }
    }
    out
}

fn sanitize_addresses(advertised: &[String]) -> Vec<String> {
    let mut addresses: Vec<String> = advertised
        .iter()
        .filter(|address| direct_address(address).is_some())
        .take(MAX_ADDRESSES)
        .cloned()
        .collect();
    addresses.extend(
        advertised
            .iter()
            .filter_map(|raw| relay_url(raw))
            .take(MAX_RELAYS),
    );
    addresses
}

fn has_active_join_or_replica(home: &HomeLayout, group_id: &str) -> bool {
    if SharedGroupStore::new(home, group_id)
        .ok()
        .is_some_and(|store| store.is_shared())
    {
        return true;
    }
    super::joining(home)
        .into_iter()
        .any(|pending| !pending.refused && pending.key.group_id == group_id)
}

fn try_block_on<T>(future: impl std::future::Future<Output = T>) -> Option<T> {
    let handle = tokio::runtime::Handle::try_current().ok()?;
    match handle.runtime_flavor() {
        tokio::runtime::RuntimeFlavor::MultiThread => {
            Some(tokio::task::block_in_place(|| handle.block_on(future)))
        }
        _ => None,
    }
}

/// Prepare a shared Group for local deletion before `GroupStore::delete` and
/// `SharedGroupStore::purge_local` remove its files.
///
/// - For an active member: mark leaving, persist a minimal `MemberLeave` record,
///   and try briefly to let an online owner catch up and apply the leave before
///   local files disappear. Never blocks or fails deletion when the owner is offline.
/// - For an active owner: stop sharing (signing a final `dissolved` roster and
///   clearing invitations), persist an `OwnerDissolve` record for active members,
///   and push once best-effort to online members.
pub(crate) fn prepare_delete(home: &HomeLayout, local_id: &str) {
    let Ok(Some(store)) = SharedGroupStore::for_local(home, local_id) else {
        return;
    };
    let Ok(roster) = store.roster() else { return };
    let Ok(identity) = InstanceIdentity::load(home) else {
        return;
    };
    let wire_id = store.wire_id().to_owned();

    if roster.owner_key == identity.public_key_b64 {
        if roster.dissolved {
            return;
        }
        // Snapshot peer hints before `stop_sharing` marks the roster dissolved,
        // because `load_peers` drops addresses once dissolved.
        let peers = load_peers(home, &wire_id);
        let targets: BTreeMap<String, Vec<String>> = roster
            .active()
            .filter(|member| member.key != identity.public_key_b64)
            .map(|member| {
                (
                    member.key.clone(),
                    peers
                        .addresses
                        .get(&member.handle)
                        .cloned()
                        .unwrap_or_default(),
                )
            })
            .collect();
        if let Err(error) = SharedGroupStore::stop_sharing(home, local_id) {
            tracing::warn!(%error, group_id = local_id, "failed to stop sharing before delete");
            return;
        }
        crate::shared_workspace::retire(home, &wire_id);
        let Ok(dissolved_roster) = store.roster() else {
            return;
        };
        if targets.is_empty() {
            return;
        }
        let record = PendingDeparture::OwnerDissolve {
            group_id: wire_id.clone(),
            roster: dissolved_roster.clone(),
            targets: targets.clone(),
            created_at: cccc_contracts::utc_now(),
        };
        if let Err(error) = save_record(home, &record) {
            tracing::warn!(%error, group_id = wire_id, "failed to persist owner dissolve notice");
            return;
        }
        if host().is_some() && !local_addresses(home).is_empty() {
            let _ = try_block_on(best_effort_push_dissolve(
                home,
                &wire_id,
                &dissolved_roster,
                &targets,
            ));
        }
        wake(home);
        return;
    }

    // Member side: if the owner already marked us removed or dissolved, nothing to notify.
    let Some(own) = roster.member_by_key(&identity.public_key_b64) else {
        return;
    };
    if roster.dissolved || own.removed.is_some() {
        return;
    }
    let _ = store.set_leaving();
    crate::shared_workspace::retire(home, &wire_id);

    let owner = roster.owner();
    let peers = load_peers(home, &wire_id);
    let owner_addresses = peers
        .addresses
        .get(&owner.handle)
        .cloned()
        .unwrap_or_default();
    let own_seq = store
        .state()
        .map(|state| state.head(&own.handle).seq)
        .unwrap_or(0);
    let vv = store
        .state()
        .map(|state| state.version_vector())
        .unwrap_or_default();

    let record = PendingDeparture::MemberLeave {
        group_id: wire_id.clone(),
        owner_key: owner.key.clone(),
        owner_addresses: owner_addresses.clone(),
        created_at: cccc_contracts::utc_now(),
    };
    if let Err(error) = save_record(home, &record) {
        tracing::warn!(%error, group_id = wire_id, "failed to persist member leave notice");
        return;
    }
    if host().is_some()
        && !local_addresses(home).is_empty()
        && let Some(owner_key) = key_bytes(&owner.key)
    {
        let _ = try_block_on(best_effort_member_leave(
            home,
            &wire_id,
            &roster,
            &own.handle,
            own_seq,
            vv,
            owner_key,
            &owner_addresses,
        ));
    }
    wake(home);
}

#[allow(clippy::too_many_arguments)]
async fn best_effort_member_leave(
    home: &HomeLayout,
    group_id: &str,
    roster: &Roster,
    own_handle: &str,
    own_seq: u64,
    vv: VersionVector,
    owner_key: [u8; 32],
    owner_addresses: &[String],
) {
    let deadline = tokio::time::Instant::now() + DELETE_BEST_EFFORT_BUDGET;
    // Tell the owner our current version vector first so an online owner wakes up
    // and pulls any unsent messages/files while our local replica still exists.
    let sync_req = Request::Sync {
        group_id: group_id.to_owned(),
        roster: roster.clone(),
        vv,
        addresses: advertised(home).await,
    };
    let sync_reply = tokio::time::timeout(
        DELETE_RPC_TIMEOUT,
        call(home, owner_key, owner_addresses, &sync_req),
    )
    .await;
    let Ok(Ok(Response::Synced {
        roster: owner_roster,
        ..
    })) = sync_reply
    else {
        // Owner is offline or unreachable right now: do not stall deletion.
        return;
    };
    if owner_roster.dissolved
        || owner_roster
            .member(own_handle)
            .is_some_and(|member| member.removed.is_some())
    {
        let _ = remove_record(home, group_id);
        return;
    }
    // Ask the owner to remove us at our full `own_seq`, polling briefly while the
    // owner finishes pulling any unsent messages/files before we delete local files.
    let leave_req = Request::Leave {
        group_id: group_id.to_owned(),
        final_seq: own_seq,
    };
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return;
        }
        let reply = tokio::time::timeout(
            remaining.min(DELETE_RPC_TIMEOUT),
            call(home, owner_key, owner_addresses, &leave_req),
        )
        .await;
        match reply {
            Ok(Ok(Response::Left { .. })) => {
                let _ = remove_record(home, group_id);
                return;
            }
            Ok(Ok(Response::Refused { reason }))
                if reason == "not a member" || reason == "unknown Group" =>
            {
                let _ = remove_record(home, group_id);
                return;
            }
            Ok(Ok(Response::Refused { .. })) => {
                let wait = deadline
                    .saturating_duration_since(tokio::time::Instant::now())
                    .min(DELETE_POLL_INTERVAL);
                if wait.is_zero() {
                    return;
                }
                tokio::time::sleep(wait).await;
            }
            _ => return,
        }
    }
}

async fn best_effort_push_dissolve(
    home: &HomeLayout,
    group_id: &str,
    dissolved_roster: &Roster,
    targets: &BTreeMap<String, Vec<String>>,
) {
    let deadline = tokio::time::Instant::now() + DELETE_BEST_EFFORT_BUDGET;
    let pairs: Vec<(String, Vec<String>)> = targets
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let confirmed: Vec<String> = futures_util::stream::iter(pairs)
        .map(|(peer_b64, addrs)| async move {
            let Some(peer_key) = key_bytes(&peer_b64) else {
                return Some(peer_b64);
            };
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let req = Request::Sync {
                group_id: group_id.to_owned(),
                roster: dissolved_roster.clone(),
                vv: VersionVector::new(),
                addresses: Vec::new(),
            };
            let reply = tokio::time::timeout(
                remaining.min(DELETE_RPC_TIMEOUT),
                call(home, peer_key, &addrs, &req),
            )
            .await;
            match reply {
                Ok(Ok(Response::Synced { roster, .. }))
                    if roster.dissolved || roster.epoch >= dissolved_roster.epoch =>
                {
                    Some(peer_b64)
                }
                Ok(Ok(Response::Refused { reason }))
                    if reason == "unknown Group" || reason == "not a member of this Group" =>
                {
                    Some(peer_b64)
                }
                _ => None,
            }
        })
        .buffer_unordered(4)
        .filter_map(|item| async move { item })
        .collect()
        .await;
    if !confirmed.is_empty() {
        ack_owner_targets(home, group_id, &confirmed);
    }
}

fn ack_owner_targets(home: &HomeLayout, group_id: &str, confirmed_keys: &[String]) {
    let Ok(path) = record_path(home, group_id) else {
        return;
    };
    let _ = with_exclusive_lock(&lock_path(home), || {
        let Ok(mut record) = read_json::<PendingDeparture>(&path) else {
            return Ok(());
        };
        if let PendingDeparture::OwnerDissolve { targets, .. } = &mut record {
            for key in confirmed_keys {
                targets.remove(key);
            }
            if targets.is_empty() {
                match std::fs::remove_file(&path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => {}
                }
            } else {
                write_secret_json(&path, &record)?;
            }
        }
        Ok(())
    });
}

/// Answer an incoming `Sync` for a Group the owner has already deleted locally.
/// Returns the signed final `dissolved` roster so offline members turn read-only.
pub(super) fn answer_deleted_owner_sync(
    home: &HomeLayout,
    group_id: &str,
    peer_b64: &str,
    incoming_roster: &Roster,
    observed_addresses: &[String],
) -> Option<Response> {
    let path = record_path(home, group_id).ok()?;
    let mut should_wake = false;
    let response = with_exclusive_lock(&lock_path(home), || {
        let Ok(mut record) = read_json::<PendingDeparture>(&path) else {
            return Ok(None);
        };
        let PendingDeparture::OwnerDissolve {
            roster, targets, ..
        } = &mut record
        else {
            return Ok(None);
        };
        if roster.member_by_key(peer_b64).is_none() {
            return Ok(None);
        }
        let reply = Response::Synced {
            roster: roster.clone(),
            vv: VersionVector::new(),
            peers: BTreeMap::new(),
        };
        if incoming_roster.dissolved || incoming_roster.epoch >= roster.epoch {
            targets.remove(peer_b64);
        } else {
            let clean = sanitize_addresses(observed_addresses);
            if !clean.is_empty() {
                targets.insert(peer_b64.to_owned(), clean);
            }
            should_wake = true;
        }
        if targets.is_empty() {
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        } else {
            write_secret_json(&path, &record)?;
        }
        Ok(Some(reply))
    })
    .ok()
    .flatten();
    if should_wake {
        if let Some(peer_key) = key_bytes(peer_b64) {
            note_reach(home, peer_key, true);
        }
        wake(home);
    }
    response
}

/// If the owner contacts a member that already deleted its local replica, refresh
/// the owner's address hints, lift backoff cooldown, and wake the pending leave.
pub(super) fn note_owner_contact_for_deleted_member(
    home: &HomeLayout,
    group_id: &str,
    peer_b64: &str,
    observed_addresses: &[String],
) {
    let Ok(path) = record_path(home, group_id) else {
        return;
    };
    let mut matched = false;
    let _ = with_exclusive_lock(&lock_path(home), || {
        let Ok(mut record) = read_json::<PendingDeparture>(&path) else {
            return Ok(());
        };
        if let PendingDeparture::MemberLeave {
            owner_key,
            owner_addresses,
            ..
        } = &mut record
            && owner_key == peer_b64
        {
            matched = true;
            let clean = sanitize_addresses(observed_addresses);
            if !clean.is_empty() && *owner_addresses != clean {
                *owner_addresses = clean;
                write_secret_json(&path, &record)?;
            }
        }
        Ok(())
    });
    if matched {
        if let Some(peer_key) = key_bytes(peer_b64) {
            note_reach(home, peer_key, true);
        }
        wake(home);
    }
}

/// Answer an incoming `Leave` for a Group the owner has already deleted locally.
pub(super) fn answer_deleted_owner_leave(
    home: &HomeLayout,
    group_id: &str,
    peer_b64: &str,
) -> Option<Response> {
    let path = record_path(home, group_id).ok()?;
    with_exclusive_lock(&lock_path(home), || {
        let Ok(mut record) = read_json::<PendingDeparture>(&path) else {
            return Ok(None);
        };
        let PendingDeparture::OwnerDissolve {
            roster, targets, ..
        } = &mut record
        else {
            return Ok(None);
        };
        if roster.member_by_key(peer_b64).is_none() {
            return Ok(None);
        }
        let reply = Response::Left {
            roster: roster.clone(),
        };
        targets.remove(peer_b64);
        if targets.is_empty() {
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        } else {
            write_secret_json(&path, &record)?;
        }
        Ok(Some(reply))
    })
    .ok()
    .flatten()
}

/// Background delivery pass called on every `shared_group_net::round()`.
pub(super) async fn process_all(home: &HomeLayout) {
    let records = list(home);
    if records.is_empty() {
        return;
    }
    futures_util::stream::iter(records)
        .for_each_concurrent(4, |record| async move {
            match record {
                PendingDeparture::MemberLeave {
                    group_id,
                    owner_key,
                    owner_addresses,
                    ..
                } => {
                    process_member_leave(home, &group_id, &owner_key, &owner_addresses).await;
                }
                PendingDeparture::OwnerDissolve {
                    group_id,
                    roster,
                    targets,
                    ..
                } => {
                    process_owner_dissolve(home, &group_id, &roster, &targets).await;
                }
            }
        })
        .await;
}

async fn process_member_leave(
    home: &HomeLayout,
    group_id: &str,
    owner_key_b64: &str,
    owner_addresses: &[String],
) {
    let lock = in_flight_lock(home, group_id);
    let _in_flight = lock.lock().await;
    // If the user rejoined (or started rejoining) this same wire Group before the old
    // departure was sent, drop the stale notice immediately so it cannot kick them.
    if has_active_join_or_replica(home, group_id) {
        clear_member_leave(home, group_id);
        return;
    }
    let Some(owner_key) = key_bytes(owner_key_b64) else {
        let _ = remove_record(home, group_id);
        return;
    };
    if !due(home, owner_key) {
        return;
    }
    // Re-check right before sending to avoid racing with `begin_join`.
    if load_unlocked(home, group_id).is_none() || has_active_join_or_replica(home, group_id) {
        return;
    }
    // The local replica is already deleted, so pass `final_seq: 0`: the owner will
    // record whatever contiguous head it already holds without blocking forever.
    let request = Request::Leave {
        group_id: group_id.to_owned(),
        final_seq: 0,
    };
    match call(home, owner_key, owner_addresses, &request).await {
        Ok(Response::Left { .. }) => {
            note_reach(home, owner_key, true);
            let _ = remove_record(home, group_id);
        }
        Ok(Response::Refused { reason }) => {
            note_reach(home, owner_key, true);
            if reason == "not a member" || reason == "unknown Group" {
                let _ = remove_record(home, group_id);
            }
        }
        Ok(_) => {}
        Err(_) => {
            note_reach(home, owner_key, false);
        }
    }
}

async fn process_owner_dissolve(
    home: &HomeLayout,
    group_id: &str,
    dissolved_roster: &Roster,
    targets: &BTreeMap<String, Vec<String>>,
) {
    if targets.is_empty() {
        let _ = remove_record(home, group_id);
        return;
    }
    let pairs: Vec<(String, Vec<String>)> = targets
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let confirmed: Vec<String> = futures_util::stream::iter(pairs)
        .map(|(peer_b64, addrs)| async move {
            let Some(peer_key) = key_bytes(&peer_b64) else {
                return Some(peer_b64);
            };
            if !due(home, peer_key) {
                return None;
            }
            let req = Request::Sync {
                group_id: group_id.to_owned(),
                roster: dissolved_roster.clone(),
                vv: VersionVector::new(),
                addresses: Vec::new(),
            };
            match call(home, peer_key, &addrs, &req).await {
                Ok(Response::Synced { roster, .. }) => {
                    note_reach(home, peer_key, true);
                    (roster.dissolved || roster.epoch >= dissolved_roster.epoch).then_some(peer_b64)
                }
                Ok(Response::Refused { reason }) => {
                    note_reach(home, peer_key, true);
                    (reason == "unknown Group" || reason == "not a member of this Group")
                        .then_some(peer_b64)
                }
                Ok(_) => None,
                Err(_) => {
                    note_reach(home, peer_key, false);
                    None
                }
            }
        })
        .buffer_unordered(super::PARALLEL_PEERS)
        .filter_map(|item| async move { item })
        .collect()
        .await;
    if !confirmed.is_empty() {
        ack_owner_targets(home, group_id, &confirmed);
    }
}
