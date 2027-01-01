use super::*;

fn test_pty(path: &std::path::Path, actor: &ActorRef) -> PreparedLaunch {
    PreparedLaunch::Pty {
        spec: cccc_runtime::LaunchSpec {
            group_id: actor.group_id.clone(),
            actor_id: actor.actor_id.clone(),
            runner: cccc_contracts::RunnerKind::Pty,
            command: vec!["sleep".into(), "60".into()],
            cwd: path.into(),
            env: Default::default(),
            cols: 80,
            rows: 24,
        },
        history: cccc_runtime::HistoryConfig {
            path: path.join("history"),
            max_bytes: 4096,
            hot_bytes: 4096,
            persist: false,
        },
        launch: cccc_runtime::ActorLaunch {
            runtime: cccc_contracts::ActorRuntime::Custom,
            submit: cccc_contracts::Actor::new(&actor.actor_id).submit,
        },
        preamble: String::new(),
    }
}

#[test]
fn a_setup_exit_and_a_later_managed_exit_share_only_the_registration() {
    use crate::ops::actor_runtime::{OwnerIdentity, OwnerState, RegisteredOwner};

    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("lock")
        .expect("fixture home exclusive");
    initialize(&home).expect("controller");
    let controller = for_home(&home).expect("fixture controller");
    let client = Arc::new(Client::disconnected(super::super::transport::Address {
        owner_id: "owner".into(),
        instance: "fixture".into(),
        contract: super::super::protocol::CONTRACT,
        pid: std::process::id(),
        socket: temp.path().join("unused.sock"),
    }));
    let mut owner: OwnerSnapshot =
        serde_json::from_str(include_str!("fixtures/contract1/snapshot.json")).expect("snapshot");
    let mut snapshot = owner.actors.remove(0);
    let generation = snapshot
        .actor
        .generation
        .take()
        .expect("managed generation");
    snapshot.owner = Some(RegisteredOwner {
        identity: OwnerIdentity::Managed { generation: None },
        state: OwnerState::Holding,
    });
    snapshot.managed_status = None;
    let terminal = snapshot.terminal.as_mut().expect("terminal");
    terminal.running = false;
    terminal.exit_code = Some(0);
    let operation = OperationId {
        instance: client.address.instance.clone(),
        epoch: 1,
        sequence: 1,
    };
    let observe = |snapshot: &ActorSnapshot| {
        let mut observed = OwnerObservations::default();
        observe_exit(&mut observed, &controller, &client, snapshot).expect("observe");
        observed
    };
    let pending = controller
        .remember_start(&client, &snapshot.actor, &operation, Weak::new())
        .expect("pending setup");
    assert!(observe(&snapshot).exited_terminals[0].confirmed.is_none());
    replace_start(&controller, &pending, Some(snapshot.actor.clone())).expect("register setup");
    let setup = observe(&snapshot);
    let slot = setup.exited_terminals[0]
        .confirmed
        .as_ref()
        .expect("registered setup");
    assert!(setup.provider_exits.is_empty());

    // A detached viewer can remain after the managed status disappears,
    // including the interval before the reader confirms a provider exit.
    snapshot.actor.generation = Some(generation.clone());
    let viewer = snapshot.terminal.as_mut().expect("viewer");
    viewer.started_at = "2026-11-19T01:04:00Z".into();
    viewer.exit_code = Some(1);
    snapshot.owner.as_mut().expect("owner").identity = OwnerIdentity::Managed {
        generation: Some(generation),
    };
    assert!(observe(&snapshot).exit_group_ids().is_empty());
    snapshot.provider_exited = true;
    let exited = observe(&snapshot);
    assert!(exited.exited_terminals.is_empty());
    assert_eq!(exited.provider_exits.len(), 1);
    assert!(Arc::ptr_eq(
        slot,
        exited.provider_exits[0]
            .confirmed
            .as_ref()
            .expect("provider")
    ));
    snapshot.actor.actor_created_at.push_str("-replacement");
    assert!(observe(&snapshot).provider_exits[0].confirmed.is_none());
    controller
        .confirm_stop(&pending)
        .expect("release registration");
    finish(&home, ShutdownMode::Stop, "fixture-shutdown".into()).expect("clean fixture owner");
}

