//! Cross-group messaging, reply routing, and relay destination validation.

use super::*;

pub(super) fn send_cross_group(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    send_cross_group_with_reply(home, request, None)
}

/// The parent a direct cross-group send names in its own Group, a short ID
/// resolved to the full one. An ID this Group does not hold is kept as given,
/// with its existing meaning; an ambiguous prefix or a read failure is an error.
pub(in crate::ops) fn direct_send_parent(
    home: &HomeLayout,
    request: &DaemonRequest,
) -> Result<Option<String>, OpError> {
    let given = string_arg(request, "reply_to")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    match crate::ops::event_prefix::full_reply_target(home, request) {
        Ok(resolved) => Ok(resolved.or(given)),
        Err(error) if error.code == "event_not_found" => Ok(given),
        Err(error) => Err(error),
    }
}

/// An accepted direct cross-group send keeps the parent it was accepted with,
/// named as given or by its resolved full ID. A retry naming it as accepted
/// replays without resolving anything again.
pub(in crate::ops) fn reject_changed_parent(
    home: &HomeLayout,
    accepted: &Event,
    request: &DaemonRequest,
) -> Result<(), OpError> {
    let parent = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let accepted_parent = parent(accepted.data.get("reply_to"));
    if accepted_parent == parent(request.args.get("reply_to"))
        || accepted_parent == direct_send_parent(home, request)?
    {
        return Ok(());
    }
    Err(reply_target_conflict())
}

pub(super) fn reply_target_conflict() -> OpError {
    OpError::new(
        "idempotency_conflict",
        "client_id was already accepted for a different reply target",
    )
}

/// An accepted cross-group send may complete only toward the local destination
/// it was accepted for; a Connect record with the same client ID is another.
pub(in crate::ops) fn reject_other_destination(
    accepted: &Event,
    destination_id: &str,
) -> Result<(), OpError> {
    if accepted.data.get("dst_group_id").and_then(Value::as_str) == Some(destination_id)
        && !accepted.data.contains_key("connect_message")
        && !accepted.data.contains_key("dst_instance_id")
    {
        return Ok(());
    }
    Err(OpError::new(
        "idempotency_conflict",
        "client_id was already accepted for a different destination",
    ))
}

