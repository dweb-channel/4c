//! End-to-end tests for automatic fallback switching, recovery reminders,
//! failure backoff, manual-restore suppression, and StopFailure hook injection.
use super::*;
use crate::ops::fallback_auto::{self, PendingAction};
use cccc_contracts::{ActorRuntime, GroupState};
use cccc_core::fallback_auto as core_auto;
use cccc_core::usage_limits;
use chrono::{TimeZone, Utc};
use std::collections::BTreeMap;

fn upsert_profile(
    home: &HomeLayout,
    id: &str,
    runtime: &str,
    command: &[&str],
    secrets: BTreeMap<String, String>,
) {
    let store = cccc_core::profiles::ProfileStore::new(home.clone()).expect("profile store");
    let mut map = serde_json::Map::new();
    map.insert("id".into(), json!(id));
    map.insert("name".into(), json!(format!("Profile {id}")));
    map.insert("scope".into(), json!("global"));
    map.insert("owner_id".into(), json!(""));
    map.insert("runtime".into(), json!(runtime));
    map.insert("command".into(), json!(command));
    store.upsert(map, None).expect("upsert profile");
    if !secrets.is_empty() {
        store
            .replace_secrets_ref(id, "global", "", secrets)
            .expect("secrets");
    }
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

fn user_messages(fixture: &Fixture) -> Vec<Event> {
    fixture
        .events("chat.message")
        .into_iter()
        .filter(|event| {
            event.by == "system"
                && event
                    .data
                    .get("to")
                    .and_then(Value::as_array)
                    .is_some_and(|to| to.iter().any(|item| item == "user"))
        })
        .collect()
}

#[test]
fn auto_switch_triggers_on_codex_reached_notifies_user_once_and_hands_off_interrupted_message() {
    let fixture = Fixture::new();
    let codex_dir = fixture.workspace.join("codex-home");
    std::fs::create_dir_all(&codex_dir).expect("codex dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
        BTreeMap::new(),
    );
    let setup = fixture.request(
        "actor_update",
        json!({
            "actor_id": "x",
            "patch": {
                "title": "dev",
                "runtime": "codex",
                "command": ["sh", "-c", "exec sleep 30"],
                "env": {"CODEX_HOME": codex_dir.to_string_lossy()},
                "fallback_profile_id": "fb-agy",
                "enabled": true,
            }
        }),
    );
    assert!(setup.ok, "{:?}", setup.error);
    enable_running_group(&fixture);

    // Seed a real user message that was interrupted when quota ran out.
    let interrupted = fixture.send(&fixture.group(), &fixture.actor(), "finish task".into());
    let actor = fixture.actor();
    let codex_scope = crate::ops::usage_limits::actor_account_scope(
        &fixture.home,
        &fixture.group_id,
        &actor,
        ActorRuntime::Codex,
    )
    .expect("codex scope");
    let resets_at = (Utc::now() + chrono::Duration::hours(2)).timestamp();
    let codex_exhausted = usage_limits::codex_app_server::merge(
        None,
        &json!({
            "limitId": "codex",
            "primary": {"usedPercent": 100, "windowDurationMins": 10080, "resetsAt": resets_at},
            "secondary": null,
            "planType": "pro"
        }),
    )
    .expect("codex report");
    usage_limits::record_now_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&codex_scope),
        codex_exhausted,
    )
    .expect("record codex exhaustion");
    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&actor),
        ActorRuntime::Codex,
        "managed_turn_failed",
        "turn_failed",
        Some("quota exceeded".into()),
        None,
        Some(interrupted.id.clone()),
    )
    .expect("write interrupted signal");

    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions[0], PendingAction::AutoSwitch { .. }));

    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());

    let after = fixture.actor();
    assert_eq!(after.runtime, ActorRuntime::Antigravity);
    assert!(cccc_core::fallback_primaries::is_active(
        &fixture.group(),
        &after
    ));

    // Verify UI projection fields exposed by `actor_list`.
    let listed = fixture.request("actor_list", json!({}));
    assert!(listed.ok, "{:?}", listed.error);
    let row = &listed.result["actors"][0];
    assert_eq!(row["fallback_active"], json!(true));
    assert_eq!(row["primary_runtime"], json!("codex"));
    assert_eq!(row["fallback_trigger"], json!("auto"));
    assert_eq!(row["fallback_reason"], json!("usage_limit"));
    assert!(row["fallback_resets_at"].is_string());
    assert_eq!(row["fallback_primary_recovered"], json!(false));
    assert!(row.get("fallback_auto_error").is_none());

    // Interrupted event id and automatic-continuation instructions must be present
    // in the handoff notice so the fallback member picks up unfinished work directly.
    let handoff = fixture.notices().pop().expect("handoff notice");
    assert_eq!(handoff.data["interrupted_event_id"], json!(interrupted.id));
    assert_eq!(handoff.data["auto_fallback_reason"], json!("usage_limit"));
    let handoff_msg = handoff.data["message"].as_str().expect("handoff message");
    assert!(handoff_msg.contains("CCCC automatically switched"));
    assert!(handoff_msg.contains("quota was exhausted"));
    assert!(!handoff_msg.contains("The user switched"));
    assert!(handoff_msg.contains("continue it immediately without waiting for the user"));
    assert!(handoff_msg.contains("do not invent new tasks"));
    assert!(handoff_msg.contains("CCCC already notified the user"));
    assert!(handoff_msg.contains("do not send a message"));
    let unconfirmed_ids = handoff.data["unconfirmed"]
        .as_array()
        .expect("unconfirmed list")
        .iter()
        .filter_map(|item| item["event_id"].as_str())
        .collect::<Vec<_>>();
    assert!(
        unconfirmed_ids.contains(&interrupted.id.as_str()),
        "interrupted message must appear in handoff unconfirmed list"
    );

    // Exactly one user message in local time (no raw UTC `Z` suffix).
    let messages = user_messages(&fixture);
    assert_eq!(messages.len(), 1);
    let text = messages[0].data["text"].as_str().expect("text");
    assert!(text.contains("Codex"));
    assert!(text.contains("dev"));
    assert!(text.contains("AGY"));
    assert!(
        !text.contains('Z'),
        "user message must use local timezone, not UTC: {text}"
    );

    // Re-running scan/execute (e.g. after daemon restart) must neither re-switch nor re-notify.
    assert!(fallback_auto::scan_actions(&fixture.home).is_empty());
    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());
    assert_eq!(user_messages(&fixture).len(), 1);
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn auto_switch_waits_while_working_and_ignores_transient_or_auth_errors() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-home");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
        BTreeMap::new(),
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
                        "env": {"CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy()},
                        "fallback_profile_id": "fb-agy",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    // Auth failure and server overload must not trigger any action.
    for (error, details) in [
        ("authentication_failed", "Not logged in"),
        ("server_error", "529 Overloaded"),
    ] {
        core_auto::write_signal(
            &fixture.home,
            &fixture.group_id,
            "x",
            &actors::generation_identity(&fixture.actor()),
            ActorRuntime::Claude,
            "claude_stop_failure",
            error,
            Some(details.into()),
            None,
            None,
        )
        .expect("write signal");
        assert!(
            fallback_auto::scan_actions(&fixture.home).is_empty(),
            "error={error} details={details} must not trigger fallback"
        );
    }

    // Transient RPM rate_limit must NOT auto-switch; it emits a one-time user notice instead.
    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&fixture.actor()),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "rate_limit",
        Some("Rate limit exceeded: 100 requests per minute".into()),
        None,
        None,
    )
    .expect("write rpm signal");
    let rpm_actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(rpm_actions.len(), 1);
    assert!(matches!(
        rpm_actions[0],
        PendingAction::NotifyAmbiguousRateLimit { .. }
    ));

    // Billing error DOES trigger once the member is not actively working.
    core_auto::write_signal(
        &fixture.home,
        &fixture.group_id,
        "x",
        &actors::generation_identity(&fixture.actor()),
        ActorRuntime::Claude,
        "claude_stop_failure",
        "billing_error",
        Some("Credit balance exhausted".into()),
        None,
        None,
    )
    .expect("write billing signal");

    // Start a real managed PTY via `actor_start` whose process reports OSC 7501
    // `working` state, then transitions to `idle` once the turn ends.
    let release_file = fixture.workspace.join("release-working");
    let script = format!(
        "printf '\\033]7501;state=working\\007'; while [ ! -f '{}' ]; do sleep 0.05; done; printf '\\033]7501;state=idle\\007'; exec sleep 30",
        release_file.display()
    );
    fixture.mutate(|doc| {
        let actor = doc
            .actors
            .iter_mut()
            .find(|actor| actor.id == "x")
            .expect("member x");
        actor.command = vec!["sh".into(), "-c".into(), script];
        actor.runtime_mode = cccc_contracts::RuntimeMode::Default;
    });
    let started = fixture.request("actor_start", json!({"actor_id": "x"}));
    assert!(started.ok, "{:?}", started.error);
    let deadline = Instant::now() + Duration::from_secs(5);
    while crate::ops::working_state::readiness(&fixture.home, &fixture.group(), &fixture.actor())
        != crate::ops::working_state::Readiness::Working
    {
        assert!(
            Instant::now() < deadline,
            "PTY did not report OSC 7501 working state in time (readiness={:?})",
            crate::ops::working_state::readiness(&fixture.home, &fixture.group(), &fixture.actor())
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        fallback_auto::scan_actions(&fixture.home).is_empty(),
        "working member must not be interrupted"
    );

    // Once the turn finishes (`idle`), scan picks up the billing exhaustion.
    std::fs::write(&release_file, "go").expect("release working");
    let idle_deadline = Instant::now() + Duration::from_secs(5);
    while crate::ops::working_state::readiness(&fixture.home, &fixture.group(), &fixture.actor())
        == crate::ops::working_state::Readiness::Working
    {
        assert!(
            Instant::now() < idle_deadline,
            "PTY did not transition to idle in time"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions[0], PendingAction::AutoSwitch { .. }));
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn manual_restore_before_reset_suppresses_same_cycle_and_allows_next_cycle() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-suppress");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
        BTreeMap::new(),
    );
    let idle_script = "printf '\\033]7501;state=idle\\007'; exec sleep 30";
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {
                        "runtime": "claude",
                        "command": ["sh", "-c", idle_script],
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
    let reset_cycle_1 = (Utc::now() + chrono::Duration::hours(2)).timestamp();
    let report_1 = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {"five_hour": {"used_percentage": 100, "resets_at": reset_cycle_1}}
    }))
    .expect("report 1");
    usage_limits::record_now_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&scope),
        report_1,
    )
    .expect("record 1");

    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());
    assert!(cccc_core::fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));

    // User manually restores before reset (keeping enabled/running) -> wait for restored
    // PTY to report idle, then verify automatic re-switch stays suppressed for this cycle.
    let restored = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false}),
    );
    assert!(restored.ok, "{:?}", restored.error);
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
    assert!(
        fallback_auto::scan_actions(&fixture.home).is_empty(),
        "manual restore must suppress auto-switch for the same quota cycle"
    );

    // Next quota cycle (later resets_at) triggers automatic switching again.
    let reset_cycle_2 = (Utc::now() + chrono::Duration::hours(7)).timestamp();
    let report_2 = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {"five_hour": {"used_percentage": 100, "resets_at": reset_cycle_2}}
    }))
    .expect("report 2");
    usage_limits::record_now_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&scope),
        report_2,
    )
    .expect("record 2");
    let next_actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(next_actions.len(), 1);
    assert!(matches!(next_actions[0], PendingAction::AutoSwitch { .. }));
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn recovery_uses_latest_window_notifies_once_and_never_auto_restores() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-recover");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    let agy_home = fixture.workspace.join("agy-trusted");
    ensure_fake_agy_mcp(&agy_home);
    let agy_settings = agy_home.join(".gemini/antigravity-cli/settings.json");
    std::fs::create_dir_all(agy_settings.parent().expect("dir")).expect("dir");
    std::fs::write(
        &agy_settings,
        json!({"trustedWorkspaces": [fixture.workspace.display().to_string()]}).to_string(),
    )
    .expect("trust workspace");
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
        BTreeMap::from([("HOME".into(), agy_home.display().to_string())]),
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
    let t_now = Utc
        .with_ymd_and_hms(2026, 12, 24, 15, 0, 0)
        .single()
        .expect("now");
    let t_five_hour = Utc
        .with_ymd_and_hms(2026, 12, 24, 15, 40, 0)
        .single()
        .expect("5h");
    let t_seven_day = Utc
        .with_ymd_and_hms(2026, 12, 27, 1, 0, 0)
        .single()
        .expect("7d");
    let both_capped = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {
            "five_hour": {"used_percentage": 100, "resets_at": t_five_hour.timestamp()},
            "seven_day": {"used_percentage": 100, "resets_at": t_seven_day.timestamp()}
        }
    }))
    .expect("both capped");
    usage_limits::record_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&scope),
        both_capped,
        t_now,
    )
    .expect("record");

    let actions = fallback_auto::scan_actions_at(&fixture.home, t_now);
    assert_eq!(actions.len(), 1);
    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());

    let state = core_auto::for_actor(&fixture.group(), &fixture.actor()).expect("auto state");
    assert_eq!(
        state.resets_at.as_deref(),
        Some("2026-12-27T01:00:00Z"),
        "latest reset time must win when both windows are reached"
    );

    // Past 5h reset, 7d is still capped -> no recovery notification yet.
    assert!(
        !fallback_auto::scan_actions_at(&fixture.home, t_five_hour + chrono::Duration::minutes(5))
            .iter()
            .any(|action| matches!(action, PendingAction::NotifyRecovered { .. })),
        "must not notify recovered while 7-day window is still capped"
    );

    // Past 7d reset -> notifies once without auto-restoring the member.
    let recovery_action =
        fallback_auto::scan_actions_at(&fixture.home, t_seven_day + chrono::Duration::minutes(1))
            .into_iter()
            .find(|action| matches!(action, PendingAction::NotifyRecovered { .. }))
            .expect("recovery notification due after 7d reset");

    fallback_auto::execute_notify_recovered(&fixture.home, recovery_action.clone());
    // Member remains on fallback (never auto-restores).
    assert!(cccc_core::fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    assert_eq!(fixture.actor().runtime, ActorRuntime::Antigravity);

    let messages = user_messages(&fixture);
    assert_eq!(messages.len(), 2);
    assert!(
        messages[1].data["text"]
            .as_str()
            .expect("text")
            .contains("已恢复")
    );

    // Repeated scan / execute (or restart) must not send a duplicate recovery notice.
    assert!(
        !fallback_auto::scan_actions_at(&fixture.home, t_seven_day + chrono::Duration::minutes(10))
            .iter()
            .any(|action| matches!(action, PendingAction::NotifyRecovered { .. }))
    );
    fallback_auto::execute_notify_recovered(&fixture.home, recovery_action);
    assert_eq!(user_messages(&fixture).len(), 2);
    let _ = fixture.request("actor_stop", json!({"actor_id": "x"}));
    let _ = cccc_runtime::stop(&fixture.group_id, "x");
}

