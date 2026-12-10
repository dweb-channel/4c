//! T1054 A5: authorization is per chat. Being a member of an authorized
//! group chat, or of a Chet-routed private chat's Group, grants a person's
//! own private chat nothing: it is not forwarded and it never reaches Chet.
use super::*;
use crate::im_runtime::chet_route::{ChatRoute, InboundRoute, RouteContext, inbound_route};

fn setup() -> (tempfile::TempDir, HomeLayout, String) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let group_id = store.create("commands chet", "").expect("group").group_id;
    cccc_core::im_state::update(&store, &group_id, |state| {
        *state = json!({"authorized":[
            {"chat_id":"cid-team","platform":"dingtalk","thread_id":"","chat_type":"group"},
            {"chat_id":"cid-owner","platform":"dingtalk","thread_id":"","chat_type":"direct",
             "route":"chet","owner_user_id":"staff-owner","owner_name":"Owner"}
        ]});
        Ok(())
    })
    .expect("authorize");
    (temp, home, group_id)
}

fn decide(home: &HomeLayout, group_id: &str, chat_id: &str, text: &str) -> InboundDecision {
    inbound_decision_blocking(home, group_id, "dingtalk", chat_id, text)
}

#[test]
fn a_group_members_private_chat_is_not_authorized_by_the_group() {
    let (_temp, home, group_id) = setup();
    assert!(matches!(
        decide(&home, &group_id, "cid-team", "hello team"),
        InboundDecision::Forward
    ));
    // The same member writing from their own private chat.
    for text in ["hello", "/send @foreman hello", "/pause", "/verbose on"] {
        match decide(&home, &group_id, "cid-member-private", text) {
            InboundDecision::Reply(reply) => {
                assert!(reply.contains("not authorized"), "{text}: {reply}")
            }
            InboundDecision::Forward => panic!("{text}: forwarded without authorization"),
        }
    }
    // Nothing about the private chat was stored as authorized.
    let store = GroupStore::new(home.clone()).expect("store");
    let state = cccc_core::im_state::load(&store, &group_id).expect("state");
    assert!(
        state["authorized"]
            .as_array()
            .expect("authorized")
            .iter()
            .all(|item| item["chat_id"] != "cid-member-private")
    );
}

#[test]
fn only_the_routed_chats_owner_reaches_chet() {
    let (_temp, home, group_id) = setup();
    // An unrelated private chat has no route and no owner of its own.
    let (route, owner) =
        crate::im_runtime::chet_route::chat_route(&home, &group_id, "cid-member-private");
    assert_eq!(route, ChatRoute::Group);
    assert!(owner.is_empty());
    // The group chat stays on the Group route, whoever writes in it.
    let (route, _) = crate::im_runtime::chet_route::chat_route(&home, &group_id, "cid-team");
    assert_eq!(route, ChatRoute::Group);

    let (route, owner) = crate::im_runtime::chet_route::chat_route(&home, &group_id, "cid-owner");
    assert_eq!(route, ChatRoute::Chet);
    assert_eq!(owner, "staff-owner");
    let to = |sender_id: &str| {
        inbound_route(&RouteContext {
            chat_type: crate::im_runtime::chet_route::ChatType::Direct,
            route,
            owner_user_id: &owner,
            sender_id,
        })
    };
    assert_eq!(to("staff-owner"), InboundRoute::Chet);
    // A group member who somehow writes into the owner's chat is refused.
    assert_eq!(to("staff-member"), InboundRoute::NotOwner);
}
