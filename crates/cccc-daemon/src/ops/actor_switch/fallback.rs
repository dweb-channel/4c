//! Fallback Runtime Profile switch and primary restore (`actor_fallback_switch`).
//!
//! Reuses `actor_switch`'s fence, stop confirmation, handoff settlement, atomic
//! commit and completion pipeline while keeping the member's private env file
//! untouched (`clear_private_env = false`).
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, utc_now};
use cccc_core::claude_pty_session;
use cccc_core::fallback_auto::{
    self, AutoSwitchState, ExhaustionDecision, FallbackReason, FallbackTrigger, WindowSnapshot,
};
use cccc_core::fallback_primaries::{self, StashedClaudeSession, StashedPrimary};
use cccc_core::profiles::ProfileStore;
use cccc_core::{GroupDoc, HomeLayout, actors};
use serde_json::{Map, Value, json};

use super::{
    FallbackMutation, Plan, StartKind, authorize, clear_managed_configuration, conflict,
    execute_plan, refuse_pending, respond_value, unsupported,
};
use crate::dispatch::{OpError, OpResult, object, required_arg, store};
use crate::ops::{actor_profile_runtime, actor_runtime};

pub(in crate::ops) struct AutoSwitchContext {
    pub decision: ExhaustionDecision,
    pub primary_account_scope: Option<String>,
    pub primary_windows: Vec<WindowSnapshot>,
}

pub(super) fn switch(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    authorize(request)?;
    let group_id = required_arg(request, "group_id")?;
    let actor_id = required_arg(request, "actor_id")?;
    let active = match request.args.get("active") {
        Some(Value::Bool(value)) => *value,
        _ => {
            return Err(OpError::new(
                "invalid_args",
                "active must be a boolean (true to switch to fallback, false to restore primary)",
            ));
        }
    };
    let expected_profile_revision = match request.args.get("expected_profile_revision") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_u64().ok_or_else(|| {
            OpError::new(
                "invalid_args",
                "expected_profile_revision must be an unsigned integer",
            )
        })?),
    };
    let start_arg = match request.args.get("start") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => {
            return Err(OpError::new("invalid_args", "start must be a boolean"));
        }
    };
    switch_core(
        home,
        request,
        &group_id,
        &actor_id,
        active,
        expected_profile_revision,
        start_arg,
        None,
    )
}

/// Invoked by the daemon's automatic fallback scheduler to switch an enabled
/// member to its fallback Profile and start it immediately through the same
/// switch pipeline used by manual switches.
pub(in crate::ops) fn switch_auto(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    context: AutoSwitchContext,
) -> OpResult {
    let mut args = Map::new();
    args.insert("group_id".into(), Value::String(group_id.to_owned()));
    args.insert("actor_id".into(), Value::String(actor_id.to_owned()));
    args.insert("by".into(), Value::String("user".into()));
    args.insert("active".into(), Value::Bool(true));
    args.insert("start".into(), Value::Bool(true));
    args.insert(actor_runtime::AUTOMATIC_LIFECYCLE.into(), Value::Bool(true));
    let request = DaemonRequest {
        v: 1,
        op: "actor_fallback_switch".into(),
        args,
    };
    switch_core(
        home,
        &request,
        group_id,
        actor_id,
        true,
        None,
        Some(true),
        Some(context),
    )
}

