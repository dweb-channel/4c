use super::*;
use crate::usage_limits::{UsageWindow, claude_statusline, codex_app_server};
use chrono::TimeZone;

fn utc(year: i32, month: u32, day: u32, hour: u32, min: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, day, hour, min, 0)
        .single()
        .expect("valid utc")
}

fn usage_record(source: &str, windows: Vec<UsageWindow>, updated_at: &str) -> UsageRecord {
    UsageRecord {
        v: 1,
        group_id: "g1".into(),
        actor_id: "dev".into(),
        scope_key: None,
        source: source.into(),
        windows,
        plan: None,
        updated_at: updated_at.into(),
    }
}

#[test]
fn picks_latest_resets_at_and_matches_cycles_within_drift_tolerance() {
    let now = utc(2026, 12, 24, 15, 0);
    let record = usage_record(
        claude_statusline::SOURCE,
        vec![
            UsageWindow {
                id: "five_hour".into(),
                label_key: "five_hour".into(),
                window_minutes: Some(300),
                used_percent: 100.0,
                resets_at: Some("2026-12-24T15:40:00Z".into()),
                reached: true,
                slot: None,
            },
            UsageWindow {
                id: "seven_day".into(),
                label_key: "seven_day".into(),
                window_minutes: Some(10_080),
                used_percent: 100.0,
                resets_at: Some("2026-12-27T01:00:00Z".into()),
                reached: true,
                slot: None,
            },
        ],
        "2026-12-24T15:00:00Z",
    );

    let decision = evaluate_exhaustion(ActorRuntime::Claude, Some(&record), None, now)
        .expect("exhaustion decision");
    assert_eq!(decision.resets_at.as_deref(), Some("2026-12-27T01:00:00Z"));
    assert_eq!(decision.reason, FallbackReason::UsageLimit);
    // 30-second drift in resets_at stays in the same cycle.
    assert!(is_same_cycle(
        "claude:reset:2026-12-27T01:00:00Z",
        Some("2026-12-27T01:00:00Z"),
        "claude:reset:2026-12-27T01:00:30Z",
        Some("2026-12-27T01:00:30Z"),
    ));
    // Next window hours later is a distinct cycle.
    assert!(!is_same_cycle(
        "claude:reset:2026-12-24T15:40:00Z",
        Some("2026-12-24T15:40:00Z"),
        "claude:reset:2026-12-24T20:40:00Z",
        Some("2026-12-24T20:40:00Z"),
    ));
}

#[test]
fn classifies_stop_failure_using_details_and_last_assistant_message() {
    assert_eq!(
        classify_claude_failure("authentication_failed", Some("Not logged in"), None),
        ClaudeFailureKind::Ignore
    );
    assert_eq!(
        classify_claude_failure("server_error", Some("529 Overloaded"), None),
        ClaudeFailureKind::Ignore
    );
    assert_eq!(
        classify_claude_failure(
            "rate_limit",
            Some("Rate limit exceeded: 100 requests per minute"),
            None
        ),
        ClaudeFailureKind::RateLimitGeneric
    );
    // `last_assistant_message` carries quota wording when `error_details` is brief.
    assert_eq!(
        classify_claude_failure(
            "rate_limit",
            Some("429"),
            Some("You've hit your 5-hour usage limit. Resets at 15:40.")
        ),
        ClaudeFailureKind::RateLimitQuotaHint
    );
    assert_eq!(
        classify_claude_failure("billing_error", Some("Credit balance too low"), None),
        ClaudeFailureKind::BillingExhausted
    );

    let now = utc(2026, 12, 24, 15, 5);
    let ambiguous_signal = FallbackSignal {
        v: 1,
        group_id: "g1".into(),
        actor_id: "dev".into(),
        actor_generation: String::new(),
        runtime: ActorRuntime::Claude,
        source: "claude_stop_failure".into(),
        error: "rate_limit".into(),
        error_details: Some("Rate limit exceeded: 100 requests per minute".into()),
        last_assistant_message: Some("API Error: 429".into()),
        interrupted_event_id: Some("ev-1".into()),
        recorded_at: "2026-12-24T15:04:00Z".into(),
    };
    assert!(matches!(
        evaluate_outcome(ActorRuntime::Claude, None, Some(&ambiguous_signal), now),
        ExhaustionOutcome::AmbiguousRateLimit { .. }
    ));
}

