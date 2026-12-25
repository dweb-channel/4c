//! Multi-instance in-memory network tests for deleting shared Groups
//! (online delete, offline owner retry across restart, unsent message catch-up,
//! rejoin without stale-leave kick, owner delete dissolving replicas, third-member view,
//! and managed member workspace cleanup).
use super::tests::{instance, started};
use super::*;
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest};
use serde_json::{Value, json};

fn fixture_actor(id: &str) -> Actor {
    let mut actor = Actor::new(id);
    actor.runtime = ActorRuntime::Custom;
    actor.command = vec!["fixture-only".into()];
    actor
}

fn store(home: &HomeLayout, group_id: &str) -> SharedGroupStore {
    SharedGroupStore::new(home, group_id).expect("shared store")
}

fn send_text(home: &HomeLayout, group_id: &str, text: &str) {
    let mut event = cccc_contracts::Event::new("chat.message", group_id);
    event.by = "user".into();
    event.data.insert("text".into(), json!(text));
    event.data.insert("to".into(), json!(["@all"]));
    let ledger = GroupStore::new(home.clone())
        .expect("groups")
        .ledger_path(group_id)
        .expect("ledger");
    cccc_core::ledger::append(&ledger, &event).expect("append");
}

fn try_send_text(home: &HomeLayout, group_id: &str, text: &str) -> io::Result<()> {
    let mut event = cccc_contracts::Event::new("chat.message", group_id);
    event.by = "user".into();
    event.data.insert("text".into(), json!(text));
    event.data.insert("to".into(), json!(["@all"]));
    let ledger = GroupStore::new(home.clone())
        .expect("groups")
        .ledger_path(group_id)
        .expect("ledger");
    cccc_core::ledger::append(&ledger, &event)
}

fn chat_texts(home: &HomeLayout, group_id: &str) -> Vec<(String, String)> {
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

fn delete_group_with(home: &HomeLayout, group_id: &str, extra: Value) -> Value {
    let mut args = json!({"group_id": group_id, "by": "user"})
        .as_object()
        .expect("object")
        .clone();
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            args.insert(k.clone(), v.clone());
        }
    }
    let response = crate::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: "group_delete".into(),
            args,
        },
    );
    assert!(response.ok, "group_delete failed: {:?}", response.error);
    Value::Object(response.result)
}

fn delete_group(home: &HomeLayout, group_id: &str) -> Value {
    delete_group_with(home, group_id, json!({}))
}

fn delete_preview(home: &HomeLayout, group_id: &str) -> Value {
    let response = crate::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: "group_delete_preview".into(),
            args: json!({"group_id": group_id, "by": "user"})
                .as_object()
                .expect("object")
                .clone(),
        },
    );
    assert!(
        response.ok,
        "group_delete_preview failed: {:?}",
        response.error
    );
    Value::Object(response.result)
}

fn clear_cooldowns_for(home: &HomeLayout) {
    cooldowns()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .retain(|(root, _), _| root != home.root());
}

async fn setup_three_members(
    temp: &tempfile::TempDir,
    label: &str,
) -> (HomeLayout, HomeLayout, HomeLayout, String) {
    let alice = instance(temp, &format!("alice-{label}"));
    let bob = instance(temp, &format!("bob-{label}"));
    let carol = instance(temp, &format!("carol-{label}"));
    started(&alice).await;
    started(&bob).await;
    started(&carol).await;

    let group = GroupStore::new(alice.clone())
        .expect("groups")
        .create(&format!("Shared {label}"), "")
        .expect("create group");
    SharedGroupStore::share(&alice, &group.group_id, "Alice").expect("share");

    let key = create_key(&alice, &group.group_id, None, Some(5)).expect("key");
    let encoded = key.encode();
    begin_join(&bob, JoinKey::decode(&encoded).unwrap(), "Bob", None).expect("bob join");
    round(&bob).await;
    begin_join(&carol, JoinKey::decode(&encoded).unwrap(), "Carol", None).expect("carol join");
    round(&carol).await;
    round(&alice).await;
    round(&bob).await;
    round(&carol).await;
    (alice, bob, carol, group.group_id)
}

