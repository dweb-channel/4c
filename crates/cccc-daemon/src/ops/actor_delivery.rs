use cccc_contracts::event::DeliveryEvidence;
use cccc_contracts::{Actor, ActorRuntime, ActorSubmit, Event, GroupState};
use cccc_core::{GroupDoc, HomeLayout, inbox};
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::ops::actor_delivery_worker;
use crate::ops::runtime_delivery::{DeliveryOutcome, DeliveryReason, DeliveryRecord};

mod dispatch;
mod drain;
mod gaps;
mod lifecycle;
mod priority;
mod settlement;
mod terminal;
mod unread;
mod worker;

use dispatch::{DispatchSource, configured_for_push, dispatch_to_inner_outcome, offer_delivery};
pub use dispatch::{dispatch, dispatch_to};
pub(super) use dispatch::{
    dispatch_observed_notice, dispatch_preclaimed, event_targets_actor, receives_push,
    reserve_explicit_deliveries,
};
#[cfg(test)]
pub(crate) use drain::drain_group;
pub(crate) use drain::{
    PreparedDrain, apply_drain, drain_local_completions, pending_group_ids, prepare_drain,
};
pub(super) use gaps::pause_after_resume_refusal;
#[cfg(test)]
pub(crate) use lifecycle::{ShutdownHook, on_shutdown};
pub use lifecycle::{
    ShutdownReason, pause_group, purge_group, shutdown_actor, shutdown_actor_for, shutdown_all,
    shutdown_group,
};
pub(super) use priority::{prioritize, priority_mode};
pub(super) use settlement::{
    append_job_state, close_rejected, complete_job, finish_job, finish_job_with_owner,
    finish_native_before_submit_failure, pause_busy_batch, pause_unsubmitted, release_in_flight,
    return_paused_jobs, settle_busy_jobs, tell_sender, tell_sender_not_sent_to_chet, withdraw_jobs,
    write_job_state,
};
use settlement::{clear_in_flight, close_jobs};
pub(crate) use terminal::{submit_terminal_text_for_session, submit_viewer_text};
use unread::report;
#[cfg(test)]
use unread::web_model_delivery_transport;
pub(super) use unread::{delivery_transport, owner_transport};
pub use unread::{dispatch_group_unread, dispatch_unread, mail_report};
pub(super) use worker::deferred_retry_delay;
#[cfg(test)]
use worker::spawn_worker;
use worker::{Offer, enqueue};

const QUEUE_CAPACITY: usize = 256;
const COMPLETION_CAPACITY: usize = 4096;
const BATCH_CAPACITY: usize = 64;
const DEFERRED_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(4);
const TERMINAL_SUBMIT_DELAY: std::time::Duration = std::time::Duration::from_millis(1_500);
const TERMINAL_REPEAT_SUBMIT_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

type Key = (String, String);
type DeliveryKey = (String, String, String);

