use super::*;

pub(in crate::ops) fn lifecycle(
    home: &HomeLayout,
    request: &DaemonRequest,
    kind: &str,
) -> OpResult {
    lifecycle_leading(home, request, kind, None)
}

/// As [`lifecycle`]; `leading` is delivered ahead of the backlog a start
/// dispatches, as a runtime switch does with its handoff.
pub(in crate::ops) fn lifecycle_leading(
    home: &HomeLayout,
    request: &DaemonRequest,
    kind: &str,
    leading: Option<&Event>,
) -> OpResult {
    lifecycle_leading_with_claude_resume(home, request, kind, leading, None)
}

/// As [`lifecycle_leading`], additionally accepting a one-shot Claude PTY
/// session to `--resume` when restoring from fallback.
pub(in crate::ops) fn lifecycle_leading_with_claude_resume(
    home: &HomeLayout,
    request: &DaemonRequest,
    kind: &str,
    leading: Option<&Event>,
    claude_resume: Option<&fallback_primaries::StashedClaudeSession>,
) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let actor_id = required_arg(request, "actor_id")?;
    let _timing_span = tracing::info_span!(
        "actor_lifecycle", group_id = %group_id, actor_id = %actor_id, action = kind
    )
    .entered();
    let group = store(home)?.load(&group_id).map_err(OpError::not_found)?;
    let action = match kind {
        "actor.start" => ActorAction::Start,
        "actor.stop" => ActorAction::Stop,
        _ => ActorAction::Restart,
    };
    authorize(home, &group, request, action, &actor_id)?;
    if kind != "actor.stop" {
        // Stopping stays available; a start waits for the switch's retry.
        crate::ops::actor_switch::refuse_pending(home, &group_id, &actor_id)?;
    }
    let original_actor = group
        .actors
        .iter()
        .find(|actor| actor.id == actor_id)
        .cloned()
        .ok_or_else(|| OpError::new("actor_not_found", "actor not found"))?;
    if !original_actor.external_session_id.is_empty()
        && matches!(kind, "actor.restart" | "actor.new_session")
    {
        return Err(OpError::new(
            "external_session_owned",
            "Reset this session in its original runtime; CCCC only controls collaboration access",
        ));
    }
    if kind != "actor.stop" {
        actor_profile_runtime::configured_runtime(home, &original_actor)?.require_active()?;
        if kind == "actor.start"
            && let Some(retired) =
                actor_runtime::retirement(home, &group_id, &original_actor).map_err(OpError::io)?
        {
            return Err(retired.into());
        }
    }
    // The saved-conversation note before a start, to tell whether this start replaced it.
    let replaced_before = matches!(kind, "actor.start" | "actor.restart")
        .then(|| crate::ops::runtime_session::replaced_at(home, &group_id, &actor_id));
    let stop_target = if kind == "actor.stop" {
        crate::session_owner::running_target(home, &group_id, &original_actor)
            .map_err(OpError::io)?
    } else {
        None
    };
    let (runtime_was_running, orphaned_confirmation) = if stop_target.is_some() {
        (true, false)
    } else {
        crate::session_owner::read_scope(|| {
            // A request refused by the owner must leave delivery and resume state alone.
            actor_runtime::require_owner_observation(home, &group, &original_actor)?;
            // Only an explicit user Start may replace a confirmation PTY whose watcher was cancelled.
            let orphaned_confirmation = kind == "actor.start"
                && actor_runtime::user_confirmation_retry(request)
                && original_actor.external_session_id.is_empty()
                && crate::ops::local_headless::orphaned_confirmation(&group_id, &actor_id)
                    .map_err(OpError::io)?;
            // Leave Hermes's open setup and typed input alone.
            let setup_open = kind == "actor.start"
                && actor_runtime::hermes_setup_open(home, &group_id, &original_actor)?;
            let running = (actor_process_running(&group, &original_actor)
                && !orphaned_confirmation)
                || setup_open;
            Ok::<_, OpError>((running, orphaned_confirmation))
        })?
    };
    let replacing_running =
        runtime_was_running && matches!(kind, "actor.restart" | "actor.new_session");
    let effective = if original_actor.external_session_id.is_empty()
        && matches!(kind, "actor.start" | "actor.restart" | "actor.new_session")
    {
        Some(actor_profile_runtime::resolve(home, &original_actor)?)
    } else {
        None
    };
    if let Some(actor) = effective.as_ref()
        && (kind != "actor.start" || !runtime_was_running)
    {
        actor_runtime::validate_start_command(actor, kind)?;
        // A change the saved conversation cannot take is refused before the
        // running member stops and before its delivery or resume state moves.
        if kind != "actor.new_session"
            && let Some(conflict) =
                crate::ops::runtime_session::precheck_and_note(home, &group, actor)
        {
            return Err(conflict.refusal());
        }
    }
    if replacing_running
        && effective
            .as_ref()
            .is_some_and(|actor| actor.runtime == ActorRuntime::Deepseek)
    {
        crate::ops::deepseek_runtime::check_replacement(home, &group, &original_actor)?;
    }
    let retry_runtime = effective
        .filter(|actor| {
            kind != "actor.new_session"
                && (actor.runtime != ActorRuntime::Grok || actor.runtime_mode == RuntimeMode::Acp)
        })
        .map(|actor| actor.runtime);
    let retry_claude_trust = retry_runtime == Some(cccc_contracts::ActorRuntime::Claude)
        && !crate::ops::local_headless::running(&group_id, &actor_id)
        && crate::ops::local_headless::waiting_for_workspace_trust(&group_id, &actor_id)
            .map_err(OpError::io)?;
    let runtime_session_snapshot = if kind == "actor.new_session" {
        Some(runtime_session::snapshot(home, &group_id, &actor_id).map_err(OpError::io)?)
    } else {
        None
    };
    if kind != "actor.start" || !runtime_was_running || retry_claude_trust {
        let reason = delivery_shutdown_reason(home, &group_id, &original_actor, kind)?;
        crate::ops::codex_voice_analyst::lifecycle_timing::run_sync(
            "actor.delivery_shutdown",
            || {
                actor_delivery::shutdown_actor_for(&group_id, &actor_id, reason);
                Ok(())
            },
        )
        .map_err(OpError::io)?;
    }
    let retried_claude_resume = if let Some(runtime) = retry_runtime
        .filter(|_| kind == "actor.restart" || !runtime_was_running || retry_claude_trust)
    {
        if runtime == cccc_contracts::ActorRuntime::Claude {
            runtime_session::retry_failed_claude_resume(home, &group_id, &actor_id)
                .map_err(OpError::io)?
        } else {
            runtime_session::resume_failure::retry(home, &group_id, &actor_id, runtime)
                .map_err(OpError::io)?;
            false
        }
    } else {
        false
    };
    let enabled = kind != "actor.stop";
    // An old trust terminal is not a resumed managed session. An explicit retry
    // must retire that attachment before retrying the same durable conversation.
    let apply_kind = if kind == "actor.start"
        && (orphaned_confirmation || (retry_claude_trust && retried_claude_resume))
    {
        "actor.restart"
    } else {
        kind
    };
    // Preparation can fail without replacing the current confirmation terminal.
    // Retire its owner only once the snapshot and retry gates are ready to proceed.
    if actor_runtime::user_confirmation_retry(request)
        && (matches!(kind, "actor.restart" | "actor.new_session")
            || (kind == "actor.start" && !runtime_was_running))
    {
        crate::ops::local_headless::retry_confirmation(&group_id, &actor_id)
            .map_err(OpError::io)?;
    }
    let status = match actor_runtime::apply_with_stop_target_and_claude_resume(
        home,
        &group,
        &actor_id,
        apply_kind,
        stop_target.as_ref(),
        claude_resume,
    ) {
        Ok(status) => status,
        Err(error) => {
            // A failed teardown has not launched a replacement. Do not turn
            // this error into a second stop/start attempt during rollback.
            let effect = if stop_target.is_some()
                || error.details.get("lifecycle_stage").and_then(Value::as_str) == Some("stop")
            {
                ActorLifecycleEffect::None
            } else {
                lifecycle_effect(
                    kind,
                    runtime_was_running,
                    observe_actor_process_running(home, &group, &original_actor).ok(),
                )
            };
            return Err(rollback_actor_lifecycle(
                home,
                &group,
                &original_actor,
                runtime_session_snapshot.as_ref(),
                effect,
                error,
            ));
        }
    };
    let effect = if stop_target.is_some() {
        ActorLifecycleEffect::Stopped
    } else {
        lifecycle_effect(
            kind,
            runtime_was_running,
            observe_actor_process_running(home, &group, &original_actor).ok(),
        )
    };
    let persisted = if let Some(target) = &stop_target {
        actor_runtime::persist_target_stop(home, &group, &actor_id, target)
    } else {
        actor_runtime::persist_lifecycle(home, &group, &actor_id, enabled, status.as_ref())
    };
    let actor = match persisted {
        Ok(actor) => actor,
        Err(error) => {
            return Err(rollback_actor_lifecycle(
                home,
                &group,
                &original_actor,
                runtime_session_snapshot.as_ref(),
                effect,
                error,
            ));
        }
    };
    let event = match append_event(
        home,
        &group_id,
        kind,
        request,
        json!({"actor_id": actor_id, "runner": actor.runner}),
    ) {
        Ok(event) => event,
        Err(error) => {
            return Err(rollback_actor_lifecycle(
                home,
                &group,
                &original_actor,
                runtime_session_snapshot.as_ref(),
                effect,
                error,
            ));
        }
    };
    if enabled {
        match GroupStore::new(home.clone()).and_then(|store| store.load(&group_id)) {
            Ok(current_group) => {
                // A member that pulls claims it with the backlog, in ledger order.
                if let Some(leading) = leading
                    && let Some(actor) = actors::find(&current_group, &actor_id)
                    && actor_delivery::receives_push(&current_group, actor)
                {
                    actor_delivery::dispatch_to(
                        home,
                        &current_group,
                        leading,
                        std::slice::from_ref(actor),
                        false,
                    );
                }
                actor_delivery::dispatch_unread(home, &current_group, &actor_id);
            }
            Err(error) => tracing::warn!(
                %error,
                %group_id,
                %actor_id,
                "failed to reload actor inbox after activation"
            ),
        }
    }
    let actor = if stop_target.is_some() {
        let mut value = json!(actor);
        crate::ops::actor_secrets::redact_public_env(&mut value);
        value["runtime_confirmation_required"] = json!(false);
        value["runtime_confirmation_paused"] = json!(false);
        value["runtime_confirmation_pause_reason"] = Value::Null;
        value
    } else {
        actor_runtime::actor_response(home, &group_id, &actor)
    };
    let mut response = json!({"runtime_confirmation_required":actor["runtime_confirmation_required"],
        "actor": actor, "event": event, "runtime": status});
    if let Some(replaced) = replaced_before.as_ref().and_then(|before| {
        crate::ops::runtime_session::replaced_since(home, &group_id, &actor_id, before)
    }) {
        response["runtime_session_replaced"] = replaced;
    }
    object(response)
}