#[allow(clippy::too_many_arguments)]
fn switch_core(
    home: &HomeLayout,
    request: &DaemonRequest,
    group_id: &str,
    actor_id: &str,
    active: bool,
    expected_profile_revision: Option<u64>,
    start_arg: Option<bool>,
    auto: Option<AutoSwitchContext>,
) -> OpResult {
    let group_store = store(home)?;
    refuse_pending(home, group_id, actor_id)?;
    let group = group_store.load(group_id).map_err(OpError::not_found)?;
    let current = actors::find(&group, actor_id)
        .cloned()
        .ok_or_else(|| OpError::new("actor_not_found", "actor not found"))?;
    // Omitting `start` preserves the member's current enabled state so switching
    // a stopped member only swaps its configuration instead of launching it.
    let start = start_arg.unwrap_or(current.enabled);
    let stashed = fallback_primaries::for_actor(&group, &current);

    // Idempotent no-op avoids overwriting the stashed primary on repeated activation.
    if active && stashed.is_some() {
        return object(json!({
            "group_id": group_id,
            "actor_id": actor_id,
            "switched": false,
            "fallback_active": true,
            "completion": "done",
            "actor": projected_actor(home, &group, &current),
        }));
    }
    if !active && stashed.is_none() {
        return object(json!({
            "group_id": group_id,
            "actor_id": actor_id,
            "switched": false,
            "fallback_active": false,
            "completion": "done",
            "actor": projected_actor(home, &group, &current),
        }));
    }

    let plan = if active {
        plan_activate(
            home,
            request,
            &group,
            &current,
            expected_profile_revision,
            start,
            auto,
        )?
    } else {
        let stashed = stashed.expect("stashed primary verified above");
        plan_restore(
            home,
            request,
            &group,
            &current,
            &stashed,
            expected_profile_revision,
            start,
        )?
    };

    let executed = execute_plan(home, request, &group_store, &group, &current, plan)?;
    // Clear stale passive failure signal once a switch or restore commits.
    let _ = fallback_auto::remove_signal(home, group_id, actor_id);
    // Persist fallback start failure so crash recovery backfills the right user notice.
    if active && matches!(executed.start.kind, StartKind::Error) {
        let _ = group_store.mutate(group_id, |doc| {
            if let Some(updated) = actors::find(doc, actor_id).cloned()
                && let Some(mut state) = fallback_auto::for_actor(doc, &updated)
            {
                state.switched_start_failed = true;
                fallback_auto::upsert(doc, state);
            }
            Ok(())
        });
    }
    let started = matches!(executed.start.kind, StartKind::Started);
    let mut response = respond_value(
        group_id,
        actor_id,
        &executed.record,
        executed.completed.as_ref(),
        executed.start,
    );
    let updated_group = group_store.load(group_id).unwrap_or(group);
    let updated_actor = actors::find(&updated_group, actor_id)
        .cloned()
        .unwrap_or(current);
    let fallback_active = fallback_primaries::is_active(&updated_group, &updated_actor);
    if let Some(obj) = response.as_object_mut() {
        obj.insert("fallback_active".into(), Value::Bool(fallback_active));
        obj.insert("started".into(), Value::Bool(started));
        obj.insert(
            "actor".into(),
            projected_actor(home, &updated_group, &updated_actor),
        );
    }
    object(response)
}

