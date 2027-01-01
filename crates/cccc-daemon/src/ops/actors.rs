use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use cccc_contracts::{Actor, ActorRole, ActorRuntime, DaemonRequest, Event, RuntimeMode};
use cccc_core::actors;
use cccc_core::ledger;
use cccc_core::permissions::{self, ActorAction};
use cccc_core::{
    GroupDoc, GroupStore, HomeLayout, fallback_primaries, group_scope, runtime_switches,
    web_model_connectors,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};
use crate::ops::codex_voice_analyst::LiveSwitch;
use crate::ops::{
    actor_delivery, actor_profile_runtime, actor_runtime, actor_secrets, runtime_session,
};

const RUNTIME_STATES_KEY: &str = "runtime_states";

/// Runtime, Profile, and fallback fields locked while `fallback_active` is true;
/// non-runtime metadata (title, notes, avatar, default scope) stays editable.
const FALLBACK_ACTIVE_LOCKED_FIELDS: &[&str] = &[
    "runtime",
    "runtime_mode",
    "acp_plugin_id",
    "command",
    "env",
    "submit",
    "background_session",
    "profile_scope",
    "profile_owner",
    "fallback_profile_id",
    "fallback_profile_scope",
    "fallback_profile_owner",
];

#[cfg(all(test, unix))]
#[path = "actors_confirmation_tests.rs"]
mod confirmation_tests;

mod lifecycle;
mod remove;
mod update;
#[cfg(test)]
pub(super) use lifecycle::delivery_shutdown_reason;
#[cfg(test)]
use lifecycle::restore_refused_like_start;
pub(super) use lifecycle::{lifecycle, lifecycle_leading_with_claude_resume};
use remove::remove;
pub(super) use remove::{forget_conversations, web_model_route_changes};
pub(super) use update::observe_actor_process_running;
use update::{actor_process_running, update};

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "actor_list" => Operation::new(Read, list),
        "actor_prompt" => Operation::new(Read, prompt),
        "actor_add" => Operation::new(Write, add),
        "actor_update" => Operation::new(Write, update),
        "actor_avatar_update" => Operation::new(Write, super::actor_avatar::update),
        "actor_remove" => Operation::new(Write, remove),
        "actor_start" => Operation::new(Write, |home, request| {
            lifecycle(home, request, "actor.start")
        }),
        "actor_stop" => Operation::new(Write, |home, request| {
            lifecycle(home, request, "actor.stop")
        }),
        "actor_restart" => Operation::new(Write, |home, request| {
            lifecycle(home, request, "actor.restart")
        }),
        "actor_new_session" => Operation::new(Write, |home, request| {
            lifecycle(home, request, "actor.new_session")
        }),
        "actor_env_private_keys" => Operation::new(Read, actor_secrets::keys),
        "actor_env_private_update" => Operation::new(Write, actor_secrets::update),
        _ => return None,
    })
}

fn prompt(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let actor_id = required_arg(request, "actor_id")?;
    let actor = group
        .actors
        .iter()
        .find(|actor| actor.id == actor_id)
        .ok_or_else(|| OpError::new("actor_not_found", format!("actor not found: {actor_id}")))?;
    object(json!({
        "group_id":group.group_id,
        "actor_id":actor_id,
        "prompt":actor_runtime::session_prompt(home, &group, actor)
    }))
}

fn list(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    authorize(home, &group, request, ActorAction::List, "")?;
    object(json!({"actors": super::actor_listing::list(home, &group, request)?}))
}

