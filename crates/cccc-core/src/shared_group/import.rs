//! Importing other members' events into this replica, and serving this replica's
//! events to them (§7, §8). Imports are serialized per Group by their own lock,
//! taken before the ledger writer lock; the replica-state lock is only ever held
//! briefly and never while waiting for the ledger.
use super::append::{to_local, wire_form};
use super::chain::{EventChainError, SgMeta, verify_event};
use super::store::SharedGroupStore;
use super::{Hlc, VersionVector};
use crate::HomeLayout;
use crate::fs::{read_json, with_exclusive_lock, write_secret_json};
use crate::instance_identity::InstanceIdentity;
use cccc_contracts::Event;
use std::io;
use std::path::PathBuf;

/// The most events a replica keeps waiting for an earlier seq.
pub const MAX_WAITING: usize = 8192;

#[derive(Debug, PartialEq, Eq)]
pub enum ImportOutcome {
    /// Appended, together with this many waiting events it released.
    Appended {
        released: usize,
    },
    AlreadyHeld,
    /// Kept until the missing earlier events arrive.
    Waiting,
    Rejected(EventChainError),
}

fn ledger(home: &HomeLayout, group_id: &str) -> PathBuf {
    home.groups_dir().join(group_id).join("ledger.jsonl")
}

fn waiting_dir(home: &HomeLayout, group_id: &str) -> PathBuf {
    home.root()
        .join("state")
        .join("shared_groups")
        .join(group_id)
        .join("pending")
}

fn waiting_path(home: &HomeLayout, group_id: &str, author: &str, seq: u64) -> PathBuf {
    waiting_dir(home, group_id).join(format!("{author}-{seq:020}.json"))
}

/// Import the events held here that are now due (§10): for each author, the
/// one waiting at its next `seq`, which time may have released while no member
/// was online to send it again. Each goes through the ordinary import, so the
/// roster, chain and clock are checked again; a rejected one is dropped. Calls
/// `appended` as `import_with` does, and returns how many were imported.
pub fn release_due(
    home: &HomeLayout,
    group_id: &str,
    appended: &mut dyn FnMut(&Event),
) -> io::Result<usize> {
    let store = SharedGroupStore::new(home, group_id)?;
    let authors: Vec<String> = store
        .roster()?
        .members
        .iter()
        .map(|member| member.handle.clone())
        .collect();
    let mut imported = 0;
    for author in authors {
        let next = store.state()?.head(&author).seq + 1;
        let path = waiting_path(home, group_id, &author, next);
        let Ok(event) = read_json::<Event>(&path) else {
            continue;
        };
        match import_with(home, group_id, &event, appended)? {
            ImportOutcome::Appended { released } => imported += 1 + released,
            ImportOutcome::Waiting => {}
            ImportOutcome::AlreadyHeld | ImportOutcome::Rejected(_) => {
                std::fs::remove_file(&path)?;
            }
        }
    }
    Ok(imported)
}

/// Whether this replica already holds `author`'s event `seq`, waiting for an
/// earlier one or for the local clock (§10). Fetching it again changes nothing.
#[must_use]
pub fn is_waiting(home: &HomeLayout, group_id: &str, author: &str, seq: u64) -> bool {
    waiting_path(home, group_id, author, seq).is_file()
}

fn own_handle(home: &HomeLayout, store: &SharedGroupStore) -> io::Result<String> {
    let identity = InstanceIdentity::load(home)?;
    store
        .roster()?
        .member_by_key(&identity.public_key_b64)
        .map(|member| member.handle.clone())
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "not a member"))
}

/// Import one event in wire form.
pub fn import(home: &HomeLayout, group_id: &str, wire: &Event) -> io::Result<ImportOutcome> {
    import_with(home, group_id, wire, &mut |_| {})
}

