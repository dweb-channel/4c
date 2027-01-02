//! Follows every Group's ledger while a browser is subscribed, and notifies
//! the subscriptions of the messages and reply requests addressed to the
//! user while this Web service runs.
//!
//! Each Group is followed at its own ledger position. The shared event feed
//! only says which ledger changed: it replays history a reader has not seen,
//! such as a newly imported Group's. A binding begins after the newest event
//! each Group had when it was made, and every batch is read before the
//! bindings it goes to, so an event added after a binding was saved reaches
//! it and nothing older does. A Group that appears while following is read
//! from after its import, or from its start while its whole history is
//! short: history is never announced.
//!
//! A message is sent once, best effort. A request a push service could not
//! take is offered again, with backoff, while it stays open and this process
//! runs. Nothing is replayed after a restart, and nothing runs until a
//! browser subscribes.

mod delivery;
mod follow;
mod payload;
mod scan;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use cccc_client::DaemonClient;
use cccc_contracts::Event;
use cccc_core::ledger;
use cccc_core::{GroupStore, HomeLayout};
use serde_json::Value;
use tokio::sync::{Notify, broadcast};
use tokio::time::Instant;

use super::crypto::VapidKey;
use super::sender::Sender;
use super::store::{PushStore, Subscription};
use crate::ledger_event_hub::LedgerEventHub;
use follow::{Followed, Resume};
use payload::request_group;

#[cfg(test)]
use super::store::{NotificationLevel, Owner};
#[cfg(test)]
use cccc_contracts::needs_you::{NeedsYouItem, NeedsYouKind};
#[cfg(test)]
use cccc_contracts::{DaemonRequest, reply_question};
#[cfg(test)]
use cccc_core::access_tokens::AccessTokenStore;
#[cfg(test)]
use delivery::Permit;
#[cfg(test)]
use follow::{NEW_GROUP_EVENTS, SEEN};
#[cfg(test)]
use payload::{GroupNames, urgent_item_fingerprint, urgent_payload};
#[cfg(test)]
use scan::cursor_advances;
#[cfg(test)]
use serde_json::{Map, json};

/// How often every followed ledger is read again, for a change the feed did
/// not report, and the Groups are listed for new ones.
const SWEEP: Duration = Duration::from_secs(30);
/// How often a process that does not send tries to become the sender.
const CLAIM_RETRY: Duration = Duration::from_secs(60);

/// Whether this Web process can send, shared with the routes.
#[derive(Default)]
pub(crate) struct Runtime {
    /// Wakes the notifier when a browser subscribes.
    pub(crate) wake: Notify,
    state: AtomicU8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SenderState {
    Starting,
    /// This process sends.
    Here,
    /// Another Web process for this CCCC_HOME sends; this one takes over if
    /// that one stops.
    Elsewhere,
    /// Nothing can send from here: no claim or no client could be made.
    Unavailable,
}

impl SenderState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Here => "here",
            Self::Elsewhere => "elsewhere",
            Self::Unavailable => "unavailable",
        }
    }
}

impl Runtime {
    pub(crate) fn state(&self) -> SenderState {
        match self.state.load(Ordering::Relaxed) {
            1 => SenderState::Here,
            2 => SenderState::Elsewhere,
            3 => SenderState::Unavailable,
            _ => SenderState::Starting,
        }
    }

    pub(crate) fn set(&self, state: SenderState) {
        let value = match state {
            SenderState::Starting => 0,
            SenderState::Here => 1,
            SenderState::Elsewhere => 2,
            SenderState::Unavailable => 3,
        };
        self.state.store(value, Ordering::Relaxed);
    }
}

pub(crate) fn spawn(
    home: HomeLayout,
    events: LedgerEventHub,
    runtime: Arc<Runtime>,
    shutdown: broadcast::Receiver<()>,
) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        runtime.set(SenderState::Unavailable);
        return;
    };
    handle.spawn(run(home, events, runtime, shutdown));
}

