//! Reading another member's tasks (§10). Tasks are not replicated: each lives on the
//! computer it was created on, so the member that holds it answers.
use super::*;
use cccc_core::context::{ContextStore, preview_text, project_task_dependencies};
use serde_json::{Map, Value, json};

const MAX_ROWS: usize = 100;
const TITLE_CHARS: usize = 200;
const OUTCOME_CHARS: usize = 1000;
const ITEM_CHARS: usize = 300;
const MAX_ITEMS: usize = 50;

#[derive(Debug, PartialEq, Eq)]
pub enum TaskReadError {
    /// The named sender is not another member of this Group.
    Sender(String),
    /// That member is offline, or its version does not answer yet.
    Unavailable,
    NotFound,
}

/// Later versions may add to it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Tasks {
    #[serde(default)]
    pub(super) tasks: Vec<Map<String, Value>>,
    /// Open tasks there, also those past the limit.
    #[serde(default)]
    pub(super) total: usize,
}

fn text<'a>(task: &'a Map<String, Value>, key: &str) -> &'a str {
    task.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// What other members see. Notes stay out: they may name local paths.
fn shared_view(task: &Map<String, Value>, full: bool) -> Map<String, Value> {
    let mut view = Map::new();
    for key in [
        "id",
        "status",
        "assignee",
        "waiting_on",
        "handoff_to",
        "parent_id",
        "priority",
        "claimed_by",
        "updated_at",
    ] {
        let value = text(task, key);
        if !value.is_empty() && value != "none" {
            view.insert(key.into(), json!(value));
        }
    }
    view.insert(
        "title".into(),
        json!(preview_text(text(task, "title"), TITLE_CHARS)),
    );
    if let Some(blocked) = task
        .get("open_blocked_by")
        .filter(|value| value.as_array().is_some_and(|ids| !ids.is_empty()))
    {
        view.insert("open_blocked_by".into(), blocked.clone());
    }
    let items = task.get("checklist").and_then(Value::as_array);
    if let Some(items) = items.filter(|items| !items.is_empty()) {
        let done = items.iter().filter(|item| item["status"] == "done").count();
        view.insert(
            "checklist_done".into(),
            json!(format!("{done}/{}", items.len())),
        );
        if full {
            let items = items.iter().take(MAX_ITEMS).map(|item| {
                let label = item["text"].as_str().unwrap_or_default();
                json!({"text": preview_text(label, ITEM_CHARS), "status": item["status"]})
            });
            view.insert("checklist".into(), items.collect());
        }
    }
    if full {
        let outcome = preview_text(text(task, "outcome"), OUTCOME_CHARS);
        if !outcome.is_empty() {
            view.insert("outcome".into(), json!(outcome));
        }
        if !text(task, "notes").trim().is_empty() {
            view.insert("has_notes".into(), json!(true));
        }
    }
    view
}

pub(super) fn serve(
    home: &HomeLayout,
    peer: &str,
    group_id: &str,
    task_id: Option<&str>,
) -> io::Result<Tasks> {
    let store = SharedGroupStore::new(home, group_id)?;
    active_member(&store, peer).ok_or_else(|| io::Error::other("not a member"))?;
    let mut tasks = ContextStore::new(home.clone())?
        .load(&store.local_id()?)?
        .tasks;
    project_task_dependencies(&mut tasks);
    if let Some(id) = task_id {
        let task = tasks.iter().find(|task| text(task, "id") == id);
        return Ok(Tasks {
            total: usize::from(task.is_some()),
            tasks: task
                .map(|task| shared_view(task, true))
                .into_iter()
                .collect(),
        });
    }
    tasks.retain(|task| !matches!(text(task, "status"), "done" | "archived"));
    tasks.sort_by(|left, right| text(right, "updated_at").cmp(text(left, "updated_at")));
    Ok(Tasks {
        total: tasks.len(),
        tasks: tasks
            .iter()
            .take(MAX_ROWS)
            .map(|task| shared_view(task, false))
            .collect(),
    })
}

/// The member whose computer holds what `sender` wrote: an agent ID, or `user:<handle>`.
fn holder(
    home: &HomeLayout,
    store: &SharedGroupStore,
    sender: &str,
) -> io::Result<Result<String, TaskReadError>> {
    let roster = store.roster()?;
    let cards = store.remote_agents()?.agents;
    let handle = match sender.strip_prefix("user:") {
        Some(handle) => Some(handle.to_owned()),
        None => cards.get(sender).map(|(member, _)| member.clone()),
    };
    let own = InstanceIdentity::load(home)?.public_key_b64;
    let member = handle
        .and_then(|handle| roster.member(&handle).cloned())
        .filter(|member| member.removed.is_none() && !roster.dissolved && member.key != own);
    Ok(member.map(|member| member.handle).ok_or_else(|| {
        let known = cards.keys().take(12).cloned().collect::<Vec<_>>();
        TaskReadError::Sender(known.join(", "))
    }))
}

/// One task by ID, or the open tasks, from the computer of the member who runs `sender`.
pub async fn read_tasks(
    home: &HomeLayout,
    group_id: &str,
    sender: &str,
    task_id: Option<&str>,
) -> Result<Value, TaskReadError> {
    let (root, local, name) = (home.clone(), group_id.to_owned(), sender.to_owned());
    let found = blocking(move || {
        let Some(store) = SharedGroupStore::for_local(&root, &local)? else {
            return Ok(Err(TaskReadError::Sender(String::new())));
        };
        let handle = match holder(&root, &store, &name)? {
            Ok(handle) => handle,
            Err(error) => return Ok(Err(error)),
        };
        let wire = store.wire_id().to_owned();
        let key = store.roster()?.member(&handle).map(|m| m.key.clone());
        let addresses = load_peers(&root, &wire).addresses.remove(&handle);
        Ok(Ok((wire, handle, key, addresses.unwrap_or_default())))
    })
    .await
    .map_err(|_| TaskReadError::Unavailable)??;
    let (wire, member, key, addresses) = found;
    let key = key
        .and_then(|key| key_bytes(&key))
        .ok_or(TaskReadError::Unavailable)?;
    let request = Request::Tasks {
        group_id: wire,
        task_id: task_id.map(str::to_owned),
    };
    let Ok(Response::Tasks { tasks: answer }) = call(home, key, &addresses, &request).await else {
        return Err(TaskReadError::Unavailable);
    };
    let mut result = json!({"member": member, "read_only": true});
    if let Some(id) = task_id {
        let task = answer.tasks.into_iter().find(|task| text(task, "id") == id);
        result["task"] = Value::Object(task.ok_or(TaskReadError::NotFound)?);
    } else {
        result["total"] = json!(answer.total);
        result["tasks"] = json!(answer.tasks);
    }
    Ok(result)
}
