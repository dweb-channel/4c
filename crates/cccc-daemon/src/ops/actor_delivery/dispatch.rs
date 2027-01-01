use super::*;

/// The caller just appended this source. No retained execution has seen it.
pub fn dispatch(home: &HomeLayout, group: &GroupDoc, event: &Event) -> DispatchReport {
    dispatch_with_origin(home, group, event, DispatchSource::New(None))
}

pub(in crate::ops) fn dispatch_observed_notice(
    home: &HomeLayout,
    group: &GroupDoc,
    event: &Event,
    observed: &crate::session_owner::OwnerObservations,
) {
    dispatch_with_origin(home, group, event, DispatchSource::New(Some(observed)));
}

fn dispatch_with_origin(
    home: &HomeLayout,
    group: &GroupDoc,
    event: &Event,
    source: DispatchSource<'_>,
) -> DispatchReport {
    if !matches!(event.kind.as_str(), "chat.message" | "system.notify") || delivery_closed(group) {
        return report(0, 0, 0);
    }

    if event.kind == "chat.message"
        && event
            .data
            .get("message_mode")
            .and_then(serde_json::Value::as_str)
            == Some("mail")
    {
        return mail_report();
    }

    let targets = group
        .actors
        .iter()
        .filter(|actor| event_targets_actor(group, event, &actor.id))
        .filter(|actor| {
            if configured_for_push(actor) {
                return true;
            }
            let observed = if source.uses_live_target() {
                crate::session_owner::running_target(home, &group.group_id, actor).and_then(
                    |target| {
                        if target.is_some() {
                            Ok(true)
                        } else {
                            running_push_owner(group, actor)
                        }
                    },
                )
            } else {
                source.observe(|| running_push_owner(group, actor))
            };
            match observed {
                Ok(running) => running,
                Err(_) => {
                    if actor.enabled && !held_for_switch(group, actor) {
                        gaps::record(group, actor, Some(event));
                    }
                    false
                }
            }
        })
        .collect::<Vec<_>>();
    let targets = resume_for_person(home, group, event, targets);
    dispatch_to_inner(home, group, event, &targets, false, None, source)
}

/// Only a new message, never a replay, can resume a waiting Chet.
fn resume_for_person<'a>(
    home: &HomeLayout,
    group: &'a GroupDoc,
    event: &Event,
    targets: Vec<&'a Actor>,
) -> Vec<Actor> {
    use cccc_core::chet_members as members;
    if members::from_a_person(event)
        && targets
            .iter()
            .any(|actor| members::find(home, &group.group_id, actor).is_ok_and(|m| m.is_some()))
    {
        let written_to = targets.iter().map(|a| a.id.as_str()).collect::<Vec<_>>();
        let only = (event.by != "user").then_some(written_to.as_slice());
        match members::resume(home, &group.group_id, only) {
            // The new message joins what stayed unread, so it does not overtake it.
            Ok(waited) => {
                for actor in group.actors.iter().filter(|a| waited.contains(&a.id)) {
                    gaps::record(group, actor, None);
                }
            }
            Err(error) => tracing::warn!(%error, "the waiting Chets could not go on"),
        }
    }
    targets.into_iter().cloned().collect()
}

/// Whether work reaches this Actor by push rather than by its own pull. What
/// runs now decides; saved settings apply when nothing does.
pub(in crate::ops) fn receives_push(group: &GroupDoc, actor: &Actor) -> bool {
    configured_for_push(actor) || running_push_owner(group, actor).unwrap_or(false)
}

pub(super) fn configured_for_push(actor: &Actor) -> bool {
    !actor.external_session_id.is_empty()
        || !crate::ops::actor_runtime::is_structured(actor)
        || crate::ops::local_headless::supports(actor)
}

fn running_push_owner(group: &GroupDoc, actor: &Actor) -> std::io::Result<bool> {
    use crate::ops::actor_runtime::{OwnerState, delivery_owner};
    Ok(delivery_owner(&group.group_id, &actor.id)?
        .is_some_and(|owner| owner.state == OwnerState::Running))
}

pub(in crate::ops) fn event_targets_actor(group: &GroupDoc, event: &Event, actor_id: &str) -> bool {
    if inbox::is_targeted_prompt(event) {
        return event
            .data
            .get("target_actor_id")
            .and_then(serde_json::Value::as_str)
            == Some(actor_id);
    }
    inbox::is_for_actor(group, event, actor_id)
}

