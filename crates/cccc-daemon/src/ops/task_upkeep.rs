//! The `task_upkeep` automation action keeps a Group's task board to what is really going on:
//! work under way that nobody touched for a week goes back to planned, and work done two weeks
//! ago is archived. Both can be undone from the board. What waits for the user or for someone
//! outside the Group stays where it is.
use super::chet_proactive::{listening_foreman, parse, text, title};
use cccc_contracts::{Event, GroupState};
use cccc_core::context::ContextStore;
use cccc_core::{GroupStore, HomeLayout, ledger};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::io;

const IDLE_DAYS: i64 = 7;
const KEPT_DONE_DAYS: i64 = 14;
/// Tasks changed in one write; an old board may have hundreds to archive.
const BATCH: usize = 100;
const NAMED: usize = 10;

type Task = Map<String, Value>;

#[derive(Debug, Default, PartialEq, Eq)]
struct Plan {
    planned: Vec<String>,
    archived: Vec<String>,
}

/// When a task or anything under it was last touched, by task ID.
fn last_touched(tasks: &[Task]) -> HashMap<&str, DateTime<Utc>> {
    let parents = tasks
        .iter()
        .map(|task| (text(task, "id"), text(task, "parent_id")))
        .collect::<HashMap<_, _>>();
    let mut latest = HashMap::new();
    for task in tasks {
        let Some(at) = parse(text(task, "updated_at")) else {
            continue;
        };
        let mut id = text(task, "id");
        let mut seen = HashSet::new();
        while !id.is_empty() && seen.insert(id) {
            let known = latest.entry(id).or_insert(at);
            *known = at.max(*known);
            id = parents.get(id).copied().unwrap_or_default();
        }
    }
    latest
}

fn plan(tasks: &[Task], return_idle: bool, now: DateTime<Utc>) -> Plan {
    let touched = last_touched(tasks);
    let open = |task: &&Task| !matches!(text(task, "status"), "done" | "archived");
    let open_ids = tasks
        .iter()
        .filter(open)
        .map(|task| text(task, "id"))
        .collect::<HashSet<_>>();
    let open_parents = tasks
        .iter()
        .filter(open)
        .map(|task| text(task, "parent_id"))
        .collect::<HashSet<_>>();
    let mut plan = Plan::default();
    for task in tasks {
        let id = text(task, "id");
        let Some(quiet) = touched.get(id).map(|at| now - *at) else {
            continue;
        };
        match text(task, "status") {
            "active"
                if return_idle
                    && quiet >= Duration::days(IDLE_DAYS)
                    && !matches!(text(task, "waiting_on"), "user" | "external") =>
            {
                plan.planned.push(id.to_owned());
            }
            // The finished steps of open work still tell how far it got.
            "done"
                if quiet >= Duration::days(KEPT_DONE_DAYS)
                    && !open_ids.contains(text(task, "parent_id"))
                    && !open_parents.contains(id) =>
            {
                plan.archived.push(id.to_owned());
            }
            _ => {}
        }
    }
    plan
}

fn operations(plan: &Plan) -> Vec<Task> {
    let operation = |value: Value| value.as_object().cloned().expect("task operation");
    let moved = |id: &String, status: &str| {
        operation(json!({"op":"task.move", "task_id":id, "status":status}))
    };
    plan.planned
        .iter()
        .flat_map(|id| {
            // Whoever picks it up next must be able to claim it.
            [
                operation(json!({"op":"task.release", "task_id":id, "force":true})),
                moved(id, "planned"),
            ]
        })
        .chain(plan.archived.iter().map(|id| moved(id, "archived")))
        .collect()
}

/// Tidy one Group, under its write permit. Returns the notice about the work put back, which
/// the caller has yet to deliver.
pub(super) fn tidy(
    home: &HomeLayout,
    group_id: &str,
    now: DateTime<Utc>,
) -> io::Result<Option<Event>> {
    let store = GroupStore::new(home.clone())?;
    let contexts = ContextStore::new(home.clone())?;
    let group = store.load(group_id)?;
    // Work in a Group the user stopped rests because of the user.
    let return_idle = group.running && matches!(group.state, GroupState::Active | GroupState::Idle);
    let mut returned = Vec::new();
    let mut conflicts = 0;
    loop {
        let document = contexts.load(group_id)?;
        let mut next = plan(&document.tasks, return_idle, now);
        next.planned.truncate(BATCH);
        next.archived.truncate(BATCH);
        if next == Plan::default() {
            break;
        }
        let version = contexts.version(&document)?;
        let result = match contexts.sync(
            group_id,
            &operations(&next),
            Some(&version),
            "system",
            false,
        ) {
            Ok(result) => result,
            Err(error) if error.to_string() == "version_conflict" && conflicts < 3 => {
                conflicts += 1;
                continue;
            }
            Err(error) => return Err(error),
        };
        let mut event = Event::new("context.sync", group_id);
        event.by = "system".into();
        event.data = Map::from_iter([
            ("version".into(), json!(result.version)),
            ("changes".into(), json!(result.changes)),
        ]);
        ledger::append(&store.ledger_path(group_id)?, &event)?;
        returned.extend(
            document
                .tasks
                .into_iter()
                .filter(|task| next.planned.iter().any(|id| id == text(task, "id"))),
        );
    }
    if returned.is_empty() {
        return Ok(None);
    }
    let Some(foreman) = listening_foreman(home, &group) else {
        return Ok(None);
    };
    let mut message =
        format!("Nobody updated these tasks for {IDLE_DAYS} days, so they went back to planned:");
    for task in returned.iter().take(NAMED) {
        message.push_str(&format!("\n- {} {}", text(task, "id"), title(task)));
    }
    if returned.len() > NAMED {
        message.push_str(&format!("\n- and {} more", returned.len() - NAMED));
    }
    message.push_str(
        "\nMark finished work as done. Move a task back to active only when someone is working \
         on it now. This notice approves nothing and adds no new work.",
    );
    let data = json!({
        "kind":"info", "title":"Idle tasks went back to planned", "message":message,
        "to":[foreman.id], "target_actor_id":foreman.id, "im_visibility":"internal",
        "context":{
            "kind":"task_upkeep",
            "task_ids":returned.iter().map(|task| text(task, "id")).collect::<Vec<_>>(),
        },
    });
    let data = data.as_object().cloned().expect("upkeep notice");
    super::messaging::append(home, group_id, "system.notify", "system", data)
        .map(Some)
        .map_err(|error| io::Error::other(error.message))
}

#[cfg(test)]
#[path = "task_upkeep_tests.rs"]
mod tests;
