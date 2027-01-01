//! Inbound request answering, roster merging, admission, and leave handling.

use super::*;

/// Answer one request. Runs on a blocking thread: it reads and writes files.
pub(crate) fn answer(home: &HomeLayout, peer_key: [u8; 32], request: Request) -> Response {
    let peer = key_b64(peer_key);
    match request {
        Request::Attachment {
            group_id,
            event_id,
            seq,
            sha256,
            offset,
        } => attachments::serve(home, &peer, &group_id, &event_id, seq, &sha256, offset)
            .unwrap_or_else(|_| refused("attachment unavailable")),
        Request::Workspace { group_id, ask } => workspace::answer(home, peer_key, &group_id, ask),
        Request::Presence { group_id } => presence::serve(home, &peer, &group_id).map_or_else(
            |_| refused("unavailable"),
            |presence| Response::Presence { presence },
        ),
        Request::Tasks { group_id, task_id } => {
            tasks::serve(home, &peer, &group_id, task_id.as_deref()).map_or_else(
                |_| refused("unavailable"),
                |tasks| Response::Tasks { tasks },
            )
        }
        Request::Folder { group_id } => {
            let endpoint = (|| {
                // Members exchange the folder directly now. The earlier service is gone.
                if has_folder(home, &group_id) {
                    return None;
                }
                let store = SharedGroupStore::new(home, &group_id).ok()?;
                active_member(&store, &peer)?;
                let me = InstanceIdentity::load(home).ok()?;
                if store.roster().ok()?.owner_key != me.public_key_b64 {
                    return None;
                }
                let port: u16 = read_json(
                    &home
                        .root()
                        .join("state/lan_workspace")
                        .join(&group_id)
                        .join("port.json"),
                )
                .ok()?;
                let ip = cccc_core::local_network::detect_lan_ipv4()?;
                Some(SocketAddr::new(ip.into(), port))
            })();
            endpoint.map_or_else(
                || refused("shared folder unavailable"),
                |endpoint| Response::Folder { endpoint },
            )
        }
        Request::Join {
            group_id,
            key_id,
            secret,
            name,
            addresses,
        } => match admit(home, &group_id, &key_id, &secret, &peer, &name) {
            Ok((roster, handle)) => {
                note_peer(home, &group_id, &handle, &addresses);
                let group = SharedGroupStore::new(home, &group_id)
                    .and_then(|s| s.local_id())
                    .and_then(|id| GroupStore::new(home.clone())?.load(&id));
                let (title, topic) = group.map_or_else(
                    |_| (String::new(), String::new()),
                    |group| (group.title, group.topic),
                );
                Response::Joined {
                    roster,
                    title,
                    topic,
                }
            }
            Err(error) => refused(error.to_string()),
        },
        Request::Sync {
            group_id,
            roster,
            vv: their_vv,
            addresses,
        } => {
            let Ok(store) = SharedGroupStore::new(home, &group_id) else {
                return refused("unknown Group");
            };
            if !store.is_shared() {
                if let Some(reply) = departures::answer_deleted_owner_sync(
                    home, &group_id, &peer, &roster, &addresses,
                ) {
                    return reply;
                }
                departures::note_owner_contact_for_deleted_member(
                    home, &group_id, &peer, &addresses,
                );
                return refused("unknown Group");
            }
            let Some(handle) = active_member(&store, &peer) else {
                // A removed member, or any member of a dissolved Group, learns the
                // final roster and nothing else, so its replica turns read-only.
                return match store.roster() {
                    Ok(roster) if roster.member_by_key(&peer).is_some() => Response::Synced {
                        roster,
                        vv: VersionVector::new(),
                        peers: BTreeMap::new(),
                    },
                    _ => refused("not a member of this Group"),
                };
            };
            // A newer roster spreads from whoever has it; only the owner signs one.
            let Ok(current) = store.roster() else {
                return refused("this replica is unavailable");
            };
            let Ok(verified) = merge_roster(&store, &roster) else {
                return refused("invalid roster");
            };
            let mut news = verified.epoch > current.epoch;
            if !verified.active().any(|m| m.key == peer) || verified.dissolved {
                return Response::Synced {
                    roster: verified,
                    vv: VersionVector::new(),
                    peers: BTreeMap::new(),
                };
            }
            note_peer(home, &group_id, &handle, &addresses);
            // The peer is back: pull from it now rather than after its retry wait (§8),
            // but only when it holds something to pull. Waking on every sync would
            // have two idle members wake each other without end.
            note_reach(home, peer_key, true);
            let Ok(state) = store.state() else {
                return refused("this replica is unavailable");
            };
            let ours = state.version_vector();
            news |= wanted(&verified, &ours, &their_vv)
                .iter()
                .any(|(author, from, _)| {
                    // An event held here for the clock (§10) is not news: only
                    // time releases it, and the periodic round retries.
                    !state.conflicts.contains_key(author)
                        && !refused_before(home, &group_id, peer_key, author, *from)
                        && !cccc_core::shared_group::import::is_waiting(
                            home, &group_id, author, *from,
                        )
                });
            if news {
                wake(home);
            }
            Response::Synced {
                roster: verified,
                vv: ours,
                peers: load_peers(home, &group_id).addresses,
            }
        }
        Request::Compare { group_id, heads } => {
            match conflicts::compare(home, &group_id, &peer, &heads) {
                Ok(events) => Response::Events { events },
                Err(error) => refused(error.to_string()),
            }
        }
        Request::Fetch {
            group_id,
            author,
            from_seq,
            limit,
        } => {
            let Ok(store) = SharedGroupStore::new(home, &group_id) else {
                return refused("unknown Group");
            };
            if active_member(&store, &peer).is_none() {
                return refused("not a member of this Group");
            }
            if from_seq == 0
                || limit == 0
                || cccc_core::shared_group::validate_handle(&author).is_err()
            {
                return refused("invalid history range");
            }
            match export(home, &group_id, &author, from_seq, limit.min(FETCH_BATCH)) {
                Ok(events) => {
                    let page = history_page(events, MAX_FRAME);
                    if let Response::Events { events } = &page {
                        if let Some(last) =
                            events.last().and_then(cccc_core::shared_group::SgMeta::of)
                        {
                            clear_history_errors(home, &group_id, &author, from_seq, last.seq);
                        } else if store
                            .state()
                            .is_ok_and(|state| state.head(&author).seq >= from_seq)
                            && store.roster().is_ok_and(|roster| {
                                !cccc_core::shared_group::store::revoked(&roster, &author, from_seq)
                            })
                        {
                            note_history_error(
                                home,
                                &group_id,
                                &author,
                                from_seq,
                                "advertised event missing or failed export validation",
                            );
                        }
                    }
                    page
                }
                Err(error) => refused(error.to_string()),
            }
        }
        Request::Leave {
            group_id,
            final_seq,
        } => {
            if SharedGroupStore::new(home, &group_id).is_ok_and(|store| !store.is_shared())
                && let Some(reply) = departures::answer_deleted_owner_leave(home, &group_id, &peer)
            {
                return reply;
            }
            match apply_leave(home, &group_id, &peer, final_seq) {
                Ok(Some(roster)) => Response::Left { roster },
                Ok(None) => {
                    wake(home);
                    refused("the owner is still catching up with this member")
                }
                Err(error) => refused(error.to_string()),
            }
        }
    }
}

