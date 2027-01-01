//! Pull-based member history synchronization, batch validation, delivery, and error tracking.

use super::*;

/// A peer advertises hints, never the loop bounds. Only roster authors can be
/// missing, and a removed author's tail is not available for replication.
pub(super) fn wanted(
    roster: &Roster,
    ours: &VersionVector,
    remote: &VersionVector,
) -> Vec<(String, u64, u64)> {
    let mut theirs = VersionVector::new();
    for member in &roster.members {
        if let Some(&seq) = remote.get(&member.handle) {
            let last = member
                .removed
                .as_ref()
                .map_or(seq, |end| seq.min(end.final_seq));
            theirs.insert(member.handle.clone(), last);
        }
    }
    missing(ours, &theirs)
}

pub(super) const PEER_BUDGET: Duration = Duration::from_secs(10);
pub(super) const MAX_FETCHES: usize = 8;
pub(super) type PeerId = (PathBuf, String, [u8; 32]);

pub(super) fn cursors() -> &'static Mutex<BTreeMap<PeerId, String>> {
    static CURSORS: OnceLock<Mutex<BTreeMap<PeerId, String>>> = OnceLock::new();
    CURSORS.get_or_init(Default::default)
}

/// Start after the last attempted author, including if that fetch timed out.
pub(super) fn rotate_authors(work: &mut [(String, u64, u64)], after: &str) {
    let offset = work.partition_point(|(author, _, _)| author.as_str() <= after);
    work.rotate_left(offset);
}

pub(super) fn validate_batch(
    events: &[Event],
    group_id: &str,
    author: &str,
    from: u64,
    last: u64,
    limit: usize,
) -> Result<(), (u64, &'static str)> {
    if events.is_empty() {
        return Err((from, "peer returned no events for advertised history"));
    }
    if events.len() > limit {
        return Err((from, "history page exceeds requested size"));
    }
    for (index, event) in events.iter().enumerate() {
        let expected = from
            .checked_add(index as u64)
            .ok_or((last, "history sequence overflow"))?;
        let Some(meta) = cccc_core::shared_group::SgMeta::of(event) else {
            return Err((expected, "missing shared history metadata"));
        };
        if event.group_id != group_id || meta.author != author {
            return Err((expected, "history group or author mismatch"));
        }
        if meta.seq != expected || meta.seq > last {
            return Err((expected, "missing or out-of-order history event"));
        }
    }
    Ok(())
}

/// Deliver the accepted prefix even if a later event has to wait or fails.
pub(super) fn import_page(
    home: &HomeLayout,
    group_id: &str,
    peer_key: [u8; 32],
    author: &str,
    events: &[Event],
) -> io::Result<(u64, bool)> {
    let store = SharedGroupStore::new(home, group_id)?;
    let before = store.state()?;
    let mut fresh = Vec::new();
    let mut failure = None;
    for event in events {
        match import_with(home, group_id, event, &mut |local| {
            if eligible_for_delivery(local, before.joined_ms) {
                fresh.push(local.clone());
            }
        }) {
            Ok(ImportOutcome::Rejected(reason)) => {
                let seq = cccc_core::shared_group::SgMeta::of(event)
                    .expect("validated batch")
                    .seq;
                note_rejection(home, group_id, peer_key, author, seq, &reason.to_string());
                break;
            }
            Ok(ImportOutcome::Waiting) => break,
            Ok(_) => {}
            Err(error) => {
                if error.kind() != io::ErrorKind::WouldBlock
                    && let Some(meta) = cccc_core::shared_group::SgMeta::of(event)
                {
                    note_history_error(
                        home,
                        group_id,
                        author,
                        meta.seq,
                        "failed to store shared history",
                    );
                }
                failure = Some(error);
                break;
            }
        }
    }
    deliver(home, group_id, &fresh);
    if let Some(error) = failure {
        return Err(error);
    }
    let head = store.state()?.head(author).seq;
    clear_history_errors(home, group_id, author, 1, head);
    Ok((head, head > before.head(author).seq))
}