pub(super) fn add(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let group = store(home)?.load(&group_id).map_err(OpError::not_found)?;
    authorize(home, &group, request, ActorAction::Add, "")?;
    let mut actor = actor_from_args(request)?;
    actor.runtime.require_active()?;
    let private_env = private_env_arg(request)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    if private_env.is_some() && !by.trim().is_empty() && by.trim() != "user" {
        return Err(OpError::new(
            "permission_denied",
            "env_private is only allowed for by=user",
        ));
    }
    if !actor.profile_id.is_empty() {
        if private_env.is_some() {
            return Err(OpError::new(
                "actor_profile_linked_readonly",
                "env_private is profile-controlled for linked actors",
            ));
        }
        super::profile_access::require_actor_link(home, request, &actor)?;
        actor = actor_profile_runtime::link(home, &actor, &actor.profile_id)?;
        actor.runtime.require_active()?;
    }
    normalize_fallback_fields(&mut actor);
    let primary_runtime = actor.runtime;
    validate_fallback_binding(home, request, &mut actor, primary_runtime)?;
    actor.normalize_runtime_constraints();
    actor.default_scope_key = normalize_default_scope_key(&group, &actor.default_scope_key)?;
    let added = store(home)?
        .mutate(&group_id, |doc| actors::add(doc, actor))
        .map_err(OpError::invalid)?;
    if let Err(error) =
        web_model_connectors::retire_actor(home, &group_id, &added.id).map_err(OpError::io)
    {
        return Err(super::actor_saga::rollback_added(
            home, &group_id, &added.id, error,
        ));
    }
    // A member re-created under an earlier name starts without the
    // conversations saved for it on any runtime.
    if let Err(error) = forget_conversations(home, &group_id, &added.id) {
        return Err(super::actor_saga::rollback_added(
            home,
            &group_id,
            &added.id,
            OpError::io(error),
        ));
    }
    if let Err(error) = actor_secrets::remove(home, &group_id, &added.id) {
        return Err(super::actor_saga::rollback_added(
            home, &group_id, &added.id, error,
        ));
    }
    if let Some(values) = private_env
        && let Err(error) = actor_secrets::replace(home, &group_id, &added.id, values)
    {
        return Err(super::actor_saga::rollback_added(
            home, &group_id, &added.id, error,
        ));
    }
    let event = match append_event(
        home,
        &group_id,
        "actor.add",
        request,
        json!({"actor": added}),
    ) {
        Ok(event) => event,
        Err(error) => {
            return Err(super::actor_saga::rollback_added(
                home, &group_id, &added.id, error,
            ));
        }
    };
    if let Err(error) = super::local_headless::retry_confirmation(&group_id, &added.id) {
        tracing::warn!(%error, %group_id, actor_id = %added.id, "new Actor confirmation cleanup failed");
    }
    let mut actor_json = json!(added);
    actor_runtime::apply_fallback_projection(home, &group, &added, &mut actor_json);
    let mut result = json!({"actor": actor_json, "event": event});
    if added.runtime == ActorRuntime::Qoder && added.runtime_mode == RuntimeMode::Default {
        result["startup_advisory"] = json!(
            "Qoder TUI holds messages until you open its Web terminal and select Done, send now once its input box is ready. For unattended delivery, select ACP (runtime_mode=acp, or --runtime-mode acp in the CLI)."
        );
    }
    object(result)
}

fn actor_from_args(request: &DaemonRequest) -> Result<Actor, OpError> {
    if request
        .args
        .get("external_session_id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty())
        || request
            .args
            .get("actor")
            .and_then(|actor| actor.get("external_session_id"))
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty())
    {
        return Err(OpError::new(
            "unsupported_field",
            "Create native-session Actors through local_session_conversation",
        ));
    }
    if let Some(value) = request.args.get("actor") {
        if value.get("runner").is_some() {
            return Err(OpError::new(
                "unsupported_field",
                "runner is derived from the Runtime and cannot be selected",
            ));
        }
        return serde_json::from_value(value.clone()).map_err(OpError::invalid);
    }
    if request.args.contains_key("runner") {
        return Err(OpError::new(
            "unsupported_field",
            "runner is derived from the Runtime and cannot be selected",
        ));
    }
    let id = required_arg(request, "actor_id")?;
    let mut value = serde_json::to_value(Actor::new(id)).map_err(OpError::invalid)?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| OpError::new("internal_error", "invalid actor"))?;
    for (key, item) in &request.args {
        if !matches!(
            key.as_str(),
            "group_id"
                | "actor_id"
                | "by"
                | "caller_id"
                | "is_admin"
                | "allowed_groups"
                | "env_private"
                | "runtime_state_source"
        ) {
            object.insert(key.clone(), item.clone());
        }
    }
    serde_json::from_value(value).map_err(OpError::invalid)
}

fn normalize_fallback_fields(actor: &mut Actor) {
    actor.fallback_profile_id = actor.fallback_profile_id.trim().to_owned();
    if actor.fallback_profile_id.is_empty() {
        actor.clear_fallback_profile();
    } else if actor.fallback_profile_scope.trim().is_empty() {
        actor.fallback_profile_scope = "global".into();
    }
}

