//! Integration tests for gating automatic delivery on a Claude fallback
//! `--resume` launch until Claude enters an input-ready prompt (protecting
//! against "Resume this conversation?" / "Resume from summary" dialogs).

use super::fallback_resume::{FakeClaudeHarness, SESSION_ID};
use super::*;
use cccc_core::claude_pty_session;

fn prepare_fallback_with_session(h: &FakeClaudeHarness) {
    h.configure_custom_claude(&["--model", "opus"]);
    let transcript = h.write_session_file(&h.claude_config_dir, SESSION_ID);
    h.record_passive_session(
        SESSION_ID,
        &h.fixture.workspace,
        &h.claude_config_dir,
        Some(&transcript),
    );
    let to_fb = h.fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true, "start": false}),
    );
    assert!(to_fb.ok, "to fallback: {:?}", to_fb.error);
}

#[test]
fn fallback_resume_holds_handoff_and_backlog_during_resume_dialog_until_ready() {
    let h = FakeClaudeHarness::new();
    prepare_fallback_with_session(&h);

    // Show "Resume this conversation?" / "Resume from summary" dialog on restore,
    // and even emit an early statusLine launch_id while the dialog is still visible:
    // the screen guard must still hold delivery.
    std::fs::write(h.control_dir.join("mode"), "resume_dialog").expect("mode");
    std::fs::write(h.control_dir.join("early_signal"), "1").expect("early signal");

    let restored = h.fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": true}),
    );
    assert!(restored.ok, "restore: {:?}", restored.error);
    let inv = &h.wait_for_invocations(1)[0];
    assert_eq!(
        FakeClaudeHarness::resume_arg(&FakeClaudeHarness::argv_of(inv)).as_deref(),
        Some(SESSION_ID)
    );
    assert!(
        !inv["resume_launch_id"]
            .as_str()
            .unwrap_or_default()
            .is_empty(),
        "gated fallback --resume must carry a per-launch id"
    );

    // Queue a backlog message while the dialog is still open.
    let backlog_marker = "BACKLOG-WHILE-DIALOG-OPEN-7712";
    let backlog_msg = h.fixture.send(
        &h.fixture.group(),
        &h.fixture.actor(),
        backlog_marker.into(),
    );

    // Give the delivery worker time to attempt delivery: zero bytes may hit the dialog.
    std::thread::sleep(Duration::from_millis(700));
    let status = actor_runtime::status(&h.fixture.group_id, "x").expect("running status");
    assert!(status.running && status.startup_input_pending);
    assert!(
        h.read_stdin_log(1).is_empty(),
        "nothing may be written into the resume dialog, got:\n{}",
        h.read_stdin_log(1)
    );
    let listed = h.fixture.request("actor_list", json!({}));
    assert!(listed.ok, "actor_list: {:?}", listed.error);
    let actor_row = listed.result["actors"]
        .as_array()
        .expect("actors")
        .iter()
        .find(|row| row["id"] == "x")
        .expect("actor x");
    assert_eq!(
        actor_row["runtime_startup_input"]["generation"].as_str(),
        Some(status.started_at.as_str()),
        "UI/manual release projection must expose runtime_startup_input while gated"
    );

    // User picks "Resume from summary" in the terminal -> dialog closes, prompt + signal appear.
    std::fs::write(h.control_dir.join("release"), "resume").expect("release dialog");

    let restore_notice_id = restored.result["notice_event_id"]
        .as_str()
        .expect("restore notice id");
    let restore_notice = h
        .fixture
        .notices()
        .into_iter()
        .find(|e| e.id == restore_notice_id)
        .expect("restore notice");
    h.wait_accepted(&restore_notice, "restore_notice");
    h.wait_accepted(&backlog_msg, "backlog_msg");

    let stdin = h.wait_for_stdin_contains(1, backlog_marker);
    let handoff_text = "Another runtime handled this member while fallback was active";
    let handoff_pos = stdin
        .find(handoff_text)
        .expect("handoff notice must be delivered");
    let backlog_pos = stdin
        .find(backlog_marker)
        .expect("backlog message must be delivered");
    assert!(
        handoff_pos < backlog_pos,
        "handoff notice must precede backlog message:\n{stdin}"
    );
    assert_eq!(stdin.matches(handoff_text).count(), 1);
    assert_eq!(stdin.matches(backlog_marker).count(), 1);
    assert!(
        !actor_runtime::status(&h.fixture.group_id, "x")
            .expect("status after ready")
            .startup_input_pending
    );
}

