//! The join handshake and sync loop over an in-memory endpoint: two homes in one
//! process, addressed by loopback "addresses" that map to each home's inbound.
use super::*;
use std::sync::Mutex as StdMutex;

type Listener = (HomeLayout, [u8; 32], Arc<dyn SharedGroupInbound>);

struct MemoryHost {
    inbound: StdMutex<BTreeMap<u16, Listener>>,
}

impl SharedGroupHost for MemoryHost {
    fn start(
        &self,
        home: HomeLayout,
        seed: [u8; 32],
        _port: u16,
        inbound: Arc<dyn SharedGroupInbound>,
    ) -> BoxFuture<'static, anyhow::Result<u16>> {
        let mut all = self.inbound.lock().expect("hosts");
        let port = all
            .iter()
            .find(|(_, (existing, _, _))| existing.root() == home.root())
            .map(|(port, _)| *port)
            .unwrap_or(40_000 + all.len() as u16);
        let public = InstanceIdentity::load(&home)
            .expect("identity")
            .public_key_b64;
        let _ = seed;
        all.insert(port, (home, key_bytes(&public).expect("key"), inbound));
        Box::pin(async move { Ok(port) })
    }

    fn stop(&self, _home: HomeLayout) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    fn send(
        &self,
        home: HomeLayout,
        peer_key: [u8; 32],
        addresses: Vec<SocketAddr>,
        _relays: Vec<String>,
        request: Vec<u8>,
    ) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        let all = self.inbound.lock().expect("hosts");
        let caller = all
            .values()
            .find(|(existing, _, _)| existing.root() == home.root())
            .map(|(_, key, _)| *key)
            .expect("caller started");
        let target = addresses
            .iter()
            .find_map(|address| all.get(&address.port()))
            .filter(|(_, key, _)| *key == peer_key)
            .map(|(_, _, inbound)| inbound.clone());
        drop(all);
        Box::pin(async move {
            let inbound = target.ok_or("unreachable")?;
            inbound.handle(caller, request).await
        })
    }
}

fn memory_host() -> Arc<MemoryHost> {
    static HOST: OnceLock<Arc<MemoryHost>> = OnceLock::new();
    HOST.get_or_init(|| {
        let host = Arc::new(MemoryHost {
            inbound: StdMutex::new(BTreeMap::new()),
        });
        register(host.clone());
        host
    })
    .clone()
}

fn instance(temp: &tempfile::TempDir, name: &str) -> HomeLayout {
    let home = HomeLayout::from_path(temp.path().join(name)).expect("home");
    home.initialize().expect("initialize");
    InstanceIdentity::load_or_create(&home).expect("identity");
    home
}

async fn started(home: &HomeLayout) {
    let host: Arc<dyn SharedGroupHost> = memory_host();
    assert!(start(&host, home).await);
}

fn send(home: &HomeLayout, group_id: &str, text: &str) {
    let mut event = cccc_contracts::Event::new("chat.message", group_id);
    event.by = "user".into();
    event.data.insert("text".into(), serde_json::json!(text));
    event.data.insert("to".into(), serde_json::json!(["@all"]));
    let ledger = GroupStore::new(home.clone())
        .expect("groups")
        .ledger_path(group_id)
        .expect("ledger");
    cccc_core::ledger::append(&ledger, &event).expect("append");
}