/// Sync only advertises a sequence. Read the corresponding signed event back
/// from this peer's ledger before counting the contiguous prefix as received.
/// Fetch also works on replicas predating device delivery indicators.
pub(super) async fn confirm_received(
    home: &HomeLayout,
    group_id: &str,
    peer: [u8; 32],
    addresses: &[String],
    author: String,
    seq: u64,
    head: cccc_core::shared_group::chain::ChainHead,
) {
    let request = Request::Fetch {
        group_id: group_id.to_owned(),
        author: author.clone(),
        from_seq: seq,
        limit: 1,
    };
    let Ok(Response::Events { events }) = call(home, peer, addresses, &request).await else {
        return;
    };
    if validate_batch(&events, group_id, &author, seq, seq, 1).is_err() {
        return;
    }
    let (home, group_id) = (home.clone(), group_id.to_owned());
    let result = blocking(move || {
        let matches = if seq == head.seq {
            cccc_core::shared_group::event_hash(&events[0]) == head.hash
        } else {
            export(&home, &group_id, &author, seq, 1)? == events
        };
        if !matches {
            return Ok(());
        }
        let store = SharedGroupStore::new(&home, &group_id)?;
        let key = key_b64(peer);
        store.locked(|| {
            if active_member(&store, &key).is_none() {
                return Ok(());
            }
            let mut peers = load_peers(&home, &group_id);
            let last = peers
                .received
                .entry(key)
                .or_default()
                .entry(author)
                .or_default();
            if seq > *last {
                *last = seq;
                write_secret_json(&peers_path(&home, &group_id), &peers)?;
            }
            Ok(())
        })
    })
    .await;
    if let Err(error) = result {
        tracing::debug!(%error, "could not record shared Group delivery");
    }
}

