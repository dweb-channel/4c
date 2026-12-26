//! Chet following up by itself: every few minutes it looks at the Groups it watches, asks a
//! foreman about work that stopped, and leaves the user a short report.
//!
//! Unattended, it can do exactly two things: append an internal notice to a Group's foreman
//! and write a report to Chet's own records. It reads everything else. Approvals, pushes,
//! releases, outside messages and deletions have no code path here; what needs a person ends
//! up in the report. Once a day it also goes through what the user has to look at and what
//! everyone forgot. A Group without open work gets nothing.
use crate::dispatch_concurrency::DispatchLocks;
use crate::dispatch_timing::Work;
use crate::ops::working_state::{self, Readiness};
use cccc_contracts::{ActorRuntime, GroupState};
use cccc_core::chet_personal::proactive::{
    self, Briefing, BriefingItem, GroupMemory, ItemKind, Settings, Stalled,
};
use cccc_core::chet_personal::{documents, secrets};
use cccc_core::context::{ContextStore, project_task_dependencies, task_has_open_dependencies};
use cccc_core::{GroupDoc, GroupStore, HomeLayout, actors, chet_linked_groups, chets, ledger};
use chrono::{DateTime, Datelike, Duration, Utc};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration as Wait, Instant};
use tokio::task::JoinHandle;

const POLL: Wait = Wait::from_secs(60);
/// After a daemon start members come back one by one; until then they look stopped.
const SETTLE: Wait = Wait::from_secs(5 * 60);
const SHUTDOWN_TIMEOUT: Wait = Wait::from_millis(250);
/// The shortest quiet time that counts as stopped work, and between two reminders.
const MIN_QUIET_MINUTES: i64 = 30;
/// A member that just stopped may be restarting.
const RESTART_MINUTES: i64 = 5;
/// A task nobody touched for this long was left behind, not stuck.
const FORGOTTEN_HOURS: i64 = 24;
/// Work under way that nobody touched for this long is finished, dropped or paused, and
/// the board does not say which.
const LEFT_BEHIND_DAYS: i64 = 7;
const REVIEW_HOURS: i64 = 24;
const MAX_ITEMS: usize = 5;
const MESSAGES_READ: usize = 200;
const TITLE_CHARS: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Member {
    Working,
    /// Free, or its runtime does not tell.
    Quiet,
    Stopped,
    WaitingForPerson,
}