#[test]
fn maintenance_leaves_a_completed_start_to_the_waiting_caller() {
    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("lock")
        .expect("fixture home exclusive");
    initialize(&home).expect("controller");
    let controller = for_home(&home).expect("fixture controller");
    enum Reply {
        Read,
        Lost,
        Invalid,
    }
    for (index, stop, reply) in [
        (0, false, Reply::Read),
        (1, true, Reply::Read),
        (2, true, Reply::Lost),
        (3, true, Reply::Invalid),
    ] {
        let actor = ActorRef {
            group_id: format!("g_waiting_{index}"),
            actor_id: "peer".into(),
            actor_created_at: "created".into(),
            generation: None,
        };
        let route = || {
            controller
                .registration(&actor.group_id, &actor.actor_id)
                .expect("route")
        };
        let mut observed = None;
        let result = start_with_wait(
            &home,
            actor.clone(),
            test_pty(temp.path(), &actor),
            |client, id| {
                let finished = client.wait(id, Duration::from_secs(10))?;
                let live: ActorSnapshot = serde_json::from_value(finished).expect("finished Start");
                let pending = route().expect("pending registration");
                assert_eq!(pending.pending_start(), Some(id));
                observe_owners_for_maintenance(&home)?;
                assert!(route().is_some_and(|r| Arc::ptr_eq(&r, &pending)));
                assert_eq!(
                    resolve_start(&controller, &actor)
                        .expect_err("the original caller is waiting")
                        .kind(),
                    io::ErrorKind::WouldBlock
                );
                if stop {
                    perform(
                        &live.actor,
                        Mutation::Stop {
                            actor: live.actor.clone(),
                        },
                    )?;
                    assert!(route().is_some_and(|r| Arc::ptr_eq(&r, &pending)));
                    assert!(snapshot(&actor.group_id, &actor.actor_id)?.is_none());
                }
                observed = Some((pending.client.clone(), id.clone()));
                match reply {
                    Reply::Read => client.wait(id, Duration::from_secs(1)),
                    Reply::Lost => Err(io::Error::other("fixture lost Start reply")),
                    Reply::Invalid => Ok(serde_json::json!({})),
                }
            },
        );
        let (client, id) = observed.expect("observed Start");
        match reply {
            Reply::Read => {
                result.expect("the original caller receives its reply");
            }
            Reply::Lost => assert!(
                matches!(result, Err(ref error) if error.to_string() == "fixture lost Start reply")
            ),
            Reply::Invalid => {
                // Decoding a malformed result exits before the caller can settle it.
                assert!(result.is_err());
                assert!(route().is_some_and(|entry| entry.pending_start() == Some(&id)));
                assert!(matches!(
                    client.query(&id).expect("unread result"),
                    OperationState::Finished { result: Ok(_) }
                ));
                observe_owners_for_maintenance(&home).expect("recover abandoned Start");
            }
        }
        assert_eq!(
            client.query(&id).expect("receipt after settlement"),
            OperationState::Unknown
        );
        if stop {
            assert!(route().is_none());
        } else {
            let registered = route().expect("registered member");
            assert!(!registered.start_pending && registered.actor.generation.is_some());
            perform(
                &registered.actor,
                Mutation::Stop {
                    actor: registered.actor.clone(),
                },
            )
            .expect("stop fixture");
        }
    }
    finish(&home, ShutdownMode::Stop, "fixture-shutdown".into()).expect("clean fixture owner");
}