pub fn dispatch_to(
    home: &HomeLayout,
    group: &GroupDoc,
    event: &Event,
    targets: &[Actor],
    force_ambiguous: bool,
) -> DispatchReport {
    dispatch_to_inner(
        home,
        group,
        event,
        targets,
        force_ambiguous,
        None,
        DispatchSource::Directed,
    )
}

pub(in crate::ops) struct ExplicitDeliveryTargets<'a> {
    routes: &'a [(&'a Actor, &'static str)],
    slots: HashMap<String, DeliverySlot>,
}

/// Reserve all worker slots before writing an explicit claim. A worker that
/// already holds a slot may still be waiting to take its own claim.
pub(in crate::ops) fn reserve_explicit_deliveries<'a>(
    group: &GroupDoc,
    event: &Event,
    routes: &'a [(&'a Actor, &'static str)],
) -> Result<ExplicitDeliveryTargets<'a>, crate::dispatch::OpError> {
    use crate::dispatch::OpError;
    use serde_json::json;

    let mut slots = HashMap::new();
    for (actor, transport) in routes {
        if held_for_switch(group, actor) || is_fenced(&group.group_id, &actor.id) {
            let mut error = OpError::new(
                "delivery_blocked",
                format!("actor is switching runtime: {}", actor.id),
            );
            error.details.insert("actor_id".into(), json!(actor.id));
            error
                .details
                .insert("reason".into(), json!("runtime_switch"));
            return Err(error);
        }
        // The Web Model runtime consumes this claim through wait_next_turn.
        if transport.starts_with("web_model") {
            continue;
        }
        let slot = match DeliverySlot::reserve(&group.group_id, &actor.id, &event.id) {
            Ok(slot) => slot,
            Err(Offer::AlreadyInFlight) => {
                let mut error = OpError::new(
                    "delivery_in_progress",
                    format!("message is already queued for actor: {}", actor.id),
                );
                error.details.insert("actor_id".into(), json!(actor.id));
                return Err(error);
            }
            Err(_) => {
                return Err(OpError::io(std::io::Error::other(
                    "delivery queue unavailable",
                )));
            }
        };
        slots.insert(actor.id.clone(), slot);
    }
    Ok(ExplicitDeliveryTargets { routes, slots })
}

/// Offer work its caller already claimed, each on the channel that claimed it.
pub(in crate::ops) fn dispatch_preclaimed(
    home: &HomeLayout,
    group: &GroupDoc,
    event: &Event,
    claims: ExplicitDeliveryTargets<'_>,
) -> DispatchReport {
    let targets = claims
        .routes
        .iter()
        .map(|(actor, _)| (*actor).clone())
        .collect::<Vec<_>>();
    dispatch_to_inner(
        home,
        group,
        event,
        &targets,
        false,
        Some(claims),
        DispatchSource::Directed,
    )
}

#[derive(Clone, Copy)]
pub(super) enum DispatchSource<'a> {
    New(Option<&'a crate::session_owner::OwnerObservations>),
    Unread(&'static str),
    Directed,
}
impl DispatchSource<'_> {
    fn uses_live_target(self) -> bool {
        matches!(self, Self::New(None))
    }

    fn observe<T>(self, read: impl FnOnce() -> T) -> T {
        match self {
            Self::New(Some(observed)) => observed.with_scope(read),
            _ => read(),
        }
    }

    fn missed(self, group: &GroupDoc, actor: &Actor, event: &Event) {
        match self {
            Self::New(_) => {
                if actor.external_session_id.is_empty() {
                    gaps::record(group, actor, Some(event));
                } else {
                    set_refill(&group.group_id, &actor.id, true);
                }
            }
            Self::Unread(_) => record_member_catchup(group, actor),
            Self::Directed => {}
        }
    }
}

pub(super) struct DispatchOutcome {
    pub(super) report: DispatchReport,
    pub(super) interrupted: bool,
    pub(super) held: bool,
}

fn dispatch_to_inner(
    home: &HomeLayout,
    group: &GroupDoc,
    event: &Event,
    targets: &[Actor],
    force_ambiguous: bool,
    claims: Option<ExplicitDeliveryTargets<'_>>,
    source: DispatchSource<'_>,
) -> DispatchReport {
    dispatch_to_inner_outcome(home, group, event, targets, force_ambiguous, claims, source).report
}

