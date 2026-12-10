use super::*;
use cccc_daemon::experimental_codex_voice::{
    AnalystCompletionSource, AnalystTurnOrigin, TurnReceipt,
};

fn input(chat_id: &str, group_id: &str) -> ImInput {
    ImInput {
        platform: "dingtalk".into(),
        robot_code: "robot".into(),
        chat_id: chat_id.into(),
        message_id: format!("msg-{chat_id}"),
        sender_id: "owner".into(),
        sender_name: "Owner".into(),
        group_id: group_id.into(),
        text: "hi".into(),
        has_attachments: false,
        attachments: Vec::new(),
        attachments_failed: 0,
    }
}

fn started(turn_id: &str, id: Uuid) -> AnalystLifecycleEvent {
    AnalystLifecycleEvent::Started {
        receipt: TurnReceipt {
            delegation_id: format!("chet-input:{id}"),
            thread_id: "thread".into(),
            turn_id: turn_id.into(),
        },
        origin: AnalystTurnOrigin::ChetText,
    }
}

fn associated(turn_id: &str, delegation_id: &str) -> AnalystLifecycleEvent {
    AnalystLifecycleEvent::Associated {
        receipt: TurnReceipt {
            delegation_id: delegation_id.into(),
            thread_id: "thread".into(),
            turn_id: turn_id.into(),
        },
        origin: AnalystTurnOrigin::ChetText,
    }
}

fn progress(turn_id: &str, text: &str) -> AnalystLifecycleEvent {
    AnalystLifecycleEvent::Progress {
        turn_id: turn_id.into(),
        text: text.into(),
        speakable: false,
    }
}

fn completed(turn_id: &str, status: &str, result: &str) -> AnalystLifecycleEvent {
    AnalystLifecycleEvent::Completed {
        source: AnalystCompletionSource::Runtime,
        turn_id: turn_id.into(),
        delegation_id: String::new(),
        delegation_ids: Vec::new(),
        status: status.into(),
        error: String::new(),
        result: result.into(),
        speakable: false,
    }
}

fn following() -> ChetCards {
    let mut cards = ChetCards::default();
    assert!(cards.follow(Some("gen-1".into())).is_empty());
    cards
}

#[test]
fn deltas_grow_one_snapshot_and_open_one_card() {
    let mut cards = following();
    let id = Uuid::new_v4();
    let mine = input("chat-a", "g1");
    let resolve = |candidate| (candidate == id).then(|| mine.clone());

    assert!(cards.observe(&started("t1", id), resolve).is_empty());
    let open = cards.observe(&progress("t1", "Hel"), resolve);
    assert_eq!(
        open,
        vec![CardAction::Open {
            stream_id: "chet:t1".into(),
            input: mine.clone(),
            snapshot: "Hel".into(),
        }]
    );
    cards.opened("t1", true);
    let update = cards.observe(&progress("t1", "lo"), resolve);
    assert_eq!(
        update,
        vec![CardAction::Update {
            stream_id: "chet:t1".into(),
            chat_id: "chat-a".into(),
            snapshot: "Hello".into(),
        }]
    );
}

#[test]
fn turns_of_other_bridges_and_other_inputs_get_no_card() {
    let mut cards = following();
    let id = Uuid::new_v4();
    // `resolve` returns only this bridge's IM inputs.
    let nobody = |_| None;
    cards.observe(&started("t1", id), nobody);
    assert!(cards.observe(&progress("t1", "text"), nobody).is_empty());
    // Group and Voice inputs are not IM inputs.
    cards.observe(&associated("t2", &format!("chet-group:{id}")), |_| {
        Some(input("chat-a", "g1"))
    });
    assert!(
        cards
            .observe(&progress("t2", "text"), |_| Some(input("chat-a", "g1")))
            .is_empty()
    );
    assert_eq!(cards.delivery(id, "chat-a"), CardDelivery::Text);
}

#[test]
fn a_completed_turn_finalizes_its_card_once_with_the_reply_text() {
    let mut cards = following();
    let id = Uuid::new_v4();
    let mine = input("chat-a", "g1");
    let resolve = |candidate| (candidate == id).then(|| mine.clone());
    cards.observe(&started("t1", id), resolve);
    cards.observe(&progress("t1", "part"), resolve);
    cards.opened("t1", true);

    let finish = cards.observe(&completed("t1", "completed", "  full answer "), resolve);
    assert_eq!(
        finish,
        vec![CardAction::Finish {
            stream_id: "chet:t1".into(),
            chat_id: "chat-a".into(),
            text: "full answer".into(),
        }]
    );
    cards.finished("t1", true);
    assert!(
        cards
            .observe(&completed("t1", "completed", "again"), resolve)
            .is_empty()
    );
    assert_eq!(cards.delivery(id, "chat-a"), CardDelivery::Shown);
}