/// Enforces fallback binding rules: managed non-Web Model actor, caller link
/// permission, and active non-Web Model fallback Profile with a distinct runtime.
fn validate_fallback_binding(
    home: &HomeLayout,
    request: &DaemonRequest,
    actor: &mut Actor,
    primary_runtime: ActorRuntime,
) -> Result<(), OpError> {
    normalize_fallback_fields(actor);
    if actor.fallback_profile_id.is_empty() {
        return Ok(());
    }
    if !actor.external_session_id.is_empty() {
        return Err(OpError::new(
            "external_session_owned",
            "Native runtime configuration belongs to the original session",
        ));
    }
    if primary_runtime.is_web_model() {
        return Err(OpError::new(
            "invalid_args",
            "Fallback Profile is only supported for managed non-Web Model members",
        ));
    }
    super::profile_access::require_profile_ref_link(
        home,
        request,
        &actor.fallback_profile_id,
        &actor.fallback_profile_scope,
        &actor.fallback_profile_owner,
    )?;
    let fallback_cfg = cccc_core::profiles::ProfileStore::new(home.clone())
        .map_err(OpError::io)?
        .runtime_ref(
            &actor.fallback_profile_id,
            &actor.fallback_profile_scope,
            &actor.fallback_profile_owner,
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
    if fallback_cfg.runtime == primary_runtime {
        return Err(OpError::new(
            "fallback_same_runtime",
            "Fallback Profile must use a different runtime from the primary configuration",
        ));
    }
    Ok(())
}

fn normalize_default_scope_key(group: &GroupDoc, reference: &str) -> Result<String, OpError> {
    let reference = reference.trim();
    if reference.is_empty() {
        return Ok(String::new());
    }
    group_scope::resolve_attached_scope(group, reference)
        .map(|scope| scope.scope_key.clone())
        .ok_or_else(|| {
            OpError::new(
                "scope_not_attached",
                format!("scope not attached: {reference}"),
            )
        })
}

fn private_env_arg(request: &DaemonRequest) -> Result<Option<BTreeMap<String, String>>, OpError> {
    let Some(value) = request.args.get("env_private") else {
        return Ok(None);
    };
    let object = value
        .as_object()
        .ok_or_else(|| OpError::new("invalid_args", "env_private must be an object"))?;
    if object.len() > 256 {
        return Err(OpError::new("invalid_args", "too many env_private keys"));
    }
    let mut values = BTreeMap::new();
    for (key, value) in object {
        actor_secrets::validate_env_key(key)?;
        let value = actor_secrets::python_string(value)?;
        if value.chars().count() > 200_000 {
            return Err(OpError::new("invalid_args", "env value too large"));
        }
        values.insert(key.clone(), value);
    }
    Ok(Some(values))
}

fn load(home: &HomeLayout, request: &DaemonRequest) -> Result<GroupDoc, OpError> {
    store(home)?
        .load(&required_arg(request, "group_id")?)
        .map_err(OpError::not_found)
}

fn authorize(
    home: &HomeLayout,
    group: &GroupDoc,
    request: &DaemonRequest,
    action: ActorAction,
    target: &str,
) -> Result<(), OpError> {
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let caller_group = resolve_caller_group(home, group, request, &by)?;
    permissions::require_actor_in(group, caller_group.as_ref(), &by, action, target)
        .map_err(OpError::invalid)
}

fn resolve_caller_group(
    home: &HomeLayout,
    group: &GroupDoc,
    request: &DaemonRequest,
    by: &str,
) -> Result<Option<GroupDoc>, OpError> {
    let who = by.trim();
    if who.is_empty() || who == "user" || who == "system" {
        return Ok(None);
    }
    let Some(by_group_id) = string_arg(request, "by_group_id")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && value.as_str() != group.group_id.as_str())
    else {
        return Ok(None);
    };
    let caller = store(home)?
        .load(&by_group_id)
        .map_err(|_| OpError::invalid(format!("unknown caller group: {by_group_id}")))?;
    Ok(Some(caller))
}

fn append_event(
    home: &HomeLayout,
    group_id: &str,
    kind: &str,
    request: &DaemonRequest,
    data: Value,
) -> Result<Event, OpError> {
    let mut event = Event::new(kind, group_id);
    event.by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    event.data = data.as_object().cloned().unwrap_or_default();
    if !matches!(event.by.trim(), "" | "user" | "system")
        && let Some(by_group_id) = string_arg(request, "by_group_id")
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty() && value != group_id)
    {
        event
            .data
            .insert("by_group_id".into(), Value::String(by_group_id));
    }
    ledger::append(
        &store(home)?.ledger_path(group_id).map_err(OpError::io)?,
        &event,
    )
    .map_err(OpError::io)?;
    Ok(event)
}

#[cfg(test)]
mod rollback_tests {
    use super::*;
    use runtime_session::decision::Conflict;

    #[test]
    fn a_restore_refused_like_its_start_keeps_the_typed_error() {
        let start = Conflict::Settings.refusal();
        assert!(restore_refused_like_start(
            &start,
            &Conflict::Settings.refusal(),
            true
        ));
        // Another reason, another error or an unfinished rollback stays a
        // rollback failure.
        assert!(!restore_refused_like_start(
            &start,
            &Conflict::Storage.refusal(),
            true
        ));
        assert!(!restore_refused_like_start(
            &start,
            &OpError::new("runtime_start_failed", "spawn"),
            true
        ));
        assert!(!restore_refused_like_start(
            &start,
            &Conflict::Settings.refusal(),
            false
        ));
        let bare = || OpError::new(Conflict::CODE, "no reason");
        assert!(!restore_refused_like_start(&bare(), &bare(), true));
        // The same sign-in keeps its error as before.
        let sign_in = || OpError::new("qoder_login_required", "sign in");
        assert!(restore_refused_like_start(&sign_in(), &sign_in(), false));
    }
}
