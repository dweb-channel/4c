//! Stop and Restart must end a member whose terminal stopped reading while a
//! delivery is still writing to it. The member here never reads again and
//! never exits by itself, so only the daemon's own stop can end the write.
use super::*;
use std::sync::Arc;
use std::sync::mpsc;

/// Long enough to kill a process tree and reap it; far below the member's life.
const STOP_BOUND: Duration = Duration::from_secs(15);

/// Reads 64 KiB, marks that the rest of the write is now blocked, then never
/// reads again and never exits on its own.
fn terminal_that_never_reads_again(fixture: &Fixture) -> Vec<String> {
    let script = format!(
        "stty -icanon -echo; head -c 65536 | grep -q {} && : > '{}'; exec sleep 600",
        "x".repeat(64),
        fixture.workspace.join("stalled").display()
    );
    vec!["sh".to_owned(), "-c".to_owned(), script]
}

/// Starts `x` on that terminal and returns the message whose write is blocked,
/// with the program's pid.
fn member_blocked_mid_write(fixture: &Fixture) -> (Event, u32) {
    let command = terminal_that_never_reads_again(fixture);
    fixture.mutate(|doc| {
        doc.running = true;
        let actor = &mut doc.actors[0];
        actor.runtime = ActorRuntime::Custom;
        actor.command.clone_from(&command);
        actor.env.clear();
    });
    let started = fixture.request("actor_start", json!({"actor_id": "x"}));
    assert!(started.ok, "{:?}", started.error);
    let pid = crate::session_owner::runtime::status(&fixture.group_id, "x")
        .expect("terminal status")
        .pid
        .expect("terminal pid");
    let cut = a_write_cut_part_way(fixture);
    // The write is still in progress: nothing has settled the message yet.
    assert_ne!(fixture.delivery_state(&cut).as_deref(), Some("accepted"));
    (cut, pid)
}

/// The daemon's answer to `op`, or a failure naming the request that did not
/// return within the bound. A hung request is left behind, not joined.
fn request_within_bound(fixture: &Arc<Fixture>, op: &'static str) -> DaemonResponse {
    let (sender, receiver) = mpsc::channel();
    let fixture = Arc::clone(fixture);
    std::thread::spawn(move || {
        let _ = sender.send(fixture.request(op, json!({"actor_id": "x"})));
    });
    match receiver.recv_timeout(STOP_BOUND) {
        Ok(response) => response,
        Err(_) => panic!(
            "{op} did not return within {STOP_BOUND:?} while a delivery was blocked writing to the terminal"
        ),
    }
}

fn process_exists(pid: u32) -> bool {
    let pid = nix::unistd::Pid::from_raw(i32::try_from(pid).expect("pid"));
    nix::sys::signal::kill(pid, None).is_ok()
}

/// The stopped program is gone, not merely detached: a reaped pid answers ESRCH.
fn assert_process_ended(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while process_exists(pid) {
        assert!(Instant::now() < deadline, "process {pid} survived the stop");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn stop_ends_a_member_whose_terminal_stopped_reading_mid_write() {
    let fixture = Arc::new(Fixture::new());
    let (cut, pid) = member_blocked_mid_write(&fixture);

    let stopped = request_within_bound(&fixture, "actor_stop");

    assert!(stopped.ok, "{:?}", stopped.error);
    assert_process_ended(pid);
    // Part of the message may have reached the program, so it is neither
    // reported delivered nor queued to be sent again.
    assert_eq!(fixture.delivery_state(&cut).as_deref(), Some("ambiguous"));
}

#[test]
fn restart_replaces_a_member_whose_terminal_stopped_reading_mid_write() {
    let fixture = Arc::new(Fixture::new());
    let (cut, old_pid) = member_blocked_mid_write(&fixture);

    let restarted = request_within_bound(&fixture, "actor_restart");

    assert!(restarted.ok, "{:?}", restarted.error);
    // The old session cannot be written any more: its program is gone.
    assert_process_ended(old_pid);
    let current =
        crate::session_owner::runtime::status(&fixture.group_id, "x").expect("restarted terminal");
    assert!(current.running);
    assert_ne!(current.pid, Some(old_pid));
    assert_eq!(fixture.delivery_state(&cut).as_deref(), Some("ambiguous"));
    let stopped = request_within_bound(&fixture, "actor_stop");
    assert!(stopped.ok, "{:?}", stopped.error);
}
