//! `/stop` at the history boundary: `chet_history_im_cancel_waiting` settles
//! only one chat's unclaimed inputs, and `covered` records that the `/stop`
//! reply already reported them.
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

fn register(home: &HomeLayout, group_id: &str, chat_id: &str, message_id: &str) -> Value {
    let input = ImInput {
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
    };
    let registered = call(
        home,
        "chet_history_im_input",
        json!({"by":"user","input":input}),
    );
    assert!(registered.ok, "{registered:?}");
    registered.result["id"].clone()
}

fn cancel_waiting(home: &HomeLayout, group_id: &str, chat_id: &str) -> Value {
    let cancelled = call(
        home,
        "chet_history_im_cancel_waiting",
        json!({"by":"user","bridge_group_id":group_id,"chat_id":chat_id}),
    );
    assert!(cancelled.ok, "{cancelled:?}");
    cancelled.result["cancelled"].clone()
}

#[test]
fn cancel_waiting_settles_only_this_chats_unclaimed_inputs_once() {
    let (_temp, home) = home();
    let claimed = register(&home, "g_a", "cid-me", "m-1");
    let first = register(&home, "g_a", "cid-me", "m-2");
    let second = register(&home, "g_a", "cid-me", "m-3");
    let other_chat = register(&home, "g_a", "cid-other", "m-4");
    let other_group = register(&home, "g_b", "cid-me", "m-5");
    let claim = call(
        &home,
        "chet_history_claim_im_input",
        json!({"by":"user","input_id":claimed}),
    );
    assert_eq!(claim.result["claimed"], true, "{claim:?}");

    assert_eq!(
        cancel_waiting(&home, "g_a", "cid-me"),
        json!([first, second])
    );
    assert_eq!(
        cancel_waiting(&home, "g_a", "cid-me"),
        json!([]),
        "idempotent"
    );

    let work = call(&home, "chet_history_im_work", json!({"by":"user"}));
    let waiting: Vec<_> = work.result["waiting"]
        .as_array()
        .expect("waiting")
        .iter()
        .map(|item| item["id"].clone())
        .collect();
    assert_eq!(waiting, vec![other_chat, other_group]);
    let undelivered = work.result["undelivered"].as_array().expect("undelivered");
    assert_eq!(undelivered.len(), 2, "{undelivered:?}");
    for item in undelivered {
        assert_eq!(
            item["outcome"],
            json!({"kind":"not_started","reason":"cancelled"})
        );
    }
}

#[test]
fn covered_delivery_ends_the_inputs_work_without_a_message() {
    let (_temp, home) = home();
    let input = register(&home, "g_a", "cid-me", "m-1");
    cancel_waiting(&home, "g_a", "cid-me");
    let covered = call(
        &home,
        "chet_history_im_delivery",
        json!({"by":"user","input_id":input,"status":"covered"}),
    );
    assert!(covered.ok, "{covered:?}");
    assert_eq!(covered.result["registration"], "inserted");
    let work = call(&home, "chet_history_im_work", json!({"by":"user"}));
    assert_eq!(work.result["undelivered"], json!([]));
}

#[test]
fn cancel_waiting_needs_user_authority_and_a_chat() {
    let (_temp, home) = home();
    let scoped = call(
        &home,
        "chet_history_im_cancel_waiting",
        json!({"by":"user","group_id":"g_a","chat_id":"cid-me"}),
    );
    assert_eq!(scoped.error.expect("refused").code, "permission_denied");
    let missing = call(
        &home,
        "chet_history_im_cancel_waiting",
        json!({"by":"user","bridge_group_id":"g_a","chat_id":" "}),
    );
    assert!(!missing.ok);
}