// A page of large events may hit the wire byte limit before its count limit.
// Return a contiguous prefix so the next round can resume at the durable head.
pub(super) fn history_page(mut events: Vec<Event>, max_bytes: usize) -> Response {
    let mut remaining = max_bytes.saturating_sub(32); // JSON envelope and delimiters
    for (index, event) in events.iter().enumerate() {
        let Ok(bytes) = serde_json::to_vec(event) else {
            return refused("invalid history event");
        };
        let Some(left) = remaining.checked_sub(bytes.len() + 1) else {
            if index == 0 {
                return refused("history event exceeds frame limit");
            }
            events.truncate(index);
            break;
        };
        remaining = left;
    }
    Response::Events { events }
}

/// The owner changes its roster (§15): `change` edits it with this replica's
/// state at hand, then the owner signs and saves it and tells the others.
pub fn owner_change(
    home: &HomeLayout,
    group_id: &str,
    change: impl FnOnce(
        &mut Roster,
        &cccc_core::shared_group::store::ReplicaState,
    ) -> Result<(), RosterError>,
) -> io::Result<Roster> {
    let store = SharedGroupStore::new(home, group_id)?;
    let identity = InstanceIdentity::load(home)?;
    let roster = store.locked(|| {
        let mut roster = store.roster()?;
        if roster.owner_key != identity.public_key_b64 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "only the owner changes the members of a shared Group",
            ));
        }
        let before = roster.epoch;
        change(&mut roster, &store.state()?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        if roster.epoch != before {
            roster.sign(&identity)?;
            store.save_roster(&roster)?;
        }
        Ok(roster)
    })?;
    wake(home);
    Ok(roster)
}

