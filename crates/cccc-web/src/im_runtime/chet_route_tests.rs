//! T1054 A1/A2/A5/A7: where an inbound DingTalk message goes.
//!
//! The decision is a pure function, so it is checked here without a stream
//! client or a daemon. The Group path keeps its existing tests in `state.rs`
//! (`inbound_args`, `send_payload`); these cases pin the new Chet branch and
//! that it never captures a Group chat.
use super::*;
use cccc_contracts::chet::ImInput;

const OWNER: &str = "staff-owner";

fn ctx<'a>(chat_type: ChatType, route: ChatRoute, sender_id: &'a str) -> RouteContext<'a> {
    RouteContext {
        chat_type,
        route,
        owner_user_id: OWNER,
        sender_id,
    }
}

// A1: an owner's private message on a Chet-routed chat reaches Chet.
#[test]
fn owner_direct_message_on_a_chet_route_goes_to_chet() {
    assert_eq!(
        inbound_route(&ctx(ChatType::Direct, ChatRoute::Chet, OWNER)),
        InboundRoute::Chet
    );
}

// A2: Group chats go to the Group whatever the stored route says; a direct chat
// that was never switched stays on the Group route.
#[test]
fn group_chats_and_unswitched_direct_chats_stay_on_the_group_route() {
    for (chat_type, route) in [
        (ChatType::Group, ChatRoute::Group),
        (ChatType::Group, ChatRoute::Chet),
        (ChatType::Direct, ChatRoute::Group),
        // A legacy record of unknown type must not be routed to Chet.
        (ChatType::Unknown, ChatRoute::Chet),
        (ChatType::Unknown, ChatRoute::Group),
    ] {
        assert_eq!(
            inbound_route(&ctx(chat_type, route, OWNER)),
            InboundRoute::Group,
            "{chat_type:?} / {route:?}"
        );
    }
}

// A5: only the owner (staffId + robotCode, owner by default) reaches Chet.
#[test]
fn non_owner_or_ownerless_chet_route_is_refused() {
    assert_eq!(
        inbound_route(&ctx(ChatType::Direct, ChatRoute::Chet, "staff-other")),
        InboundRoute::NotOwner
    );
    assert_eq!(
        inbound_route(&ctx(ChatType::Direct, ChatRoute::Chet, "")),
        InboundRoute::NotOwner
    );
    // Fail closed when the subscription recorded no owner.
    let ownerless = RouteContext {
        chat_type: ChatType::Direct,
        route: ChatRoute::Chet,
        owner_user_id: "",
        sender_id: "",
    };
    assert_eq!(inbound_route(&ownerless), InboundRoute::NotOwner);
}

#[test]
fn dingtalk_conversation_type_maps_to_chat_type() {
    assert_eq!(chat_type_from_dingtalk("1"), ChatType::Direct);
    assert_eq!(chat_type_from_dingtalk("2"), ChatType::Group);
    assert_eq!(chat_type_from_dingtalk(""), ChatType::Unknown);
    assert_eq!(chat_type_from_dingtalk("3"), ChatType::Unknown);
}

#[test]
fn chat_type_and_route_use_the_contract_spellings() {
    assert_eq!(
        serde_json::to_value(ChatType::Direct).expect("serialize"),
        "direct"
    );
    assert_eq!(
        serde_json::to_value(ChatType::Group).expect("serialize"),
        "group"
    );
    assert_eq!(
        serde_json::to_value(ChatType::Unknown).expect("serialize"),
        ""
    );
    assert_eq!(
        serde_json::to_value(ChatRoute::Chet).expect("serialize"),
        "chet"
    );
    assert_eq!(
        serde_json::to_value(ChatRoute::Group).expect("serialize"),
        "group"
    );
    // Missing route on a stored record means "group".
    assert_eq!(ChatRoute::default(), ChatRoute::Group);
}

// A6/A7: the idempotency key carries only robot and message, so the same
// message seen by several Group bridges, or redelivered, registers once.
#[test]
fn idempotency_key_ignores_chat_and_group() {
    let input = |group_id: &str, chat_id: &str| ImInput {
        platform: "dingtalk".into(),
        robot_code: "robot-1".into(),
        chat_id: chat_id.into(),
        message_id: "msg-1".into(),
        sender_id: OWNER.into(),
        sender_name: "Owner".into(),
        group_id: group_id.into(),
        text: "hello".into(),
        has_attachments: false,
        attachments: Vec::new(),
        attachments_failed: 0,
    };
    let key = im_idempotency_key(&input("g_a", "cid-1"));
    assert_eq!(key, "im:dingtalk:robot-1:msg-1");
    assert_eq!(im_idempotency_key(&input("g_b", "cid-1")), key);
    assert_eq!(im_idempotency_key(&input("g_a", "cid-2")), key);
}

#[test]
fn every_outcome_has_a_reply() {
    use serde_json::json;
    let result = |status: &str, text: &str, error: &str| {
        json!({"kind":"result","result_id":"r","outcome":{
            "generation":"g","turn_id":"t","status":status,"text":text,"error":error}})
    };
    assert_eq!(
        reply_text(&result("completed", " **answer** ", "")),
        "**answer**"
    );
    assert!(reply_text(&result("completed", "  ", "")).contains("没有返回文字内容"));
    assert!(reply_text(&result("failed", "", "model offline")).contains("处理失败：model offline"));
    assert!(reply_text(&result("interrupted", "", "")).contains("处理失败：interrupted"));
    // A stop, from the chat or the Web, is reported neutrally, never as a failure.
    assert_eq!(
        reply_text(&result("cancelled", "partial", "")),
        "已停止当前回复。"
    );
    assert_eq!(
        reply_text(&json!({"kind":"not_started","reason":"cancelled"})),
        "已取消，未开始处理。"
    );
    assert!(
        reply_text(&json!({"kind":"not_started","reason":"assistant_unavailable"}))
            .contains("没有执行")
    );
}

#[test]
fn stop_is_recognised_as_other_commands_are() {
    assert!(is_stop_command("/stop"));
    assert!(is_stop_command("  /STOP  now"));
    assert!(is_stop_command("/stop@cccc_bot"));
    assert!(!is_stop_command("/stopped"));
    assert!(!is_stop_command("please /stop"));
    assert!(!is_stop_command(""));
}
