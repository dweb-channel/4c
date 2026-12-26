//! Cross-group "Needs You" aggregation built strictly from existing truth
//! sources (GroupStore, user_requests ledger projection, live headless
//! permissions, actor working state, and user unread inbox) — zero duplicate
//! state and zero full transcripts.

use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use cccc_contracts::needs_you::{
    GroupNeedsYouCounts, NeedsYouItem, NeedsYouKind, NeedsYouSummary, NeedsYouWaitingTask,
};
use cccc_contracts::reply_question::{self, Stored};
use cccc_contracts::{DaemonRequest, Event, utc_now};
use cccc_core::context::ContextStore;
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::{GroupDoc, GroupStore, HomeLayout, inbox, ledger, user_requests};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ops::ControlFlow;

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};
use crate::ops::{actor_runtime_status, local_headless, working_state};

const MAX_SUMMARY_CHARS: usize = 160;
const MAX_OPEN_REQUESTS_PER_GROUP: usize = 50;
const MAX_UNREAD_SCAN_PER_GROUP: usize = 50;
const MAX_WAITING_TASKS_PER_GROUP: usize = 50;

/// Single-source extraction of live permission approvals for a headless actor.
pub(crate) struct ActorPendingPermission {
    pub generation: String,
    pub request_id: String,
    pub interaction_kind: Value,
    pub title: String,
    pub since: String,
}

pub(crate) fn actor_pending_permissions(
    group_id: &str,
    actor_id: &str,
) -> Vec<ActorPendingPermission> {
    let Some(structured) = local_headless::structured_state(group_id, actor_id) else {
        return Vec::new();
    };
    let generation = structured["generation"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let Some(permissions) = structured["permissions"].as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for perm in permissions {
        let request_id = perm["request_id"]
            .as_str()
            .or_else(|| perm["id"].as_str())
            .unwrap_or_default();
        if request_id.is_empty() {
            continue;
        }
        let title = ["title", "summary", "reason", "command", "tool", "tool_name"]
            .iter()
            .find_map(|key| {
                perm.get(*key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
            })
            .unwrap_or("Approval required");
        let since = perm["created_at"]
            .as_str()
            .or_else(|| structured["updated_at"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(utc_now);
        out.push(ActorPendingPermission {
            generation: generation.clone(),
            request_id: request_id.to_owned(),
            interaction_kind: perm["kind"].clone(),
            title: compact_summary(title),
            since,
        });
    }
    out
}

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "needs_you_summary" => Operation::new(Read, summary),
        "user_mark_read" => Operation::new(Write, user_mark_read),
        _ => return None,
    })
}

fn user_mark_read(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    if string_arg(request, "by").as_deref() != Some("user") {
        return Err(OpError::new(
            "permission_denied",
            "only the user may advance the user read cursor",
        ));
    }
    let group_id = required_arg(request, "group_id")?;
    let group_store = store(home)?;
    let group = group_store.load(&group_id).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            OpError::new("group_not_found", format!("group not found: {group_id}"))
        } else {
            OpError::io(err)
        }
    })?;
    let event_id = string_arg(request, "event_id");
    let (cursor_id, ts, updated) =
        inbox::set_user_cursor(home, &group.group_id, event_id.as_deref()).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                OpError::new("event_not_found", err.to_string())
            } else {
                OpError::io(err)
            }
        })?;
    object(json!({
        "group_id": group.group_id,
        "event_id": cursor_id,
        "ts": ts,
        "updated": updated,
    }))
}

fn summary(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    crate::session_owner::read_scope(|| summary_snapshot(home, request))
}

/// Internal cross-group snapshot reused by background wake dispatchers so
/// Needs You aggregation has a single source of truth.
pub(crate) fn snapshot_summary(home: &HomeLayout) -> Option<NeedsYouSummary> {
    crate::session_owner::read_scope(|| build_summary(home, None).ok())
}

fn summary_snapshot(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let allowed_groups: Option<HashSet<String>> = request
        .args
        .get("allowed_groups")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect()
        });
    let payload = build_summary(home, allowed_groups.as_ref())?;
    object(serde_json::to_value(payload).map_err(|err| OpError::io(std::io::Error::other(err)))?)
}