#[test]
fn uncertain_start_is_released_only_by_fenced_non_admission_or_retained_registration() {
    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("lock")
        .expect("fixture home exclusive");
    initialize(&home).expect("controller");
    let controller = for_home(&home).expect("fixture controller");
    let (client, _) = current_factory(&controller).expect("fault fixture owner");
    let actor = ActorRef {
        group_id: "g_uncertain_start".into(),
        actor_id: "peer".into(),
        actor_created_at: "created".into(),
        generation: None,
    };
    let mutation = || Mutation::Start {
        actor: actor.clone(),
        launch: Box::new(test_pty(temp.path(), &actor)),
    };
    let route = || {
        controller
            .registration(&actor.group_id, &actor.actor_id)
            .expect("route")
    };

    let blocked = client.mutate_tracked(mutation(), |operation| {
        controller.remember_start(&client, &actor, operation, Weak::new())?;
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "fixture before writing the frame",
        ))
    });
    assert!(blocked.is_err());
    assert!(resolve_start(&controller, &actor).is_err());
    assert!(route().expect("unconfirmed reservation").start.is_some());
    client.release().expect("close first control stream");
    resolve_start(&controller, &actor).expect("prove not admitted after fencing");
    assert!(route().is_none());

    let first = client
        .mutate_tracked(mutation(), |operation| {
            controller.remember_start(&client, &actor, operation, Weak::new())?;
            Ok(())
        })
        .expect("admit Start");
    client
        .wait(&first, Duration::from_secs(10))
        .expect("owner finished despite lost controller receipt");
    let pending = route().expect("in-flight reservation");
    assert_eq!(pending.pending_start(), Some(&first));
    client
        .release()
        .expect("close control stream after admission");
    observe_owners_for_maintenance(&home)
        .expect("recover the original owner registration without another Start");
    let current = route().expect("registered member");
    assert!(current.pending_start().is_none() && current.actor.generation.is_some());
    assert_eq!(
        client.query(&first).expect("acknowledged operation"),
        OperationState::Unknown
    );
    assert!(Arc::ptr_eq(&current.client, &client));
    let Err(duplicate) = start(&home, actor.clone(), test_pty(temp.path(), &actor)) else {
        panic!("member was started twice");
    };
    assert_eq!(duplicate.kind(), io::ErrorKind::AlreadyExists);
    finish(&home, ShutdownMode::Stop, "fixture-shutdown".into()).expect("clean fixture owner");
}

#[test]
fn captured_owner_observation_keeps_equal_member_keys_in_their_own_homes() {
    let temp = tempfile::tempdir().expect("fixture directory");
    let actor = ActorRef {
        group_id: "g_shared_fixture".into(),
        actor_id: "peer".into(),
        actor_created_at: "created".into(),
        generation: None,
    };
    let run = |name| {
        let home = HomeLayout::from_path(temp.path().join(name)).expect("isolated home");
        home.initialize().expect("initialize");
        let lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
            .expect("lock")
            .expect("fixture home exclusive");
        initialize(&home).expect("controller");
        let observed =
            start(&home, actor.clone(), test_pty(home.root(), &actor)).expect("start member");
        let pid = observed.terminal.expect("PTY").pid.expect("running PID");
        (home, lock, pid)
    };
    let (first, _first_lock, first_pid) = run("first");
    let (second, _second_lock, second_pid) = run("second");
    assert_ne!(first_pid, second_pid);
    for (home, pid) in [(&first, first_pid), (&second, second_pid)] {
        let observed = observe_owners_for_maintenance(home).expect("owner observations");
        let terminal = observed.with_scope(|| {
            snapshot(&actor.group_id, &actor.actor_id)
                .expect("member observation")
                .expect("member")
                .terminal
                .expect("terminal")
        });
        assert_eq!(terminal.pid, Some(pid));
        let mut replaced = cccc_contracts::Actor::new(&actor.actor_id);
        replaced.created_at = "a-different-creation".into();
        assert!(running_target(home, &actor.group_id, &replaced).is_err());
        finish(home, ShutdownMode::Stop, "fixture-shutdown".into()).expect("clean fixture owner");
    }
}