async fn run(
    home: HomeLayout,
    events: LedgerEventHub,
    runtime: Arc<Runtime>,
    mut shutdown: broadcast::Receiver<()>,
) {
    let sender = match Sender::new() {
        Ok(sender) => sender,
        Err(error) => {
            tracing::warn!(%error, "Web Push notifications are unavailable");
            runtime.set(SenderState::Unavailable);
            return;
        }
    };
    let Some(_claim) = take_claim(&home, &runtime, &mut shutdown).await else {
        return;
    };
    let mut notifier = Notifier::new(home, sender);
    loop {
        match notifier.subscribed() {
            Ok(true) => {}
            // Asleep until a browser subscribes. Another Web process may
            // save the binding, so the store is looked at again from time
            // to time; what was written meanwhile follows its starting point.
            _ => {
                tokio::select! {
                    _ = shutdown.recv() => return,
                    () = runtime.wake.notified() => {}
                    () = tokio::time::sleep(SWEEP) => {}
                }
                continue;
            }
        }
        let mut feed = events.subscribe_global();
        notifier.activate().await;
        let mut sweep = tokio::time::interval_at(Instant::now() + SWEEP, SWEEP);
        sweep.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        while notifier.active {
            let retry = notifier.retry;
            tokio::select! {
                _ = shutdown.recv() => return,
                // A new binding is taken up by the next batch it is owed.
                () = runtime.wake.notified() => {}
                () = until(retry) => notifier.retry_pending().await,
                _ = sweep.tick() => notifier.sweep().await,
                received = feed.recv() => match received {
                    Ok(event) => notifier.changed(&event).await,
                    Err(broadcast::error::RecvError::Lagged(_)) => notifier.sweep().await,
                    Err(broadcast::error::RecvError::Closed) => return,
                },
            }
        }
        notifier.sleep();
    }
}

/// Become the one sender for this CCCC_HOME. While another Web process
/// holds the claim this one waits, and takes over when that process stops.
async fn take_claim(
    home: &HomeLayout,
    runtime: &Runtime,
    shutdown: &mut broadcast::Receiver<()>,
) -> Option<File> {
    loop {
        match claim(home) {
            Ok(file) => {
                runtime.set(SenderState::Here);
                return Some(file);
            }
            Err(Claim::Held) => runtime.set(SenderState::Elsewhere),
            Err(Claim::Failed(error)) => {
                if runtime.state() != SenderState::Unavailable {
                    tracing::warn!(%error, "Web Push notifications cannot be sent from here");
                }
                runtime.set(SenderState::Unavailable);
            }
        }
        tokio::select! {
            _ = shutdown.recv() => return None,
            () = tokio::time::sleep(CLAIM_RETRY) => {}
        }
    }
}

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

enum Claim {
    /// Another process holds it.
    Held,
    Failed(io::Error),
}

fn claim(home: &HomeLayout) -> Result<File, Claim> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(home.root().join("web_push.sender.lock"))
        .map_err(Claim::Failed)?;
    match fs2::FileExt::try_lock_exclusive(&file) {
        Ok(()) => Ok(file),
        Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
            Err(Claim::Held)
        }
        Err(error) => Err(Claim::Failed(error)),
    }
}

/// Where a binding made now starts: the newest event of each registered
/// Group in `visible` (every Group when `None`), or an empty id for one with
/// nothing written yet. A Group without an entry was not visible then.
///
/// A registered Group whose directory is gone (being deleted, or left in
/// the registry by an interrupted delete) gets no entry rather than failing
/// every subscription. If it comes back, a Group the notifier was following
/// resumes after the last event it handled, and one it never followed is
/// read as a Group that appeared: either way, as for every binding.
pub(crate) fn starting_points(
    home: &HomeLayout,
    visible: Option<&HashSet<String>>,
) -> io::Result<BTreeMap<String, String>> {
    let store = GroupStore::new(home.clone())?;
    let mut since = BTreeMap::new();
    for meta in store.list()? {
        if visible.is_some_and(|visible| !visible.contains(&meta.group_id)) {
            continue;
        }
        let path = store.ledger_path(&meta.group_id)?;
        let newest = match ledger::tail(&path, 1) {
            Ok(mut events) => events.pop().map(|event| event.id).unwrap_or_default(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if store.group_dir(&meta.group_id)?.exists() {
                    return Err(error);
                }
                continue;
            }
            Err(error) => return Err(error),
        };
        since.insert(meta.group_id, newest);
    }
    Ok(since)
}

