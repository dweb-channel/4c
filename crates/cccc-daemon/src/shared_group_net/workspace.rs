//! The shared folder, exchanged directly between members. Every member holds the full signed
//! history and pulls what it lacks, including other members' saves, from whoever is online.
//! The owner's computer has no special part in this.
use super::{Response, key_b64, wake};
use cccc_core::fs::{read_json, write_secret_json};
use cccc_core::instance_identity::{InstanceIdentity, peer_id_from_public_key, verify_signature};
use cccc_core::shared_group::{Roster, SharedGroupStore, join_key::validate_group_id};
use cccc_core::shared_workspace_v2::checkout::{Checkout, Report, Watch};
#[cfg(test)]
use cccc_core::shared_workspace_v2::checkout::{Deletions, Step};
use cccc_core::shared_workspace_v2::resolve::{self, Keep, OpenConflict};
use cccc_core::shared_workspace_v2::store::WorkspaceStore;
use cccc_core::shared_workspace_v2::{
    EquivocationProof, RecordHeader, SaveDecision, SaveRecord, WorkspaceCutoffs, record_id,
};
use cccc_core::{GroupStore, HomeLayout};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

mod folders;
mod history_api;
#[path = "merges.rs"]
mod merges;
mod sync;

pub(super) use folders::spawn_update;
pub use folders::{
    add_folder, continue_draft, decide_deletions, draft_retired, finish_agent_folders,
    folder_status, has_agent_folder, open_agent_folder, ready, waiting_decisions,
};
#[cfg(test)]
use folders::{background_pass, retired_drafts, update_folders};
pub use history_api::{
    compare_conflict, folder_change, folder_history, folder_restore, resolve_conflict,
};
#[cfg(test)]
pub(super) use sync::pull;
pub(super) use sync::{may_leave, serve, spawn_pull};

