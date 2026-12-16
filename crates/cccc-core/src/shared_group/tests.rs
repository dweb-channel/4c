use super::chain::{ChainHead, EventChainError, seal_event, verify_event};
use super::join_key::{JoinKey, OwnerAddr};
use super::roster::{Roster, RosterError};
use super::store::{JoinRefusal, KeyRecord, SharedGroupStore};
use super::*;
use crate::HomeLayout;
use crate::instance_identity::InstanceIdentity;
use cccc_contracts::Event;
use serde_json::json;

struct Instance {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    identity: InstanceIdentity,
}

fn instance() -> Instance {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    std::fs::create_dir_all(home.root()).expect("root");
    let identity = InstanceIdentity::load_or_create(&home).expect("identity");
    Instance {
        _temp: temp,
        home,
        identity,
    }
}

fn shared(owner: &Instance, members: &[&Instance]) -> Roster {
    let mut roster = Roster::create("g_shared", &owner.identity.public_key_b64, "Alice", "d0");
    for (member, name) in members.iter().zip(["Bob", "Carol", "Dan"]) {
        roster
            .admit(&member.identity.public_key_b64, name)
            .expect("admit");
    }
    roster.sign(&owner.identity).expect("sign");
    roster
}

fn message(by: &str, text: &str) -> Event {
    let mut event = Event::new("chat.message", "g_shared");
    event.by = by.into();
    event.data.insert("text".into(), json!(text));
    event
}

#[test]
fn a_signed_roster_verifies_and_rejects_tampering_and_admins() {
    let (alice, bob) = (instance(), instance());
    let roster = shared(&alice, &[&bob]);
    assert_eq!(roster.verify(), Ok(()));
    assert_eq!(roster.owner().handle, "alice");
    assert_eq!(roster.members[1].handle, "bob");

    let mut forged = roster.clone();
    forged.members[1].name = "Mallory".into();
    assert_eq!(forged.verify(), Err(RosterError::BadSignature));

    let mut by_member = roster.clone();
    assert!(by_member.sign(&bob.identity).is_err());

    let mut delegated = roster.clone();
    delegated.admins = Some(vec![bob.identity.public_key_b64.clone()]);
    delegated.sign(&alice.identity).expect("sign");
    assert_eq!(delegated.verify(), Err(RosterError::UpgradeRequired));
}

#[test]
fn successors_must_be_newer_and_keep_every_member() {
    let (alice, bob, carol) = (instance(), instance(), instance());
    let first = shared(&alice, &[&bob]);

    let mut next = first.clone();
    next.admit(&carol.identity.public_key_b64, "Carol")
        .expect("admit");
    next.sign(&alice.identity).expect("sign");
    assert_eq!(first.check_successor(&next), Ok(()));
    assert!(matches!(
        next.check_successor(&first),
        Err(RosterError::Stale { .. })
    ));

    let mut dropped = next.clone();
    dropped.members.retain(|member| member.handle != "bob");
    dropped.epoch += 1;
    dropped.sign(&alice.identity).expect("sign");
    assert_eq!(next.check_successor(&dropped), Err(RosterError::Rewritten));

    let mut removed = next.clone();
    removed.remove("bob", 7).expect("remove");
    removed.sign(&alice.identity).expect("sign");
    assert_eq!(next.check_successor(&removed), Ok(()));
    let mut restored = removed.clone();
    restored.members[1].removed = None;
    restored.epoch += 1;
    restored.sign(&alice.identity).expect("sign");
    assert_eq!(
        removed.check_successor(&restored),
        Err(RosterError::Rewritten)
    );
    assert_eq!(
        removed.clone().remove("alice", 0),
        Err(RosterError::OwnerRemoval)
    );
}

#[test]
fn admitting_is_idempotent_handles_are_never_reused_and_size_is_capped() {
    let alice = instance();
    let mut roster = Roster::create("g_shared", &alice.identity.public_key_b64, "Alice", "d0");
    let (handle, new) = roster.admit("k1", "Bob").expect("admit");
    assert_eq!((handle.as_str(), new), ("bob", true));
    let epoch = roster.epoch;
    assert_eq!(roster.admit("k1", "Bob again"), Ok(("bob".into(), false)));
    assert_eq!(roster.epoch, epoch);
    roster.remove("bob", 0).expect("remove");
    assert_eq!(roster.admit("k2", "Bob").expect("admit").0, "bob2");
    assert_eq!(roster.admit("k1", "Bob"), Err(RosterError::Rewritten));
    for index in 0..14 {
        roster.admit(&format!("x{index}"), "Peer").expect("admit");
    }
    assert_eq!(roster.active().count(), MAX_MEMBER_INSTANCES);
    assert_eq!(roster.admit("full", "Late"), Err(RosterError::Full));
}

