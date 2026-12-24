//! Automatic fallback switching coordinator, workspace trust inspection,
//! and deduplicated user notifications.
//!
//! Runs passively from the daemon's 5-second maintenance interval without
//! blocking the scheduler loop: scanning is read-only, while each actual switch
//! executes in its own task under `GlobalWrite` and deduplicated by `in_flight`.
use cccc_contracts::{Actor, ActorRuntime, GroupState, utc_now};
use cccc_core::fallback_auto::{
    self, AutoSwitchState, ExhaustionDecision, ExhaustionOutcome, FallbackReason,
    WorkspaceTrustStatus,
};
use cccc_core::fallback_primaries::{self, StashedPrimary};
use cccc_core::usage_limits::{self, UsageRecord};
use cccc_core::{GroupDoc, GroupStore, HomeLayout, actors, ledger};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[path = "fallback_auto_notices.rs"]
mod notices;

use self::notices::{
    WaitDirection, append_user_message_once, display_actor_name,
    format_ambiguous_rate_limit_message, format_failed_message, format_recovered_message,
    format_switched_message, format_waiting_confirmation_message, runtime_display_label,
};

use super::actor_switch::fallback::{AutoSwitchContext, switch_auto};
use super::working_state::{self, Readiness};
use super::{actor_profile_runtime, actor_runtime, actor_secrets, usage_limits as daemon_usage};

/// Cooldown window for ambiguous `rate_limit` user reminders during one outage.
const AMBIGUOUS_NOTICE_COOLDOWN_MINUTES: i64 = 30;
/// Grace period after a switch or restore before alerting the user that the
/// member is still waiting for interactive confirmation in its terminal.
pub(crate) const NOT_READY_GRACE_SECS: i64 = 30;
/// Maximum window after a switch/restore during which we attribute a blocked or
/// `startup_input_pending` terminal to that transition.
const NOT_READY_WINDOW_MINUTES: i64 = 30;

