//! Automatic fallback switching state, passive failure signals, workspace trust
//! inspection, and pure exhaustion / recovery evaluation.
//!
//! Per-member auto-switch cycle state lives in `GroupDoc.extra.fallback_auto_states`
//! keyed by `actor_id` and `actor_generation`, keeping unparseable entries verbatim
//! on targeted writes. Transient passive signals (such as Claude Code `StopFailure`
//! hooks or managed session turn failures) live under
//! `groups/<group_id>/state/fallback_signals/<actor_id>.json`.
use cccc_contracts::{Actor, ActorRuntime, Event, utc_now};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use crate::fs::{read_json, write_json};
use crate::usage_limits::{UsageRecord, source_matches_runtime};
use crate::{GroupDoc, HomeLayout, actors};

pub const KEY: &str = "fallback_auto_states";
const SIGNAL_SCHEMA_VERSION: u32 = 1;
/// Passive hook / turn-failure signals older than this window no longer trigger
/// an automatic switch or ambiguous-rate-limit reminder on their own.
const SIGNAL_MAX_AGE_MINUTES: i64 = 15;
/// Two reset timestamps for the same runtime within this tolerance belong to the
/// same quota cycle so minor clock/rounding drift never causes re-switching.
const RESET_CYCLE_TOLERANCE_MINUTES: i64 = 15;
/// Cap diagnostics log size so passive telemetry cannot grow unbounded.
const DIAGNOSTICS_MAX_BYTES: u64 = 256 * 1024;
const DIAGNOSTIC_FIELD_MAX_CHARS: usize = 512;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FallbackTrigger {
    Manual,
    Auto,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FallbackReason {
    UsageLimit,
    BillingError,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceTrustStatus {
    Trusted,
    Untrusted,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutoSwitchState {
    pub actor_id: String,
    pub actor_generation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<FallbackTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<FallbackReason>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cycle_key: String,
    /// Latest reset timestamp among reached windows (RFC 3339 UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
    /// Primary account scope captured at switch time for recovery checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_account_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched_at: Option<String>,
    /// Timestamp when the member was restored to its primary runtime (used to
    /// scope post-restore waiting-confirmation reminders such as Claude `--resume`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_at: Option<String>,
    /// Cycle key suppressed because the user manually restored before reset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed_cycle_key: Option<String>,
    /// Reset timestamp paired with `suppressed_cycle_key` for drift-tolerant matching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed_resets_at: Option<String>,
    /// For reset-less cycles (`billing_error` / quota-hint without `resets_at`),
    /// manual restore suppresses automatic re-switching until the primary completes
    /// a turn after this timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed_until_turn_after: Option<String>,
    /// Cycle key where automatic switching already failed (prevents retry loops).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_cycle_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_resets_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched_notified_cycle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovered_notified_cycle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_notified_cycle: Option<String>,
    /// Cooldown timestamp for ambiguous `rate_limit` user reminders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambiguous_notified_at: Option<String>,
    /// Signal timestamp already covered by the last ambiguous reminder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambiguous_notified_signal_at: Option<String>,
    /// Process `started_at` generation for which a post-switch / post-restore
    /// "waiting for confirmation" reminder was already sent.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "not_ready_notified_cycle"
    )]
    pub not_ready_notified_session: Option<String>,
}

impl AutoSwitchState {
    #[must_use]
    pub fn for_new(actor: &Actor) -> Self {
        Self {
            actor_id: actor.id.clone(),
            actor_generation: actors::generation_identity(actor),
            trigger: None,
            reason: None,
            cycle_key: String::new(),
            resets_at: None,
            primary_account_scope: None,
            switched_at: None,
            restored_at: None,
            suppressed_cycle_key: None,
            suppressed_resets_at: None,
            suppressed_until_turn_after: None,
            failed_cycle_key: None,
            failed_resets_at: None,
            last_error: None,
            switched_notified_cycle: None,
            recovered_notified_cycle: None,
            failed_notified_cycle: None,
            ambiguous_notified_at: None,
            ambiguous_notified_signal_at: None,
            not_ready_notified_session: None,
        }
    }

    #[must_use]
    pub fn names(&self, actor: &Actor) -> bool {
        self.actor_id == actor.id && self.actor_generation == actors::generation_identity(actor)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.trigger.is_none()
            && self.reason.is_none()
            && self.cycle_key.is_empty()
            && self.resets_at.is_none()
            && self.restored_at.is_none()
            && self.suppressed_cycle_key.is_none()
            && self.suppressed_until_turn_after.is_none()
            && self.failed_cycle_key.is_none()
            && self.last_error.is_none()
            && self.ambiguous_notified_at.is_none()
            && self.not_ready_notified_session.is_none()
    }

    #[must_use]
    pub fn suppresses_decision(&self, decision: &ExhaustionDecision) -> bool {
        if let Some(suppressed) = self.suppressed_cycle_key.as_deref()
            && is_same_cycle(
                suppressed,
                self.suppressed_resets_at.as_deref(),
                &decision.cycle_key,
                decision.resets_at.as_deref(),
            )
        {
            return true;
        }
        decision.resets_at.is_none() && self.suppressed_until_turn_after.is_some()
    }

    #[must_use]
    pub fn failed_for_decision(&self, decision: &ExhaustionDecision) -> bool {
        self.failed_cycle_key.as_deref().is_some_and(|failed| {
            is_same_cycle(
                failed,
                self.failed_resets_at.as_deref(),
                &decision.cycle_key,
                decision.resets_at.as_deref(),
            )
        })
    }
}

/// Returns true when two cycle keys denote the same exhaustion cycle, tolerating
/// small `resets_at` rounding drift (<= 15 minutes) for reset-based cycles.
#[must_use]
pub fn is_same_cycle(
    a_key: &str,
    a_resets_at: Option<&str>,
    b_key: &str,
    b_resets_at: Option<&str>,
) -> bool {
    if a_key.is_empty() || b_key.is_empty() {
        return false;
    }
    if a_key == b_key {
        return true;
    }
    let Some((a_prefix, a_tail)) = a_key.split_once(":reset:") else {
        return false;
    };
    let Some((b_prefix, b_tail)) = b_key.split_once(":reset:") else {
        return false;
    };
    if a_prefix != b_prefix {
        return false;
    }
    let a_time = a_resets_at
        .and_then(parse_time)
        .or_else(|| parse_time(a_tail));
    let b_time = b_resets_at
        .and_then(parse_time)
        .or_else(|| parse_time(b_tail));
    match (a_time, b_time) {
        (Some(left), Some(right)) => {
            (left - right).num_seconds().abs() <= RESET_CYCLE_TOLERANCE_MINUTES * 60
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FallbackSignal {
    pub v: u32,
    pub group_id: String,
    pub actor_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub actor_generation: String,
    pub runtime: ActorRuntime,
    pub source: String,
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_details: Option<String>,
    /// Structured `last_assistant_message` reported by Claude Code's `StopFailure` hook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_assistant_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted_event_id: Option<String>,
    pub recorded_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaudeFailureKind {
    /// Billing or credit cap exhaustion (documented `StopFailure` `error: "billing_error"`).
    BillingExhausted,
    /// `rate_limit` whose structured `error_details` / `last_assistant_message`
    /// indicates subscription/quota window exhaustion rather than transient RPM/TPM throttling.
    RateLimitQuotaHint,
    /// Ambiguous `rate_limit` without clear quota exhaustion wording; requires
    /// `usage_limits.reached` to auto-switch, otherwise emits a one-time user notice.
    RateLimitGeneric,
    /// Auth, overload, server error, invalid request, etc. — never triggers fallback.
    Ignore,
}

impl ClaudeFailureKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BillingExhausted => "billing_exhausted",
            Self::RateLimitQuotaHint => "rate_limit_quota_hint",
            Self::RateLimitGeneric => "rate_limit_generic",
            Self::Ignore => "ignore",
        }
    }
}

/// Classifies Claude Code `StopFailure` hook payloads.
///
/// Field provenance: `error` (`billing_error`, `rate_limit`, etc.), `error_details`,
/// and `last_assistant_message` come from the official Claude Code hooks spec
/// (`code.claude.com/docs/en/hooks#stopfailure`). Because no live quota-exhausted
/// Claude sample exists locally yet, text phrase matching under `rate_limit` is
/// heuristic; unrecognized messages fall through to `RateLimitGeneric` so we
/// notify the user instead of silently guessing.
#[must_use]
pub fn classify_claude_failure(
    error: &str,
    details: Option<&str>,
    last_assistant_message: Option<&str>,
) -> ClaudeFailureKind {
    let normalized = error.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "billing_error" => ClaudeFailureKind::BillingExhausted,
        "rate_limit" => {
            let texts = [details, last_assistant_message]
                .into_iter()
                .flatten()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>();
            if texts.is_empty() {
                return ClaudeFailureKind::RateLimitGeneric;
            }
            // Any transient throttling indicator blocks heuristic auto-switch.
            if texts
                .iter()
                .any(|text| text_indicates_transient_throttle(text))
            {
                return ClaudeFailureKind::RateLimitGeneric;
            }
            if texts
                .iter()
                .any(|text| text_indicates_quota_window_exhausted(text))
            {
                ClaudeFailureKind::RateLimitQuotaHint
            } else {
                ClaudeFailureKind::RateLimitGeneric
            }
        }
        _ => ClaudeFailureKind::Ignore,
    }
}

fn text_indicates_transient_throttle(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "per minute",
        "per-minute",
        "per second",
        "per-second",
        "requests per",
        "tokens per",
        "rpm",
        "tpm",
        "overloaded",
        "try again in a few",
        "retry after",
        "concurrency limit",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn text_indicates_quota_window_exhausted(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    // Heuristic phrases from common Claude subscription/quota exhaustion messages
    // (not backed by a local real-world Claude exhaustion capture).
    [
        "usage limit",
        "limit reached",
        "hit your limit",
        "out of extra usage",
        "5-hour",
        "5 hour",
        "five hour",
        "weekly limit",
        "session limit",
        "spend limit",
        "credit balance",
        "out of credits",
        "resets ",
        "resets at",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExhaustionDecision {
    pub cycle_key: String,
    pub resets_at: Option<String>,
    pub reason: FallbackReason,
    pub interrupted_event_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExhaustionOutcome {
    None,
    Switch(ExhaustionDecision),
    AmbiguousRateLimit {
        signal_recorded_at: String,
        error_details: Option<String>,
        last_assistant_message: Option<String>,
    },
}

/// Evaluates passive usage limits and optional failure signals to decide whether
/// the member should automatically switch, emit an ambiguous-rate-limit notice,
/// or take no action.
///
/// When multiple windows are reached simultaneously, picks the *latest* `resets_at`
/// so recovery reminders never prompt switching back while another window is still capped.
#[must_use]
pub fn evaluate_outcome(
    runtime: ActorRuntime,
    usage: Option<&UsageRecord>,
    signal: Option<&FallbackSignal>,
    now: DateTime<Utc>,
) -> ExhaustionOutcome {
    let runtime_name = runtime.wire_name();
    let fresh_signal = signal.filter(|sig| {
        sig.runtime == runtime
            && parse_time(&sig.recorded_at)
                .is_some_and(|recorded| now - recorded <= Duration::minutes(SIGNAL_MAX_AGE_MINUTES))
    });
    let interrupted_event_id = fresh_signal.and_then(|sig| sig.interrupted_event_id.clone());

    // 1. Check active reached windows in `usage_limits` (strictly matching runtime).
    if let Some(resets_at) = latest_reached_resets_at(runtime, usage, now) {
        return ExhaustionOutcome::Switch(ExhaustionDecision {
            cycle_key: format!("{runtime_name}:reset:{resets_at}"),
            resets_at: Some(resets_at),
            reason: FallbackReason::UsageLimit,
            interrupted_event_id,
        });
    }

    // 2. Fallback to passive Claude failure signal when usage_limits had no reached window.
    if runtime == ActorRuntime::Claude
        && let Some(sig) = fresh_signal
    {
        match classify_claude_failure(
            &sig.error,
            sig.error_details.as_deref(),
            sig.last_assistant_message.as_deref(),
        ) {
            ClaudeFailureKind::BillingExhausted => {
                return ExhaustionOutcome::Switch(ExhaustionDecision {
                    cycle_key: format!("{runtime_name}:billing"),
                    resets_at: None,
                    reason: FallbackReason::BillingError,
                    interrupted_event_id: sig.interrupted_event_id.clone(),
                });
            }
            ClaudeFailureKind::RateLimitQuotaHint => {
                return ExhaustionOutcome::Switch(ExhaustionDecision {
                    cycle_key: format!("{runtime_name}:quota_error"),
                    resets_at: None,
                    reason: FallbackReason::UsageLimit,
                    interrupted_event_id: sig.interrupted_event_id.clone(),
                });
            }
            ClaudeFailureKind::RateLimitGeneric => {
                return ExhaustionOutcome::AmbiguousRateLimit {
                    signal_recorded_at: sig.recorded_at.clone(),
                    error_details: sig.error_details.clone(),
                    last_assistant_message: sig.last_assistant_message.clone(),
                };
            }
            ClaudeFailureKind::Ignore => {}
        }
    }

    ExhaustionOutcome::None
}

#[must_use]
pub fn evaluate_exhaustion(
    runtime: ActorRuntime,
    usage: Option<&UsageRecord>,
    signal: Option<&FallbackSignal>,
    now: DateTime<Utc>,
) -> Option<ExhaustionDecision> {
    match evaluate_outcome(runtime, usage, signal, now) {
        ExhaustionOutcome::Switch(decision) => Some(decision),
        ExhaustionOutcome::None | ExhaustionOutcome::AmbiguousRateLimit { .. } => None,
    }
}

/// Latest active `resets_at` among reached windows, if any (used to populate
/// `resets_at` on manual fallback switches too).
#[must_use]
pub fn latest_reached_resets_at(
    runtime: ActorRuntime,
    usage: Option<&UsageRecord>,
    now: DateTime<Utc>,
) -> Option<String> {
    let record = usage.filter(|rec| source_matches_runtime(&rec.source, runtime))?;
    let mut latest: Option<(DateTime<Utc>, String)> = None;
    for window in &record.windows {
        if !window.reached {
            continue;
        }
        let resets_raw = window.resets_at.as_deref()?;
        let resets_at = parse_time(resets_raw)?;
        if resets_at <= now {
            continue;
        }
        if latest.as_ref().is_none_or(|(best, _)| resets_at > *best) {
            latest = Some((resets_at, resets_raw.to_owned()));
        }
    }
    latest.map(|(_, raw)| raw)
}

/// Determines whether the stashed primary's quota has recovered.
///
/// `BillingError` has no reset window and never emits a recovery reminder.
/// If a shared account usage report is available and still shows any active
/// reached window, returns `false` even if an earlier window's reset time passed.
#[must_use]
pub fn is_primary_recovered(
    primary_runtime: ActorRuntime,
    state: &AutoSwitchState,
    primary_usage: Option<&UsageRecord>,
    now: DateTime<Utc>,
) -> bool {
    if state.reason == Some(FallbackReason::BillingError) {
        return false;
    }
    let valid_usage =
        primary_usage.filter(|rec| source_matches_runtime(&rec.source, primary_runtime));
    if let Some(record) = valid_usage {
        let still_capped = record.windows.iter().any(|window| {
            window.reached
                && window
                    .resets_at
                    .as_deref()
                    .and_then(parse_time)
                    .is_some_and(|at| at > now)
        });
        if still_capped {
            return false;
        }
        if let (Some(updated), Some(switched)) = (
            parse_time(&record.updated_at),
            state.switched_at.as_deref().and_then(parse_time),
        ) && updated > switched
        {
            return true;
        }
    }
    state
        .resets_at
        .as_deref()
        .and_then(parse_time)
        .is_some_and(|at| now >= at)
}

/// Read-only inspection of Antigravity CLI's `trustedWorkspaces` configuration.
/// Never creates or mutates user settings files.
#[must_use]
pub fn check_antigravity_workspace_trust(
    agy_home: &Path,
    workspace: &Path,
) -> WorkspaceTrustStatus {
    let settings_path = agy_home.join(".gemini/antigravity-cli/settings.json");
    let raw = match fs::read_to_string(&settings_path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return WorkspaceTrustStatus::Untrusted;
        }
        Err(_) => return WorkspaceTrustStatus::Unknown,
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        return WorkspaceTrustStatus::Unknown;
    };
    let Some(obj) = parsed.as_object() else {
        return WorkspaceTrustStatus::Unknown;
    };
    let Some(trusted_val) = obj.get("trustedWorkspaces") else {
        return WorkspaceTrustStatus::Untrusted;
    };
    let Some(trusted_list) = trusted_val.as_array() else {
        return WorkspaceTrustStatus::Unknown;
    };
    let target = normalize_path(workspace);
    for entry in trusted_list {
        let Some(path_str) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let trusted = normalize_path(Path::new(path_str));
        if target == trusted || target.starts_with(&trusted) {
            return WorkspaceTrustStatus::Trusted;
        }
    }
    WorkspaceTrustStatus::Untrusted
}

fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

#[must_use]
pub fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

fn raw_entries(group: &GroupDoc) -> Vec<Value> {
    group
        .extra
        .get(KEY)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn set_raw_entries(group: &mut GroupDoc, entries: Vec<Value>) {
    if entries.is_empty() {
        group.extra.remove(KEY);
    } else {
        group.extra.insert(KEY.into(), Value::Array(entries));
    }
}

#[must_use]
pub fn records(group: &GroupDoc) -> Vec<AutoSwitchState> {
    raw_entries(group)
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect()
}

#[must_use]
pub fn for_actor(group: &GroupDoc, actor: &Actor) -> Option<AutoSwitchState> {
    records(group)
        .into_iter()
        .find(|record| record.names(actor))
}

/// Replaces any parseable entry for `state.actor_id` while keeping unparseable entries verbatim.
pub fn upsert(group: &mut GroupDoc, state: AutoSwitchState) {
    let mut entries = raw_entries(group)
        .into_iter()
        .filter(
            |value| match serde_json::from_value::<AutoSwitchState>(value.clone()) {
                Ok(existing) => existing.actor_id != state.actor_id,
                Err(_) => true,
            },
        )
        .collect::<Vec<_>>();
    if !state.is_empty()
        && let Ok(encoded) = serde_json::to_value(state)
    {
        entries.push(encoded);
    }
    set_raw_entries(group, entries);
}

pub fn remove(group: &mut GroupDoc, actor_id: &str) -> Option<AutoSwitchState> {
    let mut removed = None;
    let mut kept = Vec::new();
    for value in raw_entries(group) {
        match serde_json::from_value::<AutoSwitchState>(value.clone()) {
            Ok(existing) if existing.actor_id == actor_id && removed.is_none() => {
                removed = Some(existing);
            }
            Ok(existing) if existing.actor_id == actor_id => {}
            _ => kept.push(value),
        }
    }
    if removed.is_some() {
        set_raw_entries(group, kept);
    }
    removed
}

pub fn prune(group: &mut GroupDoc) {
    let entries = raw_entries(group);
    if entries.is_empty() {
        return;
    }
    let kept = entries
        .into_iter()
        .filter(
            |value| match serde_json::from_value::<AutoSwitchState>(value.clone()) {
                Ok(record) => {
                    actors::find(group, &record.actor_id).is_some_and(|actor| record.names(actor))
                }
                Err(_) => true,
            },
        )
        .collect::<Vec<_>>();
    set_raw_entries(group, kept);
}

#[must_use]
pub fn for_reset(group: &GroupDoc) -> Vec<AutoSwitchState> {
    records(group)
        .into_iter()
        .filter(|record| {
            actors::find(group, &record.actor_id).is_some_and(|actor| record.names(actor))
        })
        .collect()
}

pub fn set_records(group: &mut GroupDoc, records: &[AutoSwitchState]) {
    if records.is_empty() {
        group.extra.remove(KEY);
    } else {
        group.extra.insert(
            KEY.into(),
            serde_json::to_value(records).unwrap_or(Value::Array(Vec::new())),
        );
    }
}

fn single_component(value: &str) -> bool {
    let mut parts = Path::new(value).components();
    matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    )
}

#[must_use]
pub fn signal_path(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<PathBuf> {
    if !single_component(group_id) || !single_component(actor_id) {
        return None;
    }
    Some(
        home.groups_dir()
            .join(group_id)
            .join("state")
            .join("fallback_signals")
            .join(format!("{actor_id}.json")),
    )
}

#[must_use]
pub fn diagnostics_path(home: &HomeLayout, group_id: &str) -> Option<PathBuf> {
    if !single_component(group_id) {
        return None;
    }
    Some(
        home.groups_dir()
            .join(group_id)
            .join("state")
            .join("fallback_signals")
            .join("diagnostics.jsonl"),
    )
}

/// Appends one local diagnostic record capturing raw failure fields and the
/// resulting classification/decision so first live quota events can be audited.
#[allow(clippy::too_many_arguments)]
pub fn append_diagnostic(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    source: &str,
    error: &str,
    error_details: Option<&str>,
    last_assistant_message: Option<&str>,
    decision: &str,
) {
    let Some(path) = diagnostics_path(home, group_id) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::metadata(&path).is_ok_and(|meta| meta.len() >= DIAGNOSTICS_MAX_BYTES) {
        let backup = path.with_extension("jsonl.prev");
        let _ = fs::rename(&path, backup);
    }
    let truncate = |opt: Option<&str>| {
        opt.map(str::trim).filter(|s| !s.is_empty()).map(|s| {
            s.chars()
                .take(DIAGNOSTIC_FIELD_MAX_CHARS)
                .collect::<String>()
        })
    };
    let entry = json!({
        "at": utc_now(),
        "actor_id": actor_id,
        "source": source,
        "error": error,
        "error_details": truncate(error_details),
        "last_assistant_message": truncate(last_assistant_message),
        "decision": decision,
    });
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{entry}");
    }
}

#[allow(clippy::too_many_arguments)]
pub fn write_signal(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    actor_generation: &str,
    runtime: ActorRuntime,
    source: &str,
    error: &str,
    error_details: Option<String>,
    last_assistant_message: Option<String>,
    interrupted_event_id: Option<String>,
) -> io::Result<()> {
    let path = signal_path(home, group_id, actor_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid signal owner"))?;
    let signal = FallbackSignal {
        v: SIGNAL_SCHEMA_VERSION,
        group_id: group_id.to_owned(),
        actor_id: actor_id.to_owned(),
        actor_generation: actor_generation.to_owned(),
        runtime,
        source: source.to_owned(),
        error: error.to_owned(),
        error_details,
        last_assistant_message,
        interrupted_event_id,
        recorded_at: utc_now(),
    };
    write_json(&path, &signal)
}

#[must_use]
pub fn read_signal(home: &HomeLayout, group_id: &str, actor: &Actor) -> Option<FallbackSignal> {
    let path = signal_path(home, group_id, &actor.id)?;
    let signal = read_json::<FallbackSignal>(&path).ok()?;
    let gen_matches = signal.actor_generation.is_empty()
        || signal.actor_generation == actors::generation_identity(actor);
    (signal.v == SIGNAL_SCHEMA_VERSION
        && signal.group_id == group_id
        && signal.actor_id == actor.id
        && gen_matches)
        .then_some(signal)
}

pub fn remove_signal(home: &HomeLayout, group_id: &str, actor_id: &str) -> io::Result<()> {
    let Some(path) = signal_path(home, group_id, actor_id) else {
        return Ok(());
    };
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Builds the user-facing `chat.message` event for automatic fallback notices.
/// Sets `sender_title: "CCCC"` so IM bridges (including DingTalk) display CCCC
/// rather than `system`, and keeps `to: ["user"]` so all IM relay modes forward it.
#[must_use]
pub fn build_user_notice_event(group_id: &str, event_id: String, text: &str, meta: Value) -> Event {
    let mut event = Event::new("chat.message", group_id);
    event.id = event_id;
    event.by = "system".into();
    let mut data = json!({
        "text": text,
        "to": ["user"],
        "sender_title": "CCCC",
        "message_mode": "send",
        "format": "plain",
    })
    .as_object()
    .cloned()
    .unwrap_or_default();
    data.insert("fallback_notice".into(), meta);
    event.data = data;
    event
}

#[cfg(test)]
#[path = "fallback_auto_tests.rs"]
mod tests;
