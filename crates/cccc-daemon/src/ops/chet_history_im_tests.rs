//! T1054 A1/A4/A6/A7 at the history boundary: an IM private message is
//! registered durably once, kept as pending (never `not_started`) until it
//! is dispatched, and its reply delivery is recorded against it.
use super::*;
use cccc_contracts::chet::ImInput;

fn call(home: &HomeLayout, op: &str, args: Value) -> cccc_contracts::DaemonResponse {
    crate::dispatch::dispatch(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().expect("fixture object").clone(),
        },
    )
}

fn home() -> (tempfile::TempDir, HomeLayout) {
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path()).expect("home layout");
    home.initialize().expect("initialize");
    (temp, home)
}

fn input(group_id: &str, chat_id: &str, message_id: &str) -> ImInput {
    ImInput {
        platform: "dingtalk".into(),
        robot_code: "robot-1".into(),
        chat_id: chat_id.into(),
        message_id: message_id.into(),
        sender_id: "staff-owner".into(),
        sender_name: "Owner".into(),
        group_id: group_id.into(),
        text: "private question".into(),
        has_attachments: false,
        attachments: Vec::new(),
        attachments_failed: 0,
    }
}

fn register(home: &HomeLayout, input: &ImInput) -> cccc_contracts::DaemonResponse {
    call(
        home,
        "chet_history_im_input",
        json!({"by":"user","input":input}),
    )
}

fn records(home: &HomeLayout) -> Vec<Value> {
    let history = call(home, "chet_history_list", json!({"by":"user"}));
    assert!(history.ok, "{history:?}");
    history.result["records"]
        .as_array()
        .expect("records")
        .clone()
}

fn kinds(records: &[Value]) -> Vec<String> {
    records
        .iter()
        .map(|record| record["kind"].as_str().unwrap_or_default().to_owned())
        .collect()
}

// A1: the text lives in the im_input record, since no Group ledger has it.
#[test]
fn im_input_is_stored_with_its_text_and_source() {
    let (_temp, home) = home();
    let registered = register(&home, &input("g_a", "cid-private", "msg-1"));
    assert!(registered.ok, "{registered:?}");
    assert_eq!(registered.result["registration"], "inserted");
    let history = records(&home);
    assert_eq!(kinds(&history), vec!["im_input"]);
    let stored = &history[0]["input"];
    assert_eq!(stored["platform"], "dingtalk");
    assert_eq!(stored["robot_code"], "robot-1");
    assert_eq!(stored["chat_id"], "cid-private");
    assert_eq!(stored["sender_id"], "staff-owner");
    assert_eq!(stored["text"], "private question");
    assert_eq!(history[0]["id"], registered.result["id"]);
}

// A6a + A7: a DingTalk redelivery, and the same message seen through another
// Group's bridge, register one input (key: robot + message only).
#[test]
fn redelivery_and_other_bridges_register_one_input() {
    let (_temp, home) = home();
    let first = register(&home, &input("g_a", "cid-private", "msg-1"));
    let redelivered = register(&home, &input("g_a", "cid-private", "msg-1"));
    let other_bridge = register(&home, &input("g_b", "cid-private", "msg-1"));
    assert_eq!(first.result["registration"], "inserted");
    for retry in [&redelivered, &other_bridge] {
        assert!(retry.ok, "{retry:?}");
        assert_eq!(retry.result["registration"], "existing");
        assert_eq!(retry.result["id"], first.result["id"]);
    }
    let next = register(&home, &input("g_a", "cid-private", "msg-2"));
    assert_eq!(next.result["registration"], "inserted");
    assert_ne!(next.result["id"], first.result["id"]);
    assert_eq!(kinds(&records(&home)), vec!["im_input", "im_input"]);
}

// Same contract as the other history writes: only the host as user may write.
#[test]
fn im_input_rejects_non_user_callers_and_empty_identity() {
    let (_temp, home) = home();
    let valid = input("g_a", "cid-private", "msg-1");
    for args in [
        json!({"by":"actor","input":valid}),
        json!({"by":"user","input":valid,"_cccc_web_binding":{}}),
    ] {
        assert!(!call(&home, "chet_history_im_input", args).ok);
    }
    let mut no_message = valid.clone();
    no_message.message_id.clear();
    assert!(!register(&home, &no_message).ok, "no idempotency source");
    let mut no_robot = valid;
    no_robot.robot_code.clear();
    assert!(!register(&home, &no_robot).ok, "no idempotency source");
    assert!(records(&home).is_empty());
}

// A4: while undispatched the input is pending, not settled as not_started; a
// claim records im_dispatch once and a second claim does not dispatch again.
#[test]
fn undispatched_input_stays_pending_and_is_claimed_once() {
    let (_temp, home) = home();
    let registered = register(&home, &input("g_a", "cid-private", "msg-1"));
    let id = registered.result["id"].clone();
    assert!(!kinds(&records(&home)).contains(&"not_started".to_owned()));

    let claim = call(
        &home,
        "chet_history_claim_im_input",
        json!({"by":"user","input_id":id}),
    );
    assert!(claim.ok, "{claim:?}");
    assert_eq!(claim.result["claimed"], true);
    let again = call(
        &home,
        "chet_history_claim_im_input",
        json!({"by":"user","input_id":id}),
    );
    assert!(again.ok, "{again:?}");
    assert_eq!(again.result["claimed"], false);

    let history = records(&home);
    assert_eq!(kinds(&history), vec!["im_input", "im_dispatch"]);
    assert_eq!(history[1]["input_id"], id);
}

