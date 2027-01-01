//! Reply-request cancellation and explicit message delivery promotion/retry.

use super::*;

pub(in crate::ops) const REQUESTER_REMOVED_REASON: &str = "requester_removed";

pub(super) fn reply_request_cancel(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let source_event_id = required_arg(request, "source_event_id")?;
    let source = find_event(home, &group.group_id, &source_event_id)?;
    let source_message_mode = source
        .data
        .get("dst_message_mode")
        .or_else(|| source.data.get("message_mode"))
        .and_then(Value::as_str);
    if source.kind != "chat.message" || source_message_mode != Some("request_reply") {
        return Err(OpError::new(
            "invalid_source_event",
            "source_event_id must identify a request_reply message",
        ));
    }
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    if by != "user" && by != source.by {
        return Err(OpError::new(
            "permission_denied",
            "only the source sender or user may cancel a reply request",
        ));
    }
    if source.data.contains_key("connect_message") {
        return crate::ops::connect_cancellation::accept(home, request, &group, &source, &by);
    }
    let path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    if let Some(existing) =
        crate::ops::message_idempotency::find_cancellation(&path, &source_event_id)
            .map_err(OpError::io)?
    {
        return object(json!({
            "event":existing,"duplicate":true,"propagation":cancellation::propagate(home, &source, &existing)
        }));
    }
    let event =
        append_local_reply_request_cancel(home, &group.group_id, &source_event_id, &by, None)?;
    object(json!({"event":event,"propagation":cancellation::propagate(home, &source, &event)}))
}

/// Append a local cancellation once the caller has checked authority and duplicates.
pub(in crate::ops) fn append_local_reply_request_cancel(
    home: &HomeLayout,
    group_id: &str,
    source_event_id: &str,
    by: &str,
    removed_actor_id: Option<&str>,
) -> Result<Event, OpError> {
    let mut data = Map::new();
    data.insert("source_event_id".into(), json!(source_event_id));
    if let Some(actor_id) = removed_actor_id {
        data.insert("reason".into(), json!(REQUESTER_REMOVED_REASON));
        data.insert("actor_id".into(), json!(actor_id));
    }
    append(home, group_id, "chat.reply_request.cancelled", by, data)
}

/// Idempotently closes an open local reply request as `system` with a machine-readable reason.
/// Returns `Ok(None)` when the source event already has a cancellation record.
pub(in crate::ops) fn append_system_reply_request_cancel(
    home: &HomeLayout,
    group_id: &str,
    source_event_id: &str,
    reason: &str,
) -> Result<Option<Event>, OpError> {
    let path = store(home)?.ledger_path(group_id).map_err(OpError::io)?;
    if crate::ops::message_idempotency::find_cancellation(&path, source_event_id)
        .map_err(OpError::io)?
        .is_some()
    {
        return Ok(None);
    }
    let mut data = Map::new();
    data.insert("source_event_id".into(), json!(source_event_id));
    data.insert("reason".into(), json!(reason));
    append(
        home,
        group_id,
        "chat.reply_request.cancelled",
        "system",
        data,
    )
    .map(Some)
}

pub(super) fn chet_waiting_error(actor_id: &str) -> OpError {
    let mut error = OpError::new(
        "delivery_blocked",
        format!("{actor_id} waits for the user before it takes more messages"),
    );
    error.details.insert("actor_id".into(), json!(actor_id));
    error
        .details
        .insert("reason".into(), json!("waiting_for_user"));
    error
}

