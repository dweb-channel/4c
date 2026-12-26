//! Non-blocking background wake dispatcher for native iOS APNs notifications.
//!
//! Operational properties:
//! - Zero overhead when no local APNs config or no APNs device is registered
//!   (short-circuits before scanning groups or ledgers).
//! - Seeds a baseline on its first observed snapshot so existing backlog items
//!   never flood the user's phone on daemon startup.
//! - Triggers ONLY on newly arrived urgent items (`waiting_approval`,
//!   `waiting_reply`, `member_error`) and explicitly ignores `done_unread`.
//! - Debounces bursts per `(group_id, kind)` within a short window (15s).
//! - Coexists cleanly with Web Push / PWA without touching them.

use cccc_contracts::needs_you::{NeedsYouItem, NeedsYouKind, NeedsYouSummary};
use cccc_core::HomeLayout;
use cccc_core::apns_sender::Http2ApnsSender;
use cccc_core::push_devices::{ApnsConfig, PushDeviceStore};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const DEBOUNCE_WINDOW: Duration = Duration::from_secs(15);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(250);
pub(crate) const FALLBACK_SCAN_INTERVAL: Duration = Duration::from_secs(30);
/// If the user moved the mouse or typed on this Mac within this window, treat
/// the user as actively at the Mac and defer mobile APNs pushes briefly.
const MAC_ACTIVE_IDLE_THRESHOLD_SECS: f64 = 60.0;
/// Delay applied to newly arrived iOS APNs pushes while the user is actively
/// working at the Mac. If resolved on Mac before this expires, iOS stays silent.
const MAC_ACTIVE_DEFER_WINDOW: Duration = Duration::from_secs(60);

/// Parses macOS `ioreg -c IOHIDSystem -d 4` output and returns HID idle time in seconds.
fn parse_hid_idle_seconds(output: &str) -> Option<f64> {
    for line in output.lines() {
        let Some((_, rest)) = line.split_once("\"HIDIdleTime\"") else {
            continue;
        };
        let value = rest.trim().trim_start_matches('=').trim();
        let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(nanos) = digits.parse::<u64>() {
            return Some(nanos as f64 / 1_000_000_000.0);
        }
    }
    None
}