/// A restart replaces the session. Its unconfirmed work must not be replayed.
pub(in crate::ops) fn delivery_shutdown_reason(
    _home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
    kind: &str,
) -> Result<actor_delivery::ShutdownReason, OpError> {
    if kind == "actor.start" && actor_runtime::startup_input_paused(group_id, &actor.id) {
        // This Start replaces the terminal that closed before receiving input.
        // Keep a claimed Mail retryable when the old worker proved no submission.
        return Ok(actor_delivery::ShutdownReason::Replace);
    }
    if !matches!(kind, "actor.restart" | "actor.new_session") {
        return Ok(actor_delivery::ShutdownReason::Stop);
    }
    Ok(actor_delivery::ShutdownReason::Replace)
}

#[derive(Clone, Copy)]
enum ActorLifecycleEffect {
    None,
    Started,
    Stopped,
    Replaced,
}

fn lifecycle_effect(
    kind: &str,
    was_running: bool,
    is_running: Option<bool>,
) -> ActorLifecycleEffect {
    match (kind, was_running, is_running) {
        ("actor.stop", true, Some(false)) => ActorLifecycleEffect::Stopped,
        ("actor.start", false, Some(true)) => ActorLifecycleEffect::Started,
        ("actor.restart" | "actor.new_session", true, Some(true)) => ActorLifecycleEffect::Replaced,
        ("actor.restart" | "actor.new_session", true, Some(false)) => ActorLifecycleEffect::Stopped,
        ("actor.restart" | "actor.new_session", false, Some(true)) => ActorLifecycleEffect::Started,
        _ => ActorLifecycleEffect::None,
    }
}

