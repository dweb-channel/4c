//! Automatic fallback switching coordinator, workspace trust inspection,
//! and deduplicated user notifications.
//!
//! Runs passively from the daemon's 5-second maintenance interval without
//! blocking the scheduler loop: scanning is read-only, while each actual switch
//! executes in its own task under `GlobalWrite` and deduplicated by `in_flight`.
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, GroupState};
use cccc_core::fallback_auto::{
    self, AutoSwitchState, ExhaustionDecision, ExhaustionOutcome, FallbackReason, FallbackTrigger,
    WindowSnapshot, WorkspaceTrustStatus,
};
use cccc_core::fallback_primaries::{self, StashedPrimary};
use cccc_core::usage_limits::{self, UsageRecord};
use cccc_core::{GroupDoc, GroupStore, HomeLayout, actors, group_scope, ledger};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[path = "fallback_auto_notices.rs"]
mod notices;

pub(crate) use self::notices::execute_notice;
#[cfg(test)]
pub(crate) use self::notices::execute_notify_recovered;
use self::notices::{
    WaitDirection, append_user_message_once, display_actor_name, format_failed_message,
    human_failure_summary, send_switched_notice_once,
};

use super::actor_switch::fallback::{AutoSwitchContext, switch_auto};
use super::working_state::{self, Readiness};
use super::{actor_profile_runtime, actor_runtime, actor_secrets, usage_limits as daemon_usage};
use crate::dispatch::{OpError, OpResult, object, required_arg, store};

/// Cooldown window for ambiguous `rate_limit` user reminders during one outage.
const AMBIGUOUS_NOTICE_COOLDOWN_MINUTES: i64 = 30;
/// Grace period after a switch or restore before alerting the user that the
/// member is still waiting for interactive confirmation in its terminal.
pub(crate) const NOT_READY_GRACE_SECS: i64 = 30;
/// Maximum window after a switch/restore during which we attribute a blocked or
/// `startup_input_pending` terminal to that transition.
const NOT_READY_WINDOW_MINUTES: i64 = 30;
/// Total attempts allowed for transient switch conflicts before giving up on
/// the current cycle and notifying the user once.
pub(crate) const MAX_TRANSIENT_RETRIES: u8 = 3;
/// Short backoff between transient switch retry attempts.
pub(crate) const TRANSIENT_RETRY_BACKOFF_SECS: i64 = 10;

#[derive(Debug, Clone)]
pub(crate) enum PendingAction {
    AutoSwitch {
        group_id: String,
        actor_id: String,
        actor_generation: String,
        primary_runtime: ActorRuntime,
        primary_account_scope: Option<String>,
        primary_windows: Vec<WindowSnapshot>,
        decision: ExhaustionDecision,
    },
    NotifySwitched {
        group_id: String,
        actor_id: String,
        actor_generation: String,
        cycle_key: String,
        primary_runtime: ActorRuntime,
        target_runtime: ActorRuntime,
        reason: FallbackReason,
        resets_at: Option<String>,
        start_failed: bool,
    },
    NotifyRecovered {
        group_id: String,
        actor_id: String,
        actor_generation: String,
        cycle_key: String,
        primary_runtime: ActorRuntime,
    },
    NotifyAmbiguousRateLimit {
        group_id: String,
        actor_id: String,
        actor_generation: String,
        primary_runtime: ActorRuntime,
        signal_recorded_at: String,
        error_details: Option<String>,
        last_assistant_message: Option<String>,
    },
    NotifyWaitingConfirmation {
        group_id: String,
        actor_id: String,
        actor_generation: String,
        session_started_at: String,
        runtime: ActorRuntime,
        direction: WaitDirection,
    },
}

fn in_flight() -> &'static Mutex<HashSet<(String, String)>> {
    static IN_FLIGHT: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Tracks process `started_at` generations already observed past startup readiness
/// so later runtime prompts (such as AskUserQuestion / `Blocked`) never emit
/// startup waiting-confirmation notices for that session.
fn startup_ready_sessions() -> &'static Mutex<HashMap<(String, String), String>> {
    static READY: OnceLock<Mutex<HashMap<(String, String), String>>> = OnceLock::new();
    READY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_session_startup_ready(group_id: &str, actor_id: &str, started_at: &str) -> bool {
    startup_ready_sessions().lock().is_ok_and(|map| {
        map.get(&(group_id.to_owned(), actor_id.to_owned()))
            .is_some_and(|recorded| recorded == started_at)
    })
}