#[test]
fn auto_switch_failure_notifies_once_and_does_not_retry_same_cycle() {
    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-fail");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    upsert_profile(
        &fixture.home,
        "fb-mutated",
        "antigravity",
        &["sh", "-c", "exec sleep 30"],
        BTreeMap::new(),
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
                        "fallback_profile_id": "fb-mutated",
                        "enabled": true,
                    }
                }),
            )
            .ok
    );
    enable_running_group(&fixture);

    // Mutate the fallback Profile to Claude so activation fails with `fallback_same_runtime`.
    upsert_profile(
        &fixture.home,
        "fb-mutated",
        "claude",
        &["sh", "-c", "exec sleep 30"],
        BTreeMap::new(),
    );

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

    let actions = fallback_auto::scan_actions(&fixture.home);
    assert_eq!(actions.len(), 1);
    fallback_auto::execute_auto_switch(&fixture.home, actions[0].clone());

    assert!(!cccc_core::fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    let listed = fixture.request("actor_list", json!({}));
    assert!(
        listed.result["actors"][0]["fallback_auto_error"]
            .as_str()
            .is_some_and(|msg| !msg.is_empty())
    );
    let messages = user_messages(&fixture);
    assert_eq!(messages.len(), 1);
    let text = messages[0].data["text"].as_str().expect("text");
    assert!(text.contains("运行时相同"));
    assert!(
        !text.contains("Fallback Profile must use"),
        "user notice must not expose raw English error text: {text}"
    );
    let diag = core_auto::diagnostics_path(&fixture.home, &fixture.group_id).expect("diag");
    let diag_text = std::fs::read_to_string(diag).expect("diag text");
    assert!(diag_text.contains("fallback_same_runtime"));
    assert!(diag_text.contains("Fallback Profile must use"));

    // Must not retry in the same cycle.
    assert!(fallback_auto::scan_actions(&fixture.home).is_empty());

    // Group show redacts internal `fallback_auto_states`.
    let shown = fixture.request("group_show", json!({}));
    assert!(shown.result["group"].get(core_auto::KEY).is_none());
}

