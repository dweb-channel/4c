use super::context::sync;
use cccc_contracts::DaemonRequest;
use cccc_core::context::ContextStore;
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Value, json};

fn seeded() -> (tempfile::TempDir, HomeLayout, String) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("holders", "").expect("group");
    group.actors.push(cccc_contracts::Actor::new("foreman-1"));
    group.actors.push(cccc_contracts::Actor::new("peer-1"));
    store.save(&group).expect("save group");
    (temp, home, group.group_id)
}

fn sync_request(group_id: &str, ops: Value, by: &str) -> DaemonRequest {
    DaemonRequest {
        v: 1,
        op: "context_sync".into(),
        args: json!({"group_id":group_id,"ops":ops,"by":by})
            .as_object()
            .cloned()
            .expect("args"),
    }
}

fn create_op(extra: Value) -> Value {
    let mut op = json!({"op":"task.create","title":"holder test"});
    if let Some(fields) = extra.as_object() {
        for (key, value) in fields {
            op[key] = value.clone();
        }
    }
    op
}

#[test]
fn task_write_receipts_return_each_targets_final_committed_revision() {
    let (_temp, home, group_id) = seeded();
    let write = |operations| {
        sync(&home, &sync_request(&group_id, operations, "user")).expect("context write")
    };
    let create = create_op(json!({"client_request_id":"receipt-fixture"}));
    let created = write(json!([create.clone()]));
    let task_id = created["changes"][0]["task_id"]
        .as_str()
        .expect("created task");
    assert_eq!(created["task_revisions"], json!({(task_id): 1}));

    let other = write(json!([create_op(json!({"title":"other planned task"}))]));
    let other_id = other["changes"][0]["task_id"].as_str().expect("other task");
    let updated = write(json!([
        {"op":"task.update","task_id":format!(" {task_id} "),"notes":"updated","if_task_rev":1},
        {"op":"task.move","task_id":task_id,"status":"active","if_task_rev":2},
    ]));
    assert_eq!(updated["task_revisions"], json!({(task_id): 3}));

    let mut preview = sync_request(
        &group_id,
        json!([{"op":"task.update","task_id":task_id,"notes":"dry run","if_task_rev":3}]),
        "user",
    );
    preview.args.insert("dry_run".into(), json!(true));
    let dry_run = sync(&home, &preview).expect("dry run");
    assert!(!dry_run.contains_key("task_revisions"));

    let unchanged = write(json!([
        {"op":"task.update","task_id":task_id,"notes":"updated","if_task_rev":3},
        {"op":"task.delete","task_id":other_id,"if_task_rev":1},
    ]));
    assert_eq!(unchanged["task_revisions"], json!({(task_id): 3}));

    let replayed = write(json!([create]));
    assert_eq!(replayed["changes"][0]["replayed"], true);
    assert_eq!(replayed["task_revisions"], json!({(task_id): 3}));

    let recorded = GroupStore::new(home.clone()).expect("store");
    let ledger_path = recorded.ledger_path(&group_id).expect("ledger path");
    let events = cccc_core::ledger::read_all(&ledger_path).expect("ledger");
    assert!(events.iter().any(|event| event.kind == "context.sync"));
    assert!(
        events
            .iter()
            .all(|event| !event.data.contains_key("task_revisions"))
    );
}

#[test]
fn rule_notice_distinguishes_an_empty_field_from_clearing_rules() {
    let (_temp, home, group_id) = seeded();
    let actor = cccc_contracts::Actor::new("peer-1");
    let notice = || super::team_rules::check(&home, &group_id, &actor, "session");
    let write = |constraints: Value| {
        let request = sync_request(
            &group_id,
            json!([{"op":"coordination.brief.update","objective":"A goal","constraints":constraints}]),
            "user",
        );
        sync(&home, &request).expect("save brief");
    };

    assert!(notice().is_none(), "record the initial empty rules");
    write(json!([]));
    let stored = ContextStore::new(home.clone())
        .expect("context store")
        .load(&group_id)
        .expect("committed brief");
    assert_eq!(stored.coordination["brief"]["constraints"], json!([]));
    assert!(notice().is_none(), "the rules were empty before the save");

    write(json!(["Rule A"]));
    notice().expect("new rule produces a notice").delivered();
    write(json!([]));
    notice()
        .expect("clearing a rule produces a notice")
        .delivered();
    assert!(notice().is_none());
}