/// A new direct send replying to this Group's own record of a message it sent
/// to the same destination continues that destination's thread, whose parent
/// there is the copy the transport delivered. Writes that parent and the quote
/// into the outgoing `data` and returns the local parent; any other parent
/// keeps its existing meaning. Upload preflight and the send share this step.
pub(in crate::ops) fn map_own_relay_reply(
    home: &HomeLayout,
    request: &DaemonRequest,
    source_id: &str,
    destination: &GroupDoc,
    data: &mut Map<String, Value>,
) -> Result<Option<String>, OpError> {
    let destination_id = destination.group_id.as_str();
    let Some(local_parent) = direct_send_parent(home, request)? else {
        return Ok(None);
    };
    let parent = match find_event(home, source_id, &local_parent) {
        Ok(parent) => parent,
        Err(error) if error.code == "event_not_found" => return Ok(None),
        Err(error) => return Err(error),
    };
    if parent.kind != "chat.message"
        || parent.data.contains_key("connect_message")
        || parent.data.contains_key("dst_instance_id")
        || parent.data.get("dst_group_id").and_then(Value::as_str) != Some(destination_id)
    {
        return Ok(None);
    }
    // It is a reply in that thread, so it takes a reply's modes.
    if !string_arg(request, "message_mode")
        .map(|mode| mode.trim().to_ascii_lowercase())
        .is_none_or(|mode| mode.is_empty() || matches!(mode.as_str(), "send" | "mail"))
    {
        return Err(OpError::new(
            "invalid_message_mode",
            "reply message_mode must be send or mail",
        ));
    }
    // The destination's own ledger must show this delivery: from this Group,
    // by the same author, to the recipients the source record names.
    let recipients = |value: Option<&Value>| -> std::collections::BTreeSet<String> {
        value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    // Records from before `dst_to` kept the destination recipients in `to`.
    // A bare `user` there may be this Group's audit audience, so it proves none.
    let sent_to = match parent.data.get("dst_to") {
        Some(recipients) => Some(recipients),
        None => parent.data.get("to").filter(|recipients| {
            !recipients
                .as_array()
                .into_iter()
                .flatten()
                .any(|id| matches!(id.as_str(), Some("user" | "@user")))
        }),
    };
    let prefix = format!("{source_id}::");
    let copy = crate::ops::message_idempotency::find_relay(home, destination_id, &parent.id)
        .map_err(crate::ops::message_idempotency::relation_unconfirmed)?;
    // Older versions recorded the source before a shared destination refused
    // the qualified sender. An explicit user follow-up may start the far side
    // of that thread, but never replay the undelivered message or its files.
    if copy.is_none()
        && message_validation::can_continue_local_record(request, destination, &parent)
    {
        data.insert("reply_to".into(), Value::Null);
        data.remove("quote_text");
        return Ok(Some(parent.id));
    }
    let copy = copy
        .filter(|copy| {
            copy.data.get("src_group_id").and_then(Value::as_str) == Some(source_id)
                && copy.by.strip_prefix(&prefix).unwrap_or(&copy.by) == parent.by
                && sent_to.is_some_and(|sent_to| {
                    recipients(copy.data.get("to")) == recipients(Some(sent_to))
                })
        })
        .ok_or_else(|| {
            OpError::new(
                "reply_target_unavailable",
                "the replied-to message has no delivered copy in the destination group; nothing was sent",
            )
        })?;
    data.insert("reply_to".into(), json!(copy.id));
    crate::ops::message_metadata::add_cross_group_reply_snapshot(&parent, data);
    Ok(Some(parent.id))
}

pub(super) fn send_cross_group_with_reply(
    home: &HomeLayout,
    request: &DaemonRequest,
    source_reply_to: Option<&str>,
) -> OpResult {
    reject_host_provenance(&request.args)?;
    reply_questions::reject_fields(&request.args, "a cross-group message")?;
    let source = load(home, request)?;
    let destination_id = required_arg(request, "dst_group_id")?;
    let by = string_arg(request, "by")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "user".into());
    cccc_core::permissions::require_group_member(&source, &by)
        .map_err(|error| OpError::new("permission_denied", error.to_string()))?;
    let text = string_arg(request, "text").unwrap_or_default();
    let attachments = request
        .args
        .get("attachments")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let existing_source = crate::ops::message_idempotency::find(
        home,
        &source.group_id,
        "chat.message",
        &by,
        &request.args,
    )
    .map_err(crate::ops::message_idempotency::not_checked)?;
    // An accepted message replays from its record, so only new content is checked.
    if existing_source.is_none()
        && text.trim().is_empty()
        && attachments
            .as_array()
            .is_none_or(|attachments| attachments.is_empty())
    {
        return Err(OpError::new(
            "invalid_args",
            "text or attachments is required",
        ));
    }
    if let Some(event) = &existing_source {
        reject_other_destination(event, &destination_id)?;
        // A routed reply arrives with both parents resolved and its
        // conflicts checked; a direct send keeps the parent it was accepted with.
        if source_reply_to.is_none() {
            reject_changed_parent(home, event, request)?;
        }
    }
    let destination = store(home)?
        .load(&destination_id)
        .map_err(OpError::not_found)?;
    if let Some(source_event) = existing_source.as_ref()
        && let Some(event) = crate::ops::message_idempotency::find_relay(
            home,
            &destination.group_id,
            &source_event.id,
        )
        .map_err(crate::ops::message_idempotency::copy_unconfirmed)?
    {
        return object(json!({
            "source_event":source_event,
            "event":event,
            "src_event":source_event,
            "dst_event":event,
            "transport":"local",
            "duplicate":true
        }));
    }
    reject_chet_cross_group(home, request, &by)?;

    let destination_by = format!("{}::{}", source.group_id, by);
    let mut delivery_data: Map<String, Value> = existing_source.as_ref().map_or_else(
        || {
            request
                .args
                .iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "group_id" | "by" | "dst_group_id" | "dst_reply_to"
                    )
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        },
        |event| event.data.clone(),
    );
    let mut mapped_parent = None;
    if existing_source.is_none() {
        crate::ops::message_metadata::add_sender_snapshot(&source, &by, &mut delivery_data);
        if source_reply_to.is_none() {
            mapped_parent = map_own_relay_reply(
                home,
                request,
                &source.group_id,
                &destination,
                &mut delivery_data,
            )?;
        }
    }
    let source_reply_to = source_reply_to.or(mapped_parent.as_deref());
    if let Some(record) = &existing_source {
        // The accepted source event is authoritative on a relay retry.
        message_validation::check_pending_relay(home, &source.group_id, &destination, record)?;
        delivery_data.remove("require_peer_insight");
        if let Some(destination_recipients) = delivery_data.remove("dst_to") {
            delivery_data.insert("to".into(), destination_recipients);
        }
        if let Some(destination_message_mode) = delivery_data.remove("dst_message_mode") {
            delivery_data.insert("message_mode".into(), destination_message_mode);
        }
        if let Some(destination_reply_to) = delivery_data.remove("dst_reply_to") {
            delivery_data.insert("reply_to".into(), destination_reply_to);
        }
    }
    delivery_data.remove("transport");
    // Captured port authority was checked before dispatch; it is never stored
    // with the source record or the copy.
    delivery_data.remove("_cccc_native_binding");
    delivery_data.remove("_cccc_web_binding");
    // A source event copied for relay is not an attestation about the
    // destination Group, even when the source was authored by Chet.
    delivery_data.remove(cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD);
    if let Some(origin) = request.args.get(cccc_core::voice_notifications::ORIGIN_ARG) {
        delivery_data.insert(
            cccc_core::voice_notifications::ORIGIN_ARG.into(),
            origin.clone(),
        );
    }
    delivery_data.remove("dst_group_id");
    delivery_data.remove("to_group_id");
    // The destination's normal send must not reject its scope after the source
    // audit has already been recorded. Blob references are placed below.
    message_validation::normalize_cross_group(
        home,
        &source.group_id,
        &destination,
        &mut delivery_data,
    )?;
    // A relay retry re-verifies from the accepted source event's records.
    let attachments = cross_group_attachments::verify(home, &source.group_id, &mut delivery_data)?;
    crate::ops::messaging_recipients::apply_cross_group_recipient(
        &destination,
        &mut delivery_data,
    )?;
    crate::ops::messaging_recipients::normalize_chat_data(
        &destination,
        &destination_by,
        &mut delivery_data,
        false,
    )?;
    message_validation::check_local_destination(&destination, delivery_data.get("to"))?;
    message_validation::check_reply_registrations(
        home,
        &destination,
        delivery_data.get("reply_to"),
        delivery_data.get("to"),
    )?;

    // Files are placed before either entry so the destination copy never
    // references a blob its Group cannot read.
    attachments.place(home, &destination.group_id)?;
    let source_event = if let Some(existing) = existing_source {
        existing
    } else {
        let mut source_data = delivery_data.clone();
        let destination_recipients = source_data.get("to").cloned().unwrap_or_else(|| json!([]));
        let destination_message_mode = source_data
            .get("message_mode")
            .cloned()
            .unwrap_or_else(|| json!("send"));
        source_data.insert("to".into(), json!(["user"]));
        source_data.insert("message_mode".into(), json!("send"));
        source_data.insert("dst_to".into(), destination_recipients);
        source_data.insert("dst_message_mode".into(), destination_message_mode);
        source_data.insert("dst_group_id".into(), json!(destination.group_id));
        if let Some(local_parent) = source_reply_to
            && let Some(remote_parent) = source_data.insert("reply_to".into(), json!(local_parent))
        {
            source_data.insert("dst_reply_to".into(), remote_parent);
        }
        // A reply quotes a private relay. Do not publish that quote to other replicas.
        if source_reply_to.is_some() {
            append_in_scope(
                home,
                &source.group_id,
                "chat.message",
                &by,
                source_data,
                String::new(),
                MessageOrigin::LocalRelay,
            )?
        } else {
            append(home, &source.group_id, "chat.message", &by, source_data)?
        }
    };

    let mut forwarded = request.clone();
    forwarded.args = delivery_data;
    forwarded
        .args
        .insert("group_id".into(), json!(destination.group_id));
    forwarded.args.insert("by".into(), json!(destination_by));
    forwarded
        .args
        .insert("src_group_id".into(), json!(source.group_id));
    forwarded
        .args
        .insert("src_event_id".into(), json!(source_event.id));
    // The source is recorded by now, so an unchecked destination key means the
    // copy is unconfirmed rather than that nothing was written.
    let destination_response = send_with_audience_policy(
        home,
        &forwarded,
        "chat.message",
        MessageOrigin::LocalRelay,
        None,
        false,
    )
    .map_err(crate::ops::message_idempotency::copy_unconfirmed_after_source)?;
    object(json!({
        "source_event":source_event,
        "event":destination_response.get("event"),
        "src_event":source_event,
        "dst_event":destination_response.get("event"),
        "transport":"local"
    }))
}

