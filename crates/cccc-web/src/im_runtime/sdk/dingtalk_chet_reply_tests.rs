//! T1054 A3: Chet's Markdown reply goes back to the private chat it came from,
//! through the same fake DingTalk server as the other outbound tests.
use super::*;
use cccc_contracts::chet::ImInput;

fn private_input() -> ImInput {
    ImInput {
        platform: "dingtalk".into(),
        robot_code: "callback-robot".into(),
        chat_id: "cid-private".into(),
        message_id: "msg-1".into(),
        sender_id: "staff-owner".into(),
        sender_name: "Owner".into(),
        group_id: "g_bridge".into(),
        text: "question".into(),
        has_attachments: false,
        attachments: Vec::new(),
        attachments_failed: 0,
    }
}

#[test]
fn reply_target_is_the_original_private_chat_and_robot() {
    let target = chet_reply_target(&private_input());
    assert_eq!(
        target,
        DingTalkTarget {
            chat_id: "cid-private".into(),
            robot_code: "callback-robot".into(),
            conversation_type: "1".into(),
            user_id: "staff-owner".into(),
        }
    );
}

#[tokio::test]
async fn chet_reply_reaches_only_the_sender_by_one_to_one_message() {
    let (_temp, sender, mut requests, mut uploads) = test_sender(ServerMode::Success).await;
    let target = chet_reply_target(&private_input());
    let delivered = sender
        .send_text(std::slice::from_ref(&target), "**answer**")
        .await;
    assert_eq!(
        delivered,
        std::collections::HashSet::from(["cid-private".to_owned()])
    );
    assert!(uploads.try_recv().is_err());

    let mut captured = Vec::new();
    while let Ok(request) = requests.try_recv() {
        captured.push(request);
    }
    assert_eq!(captured.len(), 1, "exactly one delivery: {captured:?}");
    let (path, _, body) = &captured[0];
    assert_eq!(
        path, OTO_ENDPOINT,
        "a private reply never uses the group endpoint"
    );
    assert_eq!(body["userIds"], json!(["staff-owner"]));
    assert_eq!(body["robotCode"], "callback-robot");
    let params: Value =
        serde_json::from_str(body["msgParam"].as_str().expect("params")).expect("JSON");
    assert_eq!(params["text"], "**answer**");
}

#[tokio::test]
async fn failed_private_delivery_is_reported_not_retried_elsewhere() {
    let (_temp, sender, mut requests, _uploads) = test_sender(ServerMode::OtoFails).await;
    let target = chet_reply_target(&private_input());
    let delivered = sender.send_text(&[target], "answer").await;
    assert!(
        delivered.is_empty(),
        "failure must surface as not delivered"
    );
    while let Ok((path, _, _)) = requests.try_recv() {
        assert_ne!(path, GROUP_ENDPOINT, "no fallback into a group chat");
    }
}
