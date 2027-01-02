use super::*;

pub(super) fn update(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let actor_id = required_arg(request, "actor_id")?;
    let group = store(home)?.load(&group_id).map_err(OpError::not_found)?;
    authorize(home, &group, request, ActorAction::Update, &actor_id)?;
    crate::ops::actor_switch::refuse_pending(home, &group_id, &actor_id)?;
    let profile_id = string_arg(request, "profile_id").unwrap_or_default();
    let profile_action = string_arg(request, "profile_action").unwrap_or_default();
    let has_profile_id_arg = request.args.contains_key("profile_id")
        || request
            .args
            .get("patch")
            .and_then(Value::as_object)
            .is_some_and(|obj| obj.contains_key("profile_id"));
    if !profile_id.is_empty() && !profile_action.is_empty() {
        return Err(OpError::new(
            "invalid_args",
            "profile_id and profile_action are mutually exclusive",
        ));
    }
    if !profile_action.is_empty() && profile_action != "convert_to_custom" {
        return Err(OpError::new("invalid_args", "invalid profile_action"));
    }
    let mut patch = request
        .args
        .get("patch")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| {
            request
                .args
                .iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "group_id"
                            | "actor_id"
                            | "by"
                            | "by_group_id"
                            | "caller_id"
                            | "is_admin"
                            | "allowed_groups"
                            | "profile_id"
                            | "profile_action"
                    )
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        });
    // These fields select the operation or carry port-bound authority; they are
    // never Actor state, including when a caller supplies an explicit patch.
    for key in [
        "group_id",
        "actor_id",
        "by",
        "by_group_id",
        "caller_id",
        "is_admin",
        "allowed_groups",
        "profile_id",
        "profile_action",
    ] {
        patch.remove(key);
    }
    let apply_live = [
        patch.remove("apply_live"),
        request.args.get("apply_live").cloned(),
    ]
    .into_iter()
    .flatten()
    .any(|value| value == true);
    // A quick switch asks us to check the proposed launch before saving it.
    // Ordinary edits may intentionally stage settings for a later start.
    let discard_current_work = patch
        .remove("discard_current_work")
        .or_else(|| request.args.get("discard_current_work").cloned())
        .map(|value| {
            value.as_bool().ok_or_else(|| {
                OpError::new("invalid_args", "discard_current_work must be a boolean")
            })
        })
        .transpose()?;
    if patch.remove("runner").is_some() {
        return Err(OpError::new(
            "unsupported_field",
            "runner is derived from the Runtime and cannot be selected",
        ));
    }
    patch.remove("runtime_state_source");
    patch.remove("runtime_confirmation_required");
    patch.remove("runtime_confirmation_paused");
    patch.remove("runtime_confirmation_pause_reason");
    patch.remove("fallback_active");
    patch.remove("primary_runtime");
    patch.remove("fallback_trigger");
    patch.remove("fallback_reason");
    patch.remove("fallback_resets_at");
    patch.remove("fallback_primary_recovered");
    patch.remove("fallback_switching");
    patch.remove("fallback_auto_error");
    patch.remove(actor_runtime::AUTOMATIC_LIFECYCLE);
    if let Some(value) = patch.get("default_scope_key") {
        let reference = value
            .as_str()
            .ok_or_else(|| OpError::new("invalid_args", "default_scope_key must be a string"))?;
        patch.insert(
            "default_scope_key".into(),
            Value::String(normalize_default_scope_key(&group, reference)?),
        );
    }
    let current = group
        .actors
        .iter()
        .find(|actor| actor.id == actor_id)
        .ok_or_else(|| OpError::new("actor_not_found", "actor not found"))?;
    if let Some(title) = patch.get("title").and_then(Value::as_str)
        && cccc_core::chet_members::find(home, &group_id, current)
            .map_err(OpError::io)?
            .is_some()
    {
        crate::ops::chet_members::require_free_name(title)?;
    }
    // Accept an echoed classification without recording a visibility edit.
    if patch
        .remove("internal_kind")
        .is_some_and(|value| value != json!(current.internal_kind))
    {
        return Err(OpError::new(
            "unsupported_field",
            "The internal_kind of an existing Group member cannot be changed",
        ));
    }
    let original_actor = current.clone();
    // Check active-fallback lock first so callers see `fallback_active` instead
    // of misleading linked-readonly or same-runtime errors.
    if fallback_primaries::is_active(&group, current) {
        let touches_locked = has_profile_id_arg
            || !profile_action.is_empty()
            || patch
                .keys()
                .any(|key| FALLBACK_ACTIVE_LOCKED_FIELDS.contains(&key.as_str()));
        if touches_locked {
            return Err(OpError::new(
                "fallback_active",
                "Switch back to the primary configuration before editing runtime, Profile, or fallback settings",
            ));
        }
    }
    // Reset scope/owner when clearing `fallback_profile_id` to avoid stale ownership fields.
    if let Some(raw_fallback_id) = patch.get("fallback_profile_id").and_then(Value::as_str) {
        let trimmed = raw_fallback_id.trim().to_owned();
        if trimmed.is_empty() {
            patch.insert("fallback_profile_id".into(), Value::String(String::new()));
            patch.insert(
                "fallback_profile_scope".into(),
                Value::String("global".into()),
            );
            patch.insert(
                "fallback_profile_owner".into(),
                Value::String(String::new()),
            );
        } else {
            patch.insert("fallback_profile_id".into(), Value::String(trimmed));
            if patch
                .get("fallback_profile_scope")
                .and_then(Value::as_str)
                .is_some_and(|scope| scope.trim().is_empty())
            {
                patch.insert(
                    "fallback_profile_scope".into(),
                    Value::String("global".into()),
                );
            }
        }
    }
    let profile_reference_patched = !current.profile_id.is_empty()
        && (patch.contains_key("profile_scope") || patch.contains_key("profile_owner"));
    if !current.external_session_id.is_empty()
        && (!profile_id.is_empty()
            || !profile_action.is_empty()
            || patch
                .get("fallback_profile_id")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty()))
    {
        return Err(OpError::new(
            "external_session_owned",
            "Native runtime configuration belongs to the original session",
        ));
    }
    if actor_profile_runtime::rejects_linked_patch(current, &patch) {
        return Err(OpError::new(
            "actor_profile_linked_readonly",
            "linked actor runtime fields are read-only; convert to custom first",
        ));
    }
    // A switch off a retired runtime never inherits its provider command.
    if current.runtime.is_retired()
        && !patch.contains_key("command")
        && patch
            .get("runtime")
            .and_then(|runtime| serde_json::from_value::<ActorRuntime>(runtime.clone()).ok())
            .is_some_and(|runtime| !runtime.is_retired())
    {
        patch.insert("command".into(), json!([]));
    }
    let mut preview_group = group.clone();
    let patched_preview =
        actors::update(&mut preview_group, &actor_id, &patch).map_err(OpError::invalid)?;
    let mut final_preview = if !profile_id.is_empty() {
        let mut linked = patched_preview.clone();
        linked.profile_id.clone_from(&profile_id);
        crate::ops::profile_access::require_actor_link(home, request, &linked)?;
        actor_profile_runtime::link(home, &patched_preview, &profile_id)?
    } else if profile_action == "convert_to_custom" {
        crate::ops::profile_access::require_actor_link(home, request, &patched_preview)?;
        let mut resolved = actor_profile_runtime::resolve(home, &patched_preview)?;
        resolved.env.clear();
        resolved.profile_id.clear();
        resolved.profile_scope = "global".into();
        resolved.profile_owner.clear();
        resolved.profile_revision_applied = 0;
        resolved
    } else if profile_reference_patched {
        crate::ops::profile_access::require_actor_link(home, request, &patched_preview)?;
        patched_preview
    } else {
        patched_preview
    };
    final_preview.role = None;
    final_preview.normalize_runtime_constraints();
    if let Some(discard) = discard_current_work {
        if !apply_live
            || patch.len() != 1
            || !patch.contains_key("command")
            || has_profile_id_arg
            || !profile_action.is_empty()
        {
            return Err(OpError::new(
                "invalid_args",
                "discard_current_work requires a command-only live model update",
            ));
        }
        // Do not record a refusal for the member's *saved* command: this
        // draft is still in the picker and may never be accepted.
        if let Some(conflict) = runtime_session::precheck(home, &group, &final_preview, true) {
            return Err(conflict.refusal());
        }
        if !discard && model_switch_would_interrupt(home, &group, current)? {
            return Err(model_switch_busy());
        }
    }
    let configured_runtime = if profile_reference_patched && profile_id.is_empty() {
        actor_profile_runtime::configured_runtime(home, &final_preview)?
    } else {
        actor_profile_runtime::configured_runtime(home, &final_preview)
            .unwrap_or(final_preview.runtime)
    };
    normalize_fallback_fields(&mut final_preview);
    let fallback_changed = final_preview.fallback_profile_id != original_actor.fallback_profile_id
        || final_preview.fallback_profile_scope != original_actor.fallback_profile_scope
        || final_preview.fallback_profile_owner != original_actor.fallback_profile_owner;
    let primary_changed = final_preview.runtime != original_actor.runtime
        || final_preview.acp_plugin_id != original_actor.acp_plugin_id
        || final_preview.profile_id != original_actor.profile_id
        || final_preview.profile_scope != original_actor.profile_scope
        || final_preview.profile_owner != original_actor.profile_owner;
    if fallback_changed || (primary_changed && final_preview.has_fallback_profile()) {
        validate_fallback_binding(home, request, &mut final_preview, configured_runtime)?;
    }
    let mut enabled_patched = patch.contains_key("enabled");
    if let Err(retired) = configured_runtime.require_active() {
        let profile_changed = final_preview.profile_id != original_actor.profile_id
            || final_preview.profile_scope != original_actor.profile_scope
            || final_preview.profile_owner != original_actor.profile_owner;
        // The existing detach flow copies the current Runtime before the user
        // changes it. A different link or a newly selected Runtime is a new choice.
        let detaching_current = profile_action == "convert_to_custom"
            && actor_profile_runtime::configured_runtime(home, &original_actor)
                .is_ok_and(|runtime| runtime == configured_runtime);
        if (!detaching_current
            && (profile_changed
                || (final_preview.profile_id.is_empty()
                    && final_preview.runtime != original_actor.runtime)))
            || (final_preview.enabled && !original_actor.enabled)
        {
            return Err(retired.into());
        }
        // Echoing Enabled must not turn a metadata update into a start.
        enabled_patched &= !final_preview.enabled;
    }
    // Saving Enabled can stop or start a runtime. Verify its owner before
    // changing the saved member or shutting down any delivery work.
    let was_running = if enabled_patched {
        observe_actor_process_running(home, &group, &original_actor)?
    } else {
        false
    };
    // A Web Model's route is its authority, so saving a new one ends it. A turn
    // that route still carries is settled by a runtime switch, not by a save.
    let route_changes = web_model_route_changes(&original_actor, &final_preview);
    let _browser_work = route_changes
        .then(|| actor_runtime::hold_browser_work(home, &group_id, &actor_id))
        .transpose()?;
    if route_changes
        && crate::ops::runtime_state::actor_state(home, &group_id, &actor_id)?["active_turn_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    {
        return Err(OpError::new(
            "delivery_unresolved",
            "This member has an unfinished turn. Wait for it to finish, or switch its runtime.",
        ));
    }
    let original_secrets = if profile_action == "convert_to_custom" {
        Some(actor_secrets::values(home, &group_id, &actor_id)?)
    } else {
        None
    };
    let converted_secrets = if profile_action == "convert_to_custom" {
        Some(actor_secrets::effective_values(home, &group_id, current)?)
    } else {
        None
    };
    let enabling_native = enabled_patched
        && !original_actor.enabled
        && final_preview.enabled
        && !final_preview.external_session_id.is_empty();
    // Saving only Enabled leaves Hermes's open setup, and the user's input, alone.
    let setup_open = patch.len() == 1
        && patch.get("enabled").and_then(Value::as_bool) == Some(true)
        && profile_id.is_empty()
        && profile_action.is_empty()
        && !was_running
        && actor_runtime::hermes_setup_open(home, &group_id, &original_actor)?;
    let actor = store(home)?
        .mutate(&group_id, |doc| {
            let patched = actors::update(doc, &actor_id, &patch)?;
            let mut final_actor = if !profile_id.is_empty() {
                actor_profile_runtime::link(home, &patched, &profile_id)
                    .map_err(|error| std::io::Error::other(error.message))?
            } else if profile_action == "convert_to_custom" {
                let mut resolved = actor_profile_runtime::resolve(home, &patched)
                    .map_err(|error| std::io::Error::other(error.message))?;
                resolved.env.clear();
                resolved.profile_id.clear();
                resolved.profile_scope = "global".into();
                resolved.profile_owner.clear();
                resolved.profile_revision_applied = 0;
                resolved
            } else {
                patched
            };
            final_actor.role = None;
            normalize_fallback_fields(&mut final_actor);
            final_actor.normalize_runtime_constraints();
            let index = doc
                .actors
                .iter()
                .position(|actor| actor.id == actor_id)
                .ok_or_else(|| std::io::Error::other("actor not found"))?;
            doc.actors[index] = final_actor.clone();
            if fallback_changed || primary_changed {
                cccc_core::fallback_auto::remove(doc, &actor_id);
            }
            if enabled_patched && !final_actor.enabled {
                doc.running = doc.running && doc.actors.iter().any(|actor| actor.enabled);
            } else if enabling_native
                && matches!(
                    doc.state,
                    cccc_contracts::GroupState::Active | cccc_contracts::GroupState::Idle
                )
            {
                // Native access needs no provider launch, but must survive
                // daemon restart just like an explicit Actor Start.
                doc.running = true;
            }
            Ok(final_actor)
        })
        .map_err(OpError::invalid)?;
    if let Some(secrets) = converted_secrets
        && let Err(error) = actor_secrets::replace(home, &group_id, &actor_id, secrets)
    {
        return Err(rollback_actor_update(
            home,
            &group,
            &original_actor,
            original_secrets.as_ref(),
            None,
            ActorUpdateEffect::None,
            error,
        ));
    }
    let updated_group =
        match store(home).and_then(|store| store.load(&group_id).map_err(OpError::io)) {
            Ok(group) => group,
            Err(error) => {
                return Err(rollback_actor_update(
                    home,
                    &group,
                    &original_actor,
                    original_secrets.as_ref(),
                    None,
                    ActorUpdateEffect::None,
                    error,
                ));
            }
        };
    if enabled_patched
        && actor.enabled
        && !was_running
        && !setup_open
        && actor_runtime::user_confirmation_retry(request)
        && !actor_runtime::start_refused(home, &updated_group, &actor)
    {
        crate::ops::local_headless::retry_confirmation(&group_id, &actor_id)
            .map_err(OpError::io)?;
    }
    let mut effect = ActorUpdateEffect::None;
    let live = apply_live.then(|| switch_model_live(home, &group_id, &original_actor, &actor));
    let refusal = match &live {
        Some(LiveSwitch::Rejected { message }) => {
            Some(OpError::new("model_rejected", message.clone()))
        }
        // A turn can start between the initial observation and the owner
        // handling the switch. Roll back before appending actor.update.
        Some(LiveSwitch::NeedsRestart { reason })
            if reason == "busy" && discard_current_work == Some(false) =>
        {
            Some(model_switch_busy())
        }
        _ => None,
    };
    if let Some(error) = refusal {
        return Err(rollback_actor_update(
            home,
            &group,
            &original_actor,
            original_secrets.as_ref(),
            None,
            ActorUpdateEffect::None,
            error,
        ));
    }
    if enabled_patched && !actor.enabled {
        actor_delivery::shutdown_actor(&group_id, &actor_id);
        if let Err(error) = actor_runtime::apply(home, &group, &actor_id, "actor.stop") {
            let effect = if was_running
                && observe_actor_process_running(home, &group, &original_actor)
                    .is_ok_and(|running| !running)
            {
                ActorUpdateEffect::Stopped
            } else {
                ActorUpdateEffect::None
            };
            return Err(rollback_actor_update(
                home,
                &group,
                &original_actor,
                original_secrets.as_ref(),
                Some(&updated_group),
                effect,
                error,
            ));
        }
        if was_running {
            effect = ActorUpdateEffect::Stopped;
        }
    } else if enabled_patched
        && actor.enabled
        && updated_group.running
        && matches!(
            group.state,
            cccc_contracts::GroupState::Active | cccc_contracts::GroupState::Idle
        )
    {
        if let Err(error) = actor_runtime::apply(home, &updated_group, &actor_id, "actor.start") {
            let effect = if !was_running
                && observe_actor_process_running(home, &updated_group, &actor)
                    .is_ok_and(|running| running)
            {
                ActorUpdateEffect::Started
            } else {
                ActorUpdateEffect::None
            };
            return Err(rollback_actor_update(
                home,
                &group,
                &original_actor,
                original_secrets.as_ref(),
                Some(&updated_group),
                effect,
                error,
            ));
        }
        if !was_running && !setup_open {
            effect = ActorUpdateEffect::Started;
        }
    }
    let retired_routes = if route_changes {
        match web_model_connectors::retire_actor(home, &group_id, &actor_id) {
            Ok(routes) => routes,
            Err(error) => {
                return Err(rollback_actor_update(
                    home,
                    &group,
                    &original_actor,
                    original_secrets.as_ref(),
                    Some(&updated_group),
                    effect,
                    OpError::io(error),
                ));
            }
        }
    } else {
        Vec::new()
    };
    let event = match append_event(
        home,
        &group_id,
        "actor.update",
        request,
        json!({"actor_id": actor_id, "patch": patch}),
    ) {
        Ok(event) => event,
        Err(mut error) => {
            if let Err(restore_error) = web_model_connectors::restore(home, &retired_routes) {
                error
                    .message
                    .push_str(&format!("; route rollback failed: {restore_error}"));
            }
            return Err(rollback_actor_update(
                home,
                &group,
                &original_actor,
                original_secrets.as_ref(),
                Some(&updated_group),
                effect,
                error,
            ));
        }
    };
    if original_actor.runtime != actor.runtime
        || original_actor.acp_plugin_id != actor.acp_plugin_id
        || original_actor.profile_id != actor.profile_id
    {
        let _ = cccc_core::usage_limits::remove(home, &group_id, &actor_id);
        let _ = cccc_core::fallback_auto::remove_signal(home, &group_id, &actor_id);
    }
    if original_actor.runtime != actor.runtime
        || original_actor.acp_plugin_id != actor.acp_plugin_id
    {
        let _ = runtime_session::native_acp::retire_all(home, &group_id, &actor_id);
    }
    if original_actor.default_scope_key != actor.default_scope_key
        && actor.enabled
        && actor.runtime.is_web_model()
        && updated_group.running
    {
        // A Web conversation can read the newly selected workspace in its
        // current turn, before any further message reaches the Actor.
        crate::ops::runtime_state::record_web_instruction_baseline(home, &updated_group, &actor);
    }
    if enabling_native {
        actor_delivery::dispatch_unread(home, &updated_group, &actor_id);
    }
    let mut actor_json = actor_runtime::actor_response(home, &group_id, &actor);
    actor_runtime::apply_fallback_projection(home, &updated_group, &actor, &mut actor_json);
    let mut result = json!({"runtime_confirmation_required":actor_json["runtime_confirmation_required"],
        "actor": actor_json, "event": event});
    match live {
        Some(LiveSwitch::Applied { settings }) => {
            result["applied_live"] = json!(true);
            result["actor"]["effective_model"] = json!(settings.model);
            result["actor"]["effective_effort"] = json!(settings.effort);
        }
        Some(LiveSwitch::NeedsRestart { reason }) => {
            result["applied_live"] = json!(false);
            result["live_reason"] = json!(reason);
        }
        Some(LiveSwitch::Rejected { .. }) | None => {}
    }
    object(result)
}