#[test]
fn a_brief_names_the_canonical_repositories_and_documents() {
    let (_temp, home, group_id) = seeded();
    let write = |fields: Value| {
        let mut operation = json!({"op":"coordination.brief.update"});
        operation
            .as_object_mut()
            .expect("operation")
            .extend(fields.as_object().expect("fields").clone());
        sync(&home, &sync_request(&group_id, json!([operation]), "user"))
    };
    let brief = || {
        ContextStore::new(home.clone())
            .expect("context store")
            .load(&group_id)
            .expect("context")
            .coordination["brief"]
            .clone()
    };
    let repo = json!({"name":"api","path_or_url":"ssh://git@example.invalid/api","branch":"main"});
    let doc = json!({"label":"Contract","path_or_url":"docs/api.md","note":"v2"});
    write(json!({"canonical_repos":[repo],"canonical_docs":[doc]})).expect("anchors");
    write(json!({"objective":"Ship"})).expect("other fields");
    assert_eq!(brief()["canonical_repos"], json!([repo]));
    assert_eq!(brief()["canonical_docs"], json!([doc]));
    for wrong in [
        json!("docs"),
        json!([{"label":"No path"}]),
        json!([{"label":"x","path_or_url":"y","branch":"main"}]),
        json!([{"label":"x","path_or_url":"https://token@example.invalid/x"}]),
        json!([{"label":"x","path_or_url":"ssh://me:secret@example.invalid/x"}]),
    ] {
        assert!(write(json!({"canonical_docs":wrong})).is_err(), "{wrong}");
    }
    assert_eq!(brief()["canonical_docs"], json!([doc]));
    write(json!({"canonical_docs":[]})).expect("clear");
    assert!(brief().get("canonical_docs").is_none());
}

#[test]
fn rule_notice_tracks_committed_constraints() {
    let (_temp, home, group_id) = seeded();
    let update = |rule: &str| json!({"op":"coordination.brief.update","constraints":[rule]});
    let write = |operations| {
        sync(&home, &sync_request(&group_id, operations, "user")).expect("context write")
    };
    let actor = cccc_contracts::Actor::new("peer-1");
    let notice = || super::team_rules::check(&home, &group_id, &actor, "session");
    write(json!([update("Rule A")]));
    assert!(notice().is_none());

    write(
        json!([{"op":"coordination.brief.update","objective":"New objective"}, update("Rule A")]),
    );
    assert!(notice().is_none());
    write(json!([update("Rule B"), update("Rule A")]));
    assert!(notice().is_none(), "only the committed list matters");

    let mut preview = sync_request(&group_id, json!([update("Rule B")]), "user");
    preview.args.insert("dry_run".into(), json!(true));
    sync(&home, &preview).expect("dry run");
    assert!(notice().is_none());

    let rejected = sync_request(
        &group_id,
        json!([update("Rule B"), {"op":"unknown"}]),
        "user",
    );
    assert!(sync(&home, &rejected).is_err());
    assert!(notice().is_none());

    write(json!([update("Rule B")]));
    notice()
        .expect("the committed change is pending")
        .delivered();
    assert!(notice().is_none());

    let ledger = GroupStore::new(home.clone())
        .expect("store")
        .ledger_path(&group_id)
        .expect("ledger path");
    std::fs::remove_file(&ledger).expect("remove fixture ledger");
    std::fs::create_dir(&ledger).expect("block ledger append");
    let cannot_append = sync_request(&group_id, json!([update("Rule C")]), "user");
    assert!(sync(&home, &cannot_append).is_err());
    assert_eq!(
        ContextStore::new(home.clone())
            .expect("context store")
            .load(&group_id)
            .expect("committed context")
            .coordination["brief"]["constraints"],
        json!(["Rule C"])
    );
    assert!(
        notice().is_some(),
        "the committed rule changed before the append failed"
    );
}

#[test]
fn task_create_validates_holders_against_the_same_group_roster() {
    let (_temp, home, group_id) = seeded();
    let create = |fields| {
        sync(
            &home,
            &sync_request(&group_id, json!([create_op(fields)]), "user"),
        )
    };

    for assignee in [json!("peer-1"), json!("user"), Value::Null, json!("")] {
        let result = create(json!({"assignee":assignee}));
        assert!(result.is_ok(), "assignee {assignee}: {result:?}");
    }

    let refused = |fields: Value| {
        let error = create(fields.clone()).expect_err("invalid task holder");
        assert_eq!(error.code, "invalid_args", "{fields}");
        error.message
    };
    let unknown = refused(json!({"assignee":"not-a-member"}));
    assert!(!unknown.contains("not-a-member"), "{unknown}");
    for valid in ["foreman-1", "peer-1", "user"] {
        assert!(unknown.contains(valid), "{unknown}");
    }
    refused(json!({"handoff_to":"ghost"}));
    let numeric = refused(json!({"assignee":42}));
    assert!(
        numeric.contains("valid: foreman-1, peer-1, user"),
        "{numeric}"
    );
}

fn seed_legacy_task(home: &HomeLayout, group_id: &str) -> String {
    // A legacy ledger may already hold assignees nobody validates; writes happened
    // before the rule. Seed one through the core store, which carries no membership rule.
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let ops = vec![
        json!({"op":"task.create","title":"legacy","assignee":"gone-member"})
            .as_object()
            .cloned()
            .expect("op"),
    ];
    let result = contexts
        .sync(group_id, &ops, None, "user", false)
        .expect("seed legacy");
    result.context.tasks[0]["id"]
        .as_str()
        .expect("id")
        .to_owned()
}