fn texts(home: &HomeLayout, group_id: &str) -> Vec<(String, String)> {
    let ledger = GroupStore::new(home.clone())
        .expect("groups")
        .ledger_path(group_id)
        .expect("ledger");
    cccc_core::ledger::read_all(&ledger)
        .expect("read")
        .into_iter()
        .filter(|event| event.kind == "chat.message")
        .map(|event| {
            (
                event.by,
                event.data["text"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_joins_with_a_key_and_both_replicas_converge() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob) = (instance(&temp, "alice"), instance(&temp, "bob"));
    started(&alice).await;
    started(&bob).await;

    let group = GroupStore::new(alice.clone())
        .expect("groups")
        .create("Launch", "")
        .expect("group");
    let identity = InstanceIdentity::load(&alice).expect("identity");
    let mut roster = Roster::create(&group.group_id, &identity.public_key_b64, "Alice", "");
    roster.sign(&identity).expect("sign");
    SharedGroupStore::new(&alice, &group.group_id)
        .expect("store")
        .save_roster(&roster)
        .expect("share");
    send(&alice, &group.group_id, "before bob");

    let key = create_key(&alice, &group.group_id, None, Some(1)).expect("key");
    let decoded = JoinKey::decode(&key.encode()).expect("decode");
    begin_join(&bob, decoded.clone(), "Bob", None).expect("join");
    round(&bob).await;

    assert!(joining(&bob).is_empty(), "{:?}", joining(&bob));
    let at_bob = GroupStore::new(bob.clone())
        .expect("groups")
        .load(&group.group_id)
        .expect("replica");
    assert_eq!(at_bob.title, "Launch");
    round(&bob).await;
    assert_eq!(
        texts(&bob, &group.group_id),
        vec![("user:alice".into(), "before bob".into())]
    );

    send(&bob, &group.group_id, "hi from bob");
    round(&alice).await;
    assert_eq!(
        texts(&alice, &group.group_id),
        vec![
            ("user".into(), "before bob".into()),
            ("user:bob".into(), "hi from bob".into()),
        ]
    );

    // The single-use key is spent; a retry from Bob's own instance is still fine.
    let carol = instance(&temp, "carol");
    started(&carol).await;
    begin_join(&carol, decoded, "Carol", None).expect("join");
    round(&carol).await;
    let refused = joining(&carol);
    assert_eq!(refused.len(), 1);
    assert!(refused[0].refused);
    assert!(
        GroupStore::new(carol.clone())
            .expect("groups")
            .load(&group.group_id)
            .is_err(),
        "a refused join creates no replica"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_members_can_sync_or_fetch() {
    let temp = tempfile::tempdir().expect("temp");
    let alice = instance(&temp, "alice2");
    let group = GroupStore::new(alice.clone())
        .expect("groups")
        .create("Private", "")
        .expect("group");
    let identity = InstanceIdentity::load(&alice).expect("identity");
    let mut roster = Roster::create(&group.group_id, &identity.public_key_b64, "Alice", "");
    roster.sign(&identity).expect("sign");
    SharedGroupStore::new(&alice, &group.group_id)
        .expect("store")
        .save_roster(&roster)
        .expect("share");
    let stranger = [7_u8; 32];
    for request in [
        Request::Fetch {
            group_id: group.group_id.clone(),
            author: "alice".into(),
            from_seq: 1,
            limit: 10,
        },
        Request::Sync {
            group_id: group.group_id.clone(),
            roster: roster.clone(),
            vv: VersionVector::new(),
            addresses: vec![],
        },
        Request::Join {
            group_id: group.group_id.clone(),
            key_id: "sgk-unknown".into(),
            secret: "nope".into(),
            name: "Mallory".into(),
            addresses: vec![],
        },
    ] {
        assert!(matches!(
            answer(&alice, stranger, request),
            Response::Refused { .. }
        ));
    }
}

fn try_send(home: &HomeLayout, group_id: &str, text: &str) -> io::Result<()> {
    let mut event = cccc_contracts::Event::new("chat.message", group_id);
    event.by = "user".into();
    event.data.insert("text".into(), serde_json::json!(text));
    event.data.insert("to".into(), serde_json::json!(["@all"]));
    let ledger = GroupStore::new(home.clone())?.ledger_path(group_id)?;
    cccc_core::ledger::append(&ledger, &event).map(|_| ())
}

/// Alice owns a shared Group that Bob has joined; both replicas are in step.
async fn alice_and_bob(temp: &tempfile::TempDir, tag: &str) -> (HomeLayout, HomeLayout, String) {
    let (alice, bob) = (
        instance(temp, &format!("alice-{tag}")),
        instance(temp, &format!("bob-{tag}")),
    );
    started(&alice).await;
    started(&bob).await;
    let group = GroupStore::new(alice.clone())
        .expect("groups")
        .create("Team", "")
        .expect("group");
    let identity = InstanceIdentity::load(&alice).expect("identity");
    let mut roster = Roster::create(&group.group_id, &identity.public_key_b64, "Alice", "");
    roster.sign(&identity).expect("sign");
    SharedGroupStore::new(&alice, &group.group_id)
        .expect("store")
        .save_roster(&roster)
        .expect("share");
    let key = create_key(&alice, &group.group_id, None, None).expect("key");
    let checkout = temp.path().join(format!("checkout-{tag}"));
    std::fs::create_dir_all(&checkout).expect("checkout");
    let checkout = checkout.canonicalize().expect("canonical");
    begin_join(&bob, key, "Bob", Some(checkout.display().to_string())).expect("join");
    round(&bob).await;
    assert!(joining(&bob).is_empty(), "{:?}", joining(&bob));
    let replica = GroupStore::new(bob.clone())
        .expect("groups")
        .load(&group.group_id)
        .expect("replica");
    assert!(
        !replica.active_scope_key.is_empty(),
        "the directory chosen at join is attached"
    );
    (alice, bob, group.group_id)
}

fn store(home: &HomeLayout, group_id: &str) -> SharedGroupStore {
    SharedGroupStore::new(home, group_id).expect("store")
}

fn bob_entry(home: &HomeLayout, group_id: &str) -> cccc_core::shared_group::RosterMember {
    store(home, group_id)
        .roster()
        .expect("roster")
        .member("bob")
        .cloned()
        .expect("bob is listed")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leaving_member_is_removed_only_after_the_owner_holds_its_last_event() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, group_id) = alice_and_bob(&temp, "leave").await;
    send(&bob, &group_id, "last words");
    store(&bob, &group_id).set_leaving().expect("leave");
    assert!(
        try_send(&bob, &group_id, "too late").is_err(),
        "a leaving member stops writing at once"
    );

    // Alice has not pulled "last words" yet, so she defers the removal.
    round(&bob).await;
    assert!(bob_entry(&alice, &group_id).removed.is_none());

    round(&alice).await;
    round(&bob).await;
    let removed = bob_entry(&alice, &group_id).removed.expect("bob removed");
    assert_eq!(removed.final_seq, 1);
    assert!(
        bob_entry(&bob, &group_id).removed.is_some(),
        "bob learns it"
    );
    assert_eq!(
        texts(&alice, &group_id),
        vec![("user:bob".into(), "last words".into())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_member_learns_it_on_its_next_sync_and_turns_read_only() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, group_id) = alice_and_bob(&temp, "remove").await;
    owner_change(&alice, &group_id, |roster, state| {
        roster.remove("bob", state.head("bob").seq)
    })
    .expect("remove");
    assert!(
        owner_change(&bob, &group_id, |roster, _| {
            roster.dissolve();
            Ok(())
        })
        .is_err(),
        "only the owner changes the roster"
    );

    round(&bob).await;
    assert!(bob_entry(&bob, &group_id).removed.is_some());
    assert!(try_send(&bob, &group_id, "still here?").is_err());
    let doc = GroupStore::new(bob.clone())
        .expect("groups")
        .load(&group_id)
        .expect("replica stays");
    assert_eq!(doc.extra["shared_group"]["read_only"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn dissolving_turns_every_replica_read_only() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, group_id) = alice_and_bob(&temp, "dissolve").await;
    owner_change(&alice, &group_id, |roster, _| {
        roster.dissolve();
        Ok(())
    })
    .expect("dissolve");
    assert!(try_send(&alice, &group_id, "anyone?").is_err());

    round(&bob).await;
    assert!(store(&bob, &group_id).roster().expect("roster").dissolved);
    assert!(try_send(&bob, &group_id, "hello?").is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_members_agents_are_addressable_from_the_other_replicas() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, group_id) = alice_and_bob(&temp, "agents").await;
    let add = |home: &HomeLayout, id: &str| {
        GroupStore::new(home.clone())
            .expect("groups")
            .mutate(&group_id, |doc| {
                cccc_core::actors::add(doc, cccc_contracts::Actor::new(id)).map(|_| ())
            })
    };
    assert!(
        add(&bob, "helper").is_err(),
        "bob's agents carry his handle"
    );
    add(&bob, "bob-dev").expect("bob-dev");

    round(&bob).await; // publishes bob-dev's card
    round(&alice).await; // pulls it
    let at_alice = GroupStore::new(alice.clone())
        .expect("groups")
        .load(&group_id)
        .expect("group");
    let agents: Vec<_> = cccc_core::actors::shared_agents(&at_alice)
        .cloned()
        .collect();
    assert_eq!(agents.len(), 1, "{agents:?}");
    assert_eq!(agents[0]["id"], "bob-dev");
    assert_eq!(agents[0]["handle"], "bob");
    assert_eq!(
        cccc_core::actors::resolve_recipients(&at_alice, &["bob-dev".into()]).expect("resolves"),
        vec!["bob-dev".to_owned()]
    );
    assert!(
        add(&alice, "bob-x").is_err(),
        "alice cannot take bob's prefix"
    );

    let mut event = cccc_contracts::Event::new("chat.message", &group_id);
    event.by = "user".into();
    event.data.insert("text".into(), serde_json::json!("ping"));
    event
        .data
        .insert("to".into(), serde_json::json!(["bob-dev"]));
    let ledger = GroupStore::new(alice.clone())
        .expect("groups")
        .ledger_path(&group_id)
        .expect("ledger");
    cccc_core::ledger::append(&ledger, &event).expect("append");
    round(&bob).await;
    let at_bob = cccc_core::ledger::read_all(
        &GroupStore::new(bob.clone())
            .expect("groups")
            .ledger_path(&group_id)
            .expect("ledger"),
    )
    .expect("read");
    let ping = at_bob
        .iter()
        .find(|event| event.data.get("text") == Some(&serde_json::json!("ping")))
        .expect("ping replicated");
    assert_eq!(ping.data["to"], serde_json::json!(["bob-dev"]));

    // Removing the agent withdraws its card everywhere.
    GroupStore::new(bob.clone())
        .expect("groups")
        .mutate(&group_id, |doc| {
            cccc_core::actors::remove(doc, "bob-dev").map(|_| ())
        })
        .expect("remove");
    round(&bob).await;
    round(&alice).await;
    let at_alice = GroupStore::new(alice.clone())
        .expect("groups")
        .load(&group_id)
        .expect("group");
    assert_eq!(cccc_core::actors::shared_agents(&at_alice).count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sync_from_a_member_ends_its_retry_wait() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, group_id) = alice_and_bob(&temp, "cooldown").await;
    let alice_key = key_bytes(
        &InstanceIdentity::load(&alice)
            .expect("identity")
            .public_key_b64,
    )
    .expect("key");
    note_reach(&bob, alice_key, false);
    assert!(!due(&bob, alice_key), "alice was unreachable, so bob waits");
    let roster = store(&alice, &group_id).roster().expect("roster");
    let synced = answer(
        &bob,
        alice_key,
        Request::Sync {
            group_id: group_id.clone(),
            roster,
            vv: VersionVector::new(),
            addresses: vec![],
        },
    );
    assert!(matches!(synced, Response::Synced { .. }));
    assert!(due(&bob, alice_key), "alice is back, so bob pulls at once");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_sync_does_not_wake_the_receiver() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, group_id) = alice_and_bob(&temp, "idle").await;
    round(&bob).await;
    round(&alice).await;
    let alice_key = key_bytes(
        &InstanceIdentity::load(&alice)
            .expect("identity")
            .public_key_b64,
    )
    .expect("key");
    let sync = |vv: VersionVector| Request::Sync {
        group_id: group_id.clone(),
        roster: store(&alice, &group_id).roster().expect("roster"),
        vv,
        addresses: vec![],
    };
    // Drain any wake left over from the setup.
    let _ = tokio::time::timeout(Duration::from_millis(20), waker(&bob).notified()).await;
    let same = store(&alice, &group_id)
        .state()
        .expect("state")
        .version_vector();
    let _ = answer(&bob, alice_key, sync(same.clone()));
    assert!(
        tokio::time::timeout(Duration::from_millis(50), waker(&bob).notified())
            .await
            .is_err(),
        "nothing to pull, so no wake: two idle members must not wake each other"
    );
    let mut ahead = same;
    let next = {
        let seq = ahead.entry("alice".into()).or_default();
        *seq += 1;
        *seq
    };
    // Bob already holds alice's next event, waiting for his clock (§10): only
    // time releases it, so the sync is no reason to wake.
    let held = bob
        .root()
        .join("state/shared_groups")
        .join(&group_id)
        .join("pending")
        .join(format!("alice-{next:020}.json"));
    std::fs::create_dir_all(held.parent().expect("dir")).expect("pending");
    std::fs::write(&held, b"{}").expect("hold");
    let _ = answer(&bob, alice_key, sync(ahead.clone()));
    assert!(
        tokio::time::timeout(Duration::from_millis(50), waker(&bob).notified())
            .await
            .is_err(),
        "an event held for the clock is not news"
    );
    std::fs::remove_file(&held).expect("release");
    let _ = answer(&bob, alice_key, sync(ahead));
    assert!(
        tokio::time::timeout(Duration::from_millis(50), waker(&bob).notified())
            .await
            .is_ok(),
        "alice holds something bob lacks, so bob pulls now"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_member_never_takes_an_existing_agents_prefix() {
    let temp = tempfile::tempdir().expect("temp");
    let alice = instance(&temp, "alice-prefix");
    let bob = instance(&temp, "bob-prefix");
    started(&alice).await;
    started(&bob).await;
    let group = GroupStore::new(alice.clone())
        .expect("groups")
        .create("Team", "")
        .expect("group");
    GroupStore::new(alice.clone())
        .expect("groups")
        .mutate(&group.group_id, |doc| {
            cccc_core::actors::add(doc, cccc_contracts::Actor::new("bob-dev")).map(|_| ())
        })
        .expect("alice's own bob-dev");
    let identity = InstanceIdentity::load(&alice).expect("identity");
    let mut roster = Roster::create(&group.group_id, &identity.public_key_b64, "Alice", "");
    roster.sign(&identity).expect("sign");
    store(&alice, &group.group_id)
        .save_roster(&roster)
        .expect("share");
    round(&alice).await; // publishes bob-dev's card as alice's
    let key = create_key(&alice, &group.group_id, None, None).expect("key");
    begin_join(&bob, key, "Bob", None).expect("join");
    round(&bob).await;
    let roster = store(&bob, &group.group_id).roster().expect("roster");
    let own = InstanceIdentity::load(&bob)
        .expect("identity")
        .public_key_b64;
    assert_eq!(roster.member_by_key(&own).expect("bob").handle, "bob2");
    round(&bob).await; // pulls alice's history, the bob-dev card included
    assert!(
        recent_errors(&bob, &group.group_id).is_empty(),
        "{:?}",
        recent_errors(&bob, &group.group_id)
    );
    let at_bob = GroupStore::new(bob.clone())
        .expect("groups")
        .load(&group.group_id)
        .expect("replica");
    assert!(cccc_core::actors::shared_agents(&at_bob).any(|agent| agent["id"] == "bob-dev"));
}

#[test]
fn relay_urls_travel_with_the_addresses() {
    assert_eq!(
        relay_url("https://relay.example.com").as_deref(),
        Some("https://relay.example.com/")
    );
    assert_eq!(relay_url("10.0.0.2:4433"), None);
    assert_eq!(relay_url("http://relay.example.com/"), None, "HTTPS only");
    assert_eq!(relay_url("https://relay.example.com/other"), None);
    let temp = tempfile::tempdir().expect("temp");
    let home = instance(&temp, "peers");
    let advertised: Vec<String> = [
        "10.0.0.2:4433",
        "https://a.example.com/",
        "https://b.example.com/",
        "https://c.example.com/",
        "not an address",
    ]
    .map(String::from)
    .to_vec();
    note_peer(&home, "g_x", "bob", &advertised);
    assert_eq!(
        load_peers(&home, "g_x").addresses["bob"],
        [
            "10.0.0.2:4433",
            "https://a.example.com/",
            "https://b.example.com/"
        ]
    );
}
