//! The ledger-append side of a shared Group (§7). Every local append to a shared
//! Group's ledger passes through here under the ledger writer lock, so sequence
//! numbers are assigned in exactly the ledger's own order, whichever of the
//! many append call sites writes the event.
//!
//! Events are signed in their wire form, where each person is `user:<handle>`,
//! and stored in their local form, where this instance's person stays `user`, as
//! every other part of CCCC expects. `to_wire` and `to_local` convert exactly.
use super::chain::{ChainHead, SgMeta, event_hash, seal_event};
use super::store::SharedGroupStore;
use super::{Hlc, user_principal};
use crate::HomeLayout;
use crate::instance_identity::InstanceIdentity;
use cccc_contracts::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// A member's agent as other members see it: no command, environment or path.
pub const AGENT_KIND: &str = "x.cccc.shared.agent";

/// Kinds replicated to other members in v1. Everything else stays local.
#[must_use]
pub fn replicated(kind: &str) -> bool {
    matches!(
        kind,
        "chat.message" | "chat.reaction" | "chat.reply_request.cancelled" | AGENT_KIND
    )
}

/// An append in progress: written to the replica state as pending before the
/// ledger write, and finished once the ledger write has succeeded or failed.
pub(crate) struct Sealing {
    store: SharedGroupStore,
    author: String,
    head: ChainHead,
    clock: Hlc,
}

/// Recorded before the ledger write. If the process stops before `finish`, the
/// next append checks whether the event reached the ledger.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSeal {
    pub event_id: String,
    pub head: ChainHead,
}

fn shared_store(ledger: &Path) -> Option<(HomeLayout, SharedGroupStore)> {
    let group_dir = ledger.parent()?;
    let groups = group_dir.parent()?;
    if groups.file_name()? != "groups" {
        return None;
    }
    let home = HomeLayout::from_path(groups.parent()?).ok()?;
    let store = SharedGroupStore::new(&home, group_dir.file_name()?.to_str()?).ok()?;
    store.is_shared().then_some((home, store))
}

fn map_principals(event: &mut Event, map: impl Fn(&str) -> Option<String>) {
    if let Some(mapped) = map(&event.by) {
        event.by = mapped;
    }
    if let Some(Value::Array(to)) = event.data.get_mut("to") {
        for token in to.iter_mut() {
            if let Some(mapped) = token.as_str().and_then(&map) {
                *token = Value::String(mapped);
            }
        }
    }
}

/// This instance's person becomes `user:<handle>`.
pub fn to_wire(event: &mut Event, own: &str) {
    let principal = user_principal(own);
    map_principals(event, |token| (token == "user").then(|| principal.clone()));
}

/// `user:<handle>` of this instance becomes `user` again.
pub fn to_local(event: &mut Event, own: &str) {
    let principal = user_principal(own);
    map_principals(event, |token| {
        (token == principal).then(|| "user".to_owned())
    });
}

fn now_ms() -> u64 {
    u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(0)
}

/// The id of the ledger's last complete line, read backwards in bounded chunks.
fn last_event_id(file: &mut File) -> io::Result<Option<String>> {
    const CHUNK: u64 = 64 * 1024;
    let len = file.metadata()?.len();
    let mut tail = Vec::new();
    let mut offset = len;
    while offset > 0 {
        let step = CHUNK.min(offset);
        offset -= step;
        file.seek(SeekFrom::Start(offset))?;
        let mut chunk = vec![0; usize::try_from(step).unwrap_or(0)];
        file.read_exact(&mut chunk)?;
        chunk.extend_from_slice(&tail);
        tail = chunk;
        let trimmed = tail.strip_suffix(b"\n").unwrap_or(&tail);
        if let Some(start) = trimmed.iter().rposition(|byte| *byte == b'\n') {
            return Ok(id_of(&trimmed[start + 1..]));
        }
    }
    let trimmed = tail.strip_suffix(b"\n").unwrap_or(&tail);
    Ok(id_of(trimmed))
}

fn id_of(line: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(line)
        .ok()?
        .get("id")?
        .as_str()
        .map(str::to_owned)
}

/// Seal a local append to a shared Group. Returns the event to store, in local
/// form, or `None` when the ledger is not shared, the kind stays local, or the
/// event is an already sealed import. Call with the ledger writer lock held.
pub(crate) fn prepare(
    ledger: &Path,
    event: &Event,
    file: &mut File,
) -> io::Result<Option<(Event, Sealing)>> {
    if !replicated(&event.kind) || event.data.contains_key("sg") {
        return Ok(None);
    }
    let Some((home, store)) = shared_store(ledger) else {
        return Ok(None);
    };
    let identity = InstanceIdentity::load(&home)?;
    let roster = store.roster()?;
    let refuse = |reason: &str| {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            reason.to_owned(),
        ))
    };
    let Some(own) = roster.member_by_key(&identity.public_key_b64) else {
        return refuse("this instance is not a member of the shared Group");
    };
    // A member's own system notices are for its replica only (§9).
    if event.by == "system" && event.kind != AGENT_KIND && own.key != roster.owner_key {
        return Ok(None);
    }
    if store.read_only(&roster, Some(own)) {
        return refuse("this shared Group is read-only on this instance");
    }
    let author = own.handle.clone();
    // The same check every other replica makes on import (§7, §9): an event they
    // would reject must not take a seq, or this author's chain stalls there.
    let mut wire = event.clone();
    to_wire(&mut wire, &author);
    if let Err(error) = super::chain::check_authority(&roster, &wire, &author) {
        return refuse(&error.to_string());
    }
    let landed = store
        .state()?
        .pending
        .map(|pending| -> io::Result<_> {
            Ok((
                last_event_id(file)?.as_deref() == Some(pending.event_id.as_str()),
                pending,
            ))
        })
        .transpose()?;
    let (mut local, head) = store.locked(|| {
        let mut state = store.state()?;
        if let Some((true, pending)) = &landed {
            state.heads.insert(author.clone(), pending.head.clone());
        }
        let head = state.head(&author);
        let clock = state.clock().tick(now_ms());
        let mut wire = event.clone();
        to_wire(&mut wire, &author);
        let next = seal_event(&identity, &mut wire, &author, &head, clock)?;
        state.pending = Some(PendingSeal {
            event_id: event.id.clone(),
            head: next.clone(),
        });
        state.observe(clock);
        store.save_state(&state)?;
        Ok((wire, next))
    })?;
    let clock = SgMeta::of(&local)
        .and_then(|meta| Hlc::parse(&meta.hlc))
        .unwrap_or_default();
    to_local(&mut local, &author);
    Ok(Some((
        local,
        Sealing {
            store,
            author,
            head,
            clock,
        },
    )))
}

/// Settle a sealed append once the ledger write is known.
pub(crate) fn finish(sealing: Sealing, written: bool) -> io::Result<()> {
    sealing.store.locked(|| {
        let mut state = sealing.store.state()?;
        if written {
            state
                .heads
                .insert(sealing.author.clone(), sealing.head.clone());
            state.observe(sealing.clock);
        }
        state.pending = None;
        sealing.store.save_state(&state)
    })
}

/// The wire form of a stored event and its hash, as other replicas verify it.
#[must_use]
pub fn wire_form(stored: &Event, own: &str) -> (Event, String) {
    let mut wire = stored.clone();
    to_wire(&mut wire, own);
    let hash = event_hash(&wire);
    (wire, hash)
}
