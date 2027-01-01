use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cccc_contracts::Event;
use cccc_contracts::needs_you::{NeedsYouItem, NeedsYouKind, NeedsYouSummary};
use cccc_core::access_tokens::AccessTokenStore;
use cccc_core::{GroupStore, user_requests};
use futures_util::future::join_all;
use serde_json::{Map, Value};
use tokio::time::Instant;

use super::super::crypto::VapidKey;
use super::super::sender::Outcome;
use super::super::store::{NotificationLevel, Owner, Subscription};
use super::Notifier;
use super::follow::Owed;
use super::payload::{
    GroupNames, payload, request_group, request_key, summary, urgent_item_fingerprint,
    urgent_payload,
};
use super::scan::{Scan, call};

const FIRST_RETRY: Duration = Duration::from_secs(60);
const LAST_RETRY: Duration = Duration::from_secs(30 * 60);
/// Requests kept per subscription for another try; past this the oldest go.
const MAX_PENDING: usize = 10;

/// What happened when one binding was sent its notifications.
#[derive(Default)]
struct Report {
    binding: String,
    /// The push service no longer knows it, or its token is gone.
    gone: bool,
    /// Its push service failed; the rest waited for the next try.
    failed: bool,
    /// Its push service answered a try.
    answered: bool,
    /// Requests settled: accepted, refused for good, or no longer visible.
    done: Vec<String>,
    /// Requests to offer again.
    keep: Vec<String>,
}

/// Whether a subscription may be sent a notification about a Group now.
pub(super) enum Permit {
    Send,
    Skip,
    /// The binding's token is gone; the binding goes with it.
    Gone,
    /// Its state could not be read; a request is tried again later.
    Unknown,
}

impl Notifier {
    /// Send each binding what it is owed, the bindings side by side. The
    /// next batch waits for the slowest, at most one request timeout for a
    /// push service that does not answer: it is then left out until the
    /// next try.
    pub(super) async fn send(
        &mut self,
        key: &VapidKey,
        subscriptions: &[Subscription],
        owed: Vec<Owed>,
    ) {
        if owed.is_empty() {
            return;
        }
        let mut names = HashMap::new();
        let mut jobs: HashMap<String, Vec<Arc<Event>>> = HashMap::new();
        for (binding, event) in owed {
            if !names.contains_key(&event.group_id) {
                names.insert(event.group_id.clone(), self.group_names(&event.group_id));
            }
            jobs.entry(binding).or_default().push(event);
        }
        let reports = join_all(subscriptions.iter().filter_map(|subscription| {
            let events = jobs.remove(&subscription.binding)?;
            Some(self.send_to(key, subscription, events, &names))
        }))
        .await;
        self.apply(reports);
    }

    async fn send_to(
        &self,
        key: &VapidKey,
        subscription: &Subscription,
        events: Vec<Arc<Event>>,
        names: &HashMap<String, GroupNames>,
    ) -> Report {
        let mut report = Report {
            binding: subscription.binding.clone(),
            ..Report::default()
        };
        let mut failed = self.broken.contains(&subscription.binding);
        for event in events {
            let request = user_requests::is_request(&event);
            let request_key = request_key(&event);
            if failed {
                if request {
                    report.keep.push(request_key);
                }
                continue;
            }
            // Checked for every send: an earlier one can wait on the network
            // while the browser's level, binding or token changes.
            match self.permit(subscription, &event.group_id, request) {
                Permit::Send => {}
                Permit::Skip => {
                    if request {
                        report.done.push(request_key);
                    }
                    continue;
                }
                Permit::Gone => {
                    report.gone = true;
                    break;
                }
                Permit::Unknown => {
                    if request {
                        report.keep.push(request_key);
                    }
                    continue;
                }
            }
            let (title, body) = match names.get(&event.group_id) {
                Some(names) => summary(&event, names),
                None => summary(&event, &GroupNames::unknown(&event.group_id)),
            };
            let Some(payload) = payload(&event, request, &title, &body, &subscription.origin)
            else {
                // Only a damaged store holds such an origin, and no later try
                // repairs it; binding again in that browser does.
                tracing::warn!(
                    "a Web Push subscription has no valid page origin; enable notifications again in that browser"
                );
                if request {
                    report.done.push(request_key);
                }
                continue;
            };
            match self.sender.send(key, subscription, &payload).await {
                Outcome::Accepted | Outcome::Refused => {
                    report.answered = true;
                    if request {
                        report.done.push(request_key);
                    }
                }
                Outcome::Gone => {
                    report.gone = true;
                    break;
                }
                // The rest wait for the next try rather than for this service.
                Outcome::Retry => {
                    failed = true;
                    report.failed = true;
                    if request {
                        report.keep.push(request_key);
                    }
                }
            }
        }
        report
    }

