//! Delivery submission, event lookup, execution facts, and acknowledgement.

use super::*;

pub(super) fn pty_snapshot_matches(
    snapshot: &ActorSnapshot,
    actor_created_at: &str,
    expected: &cccc_runtime::SessionStatus,
) -> bool {
    expected.running
        && snapshot.actor.group_id == expected.group_id
        && snapshot.actor.actor_id == expected.actor_id
        && snapshot.actor.actor_created_at == actor_created_at
        && snapshot.actor.generation.as_deref() == Some(expected.started_at.as_str())
        && snapshot.terminal.as_ref().is_some_and(|terminal| {
            terminal.running
                && terminal.pid == expected.pid
                && terminal.started_at == expected.started_at
        })
}

#[allow(clippy::too_many_arguments)]
pub(in crate::session_owner) fn submit(
    home: &HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &cccc_contracts::Actor,
    events: &[cccc_contracts::Event],
    text: &str,
    cancelled: &std::sync::atomic::AtomicBool,
    started: &std::sync::atomic::AtomicBool,
    target: Option<&OwnedTarget>,
    expected_pty: Option<&cccc_runtime::SessionStatus>,
    steer: Option<&crate::ops::local_headless::TurnTarget>,
) -> io::Result<serde_json::Value> {
    let controller = for_home(home)?;
    let (client, snapshot) = match target {
        Some(target) => {
            if !Arc::ptr_eq(&controller, &target.controller)
                || target.snapshot.actor.group_id != group.group_id
                || target.snapshot.actor.actor_id != actor.id
                || target.snapshot.actor.actor_created_at != actor.created_at
            {
                return Err(io::Error::other(
                    "delivery target no longer matches the member",
                ));
            }
            target.require_registration()?;
            (target.registration.client.clone(), target.snapshot.clone())
        }
        None => observe_member(clients_for_observation(home)?, &group.group_id, &actor.id)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "member has no owner"))?,
    };
    if let Some(expected) = expected_pty
        && !pty_snapshot_matches(&snapshot, &actor.created_at, expected)
    {
        return Ok(serde_json::json!({
            "backend": "pty",
            "outcome": "not_written",
            "reason": cccc_runtime::PtyHandoffReason::SessionChanged.to_string(),
        }));
    }
    let source = OperationSource {
        actor: snapshot.actor.clone(),
        event_ids: events.iter().map(|event| event.id.clone()).collect(),
        input_sha256: format!("{:x}", Sha256::digest(text.as_bytes())),
    };
    let source_key = source.clone();
    let known = {
        let deliveries = controller.deliveries.lock().map_err(poisoned)?;
        let known = deliveries.get(&source_key).cloned();
        if target.is_some()
            && ((known
                .as_ref()
                .is_some_and(|operation| operation.instance != client.address.instance))
                || deliveries.keys().any(|previous| {
                    previous != &source_key
                        && same_member(&previous.actor, &source.actor)
                        && previous
                            .event_ids
                            .iter()
                            .any(|id| source.event_ids.contains(id))
                }))
        {
            started.store(true, Ordering::Release);
            return Err(io::Error::other(
                "an earlier delivery attempt still owns this source",
            ));
        }
        known
    };
    let operation = match known {
        Some(operation) => {
            started.store(true, Ordering::Release);
            operation
        }
        None => {
            let existing = client.find(&source)?;
            if existing.len() > 1 {
                return Err(io::Error::other(
                    "multiple executions match the same delivery",
                ));
            }
            if let Some(operation) = existing.into_iter().next() {
                started.store(true, Ordering::Release);
                controller
                    .deliveries
                    .lock()
                    .map_err(poisoned)?
                    .insert(source_key.clone(), operation.clone());
                operation
            } else {
                if snapshot
                    .terminal
                    .as_ref()
                    // Managed viewers report a zero-input result through their
                    // own submission, including its durable acknowledgement.
                    .is_some_and(|terminal| {
                        terminal.launch.is_some()
                            && terminal.running
                            && terminal.startup_input_pending
                    })
                {
                    return Ok(
                        serde_json::json!({"backend":"pty","outcome":"not_written","reason":"waiting for terminal startup input"}),
                    );
                }
                if cancelled.load(Ordering::Acquire) {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "controller is stopping before submission",
                    ));
                }
                let mutation = Mutation::Submit {
                    steer: steer.cloned(),
                    source,
                    group: Box::new(group.clone()),
                    actor: Box::new(actor.clone()),
                    events: events.to_vec(),
                    text: text.into(),
                };
                let admitted = client.mutate_tracked(mutation, |operation| {
                    let mut deliveries = controller.deliveries.lock().map_err(poisoned)?;
                    if deliveries.len() >= 4096 {
                        return Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "controller delivery fact capacity is full",
                        ));
                    }
                    deliveries.insert(source_key.clone(), operation.clone());
                    started.store(true, Ordering::Release);
                    Ok(())
                });
                match admitted {
                    Ok(operation) => operation,
                    Err(error) => {
                        // A framed admission rejection is definitive; a broken
                        // exchange is not. Retain its pre-write operation ID.
                        if error.get_ref().is_some_and(|cause| cause.is::<Failure>()) {
                            controller
                                .deliveries
                                .lock()
                                .map_err(poisoned)?
                                .remove(&source_key);
                            started.store(false, Ordering::Release);
                        }
                        return Err(error);
                    }
                }
            }
        }
    };
    // If an earlier exchange broke, fence its old buffered stream before asking
    // whether its known sequence was ever admitted. Never submit a replacement.
    client.take_control()?;
    loop {
        match client.query(&operation)? {
            OperationState::Finished { result } => {
                let result = result.map_err(io::Error::other)?;
                let not_started = result.get("started").and_then(serde_json::Value::as_bool)
                    == Some(false)
                    && matches!(
                        result.get("outcome").and_then(serde_json::Value::as_str),
                        Some("Deferred" | "Incomplete")
                    );
                let not_written = result.get("backend").and_then(serde_json::Value::as_str)
                    == Some("pty")
                    && result.get("outcome").and_then(serde_json::Value::as_str)
                        == Some("not_written");
                if not_started || not_written {
                    let is_busy = not_started
                        && result
                            .get("reason_code")
                            .and_then(serde_json::Value::as_str)
                            == Some(crate::ops::runtime_delivery::ACTOR_BUSY_CODE);
                    for event in events {
                        use crate::ops::runtime_delivery::{
                            ACTOR_BUSY_CODE, ACTOR_BUSY_REASON, DeliveryOutcome,
                            OwnerAcknowledgement, append_state_with_owner,
                        };
                        let record = if is_busy {
                            DeliveryOutcome::Unsubmitted(ACTOR_BUSY_REASON)
                                .with_reason_code(Some(ACTOR_BUSY_CODE))
                        } else {
                            DeliveryOutcome::Unsubmitted(
                                "owner operation ended before native input was written",
                            )
                            .into()
                        };
                        append_state_with_owner(
                            home,
                            &group.group_id,
                            &actor.id,
                            &actor.created_at,
                            &event.id,
                            match result.get("backend").and_then(serde_json::Value::as_str) {
                                Some("deepseek") => "deepseek",
                                Some("managed") => "managed_session",
                                _ => "pty",
                            },
                            record,
                            OwnerAcknowledgement::KnownAttempt,
                        )
                        .map_err(|error| io::Error::other(error.message))?;
                    }
                }
                return Ok(result);
            }
            OperationState::NotAdmitted => {
                controller
                    .deliveries
                    .lock()
                    .map_err(poisoned)?
                    .remove(&source_key);
                started.store(false, Ordering::Release);
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "prior operation was terminally not admitted",
                ));
            }
            OperationState::Unknown => {
                return Err(io::Error::other(
                    "delivery outcome is unknown; input was not replayed",
                ));
            }
            OperationState::Pending => {}
        }
        if cancelled.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "controller stopped observing retained execution",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub(in crate::session_owner) fn find_event(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
) -> io::Result<Vec<(Arc<Client>, ExecutionFact)>> {
    let controller = for_home(home)?;
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    let mut facts = Vec::new();
    for client in clients {
        facts.extend(
            client
                .find_event(group, actor, created, event)?
                .into_iter()
                .map(|fact| (client.clone(), fact)),
        );
    }
    Ok(facts)
}