/// Sync with one member: one bounded pass, resumed from durable heads on the next round.
pub(super) async fn sync_member(
    home: &HomeLayout,
    group_id: &str,
    peer_key: [u8; 32],
    peer_addresses: Vec<String>,
    confirmed: u64,
) -> bool {
    let deadline = tokio::time::Instant::now() + PEER_BUDGET;
    let snapshot = {
        let (home, group_id) = (home.clone(), group_id.to_owned());
        blocking(move || {
            let store = SharedGroupStore::new(&home, &group_id)?;
            Ok((store.roster()?, store.state()?.version_vector()))
        })
        .await
    };
    let Ok((roster, vv)) = snapshot else {
        return true;
    };
    let request = Request::Sync {
        group_id: group_id.to_owned(),
        roster,
        vv,
        addresses: advertised(home).await,
    };
    let Ok(Response::Synced {
        roster: theirs,
        vv: their_vv,
        peers,
    }) = call(home, peer_key, &peer_addresses, &request).await
    else {
        return false;
    };
    let snapshot = {
        let (home, group_id) = (home.clone(), group_id.to_owned());
        blocking(move || {
            let store = SharedGroupStore::new(&home, &group_id)?;
            let roster = merge_roster(&store, &theirs)?;
            let own = InstanceIdentity::load(&home)?;
            if store.read_only(&roster, roster.member_by_key(&own.public_key_b64))
                || !roster.active().any(|m| m.key == key_b64(peer_key))
            {
                return Ok((Vec::new(), None, None));
            }
            // Third-party hints only bootstrap discovery via the owner. A
            // directly authenticated peer always replaces an older hint.
            if roster.owner_key == key_b64(peer_key) {
                let known = load_peers(&home, &group_id);
                for member in roster
                    .active()
                    .filter(|m| m.key != own.public_key_b64 && m.key != roster.owner_key)
                {
                    if !known.addresses.contains_key(&member.handle)
                        && let Some(addrs) = peers.get(&member.handle)
                    {
                        note_peer(&home, &group_id, &member.handle, addrs);
                    }
                }
            }
            let state = store.state()?;
            let mut work = wanted(&roster, &state.version_vector(), &their_vv);
            work.retain(|(author, from, _)| {
                !state.conflicts.contains_key(author)
                    && roster
                        .member(author)
                        .is_some_and(|member| member.key != own.public_key_b64)
                    && !refused_before(&home, &group_id, peer_key, author, *from)
            });
            let audit = if work.is_empty() && roster.owner_key == own.public_key_b64 {
                conflicts::request(&home, &roster, peer_key, &state)
            } else {
                None
            };
            let confirmation = roster.member_by_key(&own.public_key_b64).and_then(|me| {
                let seq = *their_vv.get(&me.handle)?;
                let head = state.head(&me.handle);
                if seq == 0 || seq > head.seq || state.conflicts.contains_key(&me.handle) {
                    return None;
                }
                (seq > confirmed).then(|| (me.handle.clone(), seq, head))
            });
            Ok((work, audit, confirmation))
        })
        .await
    };
    let Ok((mut work, audit, confirmation)) = snapshot else {
        return false;
    };
    if let Some(request) = audit {
        let _ = tokio::time::timeout_at(
            deadline,
            conflicts::check(home, group_id, peer_key, &peer_addresses, request),
        )
        .await;
    }
    let peer = (home.root().to_path_buf(), group_id.to_owned(), peer_key);
    if let Some(after) = cursors()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&peer)
    {
        rotate_authors(&mut work, after);
    }
    let limit = FETCH_BATCH / work.len().clamp(1, MAX_FETCHES);
    for (author, from_seq, last) in work.into_iter().take(MAX_FETCHES) {
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        cursors()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(peer.clone(), author.clone());
        // Newer writes may already exist on the sender. Request only the
        // range advertised by this sync, not a moving tail.
        let limit = limit.min(usize::try_from(last - from_seq + 1).unwrap_or(usize::MAX));
        let fetch = Request::Fetch {
            group_id: group_id.to_owned(),
            author: author.clone(),
            from_seq,
            limit,
        };
        let response =
            tokio::time::timeout_at(deadline, call(home, peer_key, &peer_addresses, &fetch)).await;
        let Ok(Ok(Response::Events { events })) = response else {
            // A time budget or an offline peer says nothing about the ledger.
            // Do not echo arbitrary text from a peer's refusal into local status.
            if let Ok(Ok(reply)) = response {
                let reason = match reply {
                    Response::Refused { reason }
                        if reason == "history event exceeds frame limit" =>
                    {
                        "history event exceeds frame limit"
                    }
                    Response::Refused { .. } => "peer refused advertised history",
                    _ => "unexpected history response",
                };
                note_history_error(home, group_id, &author, from_seq, reason);
            }
            defer_fetch(home, group_id, peer_key, &author, from_seq);
            continue;
        };
        if let Err((seq, reason)) =
            validate_batch(&events, group_id, &author, from_seq, last, limit)
        {
            note_history_error(home, group_id, &author, seq, reason);
            defer_fetch(home, group_id, peer_key, &author, from_seq);
            continue;
        }
        let imported = {
            let (home, group_id, author) = (home.clone(), group_id.to_owned(), author.clone());
            blocking(move || import_page(&home, &group_id, peer_key, &author, &events)).await
        };
        match imported {
            Ok((head, true)) if head < last => wake(home),
            Ok((head, _)) if head >= from_seq => {}
            Ok(_)
                if cccc_core::shared_group::import::is_waiting(
                    home, group_id, &author, from_seq,
                ) => {}
            _ => defer_fetch(home, group_id, peer_key, &author, from_seq),
        }
    }
    // Normal imports take priority over optional receipt reads.
    if let Some((author, seq, head)) = confirmation
        && tokio::time::Instant::now() < deadline
    {
        let _ = tokio::time::timeout_at(
            deadline,
            confirm_received(home, group_id, peer_key, &peer_addresses, author, seq, head),
        )
        .await;
    }
    true
}

/// Hand other members' new messages to this replica's own agents, through the
/// same path as a local message. Mail waits in the Inbox as it does locally.
pub(super) fn deliver(home: &HomeLayout, group_id: &str, events: &[Event]) {
    let messages: Vec<&Event> = events
        .iter()
        .filter(|event| event.kind == "chat.message")
        .filter(|event| {
            event
                .data
                .get("message_mode")
                .and_then(serde_json::Value::as_str)
                != Some("mail")
        })
        .collect();
    if messages.is_empty() {
        return;
    }
    let Some(local_id) = messages.first().map(|event| &event.group_id) else {
        return;
    };
    let Ok(Some(current)) = SharedGroupStore::for_local(home, local_id) else {
        return;
    };
    if current.wire_id() != group_id {
        return;
    }
    let Ok(group) = GroupStore::new(home.clone()).and_then(|store| store.load(local_id)) else {
        return;
    };
    for event in messages {
        let _ = crate::ops::actor_delivery::dispatch(home, &group, event);
    }
}