pub(super) fn terminal_submit_sequence(actor: &Actor) -> &'static [&'static [u8]] {
    match actor.submit {
        ActorSubmit::Enter
            if matches!(actor.runtime, ActorRuntime::Codex | ActorRuntime::Copilot) =>
        {
            &[b"\r", b"\r"]
        }
        ActorSubmit::Enter => &[b"\r"],
        ActorSubmit::Newline => &[b"\n"],
        ActorSubmit::None => &[],
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DispatchReport {
    pub accepted: bool,
    pub state: &'static str,
    pub targeted: usize,
    pub online: usize,
    pub queued: usize,
}

#[derive(Clone)]
pub(super) struct DeliveryJob {
    pub home: HomeLayout,
    pub group: GroupDoc,
    pub actor: Actor,
    pub event: Event,
    /// Native waiting work owns only its in-memory slot until handoff is ready.
    pub claimed: bool,
    /// The channel that claimed this work. Its outcome is recorded here, even
    /// if the Actor's owner changed since.
    pub transport: &'static str,
}

/// A delivery outcome whose ledger record is still pending. It holds the
/// in-flight slot until recorded, so the event is never dispatched again.
pub(super) struct DeliveryCompletion {
    pub group_id: String,
    pub actor_id: String,
    pub actor_created_at: String,
    pub event_id: String,
    pub transport: String,
    pub outcome: CompletedDelivery,
}

impl DeliveryCompletion {
    fn persist(&self, home: &HomeLayout) -> Result<Event, crate::dispatch::OpError> {
        use crate::ops::runtime_delivery::{
            OwnerAcknowledgement, append_state_with_owner, with_delivery_lock,
        };
        // A removed member's queued completion may still arrive during its
        // successor's claim. Use the same lock to order both ledger writes.
        with_delivery_lock(home, &self.group_id, || {
            Ok(append_state_with_owner(
                home,
                &self.group_id,
                &self.actor_id,
                &self.actor_created_at,
                &self.event_id,
                &self.transport,
                self.outcome.ledger_outcome(),
                OwnerAcknowledgement::AfterWritePermit { known_only: true },
            ))
        })
        .map_err(crate::dispatch::OpError::io)?
    }
}

pub(super) enum CompletedDelivery {
    Accepted(Option<DeliveryEvidence>),
    Withdrawn(String),
    Failed(DeliveryReason),
    Unsubmitted(DeliveryReason),
    Ambiguous(DeliveryReason),
}

impl CompletedDelivery {
    fn ledger_outcome(&self) -> DeliveryRecord<'_> {
        let (outcome, code) = match self {
            Self::Accepted(evidence) => (DeliveryOutcome::Accepted(*evidence), None),
            Self::Withdrawn(reason) => (DeliveryOutcome::Withdrawn(reason), None),
            Self::Failed(reason) => (
                DeliveryOutcome::Failed(&reason.text),
                reason.code.as_deref(),
            ),
            Self::Unsubmitted(reason) => (
                DeliveryOutcome::Unsubmitted(&reason.text),
                reason.code.as_deref(),
            ),
            Self::Ambiguous(reason) => (
                DeliveryOutcome::Ambiguous(&reason.text),
                reason.code.as_deref(),
            ),
        };
        outcome.with_reason_code(code)
    }
}

/// 轻量事件唤醒信号：允许外部（如成员回合结束变 idle 或新消息入队）毫秒级打断
/// `DeliveryWorker` 的退避睡眠，避免 4 秒退避空等，且通过递增序号彻底杜绝丢信号竞态。
pub(super) struct WakeSignal {
    seq: Mutex<u64>,
    priority: Mutex<priority::Requests>,
    cv: Condvar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WaitOutcome {
    Woken,
    TimedOut,
    Cancelled,
}

impl WakeSignal {
    pub(super) fn new() -> Self {
        Self {
            seq: Mutex::new(0),
            priority: Mutex::default(),
            cv: Condvar::new(),
        }
    }

    pub(super) fn snapshot(&self) -> u64 {
        self.seq.lock().map(|guard| *guard).unwrap_or(0)
    }

    pub(super) fn notify(&self) {
        if let Ok(mut guard) = self.seq.lock() {
            *guard = guard.wrapping_add(1);
            self.cv.notify_all();
        }
    }

    /// 休眠最多 `duration`；期间若 `cancelled` 置位立即返回 `Cancelled`，
    /// 若收到晚于 `since` 的唤醒信号立即返回 `Woken`。
    pub(super) fn wait_or_wake(
        &self,
        duration: std::time::Duration,
        cancelled: &AtomicBool,
        since: u64,
    ) -> WaitOutcome {
        if cancelled.load(Ordering::Acquire) {
            return WaitOutcome::Cancelled;
        }
        let deadline = std::time::Instant::now() + duration;
        let Ok(mut guard) = self.seq.lock() else {
            return WaitOutcome::TimedOut;
        };
        loop {
            if cancelled.load(Ordering::Acquire) {
                return WaitOutcome::Cancelled;
            }
            if *guard != since {
                return WaitOutcome::Woken;
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return WaitOutcome::TimedOut;
            }
            let Ok((next_guard, _)) = self.cv.wait_timeout(guard, remaining) else {
                return WaitOutcome::TimedOut;
            };
            guard = next_guard;
        }
    }
}

/// 立即唤醒指定成员的投递 worker（若存在），打断其退避睡眠并立刻重投排队批次。
pub(crate) fn wake_actor(group_id: &str, actor_id: &str) -> bool {
    let wake = {
        let Ok(map) = workers().lock() else {
            return false;
        };
        map.get(&(group_id.to_owned(), actor_id.to_owned()))
            .map(|worker| Arc::clone(&worker.wake))
    };
    if let Some(wake) = wake {
        wake.notify();
        true
    } else {
        false
    }
}

struct DeliveryWorker {
    sender: Option<SyncSender<DeliveryJob>>,
    cancelled: Arc<AtomicBool>,
    /// Set before cancellation when the Actor's runtime owner is replaced.
    replaced: Arc<AtomicBool>,
    wake: Arc<WakeSignal>,
    #[cfg(test)]
    shutdown_hook: Option<Box<dyn FnOnce() + Send>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DeliveryWorker {
    fn shutdown(self) {
        self.shutdown_for(lifecycle::ShutdownReason::Stop);
    }

    fn shutdown_for(mut self, reason: lifecycle::ShutdownReason) {
        if reason == lifecycle::ShutdownReason::Replace {
            self.replaced.store(true, Ordering::Release);
        }
        self.stop();
    }

    fn stop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.wake.notify();
        self.sender.take();
        #[cfg(test)]
        if let Some(hook) = self.shutdown_hook.take() {
            hook();
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("PTY delivery worker panicked during shutdown");
        }
    }
}

impl Drop for DeliveryWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn workers() -> &'static Mutex<HashMap<Key, DeliveryWorker>> {
    static WORKERS: OnceLock<Mutex<HashMap<Key, DeliveryWorker>>> = OnceLock::new();
    WORKERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn completions() -> &'static Mutex<VecDeque<DeliveryCompletion>> {
    static COMPLETIONS: OnceLock<Mutex<VecDeque<DeliveryCompletion>>> = OnceLock::new();
    COMPLETIONS.get_or_init(|| Mutex::new(VecDeque::new()))
}

/// How an attempt ended, until the Group's maintenance tells the sender. It keeps
/// IDs, not the message: a full queue must stay small.
struct SenderNotice {
    group_id: String,
    event_id: String,
    recipient: String,
    delivery_id: String,
    uncertain: bool,
}

fn sender_notices() -> &'static Mutex<VecDeque<SenderNotice>> {
    static NOTICES: OnceLock<Mutex<VecDeque<SenderNotice>>> = OnceLock::new();
    NOTICES.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn in_flight() -> &'static Mutex<HashSet<DeliveryKey>> {
    static IN_FLIGHT: OnceLock<Mutex<HashSet<DeliveryKey>>> = OnceLock::new();
    IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

/// A queue slot owned by the caller until it reaches a worker.
struct DeliverySlot(Option<DeliveryKey>);

impl DeliverySlot {
    fn reserve(group_id: &str, actor_id: &str, event_id: &str) -> Result<Self, Offer> {
        let key = (
            group_id.to_owned(),
            actor_id.to_owned(),
            event_id.to_owned(),
        );
        let mut pending = in_flight().lock().map_err(|_| Offer::Refused)?;
        if pending.insert(key.clone()) {
            Ok(Self(Some(key)))
        } else {
            Err(Offer::AlreadyInFlight)
        }
    }

    fn transfer(mut self) {
        self.0 = None;
    }
}

impl Drop for DeliverySlot {
    fn drop(&mut self) {
        if let Some(key) = &self.0
            && let Ok(mut pending) = in_flight().lock()
        {
            pending.remove(key);
        }
    }
}

fn fenced() -> &'static Mutex<HashSet<Key>> {
    static FENCED: OnceLock<Mutex<HashSet<Key>>> = OnceLock::new();
    FENCED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// External-session members needing a later unread refill, kept independently of
/// live workers so pre-enqueue read failures survive even before a worker spawns.
/// Value is `paused`.
fn refills() -> &'static Mutex<HashMap<Key, bool>> {
    static REFILLS: OnceLock<Mutex<HashMap<Key, bool>>> = OnceLock::new();
    REFILLS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Groups whose `GroupDoc` reload failed after committing a notification, awaiting
/// maintenance catch-up. Value is `(paused, revision)`.
fn group_catchups() -> &'static Mutex<HashMap<String, (bool, u64)>> {
    static GROUP_CATCHUPS: OnceLock<Mutex<HashMap<String, (bool, u64)>>> = OnceLock::new();
    GROUP_CATCHUPS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(in crate::ops) fn set_group_paused(group_id: &str, paused: bool) {
    gaps::set_group_paused(group_id, paused);
    if let Ok(mut pending) = refills().lock() {
        for ((group, _), flag) in pending.iter_mut() {
            if group == group_id {
                *flag = paused;
            }
        }
    }
    if let Ok(mut pending) = group_catchups().lock()
        && let Some((flag, _)) = pending.get_mut(group_id)
    {
        *flag = paused;
    }
}

/// Whether this Group delivers to its agents now: not while it is paused or
/// stopped, nor while it is a read-only shared Group replica, whose member is
/// leaving, was removed, or whose Group was dissolved (CCCC_SHARED_GROUP_V1
/// §15). A local resume does not lift the read-only state.
pub(crate) fn delivery_closed(group: &GroupDoc) -> bool {
    matches!(group.state, GroupState::Paused | GroupState::Stopped)
        || group
            .extra
            .get("shared_group")
            .and_then(|shared| shared.get("read_only"))
            .and_then(serde_json::Value::as_bool)
            == Some(true)
}

/// Schedule a whole-history catch-up for one member after a pre-enqueue failure
/// (e.g. pending read error, restore failure, or >queue-capacity backlog).
pub(in crate::ops) fn record_member_catchup(group: &GroupDoc, actor: &Actor) {
    if delivery_closed(group)
        || !actor.enabled
        || actor.runtime.is_retired() && actor.profile_id.is_empty()
        || held_for_switch(group, actor)
    {
        return;
    }
    if actor.external_session_id.is_empty() {
        gaps::record(group, actor, None);
    } else {
        set_refill(&group.group_id, &actor.id, true);
    }
}

/// Schedule a group-level catch-up when a notification was appended to the ledger
/// but the group document could not be reloaded to dispatch it immediately.
pub(in crate::ops) fn record_group_catchup(group_id: &str) {
    if let Ok(mut pending) = group_catchups().lock() {
        let revision = pending
            .get(group_id)
            .map_or(0, |(_, rev)| rev.wrapping_add(1));
        pending.insert(group_id.to_owned(), (false, revision));
    }
}

fn active_group_catchup_revision(group_id: &str) -> Option<u64> {
    group_catchups()
        .lock()
        .ok()
        .and_then(|pending| pending.get(group_id).copied())
        .filter(|(paused, _)| !paused)
        .map(|(_, revision)| revision)
}

fn complete_group_catchup(group_id: &str, revision: u64) {
    if let Ok(mut pending) = group_catchups().lock()
        && pending
            .get(group_id)
            .is_some_and(|(_, current)| *current == revision)
    {
        pending.remove(group_id);
    }
}

fn clear_group_catchup(group_id: &str) {
    if let Ok(mut pending) = group_catchups().lock() {
        pending.remove(group_id);
    }
}

fn clear_all_group_catchups() {
    if let Ok(mut pending) = group_catchups().lock() {
        pending.clear();
    }
}

fn collect_group_catchup_groups(groups: &mut HashSet<String>) {
    if let Ok(pending) = group_catchups().lock() {
        groups.extend(
            pending
                .iter()
                .filter(|(_, (paused, _))| !paused)
                .map(|(group_id, _)| group_id.clone()),
        );
    }
}

fn clear_refills(remove: impl Fn(&Key) -> bool) {
    if let Ok(mut pending) = refills().lock() {
        pending.retain(|key, _| !remove(key));
    }
}

fn collect_refill_groups(groups: &mut HashSet<String>) {
    if let Ok(pending) = refills().lock() {
        groups.extend(
            pending
                .iter()
                .filter(|(_, paused)| !**paused)
                .map(|((group_id, _), _)| group_id.clone()),
        );
    }
}

fn pending_refill_actors(group_id: &str) -> Vec<String> {
    refills()
        .lock()
        .map(|pending| {
            pending
                .iter()
                .filter(|((id, _), paused)| id == group_id && !**paused)
                .map(|((_, actor_id), _)| actor_id.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Keeps new delivery work away from one Actor while its runtime owner is
/// replaced. Dropping the guard lifts the fence.
pub struct DeliveryFence(Key);

impl Drop for DeliveryFence {
    fn drop(&mut self) {
        // Lift under the worker map, as it was raised: every refusal the
        // fence caused has been settled by then.
        let _workers = workers().lock();
        if let Ok(mut fenced) = fenced().lock() {
            fenced.remove(&self.0);
        }
    }
}

pub fn fence_actor(group_id: &str, actor_id: &str) -> DeliveryFence {
    let key = (group_id.to_owned(), actor_id.to_owned());
    // Fence under the worker map: a racing enqueue either created its worker
    // before (the shutdown that follows stops it) or sees the fence.
    let _workers = workers().lock();
    if let Ok(mut fenced) = fenced().lock() {
        fenced.insert(key.clone());
    }
    DeliveryFence(key)
}

fn is_fenced(group_id: &str, actor_id: &str) -> bool {
    fenced()
        .lock()
        .is_ok_and(|fenced| fenced.contains(&(group_id.to_owned(), actor_id.to_owned())))
}

/// New work waits while the Actor's runtime is being replaced, or until an
/// unfinished switch has written its handoff.
fn held_for_switch(group: &GroupDoc, actor: &Actor) -> bool {
    is_fenced(&group.group_id, &actor.id)
        || cccc_core::runtime_switches::pending_for(group, actor).is_some()
}

fn set_refill(group_id: &str, actor_id: &str, needed: bool) {
    if let Ok(mut pending) = refills().lock() {
        let key = (group_id.to_owned(), actor_id.to_owned());
        if needed {
            pending.insert(key, false);
        } else {
            pending.remove(&key);
        }
    }
}

#[cfg(test)]
#[path = "actor_delivery_tests.rs"]
mod tests;
