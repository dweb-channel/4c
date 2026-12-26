//! Antigravity CLI (`agy usage --json`) subscription quota parser and local probe.
//!
//! Each model group (e.g. Gemini Models, Claude and GPT models) exposes 5-hour
//! and weekly buckets as `remaining_fraction` in `[0.0, 1.0]`. We normalize each
//! bucket into a standard `UsageWindow` with `used_percent = (1 - remaining) * 100`
//! and a concise `display_label` so both the global status bar and per-actor cards
//! share one normalized representation.

use super::{
    UsageRecord, UsageReport, UsageWindow, account_scope_key, record_account_now, reset_time,
};
use cccc_contracts::ActorRuntime;
use cccc_runtime::{background_command, capture_command_blocking, resolve_executable_in_path};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const SOURCE: &str = "antigravity_cli";
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const RESPONSE_LIMIT_BYTES: usize = 256 * 1024;
const NORMAL_COOLDOWN: Duration = Duration::from_secs(120);
const FAILURE_BACKOFF_STEPS: [Duration; 3] = [
    Duration::from_secs(120),
    Duration::from_secs(300),
    Duration::from_secs(900),
];

/// Parse stdout JSON from `agy usage --json` into a normalized [`UsageReport`].
#[must_use]
pub fn parse(payload: &Value) -> Option<UsageReport> {
    let groups = payload.pointer("/command/data/groups")?.as_array()?;
    let mut windows = Vec::new();
    for group in groups {
        let group_name = group
            .get("name")
            .and_then(Value::as_str)
            .map(short_group_name)
            .unwrap_or_default();
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        let mut group_windows = Vec::new();
        for bucket in buckets {
            if let Some(win) = parse_bucket(&group_name, bucket) {
                group_windows.push(win);
            }
        }
        // 同模型组内保持短窗口在前（5h 在前，7d 在后）。
        group_windows.sort_by_key(|win| (win.window_minutes.unwrap_or(u64::MAX), win.id.clone()));
        windows.extend(group_windows);
    }
    if windows.is_empty() {
        return None;
    }
    Some(UsageReport {
        source: SOURCE,
        windows,
        plan: None,
    })
}

fn parse_bucket(group_name: &str, bucket: &Value) -> Option<UsageWindow> {
    let raw_id = bucket.get("id").and_then(Value::as_str)?.trim();
    let id = sanitize_id(raw_id)?;
    let remaining = bucket
        .get("remaining_fraction")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())?
        .clamp(0.0, 1.0);
    // 保留 0.1% 精度，避免 IEEE 754 尾数噪音导致频繁重写记录。
    let used_percent = (((1.0 - remaining) * 1000.0).round() / 10.0).clamp(0.0, 100.0);
    let raw_window = bucket
        .get("window")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let (window_minutes, window_short, label_key) = match raw_window {
        "5h" => (Some(300), "5h", "five_hour".to_owned()),
        "weekly" => (Some(10_080), "7d", "seven_day".to_owned()),
        "monthly" => (Some(43_200), "30d", "thirty_day".to_owned()),
        other if !other.is_empty() => (None, other, id.clone()),
        _ => (None, "", id.clone()),
    };
    let display_label = match (group_name.is_empty(), window_short.is_empty()) {
        (false, false) => Some(format!("{group_name} · {window_short}")),
        (false, true) => Some(group_name.to_owned()),
        _ => None,
    };
    let resets_at = bucket
        .get("reset_time")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(|value| reset_time(&Value::String(value.to_owned())));
    Some(UsageWindow {
        id,
        label_key,
        display_label,
        window_minutes,
        used_percent,
        resets_at,
        reached: remaining <= 0.0 || used_percent >= 100.0,
        slot: None,
    })
}

fn short_group_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("Gemini Models") {
        return "Gemini".into();
    }
    if trimmed.eq_ignore_ascii_case("Claude and GPT models") {
        return "Claude / GPT".into();
    }
    trimmed
        .strip_suffix(" Models")
        .or_else(|| trimmed.strip_suffix(" models"))
        .unwrap_or(trimmed)
        .trim()
        .to_owned()
}

fn sanitize_id(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push((byte as char).to_ascii_lowercase());
        } else if matches!(byte, b'-' | b'_' | b' ') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    (!trimmed.is_empty() && trimmed.len() <= 64).then_some(trimmed)
}

