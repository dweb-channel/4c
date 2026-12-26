//! Subscription usage limits an Actor's runtime reported for its account.
//!
//! Each provider turns its own report into the same normalized windows, so a
//! reader never needs to know which runtime produced them. Records are kept
//! per Actor under `groups/<group_id>/state/usage_limits/`, written by
//! whichever process observed the report (the daemon, a session owner, or the
//! `cccc runtime usage-statusline` command Claude runs) and read by the daemon's
//! Actor projections. Nothing here is estimated: a runtime without a provider,
//! or one that has not reported yet, simply has no record.

pub mod antigravity_cli;
pub mod claude_statusline;
pub mod codex_app_server;
mod store;
#[cfg(test)]
mod tests;

use cccc_contracts::ActorRuntime;
use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub use store::{
    account_record_path, list_accounts, read, read_account, read_effective, record,
    record_account_now, record_for_scope, record_now, record_now_for_scope, record_path, remove,
};

/// A report must stay unchanged this long before an identical one is written
/// again only to refresh its observation time.
pub const REFRESH_INTERVAL_SECONDS: i64 = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageWindow {
    /// Stable identifier: `five_hour`, `seven_day`, `thirty_day`, or
    /// `window_<minutes>m` for another length.
    pub id: String,
    /// The label a client looks up; equal to `id` for the known windows.
    pub label_key: String,
    /// Optional provider-supplied human label (e.g. `Gemini · 5h` for multi-group quotas).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_minutes: Option<u64>,
    pub used_percent: f64,
    /// RFC 3339 UTC.
    #[serde(default)]
    pub resets_at: Option<String>,
    pub reached: bool,
    /// The provider's own position for this window, so a partial report can
    /// replace exactly the window it names. Not part of any projection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

/// One normalized report, before it is bound to an Actor.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageReport {
    pub source: &'static str,
    pub windows: Vec<UsageWindow>,
    pub plan: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub v: u32,
    pub group_id: String,
    pub actor_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_key: Option<String>,
    pub source: String,
    pub windows: Vec<UsageWindow>,
    #[serde(default)]
    pub plan: Option<String>,
    /// When the runtime last reported these values (RFC 3339 UTC).
    pub updated_at: String,
}

/// Whether a report came from this runtime. A member that switched keeps no
/// claim to the report of the runtime it left.
#[must_use]
pub fn source_matches_runtime(source: &str, runtime: ActorRuntime) -> bool {
    match source {
        claude_statusline::SOURCE => runtime == ActorRuntime::Claude,
        codex_app_server::SOURCE => runtime == ActorRuntime::Codex,
        antigravity_cli::SOURCE => runtime == ActorRuntime::Antigravity,
        _ => false,
    }
}

/// The local account behind a runtime and its launch environment. Credentials
/// given in the environment name an account the directory does not, so there
/// is no shared scope then.
#[must_use]
pub fn account_scope_key(
    runtime: ActorRuntime,
    environment: &BTreeMap<String, String>,
) -> Option<String> {
    let (dir_var, default_leaf, base_url_var, credentials): (_, _, _, &[&str]) = match runtime {
        ActorRuntime::Claude => (
            "CLAUDE_CONFIG_DIR",
            ".claude",
            "ANTHROPIC_BASE_URL",
            &[
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "CLAUDE_CODE_OAUTH_TOKEN",
            ],
        ),
        ActorRuntime::Codex => (
            "CODEX_HOME",
            ".codex",
            "OPENAI_BASE_URL",
            &["OPENAI_API_KEY", "CODEX_API_KEY"],
        ),
        ActorRuntime::Antigravity => (
            "ANTIGRAVITY_HOME",
            ".gemini/antigravity-cli",
            "ANTIGRAVITY_BASE_URL",
            // agy 订阅额度走本机 Google 账号 OAuth，不受通用 GEMINI_API_KEY 影响。
            &["ANTIGRAVITY_API_KEY"],
        ),
        _ => return None,
    };
    if credentials
        .iter()
        .any(|key| effective_env(environment, key).is_some())
    {
        return None;
    }
    let configured = effective_env(environment, dir_var).or_else(|| {
        effective_env(environment, "HOME")
            .or_else(|| effective_env(environment, "USERPROFILE"))
            .map(|home| {
                Path::new(&home)
                    .join(default_leaf)
                    .to_string_lossy()
                    .into_owned()
            })
    })?;
    let expanded = crate::path_input::expand_user_path(&configured).ok()?;
    let base_url = effective_env(environment, base_url_var);
    account_scope_key_from_dir(runtime, &expanded, base_url.as_deref())
}

