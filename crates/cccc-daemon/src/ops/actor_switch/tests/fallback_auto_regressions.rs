//! Regression tests for live-verified automatic fallback edge cases:
//! 1. Post-restore / post-switch `Readiness::Blocked` (e.g. AskUserQuestion)
//!    must never falsely emit a startup waiting-confirmation reminder, while a
//!    real Claude `--resume` dialog (`startup_input_pending`) still notifies.
//! 2. Crash recovery when the daemon is killed after `switch_auto` commits
//!    `group.yaml` (or after writing the ledger notice before persisting
//!    `switched_notified_cycle`), including when the fallback start failed.
//! 3. Read-only `fallback_workspace_trust` inspection by selected `scope_key`
//!    and optional Profile before saving.
//! 4. `fallback_primary_recovered` projection consistency once recovery was
//!    notified.
use super::fallback_resume::{FakeClaudeHarness, SESSION_ID};
use super::*;
use crate::ops::actor_switch::fallback::{AutoSwitchContext, switch_auto};
use crate::ops::fallback_auto::{self, PendingAction};
use crate::ops::working_state::Readiness;
use cccc_contracts::GroupState;
use cccc_core::fallback_auto::{
    self as core_auto, ExhaustionDecision, FallbackReason, FallbackTrigger,
};
use cccc_core::profiles::ProfileStore;
use chrono::Utc;
use std::collections::BTreeMap;

fn enable_running_group(fixture: &Fixture) {
    fixture.mutate(|doc| {
        doc.running = true;
        doc.state = GroupState::Active;
    });
}

fn ensure_fake_agy_mcp(agy_home: &std::path::Path) {
    let mcp_path = agy_home.join(".gemini/config/mcp_config.json");
    std::fs::create_dir_all(mcp_path.parent().expect("mcp dir")).expect("mcp dir");
    std::fs::write(
        &mcp_path,
        r#"{"mcpServers":{"cccc":{"command":"cccc","args":["mcp"],"disabled":false}}}"#,
    )
    .expect("mcp config");
}

fn upsert_agy_profile(home: &HomeLayout, id: &str, agy_home: &std::path::Path, command: &[&str]) {
    let store = ProfileStore::new(home.clone()).expect("profile store");
    let mut map = serde_json::Map::new();
    map.insert("id".into(), json!(id));
    map.insert("name".into(), json!("AGY"));
    map.insert("scope".into(), json!("global"));
    map.insert("owner_id".into(), json!(""));
    map.insert("runtime".into(), json!("antigravity"));
    map.insert("command".into(), json!(command));
    store.upsert(map, None).expect("upsert profile");
    store
        .replace_secrets_ref(
            id,
            "global",
            "",
            BTreeMap::from([("HOME".into(), agy_home.display().to_string())]),
        )
        .expect("secrets");
}

fn trust_workspace_in_agy(agy_home: &std::path::Path, workspace: &std::path::Path) {
    let settings = agy_home.join(".gemini/antigravity-cli/settings.json");
    std::fs::create_dir_all(settings.parent().expect("settings dir")).expect("settings dir");
    std::fs::write(
        &settings,
        json!({"trustedWorkspaces": [workspace.display().to_string()]}).to_string(),
    )
    .expect("write settings");
}

fn user_notices(fixture: &Fixture) -> Vec<Event> {
    fixture
        .events("chat.message")
        .into_iter()
        .filter(|event| event.data.contains_key("fallback_notice"))
        .collect()
}