#[test]
fn a_stopped_turn_finalizes_with_the_stopped_wording() {
    let mut cards = following();
    let id = Uuid::new_v4();
    let mine = input("chat-a", "g1");
    let resolve = |candidate| (candidate == id).then(|| mine.clone());
    cards.observe(&started("t1", id), resolve);
    cards.observe(&progress("t1", "part"), resolve);
    cards.opened("t1", true);
    let finish = cards.observe(&completed("t1", "cancelled", "part"), resolve);
    assert!(matches!(
        finish.as_slice(),
        [CardAction::Finish { text, .. }] if text == "已停止当前回复。"
    ));
}

#[test]
fn a_refused_or_truncated_card_leaves_the_answer_to_text() {
    let mut cards = following();
    let refused = Uuid::new_v4();
    let truncated = Uuid::new_v4();
    let resolve =
        |candidate| (candidate == refused || candidate == truncated).then(|| input("chat-a", "g1"));
    cards.observe(&started("t1", refused), resolve);
    cards.observe(&progress("t1", "x"), resolve);
    cards.opened("t1", false);
    assert!(cards.observe(&progress("t1", "y"), resolve).is_empty());
    assert!(
        cards
            .observe(&completed("t1", "completed", "xy"), resolve)
            .is_empty()
    );
    assert_eq!(cards.delivery(refused, "chat-a"), CardDelivery::Text);

    cards.observe(&started("t2", truncated), resolve);
    cards.observe(&progress("t2", "x"), resolve);
    cards.opened("t2", true);
    cards.observe(&completed("t2", "completed", "long"), resolve);
    cards.finished("t2", false);
    assert_eq!(cards.delivery(truncated, "chat-a"), CardDelivery::Text);
}

#[test]
fn no_card_without_text_and_an_open_card_is_handed_out_once() {
    let mut cards = following();
    let id = Uuid::new_v4();
    let resolve = |candidate| (candidate == id).then(|| input("chat-a", "g1"));
    cards.observe(&started("t1", id), resolve);
    assert!(cards.observe(&progress("t1", "  "), resolve).is_empty());
    assert_eq!(cards.delivery(id, "chat-a"), CardDelivery::Text);

    cards.observe(&progress("t1", "text"), resolve);
    cards.opened("t1", true);
    // The result arrived before the completion event was seen.
    assert_eq!(
        cards.delivery(id, "chat-a"),
        CardDelivery::Open {
            stream_id: "chet:t1".into(),
            chat_id: "chat-a".into(),
        }
    );
    assert_eq!(cards.delivery(id, "chat-a"), CardDelivery::Text);
}

#[test]
fn one_turn_answering_two_inputs_of_the_chat_shares_its_card() {
    let mut cards = following();
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let resolve =
        |candidate| (candidate == first || candidate == second).then(|| input("chat-a", "g1"));
    cards.observe(&started("t1", first), resolve);
    cards.observe(&associated("t1", &format!("chet-input:{second}")), resolve);
    cards.observe(&progress("t1", "both"), resolve);
    cards.opened("t1", true);
    cards.observe(&completed("t1", "completed", "both"), resolve);
    cards.finished("t1", true);
    assert_eq!(cards.delivery(first, "chat-a"), CardDelivery::Shown);
    assert_eq!(cards.delivery(second, "chat-a"), CardDelivery::Shown);
    // An input of another chat in the same turn is answered by text.
    assert_eq!(cards.delivery(second, "chat-b"), CardDelivery::Text);
}

#[test]
fn a_replaced_chet_abandons_unfinished_cards() {
    let mut cards = following();
    let id = Uuid::new_v4();
    let resolve = |candidate| (candidate == id).then(|| input("chat-a", "g1"));
    cards.observe(&started("t1", id), resolve);
    cards.observe(&progress("t1", "part"), resolve);
    cards.opened("t1", true);
    assert_eq!(
        cards.follow(Some("gen-2".into())),
        vec![CardAction::Drop {
            stream_id: "chet:t1".into(),
            chat_id: "chat-a".into(),
        }]
    );
    assert_eq!(cards.delivery(id, "chat-a"), CardDelivery::Text);
    assert!(cards.follow(Some("gen-2".into())).is_empty());
}