pub(super) fn dispatch_to_inner_outcome(
    home: &HomeLayout,
    group: &GroupDoc,
    event: &Event,
    targets: &[Actor],
    force_ambiguous: bool,
    mut claims: Option<ExplicitDeliveryTargets<'_>>,
    source: DispatchSource<'_>,
) -> DispatchOutcome {
    if delivery_closed(group) {
        return DispatchOutcome {
            report: report(targets.len(), 0, 0),
            interrupted: false,
            held: false,
        };
    }
    let mut queued = 0;
    let mut online = 0;
    let mut interrupted = false;
    let mut held = false;
    let preclaimed = claims.is_some();
    for actor in targets {
        if !actor.enabled || held_for_switch(group, actor) {
            continue;
        }
        let target = if source.uses_live_target() && actor.external_session_id.is_empty() {
            match crate::session_owner::running_target(home, &group.group_id, actor) {
                Ok(target) => target,
                Err(error) => {
                    tracing::debug!(%error, actor_id = %actor.id, "delivery target is not observable");
                    source.missed(group, actor, event);
                    interrupted = true;
                    continue;
                }
            }
        } else {
            None
        };
        // An unread page was checked before it was read, and explicit delivery
        // preflights its whole recipient list before claiming anything.
        if !preclaimed && !matches!(source, DispatchSource::Unread(_)) {
            let retired = || {
                source
                    .observe(|| crate::ops::actor_runtime::retirement(home, &group.group_id, actor))
            };
            match target
                .as_ref()
                .map_or_else(retired, |target| target.observe(retired))
            {
                Ok(Some(_)) => continue,
                Ok(None) => {}
                Err(error) => {
                    tracing::debug!(%error, actor_id = %actor.id, "delivery target is not observable");
                    source.missed(group, actor, event);
                    interrupted = true;
                    continue;
                }
            }
        }
        let observe_pause = || {
            source.observe(|| {
                crate::ops::actor_runtime::confirmation_pause_applies(home, &group.group_id, actor)
            })
        };
        // Leave new events pending while this runtime awaits an explicit
        // retry. Already claimed work must reach the worker to be settled safely.
        if !preclaimed
            && actor.external_session_id.is_empty()
            && target
                .as_ref()
                .map_or_else(observe_pause, |target| target.observe(observe_pause))
                .is_ok_and(|paused| paused)
        {
            continue;
        }
        let (actor_online, unowned) = if matches!(source, DispatchSource::Unread(_)) {
            // The catch-up caller uses only the queued count.
            (false, false)
        } else if !actor.external_session_id.is_empty() {
            (
                crate::ops::local_sessions::connected(home, &actor.external_session_id),
                false,
            )
        } else if target.is_some() {
            (true, false)
        } else {
            use crate::ops::actor_runtime::{OwnerState, delivery_owner};
            match source.observe(|| delivery_owner(&group.group_id, &actor.id)) {
                Ok(Some(owner)) => (owner.state == OwnerState::Running, false),
                Ok(None) => (false, true),
                Err(_) => (false, false),
            }
        };
        if matches!(source, DispatchSource::New(_))
            && gaps::defer_new(home, group, actor, event, unowned)
        {
            continue;
        }
        if actor_online {
            online += 1;
        }
        let claimed_on = claims.as_ref().and_then(|claims| {
            claims
                .routes
                .iter()
                .find(|(claimed, _)| claimed.id == actor.id)
                .map(|(_, transport)| *transport)
        });
        let known_transport = match source {
            DispatchSource::Unread(transport) => Some(transport),
            _ => claimed_on,
        };
        let observe_transport = || source.observe(|| delivery_transport(home, group, actor));
        let transport = match known_transport.map_or_else(
            || {
                target.as_ref().map_or_else(observe_transport, |target| {
                    target.observe(observe_transport)
                })
            },
            Ok,
        ) {
            Ok(transport) => transport,
            Err(error) => {
                tracing::warn!(
                    %error,
                    group_id = %group.group_id,
                    actor_id = %actor.id,
                    "failed to read the Actor's runtime owner"
                );
                source.missed(group, actor, event);
                interrupted = true;
                continue;
            }
        };
        if preclaimed && transport.starts_with("web_model") {
            // Structured Web Model consumers take the durable claim through
            // runtime_wait_next_turn. Do not enqueue the actor on the PTY lane.
            queued += 1;
            continue;
        }
        let claimed = preclaimed || actor.external_session_id.is_empty() || force_ambiguous;
        let slot = if let Some(claims) = &mut claims {
            claims.slots.remove(&actor.id)
        } else if claimed && matches!(source, DispatchSource::Unread(_)) {
            // A live managed worker may be about to reclaim a failed attempt.
            // The unread scan cannot take that claim away from its consumer.
            match DeliverySlot::reserve(&group.group_id, &actor.id, &event.id) {
                Ok(slot) => Some(slot),
                Err(Offer::AlreadyInFlight) => continue,
                Err(_) => {
                    source.missed(group, actor, event);
                    interrupted = true;
                    continue;
                }
            }
        } else {
            None
        };
        // Check before taking a durable claim. The same source can return
        // through unread recovery or a gap after a transient delivery failure.
        if !matches!(source, DispatchSource::Directed)
            && crate::ops::chet_members::hear(home, group, actor, event)
                != cccc_core::chet_members::Heard::Deliver
        {
            held = true;
            continue;
        }
        if claimed && !preclaimed {
            use crate::ops::runtime_delivery::{ClaimResult, claim_new_source, claim_pending};
            let result = if matches!(source, DispatchSource::New(_)) {
                claim_new_source(home, group, actor, &event.id, transport)
            } else {
                claim_pending(home, group, actor, event, transport, force_ambiguous)
            };
            match result {
                Ok(ClaimResult::Claimed) => {}
                Ok(ClaimResult::Terminal(_)) => continue,
                Err(error) => {
                    tracing::warn!(
                        group_id = %group.group_id,
                        actor_id = %actor.id,
                        event_id = %event.id,
                        message = %error.message,
                        "failed to claim runtime delivery"
                    );
                    source.missed(group, actor, event);
                    interrupted = true;
                    continue;
                }
            }
        }
        match offer_delivery(home, group, actor, event, transport, claimed, slot) {
            Offer::Queued => queued += 1,
            Offer::AlreadyInFlight => {}
            Offer::Held => {
                held = true;
                interrupted = true;
            }
            Offer::Refused => {
                interrupted = true;
                if actor.external_session_id.is_empty() {
                    match source {
                        DispatchSource::New(_) => gaps::record(group, actor, Some(event)),
                        DispatchSource::Unread(_) | DispatchSource::Directed => {
                            gaps::record(group, actor, None);
                        }
                    }
                }
            }
        }
    }
    DispatchOutcome {
        report: report(targets.len(), online, queued),
        interrupted,
        held,
    }
}

