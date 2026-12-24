//! Automatic fallback switching state, passive failure signals, workspace trust
//! inspection, and pure exhaustion / recovery evaluation.
//!
//! Per-member auto-switch cycle state lives in `GroupDoc.extra.fallback_auto_states`
//! keyed by `actor_id` and `actor_generation`, keeping unparseable entries verbatim
//! on targeted writes. Transient passive signals (such as Claude Code `StopFailure`
//! hooks or managed session turn failures) live under
//! `groups/<group_id>/state/fallback_signals/<actor_id>.json`.
use cccc_contracts::{Actor, ActorRuntime};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::usage_limits::{UsageRecord, source_matches_runtime};
use crate::{GroupDoc, actors};

#[path = "fallback_auto_io.rs"]
mod io_store;

pub use self::io_store::{
    append_diagnostic, build_user_notice_event, diagnostics_path, read_signal, remove_signal,
    signal_path, write_signal,
};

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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WindowSnapshot {
    pub id: String,
    pub used_percent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
    #[serde(default)]
    pub reached: bool,
}

impl Eq for WindowSnapshot {}

fn is_zero_u8(value: &u8) -> bool {
    *value == 0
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
    /// Snapshot of primary usage windows at switch time to verify real recovery
    /// evidence when `resets_at` is unknown or before reset time elapses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub switched_windows: Vec<WindowSnapshot>,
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
    /// Cycle key where automatic switching exhausted retries (prevents retry loops).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_cycle_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_resets_at: Option<String>,
    /// Number of consecutive transient switch failures for the current attempt.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub failed_attempts: u8,
    /// Earliest timestamp allowed for retrying after a transient switch failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_retry_after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched_notified_cycle: Option<String>,
    /// True when an automatic switch committed but launching the fallback failed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub switched_start_failed: bool,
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
            switched_windows: Vec::new(),
            switched_at: None,
            restored_at: None,
            suppressed_cycle_key: None,
            suppressed_resets_at: None,
            suppressed_until_turn_after: None,
            failed_cycle_key: None,
            failed_resets_at: None,
            failed_attempts: 0,
            failed_retry_after: None,
            last_error: None,
            switched_notified_cycle: None,
            switched_start_failed: false,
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
            && self.failed_attempts == 0
            && self.failed_retry_after.is_none()
            && self.last_error.is_none()
            && !self.switched_start_failed
            && self.ambiguous_notified_at.is_none()
            && self.not_ready_notified_session.is_none()
    }

    #[must_use]
    pub fn is_retry_backoff_active(&self, now: DateTime<Utc>) -> bool {
        self.failed_retry_after
            .as_deref()
            .and_then(parse_time)
            .is_some_and(|until| now < until)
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
        "resets in ",
        "rate limit reached",
        "rate limit exceeded",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn text_indicates_quota_window_exhausted(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    // Require explicit subscription/quota window or billing wording. Broad phrases
    // such as "limit reached", "usage limit", or bare "resets " are excluded because
    // generic 429 / official StopFailure examples ("API Error: Rate limit reached")
    // must fall through to `RateLimitGeneric` (notify-only, never auto-switch).
    if [
        "5-hour",
        "5 hour",
        "five-hour",
        "five hour",
        "weekly limit",
        "session limit",
        "out of extra usage",
        "spend limit",
        "credit balance",
        "out of credits",
        "out of usage credits",
        "hit your usage limit",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return true;
    }
    lower.contains("hit your limit") && lower.contains("resets ")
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

/// Snapshot of usage windows matching `runtime`, stored at switch time so later
/// recovery checks can require concrete evidence of a reset.
#[must_use]
pub fn snapshot_windows(runtime: ActorRuntime, usage: Option<&UsageRecord>) -> Vec<WindowSnapshot> {
    let Some(record) = usage.filter(|rec| source_matches_runtime(&rec.source, runtime)) else {
        return Vec::new();
    };
    record
        .windows
        .iter()
        .map(|window| WindowSnapshot {
            id: window.id.clone(),
            used_percent: window.used_percent,
            resets_at: window.resets_at.clone(),
            reached: window.reached,
        })
        .collect()
}

/// Result when passive `usage_limits` reports at least one active reached window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReachedQuota {
    /// Latest known future `resets_at` among reached windows; `None` when reached
    /// windows omitted their reset timestamps.
    pub latest_resets_at: Option<String>,
}

/// Checks whether `usage` reports any active reached window for `runtime`.
///
/// A reached window that lacks `resets_at` still counts (when the record itself
/// is fresh) and never short-circuits other windows that do carry `resets_at`.
#[must_use]
pub fn find_reached_quota(
    runtime: ActorRuntime,
    usage: Option<&UsageRecord>,
    now: DateTime<Utc>,
) -> Option<ReachedQuota> {
    let record = usage.filter(|rec| source_matches_runtime(&rec.source, runtime))?;
    let record_is_fresh = parse_time(&record.updated_at)
        .is_some_and(|updated| now - updated <= Duration::minutes(SIGNAL_MAX_AGE_MINUTES));
    let mut any_reached = false;
    let mut latest: Option<(DateTime<Utc>, String)> = None;
    for window in &record.windows {
        if !window.reached {
            continue;
        }
        if let Some(resets_raw) = window.resets_at.as_deref()
            && let Some(resets_at) = parse_time(resets_raw)
        {
            if resets_at <= now {
                continue;
            }
            any_reached = true;
            if latest.as_ref().is_none_or(|(best, _)| resets_at > *best) {
                latest = Some((resets_at, resets_raw.to_owned()));
            }
        } else if record_is_fresh {
            any_reached = true;
        }
    }
    any_reached.then(|| ReachedQuota {
        latest_resets_at: latest.map(|(_, raw)| raw),
    })
}

/// True when `signal` belongs to `runtime` and arrived within the freshness window.
#[must_use]
pub fn is_signal_fresh(
    runtime: ActorRuntime,
    signal: Option<&FallbackSignal>,
    now: DateTime<Utc>,
) -> bool {
    signal.is_some_and(|sig| {
        sig.runtime == runtime
            && parse_time(&sig.recorded_at)
                .is_some_and(|recorded| now - recorded <= Duration::minutes(SIGNAL_MAX_AGE_MINUTES))
    })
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
    let fresh_signal = signal.filter(|sig| is_signal_fresh(runtime, Some(sig), now));
    let interrupted_event_id = fresh_signal.and_then(|sig| sig.interrupted_event_id.clone());

    // 1. Check active reached windows in `usage_limits` (strictly matching runtime).
    if let Some(reached) = find_reached_quota(runtime, usage, now) {
        let cycle_key = match reached.latest_resets_at.as_deref() {
            Some(at) => format!("{runtime_name}:reset:{at}"),
            None => format!("{runtime_name}:reached_unknown"),
        };
        return ExhaustionOutcome::Switch(ExhaustionDecision {
            cycle_key,
            resets_at: reached.latest_resets_at,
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
    find_reached_quota(runtime, usage, now).and_then(|reached| reached.latest_resets_at)
}

/// Determines whether the stashed primary's quota has recovered.
///
/// `BillingError` has no reset window and never emits a recovery reminder.
/// If a shared account usage report still shows any active reached window,
/// returns `false` even if an earlier window's reset time passed. When no
/// `resets_at` was known at switch time, requires concrete evidence of a reset
/// (a newer window `resets_at` or a substantial drop in `used_percent` from a
/// previously high/reached window) rather than treating any routine statusline
/// refresh from a sibling member as recovery.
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
        if find_reached_quota(primary_runtime, Some(record), now).is_some() {
            return false;
        }
        if let (Some(updated), Some(switched)) = (
            parse_time(&record.updated_at),
            state.switched_at.as_deref().and_then(parse_time),
        ) && updated > switched
            && has_recovery_evidence(&state.switched_windows, record)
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

fn has_recovery_evidence(switched: &[WindowSnapshot], current: &UsageRecord) -> bool {
    if switched.is_empty() {
        return false;
    }
    for before in switched {
        let Some(after) = current.windows.iter().find(|window| window.id == before.id) else {
            continue;
        };
        if after.reached {
            continue;
        }
        // Evidence 1: this window advanced to a new reset period (> tolerance later).
        if let (Some(prev_reset), Some(next_reset)) = (
            before.resets_at.as_deref().and_then(parse_time),
            after.resets_at.as_deref().and_then(parse_time),
        ) && (next_reset - prev_reset).num_seconds() > RESET_CYCLE_TOLERANCE_MINUTES * 60
        {
            return true;
        }
        // Evidence 2: a previously reached/high-usage window dropped substantially.
        if (before.reached || before.used_percent >= 80.0)
            && before.used_percent - after.used_percent >= 20.0
        {
            return true;
        }
    }
    false
}

/// Read-only inspection of Antigravity CLI's `trustedWorkspaces` configuration.
/// Never creates or mutates user settings files.
///
/// Only exact normalized path matches return `Trusted`. Because Antigravity's
/// subdirectory inheritance semantics for `trustedWorkspaces` are undocumented,
/// a parent-directory match conservatively returns `Unknown`.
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
    let mut parent_matched = false;
    for entry in trusted_list {
        let Some(path_str) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let trusted = normalize_path(Path::new(path_str));
        if target == trusted {
            return WorkspaceTrustStatus::Trusted;
        }
        if target.starts_with(&trusted) {
            parent_matched = true;
        }
    }
    if parent_matched {
        WorkspaceTrustStatus::Unknown
    } else {
        WorkspaceTrustStatus::Untrusted
    }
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

#[cfg(test)]
#[path = "fallback_auto_tests.rs"]
mod tests;