fn with_unreachable_owner(home: &HomeLayout, check: impl FnOnce(&str)) {
    home.initialize().expect("initialize fixture home");
    let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("check fixture lock")
        .expect("isolated home lock");
    let id = uuid::Uuid::new_v4().simple().to_string();
    let client = Arc::new(client::start(home, &id).expect("start fixture owner"));
    client.retire().expect("retire empty owner");
    let paths = Paths::new(home, &id).expect("fixture owner paths");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    // The owner removes its address before its guard releases the lock.
    while paths.address.exists()
        || cccc_core::fs::try_exclusive_lock(&paths.lock)
            .expect("check retired fixture owner lock")
            .is_none()
    {
        assert!(
            std::time::Instant::now() < deadline,
            "fixture owner must remove its address and release its lock"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    initialize(home).expect("install fixture controller");
    struct RemoveController(PathBuf);
    impl Drop for RemoveController {
        fn drop(&mut self) {
            controllers().lock().expect("registry lock").remove(&self.0);
        }
    }
    let _cleanup = RemoveController(home.root().into());
    for_home(home)
        .expect("get fixture controller")
        .clients
        .lock()
        .expect("owner registry")
        .insert(id.clone(), client);
    check(&id);
}

#[test]
fn member_stop_preserves_the_group_intent_when_a_peer_is_unobservable() {
    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("isolated home");
    let store = cccc_core::GroupStore::new(home.clone()).expect("fixture group store");
    let mut group = store
        .create("stop with unavailable peer", "")
        .expect("group");
    group.running = true;
    group.state = cccc_contracts::GroupState::Active;
    group.actors = ["stopped", "peer"]
        .map(|id| {
            let mut actor = cccc_contracts::Actor::new(id);
            actor.runtime = cccc_contracts::ActorRuntime::Custom;
            actor.normalize_runtime_constraints();
            actor
        })
        .into();
    store
        .save(&group)
        .expect("save Group with both members enabled");

    with_unreachable_owner(&home, |_| {
        use crate::ops::actor_runtime::persist_lifecycle;
        persist_lifecycle(&home, &group, "stopped", false, None).expect("save confirmed Stop");
        let after = store.load(&group.group_id).expect("reload saved intent");
        assert!(!after.actors[0].enabled);
        assert!(after.actors[1].enabled);
        assert!(
            after.running,
            "unavailable owner is not proof that the peer stopped"
        );
        assert_eq!(after.state, group.state);
        persist_lifecycle(&home, &after, "peer", false, None).expect("save last member Stop");
        assert!(
            !store
                .load(&group.group_id)
                .expect("reload final intent")
                .running
        );
    });
}

#[test]
fn lifecycle_refusals_preserve_resume_state_and_pending_deliveries() {
    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("isolated home");
    let store = cccc_core::GroupStore::new(home.clone()).expect("fixture group store");
    let mut group = store
        .create("unavailable lifecycle preflight", "")
        .expect("group");
    group.state = cccc_contracts::GroupState::Active;
    group.running = true;
    let mut actor = cccc_contracts::Actor::new("peer");
    actor.runtime = cccc_contracts::ActorRuntime::Codex;
    actor.normalize_runtime_constraints();
    group.actors.push(actor);
    store.save(&group).expect("save Group");
    let receipts = store
        .state_dir(&group.group_id)
        .expect("group state")
        .join("runtime_sessions");
    std::fs::create_dir_all(&receipts).expect("fixture receipt directory");
    let receipt = receipts.join("peer.json");
    let original = serde_json::json!({"runtime":"codex","transport":"codex_app_server",
                                       "status":"resume_failed","resume_eligible":false});
    cccc_core::fs::write_json(&receipt, &original).expect("record resume failure");

    with_unreachable_owner(&home, |owner_id| {
        let request = |op: &str, args: serde_json::Value| {
            let request = serde_json::from_value(serde_json::json!({"v":1,"op":op,"args":args}))
                .expect("lifecycle fixture request");
            crate::dispatch::dispatch(&home, &request)
        };
        let delivery = request(
            "send",
            serde_json::json!({
                "group_id":group.group_id,"by":"user","text":"waiting on the owner",
                "to":["peer"],"message_mode":"send",
            }),
        );
        assert!(
            delivery.ok,
            "ledger send must succeed during the outage: {delivery:?}"
        );
        let pending = || {
            crate::ops::automation_runtime::pending_delivery_group_ids().contains(&group.group_id)
        };
        struct ClearDeliveries(String);
        impl Drop for ClearDeliveries {
            fn drop(&mut self) {
                crate::ops::actor_delivery::shutdown_group(&self.0);
            }
        }
        let _clear_deliveries = ClearDeliveries(group.group_id.clone());
        assert!(pending(), "unavailable owner left a delivery gap");
        for op in ["actor_restart", "actor_stop", "actor_update"] {
            let mut args = serde_json::json!({
                "group_id":group.group_id,"by":"user","actor_id":"peer"
            });
            if op == "actor_update" {
                args["patch"] = serde_json::json!({"enabled":false});
            }
            let response = request(op, args);
            let error = response.error.expect("refused by unavailable owner");
            assert_eq!(error.code, "io_error");
            assert!(error.message.contains(owner_id));
            assert!(
                pending(),
                "a rejected {op} must leave pending delivery alone"
            );
            let saved: serde_json::Value =
                cccc_core::fs::read_json(&receipt).expect("reload resume state");
            assert_eq!(
                saved, original,
                "a rejected {op} cannot change resume eligibility"
            );
            let persisted = store.load(&group.group_id).expect("reload Group");
            assert!(persisted.running && persisted.actors[0].enabled);
        }
    });
}

#[test]
fn a_closed_empty_factory_retires_after_a_new_factory_starts() {
    let temp = tempfile::tempdir().expect("isolated test directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("resolve isolated home");
    home.initialize().expect("initialize fixture state");
    let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("check fixture lock")
        .expect("home lock is available");
    let old_id = uuid::Uuid::new_v4().simple().to_string();
    let old = client::start(&home, &old_id).expect("start session owner");
    let stopping = old
        .mutate(Mutation::StopAll)
        .expect("submit owner mutation");
    old.wait(&stopping, Duration::from_secs(5))
        .expect("wait for owner operation");
    assert!(
        !old.current_start_factory()
            .expect("read owner start admission")
    );
    let default_path = home.daemon_dir().join("session-owners/default.json");
    cccc_core::fs::write_json(&default_path, &old_id).expect("write recovery fixture");
    initialize(&home).expect("initialize fixture state");
    let actor = ActorRef {
        group_id: "g_fresh_owner".into(),
        actor_id: "peer".into(),
        actor_created_at: "created".into(),
        generation: None,
    };
    let result = start(&home, actor.clone(), test_pty(temp.path(), &actor));
    let new_id: String =
        cccc_core::fs::read_json(&default_path).expect("read saved owner identity");
    assert_ne!(new_id, old_id);
    let old_address = Paths::new(&home, &old_id)
        .expect("resolve old owner")
        .address;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while old_address.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !old_address.exists(),
        "a confirmed empty old factory retires"
    );
    let stopped =
        finish(&home, ShutdownMode::Stop, "stop-all".into()).expect("finish confirmed shutdown");
    assert!(
        result
            .expect("start member on fresh owner")
            .terminal
            .expect("PTY snapshot after Start")
            .running
    );
    assert_eq!(stopped.confirmed_stopped.len(), 1);
    assert!(stopped.unconfirmed.is_empty());
}

#[test]
fn an_unavailable_owner_does_not_prevent_stopping_the_other_owners() {
    let temp = tempfile::tempdir().expect("isolated test directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("resolve isolated home");
    home.initialize().expect("initialize fixture state");
    let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("check fixture lock")
        .expect("home lock is available");
    let first = Arc::new(
        client::start(&home, &uuid::Uuid::new_v4().simple().to_string())
            .expect("start session owner"),
    );
    let second = Arc::new(
        client::start(&home, &uuid::Uuid::new_v4().simple().to_string())
            .expect("start session owner"),
    );
    first.retire().expect("retire empty owner");
    let first_path = Paths::new(&home, &first.address.owner_id).expect("resolve owner paths");
    // Discovery still treats a locked owner as live after it removes its address.
    assert!(
        first.confirm_retirement(Instant::now() + Duration::from_secs(5)),
        "the first fixture owner must finish retiring before discovery"
    );
    initialize(&home).expect("initialize fixture state");
    let controller = for_home(&home).expect("registered home controller");
    controller
        .clients
        .lock()
        .expect("fixture registry lock")
        .insert(first.address.owner_id.clone(), first.clone());
    let target = controller
        .clients
        .lock()
        .expect("fixture registry lock")
        .get(&second.address.owner_id)
        .expect("registered fixture entry")
        .clone();
    let store = cccc_core::GroupStore::new(home.clone()).expect("open isolated group store");
    let mut group = store
        .create("claim isolation", "")
        .expect("create fixture group");
    let managed = cccc_contracts::Actor::new("managed");
    let mut external = cccc_contracts::Actor::new("external");
    external.external_session_id = "user-owned-native-session".into();
    group.actors.extend([managed.clone(), external.clone()]);
    store.save(&group).expect("save fixture group");
    use crate::ops::runtime_delivery::{ClaimResult, DeliveryOutcome, append_state, claim};
    assert_eq!(
        claim(&home, &group, &managed, "new-input", "deepseek", false).expect("claim delivery"),
        ClaimResult::Claimed
    );
    // Use a completed lifecycle operation as an inert routing fixture. The
    // assertion is which owner gets queried/acknowledged, not native input.
    let completed = target
        .mutate(Mutation::StopAll)
        .expect("submit owner mutation");
    target
        .wait(&completed, Duration::from_secs(5))
        .expect("wait for owner operation");
    controller
        .deliveries
        .lock()
        .expect("fixture registry lock")
        .insert(
            OperationSource {
                actor: ActorRef {
                    group_id: group.group_id.clone(),
                    actor_id: managed.id.clone(),
                    actor_created_at: managed.created_at.clone(),
                    generation: None,
                },
                event_ids: vec!["new-input".into()],
                input_sha256: "routing-fixture".into(),
            },
            completed.clone(),
        );
    append_state(
        &home,
        &group.group_id,
        &managed.id,
        &managed.created_at,
        "new-input",
        "deepseek",
        DeliveryOutcome::Failed("definitive fixture failure"),
    )
    .expect("append delivery state");
    assert!(
        controller
            .deliveries
            .lock()
            .expect("fixture registry lock")
            .is_empty(),
        "the unrelated stale owner must not block the known owner's Ack"
    );
    assert!(matches!(
        target.query(&completed).expect("query admitted operation"),
        OperationState::Unknown
    ));
    assert_eq!(
        claim(
            &home,
            &group,
            &external,
            "native-input",
            "local_session",
            false
        )
        .expect("claim delivery"),
        ClaimResult::Claimed
    );
    append_state(
        &home,
        &group.group_id,
        &external.id,
        &external.created_at,
        "native-input",
        "local_session",
        DeliveryOutcome::Unsubmitted("native channel unavailable"),
    )
    .expect("append delivery state");
    assert_eq!(
        claim(
            &home,
            &group,
            &external,
            "native-input",
            "local_session",
            false
        )
        .expect("claim delivery"),
        ClaimResult::Claimed
    );
    controllers()
        .lock()
        .expect("fixture registry lock")
        .remove(home.root());
    // A cleanly retired owner is not a failure; restore its record so this
    // fixture stays an owner that vanished with its record intact.
    cccc_core::fs::write_json(&first_path.address, &first.address)
        .expect("restore the vanished owner's record");
    let first_lock = cccc_core::fs::try_exclusive_lock(&first_path.lock)
        .expect("check free instance lock")
        .expect("the first owner released its lock");
    let second_path = Paths::new(&home, &second.address.owner_id).expect("resolve owner paths");
    std::thread::scope(|scope| {
        let release_first = scope.spawn(move || {
            // Hold the first lock until the later owner has had its chance to stop.
            // The timeout only releases the fixture if it would otherwise hang.
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while second_path.address.exists() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let later_owner_stopped = !second_path.address.exists();
            drop(first_lock);
            later_owner_stopped
        });
        assert!(
            finish_clients(
                vec![first, second],
                ShutdownMode::Stop,
                "stop-all".into(),
                &mut BTreeSet::new(),
            )
            .is_err(),
            "the first owner's record remains unconfirmed"
        );
        assert!(
            release_first.join().expect("lock fixture"),
            "the first owner's lock held up the later stop"
        );
    });
}

#[test]
fn stop_counts_an_owner_that_retired_itself_and_keeps_a_surviving_record_an_error() {
    let temp = tempfile::tempdir().expect("isolated owner directory");
    std::fs::File::create(temp.path().join("owner.lock")).expect("create original owner lock");
    let client = Arc::new(Client::disconnected(super::super::transport::Address {
        owner_id: "fixture".into(),
        instance: "fixture".into(),
        contract: super::super::protocol::CONTRACT,
        pid: std::process::id(),
        socket: temp.path().join("control.sock"),
    }));
    std::fs::write(temp.path().join("owned-process-groups.json"), b"[]")
        .expect("write empty ledger");
    let stop = |client: &Arc<Client>| {
        finish_clients(
            vec![client.clone()],
            ShutdownMode::Stop,
            "request".into(),
            &mut BTreeSet::new(),
        )
    };

    // The owner is gone and removed its own record: a confirmed stop.
    let report = stop(&client).expect("a self-retired owner is not a failure");
    assert!(report.unconfirmed.is_empty());
    assert!(
        finish_clients(
            vec![client.clone()],
            ShutdownMode::PreserveAgents,
            "preserve".into(),
            &mut BTreeSet::new(),
        )
        .is_err(),
        "retirement is not a successful handover"
    );

    // The owner is gone but left its record: unconfirmed work stays an error.
    std::fs::write(temp.path().join("address.json"), b"{}").expect("write record");
    stop(&client).expect_err("a surviving record is not a confirmed stop");
}

#[test]
fn an_unreadable_retirement_lock_does_not_prevent_preservation() {
    let temp = tempfile::tempdir().expect("isolated test directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("resolve fixture home");
    home.initialize().expect("initialize fixture state");
    let _home = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))
        .expect("check fixture lock")
        .expect("home lock is available");
    let owner_id = uuid::Uuid::new_v4().simple().to_string();
    let owner = client::start(&home, &owner_id).expect("start fixture owner");
    let path = Paths::new(&home, &owner_id).expect("fixture paths").lock;
    let hidden = path.with_extension("held");
    std::fs::rename(&path, &hidden).expect("hide the owner's held lock for the connection");
    let connected = Client::connect(owner.address.clone());
    std::fs::rename(&hidden, &path).expect("restore the held lock");

    let preserved = connected.and_then(|client| {
        assert!(!client.can_check_retirement(&io::Error::from(io::ErrorKind::BrokenPipe)));
        finish_clients(
            vec![Arc::new(client)],
            ShutdownMode::PreserveAgents,
            "preserve".into(),
            &mut BTreeSet::new(),
        )
    });
    let still_live = owner.owner_snapshot();
    owner.retire().expect("clean up the live fixture owner");
    let report = preserved.expect("preservation does not need retirement evidence");
    assert_eq!(report.mode, ShutdownMode::PreserveAgents);
    assert!(report.unconfirmed.is_empty());
    still_live.expect("preservation left the fixture owner responding");
}

#[test]
fn a_clean_retirement_counts_observed_browser_members_but_not_login_pages() {
    use super::super::browser::{
        BrowserActorIdentity, BrowserLaunchSpec, BrowserMode, BrowserPage, BrowserResource,
        BrowserResourceState,
    };
    use super::super::protocol::BrowserSnapshot;

    let temp = tempfile::tempdir().expect("isolated owner directory");
    let client = Client::disconnected(super::super::transport::Address {
        owner_id: "fixture".into(),
        instance: "instance".into(),
        contract: super::super::protocol::CONTRACT,
        pid: std::process::id(),
        socket: temp.path().join("control.sock"),
    });
    let before = OwnerSnapshot {
        actors: Vec::new(),
        browsers: vec![BrowserSnapshot {
            resource: BrowserResource {
                resource_id: "resource".into(),
                owner_id: client.address.owner_id.clone(),
                instance: client.address.instance.clone(),
                spec: BrowserLaunchSpec {
                    profile: temp.path().join("profile"),
                    mode: BrowserMode::Headless,
                    width: 800,
                    height: 600,
                    proxy: None,
                },
                connection: None,
                state: BrowserResourceState::Ready,
                error: None,
                sessions: vec![
                    BrowserPage {
                        key: "member".into(),
                        actor: Some(BrowserActorIdentity {
                            group_id: "group".into(),
                            actor_id: "browser-member".into(),
                            actor_created_at: "member-created".into(),
                        }),
                        target_id: "target".into(),
                        state: serde_json::Value::Null,
                    },
                    BrowserPage {
                        key: "login".into(),
                        actor: None,
                        target_id: "login-target".into(),
                        state: serde_json::Value::Null,
                    },
                ],
            },
            reattached: false,
        }],
        group_terminals: None,
        chet: None,
        chets: Default::default(),
    };
    let mut report = ShutdownReport::new(std::process::id(), "request".into(), ShutdownMode::Stop);
    record_retired_owner(&mut report, &client, Ok(before));
    assert_eq!(
        report.confirmed_stopped,
        [AgentIdentity {
            group_id: "group".into(),
            actor_id: "browser-member".into(),
            actor_created_at: "member-created".into(),
            generation: Some("browser:resource:target".into()),
            owner_id: Some("fixture".into()),
        }]
    );
}