/// An event a peer served that failed verification, so that author is not
/// fetched from that peer again at that seq (§7: never partly applied).
type Refusals =
    Mutex<BTreeMap<(PathBuf, String, [u8; 32], String), (u64, Option<std::time::Instant>)>>;

pub(super) fn defer_fetch(
    home: &HomeLayout,
    group_id: &str,
    peer: [u8; 32],
    author: &str,
    seq: u64,
) {
    let mut all = refusals().lock().unwrap_or_else(|p| p.into_inner());
    let key = (
        home.root().to_path_buf(),
        group_id.to_owned(),
        peer,
        author.to_owned(),
    );
    if all.get(&key) == Some(&(seq, None)) {
        return;
    }
    all.insert(key, (seq, Some(std::time::Instant::now() + ROUND)));
}

pub(super) fn refusals() -> &'static Refusals {
    static REFUSALS: OnceLock<Refusals> = OnceLock::new();
    REFUSALS.get_or_init(Default::default)
}

pub(super) fn refused_before(
    home: &HomeLayout,
    group_id: &str,
    peer: [u8; 32],
    author: &str,
    from: u64,
) -> bool {
    refusals()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&(
            home.root().to_path_buf(),
            group_id.to_owned(),
            peer,
            author.to_owned(),
        ))
        .is_some_and(|(seq, until)| {
            *seq == from && until.is_none_or(|until| until > std::time::Instant::now())
        })
}

/// The latest rejections per Group, newest last, for `shared_group_status` (§17).
type Errors = Mutex<BTreeMap<(PathBuf, String), Vec<serde_json::Value>>>;

pub(super) fn errors() -> &'static Errors {
    static ERRORS: OnceLock<Errors> = OnceLock::new();
    ERRORS.get_or_init(Default::default)
}

const KEPT_ERRORS: usize = 20;

pub(super) fn note_rejection(
    home: &HomeLayout,
    group_id: &str,
    peer: [u8; 32],
    author: &str,
    seq: u64,
    reason: &str,
) {
    refusals()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .insert(
            (
                home.root().to_path_buf(),
                group_id.to_owned(),
                peer,
                author.to_owned(),
            ),
            (seq, None),
        );
    note_history_error(home, group_id, author, seq, reason);
}

pub(super) fn note_history_error(
    home: &HomeLayout,
    group_id: &str,
    author: &str,
    seq: u64,
    reason: &str,
) {
    let mut all = errors().lock().unwrap_or_else(|poison| poison.into_inner());
    let list = all
        .entry((home.root().to_path_buf(), group_id.to_owned()))
        .or_default();
    if list
        .iter()
        .any(|e| e["author"] == author && e["seq"] == seq)
    {
        return;
    }
    tracing::warn!(
        group_id,
        author,
        seq,
        reason,
        "shared Group history stalled"
    );
    list.push(serde_json::json!({
        "at": cccc_contracts::utc_now(),
        "author": author,
        "seq": seq,
        "reason": reason,
    }));
    if list.len() > KEPT_ERRORS {
        list.remove(0);
    }
}

pub(super) fn clear_history_errors(
    home: &HomeLayout,
    group_id: &str,
    author: &str,
    first: u64,
    last: u64,
) {
    let mut all = errors().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(list) = all.get_mut(&(home.root().to_owned(), group_id.to_owned())) {
        list.retain(|e| {
            e["author"] != author
                || !e["seq"]
                    .as_u64()
                    .is_some_and(|seq| (first..=last).contains(&seq))
        });
    }
}

/// Recent rejected events in this Group on this replica, newest last.
pub fn recent_errors(home: &HomeLayout, group_id: &str) -> Vec<serde_json::Value> {
    errors()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&(home.root().to_path_buf(), group_id.to_owned()))
        .cloned()
        .unwrap_or_default()
}