fn resolve_cli() -> Option<PathBuf> {
    resolve_executable_in_path("agy", None)
}

/// Quickly check whether `agy` is available on `PATH` without spawning a process.
#[must_use]
pub fn is_available() -> bool {
    resolve_cli().is_some()
}

/// Process-local single-flight, cooldown, and failure exponential backoff gate
/// shared by daemon turn-completion events and web fallback reads.
#[derive(Debug, Default)]
struct ProbeGate {
    running: bool,
    last_attempt: Option<Instant>,
    consecutive_failures: u32,
}

impl ProbeGate {
    fn try_begin(&mut self, now: Instant, urgent: bool) -> bool {
        if self.running {
            return false;
        }
        if !urgent
            && let Some(last) = self.last_attempt
            && now.saturating_duration_since(last) < self.current_cooldown()
        {
            return false;
        }
        self.running = true;
        self.last_attempt = Some(now);
        true
    }

    fn finish(&mut self, now: Instant, succeeded: bool) {
        self.running = false;
        self.last_attempt = Some(now);
        if succeeded {
            self.consecutive_failures = 0;
        } else {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        }
    }

    fn current_cooldown(&self) -> Duration {
        if self.consecutive_failures == 0 {
            return NORMAL_COOLDOWN;
        }
        let idx = (self.consecutive_failures.saturating_sub(1) as usize)
            .min(FAILURE_BACKOFF_STEPS.len() - 1);
        FAILURE_BACKOFF_STEPS[idx]
    }
}

fn global_probe_gate() -> &'static Mutex<ProbeGate> {
    static GATE: OnceLock<Mutex<ProbeGate>> = OnceLock::new();
    GATE.get_or_init(|| Mutex::new(ProbeGate::default()))
}

/// Returns `true` while a local `agy usage --json` probe is currently in flight.
#[must_use]
pub fn is_probe_running() -> bool {
    global_probe_gate()
        .lock()
        .map(|gate| gate.running)
        .unwrap_or(false)
}

/// Event-driven fallback check for read endpoints:
/// only probe when there is no cached record yet, or when a cached window's
/// `resets_at` has elapsed since the record was last updated (quota likely reset).
#[must_use]
pub fn needs_initial_or_reset_probe(record: Option<&UsageRecord>, now: DateTime<Utc>) -> bool {
    let Some(record) = record else {
        return true;
    };
    let Ok(updated) = DateTime::parse_from_rfc3339(&record.updated_at) else {
        return true;
    };
    let updated_utc = updated.with_timezone(&Utc);
    record.windows.iter().any(|window| {
        window
            .resets_at
            .as_deref()
            .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
            .map(|ts| ts.with_timezone(&Utc))
            .is_some_and(|reset| reset <= now && updated_utc < reset)
    })
}

/// Synchronously probes `agy usage --json` and records the normalized account
/// usage when permitted by the single-flight / cooldown / backoff gate.
pub fn probe_and_record(home: &crate::HomeLayout, urgent: bool) -> Result<bool, String> {
    let acquired = global_probe_gate()
        .lock()
        .map(|mut gate| gate.try_begin(Instant::now(), urgent))
        .unwrap_or(false);
    if !acquired {
        return Ok(false);
    }

    struct GateGuard {
        succeeded: bool,
    }
    impl Drop for GateGuard {
        fn drop(&mut self) {
            if let Ok(mut gate) = global_probe_gate().lock() {
                gate.finish(Instant::now(), self.succeeded);
            }
        }
    }
    let mut guard = GateGuard { succeeded: false };

    let Some(scope_key) = account_scope_key(ActorRuntime::Antigravity, &BTreeMap::new()) else {
        guard.succeeded = true;
        return Ok(false);
    };
    let report = probe_local(PROBE_TIMEOUT)?;
    if let Some(report) = report {
        record_account_now(home, &scope_key, report).map_err(|error| error.to_string())?;
        guard.succeeded = true;
        return Ok(true);
    }
    guard.succeeded = true;
    Ok(false)
}

