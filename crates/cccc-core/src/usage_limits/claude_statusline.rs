//! Claude Code passes its subscription limits to a configured status line
//! command (Claude Code 2.1.80 and later), as
//! `rate_limits.<window>.{used_percentage, resets_at}` with `resets_at` in epoch
//! seconds. The object is absent until the session's first model response.

use super::{UsageRecord, UsageReport, UsageWindow, percent, reset_time, window_minutes};
use serde_json::{Value, json};

pub const SOURCE: &str = "claude_statusline";

/// The managed-session message that carries a stream-json session's
/// `rate_limit_info`. Such a session has no status line.
pub const STREAM_NOTIFICATION: &str = "cccc/claudeRateLimit";

/// The windows a `rate_limit_event` reports, with the others as last reported.
/// Claude Code 2.1.358 lists them in `unifiedWindows`; the event itself names
/// the one that decided its `status`. `None` when it says nothing about use.
#[must_use]
pub fn merge_rate_limit(previous: Option<&UsageRecord>, info: &Value) -> Option<UsageReport> {
    const WINDOWS: [&str; 2] = ["five_hour", "seven_day"];
    let deciding = info["rateLimitType"].as_str();
    let current = WINDOWS
        .into_iter()
        .filter_map(|id| {
            let listed = &info["unifiedWindows"][id];
            let own = if deciding == Some(id) {
                info
            } else {
                &Value::Null
            };
            let used = if listed["status"] == "rejected" || own["status"] == "rejected" {
                100.0
            } else {
                // A fraction, where the status line gives a percentage.
                let used = listed["utilization"]
                    .as_f64()
                    .or_else(|| own["utilization"].as_f64())?;
                used * 100.0
            };
            let resets_at = [&listed["resetsAt"], &own["resetsAt"]]
                .into_iter()
                .find(|value| !value.is_null());
            window(id, &json!({"used_percentage":used,"resets_at":resets_at}))
        })
        .collect::<Vec<_>>();
    if current.is_empty() {
        return None;
    }
    let mut windows = previous
        .into_iter()
        .flat_map(|record| record.windows.iter())
        .filter(|window| current.iter().all(|new| new.id != window.id))
        .cloned()
        .collect::<Vec<_>>();
    windows.extend(current);
    sort(&mut windows);
    Some(UsageReport {
        source: SOURCE,
        windows,
        plan: None,
    })
}

/// The status line input's limits, or `None` when it carries none. A window
/// without a usable percentage is left out rather than guessed.
#[must_use]
pub fn parse(payload: &Value) -> Option<UsageReport> {
    let limits = payload.get("rate_limits")?.as_object()?;
    let mut windows = limits
        .iter()
        .filter_map(|(id, value)| window(id, value))
        .collect::<Vec<_>>();
    if windows.is_empty() {
        return None;
    }
    sort(&mut windows);
    Some(UsageReport {
        source: SOURCE,
        windows,
        plan: None,
    })
}

/// Shortest window first, so the five-hour limit leads.
fn sort(windows: &mut [UsageWindow]) {
    windows.sort_by_key(|window| (window.window_minutes.unwrap_or(u64::MAX), window.id.clone()));
}

fn window(id: &str, value: &Value) -> Option<UsageWindow> {
    let valid_id = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    if !valid_id {
        return None;
    }
    let used_percent = percent(value.get("used_percentage")?)?;
    Some(UsageWindow {
        id: id.to_owned(),
        label_key: id.to_owned(),
        display_label: None,
        window_minutes: window_minutes(id),
        used_percent,
        resets_at: value.get("resets_at").and_then(reset_time),
        reached: used_percent >= 100.0,
        slot: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_event_updates_its_window_and_keeps_the_others() {
        let earlier = parse(&json!({"rate_limits":{
            "five_hour":{"used_percentage":10,"resets_at":1_900_000_000},
            "seven_day":{"used_percentage":40,"resets_at":1_900_400_000}}}))
        .expect("status line");
        let record = UsageRecord {
            v: 1,
            group_id: "g_demo".into(),
            actor_id: "member".into(),
            scope_key: None,
            source: SOURCE.into(),
            windows: earlier.windows,
            plan: None,
            updated_at: String::new(),
        };
        let used = |info: Value| {
            merge_rate_limit(Some(&record), &info).map(|report| {
                report
                    .windows
                    .iter()
                    .map(|window| (window.id.clone(), window.used_percent, window.reached))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            used(
                json!({"status":"allowed_warning","rateLimitType":"five_hour",
                "utilization":0.75,"resetsAt":1_900_000_000})
            ),
            Some(vec![
                ("five_hour".into(), 75.0, false),
                ("seven_day".into(), 40.0, false)
            ])
        );
        assert_eq!(
            used(json!({"status":"rejected","rateLimitType":"seven_day"})),
            Some(vec![
                ("five_hour".into(), 10.0, false),
                ("seven_day".into(), 100.0, true)
            ])
        );
        assert_eq!(
            used(
                json!({"status":"rejected","rateLimitType":"seven_day","unifiedWindows":{
                "five_hour":{"utilization":0.2,"status":"allowed"},
                "seven_day":{"utilization":0.99,"status":"rejected"}}})
            ),
            Some(vec![
                ("five_hour".into(), 20.0, false),
                ("seven_day".into(), 100.0, true)
            ])
        );
        assert_eq!(
            used(json!({"status":"allowed","rateLimitType":"five_hour"})),
            None
        );
        assert_eq!(
            used(json!({"status":"rejected","rateLimitType":"overage"})),
            None
        );
    }
}