struct Notifier {
    home: HomeLayout,
    store: PushStore,
    client: DaemonClient,
    sender: Sender,
    /// Bindings stored when this process started, or when it first could
    /// read them: they begin where it does. Unknown until then.
    earlier: Option<HashSet<String>>,
    groups: HashMap<String, Followed>,
    /// Groups not followed yet, with where to begin: an empty ledger, or one
    /// that could not be read. Tried again on every sweep.
    waiting: HashMap<String, Resume>,
    /// Whether the registered Groups were listed since waking. Until then a
    /// Group the feed names is not taken for a new one.
    listed: bool,
    /// Bindings that reached their starting point in a Group.
    passed: HashSet<(String, String)>,
    /// Requests per binding that a push service did not take yet.
    pending: HashMap<String, Vec<String>>,
    /// Bindings whose push service failed: nothing is sent to them until
    /// their next try, and their requests wait in `pending`.
    broken: HashSet<String>,
    /// When each binding with something to try again is tried: a broken one,
    /// or one with requests kept. Each has its own, so one push service that
    /// keeps failing does not hold back another.
    due: HashMap<String, Instant>,
    /// Tries in a row that a binding's push service failed; it waits longer
    /// after each, and a try that reaches the service starts it over.
    failures: HashMap<String, u32>,
    /// The earliest due try.
    retry: Option<Instant>,
    /// Cleared when no subscription is left, which stops the following.
    active: bool,
    /// Baseline and seen fingerprints for live urgent Needs You items
    /// (`waiting_approval` / `member_error`) pulled from `needs_you_summary`.
    urgent_seeded: bool,
    urgent_seen: HashSet<String>,
}

impl Notifier {
    fn new(home: HomeLayout, sender: Sender) -> Self {
        let mut notifier = Self {
            client: DaemonClient::new(home.clone()).without_voice_origin(),
            store: PushStore::new(home.clone()),
            home,
            sender,
            earlier: None,
            groups: HashMap::new(),
            waiting: HashMap::new(),
            listed: false,
            passed: HashSet::new(),
            pending: HashMap::new(),
            broken: HashSet::new(),
            due: HashMap::new(),
            failures: HashMap::new(),
            retry: None,
            active: false,
            urgent_seeded: false,
            urgent_seen: HashSet::new(),
        };
        // Bindings that cannot be read now are not taken for none: they
        // would be sent what was written before this process started.
        if let Err(error) = notifier.snapshot() {
            tracing::warn!(%error, "could not read the Web Push subscriptions");
        }
        notifier
    }

    /// The key and the bindings stored now. The first read that succeeds
    /// tells which bindings this process found.
    fn snapshot(&mut self) -> io::Result<Option<(VapidKey, Vec<Subscription>)>> {
        let snapshot = self.store.snapshot()?;
        if self.earlier.is_none() {
            self.earlier = Some(
                snapshot
                    .iter()
                    .flat_map(|(_, items)| items)
                    .map(|item| item.binding.clone())
                    .collect(),
            );
        }
        Ok(snapshot)
    }

    fn stored_before(&self, binding: &str) -> bool {
        self.earlier
            .as_ref()
            .is_some_and(|earlier| earlier.contains(binding))
    }

    fn subscribed(&mut self) -> io::Result<bool> {
        Ok(self.snapshot()?.is_some_and(|(_, items)| !items.is_empty()))
    }