#[test]
fn restored_claude_ready_then_blocked_question_does_not_emit_waiting_confirmation() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("agy-ready-blocked");
    ensure_fake_agy_mcp(&agy_home);
    trust_workspace_in_agy(&agy_home, &fixture.workspace);
    let claude_dir = fixture.workspace.join("claude-ready-blocked");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_agy_profile(
        &fixture.home,
        "fb-agy-rb",
        &agy_home,
        &["sh", "-c", "exec sleep 30"],
    );

    // Simulate Claude starting normally (idle) and later asking the user a question
    // (OSC 7501 `blocked:kind=question`, as emitted by AskUserQuestion) with no
    // `startup_input_pending` or `confirmation_required`.
    let ask_question_script = "printf '\\033]7501;state=idle\\007'; sleep 0.2; printf '\\033]7501;state=blocked:kind=question\\007'; exec sleep 30";
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "title": "dev",
                        "runtime": "claude",
                        "command": ["sh", "-c", ask_question_script],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy-rb",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true})
            )
            .ok
    );
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": false})
            )
            .ok
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    while crate::ops::working_state::readiness(&fixture.home, &fixture.group(), &fixture.actor())
        != Readiness::Blocked
    {
        assert!(
            Instant::now() < deadline,
            "restored PTY did not reach Blocked"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    let status = actor_runtime::status(&fixture.group_id, "x").expect("status");
    assert!(status.running && !status.startup_input_pending);

    let future = Utc::now() + chrono::Duration::seconds(fallback_auto::NOT_READY_GRACE_SECS + 5);
    let actions = fallback_auto::scan_actions_at(&fixture.home, future);
    assert!(
        actions.is_empty(),
        "normal AskUserQuestion (Blocked) after startup must not emit waiting-confirmation notice: {actions:?}"
    );

    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn fallback_agy_ready_then_blocked_question_does_not_emit_waiting_confirmation() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("agy-fb-blocked");
    ensure_fake_agy_mcp(&agy_home);
    trust_workspace_in_agy(&agy_home, &fixture.workspace);
    let claude_dir = fixture.workspace.join("claude-fb-blocked");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");

    let ask_question_script = "printf '\\033]7501;state=blocked:kind=question\\007'; exec sleep 30";
    upsert_agy_profile(
        &fixture.home,
        "fb-agy-q",
        &agy_home,
        &["sh", "-c", ask_question_script],
    );
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "title": "dev",
                        "runtime": "claude",
                        "command": ["sh", "-c", "exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy-q",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true})
            )
            .ok
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    while crate::ops::working_state::readiness(&fixture.home, &fixture.group(), &fixture.actor())
        != Readiness::Blocked
    {
        assert!(
            Instant::now() < deadline,
            "fallback PTY did not reach Blocked"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    // Release AGY's startup-input gate so the member is past startup, then
    // verify `Blocked` alone never triggers a waiting-confirmation notice.
    let status = actor_runtime::status(&fixture.group_id, "x").expect("status");
    if status.startup_input_pending {
        let released = fixture.request(
            "actor_terminal_ready",
            json!({"actor_id": "x", "generation": status.started_at}),
        );
        assert!(released.ok, "release startup gate: {:?}", released.error);
    }
    let after_release = actor_runtime::status(&fixture.group_id, "x").expect("status");
    assert!(after_release.running && !after_release.startup_input_pending);

    let future = Utc::now() + chrono::Duration::seconds(fallback_auto::NOT_READY_GRACE_SECS + 5);
    let actions = fallback_auto::scan_actions_at(&fixture.home, future);
    assert!(
        actions.is_empty(),
        "fallback member reporting Blocked after startup must not emit waiting-confirmation notice: {actions:?}"
    );

    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn restored_claude_stuck_in_resume_dialog_still_notifies_once() {
    let h = FakeClaudeHarness::new();
    h.configure_custom_claude(&["--model", "opus"]);
    let transcript = h.write_session_file(&h.claude_config_dir, SESSION_ID);
    h.record_passive_session(
        SESSION_ID,
        &h.fixture.workspace,
        &h.claude_config_dir,
        Some(&transcript),
    );
    enable_running_group(&h.fixture);

    assert!(
        h.fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true, "start": false}),
            )
            .ok
    );

    std::fs::write(h.control_dir.join("mode"), "resume_dialog").expect("mode");
    let restored = h.fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": true}),
    );
    assert!(restored.ok, "restore: {:?}", restored.error);
    let _ = h.wait_for_invocations(1);

    let status = actor_runtime::status(&h.fixture.group_id, "x").expect("status");
    assert!(status.running && status.startup_input_pending);

    let future = Utc::now() + chrono::Duration::seconds(fallback_auto::NOT_READY_GRACE_SECS + 5);
    let wait_actions = fallback_auto::scan_actions_at(&h.fixture.home, future);
    assert_eq!(wait_actions.len(), 1);
    assert!(matches!(
        wait_actions[0],
        PendingAction::NotifyWaitingConfirmation { .. }
    ));
    fallback_auto::execute_notice(&h.fixture.home, wait_actions[0].clone());

    let notices = user_notices(&h.fixture);
    assert_eq!(notices.len(), 1);
    let text = notices[0].data["text"].as_str().expect("text");
    assert!(text.contains("已切回 Claude"));
    assert!(text.contains("等待选择"));

    // Does not notify twice for the same process start.
    assert!(
        fallback_auto::scan_actions_at(&h.fixture.home, future + chrono::Duration::minutes(2))
            .is_empty()
    );
}

