use super::*;
use crate::{GroupStore, HomeLayout};
use chrono::{Duration, TimeZone, Utc};
use serde_json::json;

fn at(seconds: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(seconds, 0).single().expect("time")
}

fn group_home() -> (tempfile::TempDir, HomeLayout, String) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group = GroupStore::new(home.clone())
        .expect("store")
        .create("usage", "")
        .expect("group");
    (temp, home, group.group_id)
}

#[test]
fn claude_status_line_windows_are_normalized_shortest_first() {
    // Captured from Claude Code 2.1.331's status line input (`--bg` session).
    let payload = json!({
        "session_id": "s",
        "rate_limits": {
            "seven_day": {"used_percentage": 27, "resets_at": 1_796_565_600},
            "five_hour": {"used_percentage": 39, "resets_at": 1_796_055_000}
        }
    });
    let report = claude_statusline::parse(&payload).expect("report");
    assert_eq!(report.source, "claude_statusline");
    assert_eq!(report.plan, None);
    let ids = report
        .windows
        .iter()
        .map(|w| w.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["five_hour", "seven_day"]);
    assert_eq!(report.windows[0].window_minutes, Some(300));
    assert!((report.windows[0].used_percent - 39.0).abs() < f64::EPSILON);
    assert_eq!(
        report.windows[0].resets_at.as_deref(),
        Some("2026-11-30T16:10:00Z")
    );
    assert!(!report.windows[0].reached);
    assert_eq!(status_line(&report.windows), "5h 39% \u{b7} 7d 27%");
}

#[test]
fn claude_status_line_without_limits_or_with_partial_windows_never_guesses() {
    // Before the first model response Claude sends no `rate_limits` at all.
    assert_eq!(claude_statusline::parse(&json!({"session_id":"s"})), None);
    assert_eq!(claude_statusline::parse(&json!({"rate_limits":{}})), None);
    assert_eq!(
        claude_statusline::parse(&json!({"rate_limits":{"five_hour":{"resets_at":1}}})),
        None,
        "a window without a percentage is not reported"
    );
    let partial = claude_statusline::parse(&json!({"rate_limits":{
        "five_hour": {"used_percentage": 100},
        "seven_day": {"used_percentage": "high"},
        "../escape": {"used_percentage": 3}
    }}))
    .expect("one usable window");
    assert_eq!(partial.windows.len(), 1);
    assert_eq!(partial.windows[0].id, "five_hour");
    assert_eq!(partial.windows[0].resets_at, None);
    assert!(partial.windows[0].reached, "100% is the limit reached");
}

#[test]
fn codex_rate_limit_notification_is_normalized_and_merged() {
    // Shape returned by codex-cli 0.169.1 `account/rateLimits/read` and sent
    // as `account/rateLimits/updated`.
    let first = json!({
        "limitId": "codex",
        "primary": {"usedPercent": 62, "windowDurationMins": 10080, "resetsAt": 1_796_044_009},
        "secondary": null,
        "planType": "pro",
        "rateLimitReachedType": null
    });
    let report = codex_app_server::merge(None, &first).expect("report");
    assert_eq!(report.source, "codex_app_server");
    assert_eq!(report.plan.as_deref(), Some("pro"));
    assert_eq!(report.windows.len(), 1);
    assert_eq!(report.windows[0].id, "seven_day");
    assert_eq!(report.windows[0].label_key, "seven_day");

    let previous = UsageRecord {
        v: 1,
        group_id: "g_test".into(),
        actor_id: "peer".into(),
        scope_key: None,
        source: report.source.into(),
        windows: report.windows,
        plan: report.plan,
        updated_at: "2026-11-30T00:00:00Z".into(),
    };
    // A report that omits a window keeps it; one that names a new one adds it.
    let next = codex_app_server::merge(
        Some(&previous),
        &json!({"secondary": {"usedPercent": 12.5, "windowDurationMins": 300}}),
    )
    .expect("merged");
    let ids = next
        .windows
        .iter()
        .map(|w| w.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["five_hour", "seven_day"]);
    assert_eq!(next.plan.as_deref(), Some("pro"));
    // `null` removes a window the account no longer has.
    let removed =
        codex_app_server::merge(Some(&previous), &json!({"primary": null})).map(|r| r.windows);
    assert_eq!(removed, None);
}