fn plan_activate(
    home: &HomeLayout,
    request: &DaemonRequest,
    group: &GroupDoc,
    current: &Actor,
    expected_profile_revision: Option<u64>,
    start: bool,
    auto: Option<AutoSwitchContext>,
) -> Result<Plan, OpError> {
    if !current.external_session_id.is_empty() || current.runtime.is_web_model() {
        return Err(unsupported(
            "Fallback Profile is only supported for managed non-Web Model members",
        ));
    }
    if current.fallback_profile_id.trim().is_empty() {
        return Err(OpError::new(
            "fallback_not_configured",
            "No fallback Runtime Profile is configured for this member",
        ));
    }
    let fallback_scope = if current.fallback_profile_scope.is_empty() {
        "global"
    } else {
        current.fallback_profile_scope.as_str()
    };
    super::super::profile_access::require_profile_ref_link(
        home,
        request,
        &current.fallback_profile_id,
        fallback_scope,
        &current.fallback_profile_owner,
    )?;

    let profiles = ProfileStore::new(home.clone()).map_err(OpError::io)?;
    let stored = profiles
        .get_ref(
            &current.fallback_profile_id,
            fallback_scope,
            &current.fallback_profile_owner,
        )
        .map_err(OpError::io)?
        .ok_or_else(|| OpError::new("profile_not_found", "fallback profile not found"))?;
    if let Some(expected) = expected_profile_revision
        && stored.get("revision").and_then(Value::as_u64) != Some(expected)
    {
        return Err(conflict(
            "The fallback Profile changed after it was shown. Reload and try again.",
        ));
    }
    let fallback_cfg = profiles
        .runtime_ref(
            &current.fallback_profile_id,
            fallback_scope,
            &current.fallback_profile_owner,
        )
        .map_err(|error| OpError::new("invalid_profile", error.to_string()))?
        .ok_or_else(|| OpError::new("profile_not_found", "fallback profile not found"))?;
    fallback_cfg.runtime.require_active()?;
    if fallback_cfg.runtime.is_web_model() {
        return Err(OpError::new(
            "invalid_args",
            "Fallback Profile cannot use a Web Model runtime",
        ));
    }
    let primary_configured_runtime =
        actor_profile_runtime::configured_runtime(home, current).unwrap_or(current.runtime);
    if fallback_cfg.runtime == current.runtime || fallback_cfg.runtime == primary_configured_runtime
    {
        return Err(OpError::new(
            "fallback_same_runtime",
            "Fallback Profile must use a different runtime from the primary configuration",
        ));
    }

    let mut stashed = StashedPrimary::capture(current);
    stashed.claude_session = capture_claude_pty_session(home, group, current);
    let now = chrono::Utc::now();
    let now_rfc3339 = utc_now();
    let (auto_state, interrupted_event_id) = match auto {
        Some(ctx) => {
            let mut state = fallback_auto::for_actor(group, current)
                .unwrap_or_else(|| AutoSwitchState::for_new(current));
            state.trigger = Some(FallbackTrigger::Auto);
            state.reason = Some(ctx.decision.reason);
            state.cycle_key = ctx.decision.cycle_key;
            state.resets_at = ctx.decision.resets_at;
            state.primary_account_scope = ctx.primary_account_scope;
            state.switched_windows = ctx.primary_windows;
            state.switched_at = Some(now_rfc3339);
            state.restored_at = None;
            state.suppressed_cycle_key = None;
            state.suppressed_resets_at = None;
            state.suppressed_until_turn_after = None;
            state.failed_cycle_key = None;
            state.failed_resets_at = None;
            state.failed_attempts = 0;
            state.failed_retry_after = None;
            state.last_error = None;
            state.switched_notified_cycle = None;
            state.switched_start_failed = false;
            state.recovered_notified_cycle = None;
            state.not_ready_notified_session = None;
            (state, ctx.decision.interrupted_event_id)
        }
        None => {
            let primary_scope = super::super::usage_limits::actor_account_scope(
                home,
                &group.group_id,
                current,
                primary_configured_runtime,
            );
            let primary_usage = cccc_core::usage_limits::read_effective(
                home,
                &group.group_id,
                &current.id,
                primary_configured_runtime,
                primary_scope.as_deref(),
                now,
            );
            let reached = fallback_auto::find_reached_quota(
                primary_configured_runtime,
                primary_usage.as_ref(),
                now,
            );
            let resets_at = reached
                .as_ref()
                .and_then(|item| item.latest_resets_at.clone());
            let cycle_key = match resets_at.as_deref() {
                Some(at) => format!("{}:reset:{at}", primary_configured_runtime.wire_name()),
                None if reached.is_some() => {
                    format!("{}:reached_unknown", primary_configured_runtime.wire_name())
                }
                None => String::new(),
            };
            let mut state = fallback_auto::for_actor(group, current)
                .unwrap_or_else(|| AutoSwitchState::for_new(current));
            state.trigger = Some(FallbackTrigger::Manual);
            state.reason = reached.as_ref().map(|_| FallbackReason::UsageLimit);
            state.cycle_key = cycle_key;
            state.resets_at = resets_at;
            state.primary_account_scope = primary_scope;
            state.switched_windows =
                fallback_auto::snapshot_windows(primary_configured_runtime, primary_usage.as_ref());
            state.switched_at = Some(now_rfc3339);
            state.restored_at = None;
            state.failed_cycle_key = None;
            state.failed_resets_at = None;
            state.failed_attempts = 0;
            state.failed_retry_after = None;
            state.last_error = None;
            state.switched_notified_cycle = None;
            state.switched_start_failed = false;
            state.recovered_notified_cycle = None;
            state.not_ready_notified_session = None;
            (state, None)
        }
    };

    let mut actor = current.clone();
    clear_managed_configuration(&mut actor);
    actor.profile_scope = fallback_scope.to_owned();
    actor
        .profile_owner
        .clone_from(&current.fallback_profile_owner);
    actor = actor_profile_runtime::link(home, &actor, &current.fallback_profile_id)?;
    actor.runtime.require_active()?;
    actor
        .runtime_mode
        .validate(actor.runtime)
        .map_err(OpError::invalid)?;
    actor.normalize_runtime_constraints();

    preflight_managed_start(home, group, &actor, start, false)?;
    actor.enabled = start;
    if !actor.runtime.is_web_model()
        && (actor.enabled || !actor.default_scope_key.trim().is_empty())
    {
        actor_runtime::working_directory(group, &actor)?;
    }
    actor.updated_at = utc_now();

    Ok(Plan {
        actor,
        attach_scope: None,
        source: None,
        clear_private_env: false,
        fallback_mutation: FallbackMutation::Stash(Box::new(stashed), auto_state),
        interrupted_event_id,
        claude_resume: None,
    })
}