fn mark_session_startup_ready(group_id: &str, actor_id: &str, started_at: &str) {
    if let Ok(mut map) = startup_ready_sessions().lock() {
        map.insert(
            (group_id.to_owned(), actor_id.to_owned()),
            started_at.to_owned(),
        );
    }
}

/// True while an automatic fallback switch for this member is currently running.
pub(crate) fn is_switching(group_id: &str, actor_id: &str) -> bool {
    in_flight()
        .lock()
        .is_ok_and(|set| set.contains(&(group_id.to_owned(), actor_id.to_owned())))
}

/// Attempts to claim the per-member in-flight slot; returns `None` if a switch
/// for this member is already in progress.
pub(crate) fn try_claim_in_flight(group_id: &str, actor_id: &str) -> Option<InFlightGuard> {
    let key = (group_id.to_owned(), actor_id.to_owned());
    let mut guard = in_flight().lock().ok()?;
    guard.insert(key.clone()).then_some(InFlightGuard { key })
}

pub(crate) struct InFlightGuard {
    key: (String, String),
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = in_flight().lock() {
            guard.remove(&self.key);
        }
    }
}

/// Reconstructs the stashed primary's effective `Actor` shape so account-scope
/// lookup reuses `usage_limits::actor_account_scope` (`actor_secrets::effective_values`)
/// rather than assembling environment variables manually.
pub(crate) fn primary_account_scope_for_stashed(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
    stashed: &StashedPrimary,
) -> Option<String> {
    let mut primary = actor.clone();
    primary.runtime = stashed.runtime;
    primary.runtime_mode = stashed.runtime_mode;
    primary.runner = stashed.runner;
    primary.submit = stashed.submit;
    primary.command.clone_from(&stashed.command);
    primary.env.clone_from(&stashed.env);
    primary.profile_id.clone_from(&stashed.profile_id);
    primary.profile_scope.clone_from(&stashed.profile_scope);
    primary.profile_owner.clone_from(&stashed.profile_owner);
    daemon_usage::actor_account_scope(home, group_id, &primary, stashed.runtime)
}

pub(crate) fn primary_usage_for_stashed(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
    stashed: &StashedPrimary,
    state: Option<&AutoSwitchState>,
) -> Option<UsageRecord> {
    let scope = state
        .and_then(|item| item.primary_account_scope.clone())
        .or_else(|| primary_account_scope_for_stashed(home, group_id, actor, stashed))?;
    usage_limits::read_account(home, &scope)
}