    fn apply(&mut self, reports: Vec<Report>) {
        let mut gone = HashSet::new();
        let now = Instant::now();
        for report in reports {
            if report.gone {
                gone.insert(report.binding);
                continue;
            }
            if report.failed {
                let failures = self.failures.entry(report.binding.clone()).or_default();
                *failures = failures.saturating_add(1);
                let wait = backoff(*failures);
                self.broken.insert(report.binding.clone());
                self.due.insert(report.binding.clone(), now + wait);
            } else if report.answered {
                self.failures.remove(&report.binding);
            }
            let pending = self.pending.entry(report.binding.clone()).or_default();
            pending.retain(|request| !report.done.contains(request));
            for request in report.keep {
                if !pending.contains(&request) {
                    pending.push(request);
                }
            }
            if pending.len() > MAX_PENDING {
                let dropped = pending.len() - MAX_PENDING;
                pending.drain(..dropped);
                tracing::warn!(
                    dropped,
                    "Web Push requests waiting for another try were dropped"
                );
            }
            if pending.is_empty() {
                self.pending.remove(&report.binding);
            } else if !self.due.contains_key(&report.binding) {
                // Kept because its state could not be read: a later try.
                self.due.insert(report.binding.clone(), now + FIRST_RETRY);
            }
        }
        if !gone.is_empty() {
            if let Err(error) = self.store.forget(&gone) {
                tracing::warn!(%error, "could not remove expired Web Push subscriptions");
            }
            for binding in &gone {
                self.pending.remove(binding);
                self.broken.remove(binding);
                self.failures.remove(binding);
            }
            self.passed.retain(|(binding, _)| !gone.contains(binding));
        }
        self.reschedule();
    }

    /// Forget tries no longer needed, and wake for the earliest left.
    pub(super) fn reschedule(&mut self) {
        let (broken, pending) = (&self.broken, &self.pending);
        self.due
            .retain(|binding, _| broken.contains(binding) || pending.contains_key(binding));
        self.retry = self.due.values().min().copied();
    }

