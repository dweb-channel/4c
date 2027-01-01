//! Ledger append, argument validation, shared-group checks, and event lookups.

use super::*;

pub(super) fn recipient_tokens(args: &Map<String, Value>) -> Vec<String> {
    args.get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn default_reply_recipients(group: &GroupDoc, by: &str, target: &Event) -> Vec<String> {
    if follows_chet_answer(group, by, target) {
        return if by == "user" {
            recipient_tokens(&target.data)
        } else {
            vec!["user".into()]
        };
    }
    let original_by = target.by.trim();
    if !original_by.is_empty() && original_by != by {
        return vec![if original_by == "@user" {
            "user".into()
        } else {
            original_by.into()
        }];
    }
    let original_to = recipient_tokens(&target.data);
    if !original_to.is_empty() {
        return original_to;
    }
    vec![crate::ops::messaging_recipients::default_recipient(group).into()]
}

pub(super) fn follows_chet_answer(group: &GroupDoc, by: &str, target: &Event) -> bool {
    cccc_core::user_requests::is_chet_answer(target)
        && (by == "user" || cccc_core::actors::find(group, by).is_some())
}

/// The scope `message_validation` verified for a message, if any.
pub(super) fn message_scope(kind: &str, data: &Map<String, Value>) -> String {
    data.get("scope_key")
        .and_then(Value::as_str)
        .filter(|_| kind == "chat.message")
        .unwrap_or_default()
        .to_owned()
}

pub(in crate::ops) fn append(
    home: &HomeLayout,
    group_id: &str,
    kind: &str,
    by: &str,
    data: Map<String, Value>,
) -> Result<Event, OpError> {
    append_in_scope(
        home,
        group_id,
        kind,
        by,
        data,
        String::new(),
        MessageOrigin::Group,
    )
}

pub(super) fn append_in_scope(
    home: &HomeLayout,
    group_id: &str,
    kind: &str,
    by: &str,
    mut data: Map<String, Value>,
    scope_key: String,
    message_origin: MessageOrigin,
) -> Result<Event, OpError> {
    let origin = data.remove(cccc_core::voice_notifications::ORIGIN_ARG);
    reject_host_provenance(&data)?;
    if kind == "chat.message" && by == cccc_core::actors::CHET_SERVICE_PRINCIPAL && origin.is_none()
    {
        return Err(OpError::new("permission_denied", "Chet origin is required"));
    }
    let mut event = Event::new(kind, group_id);
    event.by = by.into();
    event.scope_key = scope_key;
    event.data = data;
    if let Some(origin) = origin {
        let token = origin
            .as_str()
            .ok_or_else(|| OpError::new("invalid_voice_origin", "invalid Voice origin"))?;
        // Source copies never establish a second request or notification.
        if !event.data.contains_key("dst_group_id") {
            if event.by == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
                cccc_core::voice_notifications::require_active_origin(home, token)
                    .map_err(OpError::io)?;
                let group = store(home)?.load(group_id).map_err(OpError::io)?;
                let generation = cccc_core::connect_groups::generation(&group);
                if generation == "legacy:" {
                    return Err(OpError::new(
                        "invalid_group",
                        "Cannot determine this Group's generation",
                    ));
                }
                event.data.insert(
                    cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD.into(),
                    json!(generation),
                );
                if message_origin == MessageOrigin::ChetAnswer {
                    event.data.insert(
                        cccc_core::user_requests::CHET_ANSWER_FOR_FIELD.into(),
                        json!("user"),
                    );
                } else {
                    // The recording lease approximates call-time handoffs.
                    // Only ordinary replies may register Voice work here.
                    let voice_active = match cccc_core::voice_recording_lease::current(home) {
                        Ok(lease) => {
                            lease["capture_mode"] == "codex_voice"
                                && lease["dispatch_target"] == "codex_voice"
                        }
                        Err(error) => {
                            tracing::warn!(
                                code = error.code,
                                "Voice handoff tracking is unavailable"
                            );
                            false
                        }
                    };
                    if voice_active {
                        cccc_core::voice_notifications::register_request(home, token, &event)
                            .map_err(OpError::io)?;
                    }
                }
            } else {
                cccc_core::voice_notifications::register_request(home, token, &event)
                    .map_err(OpError::io)?;
            }
        }
    }
    if cccc_core::shared_group::append::is_local_chet_chat(&event)
        && store(home)
            .ok()
            .and_then(|groups| groups.load(group_id).ok())
            .is_some_and(|group| {
                group
                    .extra
                    .contains_key(cccc_core::shared_group::store::SHARED_GROUP_KEY)
            })
    {
        event.data.insert(
            cccc_core::shared_group::append::LOCAL_ONLY_FIELD.into(),
            Value::Bool(true),
        );
    }
    let path = store(home)?.ledger_path(group_id).map_err(OpError::io)?;
    let stored = if message_origin == MessageOrigin::LocalRelay {
        cccc_core::ledger::append_local_relay(&path, &event).map(|()| None)
    } else if by.starts_with("connect:") && event.data.contains_key("connect_message_sha256") {
        cccc_core::ledger::append_connect_local(&path, &event).map(|()| None)
    } else {
        cccc_core::ledger::append_with_seal(&path, &event)
    }
    .map_err(|error| {
        // A shared Group refuses writes it would not replicate (read-only, or
        // an author other members would reject): a refusal, not an I/O fault.
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            OpError::new("permission_denied", error.to_string())
        } else {
            OpError::io(error)
        }
    })?;
    let stored = stored.unwrap_or(event);
    if cccc_core::user_requests::is_request(&stored) {
        crate::server_apns_wake::notify_urgent_change();
    }
    Ok(stored)
}