/// Read-only inspection of whether the member's configured Antigravity fallback
/// Profile already trusts the member's working directory. Returns `None` when
/// no Antigravity fallback Profile is configured.
pub(crate) fn fallback_workspace_trust_for_actor(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Option<WorkspaceTrustStatus> {
    if !actor.has_fallback_profile() {
        return None;
    }
    let fallback_scope = if actor.fallback_profile_scope.is_empty() {
        "global"
    } else {
        actor.fallback_profile_scope.as_str()
    };
    let mut template = actor.clone();
    template.profile_scope = fallback_scope.to_owned();
    template
        .profile_owner
        .clone_from(&actor.fallback_profile_owner);
    let fallback_actor =
        actor_profile_runtime::link(home, &template, &actor.fallback_profile_id).ok()?;
    if fallback_actor.runtime != ActorRuntime::Antigravity {
        return None;
    }
    Some(inspect_antigravity_trust_for_template(
        home,
        group,
        &fallback_actor,
    ))
}

fn inspect_antigravity_trust_for_template(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> WorkspaceTrustStatus {
    let Ok(cwd) = actor_runtime::working_directory(group, actor) else {
        return WorkspaceTrustStatus::Unknown;
    };
    let env = actor_secrets::effective_values(home, &group.group_id, actor).ok();
    let agy_home = env
        .as_ref()
        .and_then(|values| {
            values
                .get("HOME")
                .or_else(|| values.get("USERPROFILE"))
                .map(String::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        });
    let Some(agy_home) = agy_home else {
        return WorkspaceTrustStatus::Unknown;
    };
    fallback_auto::check_antigravity_workspace_trust(&agy_home, &cwd)
}

/// Read-only daemon operation (`fallback_workspace_trust`) for inspecting AGY
/// workspace trust from the member config modal before saving. Resolves only
/// attached Group scopes (never arbitrary client paths) and checks Profile
/// access when a Profile reference is supplied.
pub(crate) fn check_workspace_trust_op(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let group_store = store(home)?;
    let group = group_store.load(&group_id).map_err(OpError::not_found)?;
    let scope_key = request
        .args
        .get("scope_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let resolved_scope_key = if scope_key.is_empty() {
        String::new()
    } else {
        group_scope::resolve_attached_scope(&group, scope_key)
            .map(|scope| scope.scope_key.clone())
            .ok_or_else(|| {
                OpError::new(
                    "scope_not_attached",
                    "The selected working directory is not attached to this Group",
                )
            })?
    };

    let profile_id = request
        .args
        .get("profile_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let mut template = Actor::new("_fallback_trust_preview");
    template.default_scope_key = resolved_scope_key;

    if !profile_id.is_empty() {
        let profile_scope = request
            .args
            .get("profile_scope")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("global");
        let profile_owner = request
            .args
            .get("profile_owner")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        super::profile_access::require_profile_ref_link(
            home,
            request,
            profile_id,
            profile_scope,
            profile_owner,
        )?;
        template.profile_scope = profile_scope.to_owned();
        template.profile_owner = profile_owner.to_owned();
        template = actor_profile_runtime::link(home, &template, profile_id)?;
    } else {
        let runtime_raw = required_arg(request, "runtime")?;
        let runtime: ActorRuntime = serde_json::from_value(Value::String(runtime_raw))
            .map_err(|_| OpError::new("invalid_args", "unsupported runtime"))?;
        template.runtime = runtime;
    }

    let trust = if template.runtime == ActorRuntime::Antigravity {
        Some(inspect_antigravity_trust_for_template(
            home, &group, &template,
        ))
    } else {
        None
    };
    object(json!({
        "group_id": group_id,
        "runtime": template.runtime.wire_name(),
        "trust": trust,
    }))
}

/// Fast read-only scan across running Groups to collect automatic fallback
/// switches and user reminders due now.
pub(crate) fn scan_actions(home: &HomeLayout) -> Vec<PendingAction> {
    scan_actions_at(home, Utc::now())
}

pub(crate) fn scan_actions_at(home: &HomeLayout, now: DateTime<Utc>) -> Vec<PendingAction> {
    scan_actions_with_grace(home, now, NOT_READY_GRACE_SECS)
}

pub(crate) fn scan_actions_with_grace(
    home: &HomeLayout,
    now: DateTime<Utc>,
    not_ready_grace_secs: i64,
) -> Vec<PendingAction> {
    let Ok(store) = GroupStore::new(home.clone()) else {
        return Vec::new();
    };
    let Ok(metas) = store.list() else {
        return Vec::new();
    };
    let mut actions = Vec::new();
    for meta in metas {
        let Ok(group) = store.load(&meta.group_id) else {
            continue;
        };
        if !group.running || !matches!(group.state, GroupState::Active | GroupState::Idle) {
            continue;
        }
        collect_group_actions(
            home,
            &store,
            &group,
            now,
            not_ready_grace_secs,
            &mut actions,
        );
    }
    actions
}

fn collect_group_actions(
    home: &HomeLayout,
    store: &GroupStore,
    group: &GroupDoc,
    now: DateTime<Utc>,
    not_ready_grace_secs: i64,
    out: &mut Vec<PendingAction>,
) {
    for actor in actors::visible(group) {
        if !actor.enabled || !actor.external_session_id.is_empty() {
            continue;
        }
        if is_switching(&group.group_id, &actor.id)
            || cccc_core::runtime_switches::has_pending(group, &actor.id)
        {
            continue;
        }
        if let Some(stashed) = fallback_primaries::for_actor(group, actor) {
            if let Some(state) = fallback_auto::for_actor(group, actor) {
                if state.trigger == Some(FallbackTrigger::Auto)
                    && !state.cycle_key.is_empty()
                    && state.switched_notified_cycle.as_deref() != Some(state.cycle_key.as_str())
                {
                    out.push(PendingAction::NotifySwitched {
                        group_id: group.group_id.clone(),
                        actor_id: actor.id.clone(),
                        actor_generation: actors::generation_identity(actor),
                        cycle_key: state.cycle_key.clone(),
                        primary_runtime: stashed.runtime,
                        target_runtime: actor.runtime,
                        reason: state.reason.unwrap_or(FallbackReason::UsageLimit),
                        resets_at: state.resets_at.clone(),
                        start_failed: state.switched_start_failed,
                    });
                }
                if !state.cycle_key.is_empty()
                    && state.recovered_notified_cycle.as_deref() != Some(state.cycle_key.as_str())
                {
                    let primary_usage = primary_usage_for_stashed(
                        home,
                        &group.group_id,
                        actor,
                        &stashed,
                        Some(&state),
                    );
                    if fallback_auto::is_primary_recovered(
                        stashed.runtime,
                        &state,
                        primary_usage.as_ref(),
                        now,
                    ) {
                        out.push(PendingAction::NotifyRecovered {
                            group_id: group.group_id.clone(),
                            actor_id: actor.id.clone(),
                            actor_generation: actors::generation_identity(actor),
                            cycle_key: state.cycle_key.clone(),
                            primary_runtime: stashed.runtime,
                        });
                    }
                }
                if let Some(session_started_at) = waiting_confirmation_session(
                    home,
                    group,
                    actor,
                    &state,
                    WaitDirection::ToFallback,
                    now,
                    not_ready_grace_secs,
                ) {
                    out.push(PendingAction::NotifyWaitingConfirmation {
                        group_id: group.group_id.clone(),
                        actor_id: actor.id.clone(),
                        actor_generation: actors::generation_identity(actor),
                        session_started_at,
                        runtime: actor.runtime,
                        direction: WaitDirection::ToFallback,
                    });
                }
            }
            continue;
        }

        let existing_state = fallback_auto::for_actor(group, actor);
        if let Some(state) = existing_state.as_ref()
            && let Some(session_started_at) = waiting_confirmation_session(
                home,
                group,
                actor,
                state,
                WaitDirection::ToPrimary,
                now,
                not_ready_grace_secs,
            )
        {
            out.push(PendingAction::NotifyWaitingConfirmation {
                group_id: group.group_id.clone(),
                actor_id: actor.id.clone(),
                actor_generation: actors::generation_identity(actor),
                session_started_at,
                runtime: actor.runtime,
                direction: WaitDirection::ToPrimary,
            });
        }

        if actor.runtime.is_web_model() || !actor.has_fallback_profile() {
            continue;
        }
        let runtime =
            actor_profile_runtime::configured_runtime(home, actor).unwrap_or(actor.runtime);
        let signal = fallback_auto::read_signal(home, &group.group_id, actor);
        let has_fresh_signal = fallback_auto::is_signal_fresh(runtime, signal.as_ref(), now);
        let readiness = working_state::readiness(home, group, actor);
        if !can_auto_switch_in_readiness(readiness, has_fresh_signal) {
            continue;
        }
        let scope = daemon_usage::actor_account_scope(home, &group.group_id, actor, runtime);
        let usage = usage_limits::read_effective(
            home,
            &group.group_id,
            &actor.id,
            runtime,
            scope.as_deref(),
            now,
        );
        match fallback_auto::evaluate_outcome(runtime, usage.as_ref(), signal.as_ref(), now) {
            ExhaustionOutcome::None => {}
            ExhaustionOutcome::AmbiguousRateLimit {
                signal_recorded_at,
                error_details,
                last_assistant_message,
            } => {
                if !should_suppress_ambiguous_notice(
                    existing_state.as_ref(),
                    &signal_recorded_at,
                    now,
                ) {
                    out.push(PendingAction::NotifyAmbiguousRateLimit {
                        group_id: group.group_id.clone(),
                        actor_id: actor.id.clone(),
                        actor_generation: actors::generation_identity(actor),
                        primary_runtime: runtime,
                        signal_recorded_at,
                        error_details,
                        last_assistant_message,
                    });
                }
            }
            ExhaustionOutcome::Switch(decision) => {
                if is_decision_suppressed(
                    store,
                    &group.group_id,
                    &actor.id,
                    existing_state.as_ref(),
                    &decision,
                    signal.as_ref(),
                ) {
                    continue;
                }
                if existing_state.as_ref().is_some_and(|state| {
                    state.failed_for_decision(&decision) || state.is_retry_backoff_active(now)
                }) {
                    continue;
                }
                out.push(PendingAction::AutoSwitch {
                    group_id: group.group_id.clone(),
                    actor_id: actor.id.clone(),
                    actor_generation: actors::generation_identity(actor),
                    primary_runtime: runtime,
                    primary_account_scope: scope,
                    primary_windows: fallback_auto::snapshot_windows(runtime, usage.as_ref()),
                    decision,
                });
            }
        }
    }
}

/// Only switches a `Working` member never, and requires a fresh per-member
/// failure signal when `readiness` is `Unknown` (older runtimes that do not
/// report working state) or `Blocked` (waiting on a user prompt), so shared
/// account exhaustion never interrupts active work or a visible user prompt.
pub(crate) fn can_auto_switch_in_readiness(readiness: Readiness, has_fresh_signal: bool) -> bool {
    match readiness {
        Readiness::Working => false,
        Readiness::Free { .. } | Readiness::Stopped => true,
        Readiness::Unknown | Readiness::Blocked => has_fresh_signal,
    }
}

/// Distinguishes permanent configuration/permission errors from transient
/// concurrency/runtime conflicts that warrant bounded retries.
pub(crate) fn is_permanent_switch_error(code: &str) -> bool {
    matches!(
        code,
        "fallback_not_configured"
            | "profile_not_found"
            | "invalid_profile"
            | "fallback_same_runtime"
            | "invalid_args"
            | "unsupported"
            | "forbidden"
            | "permission_denied"
            | "actor_not_found"
    )
}

fn should_suppress_ambiguous_notice(
    state: Option<&AutoSwitchState>,
    signal_recorded_at: &str,
    now: DateTime<Utc>,
) -> bool {
    let Some(state) = state else {
        return false;
    };
    if state.ambiguous_notified_signal_at.as_deref() == Some(signal_recorded_at) {
        return true;
    }
    state
        .ambiguous_notified_at
        .as_deref()
        .and_then(fallback_auto::parse_time)
        .is_some_and(|last| now - last < Duration::minutes(AMBIGUOUS_NOTICE_COOLDOWN_MINUTES))
}

/// Checks whether a manual restore suppresses `decision`.
///
/// For reset-based cycles, matches with drift tolerance (`<= 15 min`).
/// For reset-less cycles (`billing_error` / quota-hint without `resets_at`),
/// requires the primary to complete a turn after the restore AND for the failure
/// signal to have arrived after that completed turn.
fn is_decision_suppressed(
    store: &GroupStore,
    group_id: &str,
    actor_id: &str,
    state: Option<&AutoSwitchState>,
    decision: &ExhaustionDecision,
    signal: Option<&fallback_auto::FallbackSignal>,
) -> bool {
    let Some(state) = state else {
        return false;
    };
    if let Some(suppressed_key) = state.suppressed_cycle_key.as_deref()
        && decision.resets_at.is_some()
        && fallback_auto::is_same_cycle(
            suppressed_key,
            state.suppressed_resets_at.as_deref(),
            &decision.cycle_key,
            decision.resets_at.as_deref(),
        )
    {
        return true;
    }
    if decision.resets_at.is_none()
        && let Some(since_raw) = state.suppressed_until_turn_after.as_deref()
        && let Some(since) = fallback_auto::parse_time(since_raw)
    {
        let completed_at = latest_primary_turn_completed_after(store, group_id, actor_id, since);
        let Some(completed_at) = completed_at else {
            return true;
        };
        // Only a *new* failure occurring after the completed turn may re-trigger.
        let fresh_after_turn = signal
            .and_then(|sig| fallback_auto::parse_time(&sig.recorded_at))
            .is_some_and(|recorded| recorded > completed_at);
        return !fresh_after_turn;
    }
    false
}

/// Finds the latest timestamp after `since` at which `actor_id` showed evidence
/// of completing a turn (a `headless.turn.completed` event or an outgoing member
/// action in the ledger such as `chat.message`, `task.update`, or `agent_state.update`).
fn latest_primary_turn_completed_after(
    store: &GroupStore,
    group_id: &str,
    actor_id: &str,
    since: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let ledger_path = store.ledger_path(group_id).ok()?;
    let mut latest: Option<DateTime<Utc>> = None;
    let _ = ledger::visit_snapshot_oldest_first(&ledger_path, |event| {
        if let Some(ts) = fallback_auto::parse_time(&event.ts)
            && ts > since
        {
            let completed = (event.by == actor_id
                && matches!(
                    event.kind.as_str(),
                    "chat.message" | "task.update" | "agent_state.update"
                ))
                || (event.kind == "headless.turn.completed"
                    && event.data.get("actor_id").and_then(Value::as_str) == Some(actor_id));
            if completed && latest.is_none_or(|best| ts > best) {
                latest = Some(ts);
            }
        }
        std::ops::ControlFlow::Continue(())
    });
    latest
}

/// Returns the running session's `started_at` generation when a recently
/// switched or restored member has remained waiting for terminal confirmation
/// past `grace_secs` and has not been notified yet for this process start.
fn waiting_confirmation_session(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    state: &AutoSwitchState,
    direction: WaitDirection,
    now: DateTime<Utc>,
    grace_secs: i64,
) -> Option<String> {
    let transition_at = match direction {
        WaitDirection::ToFallback => state.switched_at.as_deref(),
        WaitDirection::ToPrimary => state.restored_at.as_deref(),
    }
    .and_then(fallback_auto::parse_time)?;
    let elapsed = now - transition_at;
    if elapsed < Duration::zero() || elapsed > Duration::minutes(NOT_READY_WINDOW_MINUTES) {
        return None;
    }
    let status = actor_runtime::status(&group.group_id, &actor.id)?;
    if !status.running || status.started_at.is_empty() {
        return None;
    }
    if state.not_ready_notified_session.as_deref() == Some(status.started_at.as_str())
        || is_session_startup_ready(&group.group_id, &actor.id, &status.started_at)
    {
        return None;
    }

    let startup_gate_active = actor_runtime::confirmation_required(&group.group_id, &actor.id)
        || status.startup_input_pending;
    if startup_gate_active {
        return (elapsed >= Duration::seconds(grace_secs)).then_some(status.started_at);
    }

    // Without an active startup gate, a restored primary or any member that has
    // reported a live runtime state (including `Blocked` such as AskUserQuestion)
    // is already past startup; remember this session so it never fires later.
    let readiness = working_state::readiness(home, group, actor);
    if direction == WaitDirection::ToPrimary
        || matches!(
            readiness,
            Readiness::Free { .. } | Readiness::Working | Readiness::Blocked
        )
    {
        mark_session_startup_ready(&group.group_id, &actor.id, &status.started_at);
        return None;
    }

    if elapsed >= Duration::seconds(grace_secs)
        && direction == WaitDirection::ToFallback
        && actor.runtime == ActorRuntime::Antigravity
        && readiness == Readiness::Unknown
        && fallback_workspace_trust_for_actor(home, group, actor)
            == Some(WorkspaceTrustStatus::Untrusted)
    {
        return Some(status.started_at);
    }
    None
}

/// Executes one automatic fallback switch under the daemon's `GlobalWrite` lock,
/// rechecking preconditions to prevent races with concurrent user edits.
pub(crate) fn execute_auto_switch(home: &HomeLayout, action: PendingAction) {
    let PendingAction::AutoSwitch {
        group_id,
        actor_id,
        actor_generation,
        primary_runtime,
        primary_account_scope,
        primary_windows,
        decision,
    } = action
    else {
        return;
    };
    let Ok(store) = GroupStore::new(home.clone()) else {
        return;
    };
    let Ok(group) = store.load(&group_id) else {
        return;
    };
    if !group.running || !matches!(group.state, GroupState::Active | GroupState::Idle) {
        return;
    }
    let Some(actor) = actors::find(&group, &actor_id).cloned() else {
        return;
    };
    if !actor.enabled
        || actors::generation_identity(&actor) != actor_generation
        || fallback_primaries::is_active(&group, &actor)
        || !actor.has_fallback_profile()
        || cccc_core::runtime_switches::has_pending(&group, &actor_id)
    {
        return;
    }
    let now = Utc::now();
    let existing = fallback_auto::for_actor(&group, &actor);
    let signal = fallback_auto::read_signal(home, &group_id, &actor);
    let has_fresh_signal = fallback_auto::is_signal_fresh(primary_runtime, signal.as_ref(), now);
    if !can_auto_switch_in_readiness(
        working_state::readiness(home, &group, &actor),
        has_fresh_signal,
    ) {
        return;
    }
    if is_decision_suppressed(
        &store,
        &group_id,
        &actor_id,
        existing.as_ref(),
        &decision,
        signal.as_ref(),
    ) || existing.as_ref().is_some_and(|state| {
        state.failed_for_decision(&decision) || state.is_retry_backoff_active(now)
    }) {
        return;
    }

    let actor_label = display_actor_name(&actor);
    let cycle_key = decision.cycle_key.clone();
    let resets_at = decision.resets_at.clone();
    let reason = decision.reason;

    match switch_auto(
        home,
        &group_id,
        &actor_id,
        AutoSwitchContext {
            decision,
            primary_account_scope,
            primary_windows,
        },
    ) {
        Ok(result) => {
            if result.get("switched").and_then(Value::as_bool) != Some(true) {
                return;
            }
            let target_runtime_wire = result
                .get("actor")
                .and_then(|actor| actor.get("runtime"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let start_error = result
                .get("start_error")
                .and_then(|err| err.get("message"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|msg| !msg.is_empty());
            let start_failed = start_error.is_some()
                || result.get("start").and_then(Value::as_str) == Some("error");

            send_switched_notice_once(
                &store,
                &group_id,
                &actor_id,
                &actor_generation,
                &actor_label,
                primary_runtime,
                target_runtime_wire,
                reason,
                &cycle_key,
                resets_at.as_deref(),
                start_failed,
            );
            fallback_auto::append_diagnostic(
                home,
                &group_id,
                &actor_id,
                "fallback_auto",
                primary_runtime.wire_name(),
                start_error.or(resets_at.as_deref()),
                None,
                if start_failed {
                    "switched_start_failed"
                } else {
                    "switched"
                },
            );
        }
        Err(error) => {
            record_switch_failure(
                home,
                &store,
                &group_id,
                &actor_id,
                &actor_generation,
                &actor_label,
                primary_runtime,
                reason,
                &cycle_key,
                resets_at.as_deref(),
                &error.code,
                error.message.trim(),
                Utc::now(),
            );
        }
    }
}

/// Records an automatic switch failure. Permanent errors give up on the cycle
/// and notify once immediately; transient conflicts allow up to
/// `MAX_TRANSIENT_RETRIES` attempts with short backoff before giving up and
/// sending one user notification. Raw error text goes only to diagnostics.
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_switch_failure(
    home: &HomeLayout,
    store: &GroupStore,
    group_id: &str,
    actor_id: &str,
    actor_generation: &str,
    actor_label: &str,
    primary_runtime: ActorRuntime,
    reason: FallbackReason,
    cycle_key: &str,
    resets_at: Option<&str>,
    error_code: &str,
    raw_error_message: &str,
    now: DateTime<Utc>,
) -> bool {
    let permanent = is_permanent_switch_error(error_code);
    let summary = human_failure_summary(error_code).to_owned();
    let mut exhausted = permanent;

    let _ = store.mutate(group_id, |doc| {
        if let Some(current) = actors::find(doc, actor_id).cloned()
            && actors::generation_identity(&current) == actor_generation
        {
            let mut state = fallback_auto::for_actor(doc, &current)
                .unwrap_or_else(|| AutoSwitchState::for_new(&current));
            let attempts = if permanent {
                MAX_TRANSIENT_RETRIES
            } else {
                state.failed_attempts.saturating_add(1)
            };
            exhausted = permanent || attempts >= MAX_TRANSIENT_RETRIES;
            state.failed_attempts = attempts;
            if exhausted {
                state.failed_cycle_key = Some(cycle_key.to_owned());
                state.failed_resets_at = resets_at.map(str::to_owned);
                state.failed_retry_after = None;
                state.last_error = Some(summary.clone());
                state.failed_notified_cycle = Some(cycle_key.to_owned());
            } else {
                state.failed_retry_after =
                    Some((now + Duration::seconds(TRANSIENT_RETRY_BACKOFF_SECS)).to_rfc3339());
            }
            fallback_auto::upsert(doc, state);
        }
        Ok(())
    });

    fallback_auto::append_diagnostic(
        home,
        group_id,
        actor_id,
        "fallback_auto",
        error_code,
        Some(raw_error_message),
        None,
        if exhausted {
            "switch_failed"
        } else {
            "switch_retry_scheduled"
        },
    );

    if exhausted {
        let text = format_failed_message(primary_runtime, reason, actor_label, error_code);
        let _ = append_user_message_once(
            store,
            group_id,
            actor_id,
            actor_generation,
            cycle_key,
            "failed",
            &text,
            json!({
                "kind": "fallback_auto_switch_failed",
                "actor_id": actor_id,
                "primary_runtime": primary_runtime.wire_name(),
                "reason": reason,
                "cycle_key": cycle_key,
                "error_code": error_code,
            }),
        );
    }
    exhausted
}