#[test]
fn billing_error_never_reports_recovered_and_recovery_waits_for_all_windows() {
    let mut actor = Actor::new("dev");
    actor.runtime = ActorRuntime::Claude;
    let mut billing_state = AutoSwitchState::for_new(&actor);
    billing_state.reason = Some(FallbackReason::BillingError);
    billing_state.switched_at = Some("2026-12-24T15:00:00Z".into());
    let ok_usage = usage_record(
        claude_statusline::SOURCE,
        vec![UsageWindow {
            id: "five_hour".into(),
            label_key: "five_hour".into(),
            window_minutes: Some(300),
            used_percent: 10.0,
            resets_at: Some("2026-12-24T20:00:00Z".into()),
            reached: false,
            slot: None,
        }],
        "2026-12-24T15:10:00Z",
    );
    assert!(!is_primary_recovered(
        ActorRuntime::Claude,
        &billing_state,
        Some(&ok_usage),
        utc(2026, 12, 24, 16, 0)
    ));

    let mut codex_state = AutoSwitchState::for_new(&actor);
    codex_state.reason = Some(FallbackReason::UsageLimit);
    codex_state.resets_at = Some("2026-12-24T15:40:00Z".into());
    codex_state.switched_at = Some("2026-12-24T15:00:00Z".into());
    let still_capped = usage_record(
        codex_app_server::SOURCE,
        vec![UsageWindow {
            id: "seven_day".into(),
            label_key: "seven_day".into(),
            window_minutes: Some(10_080),
            used_percent: 100.0,
            resets_at: Some("2026-12-27T01:00:00Z".into()),
            reached: true,
            slot: None,
        }],
        "2026-12-24T15:41:00Z",
    );
    assert!(!is_primary_recovered(
        ActorRuntime::Codex,
        &codex_state,
        Some(&still_capped),
        utc(2026, 12, 24, 15, 45)
    ));
}

#[test]
fn antigravity_workspace_trust_reads_trusted_workspaces_without_mutating() {
    let temp = tempfile::tempdir().expect("tempdir");
    let agy_home = temp.path().join("agy-home");
    let repo = temp.path().join("workspace/repo");
    let sub = repo.join("nested");
    let sibling = temp.path().join("workspace/repo-other");
    fs::create_dir_all(&sub).expect("sub");
    fs::create_dir_all(&sibling).expect("sibling");

    // Missing settings.json -> Untrusted (and does not create the file).
    assert_eq!(
        check_antigravity_workspace_trust(&agy_home, &repo),
        WorkspaceTrustStatus::Untrusted
    );
    let settings = agy_home.join(".gemini/antigravity-cli/settings.json");
    assert!(!settings.exists());

    fs::create_dir_all(settings.parent().expect("parent")).expect("dir");
    fs::write(
        &settings,
        json!({"trustedWorkspaces": [repo.display().to_string()]}).to_string(),
    )
    .expect("write settings");

    assert_eq!(
        check_antigravity_workspace_trust(&agy_home, &repo),
        WorkspaceTrustStatus::Trusted
    );
    assert_eq!(
        check_antigravity_workspace_trust(&agy_home, &sub),
        WorkspaceTrustStatus::Trusted
    );
    assert_eq!(
        check_antigravity_workspace_trust(&agy_home, &sibling),
        WorkspaceTrustStatus::Untrusted
    );

    fs::write(&settings, "{not valid json").expect("corrupt settings");
    assert_eq!(
        check_antigravity_workspace_trust(&agy_home, &repo),
        WorkspaceTrustStatus::Unknown
    );
}
