use std::collections::{HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cccc_contracts::Event;
use cccc_core::ledger::{self, LedgerFollower};
use cccc_core::{GroupStore, user_requests};
use serde_json::Value;

use super::super::store::Subscription;
use super::Notifier;

/// The newest event ids read from one ledger, and the ids kept per Group
/// after: a ledger read again from an earlier point is cut after the last one
/// already seen.
pub(super) const SEEN: usize = 128;
/// A Group that appears without an import among its newest events is read
/// from its start only when its whole history is this short; a longer one
/// was not just created.
pub(super) const NEW_GROUP_EVENTS: usize = 64;
/// Events read at a time when a binding starts further back than the newest.
const CATCH_UP_PAGE: usize = 512;

/// One Group, followed at its own position in its ledger.
pub(super) struct Followed {
    pub(super) path: PathBuf,
    pub(super) follower: LedgerFollower,
    pub(super) seen: Seen,
}

/// The newest event ids read from one ledger.
#[derive(Default)]
pub(super) struct Seen {
    order: VecDeque<String>,
    ids: HashSet<String>,
}

impl Seen {
    pub(super) fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    pub(super) fn newest(&self) -> Option<&String> {
        self.order.back()
    }

    pub(super) fn record(&mut self, id: &str) {
        if !self.ids.insert(id.to_owned()) {
            return;
        }
        self.order.push_back(id.to_owned());
        if self.order.len() > SEEN
            && let Some(oldest) = self.order.pop_front()
        {
            self.ids.remove(&oldest);
        }
    }

    /// The events after the last one already read: a ledger read again from
    /// an earlier point repeats what came before it.
    pub(super) fn after_known(&self, mut events: Vec<Event>) -> Vec<Event> {
        if let Some(last) = events.iter().rposition(|event| self.contains(&event.id)) {
            events.drain(..=last);
        }
        events
    }
}

/// Where announcements begin when a Group starts being followed.
#[derive(Clone, Debug)]
pub(super) enum Resume {
    /// At its end: a Group that existed when the notifier woke.
    End,
    /// An initial end was read but the rest of startup failed. Existing
    /// bindings continue after this point; newer bindings keep their since.
    EndAfter(String),
    /// After the last event handled before its ledger could not be read.
    After(String),
    /// A Group that appeared while following.
    Start,
    /// A Group seen with nothing written: all of it is newer.
    Beginning,
}

/// One event a binding is owed.
pub(super) type Owed = (String, Arc<Event>);

impl Notifier {
    pub(super) async fn begin(&mut self, group_id: &str, resume: Resume) {
        let Some((key, subscriptions)) = self.bindings() else {
            return;
        };
        let mut owed = Vec::new();
        self.start(group_id, resume, &subscriptions, &mut owed);
        self.send(&key, &subscriptions, owed).await;
    }

    /// Begin following a Group, and collect what each binding is owed from
    /// before that point: the events after where it starts. Only the given
    /// bindings are owed anything from before it; one saved after they were
    /// read misses what was written between its starting point and there.
    pub(super) fn start(
        &mut self,
        group_id: &str,
        resume: Resume,
        subscriptions: &[Subscription],
        owed: &mut Vec<Owed>,
    ) {
        let mut initial_end = None;
        match self.read_start(group_id, &resume, subscriptions, &mut initial_end) {
            Ok(Some((followed, found))) => {
                self.groups.insert(group_id.to_owned(), followed);
                self.waiting.remove(group_id);
                for subscription in subscriptions {
                    self.passed
                        .insert((subscription.binding.clone(), group_id.to_owned()));
                }
                owed.extend(found);
            }
            // Nothing written yet: everything it gets is new.
            Ok(None) => {
                self.waiting.insert(group_id.to_owned(), Resume::Beginning);
            }
            Err(error) => {
                let resume = match (resume, initial_end) {
                    (Resume::End, Some(end)) => Resume::EndAfter(end),
                    (resume, _) => resume,
                };
                if self.waiting.insert(group_id.to_owned(), resume).is_none() {
                    tracing::warn!(group_id, %error, "could not follow a Group's ledger yet");
                }
            }
        }
    }

    fn read_start(
        &self,
        group_id: &str,
        resume: &Resume,
        subscriptions: &[Subscription],
        initial_end: &mut Option<String>,
    ) -> io::Result<Option<(Followed, Vec<Owed>)>> {
        let path = GroupStore::new(self.home.clone())?.ledger_path(group_id)?;
        let (follower, end) = LedgerFollower::at_end(&path)?;
        let Some(end) = end else {
            return Ok(None);
        };
        if matches!(resume, Resume::End) {
            *initial_end = Some(end.clone());
        }
        let mut window = ledger::tail(&path, SEEN)?;
        // What was added after the follower took its place comes from it.
        let Some(last) = window.iter().rposition(|event| event.id == end) else {
            return Err(io::Error::other("the ledger changed while it was read"));
        };
        window.truncate(last + 1);
        let window = window
            .into_iter()
            .map(|mut event| {
                event.group_id = group_id.to_owned();
                Arc::new(event)
            })
            .collect::<Vec<_>>();
        let len = window.len();
        let at = |id: &str| window.iter().position(|event| event.id == id);
        let closed = closed_in(window.iter().map(Arc::as_ref));
        let from = |from: usize| -> Vec<Arc<Event>> {
            window[from.min(len)..]
                .iter()
                .filter(|event| notable(event, &closed))
                .cloned()
                .collect()
        };
        // Where the notifier handled this ledger up to, after losing it.
        let handled = match resume {
            Resume::After(last) => at(last).map(|at| at + 1),
            _ => Some(0),
        };
        // What every binding that knew this Group is owed.
        let owed_here = match resume {
            Resume::End => Vec::new(),
            Resume::EndAfter(last) => match at(last) {
                Some(at) => from(at + 1),
                None => self.read_forward(&path, group_id, last, &end)?,
            },
            Resume::After(last) => match handled {
                Some(handled) => from(handled),
                None => self.read_forward(&path, group_id, last, &end)?,
            },
            // Seen for the first time: after an import among the newest
            // events, or all of a history this short. Anything else was
            // written before it was seen.
            Resume::Start => match window.iter().rposition(|event| is_import(event)) {
                Some(at) => from(at + 1),
                None if len <= NEW_GROUP_EVENTS => from(0),
                None => Vec::new(),
            },
            Resume::Beginning => self.read_beginning(&path, group_id, &end)?,
        };
        let mut owed = Vec::new();
        for subscription in subscriptions {
            let binding = &subscription.binding;
            let known = self.stored_before(binding)
                || self
                    .passed
                    .contains(&(binding.clone(), group_id.to_owned()));
            let events = match subscription.since.get(group_id).map(String::as_str) {
                _ if known => owed_here.clone(),
                // Not visible to it when it was bound.
                None => owed_here.clone(),
                // Nothing was written when it was bound: all of it is newer.
                Some("") => match resume {
                    Resume::Beginning => owed_here.clone(),
                    _ => self.read_beginning(&path, group_id, &end)?,
                },
                Some(since) => match at(since) {
                    Some(at) => from((at + 1).max(handled.unwrap_or(0))),
                    None => self.read_forward(&path, group_id, since, &end)?,
                },
            };
            owed.extend(events.into_iter().map(|event| (binding.clone(), event)));
        }
        let mut seen = Seen::default();
        for event in &window {
            seen.record(&event.id);
        }
        Ok(Some((
            Followed {
                path,
                follower,
                seen,
            },
            owed,
        )))
    }

    /// The messages owed by a Group the notifier saw empty: all it was
    /// written since, after the import that wrote its history, if any.
    fn read_beginning(
        &self,
        path: &Path,
        group_id: &str,
        end: &str,
    ) -> io::Result<Vec<Arc<Event>>> {
        let mut events = Vec::new();
        let mut closed = HashSet::new();
        let mut reached = false;
        ledger::visit_snapshot_oldest_first(path, |event| {
            if is_import(&event) {
                events.clear();
            }
            if let Some(request) = user_requests::closes(&event) {
                closed.insert(request.to_owned());
            }
            reached = event.id == end;
            if user_requests::targets_user(&event) {
                events.push(event);
            }
            if reached {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        })?;
        if !reached {
            return Err(io::Error::other("the ledger changed while it was read"));
        }
        Ok(events
            .into_iter()
            .filter(|event| notable(event, &closed))
            .map(|mut event| {
                event.group_id = group_id.to_owned();
                Arc::new(event)
            })
            .collect())
    }

    /// The messages owed after `after` when it is further back than the
    /// newest events: read forward from there up to `end`. A point no longer
    /// in the ledger owes nothing, and is reported.
    fn read_forward(
        &self,
        path: &Path,
        group_id: &str,
        after: &str,
        end: &str,
    ) -> io::Result<Vec<Arc<Event>>> {
        let mut events = Vec::new();
        let mut cursor = after.to_owned();
        let reached = 'read: loop {
            let page = ledger::events_after(path, &cursor, CATCH_UP_PAGE)?;
            let Some(last) = page.last() else {
                break false;
            };
            cursor.clone_from(&last.id);
            for event in page {
                let at_end = event.id == end;
                events.push(event);
                if at_end {
                    break 'read true;
                }
            }
        };
        if !reached {
            tracing::warn!(
                group_id,
                "a notification starting point is no longer in the ledger; what came after it is not announced"
            );
            return Ok(Vec::new());
        }
        let closed = closed_in(events.iter());
        Ok(events
            .into_iter()
            .filter(|event| notable(event, &closed))
            .map(|mut event| {
                event.group_id = group_id.to_owned();
                Arc::new(event)
            })
            .collect())
    }

    /// Read what a followed Group added and send it to the bindings owed it.
    pub(super) async fn follow(&mut self, group_id: &str) {
        let Some(followed) = self.groups.get_mut(group_id) else {
            return;
        };
        let batch = match followed.follower.poll(&followed.path) {
            Ok(events) => followed.seen.after_known(events),
            Err(error) => {
                let resume = followed
                    .seen
                    .newest()
                    .cloned()
                    .map_or(Resume::Start, Resume::After);
                self.groups.remove(group_id);
                tracing::warn!(group_id, %error, "could not read a Group's ledger; trying again later");
                self.waiting.insert(group_id.to_owned(), resume);
                return;
            }
        };
        if batch.is_empty() {
            return;
        }
        let batch = batch
            .into_iter()
            .map(|mut event| {
                event.group_id = group_id.to_owned();
                event
            })
            .collect::<Vec<_>>();
        let closed = closed_in(batch.iter());
        if !batch.iter().any(|event| notable(event, &closed)) {
            // Nothing to announce. A binding whose starting point is here is
            // placed by the first batch that has something for it.
            if let Some(followed) = self.groups.get_mut(group_id) {
                for event in &batch {
                    followed.seen.record(&event.id);
                }
            }
            return;
        }
        // The bindings are read after the events, so one saved before these
        // were read is among them.
        let Some((key, subscriptions)) = self.bindings() else {
            // Unreadable for now: start again from before this batch.
            if self.active
                && let Some(followed) = self.groups.remove(group_id)
            {
                let resume = followed
                    .seen
                    .newest()
                    .cloned()
                    .map_or(Resume::Start, Resume::After);
                self.waiting.insert(group_id.to_owned(), resume);
            }
            return;
        };
        let owed = self.owed(group_id, &batch, &subscriptions);
        if let Some(followed) = self.groups.get_mut(group_id) {
            for event in &batch {
                followed.seen.record(&event.id);
            }
        }
        self.send(&key, &subscriptions, owed).await;
    }

    /// What each binding is owed of a new batch: all of it once past its
    /// starting point, the part after that point when it is in the batch,
    /// and none while the point is still ahead.
    fn owed(
        &mut self,
        group_id: &str,
        batch: &[Event],
        subscriptions: &[Subscription],
    ) -> Vec<Owed> {
        let closed = closed_in(batch.iter());
        let notable = batch
            .iter()
            .enumerate()
            .filter(|(_, event)| notable(event, &closed))
            .map(|(at, event)| (at, Arc::new(event.clone())))
            .collect::<Vec<_>>();
        let mut owed = Vec::new();
        for subscription in subscriptions {
            let Some(from) = self.reached(group_id, batch, subscription) else {
                continue;
            };
            owed.extend(
                notable
                    .iter()
                    .filter(|(at, _)| *at >= from)
                    .map(|(_, event)| (subscription.binding.clone(), Arc::clone(event))),
            );
        }
        owed
    }

    /// From which event of `batch` a binding is owed, or `None` while its
    /// starting point lies ahead.
    fn reached(
        &mut self,
        group_id: &str,
        batch: &[Event],
        subscription: &Subscription,
    ) -> Option<usize> {
        let key = (subscription.binding.clone(), group_id.to_owned());
        if self.stored_before(&subscription.binding) || self.passed.contains(&key) {
            return Some(0);
        }
        let from = match subscription.since.get(group_id).map(String::as_str) {
            None | Some("") => 0,
            Some(since) => {
                if let Some(at) = batch.iter().position(|event| event.id == since) {
                    at + 1
                } else if self
                    .groups
                    .get(group_id)
                    .is_some_and(|followed| followed.seen.contains(since))
                    || !self.ahead(group_id, since, &batch[0].id)
                {
                    0
                } else {
                    return None;
                }
            }
        };
        self.passed.insert(key);
        Some(from)
    }

    /// Whether `since` comes after `first` in a Group's ledger. A point no
    /// longer there, or a ledger that cannot be read, counts as passed: the
    /// worst that does is announce an event from just before a binding.
    fn ahead(&self, group_id: &str, since: &str, first: &str) -> bool {
        let Some(followed) = self.groups.get(group_id) else {
            return false;
        };
        ledger::inspect(&followed.path, |_, positions| {
            match (positions.get(since), positions.get(first)) {
                (Some(since), Some(first)) => since > first,
                (Some(_), None) => true,
                (None, _) => false,
            }
        })
        .unwrap_or(false)
    }
}

fn is_import(event: &Event) -> bool {
    event.kind == "group.create" && event.data.get("imported") == Some(&Value::Bool(true))
}

/// The requests that `events` close.
fn closed_in<'a>(events: impl Iterator<Item = &'a Event>) -> HashSet<String> {
    events
        .filter_map(user_requests::closes)
        .map(str::to_owned)
        .collect()
}

/// A message to the user, unless it is a request closed already.
fn notable(event: &Event, closed: &HashSet<String>) -> bool {
    user_requests::targets_user(event)
        && !(user_requests::is_request(event) && closed.contains(&event.id))
}