/// How long a folder has to stay unchanged before its edits are shared.
const QUIET: Duration = Duration::from_secs(5);
/// How long to leave a folder alone after one, two, and more passes in a row without anything
/// to do. Reading every file of every folder each round costs more than all the chat. An edit
/// made without a message is then noticed at most this much later.
const IDLE: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_secs(15),
    Duration::from_secs(30),
];
/// Raw bytes per answer. Base64 and JSON keep it well below the frame limit.
const PAGE: usize = 4 * 1024 * 1024;
const MAX_HASHES: usize = 512;
/// Wait before asking a member again that is offline or runs an older version.
const RETRY: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "want", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Ask {
    State,
    Records {
        author: String,
        from: u64,
        limit: usize,
    },
    Files {
        hashes: Vec<String>,
    },
    Part {
        hash: String,
        offset: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "got", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Reply {
    /// This member can take part, but has no folder yet.
    Nothing,
    State {
        heads: BTreeMap<String, (u64, String)>,
        cutoffs: Option<WorkspaceCutoffs>,
        proofs: Vec<EquivocationProof>,
        voided: Vec<RecordHeader>,
        drafts: Box<Drafts>,
    },
    Records {
        records: Vec<SaveRecord>,
    },
    /// `large` files are read in parts instead.
    Files {
        files: Vec<(String, String)>,
        large: Vec<String>,
    },
    Part {
        data: String,
        size: u64,
    },
}

/// Agent folders of the earlier version, by agent. Every member keeps the list, so nobody
/// needs the owner to continue with their own unfinished work.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Drafts {
    list: BTreeMap<String, Draft>,
    /// The last save that the owner started the folder with. All bases come before it.
    start: String,
    /// By the owner. A wrong version here could undo what others did.
    sig: String,
}

impl Drafts {
    fn material(&self, group_id: &str) -> io::Result<Vec<u8>> {
        let text = serde_json::to_string(&(group_id, &self.start, &self.list))?;
        Ok(format!("cccc-shared-folder-drafts-v1:{text}").into_bytes())
    }

    fn verified(self, roster: &Roster) -> io::Result<Self> {
        let material = self.material(&roster.group_id)?;
        let key = &roster.owner_key;
        let valid = peer_id_from_public_key(key)
            .is_some_and(|id| verify_signature(&id, key, &self.sig, &material));
        if valid {
            Ok(self)
        } else {
            Err(other("unexpected list of drafts"))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Draft {
    /// The last version of the draft that the owner received.
    head: String,
    /// The save that the draft builds on.
    base: String,
}

#[derive(Default)]
struct Slot {
    store: Option<WorkspaceStore>,
    watches: BTreeMap<PathBuf, Watch>,
    /// Drafts whose agents now work in the common project. They still need
    /// a successful, current checkout before they can be detached.
    retiring: BTreeSet<String>,
    /// The latest outcome per agent, for the status.
    last: BTreeMap<String, Result<Report, String>>,
}

type Key = (PathBuf, String);
type Lane = (PathBuf, String, Option<[u8; 32]>);

struct Running(Lane);

impl Running {
    fn lanes() -> &'static Mutex<BTreeSet<Lane>> {
        static LANES: OnceLock<Mutex<BTreeSet<Lane>>> = OnceLock::new();
        LANES.get_or_init(Default::default)
    }

    fn start(home: &HomeLayout, group_id: &str, peer: Option<[u8; 32]>) -> Option<Self> {
        let lane = (home.root().to_path_buf(), group_id.to_owned(), peer);
        // Build the guard only for a free lane. Dropping one frees its lane.
        let free = lock(Self::lanes()).insert(lane.clone());
        if free { Some(Self(lane)) } else { None }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        lock(Self::lanes()).remove(&self.0);
    }
}

fn slot(home: &HomeLayout, group_id: &str) -> Arc<Mutex<Slot>> {
    static SLOTS: OnceLock<Mutex<BTreeMap<Key, Arc<Mutex<Slot>>>>> = OnceLock::new();
    lock(SLOTS.get_or_init(Default::default))
        .entry((home.root().to_path_buf(), group_id.to_owned()))
        .or_default()
        .clone()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// How often the background looks at the folders of one Group.
#[derive(Default)]
struct Pace {
    idle: usize,
    due: Option<Instant>,
    /// Counts calls of `attend`, so a pass that was already running cannot undo one.
    attended: u64,
}

fn pace<T>(home: &HomeLayout, group_id: &str, use_pace: impl FnOnce(&mut Pace) -> T) -> T {
    static PACES: OnceLock<Mutex<BTreeMap<Key, Pace>>> = OnceLock::new();
    let mut paces = lock(PACES.get_or_init(Default::default));
    use_pace(
        paces
            .entry((home.root().to_path_buf(), group_id.to_owned()))
            .or_default(),
    )
}

impl Pace {
    /// Which `attend` calls a pass that starts now has seen. `None` while it is too early.
    fn start(&self, now: Instant) -> Option<u64> {
        self.due
            .is_none_or(|due| due <= now)
            .then_some(self.attended)
    }

    fn finish(&mut self, started: u64, idle: bool, now: Instant) {
        if self.attended != started {
            return;
        }
        if idle {
            self.due = Some(now + IDLE[self.idle.min(IDLE.len() - 1)]);
            self.idle += 1;
        } else {
            (self.idle, self.due) = (0, None);
        }
    }

    fn attend(&mut self) {
        (self.idle, self.due) = (0, None);
        self.attended += 1;
    }
}

/// Something happens in this Group's folders, or somebody looks at them: the next round
/// updates them again.
pub(crate) fn attend(home: &HomeLayout, group_id: &str) {
    pace(home, group_id, Pace::attend);
}

fn root(home: &HomeLayout, group_id: &str) -> PathBuf {
    super::shared_dir(home).join(group_id).join("folder")
}

fn checkouts_path(home: &HomeLayout, group_id: &str) -> PathBuf {
    root(home, group_id).join("checkouts.json")
}

fn drafts(home: &HomeLayout, group_id: &str) -> io::Result<Drafts> {
    let path = root(home, group_id).join("drafts.json");
    if path.try_exists()? {
        read_json(&path)
    } else {
        Ok(Drafts::default())
    }
}

/// Prepare the folder aside, then make it visible in one step.
fn begin(
    home: &HomeLayout,
    group_id: &str,
    fill: impl FnOnce(&Path) -> io::Result<Drafts>,
) -> io::Result<()> {
    validate_group_id(group_id)?;
    let slot = slot(home, group_id);
    let _guard = lock(&slot);
    if has_folder(home, group_id) {
        return Ok(());
    }
    let new = root(home, group_id).with_extension("new");
    if new.try_exists()? {
        // Left by an attempt that was stopped. Nobody has seen it.
        std::fs::remove_dir_all(&new)?;
    }
    std::fs::create_dir_all(&new)?;
    let drafts = fill(&new)?;
    write_secret_json(&new.join("drafts.json"), &drafts)?;
    write_secret_json(&new.join("checkouts.json"), &Vec::<Checkout>::new())?;
    std::fs::rename(&new, root(home, group_id))
}

/// The owner starts the folder with these versions of the project, oldest first. `drafts`
/// gives the version that each draft of the earlier version builds on.
pub fn start_folder(
    home: &HomeLayout,
    group_id: &str,
    versions: &[PathBuf],
    drafts: &BTreeMap<String, (String, usize)>,
) -> io::Result<()> {
    let identity = InstanceIdentity::load(home)?;
    let roster = SharedGroupStore::new(home, group_id)?.roster()?;
    if roster.owner_key != identity.public_key_b64 {
        return Err(other("only the owner can start the shared folder"));
    }
    begin(home, group_id, |new| {
        let mut store = WorkspaceStore::open(new, roster)?;
        let author = own_handle(&store, &identity)?;
        let mut saves: Vec<String> = Vec::new();
        for version in versions {
            let base = saves.last().cloned().into_iter().collect();
            let saved = store
                .engine_mut()
                .create_save_from_tracked(&identity, &author, base, version)
                .map_err(other)?;
            let SaveDecision::Saved(record) = saved else {
                return Err(other("could not read the earlier version"));
            };
            saves.push(record_id(&record));
        }
        store.persist()?;
        let list = drafts
            .iter()
            .map(|(agent, (head, version))| {
                let base = saves
                    .get(*version)
                    .ok_or_else(|| other("unknown version"))?;
                let draft = Draft {
                    head: head.clone(),
                    base: base.clone(),
                };
                Ok((agent.clone(), draft))
            })
            .collect::<io::Result<_>>()?;
        let mut drafts = Drafts {
            list,
            start: saves
                .last()
                .cloned()
                .ok_or_else(|| other("nothing to start with"))?,
            sig: String::new(),
        };
        drafts.sig = identity.sign(&drafts.material(group_id)?)?;
        Ok(drafts)
    })?;
    wake(home);
    Ok(())
}

fn supporting() -> &'static Mutex<BTreeSet<Lane>> {
    static SEEN: OnceLock<Mutex<BTreeSet<Lane>>> = OnceLock::new();
    SEEN.get_or_init(Default::default)
}

/// Members that did not show yet that their version knows this folder: offline since this
/// instance started, or not updated.
pub fn members_to_update(home: &HomeLayout, group_id: &str) -> io::Result<Vec<String>> {
    let own = InstanceIdentity::load(home)?.public_key_b64;
    let roster = SharedGroupStore::new(home, group_id)?.roster()?;
    let seen = lock(supporting());
    Ok(roster
        .active()
        .filter(|m| m.key != own)
        .filter(|m| {
            let lane = (
                home.root().to_path_buf(),
                group_id.to_owned(),
                super::key_bytes(&m.key),
            );
            !seen.contains(&lane)
        })
        .map(|m| m.handle.clone())
        .collect())
}

/// Whether this instance takes part in the folder that members exchange directly.
#[must_use]
pub fn has_folder(home: &HomeLayout, group_id: &str) -> bool {
    checkouts_path(home, group_id).is_file()
}

/// Open the history, or reuse it, with the current members.
fn open<'a>(home: &HomeLayout, group_id: &str, slot: &'a mut Slot) -> io::Result<&'a mut Slot> {
    validate_group_id(group_id)?;
    if !has_folder(home, group_id) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "shared folder unavailable",
        ));
    }
    let roster = SharedGroupStore::new(home, group_id)?.roster()?;
    if slot.store.is_none() {
        slot.store = Some(WorkspaceStore::open(&root(home, group_id), roster.clone())?);
    }
    if let Some(store) = &mut slot.store
        && store.engine().roster() != &roster
    {
        store.engine_mut().apply_roster(roster).map_err(other)?;
    }
    if let Some(store) = &mut slot.store
        && let Err(error) = folders::end_removed(home, store)
    {
        slot.store = None;
        return Err(error);
    }
    Ok(slot)
}