/// Returns `true` when the local macOS session had recent keyboard/pointer input,
/// requiring zero unsafe code and zero Accessibility / Screen Recording permissions.
fn local_mac_user_active() -> bool {
    #[cfg(target_os = "macos")]
    {
        let Ok(output) = cccc_runtime::background_command("/usr/sbin/ioreg")
            .args(["-c", "IOHIDSystem", "-d", "4"])
            .output()
        else {
            return false;
        };
        if !output.status.success() {
            return false;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        parse_hid_idle_seconds(&text)
            .is_some_and(|idle| (0.0..MAC_ACTIVE_IDLE_THRESHOLD_SECS).contains(&idle))
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn wake_signal() -> &'static Arc<Notify> {
    static SIGNAL: OnceLock<Arc<Notify>> = OnceLock::new();
    SIGNAL.get_or_init(|| Arc::new(Notify::new()))
}

/// Immediately wakes the daemon's APNs dispatcher when an urgent Needs You
/// item (`request_reply`, `waiting_approval`, or `member_error`) changes.
pub(crate) fn notify_urgent_change() {
    wake_signal().notify_one();
}

pub(crate) async fn wait_for_change() {
    wake_signal().notified().await;
}

/// Stateful deduplicator/debouncer for urgent Needs You wake events, with
/// automatic deferral while the user is actively working at the Mac.
#[derive(Debug)]
pub(crate) struct ApnsWakeTracker {
    initialized: bool,
    seen_keys: HashSet<String>,
    /// Urgent items held back briefly while the user is actively using the Mac:
    /// `fingerprint -> (group_id, kind, release_at)`. Cleared automatically if
    /// resolved on Mac before `release_at`.
    deferred: HashMap<String, (String, NeedsYouKind, Instant)>,
    last_dispatched: HashMap<(String, NeedsYouKind), Instant>,
    debounce_window: Duration,
    mac_active_defer: Duration,
}

impl ApnsWakeTracker {
    pub(crate) fn new(debounce_window: Duration) -> Self {
        Self::with_mac_defer(debounce_window, MAC_ACTIVE_DEFER_WINDOW)
    }

    pub(crate) fn with_mac_defer(debounce_window: Duration, mac_active_defer: Duration) -> Self {
        Self {
            initialized: false,
            seen_keys: HashSet::new(),
            deferred: HashMap::new(),
            last_dispatched: HashMap::new(),
            debounce_window,
            mac_active_defer,
        }
    }

    /// Observes a fresh `NeedsYouSummary` snapshot assuming the host user is
    /// not active (immediate dispatch).
    #[cfg(test)]
    pub(crate) fn observe(
        &mut self,
        summary: &NeedsYouSummary,
        now: Instant,
    ) -> Vec<(String, NeedsYouKind)> {
        self.observe_with_host_activity(summary, now, false).0
    }

    /// Observes a fresh `NeedsYouSummary` snapshot and returns:
    /// - deduplicated `(group_id, kind)` pairs ready to dispatch via APNs now;
    /// - optional earliest deadline when a deferred item should be re-checked.
    pub(crate) fn observe_with_host_activity(
        &mut self,
        summary: &NeedsYouSummary,
        now: Instant,
        mac_user_active: bool,
    ) -> (Vec<(String, NeedsYouKind)>, Option<Instant>) {
        let mut current_keys = HashSet::new();
        let mut ready_urgent = Vec::new();

        for item in &summary.items {
            if !is_urgent_wake_kind(item.kind) {
                continue;
            }
            let key = item_fingerprint(item);
            if self.initialized && !self.seen_keys.contains(&key) {
                if mac_user_active && !self.mac_active_defer.is_zero() {
                    self.deferred.insert(
                        key.clone(),
                        (
                            item.group_id.clone(),
                            item.kind,
                            now + self.mac_active_defer,
                        ),
                    );
                } else {
                    ready_urgent.push((item.group_id.clone(), item.kind));
                }
            }
            current_keys.insert(key);
        }

        self.seen_keys = current_keys;
        if !self.initialized {
            self.initialized = true;
            return (Vec::new(), None);
        }

        // Drop deferred items that were already resolved on Mac before their deadline.
        self.deferred.retain(|key, _| self.seen_keys.contains(key));

        // Release deferred items once their delay elapses or the user leaves the Mac.
        let due_keys: Vec<String> = self
            .deferred
            .iter()
            .filter(|(_, (_, _, release_at))| !mac_user_active || now >= *release_at)
            .map(|(key, _)| key.clone())
            .collect();
        for key in due_keys {
            if let Some((group_id, kind, _)) = self.deferred.remove(&key) {
                ready_urgent.push((group_id, kind));
            }
        }
        let next_deadline = self
            .deferred
            .values()
            .map(|(_, _, release_at)| *release_at)
            .min();

        // 定期淘汰过期防抖记录，避免长期运行下已删除群组堆积。
        let stale_cutoff = self.debounce_window.saturating_mul(4);
        self.last_dispatched
            .retain(|_, ts| now.saturating_duration_since(*ts) < stale_cutoff);

        let mut to_dispatch = Vec::new();
        let mut emitted_in_tick = HashSet::new();
        for (group_id, kind) in ready_urgent {
            let bucket = (group_id.clone(), kind);
            if !emitted_in_tick.insert(bucket.clone()) {
                continue;
            }
            if let Some(prev) = self.last_dispatched.get(&bucket)
                && now.saturating_duration_since(*prev) < self.debounce_window
            {
                continue;
            }
            self.last_dispatched.insert(bucket, now);
            to_dispatch.push((group_id, kind));
        }
        (to_dispatch, next_deadline)
    }
}

fn is_urgent_wake_kind(kind: NeedsYouKind) -> bool {
    matches!(
        kind,
        NeedsYouKind::WaitingApproval | NeedsYouKind::WaitingReply | NeedsYouKind::MemberError
    )
}

fn item_fingerprint(item: &NeedsYouItem) -> String {
    match item.kind {
        NeedsYouKind::WaitingReply => {
            let source = item.action_payload["source_event_id"]
                .as_str()
                .unwrap_or(&item.since);
            format!("waiting_reply:{}:{source}", item.group_id)
        }
        NeedsYouKind::WaitingApproval => {
            let req = item.action_payload["request_id"]
                .as_str()
                .unwrap_or(&item.since);
            format!("waiting_approval:{}:{}:{req}", item.group_id, item.actor_id)
        }
        NeedsYouKind::MemberError => {
            format!(
                "member_error:{}:{}:{}",
                item.group_id, item.actor_id, item.since
            )
        }
        NeedsYouKind::DoneUnread => {
            format!("done_unread:{}:{}", item.group_id, item.since)
        }
    }
}

pub(crate) struct ApnsWakeScheduler {
    task: Option<JoinHandle<()>>,
    defer_timer: Arc<Mutex<Option<JoinHandle<()>>>>,
    tracker: Arc<Mutex<ApnsWakeTracker>>,
    sender: Arc<Mutex<Option<Arc<Http2ApnsSender>>>>,
    cancelled: Arc<AtomicBool>,
    pending_rescan: Arc<AtomicBool>,
}

impl ApnsWakeScheduler {
    pub(crate) fn new() -> Self {
        Self {
            task: None,
            defer_timer: Arc::new(Mutex::new(None)),
            tracker: Arc::new(Mutex::new(ApnsWakeTracker::new(DEBOUNCE_WINDOW))),
            sender: Arc::new(Mutex::new(None)),
            cancelled: Arc::new(AtomicBool::new(false)),
            pending_rescan: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn trigger(&mut self, home: HomeLayout) {
        if self.task.as_ref().is_some_and(|task| !task.is_finished()) {
            // 当前批次仍在扫描或等待 APNs 网络响应时，记录补扫标记，避免丢唤醒。
            self.pending_rescan.store(true, Ordering::Release);
            return;
        }
        self.task.take();
        self.pending_rescan.store(false, Ordering::Release);
        let tracker = Arc::clone(&self.tracker);
        let sender_slot = Arc::clone(&self.sender);
        let cancelled = Arc::clone(&self.cancelled);
        let pending_rescan = Arc::clone(&self.pending_rescan);
        let defer_timer = Arc::clone(&self.defer_timer);

        self.task = Some(tokio::spawn(async move {
            loop {
                pending_rescan.store(false, Ordering::Release);
                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                // Fast zero-overhead check: skip scanning if APNs is unconfigured or has no targets.
                let check_home = home.clone();
                let ready =
                    tokio::task::spawn_blocking(move || has_apns_config_and_targets(&check_home))
                        .await
                        .unwrap_or(false);
                if ready && !cancelled.load(Ordering::Acquire) {
                    let scan_home = home.clone();
                    let snapshot = tokio::task::spawn_blocking(move || {
                        let summary = crate::ops::needs_you::snapshot_summary(&scan_home)?;
                        let mac_active = local_mac_user_active();
                        Some((summary, mac_active))
                    })
                    .await
                    .ok()
                    .flatten();

                    if let Some((summary, mac_active)) = snapshot
                        && !cancelled.load(Ordering::Acquire)
                    {
                        let (triggers, next_deadline) = match tracker.lock() {
                            Ok(mut guard) => guard.observe_with_host_activity(
                                &summary,
                                Instant::now(),
                                mac_active,
                            ),
                            Err(_) => (Vec::new(), None),
                        };
                        arm_defer_timer(&defer_timer, next_deadline, &cancelled);
                        if !triggers.is_empty()
                            && !cancelled.load(Ordering::Acquire)
                            && let Some(sender) = get_or_init_sender(&sender_slot)
                        {
                            let dispatch_home = home.clone();
                            let host_id = summary.host_id.clone();
                            let dispatch_cancelled = Arc::clone(&cancelled);
                            let _ = tokio::task::spawn_blocking(move || {
                                for (group_id, kind) in triggers {
                                    if dispatch_cancelled.load(Ordering::Acquire) {
                                        break;
                                    }
                                    let _ = sender.dispatch_wake_for_group(
                                        &dispatch_home,
                                        &group_id,
                                        &host_id,
                                        kind,
                                    );
                                }
                            })
                            .await;
                        }
                    }
                }
                if cancelled.load(Ordering::Acquire)
                    || !pending_rescan.swap(false, Ordering::AcqRel)
                {
                    break;
                }
            }
        }));
    }

    pub(crate) async fn finish(mut self) {
        self.cancelled.store(true, Ordering::Release);
        if let Ok(mut guard) = self.defer_timer.lock()
            && let Some(timer) = guard.take()
        {
            timer.abort();
        }
        if let Some(mut task) = self.task.take()
            && tokio::time::timeout(SHUTDOWN_TIMEOUT, &mut task)
                .await
                .is_err()
        {
            task.abort();
            let _ = task.await;
        }
    }
}

/// Schedules a single one-shot wakeup at the earliest deferred APNs deadline so
/// delayed items fire right on time without increasing polling frequency.
fn arm_defer_timer(
    slot: &Mutex<Option<JoinHandle<()>>>,
    deadline: Option<Instant>,
    cancelled: &Arc<AtomicBool>,
) {
    let Ok(mut guard) = slot.lock() else {
        return;
    };
    if let Some(prev) = guard.take() {
        prev.abort();
    }
    let Some(deadline) = deadline else {
        return;
    };
    let cancelled = Arc::clone(cancelled);
    *guard = Some(tokio::spawn(async move {
        tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
        if !cancelled.load(Ordering::Acquire) {
            notify_urgent_change();
        }
    }));
}

fn has_apns_config_and_targets(home: &HomeLayout) -> bool {
    let Ok(Some(_)) = ApnsConfig::load(home) else {
        return false;
    };
    PushDeviceStore::new(home.clone())
        .and_then(|store| store.apns_targets())
        .is_ok_and(|targets| !targets.is_empty())
}

fn get_or_init_sender(slot: &Mutex<Option<Arc<Http2ApnsSender>>>) -> Option<Arc<Http2ApnsSender>> {
    let mut guard = slot.lock().ok()?;
    if let Some(existing) = guard.as_ref() {
        return Some(Arc::clone(existing));
    }
    let created = Arc::new(Http2ApnsSender::new().ok()?);
    *guard = Some(Arc::clone(&created));
    Some(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn make_summary(items: Vec<NeedsYouItem>) -> NeedsYouSummary {
        NeedsYouSummary {
            host_id: "host-1".into(),
            generated_at: "2026-12-25T18:00:00Z".into(),
            total_count: items.len(),
            items,
            groups: Vec::new(),
            waiting_tasks: Vec::new(),
            chet_approvals: Vec::new(),
        }
    }

    fn item(group_id: &str, kind: NeedsYouKind, id: &str) -> NeedsYouItem {
        let payload = match kind {
            NeedsYouKind::WaitingReply => json!({"source_event_id": id}),
            NeedsYouKind::WaitingApproval => json!({"request_id": id}),
            _ => json!({}),
        };
        NeedsYouItem {
            host_id: "host-1".into(),
            group_id: group_id.into(),
            actor_id: "codex-1".into(),
            kind,
            since: format!("2026-12-25T18:00:{id}Z"),
            summary: "summary".into(),
            action_payload: payload,
            resolution_event_id: None,
        }
    }

    #[test]
    fn wake_tracker_skips_initial_backlog_ignores_done_unread_and_debounces_urgent_bursts() {
        let mut tracker = ApnsWakeTracker::new(Duration::from_secs(15));
        let t0 = Instant::now();

        // 1. Initial baseline contains existing backlog -> must NOT trigger.
        let initial = make_summary(vec![
            item("g_1", NeedsYouKind::WaitingReply, "ev-old"),
            item("g_1", NeedsYouKind::MemberError, "01"),
        ]);
        assert!(tracker.observe(&initial, t0).is_empty());

        // 2. Ordinary done_unread arrives -> must NOT trigger APNs wake.
        let with_done = make_summary(vec![
            item("g_1", NeedsYouKind::WaitingReply, "ev-old"),
            item("g_1", NeedsYouKind::DoneUnread, "02"),
        ]);
        assert!(
            tracker
                .observe(&with_done, t0 + Duration::from_secs(2))
                .is_empty()
        );

        // 3. New urgent approval arrives -> triggers once.
        let with_approval = make_summary(vec![
            item("g_1", NeedsYouKind::WaitingApproval, "req-1"),
            item("g_1", NeedsYouKind::DoneUnread, "02"),
        ]);
        assert_eq!(
            tracker.observe(&with_approval, t0 + Duration::from_secs(5)),
            vec![("g_1".to_owned(), NeedsYouKind::WaitingApproval)]
        );

        // 4. Another approval in the same group within 15s debounce window -> merged/suppressed.
        let burst = make_summary(vec![
            item("g_1", NeedsYouKind::WaitingApproval, "req-1"),
            item("g_1", NeedsYouKind::WaitingApproval, "req-2"),
        ]);
        assert!(
            tracker
                .observe(&burst, t0 + Duration::from_secs(10))
                .is_empty()
        );

        // 5. After debounce window expires, a new approval triggers again.
        let after_window = make_summary(vec![item("g_1", NeedsYouKind::WaitingApproval, "req-3")]);
        assert_eq!(
            tracker.observe(&after_window, t0 + Duration::from_secs(25)),
            vec![("g_1".to_owned(), NeedsYouKind::WaitingApproval)]
        );
    }

    #[tokio::test]
    async fn scheduler_records_pending_rescan_when_triggered_while_busy() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let mut scheduler = ApnsWakeScheduler::new();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        // 模拟正在执行中的唤醒批次：期间再次 trigger 必须置位 pending_rescan 而非静默丢弃。
        scheduler.task = Some(tokio::spawn(async move {
            let _ = rx.await;
        }));
        scheduler.trigger(home);
        assert!(scheduler.pending_rescan.load(Ordering::Acquire));
        let _ = tx.send(());
        scheduler.finish().await;
    }

    #[test]
    fn defers_ios_apns_while_mac_user_active_cancels_if_resolved_and_releases_on_expiry() {
        let mut tracker =
            ApnsWakeTracker::with_mac_defer(Duration::from_secs(15), Duration::from_secs(60));
        let t0 = Instant::now();

        // Seed empty baseline.
        assert!(
            tracker
                .observe_with_host_activity(&make_summary(vec![]), t0, true)
                .0
                .is_empty()
        );

        // 1. New approval arrives while user is active at Mac -> deferred, NOT sent immediately.
        let req1 = make_summary(vec![item("g_1", NeedsYouKind::WaitingApproval, "req-1")]);
        let (sent, deadline) =
            tracker.observe_with_host_activity(&req1, t0 + Duration::from_secs(5), true);
        assert!(sent.is_empty());
        assert_eq!(deadline, Some(t0 + Duration::from_secs(65)));

        // 2. User handles it on Mac before 60s -> cleared from deferred, never pushes iOS.
        let (sent, deadline) = tracker.observe_with_host_activity(
            &make_summary(vec![]),
            t0 + Duration::from_secs(20),
            true,
        );
        assert!(sent.is_empty());
        assert_eq!(deadline, None);
        let (sent, _) = tracker.observe_with_host_activity(
            &make_summary(vec![]),
            t0 + Duration::from_secs(90),
            true,
        );
        assert!(sent.is_empty());

        // 3. Another approval arrives while user is active at Mac and stays unhandled past 60s -> releases.
        let req2 = make_summary(vec![item("g_1", NeedsYouKind::WaitingReply, "ev-2")]);
        let (sent, deadline) =
            tracker.observe_with_host_activity(&req2, t0 + Duration::from_secs(100), true);
        assert!(sent.is_empty());
        assert_eq!(deadline, Some(t0 + Duration::from_secs(160)));

        let (sent, deadline) =
            tracker.observe_with_host_activity(&req2, t0 + Duration::from_secs(161), true);
        assert_eq!(sent, vec![("g_1".to_owned(), NeedsYouKind::WaitingReply)]);
        assert_eq!(deadline, None);

        // 4. Deferred item releases immediately if user leaves the Mac before 60s.
        let req3 = make_summary(vec![item("g_2", NeedsYouKind::WaitingApproval, "req-3")]);
        let (sent, _) =
            tracker.observe_with_host_activity(&req3, t0 + Duration::from_secs(200), true);
        assert!(sent.is_empty());
        let (sent, deadline) =
            tracker.observe_with_host_activity(&req3, t0 + Duration::from_secs(210), false);
        assert_eq!(
            sent,
            vec![("g_2".to_owned(), NeedsYouKind::WaitingApproval)]
        );
        assert_eq!(deadline, None);
    }

    #[test]
    fn parses_macos_hid_idle_time_nanoseconds() {
        let sample = "    | |     \"HIDIdleTime\" = 12500000000\n";
        assert_eq!(parse_hid_idle_seconds(sample), Some(12.5));
        assert_eq!(parse_hid_idle_seconds("no idle line"), None);
    }
}