pub(in crate::session_owner) fn event_facts(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
    allow_lookup: bool,
) -> io::Result<Vec<(Arc<Client>, ExecutionFact)>> {
    let controller = for_home(home)?;
    let known = controller
        .deliveries
        .lock()
        .map_err(poisoned)?
        .iter()
        .filter(|(source, _)| {
            source.actor.group_id == group
                && source.actor.actor_id == actor
                && source.actor.actor_created_at == created
                && source.event_ids.iter().any(|id| id == event)
        })
        .map(|(source, operation)| (source.clone(), operation.clone()))
        .collect::<Vec<_>>();
    if known.is_empty() {
        return if allow_lookup {
            find_event(home, group, actor, created, event)
        } else {
            Ok(Vec::new())
        };
    }
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    known
        .into_iter()
        .map(|(source, operation)| {
            let client = clients
                .iter()
                .find(|client| client.address.instance == operation.instance)
                .cloned()
                .ok_or_else(|| io::Error::other("known execution owner is unavailable"))?;
            let state = client.query(&operation)?;
            Ok((
                client,
                ExecutionFact {
                    source,
                    operation,
                    state,
                },
            ))
        })
        .collect()
}

pub(in crate::session_owner) enum DeliveryLookup {
    AllOwners,
    KnownAttempt,
    RetryableSource,
}