// A3 bookkeeping: delivery outcome is one record per input, sent or failed.
#[test]
fn delivery_outcome_is_recorded_once_per_input() {
    let (_temp, home) = home();
    let registered = register(&home, &input("g_a", "cid-private", "msg-1"));
    let id = registered.result["id"].clone();
    // A delivery returns an answer, so the input needs an outcome first.
    let answered = call(
        &home,
        "chet_history_result",
        json!({"by":"user","id":Uuid::new_v4(),"input_ids":[id],"outcome":{
            "generation":"g","turn_id":"t","status":"completed","text":"answer","error":""}}),
    );
    assert!(answered.ok, "{answered:?}");
    let sent = call(
        &home,
        "chet_history_im_delivery",
        json!({"by":"user","input_id":id,"status":"sent","error":""}),
    );
    assert!(sent.ok, "{sent:?}");
    let repeated = call(
        &home,
        "chet_history_im_delivery",
        json!({"by":"user","input_id":id,"status":"sent","error":""}),
    );
    assert!(repeated.ok, "{repeated:?}");
    let history = records(&home);
    let deliveries = history
        .iter()
        .filter(|record| record["kind"] == "im_delivery")
        .collect::<Vec<_>>();
    assert_eq!(
        deliveries.len(),
        1,
        "a retry must not add a second delivery"
    );
    assert_eq!(deliveries[0]["status"], "sent");

    let unknown = call(
        &home,
        "chet_history_im_delivery",
        json!({"by":"user","input_id":Uuid::new_v4(),"status":"failed","error":"x"}),
    );
    assert!(!unknown.ok, "delivery for an unregistered input");
    let bad_status = call(
        &home,
        "chet_history_im_delivery",
        json!({"by":"user","input_id":id,"status":"pending","error":""}),
    );
    assert!(!bad_status.ok);
}

fn undelivered(home: &HomeLayout) -> Vec<Value> {
    let work = call(home, "chet_history_im_work", json!({"by":"user"}));
    assert!(work.ok, "{work:?}");
    work.result["undelivered"]
        .as_array()
        .expect("undelivered")
        .clone()
}

fn reopened(temp: &tempfile::TempDir) -> HomeLayout {
    // A restart reads the same files with no memory of the previous process.
    HomeLayout::from_path(temp.path()).expect("home layout")
}

// A6c: once a delivery is recorded, sent or failed, no restart lists the
// input again; inputs not yet recorded are listed, each once.
#[test]
fn recorded_deliveries_are_not_replayed_after_restart() {
    let (temp, home) = home();
    let id = |message: &str| {
        let registered = register(&home, &input("g_a", "cid-private", message));
        assert!(registered.ok, "{registered:?}");
        registered.result["id"].clone()
    };
    let (first, second, failed, unstarted) = (id("msg-1"), id("msg-2"), id("msg-3"), id("msg-4"));
    for input_id in [&first, &second, &failed, &unstarted] {
        let claim = call(
            &home,
            "chet_history_claim_im_input",
            json!({"by":"user","input_id":input_id}),
        );
        assert_eq!(claim.result["claimed"], true, "{claim:?}");
    }
    let outcome =
        json!({"generation":"g","turn_id":"t","status":"completed","text":"answer","error":""});
    // One answer to two messages of the same chat.
    let shared = Uuid::new_v4();
    for (result_id, inputs) in [
        (shared, json!([first, second])),
        (Uuid::new_v4(), json!([failed])),
    ] {
        let answered = call(
            &home,
            "chet_history_result",
            json!({"by":"user","id":result_id,"input_ids":inputs,"outcome":outcome}),
        );
        assert!(answered.ok, "{answered:?}");
    }
    let not_started = call(
        &home,
        "chet_history_not_started",
        json!({"by":"user","id":Uuid::new_v4(),"input_id":unstarted,"reason":"assistant_unavailable"}),
    );
    assert!(not_started.ok, "{not_started:?}");

    let listed = undelivered(&home);
    assert_eq!(listed.len(), 4, "{listed:?}");
    let result_of = |input_id: &Value| {
        listed
            .iter()
            .find(|item| &item["id"] == input_id)
            .map(|item| item["outcome"].clone())
            .expect("listed")
    };
    assert_eq!(result_of(&first)["result_id"], json!(shared));
    assert_eq!(result_of(&second)["result_id"], json!(shared));
    assert_eq!(result_of(&unstarted)["kind"], "not_started");

    for (input_id, status) in [(&first, "sent"), (&failed, "failed"), (&unstarted, "sent")] {
        let recorded = call(
            &home,
            "chet_history_im_delivery",
            json!({"by":"user","input_id":input_id,"status":status,"error":""}),
        );
        assert!(recorded.ok, "{recorded:?}");
    }
    // Restart in the middle: only the one not yet recorded comes back.
    drop(home);
    let home = reopened(&temp);
    let listed = undelivered(&home);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["id"], second);
    let recorded = call(
        &home,
        "chet_history_im_delivery",
        json!({"by":"user","input_id":second,"status":"sent","error":""}),
    );
    assert!(recorded.ok, "{recorded:?}");

    drop(home);
    let home = reopened(&temp);
    assert!(undelivered(&home).is_empty(), "nothing is replayed");
    let work = call(&home, "chet_history_im_work", json!({"by":"user"}));
    assert_eq!(work.result["waiting"], json!([]));
    let history = records(&home);
    assert_eq!(
        history
            .iter()
            .filter(|record| record["kind"] == "im_delivery")
            .count(),
        4
    );
}