#[derive(Debug, Clone)]
pub(crate) enum PendingAction {
    AutoSwitch {
        group_id: String,
        actor_id: String,
        actor_generation: String,
        primary_runtime: ActorRuntime,
        primary_account_scope: Option<String>,
        decision: ExhaustionDecision,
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
    let Ok(cwd) = actor_runtime::working_directory(group, &fallback_actor) else {
        return Some(WorkspaceTrustStatus::Unknown);
    };
    let env = actor_secrets::effective_values(home, &group.group_id, &fallback_actor).ok();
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
        return Some(WorkspaceTrustStatus::Unknown);
    };
    Some(fallback_auto::check_antigravity_workspace_trust(
        &agy_home, &cwd,
    ))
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
        // Never interrupt an active turn; wait until the turn finishes or fails.
        if working_state::readiness(home, group, actor) == Readiness::Working {
            continue;
        }
        let runtime =
            actor_profile_runtime::configured_runtime(home, actor).unwrap_or(actor.runtime);
        let scope = daemon_usage::actor_account_scope(home, &group.group_id, actor, runtime);
        let usage = usage_limits::read_effective(
            home,
            &group.group_id,
            &actor.id,
            runtime,
            scope.as_deref(),
            now,
        );
        let signal = fallback_auto::read_signal(home, &group.group_id, actor);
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
                if existing_state
                    .as_ref()
                    .is_some_and(|state| state.failed_for_decision(&decision))
                {
                    continue;
                }
                out.push(PendingAction::AutoSwitch {
                    group_id: group.group_id.clone(),
                    actor_id: actor.id.clone(),
                    actor_generation: actors::generation_identity(actor),
                    primary_runtime: runtime,
                    primary_account_scope: scope,
                    decision,
                });
            }
        }
    }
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
    if elapsed < Duration::seconds(grace_secs)
        || elapsed > Duration::minutes(NOT_READY_WINDOW_MINUTES)
    {
        return None;
    }
    let status = actor_runtime::status(&group.group_id, &actor.id)?;
    if !status.running || status.started_at.is_empty() {
        return None;
    }
    if state.not_ready_notified_session.as_deref() == Some(status.started_at.as_str()) {
        return None;
    }
    if actor_runtime::confirmation_required(&group.group_id, &actor.id)
        || status.startup_input_pending
    {
        return Some(status.started_at);
    }
    let readiness = working_state::readiness(home, group, actor);
    if readiness == Readiness::Blocked {
        return Some(status.started_at);
    }
    if direction == WaitDirection::ToFallback
        && actor.runtime == ActorRuntime::Antigravity
        && !matches!(readiness, Readiness::Free { .. } | Readiness::Working)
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
    if working_state::readiness(home, &group, &actor) == Readiness::Working {
        return;
    }
    let existing = fallback_auto::for_actor(&group, &actor);
    let signal = fallback_auto::read_signal(home, &group_id, &actor);
    if is_decision_suppressed(
        &store,
        &group_id,
        &actor_id,
        existing.as_ref(),
        &decision,
        signal.as_ref(),
    ) || existing
        .as_ref()
        .is_some_and(|state| state.failed_for_decision(&decision))
    {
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
        },
    ) {
        Ok(result) => {
            if result.get("switched").and_then(Value::as_bool) != Some(true) {
                return;
            }
            let target_runtime_label = result
                .get("actor")
                .and_then(|actor| actor.get("runtime"))
                .and_then(Value::as_str)
                .map(runtime_display_label)
                .unwrap_or_else(|| "备用配置".to_owned());
            let start_error = result
                .get("start_error")
                .and_then(|err| err.get("message"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|msg| !msg.is_empty());

            let text = format_switched_message(
                primary_runtime,
                reason,
                &actor_label,
                &target_runtime_label,
                resets_at.as_deref(),
                start_error,
            );
            let _ = append_user_message_once(
                &store,
                &group_id,
                &actor_id,
                &actor_generation,
                &cycle_key,
                "switched",
                &text,
                json!({
                    "kind": "fallback_auto_switched",
                    "actor_id": actor_id,
                    "primary_runtime": primary_runtime.wire_name(),
                    "reason": reason,
                    "resets_at": resets_at,
                    "cycle_key": cycle_key,
                }),
            );
            let _ = store.mutate(&group_id, |doc| {
                if let Some(current) = actors::find(doc, &actor_id).cloned()
                    && let Some(mut state) = fallback_auto::for_actor(doc, &current)
                    && state.cycle_key == cycle_key
                {
                    state.switched_notified_cycle = Some(cycle_key.clone());
                    fallback_auto::upsert(doc, state);
                }
                Ok(())
            });
            fallback_auto::append_diagnostic(
                home,
                &group_id,
                &actor_id,
                "fallback_auto",
                primary_runtime.wire_name(),
                resets_at.as_deref(),
                None,
                "switched",
            );
        }
        Err(error) => {
            let reason_text = error.message.trim().to_owned();
            let _ = store.mutate(&group_id, |doc| {
                if let Some(current) = actors::find(doc, &actor_id).cloned()
                    && actors::generation_identity(&current) == actor_generation
                {
                    let mut state = fallback_auto::for_actor(doc, &current)
                        .unwrap_or_else(|| AutoSwitchState::for_new(&current));
                    state.failed_cycle_key = Some(cycle_key.clone());
                    state.failed_resets_at = resets_at.clone();
                    state.last_error = Some(reason_text.clone());
                    state.failed_notified_cycle = Some(cycle_key.clone());
                    fallback_auto::upsert(doc, state);
                }
                Ok(())
            });
            let text = format_failed_message(primary_runtime, reason, &actor_label, &reason_text);
            let _ = append_user_message_once(
                &store,
                &group_id,
                &actor_id,
                &actor_generation,
                &cycle_key,
                "failed",
                &text,
                json!({
                    "kind": "fallback_auto_switch_failed",
                    "actor_id": actor_id,
                    "primary_runtime": primary_runtime.wire_name(),
                    "reason": reason,
                    "cycle_key": cycle_key,
                    "error_code": error.code,
                }),
            );
            fallback_auto::append_diagnostic(
                home,
                &group_id,
                &actor_id,
                "fallback_auto",
                &error.code,
                Some(&reason_text),
                None,
                "switch_failed",
            );
        }
    }
}

/// Dispatches non-switching user reminders under a per-Group write lock.
pub(crate) fn execute_notice(home: &HomeLayout, action: PendingAction) {
    match action {
        PendingAction::NotifyRecovered { .. } => execute_notify_recovered(home, action),
        PendingAction::NotifyAmbiguousRateLimit { .. } => execute_notify_ambiguous(home, action),
        PendingAction::NotifyWaitingConfirmation { .. } => {
            execute_notify_waiting_confirmation(home, action)
        }
        PendingAction::AutoSwitch { .. } => {}
    }
}