#[test]
fn fallback_resume_continues_cleanly_when_user_chooses_start_new_conversation() {
    let h = FakeClaudeHarness::new();
    prepare_fallback_with_session(&h);

    std::fs::write(h.control_dir.join("mode"), "resume_dialog").expect("mode");
    let restored = h.fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": true}),
    );
    assert!(restored.ok, "restore: {:?}", restored.error);
    let _ = h.wait_for_invocations(1);

    let backlog_marker = "AFTER-START-NEW-CONVERSATION-5521";
    let backlog_msg = h.fixture.send(
        &h.fixture.group(),
        &h.fixture.actor(),
        backlog_marker.into(),
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(h.read_stdin_log(1).is_empty());

    // User selects "Start a new conversation": Claude emits a brand new session_id
    // under the same launch_id and draws the fresh-session prompt.
    let new_sid = "99999999-aaaa-bbbb-cccc-111111111111";
    std::fs::write(h.control_dir.join("release"), format!("new:{new_sid}"))
        .expect("choose new conversation");

    h.wait_accepted(&backlog_msg, "backlog_after_new_conversation");
    let stdin = h.wait_for_stdin_contains(1, backlog_marker);
    assert!(stdin.contains("Another runtime handled this member while fallback was active"));
    let stored = claude_pty_session::read(&h.fixture.home, &h.fixture.group_id, "x")
        .expect("updated passive session");
    assert_eq!(stored.session_id, new_sid);
}

#[test]
fn fallback_resume_keeps_manual_release_for_unknown_modal_and_leaves_a_new_session_ungated() {
    let h = FakeClaudeHarness::new();
    prepare_fallback_with_session(&h);

    // Unknown modal: neither auto-selects nor auto-releases.
    std::fs::write(h.control_dir.join("mode"), "unknown_modal").expect("unknown modal");
    let restored = h.fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": true}),
    );
    assert!(restored.ok, "restore: {:?}", restored.error);
    let _ = h.wait_for_invocations(1);

    let backlog_marker = "AFTER-MANUAL-RELEASE-3308";
    let backlog_msg = h.fixture.send(
        &h.fixture.group(),
        &h.fixture.actor(),
        backlog_marker.into(),
    );
    std::thread::sleep(Duration::from_millis(600));
    let status = actor_runtime::status(&h.fixture.group_id, "x").expect("running");
    assert!(status.startup_input_pending);
    assert!(h.read_stdin_log(1).is_empty());

    // Existing manual release endpoint unblocks delivery cleanly.
    let release = h.fixture.request(
        "actor_terminal_ready",
        json!({"actor_id": "x", "generation": status.started_at}),
    );
    assert!(release.ok, "manual release: {:?}", release.error);
    assert_eq!(release.result["released"], json!(true));

    h.wait_accepted(&backlog_msg, "backlog_after_manual_release");
    let stdin = h.wait_for_stdin_contains(1, backlog_marker);
    assert!(stdin.contains("Another runtime handled this member while fallback was active"));
    assert!(
        !actor_runtime::status(&h.fixture.group_id, "x")
            .expect("released status")
            .startup_input_pending
    );

    // A new conversation (without --resume) must stay completely ungated.
    let _ = std::fs::remove_file(h.control_dir.join("mode"));
    let renewed = h
        .fixture
        .request("actor_new_session", json!({"actor_id": "x"}));
    assert!(renewed.ok, "new session: {:?}", renewed.error);
    let second = &h.wait_for_invocations(2)[1];
    assert_eq!(second["resume_launch_id"].as_str(), Some(""));
    assert!(
        !actor_runtime::status(&h.fixture.group_id, "x")
            .expect("new session status")
            .startup_input_pending,
        "a new Claude conversation must not engage startup_input_pending"
    );
}

#[test]
fn fallback_resume_releases_when_resumed_history_contains_modal_phrases() {
    let h = FakeClaudeHarness::new();
    prepare_fallback_with_session(&h);

    // Resumed conversation history contains modal words ("Trust this folder",
    // "Start a new conversation", "esc to cancel"), while the bottom composer
    // has a session-labeled top border and a dim gray suggestion placeholder.
    std::fs::write(h.control_dir.join("mode"), "resumed_with_modal_history").expect("mode");

    let restored = h.fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": true}),
    );
    assert!(restored.ok, "restore: {:?}", restored.error);
    let _ = h.wait_for_invocations(1);

    let backlog_marker = "RESUMED-HISTORY-MODAL-WORDS-OK-8491";
    let backlog_msg = h.fixture.send(
        &h.fixture.group(),
        &h.fixture.actor(),
        backlog_marker.into(),
    );

    let restore_notice_id = restored.result["notice_event_id"]
        .as_str()
        .expect("restore notice id");
    let restore_notice = h
        .fixture
        .notices()
        .into_iter()
        .find(|e| e.id == restore_notice_id)
        .expect("restore notice");
    h.wait_accepted(&restore_notice, "restore_notice_with_modal_history");
    h.wait_accepted(&backlog_msg, "backlog_with_modal_history");

    let stdin = h.wait_for_stdin_contains(1, backlog_marker);
    let handoff_text = "Another runtime handled this member while fallback was active";
    assert!(stdin.contains(handoff_text));
    assert!(
        stdin.find(handoff_text).unwrap() < stdin.find(backlog_marker).unwrap(),
        "handoff notice must precede backlog message:\n{stdin}"
    );
    assert!(
        !actor_runtime::status(&h.fixture.group_id, "x")
            .expect("released status")
            .startup_input_pending,
        "historical modal words above a healthy bottom composer must not hold delivery"
    );
}