#[test]
fn codex_model_buckets_are_ignored_and_reached_type_marks_the_fullest_window() {
    assert_eq!(
        codex_app_server::merge(
            None,
            &json!({"limitId":"gpt-5-codex-mini","primary":{"usedPercent":99}})
        ),
        None
    );
    let enforced = codex_app_server::merge(
        None,
        &json!({
            "primary": {"usedPercent": 97, "windowDurationMins": 300},
            "secondary": {"usedPercent": 40, "windowDurationMins": 10080},
            "rateLimitReachedType": "rate_limit_reached"
        }),
    )
    .expect("report");
    let reached = enforced
        .windows
        .iter()
        .map(|w| (w.id.as_str(), w.reached))
        .collect::<Vec<_>>();
    assert_eq!(reached, [("five_hour", true), ("seven_day", false)]);
}

#[test]
fn projection_marks_windows_whose_period_ended_as_stale_not_reached() {
    let record = UsageRecord {
        v: 1,
        group_id: "g_test".into(),
        actor_id: "peer".into(),
        scope_key: None,
        source: "claude_statusline".into(),
        windows: vec![
            UsageWindow {
                id: "five_hour".into(),
                label_key: "five_hour".into(),
                display_label: None,
                window_minutes: Some(300),
                used_percent: 100.0,
                resets_at: Some("2026-11-30T10:00:00Z".into()),
                reached: true,
                slot: None,
            },
            UsageWindow {
                id: "seven_day".into(),
                label_key: "seven_day".into(),
                display_label: None,
                window_minutes: Some(10_080),
                used_percent: 100.0,
                resets_at: Some("2026-12-03T10:00:00Z".into()),
                reached: true,
                slot: Some("secondary".into()),
            },
        ],
        plan: None,
        updated_at: "2026-11-30T09:00:00Z".into(),
    };
    let now = Utc
        .with_ymd_and_hms(2026, 11, 30, 11, 0, 0)
        .single()
        .expect("now");
    let value = projection(&record, now);
    assert_eq!(value["source"], "claude_statusline");
    assert_eq!(value["updated_at"], "2026-11-30T09:00:00Z");
    assert_eq!(value["windows"][0]["stale"], true);
    assert_eq!(value["windows"][0]["reached"], false);
    assert_eq!(value["windows"][1]["stale"], false);
    assert_eq!(value["windows"][1]["reached"], true);
    assert!(value["windows"][1].get("slot").is_none());
}

#[test]
fn records_are_throttled_per_actor_and_refused_for_unknown_groups() {
    let (_temp, home, group_id) = group_home();
    let report = || {
        claude_statusline::parse(&json!({"rate_limits":{"five_hour":{"used_percentage":5}}}))
            .expect("report")
    };
    let start = at(1_800_000_000);
    assert!(record(&home, &group_id, "peer", report(), start).expect("first"));
    assert!(
        !record(
            &home,
            &group_id,
            "peer",
            report(),
            start + Duration::seconds(10)
        )
        .expect("same report soon after")
    );
    let stored = read(&home, &group_id, "peer").expect("stored");
    assert_eq!(stored.updated_at, "2027-01-15T08:00:00Z");
    assert!(
        record(
            &home,
            &group_id,
            "peer",
            report(),
            start + Duration::seconds(REFRESH_INTERVAL_SECONDS)
        )
        .expect("refresh")
    );
    let changed =
        claude_statusline::parse(&json!({"rate_limits":{"five_hour":{"used_percentage":6}}}))
            .expect("changed");
    assert!(
        record(
            &home,
            &group_id,
            "peer",
            changed,
            start + Duration::seconds(61)
        )
        .expect("new")
    );
    assert_eq!(
        read(&home, &group_id, "other"),
        None,
        "records are per Actor"
    );

    assert!(record(&home, "g_missing", "peer", report(), start).is_err());
    assert!(!home.groups_dir().join("g_missing").exists());
    assert!(record(&home, "../g_x", "peer", report(), start).is_err());
}