/// Process-owned jobs have passed the durable claim check for this attempt.
/// The previous daemon's live claims are reconciled by recovery outside this queue.
pub(super) fn offer_delivery(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    event: &Event,
    transport: &'static str,
    claimed: bool,
    slot: Option<DeliverySlot>,
) -> Offer {
    let slot = match slot {
        Some(slot) => Ok(slot),
        None => DeliverySlot::reserve(&group.group_id, &actor.id, &event.id),
    };
    let offered = match &slot {
        Ok(_) => enqueue(DeliveryJob {
            home: home.clone(),
            group: group.clone(),
            actor: actor.clone(),
            event: event.clone(),
            claimed,
            transport,
        }),
        Err(offer) => *offer,
    };
    if offered == Offer::Queued
        && let Ok(slot) = slot
    {
        slot.transfer();
        return offered;
    }
    if offered == Offer::Refused {
        if claimed
            && let Err(error) = crate::ops::runtime_delivery::append_state_with_owner(
                home,
                &group.group_id,
                &actor.id,
                &actor.created_at,
                &event.id,
                transport,
                crate::ops::runtime_delivery::DeliveryOutcome::Unsubmitted(
                    "daemon delivery queue did not accept the event",
                ),
                crate::ops::runtime_delivery::OwnerAcknowledgement::NotOffered,
            )
        {
            tracing::warn!(message = %error.message, "failed to record rejected runtime delivery");
        }
        if !actor.external_session_id.is_empty() {
            set_refill(&group.group_id, &actor.id, true);
        }
    }
    offered
}