#[test]
fn handles_and_agent_ownership() {
    assert!(validate_handle("bob2").is_ok());
    for bad in ["b", "Bob", "2bob", "bob-x", "abcdefghijklm"] {
        assert!(validate_handle(bad).is_err(), "{bad}");
    }
    assert_eq!(derive_handle("王 Wei 9", &[]), "wei9");
    assert_eq!(derive_handle("测试", &["member"]), "member2");

    let (alice, bob) = (instance(), instance());
    let roster = shared(&alice, &[&bob]);
    assert_eq!(agent_owner("bob-claude", &roster), "bob");
    assert_eq!(agent_owner("claude-1", &roster), "alice");
    assert_eq!(agent_owner("bobby", &roster), "alice");
}

#[test]
fn sealed_events_chain_and_verify_on_another_replica() {
    let (alice, bob) = (instance(), instance());
    let roster = shared(&alice, &[&bob]);
    let mut head = ChainHead::default();
    let mut events = Vec::new();
    let mut clock = Hlc::default();
    for (index, by) in ["user:bob", "bob-claude", "system"].iter().enumerate() {
        let mut event = message(by, &format!("hello {index}"));
        clock = clock.tick(1_000);
        head = seal_event(&bob.identity, &mut event, "bob", &head, clock).expect("seal");
        events.push(event);
    }

    let mut replica = ChainHead::default();
    for event in &events {
        let (meta, next) = verify_event(&roster, event, &replica).expect("verify");
        assert_eq!(meta.author, "bob");
        replica = next;
    }
    assert_eq!(replica, head);

    // Duplicates, gaps and reordering are all refused.
    assert!(matches!(
        verify_event(&roster, &events[0], &replica),
        Err(EventChainError::AlreadyHeld { seq: 1, .. })
    ));
    assert!(matches!(
        verify_event(&roster, &events[2], &ChainHead::default()),
        Err(EventChainError::Gap {
            seq: 3,
            expected: 1,
            ..
        })
    ));
}

#[test]
fn tampering_forgery_and_unauthorized_writes_are_rejected() {
    let (alice, bob, mallory) = (instance(), instance(), instance());
    let roster = shared(&alice, &[&bob]);
    let start = ChainHead::default();

    let mut event = message("user:bob", "pay 10");
    seal_event(
        &bob.identity,
        &mut event,
        "bob",
        &start,
        Hlc::default().tick(5),
    )
    .expect("seal");
    let mut altered = event.clone();
    altered.data.insert("text".into(), json!("pay 1000"));
    assert!(matches!(
        verify_event(&roster, &altered, &start),
        Err(EventChainError::BadSignature { .. })
    ));

    let mut forged = message("user:bob", "hi");
    seal_event(
        &mallory.identity,
        &mut forged,
        "bob",
        &start,
        Hlc::default(),
    )
    .expect("seal");
    assert!(matches!(
        verify_event(&roster, &forged, &start),
        Err(EventChainError::BadSignature { .. })
    ));

    let mut stranger = message("user:mallory", "hi");
    seal_event(
        &mallory.identity,
        &mut stranger,
        "mallory",
        &start,
        Hlc::default(),
    )
    .expect("seal");
    assert!(matches!(
        verify_event(&roster, &stranger, &start),
        Err(EventChainError::UnknownAuthor(_))
    ));

    for (kind, by, data) in [
        ("chat.message", "user:alice", json!({})),
        ("chat.message", "claude-1", json!({})),
        ("chat.message", "user", json!({})),
        ("group.update", "user:bob", json!({})),
        (
            "actor.add",
            "user:bob",
            json!({"actor": {"id": "claude-1"}}),
        ),
        (
            "runtime.delivery",
            "system",
            json!({"actor_id": "claude-1"}),
        ),
    ] {
        let mut event = Event::new(kind, "g_shared");
        event.by = by.into();
        event.data = data.as_object().cloned().unwrap_or_default();
        seal_event(&bob.identity, &mut event, "bob", &start, Hlc::default()).expect("seal");
        assert!(
            matches!(
                verify_event(&roster, &event, &start),
                Err(EventChainError::Unauthorized { .. })
            ),
            "{kind} by {by}"
        );
    }
    let mut own_agent = Event::new("actor.add", "g_shared");
    own_agent.by = "user:bob".into();
    own_agent
        .data
        .insert("actor".into(), json!({"id": "bob-claude"}));
    seal_event(&bob.identity, &mut own_agent, "bob", &start, Hlc::default()).expect("seal");
    assert!(verify_event(&roster, &own_agent, &start).is_ok());
}