#[test]
fn an_older_report_never_replaces_a_newer_window() {
    let (_temp, home, group_id) = group_home();
    let report = |percent: f64, resets_at: i64| {
        claude_statusline::parse(&json!({"rate_limits":{
            "five_hour":{"used_percentage":percent,"resets_at":resets_at},
            "seven_day":{"used_percentage":11,"resets_at":1_800_500_000}
        }}))
        .expect("report")
    };
    let five_hour = |home: &HomeLayout| {
        let stored = read(home, &group_id, "peer").expect("stored");
        let window = stored.windows.into_iter().next().expect("five hour");
        (window.used_percent, window.resets_at)
    };
    let start = at(1_800_000_000);
    let period = 1_800_010_000;
    record(&home, &group_id, "peer", report(40.0, period), start).expect("first");

    // Lower usage for the same period arrives late: the stored usage stays.
    record(&home, &group_id, "peer", report(30.0, period + 30), start).expect("late");
    assert_eq!(five_hour(&home).0, 40.0);

    // A report for an earlier period arrives late: it is ignored too.
    record(
        &home,
        &group_id,
        "peer",
        report(90.0, period - 18_000),
        start,
    )
    .expect("old");
    assert_eq!(five_hour(&home).0, 40.0);

    // Higher usage in the same period, and any usage in a later period, is newer.
    record(&home, &group_id, "peer", report(55.0, period), start).expect("higher");
    assert_eq!(five_hour(&home).0, 55.0);
    record(
        &home,
        &group_id,
        "peer",
        report(2.0, period + 18_000),
        start,
    )
    .expect("next");
    assert_eq!(five_hour(&home).0, 2.0);
}

#[test]
fn runtime_source_matching_rejects_mismatched_records_and_remove_clears_file() {
    let (_temp, home, group_id) = group_home();
    let start = at(1_800_000_000);
    let report = codex_app_server::merge(
        None,
        &json!({
            "limitId": "codex",
            "primary": {"usedPercent": 94, "windowDurationMins": 10080, "resetsAt": 1_800_500_000},
            "planType": "pro"
        }),
    )
    .expect("codex report");
    record(&home, &group_id, "testagy", report, start).expect("record");

    assert!(
        read_effective(
            &home,
            &group_id,
            "testagy",
            ActorRuntime::Codex,
            None,
            start
        )
        .is_some()
    );
    assert_eq!(
        read_effective(
            &home,
            &group_id,
            "testagy",
            ActorRuntime::Antigravity,
            None,
            start
        ),
        None,
        "切换到 Antigravity 后不得继续展示旧 Codex 额度"
    );
    assert_eq!(
        read_effective(
            &home,
            &group_id,
            "testagy",
            ActorRuntime::Claude,
            None,
            start
        ),
        None
    );

    remove(&home, &group_id, "testagy").expect("remove");
    assert_eq!(read(&home, &group_id, "testagy"), None);
    // 重复删除不存在的文件应幂等成功。
    remove(&home, &group_id, "testagy").expect("idempotent remove");
}

