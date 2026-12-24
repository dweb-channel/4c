//! Additional end-to-end tests for automatic fallback edge cases:
//! ambiguous rate-limit reminders, billing-error post-restore turn gating,
//! reset-time drift tolerance, PTY unreplied handoff listing, and AGY
//! workspace trust projection + waiting-confirmation reminders.
use super::*;
use crate::ops::fallback_auto::{self, PendingAction};
use crate::ops::runtime_delivery::{self, DeliveryOutcome};
use cccc_contracts::{ActorRuntime, GroupState};
use cccc_core::fallback_auto::{self as core_auto, FallbackReason};
use cccc_core::usage_limits;
use chrono::Utc;
use std::collections::BTreeMap;

fn upsert_profile(home: &HomeLayout, id: &str, runtime: &str, command: &[&str]) {
    let store = cccc_core::profiles::ProfileStore::new(home.clone()).expect("profile store");
    let mut map = serde_json::Map::new();
    map.insert("id".into(), json!(id));
    map.insert("name".into(), json!(format!("Profile {id}")));
    map.insert("scope".into(), json!("global"));
    map.insert("owner_id".into(), json!(""));
    map.insert("runtime".into(), json!(runtime));
    map.insert("command".into(), json!(command));
    store.upsert(map, None).expect("upsert profile");
}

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

fn user_notices(fixture: &Fixture) -> Vec<Event> {
    fixture
        .events("chat.message")
        .into_iter()
        .filter(|event| event.data.contains_key("fallback_notice"))
        .collect()
}

#[test]
fn ambiguous_rate_limit_notifies_user_once_without_auto_switching() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-ambiguous");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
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
                        "command": ["sh", "-c", "printf '\\033]7501;state=idle\\007'; exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    // Official Claude Code StopFailure doc example ("API Error: Rate limit reached")
    // without reached usage_limits must notify only and never auto-switch.
    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&fixture.actor()),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "rate_limit",
        Some("429 Too Many Requests".into()),
        Some("API Error: Rate limit reached".into()),
        None,
    )
    .expect("write signal");

    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    assert!(matches!(
        actions[0],
        PendingAction::NotifyAmbiguousRateLimit { .. }
    ));

    fallback_auto::execute_notice(&fixture.home, actions[0].clone());

    // Member stays on Claude (not auto-switched).
    assert!(!cccc_core::fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    assert_eq!(fixture.actor().runtime, ActorRuntime::Claude);

    // Exactly one notice addressed to user with `sender_title: "CCCC"`.
    let notices = user_notices(&fixture);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].data["sender_title"], json!("CCCC"));
    let text = notices[0].data["text"].as_str().expect("text");
    assert!(text.contains("限流"));
    assert!(text.contains("手动切换"));

    // Repeated scan or another ambiguous error in the same outage cooldown does not spam.
    assert!(fallback_auto::scan_actions(&fixture.home).is_empty());
    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&fixture.actor()),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "rate_limit",
        Some("429 again".into()),
        None,
        None,
    )
    .expect("second signal");
    assert!(fallback_auto::scan_actions(&fixture.home).is_empty());
}

