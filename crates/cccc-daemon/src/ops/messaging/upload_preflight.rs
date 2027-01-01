//! Attachment upload preflight checks and idempotent retry detection.

use super::*;

pub(super) fn message_upload_preflight(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    reject_host_provenance(&request.args)?;
    match required_arg(request, "operation")?.as_str() {
        "send" => preflight_upload_send(home, request),
        "reply" => preflight_upload_reply(home, request),
        "send_cross_group" => cross_group_preflight::upload(home, request),
        "answer" => preflight_upload_answer(home, request),
        _ => Err(OpError::new(
            "invalid_args",
            "operation must be send, reply, send_cross_group, or answer",
        )),
    }
}

/// A staged answer upload: the answer's own checks up to its write, then the
/// recipient checks an ordinary reply's preflight makes. The staged files are
/// not stored yet, so the reply is checked without them.
fn preflight_upload_answer(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (forwarded, service_reply) =
        match crate::ops::reply_requests::prepare_upload(home, request)? {
            crate::ops::reply_requests::Prepared::Duplicate(event) => {
                return preflight_duplicate(event);
            }
            crate::ops::reply_requests::Prepared::Ready {
                forwarded,
                service_reply,
                ..
            } => (forwarded, service_reply),
        };
    let group = load(home, &forwarded)?;
    let authority_by = string_arg(&forwarded, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, &forwarded, &authority_by)?;
    let mut data = upload_preflight_data(&forwarded);
    message_validation::normalize(home, &group, Some(&authority_by), &mut data)?;
    crate::ops::messaging_recipients::normalize_chat_preflight_for_service_reply(
        &group,
        &by,
        &mut data,
        false,
        service_reply,
    )?;
    object(json!({"ready":true}))
}

fn preflight_upload_send(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    if let Some(event) = crate::ops::message_idempotency::find(
        home,
        &group.group_id,
        "chat.message",
        &by,
        &request.args,
    )
    .map_err(crate::ops::message_idempotency::not_checked)?
    {
        return preflight_duplicate(event);
    }
    let mut data = upload_preflight_data(request);
    message_validation::normalize(home, &group, Some(&authority_by), &mut data)?;
    apply_local_default(home, &group, &by, &mut data);
    crate::ops::messaging_recipients::normalize_chat_preflight(&group, &by, &mut data, false)?;
    validate_upload_content(request, &data)?;
    object(json!({"ready":true}))
}

/// Both reply paths resolve short IDs before checking the recorded parent.
pub(super) fn find_reply_retry(
    home: &HomeLayout,
    group_id: &str,
    by: &str,
    request: &DaemonRequest,
    reply_to: &str,
) -> Result<Option<Event>, OpError> {
    let accepted =
        crate::ops::message_idempotency::find(home, group_id, "chat.message", by, &request.args)
            .map_err(crate::ops::message_idempotency::not_checked)?;
    if let Some(event) = &accepted
        && !event.data.contains_key("connect_message")
        && event.data.get("reply_to").and_then(Value::as_str) != Some(reply_to)
    {
        // A local relay already checks for conflicts before routing a pending
        // copy. For other messages, a missing parent keeps its lookup error.
        if !event.data.contains_key("dst_group_id") {
            find_event(home, group_id, reply_to)?;
        }
        return Err(reply_target_conflict());
    }
    Ok(accepted)
}

fn preflight_upload_reply(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    if ["priority", "reply_required", "requires_ack"]
        .iter()
        .any(|key| request.args.contains_key(*key))
    {
        return Err(OpError::new(
            "unsupported_message_fields",
            "reply accepts message_mode=send or mail; legacy delivery fields are not supported",
        ));
    }
    let message_mode = string_arg(request, "message_mode")
        .map(|mode| mode.trim().to_ascii_lowercase())
        .filter(|mode| !mode.is_empty())
        .unwrap_or_else(|| "send".into());
    if !matches!(message_mode.as_str(), "send" | "mail") {
        return Err(OpError::new(
            "invalid_message_mode",
            "reply message_mode must be send or mail",
        ));
    }
    let resolved = crate::ops::event_prefix::with_full_reply_target(home, request)?;
    let request = resolved.as_ref().unwrap_or(request);
    let reply_to = required_arg(request, "reply_to")?;
    let group = load(home, request)?;
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    if let Some(event) = find_reply_retry(home, &group.group_id, &by, request, &reply_to)? {
        if let Some(outcome) = cross_group_preflight::accepted_reply(home, &group.group_id, &event)
        {
            return outcome;
        }
        return preflight_duplicate(event);
    }
    let target = find_event(home, &group.group_id, &reply_to)?;
    if target.data.contains_key("connect_message") {
        reject_remote_reply_route(request)?;
        return crate::ops::connect_outbound::reply(
            home,
            request,
            &group,
            &target,
            &message_mode,
            true,
        );
    }
    reject_retired_reply(home, &target)?;
    let service_reply = is_default_service_reply(home, request, &group, &by, &target)?;
    let mut forwarded = request.clone();
    forwarded
        .args
        .insert("message_mode".into(), Value::String(message_mode));
    forwarded
        .args
        .insert("reply_to".into(), Value::String(reply_to));
    external_source::prepare_reply(&group, &by, &mut forwarded.args);
    crate::ops::message_metadata::add_reply_snapshot(&target, &mut forwarded.args);
    if recipient_tokens(&forwarded.args).is_empty() && !service_reply {
        forwarded.args.insert(
            "to".into(),
            json!(default_reply_recipients(&group, &by, &target)),
        );
    }
    let routed = routed_reply_recipients(&forwarded.args);
    if !routed.is_empty() {
        reject_remote_reply_route(request)?;
        let cross_group = cross_group_reply_request(home, &forwarded, &target, &routed)?;
        return cross_group_preflight::upload_routed_reply(home, &cross_group);
    }
    let mut data = upload_preflight_data(&forwarded);
    message_validation::normalize(home, &group, Some(&authority_by), &mut data)?;
    crate::ops::messaging_recipients::normalize_chat_preflight_for_service_reply(
        &group,
        &by,
        &mut data,
        false,
        service_reply,
    )?;
    validate_upload_content(request, &data)?;
    object(json!({"ready":true}))
}

pub(super) fn upload_preflight_data(request: &DaemonRequest) -> Map<String, Value> {
    request
        .args
        .iter()
        .filter(|(key, _)| {
            !matches!(
                key.as_str(),
                "group_id" | "by" | "operation" | "has_attachments"
            )
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

pub(in crate::ops) fn validate_upload_content(
    request: &DaemonRequest,
    data: &Map<String, Value>,
) -> Result<(), OpError> {
    let has_text = data
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.trim().is_empty());
    let has_attachments = request
        .args
        .get("has_attachments")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if has_text || has_attachments {
        Ok(())
    } else {
        Err(OpError::new(
            "invalid_args",
            "text or attachments is required",
        ))
    }
}

pub(super) fn preflight_duplicate(event: Event) -> OpResult {
    let result = duplicate_send(event)?;
    object(json!({"ready":false,"duplicate":true,"result":result}))
}