pub(super) fn message_deliver(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let mut group = load(home, request)?;
    let source_event_id = required_arg(request, "source_event_id")?;
    let source = find_event(home, &group.group_id, &source_event_id)?;
    if source.kind != "chat.message" {
        return Err(OpError::new(
            "invalid_source_event",
            "source_event_id must identify a chat.message",
        ));
    }
    if !matches!(
        source.data.get("message_mode").and_then(Value::as_str),
        Some("send" | "request_reply" | "mail")
    ) {
        return Err(OpError::new(
            "legacy_message",
            "historical messages without message_mode cannot be delivered",
        ));
    }
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    if by != "user" && by != source.by {
        return Err(OpError::new(
            "permission_denied",
            "only the source sender or user may request delivery",
        ));
    }
    let actor_ids = request
        .args
        .get("actor_ids")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
        .ok_or_else(|| OpError::new("invalid_actor_ids", "actor_ids must be a non-empty array"))?;
    let force_ambiguous = request
        .args
        .get("force_ambiguous")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ledger_path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let (source_position, generations) =
        cccc_core::ledger::inspect_status(&ledger_path, |_events, positions, generations| {
            positions
                .get(&source.id)
                .copied()
                .map(|pos| (pos, generations.clone()))
        })
        .map_err(OpError::io)?
        .ok_or_else(|| OpError::new("event_not_found", "source event is not in the ledger"))?;
    let mut requested = Vec::new();
    for value in actor_ids {
        let actor_id = value
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| OpError::new("invalid_actor_ids", "actor_ids must contain strings"))?;
        if requested
            .iter()
            .any(|existing: &cccc_contracts::Actor| existing.id == actor_id)
        {
            continue;
        }
        let actor = group
            .actors
            .iter()
            .find(|actor| actor.id == actor_id)
            .ok_or_else(|| OpError::new("unknown_actor", format!("unknown actor: {actor_id}")))?;
        if let Some(retired) = crate::ops::actor_runtime::retirement(home, &group.group_id, actor)
            .map_err(OpError::io)?
        {
            let mut error = OpError::from(retired);
            error.details.insert("actor_id".into(), json!(actor_id));
            return Err(error);
        }
        if !actor.enabled {
            let mut error =
                OpError::new("delivery_blocked", format!("actor is stopped: {actor_id}"));
            error.details.insert("actor_id".into(), json!(actor_id));
            error
                .details
                .insert("reason".into(), json!("actor_disabled"));
            return Err(error);
        }
        if generations
            .get(actor_id)
            .is_some_and(|generation| *generation > source_position)
            || !cccc_core::inbox::is_for_actor(&group, &source, actor_id)
        {
            return Err(OpError::new(
                "event_not_for_actor",
                format!("event is not addressed to actor: {actor_id}"),
            ));
        }
        if by != "user" && crate::ops::chet_members::waits(home, &group.group_id, actor) {
            return Err(chet_waiting_error(actor_id));
        }
        requested.push(actor.clone());
    }
    let actor_ids = requested
        .iter()
        .map(|actor| actor.id.clone())
        .collect::<Vec<_>>();
    if request.args.get("prioritize").and_then(Value::as_bool) == Some(true) {
        if by != "user"
            || source.by != "user"
            || source.data.get("message_mode") == Some(&json!("mail"))
            || force_ambiguous
        {
            return Err(OpError::new(
                "permission_denied",
                "only an outgoing user message can be prioritized",
            ));
        }
        let [actor] = requested.as_slice() else {
            return Err(OpError::new(
                "invalid_actor_ids",
                "choose exactly one recipient",
            ));
        };
        return actor_delivery::prioritize(home, &group, actor, &source);
    }
    let delivery_claims = requested
        .iter()
        .map(|actor| {
            actor_delivery::delivery_transport(home, &group, actor)
                .map(|transport| (actor, transport))
                .map_err(OpError::io)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let targets = actor_delivery::reserve_explicit_deliveries(&group, &source, &delivery_claims)?;
    // Agent-triggered explicit delivery counts toward a Chet's non-human allowance
    // before writing durable claims so Mail + deliver cannot bypass the cap.
    if by != "user" {
        for actor in &requested {
            if crate::ops::chet_members::hear(home, &group, actor, &source)
                != cccc_core::chet_members::Heard::Deliver
            {
                return Err(chet_waiting_error(&actor.id));
            }
        }
    }
    let (claimed, states) = crate::ops::runtime_delivery::claim_deliveries(
        home,
        &group,
        &delivery_claims,
        &source_event_id,
        force_ambiguous,
    )?;
    if !claimed {
        let (actor_id, state) = actor_ids
            .iter()
            .find_map(|actor_id| {
                let state = states.get(actor_id)?;
                (matches!(state.as_str(), "claimed" | "accepted")
                    || (state == "ambiguous" && !force_ambiguous))
                    .then_some((actor_id.as_str(), state.as_str()))
            })
            .unwrap_or((&actor_ids[0], "claimed"));
        let mut error = match state {
            "accepted" => OpError::new(
                "already_delivered",
                format!("message was already accepted for actor: {actor_id}"),
            ),
            "ambiguous" => OpError::new(
                "delivery_ambiguous",
                format!("delivery may already have occurred for actor: {actor_id}"),
            ),
            _ => OpError::new(
                "delivery_in_progress",
                format!("delivery is already in progress for actor: {actor_id}"),
            ),
        };
        error.details.insert("actor_id".into(), json!(actor_id));
        if state == "ambiguous" {
            error
                .details
                .insert("force_ambiguous_required".into(), json!(true));
        }
        return Err(error);
    }
    group = match message_wake::activate_message_targets(home, group, &actor_ids) {
        Ok(group) => group,
        Err(error) => {
            let reason = format!("group resume failed: {}", error.message);
            let mut settlement_error = None;
            for (actor, transport) in &delivery_claims {
                if let Err(settle_error) = crate::ops::runtime_delivery::append_state(
                    home,
                    &source.group_id,
                    &actor.id,
                    &actor.created_at,
                    &source_event_id,
                    transport,
                    crate::ops::runtime_delivery::DeliveryOutcome::Failed(&reason),
                ) {
                    settlement_error.get_or_insert(settle_error);
                }
            }
            return Err(settlement_error.unwrap_or(error));
        }
    };
    actor_delivery::dispatch_preclaimed(home, &group, &source, targets);
    object(json!({
        "event": source,
        "actor_ids": actor_ids,
        "delivery_state": "claimed",
    }))
}