fn model_switch_would_interrupt(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Result<bool, OpError> {
    crate::session_owner::read_scope(|| {
        actor_runtime::require_owner_observation(home, group, actor)?;
        if let Some(state) =
            crate::ops::local_headless::structured_state(&group.group_id, &actor.id)
        {
            return Ok(state["working"] == true);
        }
        // A terminal may be busy even without a managed session.
        Ok(actor_process_running(group, actor)
            && crate::ops::working_state::runtime_actor_fields(home, actor, group, true)
                .get("effective_working_state")
                .is_some_and(|state| state == "working"))
    })
}

fn model_switch_busy() -> OpError {
    OpError::new(
        "actor_model_busy",
        "The member is working. Confirm before interrupting its turn.",
    )
}

/// Move a running member to the model just saved. A restart can apply
/// accepted settings when the provider does not support a live change.
fn switch_model_live(
    home: &HomeLayout,
    group_id: &str,
    before: &Actor,
    after: &Actor,
) -> LiveSwitch {
    let mut same_launch = after.clone();
    same_launch.command.clone_from(&before.command);
    same_launch.updated_at.clone_from(&before.updated_at);
    if same_launch != *before || after.runtime != ActorRuntime::Antigravity {
        return LiveSwitch::restart("needs_restart");
    }
    let Some(state) = crate::ops::local_headless::structured_state(group_id, &after.id)
        .filter(|state| state["running"] == true)
    else {
        return LiveSwitch::restart("not_running");
    };
    if state["working"] == true {
        return LiveSwitch::restart("busy");
    }
    let generation = state["generation"].as_str().unwrap_or_default();
    crate::ops::local_headless::switch_model(home, group_id, &after.id, generation, &after.command)
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "a live model switch was not confirmed");
            LiveSwitch::restart("unconfirmed")
        })
}