/// Emits the one-time primary-quota recovery reminder to the user without
/// automatically restoring the primary runtime.
pub(crate) fn execute_notify_recovered(home: &HomeLayout, action: PendingAction) {
    let PendingAction::NotifyRecovered {
        group_id,
        actor_id,
        actor_generation,
        cycle_key,
        primary_runtime,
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
    let Some(actor) = actors::find(&group, &actor_id).cloned() else {
        return;
    };
    if actors::generation_identity(&actor) != actor_generation
        || !fallback_primaries::is_active(&group, &actor)
    {
        return;
    }
    let Some(state) = fallback_auto::for_actor(&group, &actor) else {
        return;
    };
    if state.reason == Some(FallbackReason::BillingError)
        || state.cycle_key != cycle_key
        || state.recovered_notified_cycle.as_deref() == Some(cycle_key.as_str())
    {
        return;
    }

    let actor_label = display_actor_name(&actor);
    let text = format_recovered_message(primary_runtime, &actor_label);
    if append_user_message_once(
        &store,
        &group_id,
        &actor_id,
        &actor_generation,
        &cycle_key,
        "recovered",
        &text,
        json!({
            "kind": "fallback_primary_recovered",
            "actor_id": actor_id,
            "primary_runtime": primary_runtime.wire_name(),
            "cycle_key": cycle_key,
        }),
    )
    .is_ok()
    {
        let _ = store.mutate(&group_id, |doc| {
            if let Some(current) = actors::find(doc, &actor_id).cloned()
                && let Some(mut state) = fallback_auto::for_actor(doc, &current)
                && state.cycle_key == cycle_key
            {
                state.recovered_notified_cycle = Some(cycle_key.clone());
                fallback_auto::upsert(doc, state);
            }
            Ok(())
        });
    }
}

fn execute_notify_ambiguous(home: &HomeLayout, action: PendingAction) {
    let PendingAction::NotifyAmbiguousRateLimit {
        group_id,
        actor_id,
        actor_generation,
        primary_runtime,
        signal_recorded_at,
        error_details,
        last_assistant_message,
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
    let Some(actor) = actors::find(&group, &actor_id).cloned() else {
        return;
    };
    if actors::generation_identity(&actor) != actor_generation
        || fallback_primaries::is_active(&group, &actor)
    {
        return;
    }
    let now = Utc::now();
    let existing = fallback_auto::for_actor(&group, &actor);
    if should_suppress_ambiguous_notice(existing.as_ref(), &signal_recorded_at, now) {
        return;
    }
    let actor_label = display_actor_name(&actor);
    let text = format_ambiguous_rate_limit_message(primary_runtime, &actor_label);
    if append_user_message_once(
        &store,
        &group_id,
        &actor_id,
        &actor_generation,
        &signal_recorded_at,
        "ambiguous_rate_limit",
        &text,
        json!({
            "kind": "fallback_ambiguous_rate_limit",
            "actor_id": actor_id,
            "primary_runtime": primary_runtime.wire_name(),
            "signal_recorded_at": signal_recorded_at,
        }),
    )
    .is_ok()
    {
        let notified_at = utc_now();
        let _ = store.mutate(&group_id, |doc| {
            if let Some(current) = actors::find(doc, &actor_id).cloned()
                && actors::generation_identity(&current) == actor_generation
            {
                let mut state = fallback_auto::for_actor(doc, &current)
                    .unwrap_or_else(|| AutoSwitchState::for_new(&current));
                state.ambiguous_notified_at = Some(notified_at.clone());
                state.ambiguous_notified_signal_at = Some(signal_recorded_at.clone());
                fallback_auto::upsert(doc, state);
            }
            Ok(())
        });
        fallback_auto::append_diagnostic(
            home,
            &group_id,
            &actor_id,
            "fallback_auto",
            "rate_limit",
            error_details.as_deref(),
            last_assistant_message.as_deref(),
            "notified_ambiguous_rate_limit",
        );
    }
}

fn execute_notify_waiting_confirmation(home: &HomeLayout, action: PendingAction) {
    let PendingAction::NotifyWaitingConfirmation {
        group_id,
        actor_id,
        actor_generation,
        session_started_at,
        runtime,
        direction,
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
    let Some(actor) = actors::find(&group, &actor_id).cloned() else {
        return;
    };
    let expected_fallback = direction == WaitDirection::ToFallback;
    if actors::generation_identity(&actor) != actor_generation
        || fallback_primaries::is_active(&group, &actor) != expected_fallback
    {
        return;
    }
    let Some(state) = fallback_auto::for_actor(&group, &actor) else {
        return;
    };
    if state.not_ready_notified_session.as_deref() == Some(session_started_at.as_str()) {
        return;
    }
    let actor_label = display_actor_name(&actor);
    let text = format_waiting_confirmation_message(&actor_label, runtime, direction);
    if append_user_message_once(
        &store,
        &group_id,
        &actor_id,
        &actor_generation,
        &session_started_at,
        "waiting_confirmation",
        &text,
        json!({
            "kind": "fallback_waiting_confirmation",
            "actor_id": actor_id,
            "runtime": runtime.wire_name(),
            "direction": direction.as_str(),
            "session_started_at": session_started_at,
        }),
    )
    .is_ok()
    {
        let _ = store.mutate(&group_id, |doc| {
            if let Some(current) = actors::find(doc, &actor_id).cloned()
                && actors::generation_identity(&current) == actor_generation
            {
                let mut state = fallback_auto::for_actor(doc, &current)
                    .unwrap_or_else(|| AutoSwitchState::for_new(&current));
                state.not_ready_notified_session = Some(session_started_at.clone());
                fallback_auto::upsert(doc, state);
            }
            Ok(())
        });
    }
}
