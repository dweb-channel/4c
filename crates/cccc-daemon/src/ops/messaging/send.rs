//! Local chat send, answer submission, and audience-policy enforcement.

use super::*;

pub(in crate::ops) fn send(home: &HomeLayout, request: &DaemonRequest, kind: &str) -> OpResult {
    send_with_audience_policy(home, request, kind, MessageOrigin::Group, None, false)
}

/// Derive the on-ledger author before idempotency checks or wake-up. The
/// caller's existing user authority still governs scopes and target wake-up.
pub(in crate::ops) fn effective_message_author(
    home: &HomeLayout,
    request: &DaemonRequest,
    authority_by: &str,
) -> Result<String, OpError> {
    let Some(origin) = request.args.get(cccc_core::voice_notifications::ORIGIN_ARG) else {
        return if authority_by == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
            Err(OpError::new("permission_denied", "Chet origin is required"))
        } else {
            Ok(authority_by.into())
        };
    };
    let token = origin
        .as_str()
        .ok_or_else(|| OpError::new("invalid_voice_origin", "invalid Voice origin"))?;
    cccc_core::voice_notifications::require_active_origin(home, token).map_err(|error| {
        if error.kind() == std::io::ErrorKind::InvalidInput {
            OpError::new("invalid_voice_origin", "Voice origin is no longer active")
        } else {
            OpError::io(error)
        }
    })?;
    if authority_by == "user" {
        return Ok(cccc_core::actors::CHET_SERVICE_PRINCIPAL.into());
    }
    Err(OpError::new(
        "invalid_voice_origin",
        "Voice origin requires a user caller",
    ))
}

pub(super) fn reject_chet_cross_group(
    home: &HomeLayout,
    request: &DaemonRequest,
    authority_by: &str,
) -> Result<(), OpError> {
    if request
        .args
        .contains_key(cccc_core::voice_notifications::ORIGIN_ARG)
        && effective_message_author(home, request, authority_by)?
            == cccc_core::actors::CHET_SERVICE_PRINCIPAL
    {
        return Err(OpError::new(
            "chet_cross_group_unsupported",
            "Chet cannot relay across Groups; send to the target Group directly with its group_id",
        ));
    }
    Ok(())
}

/// Chet may address other members while discussing a message, but it must not
/// deliver an automatic reply to a different registration of the source
/// sender merely because that registration reused the same Actor ID.
pub(super) fn verify_chet_reply_recipient(
    home: &HomeLayout,
    group: &GroupDoc,
    data: &Map<String, Value>,
) -> Result<(), OpError> {
    let Some(reply_to) = data
        .get("reply_to")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(());
    };
    let target = find_event(home, &group.group_id, reply_to)?;
    let sender = target.by.as_str();
    if target.kind != "chat.message"
        || matches!(
            sender,
            "user" | "system" | cccc_core::actors::CHET_SERVICE_PRINCIPAL
        )
        || sender.contains("::")
        || sender.starts_with("connect:")
    {
        return Ok(());
    }
    let reaches_sender = recipient_tokens(data)
        .iter()
        .any(|recipient| match recipient.as_str() {
            "@all" => true,
            "@peers" => {
                cccc_core::actors::effective_role(group, sender)
                    == Some(cccc_contracts::ActorRole::Peer)
            }
            "@foreman" => {
                cccc_core::actors::effective_role(group, sender)
                    == Some(cccc_contracts::ActorRole::Foreman)
            }
            value => value == sender,
        });
    if !reaches_sender {
        return Ok(());
    }
    match crate::ops::messaging_status::requester_for_event(home, &group.group_id, &target)? {
        crate::ops::messaging_status::Requester::Available => Ok(()),
        crate::ops::messaging_status::Requester::Unavailable => Err(OpError::new(
            "requester_unavailable",
            "The member that sent this message was removed or replaced; ask the user to relay your reply in the Group.",
        )),
        crate::ops::messaging_status::Requester::Unknown
        | crate::ops::messaging_status::Requester::Unsupported => Err(OpError::new(
            "requester_unknown",
            "Cannot confirm the original member's identity; ask the user to relay your reply in the Group.",
        )),
    }
}

