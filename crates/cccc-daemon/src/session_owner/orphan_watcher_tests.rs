//! Verifies that the debug/test-only `run_test_child_impl` orphan watcher
//! stops managed children and exits the test session owner if a test panics
//! mid-run and drops its temporary home without issuing an explicit shutdown.
use super::transport::Address;
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest};
use cccc_core::{GroupStore, HomeLayout, actors, group_scope, scope};
use serde_json::json;
use std::time::{Duration, Instant};

fn pid_alive(pid: u32) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    match nix::sys::signal::kill(nix::unistd::Pid::from_raw(raw), None) {
        Ok(()) => true,
        Err(nix::errno::Errno::EPERM) => true,
        Err(_) => false,
    }
}

fn find_owner_address(home: &HomeLayout) -> Option<Address> {
    let dir = home.daemon_dir().join("session-owners");
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let addr_path = entry.path().join("address.json");
        if let Ok(address) = cccc_core::fs::read_json::<Address>(&addr_path) {
            return Some(address);
        }
    }
    None
}

#[test]
fn test_session_owner_exits_and_stops_children_when_test_panics_without_shutdown() {
    if !super::platform_supported() {
        return;
    }

    let mut owner_pid = 0u32;
    let mut member_pid = 0u32;

    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize home");
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).expect("workspace");

        super::initialize(&home).expect("initialize session owner");
        let store = GroupStore::new(home.clone()).expect("store");
        let created = store.create("Panic cleanup", "").expect("group");
        let mut group = group_scope::attach(
            &store,
            &created.group_id,
            scope::detect(&workspace).expect("scope"),
        )
        .expect("attach scope");
        let mut actor = Actor::new("worker");
        actor.runtime = ActorRuntime::Custom;
        actor.command = vec!["sh".into(), "-c".into(), "exec sleep 120".into()];
        actors::add(&mut group, actor).expect("add actor");
        store.save(&group).expect("save group");

        let started = crate::dispatch::dispatch(
            &home,
            &DaemonRequest {
                v: 1,
                op: "actor_start".into(),
                args: json!({"group_id": created.group_id, "actor_id": "worker", "by": "user"})
                    .as_object()
                    .cloned()
                    .expect("args"),
            },
        );
        assert!(started.ok, "actor_start failed: {:?}", started.error);

        let address = find_owner_address(&home).expect("spawned session owner address");
        owner_pid = address.pid;
        let status = crate::ops::actor_runtime::status(&created.group_id, "worker")
            .expect("running member status");
        member_pid = status.pid.expect("running member pid");
        assert!(pid_alive(owner_pid), "owner must be alive before panic");
        assert!(pid_alive(member_pid), "member must be alive before panic");

        // Deliberately panic without calling `session_owner::finish` or `actor_stop`.
        // Stack unwinding drops `temp`, removing `owner.lock`.
        panic!("simulated mid-test failure");
    }));

    assert!(panicked.is_err(), "expected simulated panic");
    assert_ne!(owner_pid, 0);
    assert_ne!(member_pid, 0);

    let deadline = Instant::now() + Duration::from_secs(10);
    while (pid_alive(owner_pid) || pid_alive(member_pid)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        !pid_alive(member_pid),
        "managed child pid {member_pid} leaked after simulated test panic"
    );
    assert!(
        !pid_alive(owner_pid),
        "test session owner pid {owner_pid} leaked after simulated test panic"
    );
}