#[tokio::test(flavor = "multi_thread")]
async fn member_delete_online_removes_member_and_agents_for_owner_and_third_member() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, carol, group_id) = setup_three_members(&temp, "online").await;

    GroupStore::new(bob.clone())
        .expect("groups")
        .mutate(&group_id, |doc| {
            cccc_core::actors::add(doc, fixture_actor("dev")).map(|_| ())
        })
        .expect("add bob agent");
    send_text(&bob, &group_id, "hello from bob");

    // Without an explicit `workspace_action`, deleting keeps `workspaces/<id>` by default.
    let workspace_file = bob
        .root()
        .join("workspaces")
        .join(&group_id)
        .join("keep.txt");
    std::fs::create_dir_all(workspace_file.parent().unwrap()).expect("workspace dir");
    std::fs::write(&workspace_file, b"keep my files").expect("write workspace file");

    round(&bob).await;
    round(&alice).await;
    round(&carol).await;
    round(&alice).await;
    round(&carol).await;

    let carol_doc_before = GroupStore::new(carol.clone())
        .expect("groups")
        .load(&group_id)
        .expect("carol doc");
    assert!(
        carol_doc_before.extra["shared_group"]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == "bob-dev"),
        "carol should see bob-dev before delete"
    );

    let deleted = delete_group(&bob, &group_id);
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["workspace"]["status"], "kept");

    assert!(
        GroupStore::new(bob.clone())
            .unwrap()
            .load(&group_id)
            .is_err()
    );
    assert!(!store(&bob, &group_id).is_shared());
    assert!(!departures::has_any(&bob));
    assert_eq!(std::fs::read(&workspace_file).unwrap(), b"keep my files");

    let alice_bob = store(&alice, &group_id)
        .roster()
        .expect("alice roster")
        .member("bob")
        .expect("bob entry")
        .clone();
    assert!(alice_bob.removed.is_some());
    assert!(
        GroupStore::new(alice.clone())
            .unwrap()
            .load(&group_id)
            .unwrap()
            .extra["shared_group"]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["handle"] != "bob")
    );

    round(&carol).await;
    let carol_bob = store(&carol, &group_id)
        .roster()
        .expect("carol roster")
        .member("bob")
        .expect("bob entry")
        .clone();
    assert!(carol_bob.removed.is_some());
    let carol_doc_after = GroupStore::new(carol.clone())
        .unwrap()
        .load(&group_id)
        .unwrap();
    assert!(
        carol_doc_after.extra["shared_group"]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["handle"] != "bob"),
        "carol must drop removed member's agents"
    );
    // Removed member remains in `people` with `removed: true` so history still shows their name.
    assert!(
        carol_doc_after.extra["shared_group"]["people"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["handle"] == "bob" && p["removed"] == true)
    );

    assert!(
        chat_texts(&alice, &group_id)
            .iter()
            .any(|(by, text)| by == "user:bob" && text == "hello from bob")
    );
    assert!(
        chat_texts(&carol, &group_id)
            .iter()
            .any(|(by, text)| by == "user:bob" && text == "hello from bob")
    );

    shutdown(&alice).await;
    shutdown(&bob).await;
    shutdown(&carol).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn member_delete_while_owner_offline_retries_after_restart_using_owners_seq() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, carol, group_id) = setup_three_members(&temp, "offline-owner").await;

    send_text(&bob, &group_id, "delivered before offline");
    round(&alice).await;
    assert_eq!(store(&alice, &group_id).state().unwrap().head("bob").seq, 1);
    shutdown(&alice).await;

    send_text(&bob, &group_id, "unsent while owner offline");
    let start = std::time::Instant::now();
    let deleted = delete_group(&bob, &group_id);
    assert_eq!(deleted["deleted"], true);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "delete must not stall while owner is offline"
    );

    assert!(
        GroupStore::new(bob.clone())
            .unwrap()
            .load(&group_id)
            .is_err()
    );
    assert!(!store(&bob, &group_id).is_shared());
    assert!(departures::has_any(&bob));

    round(&bob).await;
    assert!(departures::has_any(&bob));

    // Simulate Bob's daemon restarting, then bring Alice back online.
    shutdown(&bob).await;
    clear_cooldowns_for(&bob);
    started(&bob).await;
    started(&alice).await;

    round(&bob).await;
    assert!(
        !departures::has_any(&bob),
        "pending departure must be cleared once confirmed"
    );
    let removed = store(&alice, &group_id)
        .roster()
        .unwrap()
        .member("bob")
        .unwrap()
        .removed
        .clone()
        .expect("alice must mark bob removed");
    assert_eq!(removed.final_seq, 1);
    assert_eq!(
        chat_texts(&alice, &group_id),
        vec![("user:bob".into(), "delivered before offline".into())]
    );

    round(&carol).await;
    assert!(
        store(&carol, &group_id)
            .roster()
            .unwrap()
            .member("bob")
            .unwrap()
            .removed
            .is_some()
    );

    shutdown(&alice).await;
    shutdown(&bob).await;
    shutdown(&carol).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn member_delete_online_lets_owner_pull_unsent_message_before_removing() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, carol, group_id) = setup_three_members(&temp, "online-catchup").await;

    let owner_home = alice.clone();
    let owner_wake = waker(&alice);
    let owner_wake_loop = owner_wake.clone();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = stop.clone();
    let owner_task = tokio::spawn(async move {
        while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
            tokio::select! {
                () = owner_wake_loop.notified() => {
                    round(&owner_home).await;
                }
                () = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
    });

    send_text(&bob, &group_id, "last words before delete");
    let deleted = delete_group(&bob, &group_id);
    assert_eq!(deleted["deleted"], true);

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    owner_wake.notify_one();
    let _ = owner_task.await;

    let removed = store(&alice, &group_id)
        .roster()
        .unwrap()
        .member("bob")
        .unwrap()
        .removed
        .clone()
        .expect("bob removed");
    assert_eq!(removed.final_seq, 1);
    assert_eq!(
        chat_texts(&alice, &group_id),
        vec![("user:bob".into(), "last words before delete".into())]
    );
    assert!(!departures::has_any(&bob));

    shutdown(&alice).await;
    shutdown(&bob).await;
    shutdown(&carol).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rejoining_with_a_new_invitation_after_delete_is_not_kicked_by_stale_leave() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, carol, group_id) = setup_three_members(&temp, "rejoin").await;

    // 1. Offline delete leaves a pending leave; rejoining with a fresh key cancels it.
    shutdown(&alice).await;
    let deleted = delete_group(&bob, &group_id);
    assert_eq!(deleted["deleted"], true);
    assert!(departures::has_any(&bob));

    started(&alice).await;
    clear_cooldowns_for(&bob);
    let fresh_key = create_key(&alice, &group_id, None, Some(1)).expect("fresh key");
    begin_join(
        &bob,
        JoinKey::decode(&fresh_key.encode()).unwrap(),
        "Bob",
        None,
    )
    .expect("rejoin");
    assert!(
        !departures::has_any(&bob),
        "starting a rejoin must cancel the stale pending leave"
    );

    round(&bob).await;
    round(&alice).await;
    round(&bob).await;
    assert!(
        store(&alice, &group_id)
            .roster()
            .unwrap()
            .member("bob")
            .unwrap()
            .removed
            .is_none(),
        "rejoined member must remain active"
    );
    send_text(&bob, &group_id, "back again");
    round(&alice).await;
    assert!(
        chat_texts(&alice, &group_id)
            .iter()
            .any(|(_, text)| text == "back again")
    );

    // 2. Online delete removes Bob on the old share; owner re-shares (new wire_group_id)
    // and invites Bob cleanly.
    let deleted2 = delete_group(&bob, &group_id);
    assert_eq!(deleted2["deleted"], true);
    assert!(
        store(&alice, &group_id)
            .roster()
            .unwrap()
            .member("bob")
            .unwrap()
            .removed
            .is_some()
    );
    SharedGroupStore::stop_sharing(&alice, &group_id).expect("stop sharing");
    SharedGroupStore::share(&alice, &group_id, "Alice").expect("share again");
    let new_wire = SharedGroupStore::for_local(&alice, &group_id)
        .unwrap()
        .unwrap()
        .wire_id()
        .to_owned();
    assert_ne!(new_wire, group_id);
    let second_key = create_key(&alice, &new_wire, None, Some(1)).expect("second key");
    begin_join(
        &bob,
        JoinKey::decode(&second_key.encode()).unwrap(),
        "Bob",
        None,
    )
    .expect("join new share");
    round(&bob).await;
    round(&alice).await;
    assert!(
        store(&alice, &new_wire)
            .roster()
            .unwrap()
            .member("bob")
            .unwrap()
            .removed
            .is_none()
    );

    shutdown(&alice).await;
    shutdown(&bob).await;
    shutdown(&carol).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_delete_dissolves_online_and_offline_members_across_restart() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, carol, group_id) = setup_three_members(&temp, "owner-delete").await;

    send_text(&alice, &group_id, "from owner");
    round(&bob).await;
    round(&carol).await;

    shutdown(&carol).await;

    let deleted = delete_group(&alice, &group_id);
    assert_eq!(deleted["deleted"], true);

    assert!(
        GroupStore::new(alice.clone())
            .unwrap()
            .load(&group_id)
            .is_err()
    );
    assert!(!store(&alice, &group_id).is_shared());

    assert!(store(&bob, &group_id).roster().unwrap().dissolved);
    assert!(try_send_text(&bob, &group_id, "after dissolve").is_err());
    assert!(
        chat_texts(&bob, &group_id)
            .iter()
            .any(|(_, text)| text == "from owner")
    );

    assert!(departures::has_any(&alice));

    shutdown(&alice).await;
    clear_cooldowns_for(&alice);
    started(&alice).await;
    started(&carol).await;

    round(&alice).await;
    assert!(store(&carol, &group_id).roster().unwrap().dissolved);
    assert!(try_send_text(&carol, &group_id, "too late").is_err());
    assert!(
        chat_texts(&carol, &group_id)
            .iter()
            .any(|(_, text)| text == "from owner")
    );
    assert!(
        !departures::has_any(&alice),
        "pending owner dissolve must clear once every member confirmed"
    );

    shutdown(&alice).await;
    shutdown(&bob).await;
    shutdown(&carol).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn member_workspace_cleanup_handles_synced_unsynced_changed_external_and_owner_keep() {
    use cccc_core::shared_workspace_v2::checkout::Checkout;
    use cccc_core::shared_workspace_v2::store::WorkspaceStore;

    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, carol, group_id) = setup_three_members(&temp, "ws-clean").await;
    let src = temp.path().join("owner-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("README.md"), b"shared readme").unwrap();
    start_folder(&alice, &group_id, &[src], &Default::default()).expect("start folder");

    let alice_id = InstanceIdentity::load(&alice).unwrap();
    let alice_key = key_bytes(&alice_id.public_key_b64).unwrap();
    let bob_peers = load_peers(&bob, &group_id);
    let alice_addrs = bob_peers
        .addresses
        .get("alice")
        .cloned()
        .unwrap_or_default();
    workspace::pull(&bob, &group_id, alice_key, &alice_addrs)
        .await
        .expect("bob pull");
    // Close Bob's cached writer briefly to persist a local save directly, then re-open
    // via a pull/read so `delete_preview` is tested while the store lock is held too.
    workspace::close(&bob);

    let bob_managed = bob.root().join("workspaces").join(&group_id);
    let bob_project = bob_managed.join("project");
    std::fs::create_dir_all(bob_project.join(".cccc/conflicts")).unwrap();
    std::fs::create_dir_all(bob_managed.join("agent-legacy/.cccc")).unwrap();
    std::fs::write(bob_project.join("README.md"), b"shared readme").unwrap();
    std::fs::write(bob_project.join(".cccc/conflicts/c1"), b"internal").unwrap();
    let bob_folder_root = shared_dir(&bob).join(&group_id).join("folder");
    let bob_roster = store(&bob, &group_id).roster().unwrap();
    let mut ws = WorkspaceStore::open(&bob_folder_root, bob_roster).unwrap();
    // Create one saved change on Bob that Alice has not pulled yet.
    std::fs::write(bob_project.join("saved_local.txt"), b"saved on bob").unwrap();
    let bob_identity = InstanceIdentity::load(&bob).unwrap();
    let base_heads = ws.engine().heads().to_vec();
    let _ = ws
        .engine_mut()
        .create_save_from_dir(
            &bob_identity,
            "bob",
            "bob-dev",
            base_heads,
            &bob_project,
            Vec::new(),
            true,
        )
        .unwrap();
    ws.persist().unwrap();
    let new_heads = ws.engine().heads().to_vec();
    drop(ws);
    cccc_core::fs::write_secret_json(
        &bob_folder_root.join("checkouts.json"),
        &vec![Checkout {
            agent: String::new(),
            root: std::fs::canonicalize(&bob_project).unwrap(),
            base_heads: new_heads,
        }],
    )
    .unwrap();

    // While Alice has not received Bob's save (and also when Alice is offline),
    // preview must report unsynced content.
    let unreached = delete_preview(&bob, &group_id);
    assert_eq!(unreached["safe_to_delete_workspace"], false, "{unreached}");
    assert!(
        unreached["unsynced_items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["path"] == "saved_local.txt"),
        "{unreached}"
    );
    shutdown(&alice).await;
    let offline_preview = delete_preview(&bob, &group_id);
    assert_eq!(offline_preview["owner_reachable"], false);
    assert_eq!(offline_preview["safe_to_delete_workspace"], false);
    started(&alice).await;

    // Once Alice pulls Bob's save, Bob's managed workspace becomes safe to auto-delete.
    let bob_id = InstanceIdentity::load(&bob).unwrap();
    let bob_key = key_bytes(&bob_id.public_key_b64).unwrap();
    let alice_peers = load_peers(&alice, &group_id);
    let bob_addrs = alice_peers
        .addresses
        .get("bob")
        .cloned()
        .unwrap_or_default();
    workspace::pull(&alice, &group_id, bob_key, &bob_addrs)
        .await
        .expect("alice pull");

    // User-chosen external folder must never be deleted.
    let external_dir = temp.path().join("user-external");
    std::fs::create_dir_all(&external_dir).unwrap();
    std::fs::write(external_dir.join("own.txt"), b"external").unwrap();

    let preview = delete_preview(&bob, &group_id);
    assert_eq!(preview["has_managed_workspace"], true);
    assert_eq!(preview["safe_to_delete_workspace"], true, "{preview}");
    assert_eq!(preview["unsynced_total"], 0);
    let fp = preview["workspace_fingerprint"]
        .as_str()
        .expect("fp")
        .to_owned();

    // Confirm a local edit makes preview unsafe, then restore to verify auto-delete works.
    std::fs::write(bob_project.join("late.txt"), b"written after preview").unwrap();
    let dirty_preview = delete_preview(&bob, &group_id);
    assert_eq!(dirty_preview["safe_to_delete_workspace"], false);
    assert!(
        dirty_preview["unsynced_items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["path"] == "project/late.txt"),
        "{dirty_preview}"
    );
    std::fs::remove_file(bob_project.join("late.txt")).unwrap();
    let clean_preview = delete_preview(&bob, &group_id);
    assert_eq!(clean_preview["safe_to_delete_workspace"], true);
    assert_eq!(clean_preview["workspace_fingerprint"], fp);

    let res = delete_group_with(
        &bob,
        &group_id,
        json!({"workspace_action": "auto", "workspace_fingerprint": fp}),
    );
    assert_eq!(res["deleted"], true);
    assert_eq!(res["workspace"]["status"], "deleted", "{res}");
    assert!(
        !bob_managed.exists(),
        "synced managed workspace must be deleted"
    );
    assert_eq!(
        std::fs::read(external_dir.join("own.txt")).unwrap(),
        b"external"
    );

    // Case B: Ignored directory collapsed to one row, .env listed, and change between
    // preview and delete causes `kept_changed` even when caller asks to delete.
    let carol_peers = load_peers(&carol, &group_id);
    let carol_alice_addrs = carol_peers
        .addresses
        .get("alice")
        .cloned()
        .unwrap_or_default();
    workspace::pull(&carol, &group_id, alice_key, &carol_alice_addrs)
        .await
        .expect("carol pull");

    let carol_managed = carol.root().join("workspaces").join(&group_id);
    let carol_project = carol_managed.join("project");
    std::fs::create_dir_all(carol_project.join("node_modules/pkg")).unwrap();
    std::fs::write(carol_project.join(".gitignore"), b"node_modules/\n").unwrap();
    std::fs::write(carol_project.join("node_modules/pkg/a.js"), b"1").unwrap();
    std::fs::write(carol_project.join(".env"), b"SECRET=1").unwrap();
    std::fs::write(carol_project.join("README.md"), b"shared readme").unwrap();
    let carol_folder_root = shared_dir(&carol).join(&group_id).join("folder");
    let carol_roster = store(&carol, &group_id).roster().unwrap();
    // Deliberately keep Carol's `WorkspaceStore` open in `workspace::SLOTS` (holding `store.lock`)
    // to verify `read_engine` audits cleanly without `WouldBlock`.
    let carol_engine = WorkspaceStore::read_engine(&carol_folder_root, carol_roster).unwrap();
    cccc_core::fs::write_secret_json(
        &carol_folder_root.join("checkouts.json"),
        &vec![Checkout {
            agent: String::new(),
            root: std::fs::canonicalize(&carol_project).unwrap(),
            base_heads: carol_engine.heads().to_vec(),
        }],
    )
    .unwrap();

    let carol_preview = delete_preview(&carol, &group_id);
    assert_eq!(carol_preview["safe_to_delete_workspace"], false);
    let paths: Vec<&str> = carol_preview["unsynced_items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["path"].as_str())
        .collect();
    assert!(paths.contains(&"node_modules/"), "{paths:?}");
    assert!(paths.contains(&".env"), "{paths:?}");
    let carol_fp = carol_preview["workspace_fingerprint"]
        .as_str()
        .unwrap()
        .to_owned();

    std::fs::write(carol_project.join("new_note.md"), b"do not lose me").unwrap();
    let carol_res = delete_group_with(
        &carol,
        &group_id,
        json!({"workspace_action": "delete", "workspace_fingerprint": carol_fp}),
    );
    assert_eq!(carol_res["deleted"], true);
    assert_eq!(
        carol_res["workspace"]["status"], "kept_changed",
        "{carol_res}"
    );
    assert!(carol_project.join("new_note.md").is_file());

    // Case C: Owner deleting shared Group always keeps owner's `workspaces/<wire>`.
    let owner_ws_dir = alice
        .root()
        .join("workspaces")
        .join(&group_id)
        .join("project");
    std::fs::create_dir_all(&owner_ws_dir).unwrap();
    std::fs::write(owner_ws_dir.join("only_copy.txt"), b"owner merged result").unwrap();
    let owner_preview = delete_preview(&alice, &group_id);
    assert_eq!(owner_preview["is_owner"], true);
    assert_eq!(owner_preview["has_managed_workspace"], false);
    let owner_res = delete_group_with(&alice, &group_id, json!({"workspace_action": "auto"}));
    assert_eq!(owner_res["deleted"], true);
    assert_eq!(
        owner_res["workspace"]["status"], "kept_owner",
        "{owner_res}"
    );
    assert_eq!(
        std::fs::read(owner_ws_dir.join("only_copy.txt")).unwrap(),
        b"owner merged result"
    );

    shutdown(&alice).await;
    shutdown(&bob).await;
    shutdown(&carol).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn member_leave_keeps_retrying_on_still_catching_up_and_rejoin_waits_for_inflight_leave() {
    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, carol, group_id) = setup_three_members(&temp, "retry-race").await;

    // Start a shared folder on Alice so `workspace::may_leave` initially refuses with
    // "the owner is still catching up with this member" on the first Leave attempt.
    let src = temp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.txt"), b"v1").unwrap();
    start_folder(&alice, &group_id, &[src], &Default::default()).expect("start folder");

    shutdown(&alice).await;
    let deleted = delete_group(&bob, &group_id);
    assert_eq!(deleted["deleted"], true);
    assert!(departures::has_any(&bob));

    started(&alice).await;
    clear_cooldowns_for(&bob);
    round(&bob).await;
    assert!(
        departures::has_any(&bob),
        "still-catching-up refusal is not terminal and must keep pending departure"
    );

    // Verify `begin_join` waits for any in-flight Leave lock before clearing the record.
    let lock = departures::in_flight_lock_for_test(&bob, &group_id);
    let held = lock.lock_owned().await;
    let fresh_key = create_key(&alice, &group_id, None, Some(1)).expect("key");
    let bob_clone = bob.clone();
    let encoded = fresh_key.encode();
    let join_done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let join_done_bg = join_done.clone();
    let join_task = tokio::task::spawn_blocking(move || {
        begin_join(&bob_clone, JoinKey::decode(&encoded).unwrap(), "Bob", None).expect("rejoin");
        join_done_bg.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        !join_done.load(std::sync::atomic::Ordering::SeqCst),
        "begin_join must wait while an in-flight Leave holds the lock"
    );
    drop(held);
    join_task.await.expect("join task");
    assert!(join_done.load(std::sync::atomic::Ordering::SeqCst));
    assert!(
        !departures::has_any(&bob),
        "pending leave must be cleared once in-flight Leave finished"
    );

    shutdown(&alice).await;
    shutdown(&bob).await;
    shutdown(&carol).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_delete_succeeds_when_background_save_runs_without_file_changes() {
    use cccc_core::shared_workspace_v2::checkout::Checkout;
    use cccc_core::shared_workspace_v2::store::WorkspaceStore;

    let temp = tempfile::tempdir().expect("temp");
    let (alice, bob, carol, group_id) = setup_three_members(&temp, "bg-save-delete").await;
    let src = temp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("README.md"), b"v1").unwrap();
    start_folder(&alice, &group_id, &[src], &Default::default()).expect("start folder");

    let alice_id = InstanceIdentity::load(&alice).unwrap();
    let alice_key = key_bytes(&alice_id.public_key_b64).unwrap();
    let bob_peers = load_peers(&bob, &group_id);
    let alice_addrs = bob_peers
        .addresses
        .get("alice")
        .cloned()
        .unwrap_or_default();
    workspace::pull(&bob, &group_id, alice_key, &alice_addrs)
        .await
        .expect("bob pull");
    workspace::close(&bob);

    let bob_managed = bob.root().join("workspaces").join(&group_id);
    let bob_project = bob_managed.join("project");
    std::fs::create_dir_all(&bob_project).unwrap();
    std::fs::write(bob_project.join("README.md"), b"v1").unwrap();
    std::fs::write(bob_project.join("draft.txt"), b"unsaved local edit").unwrap();
    let bob_folder_root = shared_dir(&bob).join(&group_id).join("folder");
    let bob_roster = store(&bob, &group_id).roster().unwrap();
    let ws = WorkspaceStore::open(&bob_folder_root, bob_roster.clone()).unwrap();
    let base_heads = ws.engine().heads().to_vec();
    drop(ws);
    cccc_core::fs::write_secret_json(
        &bob_folder_root.join("checkouts.json"),
        &vec![Checkout {
            agent: String::new(),
            root: std::fs::canonicalize(&bob_project).unwrap(),
            base_heads: base_heads.clone(),
        }],
    )
    .unwrap();

    let preview = delete_preview(&bob, &group_id);
    assert_eq!(preview["safe_to_delete_workspace"], false);
    let fp = preview["workspace_fingerprint"]
        .as_str()
        .expect("fp")
        .to_owned();

    // Background sync saves `draft.txt` while the dialog stays open; files on disk do not change.
    let mut ws = WorkspaceStore::open(&bob_folder_root, bob_roster).unwrap();
    let bob_identity = InstanceIdentity::load(&bob).unwrap();
    let _ = ws
        .engine_mut()
        .create_save_from_dir(
            &bob_identity,
            "bob",
            "bob-dev",
            base_heads,
            &bob_project,
            Vec::new(),
            true,
        )
        .unwrap();
    ws.persist().unwrap();
    drop(ws);

    let res = delete_group_with(
        &bob,
        &group_id,
        json!({"workspace_action": "delete", "workspace_fingerprint": fp}),
    );
    assert_eq!(res["deleted"], true);
    assert_eq!(res["workspace"]["status"], "deleted", "{res}");
    assert!(
        !bob_managed.exists(),
        "explicit delete must succeed when only background sync state advanced"
    );

    shutdown(&alice).await;
    shutdown(&bob).await;
    shutdown(&carol).await;
}