/// `import`, calling `appended` with each event in the local form it was stored
/// in, the released waiting ones included.
pub fn import_with(
    home: &HomeLayout,
    group_id: &str,
    wire: &Event,
    appended: &mut dyn FnMut(&Event),
) -> io::Result<ImportOutcome> {
    let store = SharedGroupStore::new(home, group_id)?;
    let lock = home
        .root()
        .join("state")
        .join("shared_groups")
        .join(group_id)
        .join("import.lock");
    with_exclusive_lock(&lock, || {
        let own = own_handle(home, &store)?;
        let first = import_one(home, group_id, &store, &own, wire, appended)?;
        let ImportOutcome::Appended { .. } = first else {
            return Ok(first);
        };
        let (author, seq) = SgMeta::of(wire)
            .map(|meta| (meta.author, meta.seq))
            .unwrap_or_default();
        // The same event may also wait here from an earlier fetch, held for the
        // clock: it is in the ledger now, so the copy only took a waiting slot.
        let held = waiting_path(home, group_id, &author, seq);
        if held.is_file() {
            std::fs::remove_file(&held)?;
        }
        let mut released = 0;
        loop {
            let next = store.state()?.head(&author).seq + 1;
            let path = waiting_path(home, group_id, &author, next);
            let Ok(event) = read_json::<Event>(&path) else {
                break;
            };
            let outcome = import_one(home, group_id, &store, &own, &event, appended)?;
            if outcome == ImportOutcome::Waiting {
                break;
            }
            std::fs::remove_file(&path)?;
            if !matches!(outcome, ImportOutcome::Appended { .. }) {
                break;
            }
            released += 1;
        }
        Ok(ImportOutcome::Appended { released })
    })
}

fn import_one(
    home: &HomeLayout,
    group_id: &str,
    store: &SharedGroupStore,
    own: &str,
    wire: &Event,
    appended: &mut dyn FnMut(&Event),
) -> io::Result<ImportOutcome> {
    let roster = store.roster()?;
    let state = store.state()?;
    let author = SgMeta::of(wire).map(|meta| meta.author).unwrap_or_default();
    let (meta, head) = match verify_event(&roster, wire, &state.head(&author)) {
        Ok(verified) => verified,
        Err(EventChainError::AlreadyHeld { .. }) => return Ok(ImportOutcome::AlreadyHeld),
        Err(EventChainError::Gap { seq, .. }) => return wait(home, group_id, &author, seq, wire),
        Err(rejected) => return Ok(ImportOutcome::Rejected(rejected)),
    };
    let clock = Hlc::parse(&meta.hlc).unwrap_or_default();
    let now = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(0);
    if clock.too_far_ahead(now) {
        // Held until the local clock catches up (§10).
        return wait(home, group_id, &author, meta.seq, wire);
    }
    let mut local = wire.clone();
    to_local(&mut local, own);
    crate::ledger::append(&ledger(home, group_id), &local)?;
    store.locked(|| {
        let mut state = store.state()?;
        state.heads.insert(author.clone(), head.clone());
        state.observe(clock);
        store.save_state(&state)
    })?;
    super::agents::apply(store, &author, wire)?;
    appended(&local);
    Ok(ImportOutcome::Appended { released: 0 })
}

fn wait(
    home: &HomeLayout,
    group_id: &str,
    author: &str,
    seq: u64,
    wire: &Event,
) -> io::Result<ImportOutcome> {
    let dir = waiting_dir(home, group_id);
    std::fs::create_dir_all(&dir)?;
    let waiting = std::fs::read_dir(&dir)?.count();
    let path = waiting_path(home, group_id, author, seq);
    if waiting >= MAX_WAITING && !path.exists() {
        return Err(io::Error::other(
            "too many shared Group events are waiting for earlier ones",
        ));
    }
    write_secret_json(&path, wire)?;
    Ok(ImportOutcome::Waiting)
}

/// This replica's version vector.
pub fn version_vector(home: &HomeLayout, group_id: &str) -> io::Result<VersionVector> {
    Ok(SharedGroupStore::new(home, group_id)?
        .state()?
        .version_vector())
}

/// Events of `author` from `from_seq` on, in wire form and seq order, at most `limit`.
pub fn export(
    home: &HomeLayout,
    group_id: &str,
    author: &str,
    from_seq: u64,
    limit: usize,
) -> io::Result<Vec<Event>> {
    let store = SharedGroupStore::new(home, group_id)?;
    let own = own_handle(home, &store)?;
    let roster = store.roster()?;
    let mut events: Vec<(u64, Event)> = crate::ledger::read_all(&ledger(home, group_id))?
        .into_iter()
        .filter_map(|event| {
            let meta = SgMeta::of(&event)?;
            (meta.author == author
                && meta.seq >= from_seq
                && !super::store::revoked(&roster, author, meta.seq))
            .then_some((meta.seq, event))
        })
        .collect();
    events.sort_by_key(|(seq, _)| *seq);
    Ok(events
        .into_iter()
        .take(limit)
        .map(|(_, event)| wire_form(&event, &own).0)
        .collect())
}
