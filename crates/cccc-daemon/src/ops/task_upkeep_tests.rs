use super::*;
use cccc_contracts::{Actor, ActorRuntime};

fn sync(contexts: &ContextStore, group_id: &str, operations: &[Value]) {
    let operations = operations
        .iter()
        .map(|operation| operation.as_object().cloned().expect("operation"))
        .collect::<Vec<_>>();
    contexts
        .sync(group_id, &operations, None, "worker", false)
        .expect("sync");
}

/// One board through its rests: what waits for the user stays, idle work goes back unclaimed
/// and the foreman hears of it once, finished work leaves once nothing above it is open.
#[test]
fn a_board_left_alone_ends_with_only_what_is_really_open() {
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path()).expect("layout");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("Release", "").expect("group");
    for id in ["lead", "worker"] {
        let mut actor = Actor::new(id);
        actor.runtime = ActorRuntime::WebModel;
        group.actors.push(actor);
    }
    store.save(&group).expect("save");
    let group_id = group.group_id.clone();
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let task = |title: &str, status: &str, more: Value| {
        let mut task = json!({"op":"task.create", "title":title, "status":status});
        task.as_object_mut()
            .expect("task")
            .extend(more.as_object().expect("fields").clone());
        task
    };
    sync(
        &contexts,
        &group_id,
        &[
            task("idle", "active", json!({})),
            task("user", "active", json!({"waiting_on":"user"})),
            task("outside", "active", json!({"waiting_on":"external"})),
            task("finished", "done", json!({})),
            task("step", "done", json!({"parent_id":"T002"})),
            json!({"op":"task.claim", "task_id":"T001"}),
        ],
    );
    let now = Utc::now();
    let statuses = || {
        contexts
            .load(&group_id)
            .expect("board")
            .tasks
            .iter()
            .map(|task| text(task, "status").to_owned())
            .collect::<Vec<_>>()
    };
    let notices = || {
        let path = store.ledger_path(&group_id).expect("path");
        ledger::tail_filtered(&path, 50, Some("system.notify"))
            .expect("ledger")
            .0
    };
    let before = statuses();

    tidy(&home, &group_id, now + Duration::days(6)).expect("tidy");
    assert_eq!(statuses(), before);
    // The Group is stopped: only finished work moves.
    tidy(&home, &group_id, now + Duration::days(15)).expect("tidy");
    assert_eq!(
        statuses(),
        ["active", "active", "active", "archived", "done"]
    );

    group.running = true;
    store.save(&group).expect("save");
    for _ in 0..2 {
        tidy(&home, &group_id, now + Duration::days(8)).expect("tidy");
    }
    assert_eq!(
        statuses(),
        ["planned", "active", "active", "archived", "done"]
    );
    let board = contexts.load(&group_id).expect("board");
    assert!(board.tasks[0].get("claimed_by").is_none());
    let told = notices();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].data["to"], json!(["lead"]));
    assert_eq!(told[0].data["context"]["task_ids"], json!(["T001"]));
}

#[test]
fn progress_below_a_task_keeps_it_under_way() {
    let now = Utc::now();
    let task = |id: &str, parent: &str, days: i64| {
        json!({
            "id":id, "parent_id":parent, "status":"active",
            "updated_at":(now - Duration::days(days)).to_rfc3339(),
        })
        .as_object()
        .cloned()
        .expect("task")
    };
    let tasks = [task("T1", "", 30), task("T2", "T1", 1), task("T3", "T1", 9)];
    assert_eq!(plan(&tasks, true, now).planned, ["T3"]);
}