#[test]
fn legacy_holder_can_be_roundtripped_or_corrected_but_not_replaced_by_another_unknown_member() {
    let (_temp, home, group_id) = seeded();
    let task_id = seed_legacy_task(&home, &group_id);
    let update = |fields: Value| {
        let mut op = json!({"op":"task.update","task_id":task_id});
        op.as_object_mut()
            .expect("task operation")
            .extend(fields.as_object().expect("fields").clone());
        sync(&home, &sync_request(&group_id, json!([op]), "user"))
    };

    update(json!({"title":"renamed","assignee":"gone-member"})).expect("round-trip legacy holder");
    let error = update(json!({"assignee":"other-ghost"})).expect_err("new unknown holder");
    assert_eq!(error.code, "invalid_args");
    for assignee in ["", "peer-1"] {
        let result = update(json!({"assignee":assignee}));
        assert!(
            result.is_ok(),
            "correcting legacy holder to {assignee:?}: {result:?}"
        );
    }
}

#[test]
fn peer_rules_are_unchanged() {
    let (_temp, home, group_id) = seeded();
    // A peer may still not create a task assigned to somebody else, and the
    // permission error must win over the membership error.
    let error = sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(json!({"assignee":"foreman-1"}))]),
            "peer-1",
        ),
    )
    .expect_err("peer assigning to another member must fail");
    assert_eq!(error.code, "permission_denied");
    // A peer assigning to itself passes both rules.
    let result = sync(
        &home,
        &sync_request(
            &group_id,
            json!([create_op(json!({"assignee":"peer-1"}))]),
            "peer-1",
        ),
    );
    assert!(result.is_ok(), "peer self-assignment must pass: {result:?}");
}

fn task_op(home: &HomeLayout, group_id: &str, op: Value, by: &str) -> crate::dispatch::OpResult {
    sync(home, &sync_request(group_id, json!([op]), by))
}

fn claimed_by(home: &HomeLayout, group_id: &str, task_id: &str) -> Option<String> {
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let document = contexts.load(group_id).expect("load");
    document
        .tasks
        .iter()
        .find(|task| task.get("id").and_then(Value::as_str) == Some(task_id))
        .and_then(|task| task.get("claimed_by"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[test]
fn peer_claim_permission_branches() {
    let (_temp, home, group_id) = seeded();
    // A peer claiming its own assigned task passes.
    task_op(
        &home,
        &group_id,
        create_op(json!({"assignee":"peer-1"})),
        "user",
    )
    .expect("create assigned task");
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let task_id = contexts.load(&group_id).expect("load").tasks[0]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    task_op(
        &home,
        &group_id,
        json!({"op":"task.claim","task_id":task_id}),
        "peer-1",
    )
    .expect("peer claims its own task");
    assert_eq!(
        claimed_by(&home, &group_id, &task_id).as_deref(),
        Some("peer-1")
    );

    // Force on one's own claim is a normal release, not a refusal.
    task_op(
        &home,
        &group_id,
        json!({"op":"task.release","task_id":task_id,"force":true}),
        "peer-1",
    )
    .expect("peer force-releases its own claim");
    assert_eq!(claimed_by(&home, &group_id, &task_id), None);

    // Another actor's claim blocks the peer, naming the holder.
    task_op(
        &home,
        &group_id,
        json!({"op":"task.claim","task_id":task_id}),
        "user",
    )
    .expect("user claims");
    let error = task_op(
        &home,
        &group_id,
        json!({"op":"task.claim","task_id":task_id}),
        "peer-1",
    )
    .expect_err("peer blocked by another actor's claim");
    assert!(error.message.contains("user"), "{}", error.message);

    // A peer may not force-release another actor's claim; the foreman may.
    let error = task_op(
        &home,
        &group_id,
        json!({"op":"task.release","task_id":task_id,"force":true}),
        "peer-1",
    )
    .expect_err("peer force-release must fail");
    assert_eq!(error.code, "permission_denied");
    assert_eq!(
        claimed_by(&home, &group_id, &task_id).as_deref(),
        Some("user")
    );
    task_op(
        &home,
        &group_id,
        json!({"op":"task.release","task_id":task_id,"force":true}),
        "foreman-1",
    )
    .expect("foreman force-releases");
    assert_eq!(claimed_by(&home, &group_id, &task_id), None);
}

#[test]
fn removing_an_actor_clears_their_claims() {
    let (_temp, home, group_id) = seeded();
    task_op(&home, &group_id, create_op(json!({})), "user").expect("create task");
    let contexts = ContextStore::new(home.clone()).expect("contexts");
    let task_id = contexts.load(&group_id).expect("load").tasks[0]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    task_op(
        &home,
        &group_id,
        json!({"op":"task.claim","task_id":task_id}),
        "peer-1",
    )
    .expect("peer claims unowned task");
    assert_eq!(
        claimed_by(&home, &group_id, &task_id).as_deref(),
        Some("peer-1")
    );

    super::actor_retirement::settle(&home, &group_id, "peer-1", "user");
    assert_eq!(claimed_by(&home, &group_id, &task_id), None);
    // The claim had made the peer responsible; now the foreman is.
    let tasks = contexts.load(&group_id).expect("load").tasks;
    assert_eq!(tasks[0]["assignee"], "foreman-1");
}