fn build_summary(
    home: &HomeLayout,
    allowed_groups: Option<&HashSet<String>>,
) -> Result<NeedsYouSummary, OpError> {
    let host_id = InstanceIdentity::load_or_create(home)
        .map(|identity| identity.peer_id)
        .unwrap_or_else(|_| "local".to_owned());

    let group_store = store(home)?;
    let metas = group_store.list().map_err(OpError::io)?;

    let mut all_items = Vec::new();
    let mut group_counts = Vec::new();
    let mut waiting_tasks = Vec::new();
    let contexts = ContextStore::new(home.clone()).ok();

    for meta in metas {
        if let Some(allowed) = allowed_groups
            && !allowed.contains(&meta.group_id)
        {
            continue;
        }
        let Ok(group) = group_store.load(&meta.group_id) else {
            continue;
        };
        let (counts, mut items) = collect_group_needs(home, &host_id, &group);
        group_counts.push(counts);
        all_items.append(&mut items);
        if let Some(ctx_store) = contexts.as_ref() {
            waiting_tasks.extend(collect_group_waiting_tasks(ctx_store, &group.group_id));
        }
    }

    all_items.sort_by(|left, right| {
        left.kind
            .priority_rank()
            .cmp(&right.kind.priority_rank())
            .then_with(|| right.since.cmp(&left.since))
    });
    waiting_tasks.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));

    Ok(NeedsYouSummary {
        host_id,
        generated_at: utc_now(),
        total_count: all_items.len(),
        items: all_items,
        groups: group_counts,
        waiting_tasks,
        chet_approvals: Vec::new(),
    })
}

fn collect_group_waiting_tasks(
    contexts: &ContextStore,
    group_id: &str,
) -> Vec<NeedsYouWaitingTask> {
    let Ok(doc) = contexts.load(group_id) else {
        return Vec::new();
    };
    let mut tasks = doc
        .tasks
        .into_iter()
        .filter(|task| {
            let status = task
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("planned");
            let waiting_on = task
                .get("waiting_on")
                .and_then(Value::as_str)
                .unwrap_or("none");
            !matches!(status, "done" | "archived") && waiting_on == "user"
        })
        .filter_map(|task| {
            let task_id = task.get("id").and_then(Value::as_str)?.trim().to_owned();
            if task_id.is_empty() {
                return None;
            }
            let title = task
                .get("title")
                .and_then(Value::as_str)
                .map(compact_summary)
                .unwrap_or_default();
            let assignee = task
                .get("assignee")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let updated_at = task
                .get("updated_at")
                .and_then(Value::as_str)
                .or_else(|| task.get("created_at").and_then(Value::as_str))
                .unwrap_or_default()
                .to_owned();
            Some(NeedsYouWaitingTask {
                group_id: group_id.to_owned(),
                task_id,
                title,
                assignee,
                updated_at,
            })
        })
        .collect::<Vec<_>>();
    tasks.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    tasks.truncate(MAX_WAITING_TASKS_PER_GROUP);
    tasks
}

