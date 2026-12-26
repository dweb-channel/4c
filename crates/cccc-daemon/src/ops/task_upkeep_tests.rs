use super::*;
use cccc_contracts::{Actor, ActorRuntime};
use std::sync::atomic::AtomicBool;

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

/// The rule fires on its schedule, once per firing, and only where it is on.
#[test]
fn a_task_upkeep_rule_tidies_its_group_on_schedule() {
    use super::super::automation_runtime::tick_group;
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path()).expect("layout");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("Release", "").expect("group");
    let group_id = group.group_id;
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let task = json!({"op":"task.create", "title":"finished", "status":"done"});
    sync(&contexts, &group_id, &[task.clone(), task]);
    // Finished long ago, as the board on disk says.
    let tasks = store
        .group_dir(&group_id)
        .expect("dir")
        .join("context/tasks");
    let age = |id: &str| {
        let path = tasks.join(format!("{id}.yaml"));
        let text = std::fs::read_to_string(&path).expect("task");
        let aged = text
            .lines()
            .map(|line| {
                if line.starts_with("updated_at:") {
                    "updated_at: \"2020-01-01T00:00:00Z\""
                } else {
                    line
                }
            })
            .collect::<Vec<_>>();
        std::fs::write(&path, aged.join("\n") + "\n").expect("age");
    };
    let set_rule = |enabled: bool| {
        store
            .mutate(&group_id, |group| {
                group.automation = json!({"version":1, "rules":[{
                    "id":"tidy", "enabled":enabled, "to":["@foreman"],
                    "trigger":{"kind":"interval", "every_seconds":3600},
                    "action":{"kind":"task_upkeep"},
                }]})
                .as_object()
                .cloned()
                .expect("automation");
                Ok(())
            })
            .expect("rule");
        // The hour is up.
        cccc_core::automation::mark_rule_fired(&home, &group_id, "tidy", 0).expect("clock");
    };
    let status = |index: usize| {
        let board = contexts.load(&group_id).expect("board");
        text(&board.tasks[index], "status").to_owned()
    };
    let tick = || tick_group(&home, &group_id, false, &AtomicBool::new(false));

    age("T001");
    set_rule(false);
    tick();
    assert_eq!(status(0), "done");
    set_rule(true);
    tick();
    assert_eq!(status(0), "archived");
    // The clock moved on, so the next tick leaves the rest alone.
    age("T002");
    tick();
    assert_eq!(status(1), "done");
}