fn plan_restore(
    home: &HomeLayout,
    request: &DaemonRequest,
    group: &GroupDoc,
    current: &Actor,
    stashed: &StashedPrimary,
    expected_profile_revision: Option<u64>,
    start: bool,
) -> Result<Plan, OpError> {
    let mut actor = current.clone();
    clear_managed_configuration(&mut actor);

    if !stashed.profile_id.is_empty() {
        let primary_scope = if stashed.profile_scope.is_empty() {
            "global"
        } else {
            stashed.profile_scope.as_str()
        };
        let profiles = ProfileStore::new(home.clone()).map_err(OpError::io)?;
        let Some(stored) = profiles
            .get_ref(&stashed.profile_id, primary_scope, &stashed.profile_owner)
            .map_err(OpError::io)?
        else {
            return Err(OpError::new(
                "fallback_primary_unavailable",
                "The primary Runtime Profile is no longer available",
            ));
        };
        super::super::profile_access::require_profile_ref_link(
            home,
            request,
            &stashed.profile_id,
            primary_scope,
            &stashed.profile_owner,
        )?;
        if let Some(expected) = expected_profile_revision
            && stored.get("revision").and_then(Value::as_u64) != Some(expected)
        {
            return Err(conflict(
                "The primary Profile changed after it was shown. Reload and try again.",
            ));
        }
        actor.profile_scope = primary_scope.to_owned();
        actor.profile_owner.clone_from(&stashed.profile_owner);
        actor =
            actor_profile_runtime::link(home, &actor, &stashed.profile_id).map_err(|error| {
                if error.code == "profile_not_found" {
                    OpError::new(
                        "fallback_primary_unavailable",
                        "The primary Runtime Profile is no longer available",
                    )
                } else {
                    error
                }
            })?;
        actor.runtime.require_active()?;
    } else {
        stashed.restore_custom_onto(&mut actor);
        actor.runtime.require_active()?;
    }

    actor
        .runtime_mode
        .validate(actor.runtime)
        .map_err(OpError::invalid)?;
    actor.normalize_runtime_constraints();

    // Respect manual restore before quota reset: suppress automatic re-switching
    // for the active quota cycle so the daemon does not fight the user's choice.
    // For reset-less cycles (such as billing_error), require the primary to
    // complete a turn before another automatic switch is allowed.
    let now = chrono::Utc::now();
    let existing = fallback_auto::for_actor(group, current);
    let primary_scope = super::super::usage_limits::actor_account_scope(
        home,
        &group.group_id,
        &actor,
        actor.runtime,
    );
    let primary_usage = primary_scope
        .as_deref()
        .and_then(|scope| cccc_core::usage_limits::read_account(home, scope));
    let active_from_usage =
        fallback_auto::evaluate_exhaustion(actor.runtime, primary_usage.as_ref(), None, now)
            .map(|decision| (decision.cycle_key, decision.resets_at));
    let active_from_state = existing.as_ref().and_then(|state| {
        (!state.cycle_key.is_empty()
            && !fallback_auto::is_primary_recovered(
                actor.runtime,
                state,
                primary_usage.as_ref(),
                now,
            ))
        .then(|| (state.cycle_key.clone(), state.resets_at.clone()))
    });
    let suppressed = active_from_usage.or(active_from_state);
    let need_turn_cooldown = existing.as_ref().is_some_and(|state| {
        state.reason == Some(FallbackReason::BillingError)
            || (state.trigger == Some(FallbackTrigger::Auto) && state.resets_at.is_none())
    });
    let next_auto_state = if suppressed.is_some() || need_turn_cooldown || start {
        let mut next = AutoSwitchState::for_new(current);
        if start {
            next.restored_at = Some(utc_now());
        }
        if let Some((cycle, resets_at)) = suppressed {
            next.suppressed_cycle_key = Some(cycle);
            next.suppressed_resets_at = resets_at;
        }
        if need_turn_cooldown {
            next.suppressed_until_turn_after = Some(utc_now());
        }
        Some(next)
    } else {
        None
    };

    // A custom primary resumes reading the member's untouched private env file.
    let stored_private = actor.profile_id.is_empty();
    preflight_managed_start(home, group, &actor, start, stored_private)?;
    actor.enabled = start;
    if !actor.runtime.is_web_model()
        && (actor.enabled || !actor.default_scope_key.trim().is_empty())
    {
        actor_runtime::working_directory(group, &actor)?;
    }
    actor.updated_at = utc_now();

    let claude_resume = if start
        && actor.runtime == ActorRuntime::Claude
        && !super::super::local_headless::supports(&actor)
    {
        stashed.claude_session.clone()
    } else {
        None
    };

    Ok(Plan {
        actor,
        attach_scope: None,
        source: None,
        clear_private_env: false,
        fallback_mutation: FallbackMutation::Restore(next_auto_state),
        interrupted_event_id: None,
        claude_resume,
    })
}

