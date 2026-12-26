//! Antigravity CLI (`agy usage --json`) subscription quota parser and local probe.
//!
//! Each model group (e.g. Gemini Models, Claude and GPT models) exposes 5-hour
//! and weekly buckets as `remaining_fraction` in `[0.0, 1.0]`. We normalize each
//! bucket into a standard `UsageWindow` with `used_percent = (1 - remaining) * 100`
//! and a concise `display_label` so both the global status bar and per-actor cards
//! share one normalized representation.

use super::{UsageReport, UsageWindow, reset_time};
use cccc_runtime::{background_command, capture_command_blocking};
use serde_json::Value;
use std::time::Duration;

pub const SOURCE: &str = "antigravity_cli";
const RESPONSE_LIMIT_BYTES: usize = 256 * 1024;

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

/// Quickly check whether `agy` is available on `PATH` without spawning a process.
#[must_use]
pub fn is_available() -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    let name = if cfg!(windows) { "agy.exe" } else { "agy" };
    std::env::split_paths(&paths).any(|dir| dir.join(name).is_file())
}

/// Run `agy usage --json` locally with a strict timeout.
/// Returns `Ok(None)` when `agy` is not installed on this host.
pub fn probe_local(timeout: Duration) -> Result<Option<UsageReport>, String> {
    if !is_available() {
        return Ok(None);
    }
    let mut command = background_command("agy");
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
}
