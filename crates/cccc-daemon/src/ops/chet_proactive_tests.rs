use super::*;

const ON: Settings = Settings {
    enabled: true,
    interval_minutes: 15,
    max_nudges: 2,
};

fn task(member: Member, moved_at: DateTime<Utc>) -> Task {
    Task {
        id: "T1".into(),
        title: "Ship".into(),
        revision: 1,
        done: false,
        assignee: "worker".into(),
        started: true,
        worker: Some((member, moved_at)),
        touched: Some(moved_at),
        waits: Waits::No,
    }
}

/// Check every 15 minutes for `hours`; what was asked and what went to the user.
fn watch(task: &Task, start: DateTime<Utc>, hours: i64) -> (usize, usize) {
    let mut memory = GroupMemory::default();
    let mut counts = (0, 0);
    for check in 1..=hours * 4 {
        let now = start + Duration::minutes(15 * check);
        let (next, found) = judge(std::slice::from_ref(task), Some(&memory), true, ON, now);
        counts.0 += found.ask.len();
        counts.1 += found.escalate.len();
        memory = next;
    }
    counts
}

#[test]
fn reminders_stop_at_the_limit_and_then_reach_the_user_once() {
    let start = Utc::now();
    assert_eq!(watch(&task(Member::Quiet, start), start, 12), (2, 1));
    assert_eq!(watch(&task(Member::Stopped, start), start, 12), (2, 1));
    // Only a person can answer a prompt, so the foreman is not asked.
    let waiting = task(Member::WaitingForPerson, start);
    assert_eq!(watch(&waiting, start, 12), (0, 1));
    // Work under way, work held up elsewhere and work left behind long ago stay quiet.
    assert_eq!(watch(&task(Member::Working, start), start, 12), (0, 0));
    let held = Task {
        worker: None,
        ..task(Member::Quiet, start)
    };
    assert_eq!(watch(&held, start, 12), (0, 0));
    let old = task(Member::Quiet, start - Duration::days(3));
    assert_eq!(watch(&old, start, 12), (0, 0));
}

#[test]
fn a_reported_task_is_followed_up_again_once_the_reason_went_away_or_changed() {
    let start = Utc::now();
    let mut memory = GroupMemory::default();
    let mut check = |member: Member, minutes: i64| {
        let now = start + Duration::minutes(minutes);
        let (next, found) = judge(&[task(member, start)], Some(&memory), true, ON, now);
        memory = next;
        (found.ask.len(), found.escalate.len())
    };
    // The user is told about the prompt once and answers it; then the member stops.
    assert_eq!(check(Member::WaitingForPerson, 15), (0, 1));
    assert_eq!(check(Member::WaitingForPerson, 30), (0, 0));
    assert_eq!(check(Member::Working, 45), (0, 0));
    assert_eq!(check(Member::Quiet, 60), (1, 0));
    assert_eq!(check(Member::Quiet, 90), (1, 0));
    assert_eq!(check(Member::Quiet, 120), (0, 1));
    assert_eq!(check(Member::Quiet, 150), (0, 0));
    // Another reason without a pause, then the first one again after work went on.
    assert_eq!(check(Member::WaitingForPerson, 165), (0, 1));
    assert_eq!(check(Member::Working, 180), (0, 0));
    assert_eq!(check(Member::WaitingForPerson, 195), (0, 1));
}

#[test]
fn assigned_work_nobody_began_is_followed_up_only_while_the_member_is_free() {
    let start = Utc::now();
    let planned = |member, moved_at| Task {
        started: false,
        ..task(member, moved_at)
    };
    assert_eq!(watch(&planned(Member::Quiet, start), start, 12), (2, 1));
    for member in [Member::Working, Member::Stopped, Member::WaitingForPerson] {
        assert_eq!(watch(&planned(member, start), start, 12), (0, 0));
    }

    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path()).expect("layout");
    let mut group = GroupStore::new(home.clone())
        .expect("store")
        .create("Release", "")
        .expect("group");
    for id in ["worker", "busy"] {
        let mut actor = cccc_contracts::Actor::new(id);
        actor.runtime = ActorRuntime::WebModel;
        group.actors.push(actor);
    }
    let create = |title: &str, status: &str, assignee: &str, more: Value| {
        let mut operation = json!({
            "op":"task.create", "title":title, "status":status, "assignee":assignee,
        });
        let operation = operation.as_object_mut().expect("task");
        operation.extend(more.as_object().expect("fields").clone());
        operation.clone()
    };
    let operations = [
        create("late", "planned", "worker", json!({"waiting_on":"actor"})),
        create("nobody", "planned", "", json!({})),
        create(
            "blocked",
            "planned",
            "worker",
            json!({"blocked_by":["T001"]}),
        ),
        create("user", "planned", "worker", json!({"waiting_on":"user"})),
        create("doing", "active", "busy", json!({})),
        create("queued", "planned", "busy", json!({})),
    ];
    ContextStore::new(home.clone())
        .expect("context")
        .sync(&group.group_id, &operations, None, "user", false)
        .expect("tasks");
    // Talking about other work a day later does not make the planned task new again.
    let mut said = cccc_contracts::Event::new("chat.message", &group.group_id);
    said.by = "worker".into();
    said.ts = (start + Duration::hours(24)).to_rfc3339();
    let path = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(&group.group_id)
        .expect("path");
    ledger::append(&path, &said).expect("message");

    let tasks = read_tasks(&home, &group).expect("tasks");
    let asked = |after: Duration| {
        let memory = GroupMemory::default();
        let (_, found) = judge(&tasks, Some(&memory), true, ON, Utc::now() + after);
        found
            .ask
            .into_iter()
            .map(|(task, kind)| (task.title, kind))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        asked(Duration::minutes(40)),
        [
            ("late".to_owned(), ItemKind::NotStarted),
            ("doing".to_owned(), ItemKind::NoProgress),
        ]
    );
    assert!(asked(Duration::hours(25)).is_empty());
}

