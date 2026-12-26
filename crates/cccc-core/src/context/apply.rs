use cccc_contracts::utc_now;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::io;

use super::model::ContextDoc;

const FINISHED_SINCE_REVIEW: &str = "finished_since_review_reminder";

fn is_done(task: &Map<String, Value>) -> bool {
    task.get("status").and_then(Value::as_str) == Some("done")
}

/// Top-level tasks that were not done before this write and are now. Restoring
/// an archived task that was done is not new work.
fn newly_finished_tasks(before: &ContextDoc, after: &ContextDoc) -> u64 {
    let was_done = before
        .tasks
        .iter()
        .filter(|task| super::task_is_completed(task))
        .filter_map(|task| task.get("id").and_then(Value::as_str))
        .collect::<HashSet<_>>();
    after
        .tasks
        .iter()
        .filter(|task| {
            is_done(task)
                && task
                    .get("parent_id")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                && task
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| !was_done.contains(id))
        })
        .count() as u64
}

/// Adds the top-level tasks this write finished, whoever wrote it. A write that
/// takes reminders (`every`) and reaches the count restarts it and returns it.
/// Archiving or deleting finished tasks leaves the count alone.
pub(super) fn count_finished_tasks(
    before: &ContextDoc,
    document: &mut ContextDoc,
    every: Option<u64>,
) -> Option<u64> {
    let previous = document
        .meta
        .get(FINISHED_SINCE_REVIEW)
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let count = previous + newly_finished_tasks(before, document);
    let due = every.is_some_and(|every| count >= every);
    let next = if due { 0 } else { count };
    if next != previous {
        document
            .meta
            .insert(FINISHED_SINCE_REVIEW.into(), Value::from(next));
    }
    due.then_some(count)
}

pub fn apply_all(
    document: &mut ContextDoc,
    operations: &[Map<String, Value>],
    by: &str,
    mut authorize: impl FnMut(&ContextDoc, &Map<String, Value>) -> io::Result<()>,
) -> io::Result<Vec<Value>> {
    let mut changes = Vec::with_capacity(operations.len());
    for (index, operation) in operations.iter().enumerate() {
        let name = operation.get("op").and_then(Value::as_str).unwrap_or("");
        authorize(document, operation)?;
        if name.starts_with("task.") {
            super::task_revision::check(&document.tasks, operation)?;
        }
        let tasks = name.starts_with("task.").then(|| document.tasks.clone());
        let mut change = json!({"index": index, "op": name, "detail": "applied"});
        if name == "task.create" {
            // The created task's id, or the existing task a replayed
            // `client_request_id` names, so the caller need not search for it.
            let created = super::task_apply::create(document, operation, by)?;
            change["task_id"] = Value::String(created.task_id);
            if created.replayed {
                change["replayed"] = Value::Bool(true);
            }
        } else {
            apply_one(document, name, operation, by)?;
        }
        if let Some(tasks) = tasks {
            super::task_revision::advance(&tasks, &mut document.tasks)?;
        }
        changes.push(change);
    }
    Ok(changes)
}

fn apply_one(
    document: &mut ContextDoc,
    name: &str,
    operation: &Map<String, Value>,
    by: &str,
) -> io::Result<()> {
    match name {
        "coordination.brief.update" => update_brief(document, operation, by),
        "task.update" => super::task_apply::update(document, operation),
        "task.claim" => super::task_apply::claim(document, operation, by),
        "task.release" => super::task_apply::release(document, operation, by),
        "task.move" => super::task_apply::move_task(document, operation),
        "task.restore" => super::task_apply::restore(document, operation),
        "task.delete" => super::task_apply::delete(document, operation),
        "agent_state.update" => super::agent_state_apply::update(document, operation),
        "agent_state.clear" => super::agent_state_apply::clear(document, operation),
        "meta.merge" => merge_meta(document, operation),
        _ => Err(io::Error::other(format!("unknown context op: {name}"))),
    }
}

fn update_brief(doc: &mut ContextDoc, op: &Map<String, Value>, by: &str) -> io::Result<()> {
    let brief = doc.coordination.entry("brief").or_insert_with(|| json!({}));
    let target = brief
        .as_object_mut()
        .ok_or_else(|| io::Error::other("invalid brief"))?;
    for key in [
        "objective",
        "current_focus",
        "constraints",
        "project_brief",
        "project_brief_stale",
    ] {
        if let Some(value) = op.get(key) {
            target.insert(key.into(), value.clone());
        }
    }
    for (key, fields) in ANCHORS {
        let Some(value) = op.get(key) else { continue };
        let anchors = anchors(key, fields, value)?;
        if anchors.is_empty() {
            target.remove(key);
        } else {
            target.insert(key.into(), Value::Array(anchors));
        }
    }
    target.insert("updated_by".into(), Value::String(by.into()));
    target.insert("updated_at".into(), Value::String(utc_now()));
    Ok(())
}

/// Each list and its entries' fields; the first two are required.
const ANCHORS: [(&str, &[&str]); 2] = [
    (
        "canonical_repos",
        &["name", "path_or_url", "branch", "note"],
    ),
    ("canonical_docs", &["label", "path_or_url", "note"]),
];
const MAX_ANCHORS: usize = 16;
const MAX_ANCHOR_CHARS: usize = 500;

/// The repositories or documents the team treats as authoritative. Every member reads them.
fn anchors(key: &str, fields: &[&str], value: &Value) -> io::Result<Vec<Value>> {
    let invalid = |reason: String| io::Error::new(io::ErrorKind::InvalidInput, reason);
    let items = value
        .as_array()
        .filter(|items| items.len() <= MAX_ANCHORS)
        .ok_or_else(|| invalid(format!("{key} must be a list of at most {MAX_ANCHORS}")))?;
    items
        .iter()
        .map(|item| {
            let item = item
                .as_object()
                .ok_or_else(|| invalid(format!("{key} entries must be objects")))?;
            let mut anchor = Map::new();
            for (field, value) in item {
                if !fields.contains(&field.as_str()) {
                    return Err(invalid(format!("{key} does not have the field {field}")));
                }
                let text = value
                    .as_str()
                    .map(str::trim)
                    .filter(|text| text.chars().count() <= MAX_ANCHOR_CHARS)
                    .ok_or_else(|| {
                        invalid(format!(
                            "{key}.{field} must be text of at most {MAX_ANCHOR_CHARS} characters"
                        ))
                    })?;
                if !text.is_empty() {
                    anchor.insert(field.clone(), Value::String(text.into()));
                }
            }
            for field in &fields[..2] {
                if !anchor.contains_key(*field) {
                    return Err(invalid(format!("{key} entries need {field}")));
                }
            }
            if has_password(anchor["path_or_url"].as_str().unwrap_or_default()) {
                return Err(invalid(format!(
                    "{key}.path_or_url must not contain a password or token"
                )));
            }
            Ok(Value::Object(anchor))
        })
        .collect()
}

/// `https://user:token@host` or `https://token@host`; `ssh://git@host` names no secret.
fn has_password(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.rsplit_once('@').is_some_and(|(user, _)| {
        user.contains(':') || scheme.to_ascii_lowercase().starts_with("http")
    })
}

fn merge_meta(doc: &mut ContextDoc, op: &Map<String, Value>) -> io::Result<()> {
    let data = op
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| io::Error::other("data is required"))?;
    if let Some(value) = data.get("project_status") {
        doc.meta.insert("project_status".into(), value.clone());
    }
    Ok(())
}
