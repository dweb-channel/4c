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
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

const DEBOUNCE_WINDOW: Duration = Duration::from_secs(15);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(250);

/// Stateful deduplicator/debouncer for urgent Needs You wake events.
#[derive(Debug)]
pub(crate) struct ApnsWakeTracker {
    initialized: bool,
    seen_keys: HashSet<String>,
    last_dispatched: HashMap<(String, NeedsYouKind), Instant>,
    debounce_window: Duration,
}

impl ApnsWakeTracker {
    pub(crate) fn new(debounce_window: Duration) -> Self {
        Self {
            initialized: false,
            seen_keys: HashSet::new(),
            last_dispatched: HashMap::new(),
            debounce_window,
        }
    }

    /// Observes a fresh `NeedsYouSummary` snapshot and returns the deduplicated
    /// list of `(group_id, kind)` pairs that should trigger a wake-only APNs
    /// notification now.
    pub(crate) fn observe(
        &mut self,
        summary: &NeedsYouSummary,
        now: Instant,
    ) -> Vec<(String, NeedsYouKind)> {
        let mut current_keys = HashSet::new();
        let mut newly_urgent = Vec::new();

        for item in &summary.items {
            if !is_urgent_wake_kind(item.kind) {
                continue;
            }
            let key = item_fingerprint(item);
            if self.initialized && !self.seen_keys.contains(&key) {
                newly_urgent.push((item.group_id.clone(), item.kind));
            }
            current_keys.insert(key);
        }

        self.seen_keys = current_keys;
        if !self.initialized {
            self.initialized = true;
            return Vec::new();
        }

        // 定期淘汰过期防抖记录，避免长期运行下已删除群组堆积。
        let stale_cutoff = self.debounce_window.saturating_mul(4);
        self.last_dispatched
            .retain(|_, ts| now.saturating_duration_since(*ts) < stale_cutoff);

        let mut to_dispatch = Vec::new();
        let mut emitted_in_tick = HashSet::new();
        for (group_id, kind) in newly_urgent {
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
        to_dispatch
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
    tracker: Arc<Mutex<ApnsWakeTracker>>,
    sender: Arc<Mutex<Option<Arc<Http2ApnsSender>>>>,
    cancelled: Arc<AtomicBool>,
    pending_rescan: Arc<AtomicBool>,
}

impl ApnsWakeScheduler {
    pub(crate) fn new() -> Self {
        Self {
            task: None,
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
                    let summary = tokio::task::spawn_blocking(move || {
                        crate::ops::needs_you::snapshot_summary(&scan_home)
                    })
                    .await
                    .ok()
                    .flatten();

                    if let Some(summary) = summary
                        && !cancelled.load(Ordering::Acquire)
                    {
                        let triggers = match tracker.lock() {
                            Ok(mut guard) => guard.observe(&summary, Instant::now()),
                            Err(_) => Vec::new(),
                        };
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
}