fn collect_group_needs(
    home: &HomeLayout,
    host_id: &str,
    group: &GroupDoc,
) -> (GroupNeedsYouCounts, Vec<NeedsYouItem>) {
    let mut items = Vec::new();
    let mut running_count = 0usize;
    let mut waiting_reply_ids = HashSet::new();

    // 1. Open reply requests addressed to user (from incremental ledger projection).
    //    Skip Unavailable/Unknown requesters at read time so clients never surface
    //    zombie cards between background auto-expiry sweeps.
    if let Ok(page) = user_requests::page(home, &group.group_id, None, MAX_OPEN_REQUESTS_PER_GROUP)
    {
        let ids: Vec<String> = page.events.iter().map(|event| event.id.clone()).collect();
        let requesters =
            super::messaging_status::user_request_requesters(home, &group.group_id, &ids)
                .unwrap_or_default();
        for event in page.events {
            waiting_reply_ids.insert(event.id.clone());
            if matches!(
                requesters.get(&event.id),
                Some(
                    super::messaging_status::Requester::Unavailable
                        | super::messaging_status::Requester::Unknown
                )
            ) {
                continue;
            }
            items.push(reply_request_item(host_id, &group.group_id, &event));
        }
    }

    // 2. Per-actor live approvals and error/stuck states.
    for actor in group.actors.iter().filter(|actor| actor.enabled) {
        let status = actor_runtime_status::resolve(home, group, actor);
        let running = status.available && status.running;
        if running {
            running_count += 1;
        }

        for perm in actor_pending_permissions(&group.group_id, &actor.id) {
            items.push(NeedsYouItem {
                host_id: host_id.to_owned(),
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                kind: NeedsYouKind::WaitingApproval,
                since: perm.since,
                summary: perm.title.clone(),
                action_payload: json!({
                    "generation": perm.generation,
                    "request_id": perm.request_id,
                    "interaction_kind": perm.interaction_kind,
                    "title": perm.title,
                }),
                resolution_event_id: None,
            });
        }

        let work = working_state::runtime_actor_fields(home, actor, group, running);
        let state = work["effective_working_state"].as_str().unwrap_or_default();
        if matches!(state, "error" | "stuck") {
            let reason = work["effective_working_reason"]
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(state);
            let since = work["effective_working_updated_at"]
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(utc_now);
            items.push(NeedsYouItem {
                host_id: host_id.to_owned(),
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                kind: NeedsYouKind::MemberError,
                since,
                summary: compact_summary(reason),
                action_payload: json!({
                    "state": state,
                    "reason": compact_summary(reason),
                }),
                resolution_event_id: None,
            });
        }
    }

    // 3. Unread user-addressed messages from the append-only ledger (stopping at
    //    the user's read cursor or latest own message, whichever is newer).
    let (unread_count, latest_done) = scan_user_unread(home, &group.group_id, &waiting_reply_ids);
    if let Some(latest_done) = latest_done {
        let preview = latest_done
            .data
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("New update");
        items.push(NeedsYouItem {
            host_id: host_id.to_owned(),
            group_id: group.group_id.clone(),
            actor_id: latest_done.by.clone(),
            kind: NeedsYouKind::DoneUnread,
            since: latest_done.ts.clone(),
            summary: compact_summary(preview),
            action_payload: json!({
                "event_id": latest_done.id,
                "unread_count": unread_count,
            }),
            resolution_event_id: Some(latest_done.id.clone()),
        });
    }

    let counts = GroupNeedsYouCounts {
        group_id: group.group_id.clone(),
        title: group.title.clone(),
        unread_count,
        running_count,
        needs_you_count: items.len(),
    };
    (counts, items)
}

/// Walks newest-first through a Group's ledger to count unread messages
/// visible to `user` since the user's last read cursor or last authored message.
fn scan_user_unread(
    home: &HomeLayout,
    group_id: &str,
    waiting_reply_ids: &HashSet<String>,
) -> (usize, Option<Event>) {
    let Ok(store) = GroupStore::new(home.clone()) else {
        return (0, None);
    };
    let Ok(ledger_path) = store.ledger_path(group_id) else {
        return (0, None);
    };
    let cursor_id = inbox::cursor(home, group_id, "user").ok().flatten();
    let mut unread_count = 0usize;
    let mut latest_done: Option<Event> = None;
    let mut scanned = 0usize;

    let _ = ledger::visit_newest_first(&ledger_path, |ev| {
        scanned += 1;
        if cursor_id.as_deref() == Some(ev.id.as_str()) {
            return ControlFlow::Break(());
        }
        if ev.kind == "chat.message" {
            if ev.by == "user" {
                return ControlFlow::Break(());
            }
            if reaches_user_chat(&ev) {
                unread_count += 1;
                if latest_done.is_none() && !waiting_reply_ids.contains(&ev.id) {
                    latest_done = Some(ev);
                }
            }
        }
        if scanned >= MAX_UNREAD_SCAN_PER_GROUP * 4 {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    });

    (unread_count, latest_done)
}

fn reaches_user_chat(event: &Event) -> bool {
    if event.data.get("message_mode").and_then(Value::as_str) == Some("mail") {
        return false;
    }
    if event
        .data
        .get("dst_group_id")
        .and_then(Value::as_str)
        .is_some_and(|dst| !dst.trim().is_empty())
    {
        return false;
    }
    event
        .data
        .get("to")
        .and_then(Value::as_array)
        .is_none_or(|to| {
            to.is_empty()
                || to
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|recipient| matches!(recipient, "user" | "@user" | "@all"))
        })
}