#[test]
fn billing_error_has_no_recovery_reminder_and_waits_for_completed_turn_after_restore() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-billing");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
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
                        "command": ["sh", "-c", "printf '\\033]7501;state=idle\\007'; exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&fixture.actor()),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "billing_error",
        Some("Credit balance too low".into()),
        Some("Your credit balance is too low to access the Anthropic API.".into()),
        None,
    )
    .expect("write billing signal");

    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());

    let listed = fixture.request("actor_list", json!({}));
    let row = &listed.result["actors"][0];
    assert_eq!(row["fallback_active"], json!(true));
    assert_eq!(row["fallback_reason"], json!("billing_error"));
    assert!(
        row.get("fallback_resets_at").is_none(),
        "billing_error has no reset time"
    );
    assert_eq!(row["fallback_primary_recovered"], json!(false));

    let notices = user_notices(&fixture);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].data["sender_title"], json!("CCCC"));
    let text = notices[0].data["text"].as_str().expect("text");
    assert!(text.contains("余额用完了"));
    assert!(!text.contains("恢复"));

    // Even hours later, billing_error never triggers a recovery reminder.
    assert!(
        !fallback_auto::scan_actions_at(&fixture.home, Utc::now() + chrono::Duration::hours(24))
            .iter()
            .any(|action| matches!(action, PendingAction::NotifyRecovered { .. })),
        "billing_error must never emit a recovery reminder"
    );

    // User manually restores to Claude -> subsequent billing_error stays suppressed
    // until Claude completes a turn first.
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": false})
            )
            .ok
    );
    assert!(fixture.group().running);

    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&fixture.actor()),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "billing_error",
        Some("Credit balance too low".into()),
        None,
        None,
    )
    .expect("repeat billing signal before turn");
    assert!(
        fallback_auto::scan_actions(&fixture.home).is_empty(),
        "billing_error must stay suppressed until primary completes a turn"
    );

    // Record a completed turn from Claude in the ledger, then a new billing_error.
    let ledger_path = fixture
        .store()
        .ledger_path(&fixture.group_id)
        .expect("ledger");
    let mut turn_msg = Event::new("chat.message", &fixture.group_id);
    turn_msg.by = "x".into();
    turn_msg.ts = (Utc::now() + chrono::Duration::seconds(1)).to_rfc3339();
    turn_msg.data.insert("text".into(), json!("completed work"));
    turn_msg.data.insert("to".into(), json!(["user"]));
    ledger::append(&ledger_path, &turn_msg).expect("append turn");

    // Signal recorded AFTER the completed turn unlocks auto-switch again.
    let signal_path = core_auto::signal_path(&fixture.home, &fixture.group_id, "x").expect("path");
    let mut sig =
        core_auto::read_signal(&fixture.home, &fixture.group_id, &fixture.actor()).expect("signal");
    sig.recorded_at = (Utc::now() + chrono::Duration::seconds(2)).to_rfc3339();
    cccc_core::fs::write_json(&signal_path, &sig).expect("update signal ts");

    let unlocked =
        fallback_auto::scan_actions_at(&fixture.home, Utc::now() + chrono::Duration::seconds(3));
    assert_eq!(unlocked.len(), 1);
    match &unlocked[0] {
        PendingAction::AutoSwitch { decision, .. } => {
            assert_eq!(decision.reason, FallbackReason::BillingError);
        }
        other => panic!("expected AutoSwitch, got {other:?}"),
    }
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn reset_timestamp_drift_within_tolerance_does_not_retrigger_after_manual_restore() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-drift");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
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
                        "command": ["sh", "-c", "printf '\\033]7501;state=idle\\007'; exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    let scope = crate::ops::usage_limits::actor_account_scope(
        &fixture.home,
        &fixture.group_id,
        &fixture.actor(),
        ActorRuntime::Claude,
    )
    .expect("scope");
    let reset_base = (Utc::now() + chrono::Duration::hours(2)).timestamp();
    let report_a = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {"five_hour": {"used_percentage": 100, "resets_at": reset_base}}
    }))
    .expect("report a");
    usage_limits::record_now_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&scope),
        report_a,
    )
    .expect("record a");

    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());

    // User manually restores before reset (keeping member enabled/running) and waits for idle.
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": false})
            )
            .ok
    );
    assert!(fixture.group().running);
    let idle_deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(
        crate::ops::working_state::readiness(&fixture.home, &fixture.group(), &fixture.actor()),
        crate::ops::working_state::Readiness::Free { .. }
    ) {
        assert!(
            Instant::now() < idle_deadline,
            "restored PTY did not report idle"
        );
        std::thread::sleep(Duration::from_millis(25));
    }

    // Provider re-reports the same window shifted by 45 seconds.
    let report_drifted = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {"five_hour": {"used_percentage": 100, "resets_at": reset_base + 45}}
    }))
    .expect("report drifted");
    usage_limits::record_now_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&scope),
        report_drifted,
    )
    .expect("record drifted");

    assert!(
        fallback_auto::scan_actions(&fixture.home).is_empty(),
        "minor resets_at jitter must be treated as the same suppressed cycle"
    );
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn pty_handoff_lists_recent_accepted_unreplied_messages_for_verification() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-pty-handoff");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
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
                        "command": ["sh", "-c", "printf '\\033]7501;state=idle\\007'; exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    let group = fixture.group();
    let actor = fixture.actor();
    // Older message already replied by the actor -> must NOT be listed.
    let old_msg = fixture.send(&group, &actor, "old task".into());
    runtime_delivery::append_state(
        &fixture.home,
        &fixture.group_id,
        &actor.id,
        &actor.created_at,
        &old_msg.id,
        "pty",
        DeliveryOutcome::Accepted(None),
    )
    .expect("accept old");
    let ledger_path = fixture
        .store()
        .ledger_path(&fixture.group_id)
        .expect("ledger");
    let mut reply = Event::new("chat.message", &fixture.group_id);
    reply.by = actor.id.clone();
    reply.data.insert("text".into(), json!("done old task"));
    reply.data.insert("reply_to".into(), json!(old_msg.id));
    ledger::append(&ledger_path, &reply).expect("reply old");

    // Two recent messages accepted by the PTY right before quota ran out, with no reply yet.
    let pending_1 = fixture.send(&group, &actor, "deploy hotfix".into());
    let pending_2 = fixture.send(&group, &actor, "also check logs".into());
    for msg in [&pending_1, &pending_2] {
        runtime_delivery::append_state(
            &fixture.home,
            &fixture.group_id,
            &actor.id,
            &actor.created_at,
            &msg.id,
            "pty",
            DeliveryOutcome::Accepted(None),
        )
        .expect("accept pending");
    }

    // Trigger automatic switch via billing error (no interrupted_event_id as in PTY).
    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&actor),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "billing_error",
        Some("Credit balance too low".into()),
        None,
        None,
    )
    .expect("signal");

    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());

    let handoff = fixture.notices().pop().expect("handoff notice");
    let recent_ids = handoff.data["recent_delivered_unreplied"]
        .as_array()
        .expect("recent_delivered_unreplied")
        .iter()
        .filter_map(|item| item["event_id"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        recent_ids,
        vec![pending_2.id.as_str(), pending_1.id.as_str()],
        "must include unreplied tail newest-first and omit already-replied old_msg"
    );
    let body = handoff.data["message"].as_str().expect("body");
    assert_eq!(handoff.data["auto_fallback_reason"], json!("billing_error"));
    assert!(body.contains("CCCC automatically switched"));
    assert!(body.contains("credit balance was exhausted"));
    assert!(!body.contains("The user switched"));
    assert!(body.contains("continue it immediately without waiting for the user"));
    assert!(body.contains("CCCC already notified the user"));
    assert!(body.contains(&pending_1.id));
    assert!(body.contains(&pending_2.id));
    assert!(!body.contains(&old_msg.id));
    assert!(body.contains("may already have been partially or completely handled"));
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn agy_workspace_trust_projection_and_waiting_confirmation_notice_work_read_only() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("fake-agy-home");
    ensure_fake_agy_mcp(&agy_home);
    let claude_dir = fixture.workspace.join("claude-trust");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");

    let store = ProfileStore::new(fixture.home.clone()).expect("profile store");
    let mut map = serde_json::Map::new();
    map.insert("id".into(), json!("fb-agy-trust"));
    map.insert("name".into(), json!("AGY Trust Test"));
    map.insert("scope".into(), json!("global"));
    map.insert("owner_id".into(), json!(""));
    map.insert("runtime".into(), json!("antigravity"));
    map.insert("command".into(), json!(["sh", "-c", "exec sleep 30"]));
    store.upsert(map, None).expect("upsert profile");
    store
        .replace_secrets_ref(
            "fb-agy-trust",
            "global",
            "",
            BTreeMap::from([("HOME".into(), agy_home.display().to_string())]),
        )
        .expect("secrets");

    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "title": "dev",
                        "runtime": "claude",
                        "command": ["sh", "-c", "printf '\\033]7501;state=idle\\007'; exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy-trust",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    // Before trusting workspace -> projected as `untrusted`, settings file not created.
    let listed = fixture.request("actor_list", json!({}));
    assert_eq!(
        listed.result["actors"][0]["fallback_workspace_trust"],
        json!("untrusted")
    );
    let settings_path = agy_home.join(".gemini/antigravity-cli/settings.json");
    assert!(!settings_path.exists());

    // Trigger auto switch so AGY PTY starts while workspace is untrusted and readiness is unknown.
    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&fixture.actor()),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "billing_error",
        Some("Credit balance too low".into()),
        None,
        None,
    )
    .expect("signal");
    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());

    // After grace period passes with AGY still untrusted & unready -> emits waiting-confirmation reminder once.
    let future = Utc::now() + chrono::Duration::seconds(fallback_auto::NOT_READY_GRACE_SECS + 5);
    let wait_actions = fallback_auto::scan_actions_at(&fixture.home, future);
    assert_eq!(wait_actions.len(), 1);
    assert!(matches!(
        wait_actions[0],
        PendingAction::NotifyWaitingConfirmation { .. }
    ));
    fallback_auto::execute_notice(&fixture.home, wait_actions[0].clone());

    let notices = user_notices(&fixture);
    assert_eq!(notices.len(), 2);
    assert_eq!(notices[1].data["sender_title"], json!("CCCC"));
    let text = notices[1].data["text"].as_str().expect("text");
    assert!(text.contains("等待确认"));
    assert!(text.contains("AGY"));

    // Reminder is sent at most once for this switch cycle.
    assert!(
        fallback_auto::scan_actions_at(&fixture.home, future + chrono::Duration::minutes(2))
            .is_empty()
    );

    // Once the user trusts the workspace in AGY settings, projection flips to `trusted`.
    std::fs::create_dir_all(settings_path.parent().expect("parent")).expect("dir");
    std::fs::write(
        &settings_path,
        json!({"trustedWorkspaces": [fixture.workspace.display().to_string()]}).to_string(),
    )
    .expect("write settings");
    let listed_trusted = fixture.request("actor_list", json!({}));
    assert_eq!(
        listed_trusted.result["actors"][0]["fallback_workspace_trust"],
        json!("trusted")
    );
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn restore_to_claude_waiting_for_selection_notifies_user_once() {
    let fixture = Fixture::new();
    let agy_home = fixture.workspace.join("agy-restore-wait");
    ensure_fake_agy_mcp(&agy_home);
    let claude_dir = fixture.workspace.join("claude-restore-wait");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");

    let store = ProfileStore::new(fixture.home.clone()).expect("profile store");
    let mut map = serde_json::Map::new();
    map.insert("id".into(), json!("fb-agy-restore"));
    map.insert("name".into(), json!("AGY"));
    map.insert("scope".into(), json!("global"));
    map.insert("owner_id".into(), json!(""));
    map.insert("runtime".into(), json!("antigravity"));
    map.insert("command".into(), json!(["sh", "-c", "exec sleep 30"]));
    store.upsert(map, None).expect("upsert profile");
    store
        .replace_secrets_ref(
            "fb-agy-restore",
            "global",
            "",
            BTreeMap::from([("HOME".into(), agy_home.display().to_string())]),
        )
        .expect("secrets");

    // Primary Claude command emits OSC 7501 `blocked:kind=question` to simulate
    // Claude waiting on an interactive prompt (e.g. `--resume` conversation picker).
    let blocked_script = "printf '\\033]7501;state=blocked:kind=question\\007'; exec sleep 30";
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "title": "dev",
                        "runtime": "claude",
                        "command": ["sh", "-c", blocked_script],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy-restore",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    // Switch to fallback manually (handoff must say "The user switched"), then restore.
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true})
            )
            .ok
    );
    let manual_handoff = fixture.notices().pop().expect("manual handoff");
    assert!(manual_handoff.data.get("auto_fallback_reason").is_none());
    let manual_body = manual_handoff.data["message"].as_str().expect("body");
    assert!(manual_body.contains("The user switched"));
    assert!(!manual_body.contains("CCCC automatically switched"));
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
        != crate::ops::working_state::Readiness::Blocked
    {
        assert!(
            Instant::now() < deadline,
            "restored PTY did not report blocked state"
        );
        std::thread::sleep(Duration::from_millis(25));
    }

    // Before grace period -> no reminder yet.
    assert!(fallback_auto::scan_actions(&fixture.home).is_empty());

    // After grace period -> sends a single "restored to Claude, waiting for selection" notice as CCCC.
    let future = Utc::now() + chrono::Duration::seconds(fallback_auto::NOT_READY_GRACE_SECS + 5);
    let wait_actions = fallback_auto::scan_actions_at(&fixture.home, future);
    assert_eq!(wait_actions.len(), 1);
    assert!(matches!(
        wait_actions[0],
        PendingAction::NotifyWaitingConfirmation { .. }
    ));
    fallback_auto::execute_notice(&fixture.home, wait_actions[0].clone());

    let notices = user_notices(&fixture);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].data["sender_title"], json!("CCCC"));
    assert_eq!(
        notices[0].data["fallback_notice"]["direction"],
        json!("to_primary")
    );
    let text = notices[0].data["text"].as_str().expect("text");
    assert!(text.contains("已切回 Claude"));
    assert!(text.contains("等待选择"));

    // Same process start does not notify again.
    assert!(
        fallback_auto::scan_actions_at(&fixture.home, future + chrono::Duration::minutes(2))
            .is_empty()
    );
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn unknown_and_blocked_readiness_require_member_failure_signal_before_auto_switch() {
    use crate::ops::working_state::Readiness;

    // Pure readiness gate check.
    assert!(!fallback_auto::can_auto_switch_in_readiness(
        Readiness::Working,
        true
    ));
    assert!(fallback_auto::can_auto_switch_in_readiness(
        Readiness::Free { since: None },
        false
    ));
    assert!(fallback_auto::can_auto_switch_in_readiness(
        Readiness::Stopped,
        false
    ));
    assert!(!fallback_auto::can_auto_switch_in_readiness(
        Readiness::Unknown,
        false
    ));
    assert!(fallback_auto::can_auto_switch_in_readiness(
        Readiness::Unknown,
        true
    ));
    assert!(!fallback_auto::can_auto_switch_in_readiness(
        Readiness::Blocked,
        false
    ));
    assert!(fallback_auto::can_auto_switch_in_readiness(
        Readiness::Blocked,
        true
    ));

    // Integration: a running PTY reporting `Blocked` (waiting on a user prompt)
    // must NOT be auto-switched by shared account exhaustion alone, but DOES
    // switch once this member itself records a fresh failure signal.
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-blocked-guard");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
    );
    let blocked_script = "printf '\\033]7501;state=blocked:kind=question\\007'; exec sleep 30";
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "runtime": "claude",
                        "command": ["sh", "-c", blocked_script],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);
    assert!(fixture.request("actor_start", json!({"actor_id": "x"})).ok);
    let deadline = Instant::now() + Duration::from_secs(5);
    while crate::ops::working_state::readiness(&fixture.home, &fixture.group(), &fixture.actor())
        != Readiness::Blocked
    {
        assert!(Instant::now() < deadline, "PTY did not reach Blocked state");
        std::thread::sleep(Duration::from_millis(25));
    }

    // Shared account usage reaches 100%, but this member has no failure signal of its own.
    let scope = crate::ops::usage_limits::actor_account_scope(
        &fixture.home,
        &fixture.group_id,
        &fixture.actor(),
        ActorRuntime::Claude,
    )
    .expect("scope");
    let resets_at = (Utc::now() + chrono::Duration::hours(2)).timestamp();
    let report = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {"five_hour": {"used_percentage": 100, "resets_at": resets_at}}
    }))
    .expect("report");
    usage_limits::record_now_for_scope(&fixture.home, &fixture.group_id, "x", Some(&scope), report)
        .expect("record");
    assert!(
        fallback_auto::scan_actions(&fixture.home).is_empty(),
        "Blocked member waiting on user prompt must not be interrupted by shared quota alone"
    );

    // Once this member itself hits a fresh StopFailure, switching is allowed.
    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&fixture.actor()),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "rate_limit",
        Some("429 Too Many Requests".into()),
        None,
        None,
    )
    .expect("signal");
    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions[0], PendingAction::AutoSwitch { .. }));

    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn transient_switch_failure_retries_with_backoff_then_notifies_once_in_plain_chinese() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-retry");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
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
                        "command": ["sh", "-c", "printf '\\033]7501;state=idle\\007'; exec sleep 30"],
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    let scope = crate::ops::usage_limits::actor_account_scope(
        &fixture.home,
        &fixture.group_id,
        &fixture.actor(),
        ActorRuntime::Claude,
    )
    .expect("scope");
    let now = Utc::now();
    let reset_ts = (now + chrono::Duration::hours(2)).timestamp();
    let resets_rfc = chrono::DateTime::from_timestamp(reset_ts, 0)
        .expect("ts")
        .to_rfc3339();
    let cycle_key = format!("claude:reset:{resets_rfc}");
    let report = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {"five_hour": {"used_percentage": 100, "resets_at": reset_ts}}
    }))
    .expect("report");
    usage_limits::record_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&scope),
        report,
        now,
    )
    .expect("record");

    let store = fixture.store();
    let actor_gen = actors::generation_identity(&fixture.actor());
    let raw_err = "actor_switch_conflict: concurrent user edit in progress";

    // Attempt 1 & 2: transient failure schedules retry backoff and sends NO user notice yet.
    for attempt in 1..fallback_auto::MAX_TRANSIENT_RETRIES {
        let t = now + chrono::Duration::seconds(i64::from(attempt - 1) * 15);
        let exhausted = fallback_auto::record_switch_failure(
            &fixture.home,
            &store,
            &fixture.group_id,
            "x",
            &actor_gen,
            "dev",
            ActorRuntime::Claude,
            FallbackReason::UsageLimit,
            &cycle_key,
            Some(&resets_rfc),
            "actor_switch_conflict",
            raw_err,
            t,
        );
        assert!(!exhausted, "attempt {attempt} should still retry");
        assert!(user_notices(&fixture).is_empty());
        // Within backoff window -> scan skips.
        assert!(
            fallback_auto::scan_actions_at(&fixture.home, t + chrono::Duration::seconds(2))
                .is_empty()
        );
        // After backoff window -> scan retries.
        let retry = fallback_auto::scan_actions_at(
            &fixture.home,
            t + chrono::Duration::seconds(fallback_auto::TRANSIENT_RETRY_BACKOFF_SECS + 1),
        );
        assert_eq!(retry.len(), 1);
        assert!(matches!(retry[0], PendingAction::AutoSwitch { .. }));
    }

    // Attempt 3: retries exhausted -> locks cycle and emits one plain Chinese notice without raw English.
    let final_t = now + chrono::Duration::seconds(60);
    let exhausted = fallback_auto::record_switch_failure(
        &fixture.home,
        &store,
        &fixture.group_id,
        "x",
        &actor_gen,
        "dev",
        ActorRuntime::Claude,
        FallbackReason::UsageLimit,
        &cycle_key,
        Some(&resets_rfc),
        "actor_switch_conflict",
        raw_err,
        final_t,
    );
    assert!(exhausted);
    let notices = user_notices(&fixture);
    assert_eq!(notices.len(), 1);
    let text = notices[0].data["text"].as_str().expect("text");
    assert!(text.contains("手动切换"));
    assert!(
        !text.contains("concurrent user edit"),
        "raw English error must stay in diagnostics log, got: {text}"
    );
    assert!(
        fallback_auto::scan_actions_at(&fixture.home, final_t + chrono::Duration::minutes(5))
            .is_empty(),
        "cycle must stay locked after retries are exhausted"
    );
    let diag = core_auto::diagnostics_path(&fixture.home, &fixture.group_id).expect("diag");
    let diag_text = std::fs::read_to_string(diag).expect("diag text");
    assert!(diag_text.contains(raw_err));
}