/// One top-level task as a check sees it.
#[derive(Clone, Debug)]
struct Task {
    id: String,
    title: String,
    revision: u64,
    done: bool,
    assignee: String,
    /// False while it is only planned.
    started: bool,
    /// Who should be moving it, when nothing outside the Group holds it up.
    worker: Option<(Member, DateTime<Utc>)>,
    touched: Option<DateTime<Utc>>,
    waits: Waits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waits {
    No,
    User,
    External,
}

#[derive(Debug, Default)]
struct Findings {
    done: Vec<Task>,
    ask: Vec<(Task, ItemKind)>,
    escalate: Vec<(Task, ItemKind)>,
    /// Once a day: what waits for the user, the longest wait first.
    waiting: Vec<Task>,
}

#[derive(Debug)]
struct FollowUp {
    group_id: String,
    asks: Vec<(Task, ItemKind, u32)>,
}

fn quiet_time(settings: Settings) -> Duration {
    Duration::minutes(MIN_QUIET_MINUTES.max(i64::from(settings.interval_minutes) * 2))
}

/// Why this task needs attention now.
fn stuck(task: &Task, settings: Settings, now: DateTime<Utc>) -> Option<ItemKind> {
    let (member, moved_at) = task.worker?;
    let quiet = now - moved_at;
    if quiet > Duration::hours(FORGOTTEN_HOURS) {
        return None;
    }
    match member {
        // Only a member free to begin is late; the rest is about other work.
        _ if !task.started => (member == Member::Quiet && quiet >= quiet_time(settings))
            .then_some(ItemKind::NotStarted),
        Member::Working => None,
        Member::WaitingForPerson => Some(ItemKind::WaitingForPerson),
        Member::Stopped => {
            (quiet >= Duration::minutes(RESTART_MINUTES)).then_some(ItemKind::MemberStopped)
        }
        Member::Quiet => (quiet >= quiet_time(settings)).then_some(ItemKind::NoProgress),
    }
}

/// Compare a Group with what the last check saw. The first check only remembers.
fn judge(
    tasks: &[Task],
    memory: Option<&GroupMemory>,
    foreman_listens: bool,
    settings: Settings,
    now: DateTime<Utc>,
) -> (GroupMemory, Findings) {
    let mut next = GroupMemory {
        done: tasks
            .iter()
            .filter(|task| task.done)
            .map(|task| task.id.clone())
            .collect::<BTreeSet<_>>(),
        stalled: BTreeMap::new(),
        reviewed_at: memory.and_then(|memory| memory.reviewed_at.clone()),
    };
    let mut found = Findings::default();
    let Some(memory) = memory else {
        return (next, found);
    };
    for task in tasks {
        if task.done {
            if !memory.done.contains(&task.id) {
                found.done.push(task.clone());
            }
            continue;
        }
        let mut state = memory
            .stalled
            .get(&task.id)
            .filter(|state| state.revision == task.revision)
            .cloned()
            .unwrap_or_else(|| Stalled {
                revision: task.revision,
                ..Stalled::default()
            });
        let reason = stuck(task, settings, now);
        if state.escalated {
            // A record from before reasons were kept takes the present one.
            state.reason = state.reason.or(reason);
            // The reminders already sent still count: the same ones are never sent twice.
            state.escalated = reason.is_some() && reason == state.reason;
        }
        if !state.escalated {
            state.reason = None;
        }
        if let Some(reason) = reason
            && !state.escalated
        {
            let waited = state
                .nudged_at
                .as_deref()
                .and_then(parse)
                .is_none_or(|asked| now - asked >= quiet_time(settings));
            // A foreman cannot answer a prompt meant for a person, nor hear while stopped.
            let hopeless = reason == ItemKind::WaitingForPerson || !foreman_listens;
            if hopeless || (waited && state.nudges >= settings.max_nudges) {
                state.escalated = true;
                state.reason = Some(reason);
                found.escalate.push((task.clone(), reason));
            } else if waited && found.ask.len() < MAX_ITEMS {
                state.nudges += 1;
                state.nudged_at = Some(now.to_rfc3339());
                found.ask.push((task.clone(), reason));
            }
        }
        if state.nudges > 0 || state.escalated {
            next.stalled.insert(task.id.clone(), state);
        }
    }
    let due = next
        .reviewed_at
        .as_deref()
        .and_then(parse)
        .is_none_or(|last| last > now || now - last >= Duration::hours(REVIEW_HOURS));
    if due {
        next.reviewed_at = Some(now.to_rfc3339());
        review(tasks, foreman_listens, now, &mut found);
    }
    (next, found)
}

/// Go through the work no other check looks at: what waits for the user, and what everyone
/// forgot. The foreman hears about the oldest few; settling those brings up the next.
fn review(tasks: &[Task], foreman_listens: bool, now: DateTime<Utc>, found: &mut Findings) {
    let mut old = tasks.iter().filter(|task| !task.done).collect::<Vec<_>>();
    old.sort_by_key(|task| task.touched);
    found.waiting = old
        .iter()
        .filter(|task| task.waits == Waits::User)
        .map(|task| (*task).clone())
        .collect();
    if foreman_listens {
        let left = old.into_iter().filter(|task| {
            task.started
                && task.waits == Waits::No
                && task
                    .touched
                    .is_some_and(|at| now - at >= Duration::days(LEFT_BEHIND_DAYS))
        });
        found.ask.extend(
            left.take(MAX_ITEMS)
                .map(|task| (task.clone(), ItemKind::LeftBehind)),
        );
    }
}

fn parse(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

fn text<'a>(task: &'a Map<String, Value>, key: &str) -> &'a str {
    task.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn title(task: &Map<String, Value>) -> String {
    let title = text(task, "title");
    if secrets::contains_secret(title) {
        return String::new();
    }
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    title.chars().take(TITLE_CHARS).collect()
}

fn read_tasks(home: &HomeLayout, group: &GroupDoc) -> io::Result<Vec<Task>> {
    let mut tasks = ContextStore::new(home.clone())?
        .load(&group.group_id)?
        .tasks;
    project_task_dependencies(&mut tasks);
    let mut last_words = HashMap::new();
    if tasks.iter().any(|task| text(task, "status") == "active") {
        let path = GroupStore::new(home.clone())?.ledger_path(&group.group_id)?;
        let (messages, _) = ledger::tail_filtered(&path, MESSAGES_READ, Some("chat.message"))?;
        for message in messages {
            if let Some(at) = parse(&message.ts) {
                last_words.insert(message.by, at);
            }
        }
    }
    let held = |task: &Map<String, Value>| {
        matches!(text(task, "waiting_on"), "user" | "external") || task_has_open_dependencies(task)
    };
    // Planned work of a member with a task under way is a queue, not late.
    let busy = tasks
        .iter()
        .filter(|task| text(task, "status") == "active" && !held(task))
        .map(|task| text(task, "assignee"))
        .collect::<BTreeSet<_>>();
    Ok(tasks
        .iter()
        .filter(|task| text(task, "parent_id").is_empty())
        .map(|task| {
            let assignee = text(task, "assignee");
            let started = text(task, "status") == "active";
            let due = started || (text(task, "status") == "planned" && !busy.contains(assignee));
            let worker = (due && !held(task))
                .then(|| actors::visible(group).find(|actor| actor.id == assignee))
                .flatten()
                // The user turned this member off.
                .filter(|actor| actor.enabled)
                .and_then(|actor| {
                    let touched = parse(text(task, "updated_at"))?;
                    // Talk about other work neither begins this task nor makes an old one new.
                    let spoke = last_words.get(assignee).filter(|_| started).copied();
                    let member = match working_state::readiness(home, group, actor) {
                        Readiness::Working => Member::Working,
                        Readiness::Blocked => Member::WaitingForPerson,
                        // A Web Model member works in turns that the user starts.
                        Readiness::Stopped if actor.runtime != ActorRuntime::WebModel => {
                            Member::Stopped
                        }
                        _ => Member::Quiet,
                    };
                    Some((member, spoke.map_or(touched, |spoke| spoke.max(touched))))
                });
            Task {
                id: text(task, "id").to_owned(),
                title: title(task),
                revision: task.get("rev").and_then(Value::as_u64).unwrap_or_default(),
                done: cccc_core::context::task_is_completed(task),
                assignee: assignee.to_owned(),
                started,
                worker,
                touched: parse(text(task, "updated_at")),
                waits: match text(task, "waiting_on") {
                    "user" => Waits::User,
                    "external" => Waits::External,
                    _ => Waits::No,
                },
            }
        })
        .collect())
}

/// The Groups this Chet watches: the ones linked to it, or for the first Chet every one.
fn watched(home: &HomeLayout) -> io::Result<Vec<String>> {
    let linked = chet_linked_groups::get(home).map_err(io::Error::other)?;
    if !linked.is_empty() || home.chet().is_some() {
        return Ok(linked);
    }
    cccc_core::automation::group_ids(home)
}

fn open_for_follow_up(group: &GroupDoc) -> bool {
    group.running
        && group.state == GroupState::Active
        && !super::actor_delivery::delivery_closed(group)
}

fn listening_foreman<'a>(
    home: &HomeLayout,
    group: &'a GroupDoc,
) -> Option<&'a cccc_contracts::Actor> {
    actors::unique_available_foreman(group)
        .ok()
        .filter(|foreman| {
            matches!(
                working_state::readiness(home, group, foreman),
                Readiness::Free { .. } | Readiness::Working | Readiness::Unknown
            )
        })
}

