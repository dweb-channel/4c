use super::*;
use crate::usage_limits::{UsageWindow, claude_statusline, codex_app_server};
use chrono::TimeZone;
use serde_json::json;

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
fn picks_latest_resets_at_and_handles_missing_resets_at_without_short_circuiting() {
    let now = utc(2026, 12, 24, 15, 0);
    // Window 1 is reached without `resets_at`, window 2 has a future `resets_at`:
    // missing `resets_at` on window 1 must not hide exhaustion or window 2's reset.
    let mixed = usage_record(
        claude_statusline::SOURCE,
        vec![
            UsageWindow {
                id: "five_hour".into(),
                label_key: "five_hour".into(),
                display_label: None,
                window_minutes: Some(300),
                used_percent: 100.0,
                resets_at: None,
                reached: true,
                slot: None,
            },
            UsageWindow {
                id: "seven_day".into(),
                label_key: "seven_day".into(),
                display_label: None,
                window_minutes: Some(10_080),
                used_percent: 100.0,
                resets_at: Some("2026-12-27T01:00:00Z".into()),
                reached: true,
                slot: None,
            },
        ],
        "2026-12-24T15:00:00Z",
    );
    let decision = evaluate_exhaustion(ActorRuntime::Claude, Some(&mixed), None, now)
        .expect("exhaustion decision");
    assert_eq!(decision.resets_at.as_deref(), Some("2026-12-27T01:00:00Z"));
    assert_eq!(decision.reason, FallbackReason::UsageLimit);

    // A reached window with no `resets_at` at all still triggers a switch (with unknown reset time).
    let no_reset = usage_record(
        codex_app_server::SOURCE,
        vec![UsageWindow {
            id: "five_hour".into(),
            label_key: "five_hour".into(),
            display_label: None,
            window_minutes: Some(300),
            used_percent: 100.0,
            resets_at: None,
            reached: true,
            slot: None,
        }],
        "2026-12-24T15:00:00Z",
    );
    let unknown_reset = evaluate_exhaustion(ActorRuntime::Codex, Some(&no_reset), None, now)
        .expect("must still switch when reached window omits resets_at");
    assert_eq!(unknown_reset.resets_at, None);
    assert_eq!(unknown_reset.cycle_key, "codex:reached_unknown");

    // 30-second drift in resets_at stays in the same cycle; next window is distinct.
    assert!(is_same_cycle(
        "claude:reset:2026-12-27T01:00:00Z",
        Some("2026-12-27T01:00:00Z"),
        "claude:reset:2026-12-27T01:00:30Z",
        Some("2026-12-27T01:00:30Z"),
    ));
    assert!(!is_same_cycle(
        "claude:reset:2026-12-24T15:40:00Z",
        Some("2026-12-24T15:40:00Z"),
        "claude:reset:2026-12-24T20:40:00Z",
        Some("2026-12-24T20:40:00Z"),
    ));
}

#[test]
fn official_stop_failure_example_and_broad_phrases_do_not_misclassify_as_quota_exhaustion() {
    // Official Claude Code StopFailure documentation sample must be treated as
    // ambiguous (notify-only), NEVER auto-switched.
    let official_doc_sample: Value = serde_json::from_str(
        r#"{
            "session_id": "abc123",
            "transcript_path": "/path/to/transcript.jsonl",
            "cwd": "/workspace",
            "permission_mode": "default",
            "hook_event_name": "StopFailure",
            "error": "rate_limit",
            "error_details": "429 Too Many Requests",
            "last_assistant_message": "API Error: Rate limit reached"
        }"#,
    )
    .expect("official sample json");
    assert_eq!(
        classify_claude_failure(
            official_doc_sample["error"].as_str().expect("error"),
            official_doc_sample["error_details"].as_str(),
            official_doc_sample["last_assistant_message"].as_str(),
        ),
        ClaudeFailureKind::RateLimitGeneric
    );

    // Broad phrases like bare "usage limit", "limit reached", or "resets in 60s"
    // must also stay ambiguous rather than risking false auto-switches.
    for (details, msg) in [
        (
            Some("429 Too Many Requests"),
            Some("API usage limit exceeded"),
        ),
        (Some("Rate limit resets in 30 seconds"), None),
        (Some("Rate limit exceeded: 100 requests per minute"), None),
        (Some("429"), Some("Limit reached, please retry")),
    ] {
        assert_eq!(
            classify_claude_failure("rate_limit", details, msg),
            ClaudeFailureKind::RateLimitGeneric,
            "details={details:?} msg={msg:?} must not auto-switch"
        );
    }

    assert_eq!(
        classify_claude_failure("authentication_failed", Some("Not logged in"), None),
        ClaudeFailureKind::Ignore
    );
    assert_eq!(
        classify_claude_failure("server_error", Some("529 Overloaded"), None),
        ClaudeFailureKind::Ignore
    );

    // Explicit subscription window / billing wording qualifies.
    assert_eq!(
        classify_claude_failure(
            "rate_limit",
            Some("429"),
            Some("You've reached your 5-hour limit. Resets at 15:40.")
        ),
        ClaudeFailureKind::RateLimitQuotaHint
    );
    assert_eq!(
        classify_claude_failure(
            "rate_limit",
            None,
            Some("You've hit your limit · resets 3pm (UTC)")
        ),
        ClaudeFailureKind::RateLimitQuotaHint
    );
    assert_eq!(
        classify_claude_failure("billing_error", Some("Credit balance too low"), None),
        ClaudeFailureKind::BillingExhausted
    );

    let now = utc(2026, 12, 24, 15, 5);
    let official_signal = FallbackSignal {
        v: 1,
        group_id: "g1".into(),
        actor_id: "dev".into(),
        actor_generation: String::new(),
        runtime: ActorRuntime::Claude,
        source: "claude_stop_failure".into(),
        error: official_doc_sample["error"].as_str().unwrap().into(),
        error_details: official_doc_sample["error_details"]
            .as_str()
            .map(str::to_owned),
        last_assistant_message: official_doc_sample["last_assistant_message"]
            .as_str()
            .map(str::to_owned),
        interrupted_event_id: None,
        recorded_at: "2026-12-24T15:04:00Z".into(),
    };
    assert!(matches!(
        evaluate_outcome(ActorRuntime::Claude, None, Some(&official_signal), now),
        ExhaustionOutcome::AmbiguousRateLimit { .. }
    ));
}