#[test]
fn shared_account_scope_syncs_across_actors_and_preserves_unexpired_windows() {
    let (_temp, home, group_id) = group_home();
    let other_group = GroupStore::new(home.clone())
        .expect("store")
        .create("other", "")
        .expect("other group");
    let scope = "claude:/fixture/account-a";
    let t0 = at(1_800_000_000);
    let full = claude_statusline::parse(&json!({"rate_limits":{
        "five_hour":{"used_percentage":10,"resets_at":1_800_010_000},
        "seven_day":{"used_percentage":48,"resets_at":1_800_500_000}
    }}))
    .expect("full");
    record_for_scope(&home, &group_id, "claude-1", Some(scope), full, t0).expect("write a");

    // 另一成员仅上报 seven_day，不应抹掉未过期的 five_hour。
    let partial = claude_statusline::parse(&json!({"rate_limits":{
        "seven_day":{"used_percentage":52,"resets_at":1_800_500_000}
    }}))
    .expect("partial");
    record_for_scope(
        &home,
        &other_group.group_id,
        "helpers",
        Some(scope),
        partial,
        t0 + Duration::seconds(30),
    )
    .expect("write b");

    let effective = read_effective(
        &home,
        &group_id,
        "claude-1",
        ActorRuntime::Claude,
        Some(scope),
        t0 + Duration::seconds(40),
    )
    .expect("effective");
    let windows = effective
        .windows
        .iter()
        .map(|w| (w.id.as_str(), w.used_percent))
        .collect::<Vec<_>>();
    assert_eq!(windows, [("five_hour", 10.0), ("seven_day", 52.0)]);

    // 超过 five_hour 重置时间后，再收到仅含 seven_day 的上报时，已过期的 five_hour 不再被保留。
    let after_expiry = at(1_800_020_000);
    let partial_later = claude_statusline::parse(&json!({"rate_limits":{
        "seven_day":{"used_percentage":55,"resets_at":1_800_500_000}
    }}))
    .expect("partial later");
    record_for_scope(
        &home,
        &other_group.group_id,
        "helpers",
        Some(scope),
        partial_later,
        after_expiry,
    )
    .expect("write c");
    let stored_account = read_account(&home, scope).expect("account");
    assert_eq!(stored_account.windows.len(), 1);
    assert_eq!(stored_account.windows[0].id, "seven_day");
    assert_eq!(stored_account.windows[0].used_percent, 55.0);
}

#[test]
fn account_scope_key_distinguishes_config_dir_and_base_url() {
    let temp = tempfile::tempdir().expect("tempdir");
    let dir_a = temp.path().join("claude-a");
    let dir_b = temp.path().join("claude-b");
    std::fs::create_dir_all(&dir_a).expect("dir a");
    std::fs::create_dir_all(&dir_b).expect("dir b");

    let env_a = BTreeMap::from([(
        "CLAUDE_CONFIG_DIR".to_owned(),
        dir_a.to_string_lossy().into_owned(),
    )]);
    let env_a_slash = BTreeMap::from([(
        "CLAUDE_CONFIG_DIR".to_owned(),
        format!("{}/", dir_a.to_string_lossy()),
    )]);
    let env_b = BTreeMap::from([(
        "CLAUDE_CONFIG_DIR".to_owned(),
        dir_b.to_string_lossy().into_owned(),
    )]);
    let env_a_proxy = BTreeMap::from([
        (
            "CLAUDE_CONFIG_DIR".to_owned(),
            dir_a.to_string_lossy().into_owned(),
        ),
        (
            "ANTHROPIC_BASE_URL".to_owned(),
            "https://proxy.example.com/".to_owned(),
        ),
    ]);

    let key_a = account_scope_key(ActorRuntime::Claude, &env_a).expect("key a");
    let key_a_slash = account_scope_key(ActorRuntime::Claude, &env_a_slash).expect("key a slash");
    let key_b = account_scope_key(ActorRuntime::Claude, &env_b).expect("key b");
    let key_a_proxy = account_scope_key(ActorRuntime::Claude, &env_a_proxy).expect("key a proxy");

    assert_eq!(key_a, key_a_slash);
    assert_ne!(key_a, key_b);
    assert_ne!(key_a, key_a_proxy);
    assert_eq!(account_scope_key(ActorRuntime::Cursor, &env_a), None);

    // Antigravity 走本机 OAuth 订阅账号，通用 GEMINI_API_KEY 不应阻断账号作用域。
    let agy_env = BTreeMap::from([
        (
            "ANTIGRAVITY_HOME".to_owned(),
            dir_a.to_string_lossy().into_owned(),
        ),
        ("GEMINI_API_KEY".to_owned(), "fixture".to_owned()),
    ]);
    assert!(account_scope_key(ActorRuntime::Antigravity, &agy_env).is_some());

    // A token in the environment is an account of its own in the same directory.
    let mut env_a_token = env_a;
    env_a_token.insert("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), "fixture".to_owned());
    assert_eq!(account_scope_key(ActorRuntime::Claude, &env_a_token), None);
}