#[test]
fn claude_settings_installs_stop_failure_hook_preserving_user_hooks() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut settings = serde_json::Map::new();
    settings.insert(
        "hooks".into(),
        json!({
            "StopFailure": [
                {"matcher": "server_error", "hooks": [{"type": "command", "command": "echo user"}]}
            ],
            "Stop": [
                {"hooks": [{"type": "command", "command": "echo done"}]}
            ]
        }),
    );
    let env = BTreeMap::from([
        ("CCCC_CLI".into(), "/usr/local/bin/cccc".into()),
        ("CCCC_HOME".into(), "/tmp/cccc-home".into()),
        ("CCCC_GROUP_ID".into(), "g_test".into()),
        ("CCCC_ACTOR_ID".into(), "dev".into()),
    ]);
    crate::ops::usage_limits::claude_statusline::install(
        &mut settings,
        &env,
        temp.path(),
        temp.path(),
    );
    // Calling install twice must not duplicate our StopFailure hook.
    crate::ops::usage_limits::claude_statusline::install(
        &mut settings,
        &env,
        temp.path(),
        temp.path(),
    );
    let hooks = settings["hooks"]["StopFailure"]
        .as_array()
        .expect("StopFailure array");
    assert_eq!(hooks.len(), 2, "must preserve user hook and add ours once");
    assert_eq!(hooks[0]["matcher"], json!("server_error"));
    assert_eq!(hooks[1]["matcher"], json!("rate_limit|billing_error"));
    assert!(
        hooks[1]["hooks"][0]["command"]
            .as_str()
            .expect("cmd")
            .contains("claude-stop-failure")
    );
    assert!(settings["hooks"]["Stop"].is_array());
}