/// The user's in-place answer, as `reply_request_answer` checked it.
pub(in crate::ops) enum InPlace {
    /// The user's own words to a request without a readable question.
    Text,
    /// A structured answer, which travels outside the arguments so no other
    /// caller can supply one.
    Structured(Value),
}

/// Unlike an ordinary message to an Actor, an answer leaves the Group's state
/// and its Actors' enabled flags as they are: answering never resumes a paused
/// or stopped Group, or re-enables an Actor. The answer is delivered as any
/// message is, once the user does that. An answer from an IM chat is the
/// exception: it wakes its Actor as every message from that chat does.
pub(in crate::ops) fn send_answer(
    home: &HomeLayout,
    request: &DaemonRequest,
    answer: InPlace,
    service_reply: bool,
) -> OpResult {
    send_with_audience_policy(
        home,
        request,
        "chat.message",
        MessageOrigin::Group,
        Some(answer),
        service_reply,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MessageOrigin {
    Group,
    LocalRelay,
    ChetAnswer,
}

pub(super) fn send_with_audience_policy(
    home: &HomeLayout,
    request: &DaemonRequest,
    kind: &str,
    origin: MessageOrigin,
    in_place: Option<InPlace>,
    service_reply: bool,
) -> OpResult {
    reject_host_provenance(&request.args)?;
    let mut group = load(home, request)?;
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    // A question checks its client_id against the whole normalized request,
    // below; the key-only lookup would replay an unrelated message.
    let asks_question = kind == "chat.message"
        && request
            .args
            .get("question")
            .is_some_and(|value| !value.is_null());
    if !asks_question
        && let Some(event) =
            crate::ops::message_idempotency::find(home, &group.group_id, kind, &by, &request.args)
                .map_err(crate::ops::message_idempotency::not_checked)?
    {
        return duplicate_send(event);
    }
    // Captured port authority is checked before dispatch and is never event
    // content, for notifications as for chat.
    let mut data: Map<String, Value> = request
        .args
        .iter()
        .filter(|(key, _)| {
            !matches!(
                key.as_str(),
                "group_id" | "by" | "_cccc_native_binding" | "_cccc_web_binding"
            )
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    match data.remove("answer") {
        None | Some(Value::Null) => {}
        Some(_) => {
            return Err(OpError::new(
                "invalid_args",
                "answers are written only by reply_request_answer",
            ));
        }
    }
    if kind == "chat.message" {
        let asks = reply_questions::prepare(&mut data)?;
        // A relay's author belongs to the source Group. Recheck the path
        // against the destination without looking up a local launch workspace.
        let local_caller = match origin {
            MessageOrigin::Group | MessageOrigin::ChetAnswer => Some(authority_by.as_str()),
            MessageOrigin::LocalRelay => None,
        };
        message_validation::normalize(home, &group, local_caller, &mut data)?;
        if origin == MessageOrigin::Group
            && !service_reply
            && matches!(request.op.as_str(), "send" | "message_send" | "send_files")
        {
            apply_local_default(home, &group, &by, &mut data);
        }
        crate::ops::messaging_recipients::normalize_chat_data_for_service_reply(
            &group,
            &by,
            &mut data,
            false,
            service_reply,
        )?;
        if asks {
            reply_questions::require_user_request(&by, &data)?;
            if let Some(event) = reply_questions::replay(home, &group.group_id, &by, &data)? {
                return duplicate_send(event);
            }
        }
        if let Some(InPlace::Structured(answer)) = &in_place {
            data.insert("answer".into(), answer.clone());
        }
        if by == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
            verify_chet_reply_recipient(home, &group, &data)?;
        }
        validate_shared_group_chat(&group, &by, &data)?;
        let wakes =
            in_place.is_none() || data.get("transport").and_then(Value::as_str) == Some("im");
        if wakes && data.get("message_mode").and_then(Value::as_str) != Some("mail") {
            group = message_wake::wake_message_targets(home, group, &authority_by, &data)?;
        }
    } else if data.get("question").is_some_and(|value| !value.is_null()) {
        return Err(OpError::new(
            "invalid_question",
            "only chat messages can carry a question",
        ));
    }
    if kind == "system.notify" {
        if data.contains_key("requires_ack") {
            return Err(OpError::new(
                "unsupported_notify_field",
                "system notifications do not support generic acknowledgement",
            ));
        }
        // Routing ignores a target or recipient list it cannot read, and a
        // notification without either is a broadcast; refuse those instead.
        for key in ["target_actor_id", "actor_id"] {
            if !matches!(data.get(key), None | Some(Value::Null | Value::String(_))) {
                return Err(OpError::new(
                    "invalid_args",
                    format!("{key} must be an Actor ID"),
                ));
            }
        }
        match data.get("to") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) if items.iter().all(Value::is_string) => {}
            Some(_) => {
                return Err(OpError::new(
                    "invalid_args",
                    "to must be a list of Actor IDs or selectors",
                ));
            }
        }
        match data.get("im_visibility") {
            None | Some(Value::Null) => {
                data.insert("im_visibility".into(), json!("internal"));
            }
            Some(Value::String(value)) if matches!(value.as_str(), "internal" | "public") => {}
            Some(_) => {
                return Err(OpError::new(
                    "invalid_im_visibility",
                    "im_visibility must be internal or public",
                ));
            }
        }
    }
    let scope_key = message_scope(kind, &data);
    let origin = if in_place.is_some() && by == cccc_core::actors::CHET_SERVICE_PRINCIPAL {
        MessageOrigin::ChetAnswer
    } else {
        origin
    };
    let event = append_in_scope(home, &group.group_id, kind, &by, data, scope_key, origin)?;
    // Other members pull a shared Group's new message on their next sync; start
    // that round now rather than at the next tick (§8). Purely local Chet
    // messages stay on this replica and do not trigger replication.
    if event
        .data
        .get(cccc_core::shared_group::append::LOCAL_ONLY_FIELD)
        != Some(&Value::Bool(true))
        && let Ok(Some(shared)) =
            cccc_core::shared_group::SharedGroupStore::for_local(home, &group.group_id)
    {
        // A message often tells of files that were just changed.
        if let Ok(roster) = shared.roster() {
            crate::shared_group_net::attend_folder(home, &roster.group_id);
        }
        crate::shared_group_net::wake(home);
    }
    let mut advisories = Vec::new();
    let mut send_advisories = Vec::new();
    if kind == "chat.message"
        && event.data.get("message_mode").and_then(Value::as_str) == Some("mail")
    {
        crate::ops::automation_runtime::notify_idle_mail_recipients(home, &group, &event);
        advisories = crate::ops::mail_advisory::advisories(home, &group, &event);
    } else {
        let _ = actor_delivery::dispatch(home, &group, &event);
        if kind == "chat.message" && authority_by != "user" {
            send_advisories = crate::ops::mail_advisory::send_advisories(home, &group, &event);
        }
    }
    if origin == MessageOrigin::Group {
        task_answered::settle(home, &event);
    }
    if kind == "chat.message" {
        let message_mode = event
            .data
            .get("message_mode")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut result = json!({"event": event, "message_mode": message_mode});
        if !advisories.is_empty() {
            result["mail_recipient_advisories"] = json!(advisories);
            result["mail_advisory"] = json!(crate::ops::mail_advisory::NOTE);
        }
        if !send_advisories.is_empty() {
            result["send_recipient_advisories"] = json!(send_advisories);
            result["send_advisory"] = json!(crate::ops::mail_advisory::send_note(&send_advisories));
        }
        object(result)
    } else {
        object(json!({"event": event}))
    }
}

pub(super) fn duplicate_send(event: Event) -> OpResult {
    let message_mode = event
        .data
        .get("message_mode")
        .and_then(Value::as_str)
        .unwrap_or_default();
    object(json!({"event":event,"message_mode":message_mode,"duplicate":true}))
}