/// The owner removes a leaving member once it holds that member's last event.
/// `None` means not yet: the owner pulls first and the member asks again.
pub(super) fn apply_leave(
    home: &HomeLayout,
    group_id: &str,
    peer: &str,
    final_seq: u64,
) -> io::Result<Option<Roster>> {
    let store = SharedGroupStore::new(home, group_id)?;
    let roster = store.roster()?;
    let member = roster
        .member_by_key(peer)
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "not a member"))?;
    if member.removed.is_some() || roster.dissolved {
        return Ok(Some(roster));
    }
    let handle = member.handle.clone();
    if store.state()?.head(&handle).seq < final_seq || !workspace::may_leave(home, group_id, peer) {
        return Ok(None);
    }
    owner_change(home, group_id, |roster, state| {
        roster.remove(&handle, state.head(&handle).seq)
    })
    .map(Some)
}

pub(super) fn merge_roster(store: &SharedGroupStore, incoming: &Roster) -> io::Result<Roster> {
    let current = store.roster()?;
    if incoming.group_id != current.group_id || incoming.owner_key != current.owner_key {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "wrong roster"));
    }
    if incoming.epoch <= current.epoch {
        return Ok(current);
    }
    store.locked(|| {
        let current = store.roster()?;
        if incoming.epoch <= current.epoch {
            return Ok(current);
        }
        store.save_roster(incoming)?;
        Ok(incoming.clone())
    })
}

pub(super) fn active_member(store: &SharedGroupStore, peer: &str) -> Option<String> {
    let roster = store.roster().ok()?;
    roster
        .member_by_key(peer)
        .filter(|member| member.removed.is_none() && !roster.dissolved)
        .map(|member| member.handle.clone())
}

/// The owner admits a joiner (§5): check the key, add the member, sign the roster.
pub(super) fn admit(
    home: &HomeLayout,
    group_id: &str,
    key_id: &str,
    secret: &str,
    peer: &str,
    name: &str,
) -> io::Result<(Roster, String)> {
    validate_group_id(group_id)?;
    let store = SharedGroupStore::new(home, group_id)?;
    if !store.is_shared() || name.len() > 256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid join request",
        ));
    }
    let identity = InstanceIdentity::load(home)?;
    store.locked(|| {
        let mut roster = store.roster()?;
        if roster.owner_key != identity.public_key_b64 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "only the owner admits members",
            ));
        }
        let mut keys = store.keys()?;
        let record = keys
            .iter_mut()
            .find(|record| record.key_id == key_id)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::PermissionDenied, "this key is not valid")
            })?;
        let mut checked = record.clone();
        checked
            .admit(secret, peer, chrono::Utc::now())
            .map_err(|refusal| io::Error::new(io::ErrorKind::PermissionDenied, refusal))?;
        let name = name.trim();
        let name = if name.is_empty() { "Member" } else { name };
        let (handle, added) = roster
            .admit_avoiding(peer, name, &known_agent_ids(home, group_id))
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))?;
        if added {
            roster.sign(&identity)?;
            // Reserve this use before publishing membership. If interrupted here,
            // KeyRecord::admit lets only the same key holder finish that use.
            *record = checked;
            store.save_keys(&keys)?;
            store.save_roster(&roster)?;
        }
        Ok((roster, handle))
    })
}

/// Every agent ID this Group has ever known (§6): current local agents, every
/// sealed event's author principal, and every agent card, removed ones included,
/// since the history keeps them and a new replica verifies that history.
pub(super) fn known_agent_ids(home: &HomeLayout, group_id: &str) -> Vec<String> {
    let Ok(groups) = GroupStore::new(home.clone()) else {
        return Vec::new();
    };
    let Ok(local_id) = SharedGroupStore::new(home, group_id).and_then(|s| s.local_id()) else {
        return Vec::new();
    };
    let mut ids: std::collections::BTreeSet<String> = groups
        .load(&local_id)
        .map(|group| {
            cccc_core::actors::visible(&group)
                .map(|actor| actor.id.clone())
                .collect()
        })
        .unwrap_or_default();
    let events = groups
        .ledger_path(&local_id)
        .and_then(|ledger| cccc_core::ledger::read_all(&ledger))
        .unwrap_or_default();
    for event in events
        .iter()
        .filter(|event| cccc_core::shared_group::SgMeta::of(event).is_some())
    {
        if !event.by.is_empty() && event.by != "system" && !event.by.starts_with("user") {
            ids.insert(event.by.clone());
        }
        if let Some(id) = event
            .data
            .get("actor")
            .and_then(|actor| actor.get("id"))
            .and_then(serde_json::Value::as_str)
        {
            ids.insert(id.to_owned());
        }
    }
    ids.into_iter().collect()
}