pub(in crate::session_owner) fn acknowledge_event(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
    lookup: DeliveryLookup,
) -> io::Result<()> {
    let document = cccc_core::GroupStore::new(home.clone())?.load(group)?;
    if !document
        .actors
        .iter()
        .any(|candidate| candidate.id == actor && candidate.created_at == created)
    {
        return Ok(());
    }
    let mut facts = event_facts(
        home,
        group,
        actor,
        created,
        event,
        matches!(lookup, DeliveryLookup::AllOwners),
    )?;
    if facts.is_empty() && matches!(lookup, DeliveryLookup::RetryableSource) {
        // The durable receipt already proves no native input. Reclaim a retained
        // fact on the next target in case it would otherwise match this retry.
        // A different owner cannot match the new target's execution source.
        let controller = for_home(home)?;
        if let Some(entry) = controller.registration(group, actor)?
            && !entry.start_pending
            && entry.actor.actor_created_at == created
        {
            let client = &entry.client;
            facts.extend(
                client
                    .find_event(group, actor, created, event)?
                    .into_iter()
                    .map(|fact| (client.clone(), fact)),
            );
        } else {
            facts = find_event(home, group, actor, created, event)?;
        }
    }
    for (client, fact) in facts {
        if matches!(fact.state, OperationState::Pending) {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "the original delivery attempt is still executing",
            ));
        }
        if !matches!(fact.state, OperationState::Finished { .. }) {
            continue;
        }
        let settled = fact.source.event_ids.iter().all(|id| {
            cccc_core::inbox::delivery_states(home, &document, &[actor.into()], id).is_ok_and(
                |states| {
                    states.get(actor).is_some_and(|(state, _)| {
                        matches!(
                            state.as_str(),
                            "accepted" | "failed" | "withdrawn" | "ambiguous"
                        )
                    })
                },
            )
        });
        if settled {
            client.acknowledge(&fact.operation)?;
            for controller in controllers().lock().map_err(poisoned)?.values() {
                controller
                    .deliveries
                    .lock()
                    .map_err(poisoned)?
                    .retain(|_, operation| operation != &fact.operation);
            }
            retire_after_acknowledgement(&client);
        }
    }
    Ok(())
}