// Default local user sends without explicit recipients (including quoted sends)
// to this replica's local foreman when available; without one, empty `to` falls
// back to a people-only shared group chat.
pub(super) fn apply_local_default(
    home: &HomeLayout,
    group: &GroupDoc,
    by: &str,
    data: &mut Map<String, Value>,
) {
    if by == "user"
        && data
            .get("message_mode")
            .and_then(Value::as_str)
            .map(str::trim)
            == Some("send")
        && data
            .get("to")
            .is_none_or(|to| to.is_null() || to.as_array().is_some_and(Vec::is_empty))
        && ![
            "src_group_id",
            "src_event_id",
            "dst_group_id",
            "dst_to",
            "transport",
            "question",
        ]
        .iter()
        .any(|key| data.get(*key).is_some_and(|v| !v.is_null() && v != ""))
        && let Some(id) = crate::ops::group_runtime::local_foreman_id(home, group)
    {
        data.insert("to".into(), json!([id]));
    }
}

/// A session on another computer is admitted to one Group: a reply that would
/// leave it, back to a Connect peer or to the local Group a message came from,
/// is refused. The binding is set by the MCP router, never by the caller.
pub(super) fn reject_remote_reply_route(request: &DaemonRequest) -> Result<(), OpError> {
    let remote = request
        .args
        .get("_cccc_native_binding")
        .and_then(|binding| binding.get("source_id"))
        .and_then(Value::as_str)
        .is_some_and(cccc_core::session_nodes::is_remote_source);
    if remote {
        return Err(OpError::new(
            "permission_denied",
            "A session on another computer replies only within the Group it was added to",
        ));
    }
    Ok(())
}