    /// The key and the bindings now. With none left the notifier sleeps.
    /// What is kept for a binding no longer stored is let go.
    fn bindings(&mut self) -> Option<(VapidKey, Vec<Subscription>)> {
        match self.snapshot() {
            Ok(Some((key, items))) if !items.is_empty() => {
                let current = items
                    .iter()
                    .map(|item| item.binding.as_str())
                    .collect::<HashSet<_>>();
                self.passed
                    .retain(|(binding, _)| current.contains(binding.as_str()));
                self.pending
                    .retain(|binding, _| current.contains(binding.as_str()));
                self.broken
                    .retain(|binding| current.contains(binding.as_str()));
                self.due
                    .retain(|binding, _| current.contains(binding.as_str()));
                self.failures
                    .retain(|binding, _| current.contains(binding.as_str()));
                self.reschedule();
                Some((key, items))
            }
            Ok(_) => {
                self.active = false;
                None
            }
            Err(error) => {
                tracing::warn!(%error, "could not read the Web Push subscriptions");
                None
            }
        }
    }

    /// Start following every registered Group at its end.
    async fn activate(&mut self) {
        self.active = true;
        let Some((key, subscriptions)) = self.bindings() else {
            return;
        };
        let mut owed = Vec::new();
        match GroupStore::new(self.home.clone()).and_then(|store| store.list()) {
            Ok(groups) => {
                self.listed = true;
                for meta in groups {
                    self.start(&meta.group_id, Resume::End, &subscriptions, &mut owed);
                }
            }
            Err(error) => tracing::warn!(%error, "could not list the Groups to follow"),
        }
        self.send(&key, &subscriptions, owed).await;
        // Seed urgent Needs You baseline (approvals & member errors) so
        // pre-existing items do not flood subscribers on startup.
        self.sync_urgent_needs().await;
    }

    fn sleep(&mut self) {
        self.groups.clear();
        self.waiting.clear();
        self.passed.clear();
        self.pending.clear();
        self.broken.clear();
        self.due.clear();
        self.failures.clear();
        self.listed = false;
        self.retry = None;
        self.urgent_seeded = false;
        self.urgent_seen.clear();
    }

    /// A ledger the feed reported as changed.
    async fn changed(&mut self, event: &Event) {
        let group_id = event.group_id.clone();
        if event.kind == "group.deleted" {
            self.groups.remove(&group_id);
            self.waiting.remove(&group_id);
            self.passed.retain(|(_, group)| *group != group_id);
            // Its requests can no longer be answered.
            for requests in self.pending.values_mut() {
                requests.retain(|request| request_group(request) != Some(group_id.as_str()));
            }
            self.pending.retain(|_, requests| !requests.is_empty());
            self.reschedule();
            return;
        }
        if event.kind == "actor.activity"
            && event.data.get("needs_you_changed") == Some(&Value::Bool(true))
        {
            self.sync_urgent_needs().await;
        }
        if self.groups.contains_key(&group_id) {
            self.follow(&group_id).await;
        } else if self.listed {
            let resume = self
                .waiting
                .get(&group_id)
                .cloned()
                .unwrap_or(Resume::Start);
            self.begin(&group_id, resume).await;
        }
    }

    /// Read every followed ledger again, and list the Groups for any that
    /// appeared or could not be followed before.
    async fn sweep(&mut self) {
        if let Ok(false) = self.subscribed() {
            self.active = false;
            return;
        }
        self.sync_urgent_needs().await;
        if !self.active {
            return;
        }
        let followed = self.groups.keys().cloned().collect::<Vec<_>>();
        for group_id in followed {
            self.follow(&group_id).await;
            if !self.active {
                return;
            }
        }
        let registered = match GroupStore::new(self.home.clone()).and_then(|store| store.list()) {
            Ok(groups) => groups
                .into_iter()
                .map(|meta| meta.group_id)
                .collect::<HashSet<_>>(),
            Err(error) => {
                tracing::warn!(%error, "could not list the Groups to follow");
                return;
            }
        };
        self.groups
            .retain(|group_id, _| registered.contains(group_id));
        self.waiting
            .retain(|group_id, _| registered.contains(group_id));
        // Before the first listing every Group already existed.
        let new = if self.listed {
            Resume::Start
        } else {
            Resume::End
        };
        self.listed = true;
        for group_id in registered {
            if self.groups.contains_key(&group_id) {
                continue;
            }
            let resume = self
                .waiting
                .get(&group_id)
                .cloned()
                .unwrap_or_else(|| new.clone());
            self.begin(&group_id, resume).await;
            if !self.active {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
