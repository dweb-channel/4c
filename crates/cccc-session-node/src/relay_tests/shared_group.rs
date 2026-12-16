//! A shared Group over a member-hosted relay (CCCC_SHARED_GROUP_V1 §12): the
//! joiner knows no direct address of the owner, so the join and the sync that
//! follows go through the owner's relay, first on the join key, then as a member.
use super::fixture::{Fixture, until};
use crate::SharedGroupEndpoint;
use cccc_core::shared_group::join_key::JoinKey;
use cccc_core::shared_group::{Roster, SharedGroupStore};
use cccc_core::{GroupStore, HomeLayout, instance_identity::InstanceIdentity};
use cccc_daemon::shared_group_net as net;

fn say(home: &HomeLayout, group_id: &str, text: &str) {
    let mut event = cccc_contracts::Event::new("chat.message", group_id);
    event.by = "user".into();
    event.data.insert("text".into(), serde_json::json!(text));
    let ledger = GroupStore::new(home.clone())
        .expect("groups")
        .ledger_path(group_id)
        .expect("ledger");
    cccc_core::ledger::append(&ledger, &event).expect("append");
}

fn heard(home: &HomeLayout, group_id: &str) -> Vec<String> {
    let ledger = GroupStore::new(home.clone())
        .expect("groups")
        .ledger_path(group_id)
        .expect("ledger");
    cccc_core::ledger::read_all(&ledger)
        .expect("read")
        .into_iter()
        .filter(|event| event.kind == "chat.message")
        .map(|event| event.data["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_joins_and_syncs_through_the_owners_relay() {
    net::register(std::sync::Arc::new(SharedGroupEndpoint));
    let fixture = Fixture::new().await;
    let alice = fixture.home.clone();
    InstanceIdentity::load_or_create(&alice).expect("identity");
    let temp = tempfile::tempdir().expect("temp");
    let bob = HomeLayout::from_path(temp.path().join("bob")).expect("bob");
    bob.initialize().expect("initialize");
    InstanceIdentity::load_or_create(&bob).expect("identity");
    assert!(net::start_endpoint(&alice).await);
    assert!(net::start_endpoint(&bob).await);

    let relay = net::own_relay(&alice).expect("alice hosts a relay");
    let group = GroupStore::new(alice.clone())
        .expect("groups")
        .create("Over a relay", "")
        .expect("group");
    let identity = InstanceIdentity::load(&alice).expect("identity");
    let mut roster = Roster::create(&group.group_id, &identity.public_key_b64, "Alice", "");
    roster.sign(&identity).expect("sign");
    SharedGroupStore::new(&alice, &group.group_id)
        .expect("store")
        .save_roster(&roster)
        .expect("share");
    say(&alice, &group.group_id, "hello");
    net::round(&alice).await; // alice takes her own relay as home

    let mut key = net::create_key(&alice, &group.group_id, None, None).expect("key");
    assert_eq!(key.owner_addr.relays, vec![relay]);
    // Only the relay: no direct path to the owner is known.
    key.owner_addr.addresses.clear();
    net::begin_join(
        &bob,
        JoinKey::decode(&key.encode()).expect("decode"),
        "Bob",
        None,
    )
    .expect("join");
    until(async || {
        net::round(&bob).await;
        net::joining(&bob).is_empty()
    })
    .await;
    until(async || {
        net::round(&bob).await;
        heard(&bob, &group.group_id) == vec!["hello"]
    })
    .await;

    say(&bob, &group.group_id, "hi");
    until(async || {
        net::round(&alice).await;
        heard(&alice, &group.group_id) == vec!["hello", "hi"]
    })
    .await;
    net::shutdown(&alice).await;
    net::shutdown(&bob).await;
    drop(fixture);
}