fn briefing(findings: Vec<(GroupDoc, Findings)>, now: DateTime<Utc>) -> Option<Briefing> {
    let mut needs_user = Vec::new();
    let mut waiting = Vec::new();
    let mut done = Vec::new();
    for (group, found) in findings {
        let item = |kind: ItemKind, task: Task| BriefingItem {
            kind,
            group_id: group.group_id.clone(),
            group_title: group.title.clone(),
            member: actors::find(&group, &task.assignee)
                .map(|actor| actor.title.trim())
                .filter(|title| !title.is_empty())
                .unwrap_or(&task.assignee)
                .to_owned(),
            task_id: task.id,
            title: task.title,
        };
        needs_user.extend(
            found
                .escalate
                .into_iter()
                .map(|(task, kind)| item(kind, task)),
        );
        waiting.extend(
            found
                .waiting
                .into_iter()
                .map(|task| item(ItemKind::WaitingForUser, task)),
        );
        done.extend(
            found
                .done
                .into_iter()
                .map(|task| item(ItemKind::Done, task)),
        );
    }
    // What just got done is news once; what waits comes back tomorrow.
    let mut items = needs_user;
    items.append(&mut done);
    items.append(&mut waiting);
    if items.is_empty() {
        return None;
    }
    let more = items.len().saturating_sub(MAX_ITEMS);
    items.truncate(MAX_ITEMS);
    Some(Briefing {
        id: uuid::Uuid::new_v4(),
        created_at: now.to_rfc3339(),
        items,
        more,
    })
}

