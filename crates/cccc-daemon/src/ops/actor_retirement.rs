//! After an Actor's removal commits, pass its open tasks to the foreman, clear its working
//! state, and close its open local reply requests. Log any cleanup failures.

use cccc_contracts::Event;
use cccc_core::context::ContextStore;
use cccc_core::{GroupStore, HomeLayout, actors, ledger};
use serde_json::{Map, Value, json};

/// Settles everything the removed Actor left open. `by` is who removed it.
pub(super) fn settle(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    by: &str,
) -> (usize, usize) {
    if let Err(error) = retire_actor_context(home, group_id, actor_id, by) {
        tracing::warn!(%error, %group_id, %actor_id, "post-commit Actor context cleanup failed");
    }
    retire_actor_requests(home, group_id, actor_id)
}

/// The removal has committed. Keep closing other requests after a write failure.
fn retire_actor_requests(home: &HomeLayout, group_id: &str, actor_id: &str) -> (usize, usize) {
    let source_ids = match super::messaging_status::open_local_requests_by_actor(
        home, group_id, actor_id,
    ) {
        Ok(ids) => ids,
        Err(error) => {
            tracing::warn!(error = %error.message, %group_id, %actor_id, "could not find removed Actor's open requests");
            return (0, 1);
        }
    };
    let mut closed = 0;
    let mut failed = 0;
    for source_event_id in source_ids {
        match super::messaging::append_local_reply_request_cancel(
            home,
            group_id,
            &source_event_id,
            "system",
            Some(actor_id),
        ) {
            Ok(_) => closed += 1,
            Err(error) => {
                failed += 1;
                tracing::warn!(error = %error.message, %group_id, %actor_id, %source_event_id, "could not close removed Actor's request");
            }
        }
    }
    (closed, failed)
}

/// Pass on open tasks and retire other references and working state belonging to a removed Actor.
/// One `context.sync` event records the cleanup.
fn retire_actor_context(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    by: &str,
) -> std::io::Result<()> {
    let contexts = ContextStore::new(home.clone())?;
    // Work nobody answers for is work nobody finishes. Without a foreman it stays unassigned.
    let heir = GroupStore::new(home.clone())?
        .load(group_id)
        .ok()
        .and_then(|group| Some(actors::unique_available_foreman(&group).ok()?.id.clone()))
        .filter(|foreman| foreman != actor_id);
    // The version check retries when the board changes between read and write.
    for _ in 0..3 {
        let document = contexts.load(group_id)?;
        let mut operations = Vec::new();
        for task in document.tasks.iter().filter(|task| {
            matches!(
                task.get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("planned"),
                "planned" | "active"
            )
        }) {
            let Some(task_id) = task.get("id").and_then(Value::as_str) else {
                continue;
            };
            if ["assignee", "handoff_to"]
                .iter()
                .any(|field| task.get(*field).and_then(Value::as_str) == Some(actor_id))
            {
                let mut operation = Map::from_iter([
                    ("op".into(), json!("task.update")),
                    ("task_id".into(), json!(task_id)),
                ]);
                for field in ["assignee", "handoff_to"] {
                    if task.get(field).and_then(Value::as_str) == Some(actor_id) {
                        let next = heir.as_ref().filter(|_| field == "assignee");
                        operation.insert(field.into(), json!(next));
                    }
                }
                operations.push(operation);
            }
            // A removed holder's claim ends with them, so the task can be
            // claimed again instead of staying locked to a gone Actor.
            if task.get("claimed_by").and_then(Value::as_str) == Some(actor_id) {
                operations.push(Map::from_iter([
                    ("op".into(), json!("task.release")),
                    ("task_id".into(), json!(task_id)),
                    ("force".into(), json!(true)),
                ]));
            }
        }
        if document.agent_states.contains_key(actor_id) {
            operations.push(Map::from_iter([
                ("op".into(), json!("agent_state.clear")),
                ("actor_id".into(), json!(actor_id)),
            ]));
        }
        if operations.is_empty() {
            return Ok(());
        }
        let version = contexts.version(&document)?;
        let result = match contexts.sync(group_id, &operations, Some(&version), by, false) {
            Ok(result) => result,
            Err(error) if error.to_string() == "version_conflict" => continue,
            Err(error) => return Err(error),
        };
        let mut event = Event::new("context.sync", group_id);
        event.by = by.to_owned();
        event.data = Map::from_iter([
            ("version".into(), json!(result.version)),
            ("changes".into(), json!(result.changes)),
        ]);
        return ledger::append(
            &GroupStore::new(home.clone())?.ledger_path(group_id)?,
            &event,
        );
    }
    Err(std::io::Error::other(
        "context kept changing during Actor retirement",
    ))
}