#[test]
fn recovery_requires_real_evidence_when_resets_at_is_missing_and_blocks_billing_error() {
    let mut actor = Actor::new("dev");
    actor.runtime = ActorRuntime::Claude;

    // 1. Billing error never reports recovered.
    let mut billing_state = AutoSwitchState::for_new(&actor);
    billing_state.reason = Some(FallbackReason::BillingError);
    billing_state.switched_at = Some("2026-12-24T15:00:00Z".into());
    let low_usage = usage_record(
        claude_statusline::SOURCE,
        vec![UsageWindow {
            id: "five_hour".into(),
            label_key: "five_hour".into(),
            display_label: None,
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
        Some(&low_usage),
        utc(2026, 12, 24, 16, 0)
    ));

    // 2. Reset-less `quota_error` without switch-time window snapshot must NOT falsely
    // report recovered just because a sibling member refreshed its statusline.
    let mut quota_no_reset = AutoSwitchState::for_new(&actor);
    quota_no_reset.reason = Some(FallbackReason::UsageLimit);
    quota_no_reset.cycle_key = "claude:quota_error".into();
    quota_no_reset.switched_at = Some("2026-12-24T15:00:00Z".into());
    assert!(
        !is_primary_recovered(
            ActorRuntime::Claude,
            &quota_no_reset,
            Some(&low_usage),
            utc(2026, 12, 24, 15, 11)
        ),
        "routine sibling statusline refresh without prior snapshot is not recovery evidence"
    );

    // 3. When switch-time snapshot recorded 100% reached and a newer report drops to 10%
    // (or advances to a later reset window), that IS concrete recovery evidence.
    quota_no_reset.switched_windows = vec![WindowSnapshot {
        id: "five_hour".into(),
        used_percent: 100.0,
        resets_at: Some("2026-12-24T15:40:00Z".into()),
        reached: true,
    }];
    // Still at 95% in the same period -> not recovered.
    let still_high = usage_record(
        claude_statusline::SOURCE,
        vec![UsageWindow {
            id: "five_hour".into(),
            label_key: "five_hour".into(),
            display_label: None,
            window_minutes: Some(300),
            used_percent: 95.0,
            resets_at: Some("2026-12-24T15:40:00Z".into()),
            reached: false,
            slot: None,
        }],
        "2026-12-24T15:10:00Z",
    );
    assert!(!is_primary_recovered(
        ActorRuntime::Claude,
        &quota_no_reset,
        Some(&still_high),
        utc(2026, 12, 24, 15, 11)
    ));
    // Dropped to 10% and advanced to 20:00 window -> recovered.
    assert!(is_primary_recovered(
        ActorRuntime::Claude,
        &quota_no_reset,
        Some(&low_usage),
        utc(2026, 12, 24, 15, 11)
    ));

    // 4. Multi-window cap still blocks recovery even after an earlier window passed.
    let mut codex_state = AutoSwitchState::for_new(&actor);
    codex_state.reason = Some(FallbackReason::UsageLimit);
    codex_state.resets_at = Some("2026-12-24T15:40:00Z".into());
    codex_state.switched_at = Some("2026-12-24T15:00:00Z".into());
    let still_capped = usage_record(
        codex_app_server::SOURCE,
        vec![UsageWindow {
            id: "seven_day".into(),
            label_key: "seven_day".into(),
            display_label: None,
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
fn antigravity_workspace_trust_matches_exact_and_returns_unknown_for_subdirectories() {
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
        WorkspaceTrustStatus::Unknown,
        "subdirectory inheritance is undocumented and must return Unknown"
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

#[test]
fn claude_limit_messages_count_as_quota_exhaustion_but_fast_mode_does_not() {
    // Wording taken from the text shipped in Claude Code 2.1.358.
    for text in [
        "You've hit your session limit",
        "You've hit your usage limit",
        "You've hit your monthly spend limit",
        "You're out of extra usage",
        "You're out of usage credits. Run /usage-credits to keep using Claude Code",
    ] {
        assert_eq!(
            classify_claude_failure("rate_limit", None, Some(text)),
            ClaudeFailureKind::RateLimitQuotaHint,
            "{text}"
        );
    }
    assert_eq!(
        classify_claude_failure("rate_limit", None, Some("You've hit your fast limit")),
        ClaudeFailureKind::RateLimitGeneric
    );
}
