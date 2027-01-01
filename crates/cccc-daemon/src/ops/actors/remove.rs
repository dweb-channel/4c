use super::*;

pub(super) fn remove(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let actor_id = required_arg(request, "actor_id")?;
    let group = store(home)?.load(&group_id).map_err(OpError::not_found)?;
    crate::ops::chet_members::require_user_to_remove(home, &group, request, &actor_id)?;
    authorize(home, &group, request, ActorAction::Remove, &actor_id)?;
    // Its switch audit must not be lost with the member, and its Retry,
    // not a removal that may still fail, completes and resumes it.
    crate::ops::actor_switch::refuse_pending(home, &group_id, &actor_id)?;
    // The Foreman is the first visible Actor: removing it hands the role on.
    let succession =
        (actors::effective_role(&group, &actor_id) == Some(ActorRole::Foreman)).then(|| {
            actors::visible(&group)
                .find(|actor| actor.id != actor_id)
                .map(|actor| actor.id.clone())
        });
    let index = group
        .actors
        .iter()
        .position(|actor| actor.id == actor_id)
        .ok_or_else(|| OpError::new("actor_not_found", "actor not found"))?;
    let original_actor = group.actors[index].clone();
    let runtime_was_running = crate::session_owner::read_scope(|| {
        actor_runtime::require_owner_observation(home, &group, &original_actor)?;
        Ok::<_, OpError>(actor_process_running(&group, &original_actor))
    })?;
    let _browser_work = actor_runtime::hold_browser_work(home, &group_id, &actor_id)?;
    let original_web_model_target = web_model_target(&group, &actor_id).cloned();
    let original_runtime_state = runtime_state(&group, &actor_id).cloned();
    let original_fallback_primary = fallback_primaries::for_actor(&group, &original_actor);
    let original_secrets = actor_secrets::values(home, &group_id, &actor_id)?;
    actor_delivery::shutdown_actor(&group_id, &actor_id);
    if let Err(error) = actor_runtime::apply(home, &group, &actor_id, "actor.stop") {
        actor_delivery::dispatch_group_unread(home, &group);
        return Err(error);
    }
    if let Err(error) =
        crate::ops::codex_voice_analyst::remove_claude_actor_settings(home, &group_id, &actor_id)
    {
        return Err(restart_after_failed_remove(
            home,
            &group,
            &original_actor,
            runtime_was_running,
            OpError::io(error),
        ));
    }
    if let Err(error) = store(home)?
        .mutate(&group_id, |doc| {
            actors::remove(doc, &actor_id)?;
            Ok(())
        })
        .map_err(OpError::invalid)
    {
        return Err(restart_after_failed_remove(
            home,
            &group,
            &original_actor,
            runtime_was_running,
            error,
        ));
    }
    let retired_connectors = match web_model_connectors::retire_actor(home, &group_id, &actor_id) {
        Ok(entries) => entries,
        Err(error) => {
            return Err(restore_removed_and_runtime(
                home,
                &group_id,
                crate::ops::actor_saga::RemovedActorSnapshot {
                    actor: original_actor,
                    index,
                    web_model_target: original_web_model_target,
                    runtime_state: original_runtime_state,
                    fallback_primary: original_fallback_primary,
                    connector_entries: Vec::new(),
                    secrets: original_secrets,
                },
                &group,
                runtime_was_running,
                OpError::io(error),
            ));
        }
    };
    let removal_snapshot = crate::ops::actor_saga::RemovedActorSnapshot {
        actor: original_actor,
        index,
        web_model_target: original_web_model_target,
        runtime_state: original_runtime_state,
        fallback_primary: original_fallback_primary,
        connector_entries: retired_connectors,
        secrets: original_secrets,
    };
    if let Err(error) = actor_secrets::remove(home, &group_id, &actor_id) {
        return Err(restore_removed_and_runtime(
            home,
            &group_id,
            removal_snapshot,
            &group,
            runtime_was_running,
            error,
        ));
    }
    let event = match append_event(
        home,
        &group_id,
        "actor.remove",
        request,
        json!({"actor_id": actor_id}),
    ) {
        Ok(event) => event,
        Err(error) => {
            return Err(restore_removed_and_runtime(
                home,
                &group_id,
                removal_snapshot,
                &group,
                runtime_was_running,
                error,
            ));
        }
    };
    if let Err(error) = crate::ops::local_headless::retry_confirmation(&group_id, &actor_id) {
        tracing::warn!(%error, %group_id, %actor_id, "removed Actor confirmation cleanup failed");
    }
    let _ = cccc_core::usage_limits::remove(home, &group_id, &actor_id);
    let _ = cccc_core::fallback_auto::remove_signal(home, &group_id, &actor_id);
    if let Some(successor) = succession
        && let Err(error) = append_event(
            home,
            &group_id,
            "group.foreman_change",
            request,
            json!({"from": actor_id, "to": successor}),
        )
    {
        // The removal is committed; a missing record is not worth undoing it.
        tracing::warn!(error = %error.message, %group_id, %actor_id, "foreman change not recorded");
    }
    if let Err(error) = remove_persisted_headless_state(home, &group_id, &actor_id) {
        tracing::warn!(%error, %group_id, %actor_id, "post-commit headless state cleanup failed");
    }
    if let Err(error) = cccc_core::owned_mcp::remove_binding_file(
        home,
        &group,
        &actor_id,
        &group.actors[index].created_at,
    ) {
        tracing::warn!(%error, %group_id, %actor_id, "post-commit MCP binding cleanup failed");
    }
    // Every runtime's saved conversation: no member resolves them any more.
    if let Err(error) = runtime_session::retire_all(home, &group_id, &actor_id) {
        tracing::warn!(%error, %group_id, %actor_id, "post-commit runtime session cleanup failed");
    }
    if let Err(error) = runtime_session::antigravity::remove(home, &group_id, &actor_id) {
        tracing::warn!(%error,%group_id,%actor_id,"post-commit ACP receipt cleanup failed");
    }
    if let Err(error) = runtime_session::native_acp::retire_all(home, &group_id, &actor_id) {
        tracing::warn!(%error,%group_id,%actor_id,"post-commit native ACP receipt cleanup failed");
    }
    if let Err(error) = cccc_core::claude_pty_session::remove(home, &group_id, &actor_id) {
        tracing::warn!(%error, %group_id, %actor_id, "post-commit Claude PTY session cleanup failed");
    }
    if let Err(error) = cccc_core::terminal_conversation::remove(home, &group_id, &actor_id)
        .and_then(|()| {
            cccc_core::terminal_conversation::set_replaced(home, &group_id, &actor_id, None)
        })
    {
        tracing::warn!(%error, %group_id, %actor_id, "post-commit terminal conversation cleanup failed");
    }
    if let Err(error) = cccc_core::chet_members::unlink(home, &group_id, &actor_id) {
        tracing::warn!(%error, %group_id, %actor_id, "post-commit Chet record cleanup failed");
    }
    let (closed, failed) =
        crate::ops::actor_retirement::settle(home, &group_id, &actor_id, &event.by);
    // Not with the removal itself: a removal that fails restores the member,
    // which still needs its records. A leftover record names no member and
    // has no effect.
    if (!runtime_switches::records(&group).is_empty()
        || !fallback_primaries::records(&group).is_empty()
        || !cccc_core::fallback_auto::records(&group).is_empty())
        && let Err(error) = store(home).and_then(|store| {
            store
                .mutate(&group_id, |doc| {
                    runtime_switches::prune(doc);
                    fallback_primaries::prune(doc);
                    cccc_core::fallback_auto::prune(doc);
                    Ok(())
                })
                .map_err(OpError::io)
        })
    {
        tracing::warn!(error = %error.message, %group_id, %actor_id, "post-commit switch record cleanup failed");
    }
    object(
        json!({"actor_id": actor_id, "event": event, "reply_cleanup": {"closed": closed, "failed": failed}}),
    )
}