    /// Try again the bindings whose time has come: one whose push service
    /// failed is sent to again, and its waiting requests still open are
    /// offered again.
    pub(super) async fn retry_pending(&mut self) {
        let now = Instant::now();
        let ready = self
            .due
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(binding, _)| binding.clone())
            .collect::<HashSet<_>>();
        for binding in &ready {
            self.due.remove(binding);
            self.broken.remove(binding);
        }
        let Some((key, subscriptions)) = self.bindings() else {
            // Bindings that could not be read are tried again later.
            if self.active {
                self.delay(&ready, now + FIRST_RETRY);
            }
            return;
        };
        let wanted = self
            .pending
            .iter()
            .filter(|(binding, _)| ready.contains(*binding))
            .flat_map(|(_, requests)| requests.iter().cloned())
            .collect::<HashSet<_>>();
        if wanted.is_empty() {
            self.reschedule();
            return;
        }
        let groups = wanted
            .iter()
            .filter_map(|request| request_group(request))
            .collect::<HashSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let Some(mut scan) = Scan::start(&self.client, Some(&groups)).await else {
            self.delay(&ready, now + FIRST_RETRY);
            return;
        };
        let mut open = HashMap::new();
        while let Some(page) = scan.next(&self.client).await {
            for event in page {
                let request = request_key(&event);
                if wanted.contains(&request) {
                    open.insert(request, Arc::new(event));
                }
            }
        }
        // One no longer open in a Group read to the end is settled. Only
        // the requests looked for were checked: other bindings keep theirs.
        for (_, requests) in self
            .pending
            .iter_mut()
            .filter(|(binding, _)| ready.contains(*binding))
        {
            requests.retain(|request| {
                open.contains_key(request)
                    || !request_group(request).is_some_and(|group| scan.complete.contains(group))
            });
        }
        self.pending.retain(|_, requests| !requests.is_empty());
        let owed = self
            .pending
            .iter()
            .filter(|(binding, _)| ready.contains(*binding))
            .flat_map(|(binding, requests)| {
                requests
                    .iter()
                    .filter_map(|request| open.get(request))
                    .map(|event| (binding.clone(), Arc::clone(event)))
            })
            .collect::<Vec<_>>();
        self.send(&key, &subscriptions, owed).await;
        // A request still waiting whose Group could not be read is tried
        // again later.
        for binding in &ready {
            if self.pending.contains_key(binding) && !self.due.contains_key(binding) {
                self.due
                    .insert(binding.clone(), Instant::now() + FIRST_RETRY);
            }
        }
        self.reschedule();
    }

    /// Put off the tries of `bindings` that still have requests waiting.
    fn delay(&mut self, bindings: &HashSet<String>, until: Instant) {
        for binding in bindings {
            if self.pending.contains_key(binding) {
                self.due.entry(binding.clone()).or_insert(until);
            }
        }
        self.reschedule();
    }

    pub(super) fn permit(
        &self,
        subscription: &Subscription,
        group_id: &str,
        request: bool,
    ) -> Permit {
        let current = match self.store.current(&subscription.binding) {
            Ok(Some(current)) => current,
            Ok(None) => return Permit::Skip,
            Err(_) => return Permit::Unknown,
        };
        let level_permit = if request || current.level == NotificationLevel::All {
            Permit::Send
        } else {
            Permit::Skip
        };
        let Owner::Token {
            user_id,
            token_id,
            created_at,
        } = &current.owner
        else {
            return level_permit;
        };
        let tokens = match AccessTokenStore::new(self.home.clone()).and_then(|store| store.list()) {
            Ok(tokens) => tokens,
            Err(_) => return Permit::Unknown,
        };
        let Some(token) = tokens.iter().find(|token| {
            token.token_id() == *token_id
                && token.created_at == *created_at
                && token.user_id == *user_id
        }) else {
            return Permit::Gone;
        };
        if token.is_admin || token.allowed_groups.iter().any(|group| group == group_id) {
            level_permit
        } else {
            Permit::Skip
        }
    }

    /// Pulls live `waiting_approval` and `member_error` items from daemon's
    /// unified `needs_you_summary` and notifies eligible Web Push subscribers
    /// for newly arrived items.
    pub(super) async fn sync_urgent_needs(&mut self) {
        let Some(raw) = call(&self.client, "needs_you_summary", Map::new()).await else {
            return;
        };
        let Ok(summary) = serde_json::from_value::<NeedsYouSummary>(Value::Object(raw)) else {
            return;
        };
        let mut current = HashSet::new();
        let mut newly_arrived = Vec::new();
        for item in summary.items {
            if !matches!(
                item.kind,
                NeedsYouKind::WaitingApproval | NeedsYouKind::MemberError
            ) {
                continue;
            }
            let fp = urgent_item_fingerprint(&item);
            if self.urgent_seeded && !self.urgent_seen.contains(&fp) {
                newly_arrived.push((fp.clone(), item));
            }
            current.insert(fp);
        }
        self.urgent_seen = current;
        if !self.urgent_seeded {
            self.urgent_seeded = true;
            return;
        }
        if newly_arrived.is_empty() {
            return;
        }
        let Some((key, subscriptions)) = self.bindings() else {
            return;
        };
        let mut names = HashMap::new();
        for (_, item) in &newly_arrived {
            if !names.contains_key(&item.group_id) {
                names.insert(item.group_id.clone(), self.group_names(&item.group_id));
            }
        }
        let reports =
            join_all(subscriptions.iter().map(|subscription| {
                self.send_urgent_to(&key, subscription, &newly_arrived, &names)
            }))
            .await;
        self.apply(reports);
    }

    async fn send_urgent_to(
        &self,
        key: &VapidKey,
        subscription: &Subscription,
        items: &[(String, NeedsYouItem)],
        names: &HashMap<String, GroupNames>,
    ) -> Report {
        let mut report = Report {
            binding: subscription.binding.clone(),
            ..Report::default()
        };
        if self.broken.contains(&subscription.binding) {
            return report;
        }
        for (fp, item) in items {
            match self.permit(subscription, &item.group_id, true) {
                Permit::Send => {}
                Permit::Skip | Permit::Unknown => continue,
                Permit::Gone => {
                    report.gone = true;
                    break;
                }
            }
            let group_names = names.get(&item.group_id);
            let Some(payload) = urgent_payload(item, fp, group_names, &subscription.origin) else {
                continue;
            };
            match self.sender.send(key, subscription, &payload).await {
                Outcome::Accepted | Outcome::Refused => {
                    report.answered = true;
                }
                Outcome::Gone => {
                    report.gone = true;
                    break;
                }
                Outcome::Retry => {
                    report.failed = true;
                    break;
                }
            }
        }
        report
    }

    fn group_names(&self, group_id: &str) -> GroupNames {
        let group = GroupStore::new(self.home.clone()).and_then(|store| store.load(group_id));
        match group {
            Ok(group) => GroupNames {
                title: if group.title.trim().is_empty() {
                    group_id.to_owned()
                } else {
                    group.title
                },
                actors: group
                    .actors
                    .into_iter()
                    .filter(|actor| !actor.title.trim().is_empty())
                    .map(|actor| (actor.id, actor.title))
                    .collect(),
            },
            Err(_) => GroupNames::unknown(group_id),
        }
    }
}

/// How long a push service that failed `failures` tries in a row waits.
fn backoff(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(16);
    FIRST_RETRY.saturating_mul(1 << doublings).min(LAST_RETRY)
}