#[test]
fn daemon_restart_after_auto_switch_commit_backfills_switched_notice_once() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("agy-backfill");
    ensure_fake_agy_mcp(&agy_home);
    trust_workspace_in_agy(&agy_home, &fixture.workspace);
    let claude_dir = fixture.workspace.join("claude-backfill");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_agy_profile(
        &fixture.home,
        "fb-agy-bf",
        &agy_home,
        &[
            "sh",
            "-c",
            "printf '\\033]7501;state=idle\\007'; exec sleep 30",
        ],
    );
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "title": "dev",
                        "runtime": "claude",
                        "command": ["sh", "-c", "exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy-bf",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    // Call `switch_auto` directly and stop before `execute_auto_switch` sends the user notice,
    // simulating a daemon crash immediately after committing `group.yaml`.
    let resets_at = (Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
    let cycle_key = format!("claude:reset:{resets_at}");
    let switched = switch_auto(
        &fixture.home,
        &fixture.group_id,
        "x",
        AutoSwitchContext {
            decision: ExhaustionDecision {
                cycle_key: cycle_key.clone(),
                resets_at: Some(resets_at),
                reason: FallbackReason::UsageLimit,
                interrupted_event_id: None,
            },
            primary_account_scope: None,
            primary_windows: Vec::new(),
        },
    )
    .expect("switch_auto");
    assert_eq!(switched["switched"], json!(true));
    assert!(user_notices(&fixture).is_empty());

    // After restart, scanner must discover the unnotified auto switch and backfill once.
    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(
        actions.len(),
        1,
        "expected NotifySwitched backfill, got: {actions:?}"
    );
    fallback_auto::execute_notice(&fixture.home, actions[0].clone());

    let notices = user_notices(&fixture);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].data["sender_title"], json!("CCCC"));
    let text = notices[0].data["text"].as_str().expect("text");
    assert!(text.contains("已换成 AGY 继续"), "got: {text}");
    assert_eq!(
        core_auto::for_actor(&fixture.group(), &fixture.actor())
            .and_then(|s| s.switched_notified_cycle)
            .as_deref(),
        Some(cycle_key.as_str())
    );
    assert!(fallback_auto::scan_actions(&fixture.home).is_empty());

    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn daemon_restart_after_ledger_write_before_marker_does_not_duplicate_switched_notice() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("agy-dedup");
    ensure_fake_agy_mcp(&agy_home);
    trust_workspace_in_agy(&agy_home, &fixture.workspace);
    let claude_dir = fixture.workspace.join("claude-dedup");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_agy_profile(
        &fixture.home,
        "fb-agy-dd",
        &agy_home,
        &[
            "sh",
            "-c",
            "printf '\\033]7501;state=idle\\007'; exec sleep 30",
        ],
    );
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "title": "dev",
                        "runtime": "claude",
                        "command": ["sh", "-c", "exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy-dd",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    let resets_at = (Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
    let cycle_key = format!("claude:reset:{resets_at}");
    switch_auto(
        &fixture.home,
        &fixture.group_id,
        "x",
        AutoSwitchContext {
            decision: ExhaustionDecision {
                cycle_key: cycle_key.clone(),
                resets_at: Some(resets_at),
                reason: FallbackReason::UsageLimit,
                interrupted_event_id: None,
            },
            primary_account_scope: None,
            primary_windows: Vec::new(),
        },
    )
    .expect("switch_auto");

    // First run writes ledger and marker; then simulate crash between ledger write and marker save
    // by clearing `switched_notified_cycle` while leaving the ledger event intact.
    let first_actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(first_actions.len(), 1);
    fallback_auto::execute_notice(&fixture.home, first_actions[0].clone());
    assert_eq!(user_notices(&fixture).len(), 1);

    fixture.mutate(|doc| {
        let actor = actors::find(doc, "x").cloned().expect("actor");
        let mut state = core_auto::for_actor(doc, &actor).expect("state");
        state.switched_notified_cycle = None;
        core_auto::upsert(doc, state);
    });

    // Restart scan runs backfill again: must NOT append a second ledger event, and must restore marker.
    let retry_actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(retry_actions.len(), 1);
    fallback_auto::execute_notice(&fixture.home, retry_actions[0].clone());

    assert_eq!(
        user_notices(&fixture).len(),
        1,
        "must never send a duplicate switched notice"
    );
    assert_eq!(
        core_auto::for_actor(&fixture.group(), &fixture.actor())
            .and_then(|s| s.switched_notified_cycle)
            .as_deref(),
        Some(cycle_key.as_str())
    );
    assert!(fallback_auto::scan_actions(&fixture.home).is_empty());

    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn daemon_restart_after_auto_switch_start_failure_backfills_start_failed_notice() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("agy-start-fail");
    ensure_fake_agy_mcp(&agy_home);
    trust_workspace_in_agy(&agy_home, &fixture.workspace);
    let claude_dir = fixture.workspace.join("claude-start-fail");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_agy_profile(
        &fixture.home,
        "fb-agy-badcmd",
        &agy_home,
        &["/nonexistent-cccc-fallback-binary-xyz"],
    );
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "title": "dev",
                        "runtime": "claude",
                        "command": ["sh", "-c", "exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy-badcmd",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    let resets_at = (Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
    let switched = switch_auto(
        &fixture.home,
        &fixture.group_id,
        "x",
        AutoSwitchContext {
            decision: ExhaustionDecision {
                cycle_key: format!("claude:reset:{resets_at}"),
                resets_at: Some(resets_at),
                reason: FallbackReason::UsageLimit,
                interrupted_event_id: None,
            },
            primary_account_scope: None,
            primary_windows: Vec::new(),
        },
    )
    .expect("switch_auto");
    assert_eq!(switched["switched"], json!(true));
    assert_eq!(switched["start"], json!("error"));

    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    fallback_auto::execute_notice(&fixture.home, actions[0].clone());

    let notices = user_notices(&fixture);
    assert_eq!(notices.len(), 1);
    let text = notices[0].data["text"].as_str().expect("text");
    assert!(
        text.contains("未能自动启动"),
        "start-failed backfill must tell user it failed to start, got: {text}"
    );
    assert_eq!(
        notices[0].data["fallback_notice"]["start_failed"],
        json!(true)
    );
}

#[test]
fn fallback_workspace_trust_op_checks_selected_scope_and_profile_read_only() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("agy-trust-op");
    let trusted_dir = fixture._temp.path().join("trusted-ws");
    let nested_dir = trusted_dir.join("nested-child");
    std::fs::create_dir_all(&nested_dir).expect("nested");

    let trusted_scope = scope::detect(&trusted_dir).expect("scope");
    let nested_scope = scope::detect(&nested_dir).expect("scope");
    group_scope::attach_with_activation(
        &fixture.store(),
        &fixture.group_id,
        trusted_scope.clone(),
        false,
    )
    .expect("attach trusted");
    group_scope::attach_with_activation(
        &fixture.store(),
        &fixture.group_id,
        nested_scope.clone(),
        false,
    )
    .expect("attach nested");

    upsert_agy_profile(
        &fixture.home,
        "fb-agy-op",
        &agy_home,
        &["sh", "-c", "exec sleep 30"],
    );
    trust_workspace_in_agy(&agy_home, &trusted_dir);

    // Default active scope (`fixture.workspace`) is not trusted.
    let untrusted = fixture.request(
        "fallback_workspace_trust",
        json!({
            "runtime": "antigravity",
            "profile_id": "fb-agy-op",
            "profile_scope": "global",
            "profile_owner": "",
        }),
    );
    assert!(untrusted.ok, "op failed: {:?}", untrusted.error);
    assert_eq!(untrusted.result["trust"], json!("untrusted"));

    // Switching directory to `trusted_scope` returns `trusted`.
    let trusted = fixture.request(
        "fallback_workspace_trust",
        json!({
            "runtime": "antigravity",
            "scope_key": trusted_scope.scope_key,
            "profile_id": "fb-agy-op",
            "profile_scope": "global",
            "profile_owner": "",
        }),
    );
    assert!(trusted.ok, "op failed: {:?}", trusted.error);
    assert_eq!(trusted.result["trust"], json!("trusted"));

    // Child directory under a trusted parent conservatively returns `unknown` (never `untrusted`).
    let unknown = fixture.request(
        "fallback_workspace_trust",
        json!({
            "runtime": "antigravity",
            "scope_key": nested_scope.scope_key,
            "profile_id": "fb-agy-op",
            "profile_scope": "global",
            "profile_owner": "",
        }),
    );
    assert!(unknown.ok, "op failed: {:?}", unknown.error);
    assert_eq!(unknown.result["trust"], json!("unknown"));

    // Non-AGY runtime returns null trust without error.
    let codex = fixture.request("fallback_workspace_trust", json!({"runtime": "codex"}));
    assert!(codex.ok, "codex op failed: {:?}", codex.error);
    assert_eq!(codex.result["trust"], Value::Null);
}

#[test]
fn recovered_notified_cycle_projects_fallback_primary_recovered_true() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("agy-rec-proj");
    ensure_fake_agy_mcp(&agy_home);
    trust_workspace_in_agy(&agy_home, &fixture.workspace);
    upsert_agy_profile(
        &fixture.home,
        "fb-agy-rp",
        &agy_home,
        &["sh", "-c", "exec sleep 30"],
    );
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "runtime": "claude",
                        "command": ["sh", "-c", "exec sleep 30"],
                        "fallback_profile_id": "fb-agy-rp",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true, "start": false}),
            )
            .ok
    );

    // Mark state as an auto switch whose recovery notice was already sent for this cycle
    // (without relying on a future resets_at or an ongoing usage drop snapshot).
    fixture.mutate(|doc| {
        let actor = actors::find(doc, "x").cloned().expect("actor");
        let mut state = core_auto::for_actor(doc, &actor).expect("state");
        state.trigger = Some(FallbackTrigger::Auto);
        state.reason = Some(FallbackReason::UsageLimit);
        state.cycle_key = "claude:quota_error".into();
        state.resets_at = None;
        state.recovered_notified_cycle = Some("claude:quota_error".into());
        core_auto::upsert(doc, state);
    });

    let listed = fixture.request("actor_list", json!({}));
    assert!(listed.ok, "{:?}", listed.error);
    assert_eq!(
        listed.result["actors"][0]["fallback_primary_recovered"],
        json!(true),
        "actor_list must project fallback_primary_recovered=true once recovery was notified"
    );
}