/// Non-blocking background probe trigger for event hooks (turn completed,
/// quota error, or initial/reset fallback). Skips thread creation when `agy`
/// is absent or the cooldown/backoff gate declines the attempt.
/// Returns `true` when a probe is newly started or already running.
pub fn spawn_probe_if_due(home: crate::HomeLayout, urgent: bool) -> bool {
    if !is_available() {
        return false;
    }
    let (acquired, already_running) = global_probe_gate()
        .lock()
        .map(|mut gate| {
            if gate.running {
                (false, true)
            } else {
                (gate.try_begin(Instant::now(), urgent), false)
            }
        })
        .unwrap_or((false, false));
    if already_running {
        return true;
    }
    if !acquired {
        return false;
    }

    std::thread::spawn(move || {
        struct GateGuard {
            succeeded: bool,
        }
        impl Drop for GateGuard {
            fn drop(&mut self) {
                if let Ok(mut gate) = global_probe_gate().lock() {
                    gate.finish(Instant::now(), self.succeeded);
                }
            }
        }
        let mut guard = GateGuard { succeeded: false };
        let Some(scope_key) = account_scope_key(ActorRuntime::Antigravity, &BTreeMap::new()) else {
            guard.succeeded = true;
            return;
        };
        match probe_local(PROBE_TIMEOUT) {
            Ok(Some(report)) => {
                if let Err(error) = record_account_now(&home, &scope_key, report) {
                    tracing::debug!(%error, "failed to record background antigravity usage");
                } else {
                    guard.succeeded = true;
                }
            }
            Ok(None) => {
                guard.succeeded = true;
            }
            Err(error) => {
                tracing::debug!(%error, "background antigravity usage probe failed");
            }
        }
    });
    true
}

/// Run `agy usage --json` locally with a strict timeout.
/// Returns `Ok(None)` when `agy` is not installed on this host.
pub fn probe_local(timeout: Duration) -> Result<Option<UsageReport>, String> {
    let Some(program) = resolve_cli() else {
        return Ok(None);
    };
    let mut command = background_command(program);
    command.args(["usage", "--json"]);
    let response = capture_command_blocking(&mut command, None, timeout, RESPONSE_LIMIT_BYTES)
        .map_err(|error| format!("failed to run agy usage: {error}"))?;
    if !response.status.success() {
        return Err(format!("agy usage exited with status {}", response.status));
    }
    let text = String::from_utf8_lossy(&response.stdout);
    let parsed_json = parse_json_payload(text.trim())
        .ok_or_else(|| "agy usage returned invalid JSON".to_owned())?;
    parse(&parsed_json)
        .map(Some)
        .ok_or_else(|| "agy usage returned no quota buckets".to_owned())
}

