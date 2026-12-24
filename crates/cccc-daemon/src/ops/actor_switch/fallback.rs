//! Fallback Runtime Profile switch and primary restore (`actor_fallback_switch`).
//!
//! Reuses `actor_switch`'s fence, stop confirmation, handoff settlement, atomic
//! commit and completion pipeline while keeping the member's private env file
//! untouched (`clear_private_env = false`).
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, utc_now};
use cccc_core::claude_pty_session;
use cccc_core::fallback_primaries::{self, StashedClaudeSession, StashedPrimary};
use cccc_core::profiles::ProfileStore;
use cccc_core::{GroupDoc, HomeLayout, actors};
use serde_json::{Value, json};

use super::{
    FallbackMutation, Plan, StartKind, authorize, clear_managed_configuration, conflict,
    execute_plan, refuse_pending, respond_value, unsupported,
};
use crate::dispatch::{OpError, OpResult, object, required_arg, store};
use crate::ops::{actor_profile_runtime, actor_runtime};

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

    let group_store = store(home)?;
    refuse_pending(home, &group_id, &actor_id)?;
    let group = group_store.load(&group_id).map_err(OpError::not_found)?;
    let current = actors::find(&group, &actor_id)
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
    let started = matches!(executed.start.kind, StartKind::Started);
    let mut response = respond_value(
        &group_id,
        &actor_id,
        &executed.record,
        executed.completed.as_ref(),
        executed.start,
    );
    let updated_group = group_store.load(&group_id).unwrap_or(group);
    let updated_actor = actors::find(&updated_group, &actor_id)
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
        fallback_mutation: FallbackMutation::Stash(Box::new(stashed)),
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
        fallback_mutation: FallbackMutation::Restore,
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
    actor_runtime::apply_fallback_projection(group, &projected, &mut value);
    value
}