#[test]
fn a_removed_member_is_cut_off_after_its_final_seq() {
    let (alice, bob) = (instance(), instance());
    let mut roster = shared(&alice, &[&bob]);
    let mut head = ChainHead::default();
    let mut events = Vec::new();
    for index in 0..3 {
        let mut event = message("user:bob", &index.to_string());
        head = seal_event(&bob.identity, &mut event, "bob", &head, Hlc::default()).expect("seal");
        events.push(event);
    }
    roster.remove("bob", 2).expect("remove");
    roster.sign(&alice.identity).expect("sign");
    let mut replica = ChainHead::default();
    for event in &events[..2] {
        replica = verify_event(&roster, event, &replica)
            .expect("before removal")
            .1;
    }
    assert!(matches!(
        verify_event(&roster, &events[2], &replica),
        Err(EventChainError::Removed { seq: 3, .. })
    ));
}

#[test]
fn clocks_and_version_vectors() {
    let clock = Hlc::default().tick(100);
    assert_eq!(clock.to_string(), "100-0");
    assert_eq!(clock.tick(50).to_string(), "100-1");
    assert_eq!(
        clock.tick(200),
        Hlc {
            ms: 200,
            counter: 0
        }
    );
    assert_eq!(Hlc::parse("100-1"), Some(clock.tick(50)));
    assert_eq!(Hlc::parse("x"), None);
    assert!(
        Hlc {
            ms: 400_001,
            counter: 0
        }
        .too_far_ahead(100_000)
    );
    assert!(
        !Hlc {
            ms: 400_000,
            counter: 0
        }
        .too_far_ahead(100_000)
    );

    let have = VersionVector::from([("alice".into(), 5), ("bob".into(), 2)]);
    let theirs = VersionVector::from([("alice".into(), 5), ("bob".into(), 4), ("carol".into(), 1)]);
    assert_eq!(
        missing(&have, &theirs),
        vec![("bob".into(), 3, 4), ("carol".into(), 1, 1)]
    );
}

#[test]
fn join_keys_round_trip_and_enforce_uses_expiry_and_revocation() {
    let now = chrono::Utc::now();
    let key = JoinKey::create(
        "g_shared",
        "owner",
        OwnerAddr {
            addresses: vec!["192.168.1.2:4433".into()],
            relays: vec![],
        },
        None,
        Some(1),
    );
    let text = key.encode();
    assert!(text.starts_with("cccc-group:"));
    assert_eq!(
        JoinKey::decode(&format!("  {text}\n")).expect("decode"),
        key
    );
    assert!(JoinKey::decode("cccc-direct:abc").is_err());
    assert!(!key.expired(now));

    let mut record = KeyRecord::of(&key);
    assert_eq!(
        record.admit("wrong", "k1", now),
        Err(JoinRefusal::UnknownKey)
    );
    assert_eq!(record.admit(&key.secret, "k1", now), Ok(()));
    assert_eq!(
        record.admit(&key.secret, "k1", now),
        Ok(()),
        "a retry consumes nothing"
    );
    assert_eq!(
        record.admit(&key.secret, "k2", now),
        Err(JoinRefusal::UsedUp)
    );
    record.revoked = true;
    assert_eq!(
        record.admit(&key.secret, "k1", now),
        Err(JoinRefusal::Revoked)
    );

    let expiring = JoinKey::create(
        "g_shared",
        "owner",
        OwnerAddr::default(),
        Some(now - chrono::Duration::seconds(1)),
        None,
    );
    assert!(expiring.expired(now));
    assert_eq!(
        KeyRecord::of(&expiring).admit(&expiring.secret, "k1", now),
        Err(JoinRefusal::Expired)
    );
}

#[test]
fn the_store_only_accepts_valid_successor_rosters() {
    let (alice, bob) = (instance(), instance());
    let store = SharedGroupStore::new(&alice.home, "g_shared").expect("store");
    assert!(!store.is_shared());
    assert!(SharedGroupStore::new(&alice.home, "../x").is_err());

    let first = shared(&alice, &[]);
    store.save_roster(&first).expect("first");
    assert!(store.is_shared());
    assert_eq!(
        SharedGroupStore::list(&alice.home).expect("list"),
        vec!["g_shared"]
    );
    assert!(store.save_roster(&first).is_err(), "same epoch");

    let mut next = first.clone();
    next.admit(&bob.identity.public_key_b64, "Bob")
        .expect("admit");
    next.sign(&alice.identity).expect("sign");
    store.save_roster(&next).expect("successor");
    assert_eq!(store.roster().expect("roster"), next);

    let mut state = store.state().expect("empty state");
    state.heads.insert(
        "bob".into(),
        ChainHead {
            seq: 3,
            hash: "h".into(),
        },
    );
    state.observe(Hlc { ms: 9, counter: 1 });
    state.observe(Hlc { ms: 2, counter: 0 });
    store.save_state(&state).expect("save");
    let state = store.state().expect("state");
    assert_eq!(
        state.version_vector(),
        VersionVector::from([("bob".into(), 3)])
    );
    assert_eq!(state.clock(), Hlc { ms: 9, counter: 1 });
}