/// One check by one Chet, when it is on and due. Its outcome is saved before this returns.
fn check(home: &HomeLayout, now: DateTime<Utc>) -> io::Result<Vec<FollowUp>> {
    let settings = proactive::settings(home)?;
    if !settings.enabled {
        return Ok(Vec::new());
    }
    let mut patrol = proactive::patrol(home)?;
    let interval = Duration::minutes(i64::from(settings.interval_minutes));
    if patrol
        .checked_at
        .as_deref()
        .and_then(parse)
        .is_some_and(|last| last <= now && now - last < interval)
    {
        return Ok(Vec::new());
    }
    let store = GroupStore::new(home.clone())?;
    let mut memories = BTreeMap::new();
    let mut findings = Vec::new();
    let mut follow_ups = Vec::new();
    for group_id in watched(home)? {
        let seen = patrol.groups.remove(&group_id);
        let tasks = store
            .load(&group_id)
            .map(|group| open_for_follow_up(&group).then_some(group))
            .and_then(|group| {
                group
                    .map(|group| read_tasks(home, &group).map(|tasks| (group, tasks)))
                    .transpose()
            });
        let (group, tasks) = match tasks {
            Ok(Some(found)) => found,
            other => {
                if let Err(error) = other {
                    tracing::warn!(%error, %group_id, "Chet could not check a Group");
                }
                // Nothing new is known, so what was known stays.
                if let Some(seen) = seen {
                    memories.insert(group_id, seen);
                }
                continue;
            }
        };
        let foreman_listens = listening_foreman(home, &group).is_some();
        let (memory, found) = judge(&tasks, seen.as_ref(), foreman_listens, settings, now);
        if !found.ask.is_empty() {
            follow_ups.push(FollowUp {
                group_id: group_id.clone(),
                asks: found
                    .ask
                    .iter()
                    .map(|(task, kind)| {
                        let round = match memory.stalled.get(&task.id) {
                            Some(state) if *kind != ItemKind::LeftBehind => state.nudges,
                            // Tomorrow's review may name the same task again.
                            _ => now.num_days_from_ce().unsigned_abs(),
                        };
                        (task.clone(), *kind, round)
                    })
                    .collect(),
            });
        }
        memories.insert(group_id, memory);
        findings.push((group, found));
    }
    patrol.checked_at = Some(now.to_rfc3339());
    patrol.groups = memories;
    if !proactive::commit(home, &patrol, briefing(findings, now))? {
        return Ok(Vec::new());
    }
    Ok(follow_ups)
}