/// The account scope of a resolved configuration directory.
#[must_use]
pub fn account_scope_key_from_dir(
    runtime: ActorRuntime,
    config_dir: &Path,
    base_url: Option<&str>,
) -> Option<String> {
    let prefix = match runtime {
        ActorRuntime::Claude => "claude",
        ActorRuntime::Codex => "codex",
        ActorRuntime::Antigravity => "antigravity",
        _ => return None,
    };
    if !config_dir.is_absolute() {
        return None;
    }
    let normalized = normalize_scope_path(config_dir);
    let mut key = format!("{prefix}:{normalized}");
    if let Some(url) = base_url.map(str::trim).filter(|url| !url.is_empty()) {
        key.push_str("|base:");
        key.push_str(url.trim_end_matches('/'));
    }
    Some(key)
}

fn effective_env(environment: &BTreeMap<String, String>, key: &str) -> Option<String> {
    environment
        .get(key)
        .cloned()
        .or_else(|| std::env::var_os(key).map(|value| value.to_string_lossy().into_owned()))
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn normalize_scope_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| lexical_normalize(path));
    let rendered = resolved.to_string_lossy();
    if cfg!(windows) {
        rendered.to_ascii_lowercase()
    } else {
        rendered.into_owned()
    }
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The window a known length belongs to.
#[must_use]
pub fn window_id(minutes: u64) -> String {
    match minutes {
        300 => "five_hour".into(),
        10_080 => "seven_day".into(),
        43_200 => "thirty_day".into(),
        other => format!("window_{other}m"),
    }
}

#[must_use]
pub fn window_minutes(id: &str) -> Option<u64> {
    match id {
        "five_hour" => Some(300),
        "seven_day" => Some(10_080),
        "thirty_day" => Some(43_200),
        _ => None,
    }
}

/// A finite percentage, never negative. Values above 100 are kept: a
/// provider can report usage past its limit.
pub(crate) fn percent(value: &Value) -> Option<f64> {
    let number = value.as_f64()?;
    number.is_finite().then(|| number.max(0.0))
}

/// Epoch seconds (or an RFC 3339 string) as RFC 3339 UTC.
pub(crate) fn reset_time(value: &Value) -> Option<String> {
    let at = if let Some(seconds) = value.as_i64() {
        Utc.timestamp_opt(seconds, 0).single()?
    } else if let Some(seconds) = value.as_f64().filter(|seconds| seconds.is_finite()) {
        // A reset time is whole seconds; the fraction is dropped.
        Utc.timestamp_opt(seconds.trunc() as i64, 0).single()?
    } else {
        DateTime::parse_from_rfc3339(value.as_str()?)
            .ok()?
            .with_timezone(&Utc)
    };
    (at.timestamp() > 0).then(|| at.to_rfc3339_opts(SecondsFormat::Secs, true))
}

fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

/// The record as clients read it. A window whose reset time has passed is
/// marked `stale`: the reported usage belonged to a period that has ended, so
/// it no longer counts as reached. The current usage is not guessed.
#[must_use]
pub fn projection(record: &UsageRecord, now: DateTime<Utc>) -> Value {
    let windows = record
        .windows
        .iter()
        .map(|window| {
            let stale = window
                .resets_at
                .as_deref()
                .and_then(parse_time)
                .is_some_and(|reset| reset <= now);
            let mut item = json!({
                "id": window.id,
                "label_key": window.label_key,
                "window_minutes": window.window_minutes,
                "used_percent": window.used_percent,
                "resets_at": window.resets_at,
                "reached": window.reached && !stale,
                "stale": stale,
            });
            if let Some(display_label) = window.display_label.as_deref() {
                item["display_label"] = json!(display_label);
            }
            item
        })
        .collect::<Vec<_>>();
    json!({
        "windows": windows,
        "plan": record.plan,
        "source": record.source,
        "updated_at": record.updated_at,
    })
}

/// A short line for a terminal status bar, such as `5h 39% · 7d 27%`.
#[must_use]
pub fn status_line(windows: &[UsageWindow]) -> String {
    windows
        .iter()
        .map(|window| {
            let label = match window.window_minutes {
                Some(minutes) if minutes % 1_440 == 0 => format!("{}d", minutes / 1_440),
                Some(minutes) if minutes % 60 == 0 => format!("{}h", minutes / 60),
                Some(minutes) => format!("{minutes}m"),
                None => window.id.clone(),
            };
            format!("{label} {:.0}%", window.used_percent)
        })
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}