fn parse_json_payload(raw: &str) -> Option<Value> {
    if raw.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<Value>(raw) {
        return Some(value);
    }
    raw.lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_agy_usage_groups_into_normalized_windows() {
        let payload = json!({
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {
                                    "id": "gemini-weekly",
                                    "window": "weekly",
                                    "remaining_fraction": 0.4441,
                                    "reset_time": "2027-01-01T03:28:36Z"
                                },
                                {
                                    "id": "gemini-5h",
                                    "window": "5h",
                                    "remaining_fraction": 0.7552,
                                    "reset_time": "2026-12-26T15:05:33Z"
                                }
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {
                                    "id": "3p-weekly",
                                    "window": "weekly",
                                    "remaining_fraction": 0.7015,
                                    "reset_time": "2026-12-31T11:24:50Z"
                                },
                                {
                                    "id": "3p-5h",
                                    "window": "5h",
                                    "remaining_fraction": 1.0
                                }
                            ]
                        }
                    ]
                }
            }
        });

        let report = parse(&payload).expect("parsed agy report");
        assert_eq!(report.source, SOURCE);
        assert_eq!(report.windows.len(), 4);

        assert_eq!(report.windows[0].id, "gemini_5h");
        assert_eq!(
            report.windows[0].display_label.as_deref(),
            Some("Gemini · 5h")
        );
        assert_eq!(report.windows[0].used_percent, 24.5);
        assert_eq!(report.windows[0].window_minutes, Some(300));
        assert!(!report.windows[0].reached);

        assert_eq!(report.windows[1].id, "gemini_weekly");
        assert_eq!(
            report.windows[1].display_label.as_deref(),
            Some("Gemini · 7d")
        );
        assert_eq!(report.windows[1].used_percent, 55.6);
        assert_eq!(report.windows[1].window_minutes, Some(10_080));

        assert_eq!(report.windows[2].id, "3p_5h");
        assert_eq!(
            report.windows[2].display_label.as_deref(),
            Some("Claude / GPT · 5h")
        );
        assert_eq!(report.windows[2].used_percent, 0.0);
        assert_eq!(report.windows[2].resets_at, None);

        assert_eq!(report.windows[3].id, "3p_weekly");
        assert_eq!(
            report.windows[3].display_label.as_deref(),
            Some("Claude / GPT · 7d")
        );
        assert_eq!(report.windows[3].used_percent, 29.9);
    }

    #[test]
    fn probe_gate_enforces_cooldown_exponential_backoff_and_urgent_override() {
        let mut gate = ProbeGate::default();
        let t0 = Instant::now();

        // First probe acquires; concurrent second probe is rejected (single-flight).
        assert!(gate.try_begin(t0, false));
        assert!(!gate.try_begin(t0 + Duration::from_secs(1), true));
        gate.finish(t0 + Duration::from_secs(5), true);

        // Normal cooldown blocks for 120s, urgent bypasses cooldown.
        assert!(!gate.try_begin(t0 + Duration::from_secs(60), false));
        assert!(gate.try_begin(t0 + Duration::from_secs(60), true));
        // Failure #1 -> 120s backoff
        gate.finish(t0 + Duration::from_secs(65), false);
        assert_eq!(gate.current_cooldown(), Duration::from_secs(120));
        assert!(!gate.try_begin(t0 + Duration::from_secs(180), false));
        assert!(gate.try_begin(t0 + Duration::from_secs(186), false));
        // Failure #2 -> 300s backoff
        gate.finish(t0 + Duration::from_secs(190), false);
        assert_eq!(gate.current_cooldown(), Duration::from_secs(300));
        assert!(!gate.try_begin(t0 + Duration::from_secs(400), false));
        assert!(gate.try_begin(t0 + Duration::from_secs(491), false));
        // Failure #3 -> 900s backoff; success resets backoff to normal 120s.
        gate.finish(t0 + Duration::from_secs(495), false);
        assert_eq!(gate.current_cooldown(), Duration::from_secs(900));
        assert!(gate.try_begin(t0 + Duration::from_secs(500), true));
        gate.finish(t0 + Duration::from_secs(505), true);
        assert_eq!(gate.current_cooldown(), NORMAL_COOLDOWN);
    }

    #[test]
    fn needs_initial_or_reset_probe_skips_active_windows_and_probes_on_reset() {
        let now = DateTime::parse_from_rfc3339("2026-12-26T16:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert!(needs_initial_or_reset_probe(None, now));

        let active = UsageRecord {
            v: 1,
            group_id: String::new(),
            actor_id: String::new(),
            scope_key: Some("antigravity:test".into()),
            source: SOURCE.into(),
            updated_at: "2026-12-26T15:00:00Z".into(),
            windows: vec![UsageWindow {
                id: "gemini_5h".into(),
                label_key: "five_hour".into(),
                display_label: Some("Gemini · 5h".into()),
                window_minutes: Some(300),
                used_percent: 40.0,
                resets_at: Some("2026-12-26T18:00:00Z".into()),
                reached: false,
                slot: None,
            }],
            plan: None,
        };
        // Window still active -> do not run periodic idle probes.
        assert!(!needs_initial_or_reset_probe(Some(&active), now));

        // Window reset time elapsed since updated_at -> probe once to catch fresh quota.
        let past_reset = UsageRecord {
            windows: vec![UsageWindow {
                resets_at: Some("2026-12-26T15:30:00Z".into()),
                ..active.windows[0].clone()
            }],
            ..active.clone()
        };
        assert!(needs_initial_or_reset_probe(Some(&past_reset), now));

        // Already refreshed after reset -> no repeat probe.
        let already_refreshed = UsageRecord {
            updated_at: "2026-12-26T15:35:00Z".into(),
            ..past_reset
        };
        assert!(!needs_initial_or_reset_probe(Some(&already_refreshed), now));
    }
}
