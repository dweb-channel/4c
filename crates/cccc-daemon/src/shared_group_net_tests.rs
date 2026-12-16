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
    begin_join(&bob, decoded.clone(), "Bob").expect("join");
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
    begin_join(&carol, decoded, "Carol").expect("join");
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