fn restore_removed_and_runtime(
    home: &HomeLayout,
    group_id: &str,
    snapshot: crate::ops::actor_saga::RemovedActorSnapshot,
    original_group: &GroupDoc,
    runtime_was_running: bool,
    original: OpError,
) -> OpError {
    let actor_id = snapshot.actor.id.clone();
    let restored = crate::ops::actor_saga::restore_removed(home, group_id, snapshot, original);
    if restored.code == "rollback_failed" {
        return restored;
    }
    restart_after_failed_remove(
        home,
        original_group,
        original_group
            .actors
            .iter()
            .find(|actor| actor.id == actor_id)
            .expect("removed actor belongs to the original group"),
        runtime_was_running,
        restored,
    )
}

fn restart_after_failed_remove(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    runtime_was_running: bool,
    original: OpError,
) -> OpError {
    if !runtime_was_running {
        return original;
    }
    match actor_runtime::restore_runtime(home, group, &actor.id) {
        Ok(_) => {
            actor_delivery::dispatch_group_unread(home, group);
            original
        }
        Err(error) => OpError::new(
            "rollback_failed",
            format!(
                "{}; rollback failed to restart removed Actor: {}",
                original.message, error.message
            ),
        ),
    }
}

fn web_model_target<'a>(group: &'a GroupDoc, actor_id: &str) -> Option<&'a Value> {
    cccc_core::actors::web_model_browser_target(group, actor_id)
}

fn runtime_state<'a>(group: &'a GroupDoc, actor_id: &str) -> Option<&'a Value> {
    group
        .extra
        .get(RUNTIME_STATES_KEY)
        .and_then(Value::as_object)
        .and_then(|states| states.get(actor_id))
}

/// Drop the conversations saved for this member, so its next session is a new one.
pub(in crate::ops) fn forget_conversations(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> std::io::Result<()> {
    remove_persisted_headless_state(home, group_id, actor_id)?;
    runtime_session::retire_all(home, group_id, actor_id)?;
    runtime_session::antigravity::remove(home, group_id, actor_id)?;
    runtime_session::native_acp::retire_all(home, group_id, actor_id)
}

fn remove_persisted_headless_state(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> std::io::Result<()> {
    let path = home
        .groups_dir()
        .join(group_id)
        .join("state/runners/headless")
        .join(format!("{actor_id}.json"));
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Whether a runtime change leaves the Actor's Web Model route pointing at the
/// wrong provider or delivery kind.
pub(in crate::ops) fn web_model_route_changes(before: &Actor, after: &Actor) -> bool {
    before.runtime.web_model_provider() != after.runtime.web_model_provider()
        || (before.runtime != after.runtime
            && (before.runtime == ActorRuntime::ChatgptDots
                || after.runtime == ActorRuntime::ChatgptDots))
}