/// Fails a message write whose request carries a top-level key its operation
/// does not accept. It runs before the handler, so the request has no effect.
/// Internal producers call the handlers directly and are not checked.
pub(in crate::ops) fn accept_arguments(
    request: &DaemonRequest,
    operation: MessageWrite,
) -> Result<(), OpError> {
    reject_unknown(message_args::unknown(operation, request.args.keys()))
}

/// A preflight that names no operation, or an unknown one, is reported by the
/// preflight itself.
pub(super) fn accept_upload_arguments(request: &DaemonRequest) -> Result<(), OpError> {
    match request
        .args
        .get("operation")
        .and_then(Value::as_str)
        .and_then(MessageWrite::for_upload)
    {
        Some(operation) => reject_unknown(message_args::unknown_for_upload(
            operation,
            request.args.keys(),
        )),
        None => Ok(()),
    }
}

pub(super) fn reject_unknown(unknown: Vec<&str>) -> Result<(), OpError> {
    if unknown.is_empty() {
        return Ok(());
    }
    let mut error = OpError::new(
        message_args::UNKNOWN_ARGUMENTS,
        format!(
            "unknown argument(s): {}; this attempt made no new changes",
            unknown.join(", ")
        ),
    );
    error.details.insert("unknown".into(), json!(unknown));
    error
        .details
        .insert("new_side_effects".into(), Value::Bool(false));
    Err(error)
}

/// Only a host-owned writer may add provenance attestations.
pub(in crate::ops) fn reject_host_provenance(data: &Map<String, Value>) -> Result<(), OpError> {
    if data.contains_key(cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD)
        || data.contains_key(cccc_core::user_requests::CHET_ANSWER_FOR_FIELD)
    {
        return Err(OpError::new(
            "invalid_args",
            "Chet author provenance is host-owned",
        ));
    }
    if data.contains_key(cccc_contracts::codex_voice::relay::ORIGIN_FIELD) {
        return Err(OpError::new("invalid_args", "Message origin is host-owned"));
    }
    if data.contains_key(cccc_core::shared_group::append::LOCAL_ONLY_FIELD) {
        return Err(OpError::new(
            "invalid_args",
            "local_only visibility is host-owned",
        ));
    }
    Ok(())
}