#[test]
fn rollback_distinguishes_an_unobservable_actor_from_a_stopped_actor() {
    for kind in ["actor.stop", "actor.restart", "actor.new_session"] {
        assert!(matches!(
            lifecycle_effect(kind, true, None),
            ActorLifecycleEffect::None
        ));
        assert!(matches!(
            lifecycle_effect(kind, true, Some(false)),
            ActorLifecycleEffect::Stopped
        ));
    }
}

fn rollback_actor_lifecycle(
    home: &HomeLayout,
    original_group: &GroupDoc,
    original_actor: &Actor,
    runtime_session_snapshot: Option<&Option<serde_json::Map<String, Value>>>,
    effect: ActorLifecycleEffect,
    mut original: OpError,
) -> OpError {
    let mut failures = Vec::new();
    if matches!(
        effect,
        ActorLifecycleEffect::Started | ActorLifecycleEffect::Replaced
    ) {
        actor_delivery::shutdown_actor(&original_group.group_id, &original_actor.id);
        if let Err(error) =
            actor_runtime::apply(home, original_group, &original_actor.id, "actor.stop")
        {
            failures.push(format!("stop replacement runtime: {}", error.message));
        }
    }
    if let Some(snapshot) = runtime_session_snapshot
        && let Err(error) = runtime_session::restore_snapshot(
            home,
            &original_group.group_id,
            &original_actor.id,
            snapshot.as_ref(),
        )
    {
        failures.push(format!("restore runtime session: {error}"));
    }
    match store(home).and_then(|store| {
        store
            .mutate(&original_group.group_id, |doc| {
                let index = doc
                    .actors
                    .iter()
                    .position(|actor| actor.id == original_actor.id)
                    .ok_or_else(|| std::io::Error::other("actor not found during rollback"))?;
                doc.actors[index] = original_actor.clone();
                doc.running = original_group.running;
                doc.state = original_group.state;
                Ok(())
            })
            .map_err(OpError::io)
    }) {
        Ok(()) => {}
        Err(error) => failures.push(format!("restore actor state: {}", error.message)),
    }
    if matches!(
        effect,
        ActorLifecycleEffect::Stopped | ActorLifecycleEffect::Replaced
    ) && let Err(error) =
        actor_runtime::restore_runtime(home, original_group, &original_actor.id)
    {
        if restore_refused_like_start(&original, &error, failures.is_empty()) {
            // The old session is stopped, and the caller still needs the
            // actionable typed error.
            original
                .details
                .insert("previous_runtime_stopped".into(), json!(true));
        } else {
            failures.push(format!("restore previous runtime: {}", error.message));
        }
    }
    if original_actor.enabled && original_group.running {
        actor_delivery::dispatch_unread(home, original_group, &original_actor.id);
    }
    if failures.is_empty() {
        original
    } else {
        OpError::new(
            "rollback_failed",
            format!(
                "{}; rollback failed: {}",
                original.message,
                failures.join("; ")
            ),
        )
    }
}

/// Whether restoring the stopped session was refused like its replacement:
/// both blocked on the same sign-in, or, with the rest of the rollback done,
/// both refused by the saved conversation for the same change that only a
/// launch could find.
pub(super) fn restore_refused_like_start(
    original: &OpError,
    restore: &OpError,
    rolled_back: bool,
) -> bool {
    if restore.code != original.code {
        return false;
    }
    if crate::ops::codex_voice_analyst::AcpAuthenticationRequired::from_code(&original.code)
        .is_some()
    {
        return true;
    }
    rolled_back
        && original.code == runtime_session::decision::Conflict::CODE
        && original.details.get("reason").is_some()
        && restore.details.get("reason") == original.details.get("reason")
}