#[derive(Clone, Copy)]
enum ActorUpdateEffect {
    None,
    Started,
    Stopped,
}

pub(super) fn actor_process_running(group: &GroupDoc, actor: &Actor) -> bool {
    actor_runtime::actor_is_running(group, actor)
}

pub(in crate::ops) fn observe_actor_process_running(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Result<bool, OpError> {
    crate::session_owner::read_scope(|| {
        actor_runtime::require_owner_observation(home, group, actor)?;
        Ok(actor_process_running(group, actor))
    })
}

fn rollback_actor_update(
    home: &HomeLayout,
    original_group: &GroupDoc,
    original_actor: &Actor,
    original_secrets: Option<&BTreeMap<String, String>>,
    updated_group: Option<&GroupDoc>,
    effect: ActorUpdateEffect,
    original: OpError,
) -> OpError {
    let mut failures = Vec::new();
    if matches!(effect, ActorUpdateEffect::Started)
        && let Some(group) = updated_group
    {
        actor_delivery::shutdown_actor(&group.group_id, &original_actor.id);
        if let Err(error) = actor_runtime::apply(home, group, &original_actor.id, "actor.stop") {
            failures.push(format!("stop newly started runtime: {}", error.message));
        }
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
    if let Some(secrets) = original_secrets
        && let Err(error) = actor_secrets::replace(
            home,
            &original_group.group_id,
            &original_actor.id,
            secrets.clone(),
        )
    {
        failures.push(format!("restore actor secrets: {}", error.message));
    }
    if matches!(effect, ActorUpdateEffect::Stopped)
        && let Err(error) = actor_runtime::restore_runtime(home, original_group, &original_actor.id)
        && !actor_runtime::same_untrusted_workspace(&original, &error)
    {
        failures.push(format!(
            "restart previously running actor: {}",
            error.message
        ));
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