/// Captures the member's passively observed Claude PTY session when entering
/// fallback, verifying generation, working directory and Claude config dir.
fn capture_claude_pty_session(
    home: &HomeLayout,
    group: &GroupDoc,
    current: &Actor,
) -> Option<StashedClaudeSession> {
    if current.runtime != ActorRuntime::Claude || super::super::local_headless::supports(current) {
        return None;
    }
    let observed = claude_pty_session::read(home, &group.group_id, &current.id)?;
    let expected_generation = actors::generation_identity(current);
    if !observed.actor_generation.is_empty() && observed.actor_generation != expected_generation {
        return None;
    }
    let (cwd, config_dir) = actor_runtime::resolve_claude_pty_context(home, group, current)?;
    if claude_pty_session::normalize_path(&cwd)
        != claude_pty_session::normalize_path(std::path::Path::new(&observed.cwd))
    {
        return None;
    }
    if claude_pty_session::normalize_path(&config_dir)
        != claude_pty_session::normalize_path(std::path::Path::new(&observed.config_dir))
    {
        return None;
    }
    Some(StashedClaudeSession {
        session_id: observed.session_id,
        cwd: observed.cwd,
        config_dir: observed.config_dir,
        transcript_path: observed.transcript_path,
    })
}

fn preflight_managed_start(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    start: bool,
    stored_private: bool,
) -> Result<(), OpError> {
    if !start || !actor.external_session_id.is_empty() {
        return Ok(());
    }
    if let Ok(resolved) = actor_profile_runtime::resolve(home, actor)
        && resolved.runtime == actor.runtime
    {
        if matches!(
            resolved.runtime,
            cccc_contracts::ActorRuntime::Kilo | cccc_contracts::ActorRuntime::Claude
        ) {
            actor_runtime::validate_start_command(&resolved, "actor.start")?;
        }
        if let Some(conflict) =
            super::super::runtime_session::precheck(home, group, &resolved, stored_private)
        {
            return Err(conflict.switch_refusal());
        }
    }
    Ok(())
}

fn projected_actor(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> Value {
    let mut projected = actor.clone();
    projected.normalize_runtime_constraints();
    projected.role = actors::effective_role(group, &actor.id);
    let mut value = actor_runtime::actor_response(home, &group.group_id, &projected);
    actor_runtime::apply_fallback_projection(home, group, &projected, &mut value);
    value
}