pub(super) fn routed_reply_recipients(args: &Map<String, Value>) -> Vec<(String, String)> {
    recipient_tokens(args)
        .iter()
        .filter_map(|token| {
            token
                .split_once("::")
                .map(|(group, actor)| (group.to_owned(), actor.to_owned()))
        })
        .filter(|(group, actor)| !group.is_empty() && !actor.is_empty())
        .collect()
}

/// Check the reply route under the source Group permit. A cross-Group reply
/// reacquires global ownership before the handler revalidates the route.
pub(crate) fn reply_crosses_groups(home: &HomeLayout, request: &DaemonRequest) -> bool {
    let Some(group_id) = request.args.get("group_id").and_then(Value::as_str) else {
        return false;
    };
    let Some(reply_to) = request.args.get("reply_to").and_then(Value::as_str) else {
        return false;
    };
    // Choose the permit from the same parent the handler will resolve.
    let full = crate::ops::event_prefix::full_reply_target(home, request)
        .ok()
        .flatten();
    let Ok(event) = find_event(home, group_id, full.as_deref().unwrap_or(reply_to)) else {
        return false;
    };
    if event.data.contains_key("connect_message") {
        return false;
    }
    if !recipient_tokens(&request.args).is_empty() {
        return !routed_reply_recipients(&request.args).is_empty();
    }
    event.data.contains_key("src_group_id")
}