#[test]
fn forgotten_work_and_what_waits_for_the_user_come_up_once_a_day() {
    let start = Utc::now();
    let old = |id: &str, days: i64| Task {
        id: id.into(),
        worker: None,
        ..task(Member::Quiet, start - Duration::days(days))
    };
    let mut tasks = (1..=6)
        .map(|n| old(&format!("T{n}"), 7 + n))
        .collect::<Vec<_>>();
    tasks.push(old("recent", 6));
    tasks.push(Task {
        started: false,
        ..old("planned", 30)
    });
    for (id, waits, days) in [
        ("external", Waits::External, 30),
        ("shown", Waits::User, 1),
        ("shown earlier", Waits::User, 20),
    ] {
        tasks.push(Task {
            waits,
            ..old(id, days)
        });
    }
    let mut memory = GroupMemory::default();
    let mut check = |hours: i64, foreman: bool| {
        let now = start + Duration::hours(hours);
        let (next, found) = judge(&tasks, Some(&memory), foreman, ON, now);
        memory = next;
        assert!(found.escalate.is_empty());
        let ids = |tasks: Vec<Task>| tasks.into_iter().map(|task| task.id).collect::<Vec<_>>();
        assert!(
            found
                .ask
                .iter()
                .all(|(_, kind)| *kind == ItemKind::LeftBehind)
        );
        (
            ids(found.ask.into_iter().map(|(task, _)| task).collect()),
            ids(found.waiting),
        )
    };
    let nothing = (Vec::<String>::new(), Vec::<String>::new());
    let (asked, waiting) = check(0, true);
    // The oldest five first, and nothing that has a reason to rest.
    assert_eq!(asked, ["T6", "T5", "T4", "T3", "T2"]);
    assert_eq!(waiting, ["shown earlier", "shown"]);
    assert_eq!(check(23, true), nothing);
    assert_eq!(check(24, true).0.len(), 5);
    // A foreman that is not running is not asked; the user still hears.
    let (asked, waiting) = check(48, false);
    assert_eq!((asked.len(), waiting.len()), (0, 2));
}

#[test]
fn progress_starts_the_count_over_and_the_first_check_only_remembers() {
    let start = Utc::now();
    let first = task(Member::Quiet, start - Duration::hours(1));
    let done = Task {
        id: "T2".into(),
        done: true,
        ..first.clone()
    };
    let (memory, found) = judge(&[first.clone(), done.clone()], None, true, ON, start);
    assert!(found.done.is_empty() && found.ask.is_empty());

    let (memory, found) = judge(&[first.clone(), done], Some(&memory), true, ON, start);
    assert_eq!((found.done.len(), found.ask.len()), (0, 1));
    assert_eq!(memory.stalled["T1"].nudges, 1);

    let moved = Task {
        revision: 2,
        worker: Some((Member::Quiet, start)),
        ..first.clone()
    };
    let (memory, _) = judge(&[moved], Some(&memory), true, ON, start);
    assert!(memory.stalled.is_empty());

    let finished = Task {
        done: true,
        ..first
    };
    let (_, found) = judge(&[finished], Some(&memory), true, ON, start);
    assert_eq!(found.done.len(), 1);
}

#[test]
fn a_check_asks_the_foreman_inside_the_group_and_only_while_it_is_on() {
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path()).expect("layout");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("Release", "").expect("group");
    group.running = true;
    for id in ["lead", "worker"] {
        let mut actor = cccc_contracts::Actor::new(id);
        actor.runtime = ActorRuntime::WebModel;
        group.actors.push(actor);
    }
    store.save(&group).expect("save");
    let group_id = group.group_id;
    let sync = |operation: Value| {
        let response = crate::dispatch::dispatch(
            &home,
            &cccc_contracts::DaemonRequest {
                v: 1,
                op: "context_sync".into(),
                args: json!({"group_id":group_id,"by":"user","ops":[operation]})
                    .as_object()
                    .expect("args")
                    .clone(),
            },
        );
        assert!(response.ok, "{response:?}");
    };
    sync(json!({"op":"task.create","title":"Ship","status":"active","assignee":"worker"}));
    let notices = || {
        ledger::read_all(&store.ledger_path(&group_id).expect("path"))
            .expect("ledger")
            .into_iter()
            .filter(|event| event.kind == "system.notify")
            .collect::<Vec<_>>()
    };
    let now = Utc::now();
    let later = now + Duration::hours(1);

    assert!(check(&home, later).expect("off").is_empty());
    proactive::save_settings(&home, ON).expect("on");
    assert!(check(&home, now).expect("first look").is_empty());
    let found = check(&home, later).expect("stalled");
    assert_eq!(found.len(), 1);
    assert!(check(&home, later).expect("not due").is_empty());

    proactive::save_settings(
        &home,
        Settings {
            enabled: false,
            ..ON
        },
    )
    .expect("pause");
    assert!(!ask(&home, &found[0]).expect("paused"));
    assert!(notices().is_empty());
    proactive::save_settings(&home, ON).expect("on");
    assert!(ask(&home, &found[0]).expect("asked"));
    assert!(!ask(&home, &found[0]).expect("asked once"));
    let sent = notices();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].data["to"], json!(["lead"]));
    assert_eq!(sent[0].data["im_visibility"], "internal");
    assert!(proactive::briefings(&home).expect("quiet").is_empty());
}