fn reply_request_item(host_id: &str, group_id: &str, event: &Event) -> NeedsYouItem {
    let text = event
        .data
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("Reply requested");
    let question = match reply_question::stored(&event.data) {
        Stored::Valid(q) => serde_json::to_value(q).ok(),
        _ => None,
    };
    let mut payload = json!({
        "source_event_id": event.id,
    });
    if let Some(q) = question {
        payload["question"] = q;
    }
    NeedsYouItem {
        host_id: host_id.to_owned(),
        group_id: group_id.to_owned(),
        actor_id: event.by.clone(),
        kind: NeedsYouKind::WaitingReply,
        since: event.ts.clone(),
        summary: compact_summary(text),
        action_payload: payload,
        resolution_event_id: None,
    }
}

/// Collapses whitespace into a single line and truncates to `MAX_SUMMARY_CHARS`
/// so NeedsYouSummary never carries full message transcripts.
fn compact_summary(raw: &str) -> String {
    let first_line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let mut out = String::new();
    for (idx, ch) in first_line.chars().enumerate() {
        if idx >= MAX_SUMMARY_CHARS {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::{Actor, Event};
    use cccc_core::{GroupStore, actors, ledger};

    #[test]
    fn aggregates_cross_group_waiting_reply_and_done_unread_without_transcripts() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_store = GroupStore::new(home.clone()).expect("store");
        let mut group = group_store.create("Ops", "").expect("group");
        actors::add(&mut group, Actor::new("codex-1")).expect("add actor");
        let saved_actor = actors::find(&group, "codex-1")
            .expect("saved actor")
            .clone();
        group_store.save(&group).expect("save");
        let ledger_path = group_store.ledger_path(&group.group_id).expect("ledger");
        let mut add_ev = Event::new("actor.add", &group.group_id);
        add_ev.by = "user".into();
        add_ev
            .data
            .insert("actor".into(), serde_json::to_value(&saved_actor).unwrap());
        ledger::append(&ledger_path, &add_ev).expect("append actor.add");

        // 1. Open request_reply addressed to user with a long multi-line body.
        let mut ask = Event::new("chat.message", &group.group_id);
        ask.by = "codex-1".into();
        ask.data.insert("to".into(), json!(["user"]));
        ask.data
            .insert("message_mode".into(), json!("request_reply"));
        ask.data.insert(
            "text".into(),
            json!(format!(
                "Deploy to staging now?\n{}",
                "long transcript line ".repeat(40)
            )),
        );
        ledger::append(&ledger_path, &ask).expect("append ask");

        // 2. Ordinary completed message addressed to user.
        let mut done = Event::new("chat.message", &group.group_id);
        done.by = "codex-1".into();
        done.data.insert("to".into(), json!(["user"]));
        done.data
            .insert("text".into(), json!("Build finished cleanly."));
        ledger::append(&ledger_path, &done).expect("append done");

        let req = DaemonRequest {
            v: 1,
            op: "needs_you_summary".into(),
            args: Default::default(),
        };
        let result = summary(&home, &req).expect("summary");
        let parsed: NeedsYouSummary =
            serde_json::from_value(Value::Object(result)).expect("deserialize summary");

        assert!(!parsed.host_id.is_empty());
        assert_eq!(parsed.groups.len(), 1);
        assert_eq!(parsed.groups[0].group_id, group.group_id);
        assert_eq!(parsed.groups[0].unread_count, 2);
        assert_eq!(parsed.groups[0].needs_you_count, 2);
        assert_eq!(parsed.items.len(), 2);

        // Priority ordering: waiting_reply precedes done_unread, no multi-line transcripts.
        assert_eq!(parsed.items[0].kind, NeedsYouKind::WaitingReply);
        assert_eq!(parsed.items[0].summary, "Deploy to staging now?");
        assert!(!parsed.items[0].summary.contains("long transcript"));
        assert_eq!(parsed.items[0].action_payload["source_event_id"], ask.id);

        assert_eq!(parsed.items[1].kind, NeedsYouKind::DoneUnread);
        assert_eq!(parsed.items[1].summary, "Build finished cleanly.");
        assert_eq!(
            parsed.items[1].resolution_event_id.as_deref(),
            Some(done.id.as_str())
        );

        // 3. Marking read up to `done.id` clears done_unread and is idempotent on replay.
        let mark_req = DaemonRequest {
            v: 1,
            op: "user_mark_read".into(),
            args: json!({"group_id": group.group_id, "by": "user", "event_id": done.id})
                .as_object()
                .cloned()
                .expect("args"),
        };
        let first_mark = user_mark_read(&home, &mark_req).expect("first mark");
        assert_eq!(first_mark["updated"], true);
        let second_mark = user_mark_read(&home, &mark_req).expect("idempotent mark");
        assert_eq!(second_mark["updated"], false);

        let after: NeedsYouSummary =
            serde_json::from_value(Value::Object(summary(&home, &req).expect("after summary")))
                .expect("deserialize after");
        assert_eq!(after.groups[0].unread_count, 0);
        assert_eq!(after.items.len(), 1);
        assert_eq!(after.items[0].kind, NeedsYouKind::WaitingReply);
    }

    #[test]
    fn includes_open_waiting_user_tasks_read_only_without_inflating_alert_count() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_store = GroupStore::new(home.clone()).expect("store");
        let group = group_store.create("Tasks", "").expect("group");
        let contexts = ContextStore::new(home.clone()).expect("contexts");
        let operations = vec![
            json!({
                "op": "task.create",
                "title": "Confirm rollout",
                "status": "active",
                "waiting_on": "user",
                "assignee": "dev",
            })
            .as_object()
            .cloned()
            .unwrap(),
            json!({
                "op": "task.create",
                "title": "Already finished",
                "status": "done",
                "waiting_on": "user",
            })
            .as_object()
            .cloned()
            .unwrap(),
        ];
        contexts
            .sync(&group.group_id, &operations, None, "user", false)
            .expect("sync tasks");

        let req = DaemonRequest {
            v: 1,
            op: "needs_you_summary".into(),
            args: Default::default(),
        };
        let parsed: NeedsYouSummary =
            serde_json::from_value(Value::Object(summary(&home, &req).expect("summary")))
                .expect("deserialize summary");
        assert_eq!(parsed.total_count, 0);
        assert!(parsed.items.is_empty());
        assert_eq!(parsed.waiting_tasks.len(), 1);
        assert_eq!(parsed.waiting_tasks[0].title, "Confirm rollout");
        assert_eq!(parsed.waiting_tasks[0].assignee, "dev");
    }

    #[test]
    fn hides_unavailable_and_unknown_requester_cards_from_needs_you() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group_store = GroupStore::new(home.clone()).expect("store");
        let mut group = group_store.create("Filter", "").expect("group");
        let ledger_path = group_store.ledger_path(&group.group_id).expect("ledger");

        let gone = Actor::new("gone-bot");
        actors::add(&mut group, gone.clone()).expect("add gone");
        group_store.save(&group).expect("save");
        let mut add_gone = Event::new("actor.add", &group.group_id);
        add_gone.by = "user".into();
        add_gone
            .data
            .insert("actor".into(), serde_json::to_value(&gone).unwrap());
        ledger::append(&ledger_path, &add_gone).expect("append actor.add");

        // Request from actor later removed -> Unavailable.
        let mut ask_gone = Event::new("chat.message", &group.group_id);
        ask_gone.by = "gone-bot".into();
        ask_gone.data.insert("to".into(), json!(["user"]));
        ask_gone
            .data
            .insert("message_mode".into(), json!("request_reply"));
        ask_gone.data.insert("text".into(), json!("From gone bot"));
        ledger::append(&ledger_path, &ask_gone).expect("append ask_gone");
        group.actors.retain(|a| a.id != "gone-bot");
        group_store.save(&group).expect("save removed");

        // Request from never-registered sender -> Unknown.
        let mut ask_unknown = Event::new("chat.message", &group.group_id);
        ask_unknown.by = "ghost".into();
        ask_unknown.data.insert("to".into(), json!(["user"]));
        ask_unknown
            .data
            .insert("message_mode".into(), json!("request_reply"));
        ask_unknown.data.insert("text".into(), json!("From ghost"));
        ledger::append(&ledger_path, &ask_unknown).expect("append ask_unknown");

        let req = DaemonRequest {
            v: 1,
            op: "needs_you_summary".into(),
            args: Default::default(),
        };
        let parsed: NeedsYouSummary =
            serde_json::from_value(Value::Object(summary(&home, &req).expect("summary")))
                .expect("deserialize summary");
        assert!(parsed.items.is_empty());
        assert_eq!(parsed.total_count, 0);
    }
}