/// The one origin Group a routed reply may go back to.
pub(super) fn cross_group_reply_request(
    home: &HomeLayout,
    forwarded: &DaemonRequest,
    target: &Event,
    routed: &[(String, String)],
) -> Result<DaemonRequest, OpError> {
    if routed.len() != recipient_tokens(&forwarded.args).len() {
        return Err(OpError::new(
            "invalid_recipient",
            "replies cannot mix local and cross-group recipients",
        ));
    }
    let mut destinations = routed
        .iter()
        .map(|(group_id, _)| group_id.clone())
        .collect::<Vec<_>>();
    destinations.sort();
    destinations.dedup();
    if destinations.len() != 1 {
        return Err(OpError::new(
            "invalid_recipient",
            "cross-group replies target one origin group",
        ));
    }
    if target.data.get("src_group_id").and_then(Value::as_str) != Some(&destinations[0]) {
        return Err(OpError::new(
            "invalid_recipient",
            "cross-group replies must address the original source group",
        ));
    }
    // Provenance fields are caller-supplied message data and grant nothing
    // alone. Only the origin Group's ledger proves it sent this message here;
    // callers of the replying Group cannot write that record.
    let source_event_id = target
        .data
        .get("src_event_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    // The parent must also be the copy the transport delivered here: a manual
    // forward naming the same source is this Group's own message. A link that
    // is read and absent is refused below; a read error proves neither way.
    let delivered =
        crate::ops::message_idempotency::find_event(home, &destinations[0], source_event_id)
            .map_err(crate::ops::message_idempotency::relation_unconfirmed)?
            .is_some_and(|source| {
                source.data.get("dst_group_id").and_then(Value::as_str) == Some(&target.group_id)
            })
            && crate::ops::message_idempotency::find_relay(home, &target.group_id, source_event_id)
                .map_err(crate::ops::message_idempotency::relation_unconfirmed)?
                .is_some_and(|copy| copy.id == target.id);
    if !delivered {
        return Err(OpError::new(
            "invalid_recipient",
            "the reply target is not a delivery from that group",
        ));
    }
    // Preflight and delivery must both validate the IDs against the same
    // parent in the origin Group before resolving any display names.
    let mut request = forwarded.clone();
    external_source::remove(&mut request.args);
    request
        .args
        .insert("dst_group_id".into(), json!(destinations.remove(0)));
    request.args.insert(
        "to".into(),
        json!(routed.iter().map(|(_, actor)| actor).collect::<Vec<_>>()),
    );
    request
        .args
        .insert("reply_to".into(), json!(source_event_id));
    crate::ops::message_metadata::add_cross_group_reply_snapshot(target, &mut request.args);
    Ok(request)
}

pub(super) fn reply_cross_group(
    home: &HomeLayout,
    forwarded: &DaemonRequest,
    target: &Event,
    routed: &[(String, String)],
) -> OpResult {
    let request = cross_group_reply_request(home, forwarded, target, routed)?;
    let mut result = send_cross_group_with_reply(home, &request, Some(&target.id))?;
    // reply returns the caller's local event, as it does for local and Connect replies.
    if let Some(event) = result.get("source_event").cloned() {
        result.insert(
            "message_mode".into(),
            event["data"]["dst_message_mode"].clone(),
        );
        result.insert("event".into(), event);
    }
    Ok(result)
}