/// Ask the foreman, under the Group's write permit. Another Chet watching the same Group, or
/// work that moved since the check, leaves nothing to ask.
fn ask(home: &HomeLayout, follow_up: &FollowUp) -> io::Result<bool> {
    if !proactive::settings(home)?.enabled {
        return Ok(false);
    }
    let group_id = &follow_up.group_id;
    let store = GroupStore::new(home.clone())?;
    let group = store.load(group_id)?;
    let Some(foreman) = listening_foreman(home, &group).filter(|_| open_for_follow_up(&group))
    else {
        return Ok(false);
    };
    let current = ContextStore::new(home.clone())?.load(group_id)?.tasks;
    let asks = follow_up
        .asks
        .iter()
        .filter(|(asked, _, _)| {
            current.iter().any(|task| {
                text(task, "id") == asked.id
                    && matches!(text(task, "status"), "planned" | "active")
                    && task.get("rev").and_then(Value::as_u64) == Some(asked.revision)
            })
        })
        .collect::<Vec<_>>();
    if asks.is_empty() {
        return Ok(false);
    }
    let client_id = asks
        .iter()
        .fold("chet-follow-up".to_owned(), |id, (task, _, nudge)| {
            format!("{id}:{}.{}.{nudge}", task.id, task.revision)
        });
    if ledger::find_idempotent(
        &store.ledger_path(group_id)?,
        "system.notify",
        "system",
        &client_id,
    )?
    .is_some()
    {
        return Ok(false);
    }
    let mut message =
        "Chet checked this Group for the user. These tasks are not moving:".to_owned();
    for (task, kind, _) in &asks {
        let why = match kind {
            ItemKind::MemberStopped => "is not running",
            ItemKind::NotStarted => "has not started it",
            ItemKind::LeftBehind => "has not updated it for a week or more",
            _ => "has made no visible progress",
        };
        message.push_str(&format!(
            "\n- {} {}: {} {why}.",
            task.id,
            task.title,
            if task.assignee.is_empty() {
                "the Group (nobody is assigned)"
            } else {
                &task.assignee
            }
        ));
    }
    message.push_str(
        "\nFind out why, get the work going again, and update the task. Mark work that is \
         finished as done, and move work nobody is doing back to planned with the reason. If \
         you need the user, ask them. This reminder approves nothing and adds no new work.",
    );
    let data = json!({
        "client_id":client_id, "kind":"info", "title":"Follow-up from Chet",
        "message":message, "to":[foreman.id], "target_actor_id":foreman.id,
        "im_visibility":"internal",
        "context":{
            "kind":"chet_follow_up",
            "task_ids":asks.iter().map(|(task, _, _)| &task.id).collect::<Vec<_>>(),
        },
    });
    let data = data.as_object().cloned().expect("follow-up notice");
    let event = super::messaging::append(home, group_id, "system.notify", "system", data)
        .map_err(|error| io::Error::other(error.message))?;
    super::actor_delivery::dispatch(home, &group, &event);
    Ok(true)
}

/// Every Chet, as its own scope of the home.
fn scopes(home: &HomeLayout) -> Vec<HomeLayout> {
    let further = chets::list(home).unwrap_or_else(|error| {
        tracing::warn!(%error, "Chet follow-up could not list the Chets");
        Vec::new()
    });
    std::iter::once(home.clone())
        .chain(further.iter().map(|chet| home.for_chet(&chet.id)))
        .collect()
}

pub(crate) struct ChetProactiveScheduler {
    task: Option<JoinHandle<()>>,
    cancelled: Arc<AtomicBool>,
    started: Instant,
    last: Option<Instant>,
}

impl ChetProactiveScheduler {
    pub(crate) fn new() -> Self {
        Self {
            task: None,
            cancelled: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            last: None,
        }
    }

    pub(crate) fn trigger(&mut self, home: HomeLayout, locks: DispatchLocks) {
        if self.last.is_some_and(|last| last.elapsed() < POLL)
            || self.task.as_ref().is_some_and(|task| !task.is_finished())
        {
            return;
        }
        self.last = Some(Instant::now());
        let settled = self.started.elapsed() >= SETTLE;
        self.task = Some(tokio::spawn(run(
            home,
            locks,
            settled,
            Arc::clone(&self.cancelled),
        )));
    }

    pub(crate) async fn finish(&mut self) {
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

async fn run(home: HomeLayout, locks: DispatchLocks, settled: bool, cancelled: Arc<AtomicBool>) {
    let stopping = Arc::clone(&cancelled);
    let found = tokio::task::spawn_blocking(move || {
        let mut found = Vec::new();
        for scope in scopes(&home) {
            if stopping.load(Ordering::Acquire) {
                break;
            }
            if let Err(error) = documents::reconcile(&scope) {
                tracing::warn!(%error, "Chet's files could not be checked for changes");
            }
            if !settled {
                continue;
            }
            match check(&scope, Utc::now()) {
                Ok(asks) => found.extend(asks.into_iter().map(|ask| (scope.clone(), ask))),
                Err(error) => tracing::warn!(%error, "Chet follow-up check failed"),
            }
        }
        found
    })
    .await
    .unwrap_or_default();
    for (scope, follow_up) in found {
        let started = Instant::now();
        let lock = locks.group_write(&follow_up.group_id).await.timed(started);
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        let _ = tokio::task::spawn_blocking(move || {
            let group_id = follow_up.group_id.clone();
            lock.run(Work::Maintenance("chet_follow_up", &group_id), || {
                if let Err(error) = ask(&scope, &follow_up) {
                    tracing::warn!(%error, %group_id, "Chet follow-up was not sent");
                }
            });
        })
        .await;
    }
}

#[cfg(test)]
#[path = "chet_proactive_tests.rs"]
mod tests;