/// 共享工作组发送前统一预检（供 send / reply / send_files / tracked_send 共用）：
/// - 共享组处于 read_only 时直接拒绝；
/// - Chet 仅留在本机：禁止发给其他成员（`user:<handle>`）、远端组员、或涉及远端组员的选择器；
/// - 发往 `@chet` 时仅允许本机用户或本机活跃组员。
///
/// 返回 `Ok(true)` 表示本次为共享组本机 Chet 私有往来消息。
pub(in crate::ops) fn validate_shared_group_chat(
    group: &GroupDoc,
    by: &str,
    data: &Map<String, Value>,
) -> Result<bool, OpError> {
    let Some(shared) = group
        .extra
        .get(cccc_core::shared_group::store::SHARED_GROUP_KEY)
    else {
        return Ok(false);
    };
    if shared.get("read_only").and_then(Value::as_bool) == Some(true) {
        return Err(OpError::new(
            "permission_denied",
            "this shared Group is read-only on this instance",
        ));
    }
    let recipients = recipient_tokens(data);
    let to_chet = recipients.as_slice() == [cccc_core::actors::CHET_SERVICE_PRINCIPAL];
    if by == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
        if !data.contains_key(cccc_core::voice_notifications::ORIGIN_ARG) {
            return Err(OpError::new("permission_denied", "Chet origin is required"));
        }
        let remote_agents: Vec<&Value> = cccc_core::actors::shared_agents(group)
            .filter(|card| card.get("enabled").and_then(Value::as_bool) == Some(true))
            .collect();
        let has_local_foreman = cccc_core::actors::visible(group).any(|actor| {
            cccc_core::actors::effective_role(group, &actor.id)
                == Some(cccc_contracts::ActorRole::Foreman)
        });
        let has_remote_foreman = remote_agents
            .iter()
            .any(|card| card.get("foreman").and_then(Value::as_bool) == Some(true));
        let has_remote_peers = remote_agents
            .iter()
            .any(|card| card.get("foreman").and_then(Value::as_bool) != Some(true));
        for token in &recipients {
            match token.as_str() {
                "user" => {}
                other if other.starts_with("user:") => {
                    return Err(OpError::new(
                        "invalid_recipient",
                        format!(
                            "Chet stays local to this computer and cannot message other shared Group members ({other}). Address a local member or ask the user instead."
                        ),
                    ));
                }
                "@foreman" => {
                    if !has_local_foreman || has_remote_foreman {
                        return Err(OpError::new(
                            "invalid_recipient",
                            "Chet stays local to this computer and cannot address @foreman because the foreman is not local. Address a local member or ask the user instead.",
                        ));
                    }
                }
                "@all" => {
                    if !remote_agents.is_empty() {
                        return Err(OpError::new(
                            "invalid_recipient",
                            "Chet stays local to this computer and cannot broadcast @all while remote shared Group members are present. Specify local member IDs directly instead.",
                        ));
                    }
                }
                "@peers" => {
                    if has_remote_peers {
                        return Err(OpError::new(
                            "invalid_recipient",
                            "Chet stays local to this computer and cannot broadcast @peers while remote peers are present in this shared Group. Specify local member IDs directly instead.",
                        ));
                    }
                }
                id => {
                    if !cccc_core::actors::visible(group).any(|actor| actor.id == id) {
                        return Err(OpError::new(
                            "invalid_recipient",
                            format!(
                                "Chet stays local to this computer and cannot message remote shared Group member {id}. Address a local member or ask the user instead."
                            ),
                        ));
                    }
                }
            }
        }
        return Ok(true);
    }
    if to_chet {
        let local_sender =
            by == "user" || cccc_core::actors::visible(group).any(|actor| actor.id == by);
        if !local_sender {
            return Err(OpError::new(
                "permission_denied",
                "Only the local user or a local member can address Chet in a shared Group",
            ));
        }
        return Ok(true);
    }
    Ok(false)
}

pub(in crate::ops) fn load(
    home: &HomeLayout,
    request: &DaemonRequest,
) -> Result<GroupDoc, OpError> {
    let group_id = required_arg(request, "group_id")?;
    store(home)?
        .load(&group_id)
        .map_err(|_| OpError::new("group_not_found", format!("group not found: {group_id}")))
}

pub(in crate::ops) fn find_event(
    home: &HomeLayout,
    group_id: &str,
    event_id: &str,
) -> Result<Event, OpError> {
    cccc_core::ledger::find_event(
        &store(home)?.ledger_path(group_id).map_err(OpError::io)?,
        event_id,
    )
    .map_err(OpError::io)?
    .ok_or_else(|| OpError::new("event_not_found", format!("event not found: {event_id}")))
}