/// Read the open history. A request that finds nothing costs nothing.
fn with_history<T>(
    home: &HomeLayout,
    group_id: &str,
    work: impl FnOnce(&WorkspaceStore) -> io::Result<T>,
) -> io::Result<T> {
    let slot = slot(home, group_id);
    let mut slot = lock(&slot);
    let slot = open(home, group_id, &mut slot)?;
    work(slot.store.as_ref().expect("opened"))
}

/// Run `work` on the open history and write its result to disk before releasing it. After
/// any error the history is read from disk again, so nothing unsaved is ever served.
fn with_store<T>(
    home: &HomeLayout,
    group_id: &str,
    work: impl FnOnce(&mut WorkspaceStore, &mut Slot) -> io::Result<T>,
) -> io::Result<T> {
    let slot = slot(home, group_id);
    let mut slot = lock(&slot);
    let slot = open(home, group_id, &mut slot)?;
    let mut store = slot.store.take().expect("opened");
    let result = work(&mut store, slot)?;
    store.persist()?;
    slot.store = Some(store);
    Ok(result)
}

fn other(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

fn own_handle(store: &WorkspaceStore, identity: &InstanceIdentity) -> io::Result<String> {
    store
        .engine()
        .roster()
        .member_by_key(&identity.public_key_b64)
        .filter(|m| m.removed.is_none())
        .map(|m| m.handle.clone())
        .ok_or_else(|| other("not a member of this Group"))
}

/// Forget open histories, so another process or a restarted endpoint can take over.
pub(super) fn close(home: &HomeLayout) {
    for group_id in SharedGroupStore::list(home).unwrap_or_default() {
        lock(&slot(home, &group_id)).store = None;
    }
}

pub(super) fn answer(home: &HomeLayout, peer: [u8; 32], group_id: &str, ask: Ask) -> Response {
    match serve(home, &key_b64(peer), group_id, ask) {
        Ok(reply) => Response::Workspace { reply },
        Err(error) => {
            tracing::debug!(%error, group_id, "refused a shared folder request");
            super::refused("shared folder unavailable")
        }
    }
}

#[cfg(test)]
#[path = "workspace_tests.rs"]
mod tests;
