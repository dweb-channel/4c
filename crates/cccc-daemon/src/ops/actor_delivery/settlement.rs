use super::*;

fn record_completion(completion: DeliveryCompletion) {
    if let Ok(mut queue) = completions().lock() {
        if queue.len() >= COMPLETION_CAPACITY {
            if let Some(dropped) = queue.pop_front() {
                clear_in_flight(|item| {
                    item.0 == dropped.group_id
                        && item.1 == dropped.actor_id
                        && item.2 == dropped.event_id
                });
            }
            tracing::warn!("PTY delivery completion queue reached capacity");
        }
        queue.push_back(completion);
    }
}

pub(in crate::ops) fn complete_job(job: &DeliveryJob, evidence: Option<DeliveryEvidence>) {
    finish_job(job, CompletedDelivery::Accepted(evidence));
}

pub(in crate::ops) fn finish_job(job: &DeliveryJob, outcome: CompletedDelivery) {
    finish_job_with_owner(
        job,
        outcome,
        crate::ops::runtime_delivery::OwnerAcknowledgement::KnownAttempt,
    );
}

/// Returns whether the failure belongs to this member. A Foreman-only
/// candidate without a claim must recheck its audience before writing, even
/// when preflight failed without touching a receiver.
pub(in crate::ops) fn finish_native_before_submit_failure(
    job: &DeliveryJob,
    group: &GroupDoc,
    reason: DeliveryReason,
) -> std::io::Result<bool> {
    use crate::ops::runtime_delivery::{
        OwnerAcknowledgement, append_state_with_owner, latest_state, with_delivery_lock,
    };
    if job.claimed {
        finish_job(job, CompletedDelivery::Failed(reason));
        return Ok(true);
    }
    let foreman_only = inbox::is_foreman_only_delivery(&job.event);
    let finish = || {
        let already_closed = foreman_only
            && inbox::foreman_delivery_closed_elsewhere(
                &job.home,
                group,
                &job.actor.id,
                &job.event,
            )?;
        let latest = latest_state(&job.home, &group.group_id, &job.actor.id, &job.event.id)
            .map_err(|error| std::io::Error::other(error.message))?;
        if already_closed
            || latest.is_some_and(|(state, _)| {
                matches!(
                    state.as_str(),
                    "claimed" | "accepted" | "ambiguous" | "withdrawn"
                )
            })
        {
            release_in_flight(job);
            return Ok(false);
        }
        if foreman_only {
            // If the ledger cannot take this write, retry the candidate with
            // its source. A queued failure alone cannot recheck that source.
            append_state_with_owner(
                &job.home,
                &group.group_id,
                &job.actor.id,
                &job.actor.created_at,
                &job.event.id,
                job.transport,
                DeliveryOutcome::Failed(&reason.text).with_reason_code(reason.code.as_deref()),
                OwnerAcknowledgement::NotOffered,
            )
            .map_err(|error| std::io::Error::other(error.message))?;
            release_in_flight(job);
        } else {
            finish_job(job, CompletedDelivery::Failed(reason));
        }
        Ok(true)
    };
    if foreman_only {
        with_delivery_lock(&job.home, &group.group_id, finish)
    } else {
        finish()
    }
}

pub(in crate::ops) fn finish_job_with_owner(
    job: &DeliveryJob,
    outcome: CompletedDelivery,
    owner: crate::ops::runtime_delivery::OwnerAcknowledgement,
) {
    match write_job_state(job, outcome.ledger_outcome(), owner) {
        Ok(_) => release_in_flight(job),
        Err(error) => {
            tracing::warn!(
                message = %error.message,
                event_id = %job.event.id,
                "runtime delivery outcome is awaiting its ledger record"
            );
            record_completion(DeliveryCompletion {
                group_id: job.group.group_id.clone(),
                actor_id: job.actor.id.clone(),
                actor_created_at: job.actor.created_at.clone(),
                event_id: job.event.id.clone(),
                transport: job.transport.into(),
                outcome,
            });
        }
    }
}

pub(in crate::ops) fn append_job_state<'a>(
    job: &DeliveryJob,
    outcome: impl Into<DeliveryRecord<'a>>,
) -> Result<Event, crate::dispatch::OpError> {
    write_job_state(
        job,
        outcome,
        crate::ops::runtime_delivery::OwnerAcknowledgement::KnownAttempt,
    )
}

pub(in crate::ops) fn write_job_state<'a>(
    job: &DeliveryJob,
    outcome: impl Into<DeliveryRecord<'a>>,
    owner: crate::ops::runtime_delivery::OwnerAcknowledgement,
) -> Result<Event, crate::dispatch::OpError> {
    crate::ops::runtime_delivery::append_state_with_owner(
        &job.home,
        &job.group.group_id,
        &job.actor.id,
        &job.actor.created_at,
        &job.event.id,
        job.transport,
        outcome,
        owner,
    )
}

pub(super) fn clear_in_flight(mut remove: impl FnMut(&DeliveryKey) -> bool) {
    if let Ok(mut pending) = in_flight().lock() {
        pending.retain(|item| !remove(item));
    }
}

pub(in crate::ops) fn release_in_flight(job: &DeliveryJob) {
    if let Ok(mut pending) = in_flight().lock() {
        pending.remove(&(
            job.group.group_id.clone(),
            job.actor.id.clone(),
            job.event.id.clone(),
        ));
    }
}

fn fail_job(job: &DeliveryJob, reason: &DeliveryReason) {
    settle_failure(
        job,
        DeliveryOutcome::Failed(&reason.text).with_reason_code(reason.code.as_deref()),
    );
}

/// An explicit rejection must not enter automatic catch-up again.
pub(in crate::ops) fn close_rejected(job: &DeliveryJob, reason: &DeliveryReason) {
    settle_failure(
        job,
        DeliveryOutcome::RetriesExhausted(&reason.text).with_reason_code(reason.code.as_deref()),
    );
}

fn settle_failure(job: &DeliveryJob, outcome: DeliveryRecord<'_>) {
    if let Err(error) = append_job_state(job, outcome) {
        tracing::warn!(
            message = %error.message,
            event_id = %job.event.id,
            "failed to record interrupted runtime delivery"
        );
    }
    release_in_flight(job);
}

/// Close deliveries that were never sent and must not be retried. A failed
/// record is queued like an accepted one: only the record is retried, never
/// the submission, and the event keeps its in-flight slot meanwhile.
pub(in crate::ops) fn withdraw_jobs(jobs: &[DeliveryJob], reason: &str) {
    for job in jobs {
        match append_job_state(
            job,
            crate::ops::runtime_delivery::DeliveryOutcome::Withdrawn(reason),
        ) {
            Ok(_) => release_in_flight(job),
            Err(error) => {
                tracing::warn!(message = %error.message, event_id = %job.event.id, "withdrawn delivery record is pending");
                record_completion(DeliveryCompletion {
                    group_id: job.group.group_id.clone(),
                    actor_id: job.actor.id.clone(),
                    actor_created_at: job.actor.created_at.clone(),
                    event_id: job.event.id.clone(),
                    transport: job.transport.into(),
                    outcome: CompletedDelivery::Withdrawn(reason.into()),
                });
            }
        }
    }
}

/// A paused launch did not submit anything. The retryable receipt keeps
/// offered Mail and work beyond the first catch-up page eligible too.
pub(in crate::ops) fn return_paused_jobs(jobs: &[DeliveryJob], message: String) {
    let reason = DeliveryReason::coded(message, "resume_paused");
    for job in jobs {
        finish_job(job, CompletedDelivery::Unsubmitted(reason.clone()));
        tell_sender(job, false);
    }
}

/// Record `actor_busy` only for claimed jobs not already settled as unsubmitted
/// (e.g. by `session_owner::controller::delivery` on the owner path), and clear
/// `job.claimed` so one busy attempt never writes duplicate failure rows.
pub(in crate::ops) fn settle_busy_jobs(jobs: &mut [DeliveryJob]) {
    for job in jobs.iter_mut().filter(|job| job.claimed) {
        match inbox::delivery_is_unsubmitted(&job.home, &job.group, &job.actor.id, &job.event.id) {
            Ok(true) => job.claimed = false,
            Ok(false) => record_busy(job),
            Err(error) => tracing::warn!(%error, "cannot check busy delivery receipt"),
        }
    }
}

// Leave the claim intact on failure. The next tick checks the ledger before retrying.
fn record_busy(job: &mut DeliveryJob) {
    use crate::ops::runtime_delivery::{
        ACTOR_BUSY_CODE, ACTOR_BUSY_REASON, DeliveryOutcome, OwnerAcknowledgement,
    };
    match write_job_state(
        job,
        DeliveryOutcome::Unsubmitted(ACTOR_BUSY_REASON).with_reason_code(Some(ACTOR_BUSY_CODE)),
        OwnerAcknowledgement::NotOffered,
    ) {
        Ok(_) => job.claimed = false,
        Err(error) => tracing::warn!(
            message = %error.message,
            "failed to record busy unsubmitted delivery"
        ),
    }
}

/// Keep the in-memory slots and order. A new source in the batch still needs
/// its first real attempt, even if another source is already waiting.
pub(in crate::ops) fn pause_unsubmitted(
    jobs: &mut [DeliveryJob],
    group: &GroupDoc,
    actor: &Actor,
) -> bool {
    if jobs.is_empty()
        || !jobs.iter().all(|job| {
            inbox::delivery_is_unsubmitted(&job.home, group, &actor.id, &job.event.id)
                .unwrap_or(false)
        })
    {
        return false;
    }
    for job in jobs {
        job.claimed = false;
    }
    true
}

/// Keep an already-waiting busy backlog paused without re-claiming or repeating
/// `actor_busy` for prior entries when newer sources join the batch.
///
/// The first source to hit a busy turn still makes one real submission attempt
/// (`any_waiting == false` returns `false`). Once at least one queued source is
/// confirmed unsubmitted and the live generation is still busy, newly-claimed
/// arrivals are settled once as `actor_busy` while preserving queue order.
pub(in crate::ops) fn pause_busy_batch(
    jobs: &mut [DeliveryJob],
    group: &GroupDoc,
    actor: &Actor,
) -> bool {
    let mut any_waiting = false;
    for job in jobs.iter_mut() {
        match inbox::delivery_is_unsubmitted(&job.home, group, &actor.id, &job.event.id) {
            Ok(true) => {
                any_waiting = true;
                job.claimed = false;
            }
            Ok(false) if !job.claimed => return false,
            Ok(false) => {}
            // The turn is still busy. Retry the read before writing or reclaiming.
            Err(error) => {
                tracing::warn!(%error, "cannot check busy backlog");
                return true;
            }
        }
    }
    if any_waiting {
        for job in jobs.iter_mut().filter(|job| job.claimed) {
            record_busy(job);
        }
    }
    any_waiting
}

/// Close work that will not be retried on its own. What may have reached the
/// runtime stays uncertain: calling it undelivered would invite a second copy.
pub(super) fn close_jobs(
    jobs: &[DeliveryJob],
    attempted: &HashSet<String>,
    reason: &DeliveryReason,
) {
    for job in jobs {
        let uncertain = attempted.contains(&job.event.id);
        if !uncertain
            && !job.claimed
            && job.transport == "local_session"
            && inbox::is_foreman_only_delivery(&job.event)
        {
            match finish_native_before_submit_failure(job, &job.group, reason.clone()) {
                Ok(true) => tell_sender(job, false),
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(%error, event_id = %job.event.id, "native delivery failure could not be settled");
                    release_in_flight(job);
                    record_member_catchup(&job.group, &job.actor);
                }
            }
            continue;
        }
        if uncertain {
            finish_job(
                job,
                CompletedDelivery::Ambiguous(
                    format!(
                        "This delivery may have been submitted before it stopped: {}",
                        reason.text
                    )
                    .into(),
                ),
            );
        } else {
            fail_job(job, reason);
        }
        tell_sender(job, uncertain);
    }
}

/// Leave word for the agent that sent this work how this attempt ended: only the
/// Web shows that otherwise. Mail is left out, because it stays in the Inbox
/// whatever became of a push. A worker cannot write to the Group itself: lifecycle
/// operations hold the Group and wait for the worker.
pub(in crate::ops) fn tell_sender(job: &DeliveryJob, uncertain: bool) {
    let by = job.event.by.as_str();
    let mode = job.event.data.get("message_mode");
    let mail = mode.and_then(serde_json::Value::as_str) == Some("mail");
    if job.event.kind != "chat.message"
        || mail
        || matches!(by, "user" | "system")
        || by == job.actor.id
    {
        return;
    }
    let notice = SenderNotice {
        group_id: job.group.group_id.clone(),
        event_id: job.event.id.clone(),
        recipient: job.actor.id.clone(),
        delivery_id: crate::ops::runtime_delivery::delivery_id(
            &job.group.group_id,
            &job.actor.id,
            &job.actor.created_at,
            &job.event.id,
        ),
        uncertain,
    };
    if let Ok(mut queue) = sender_notices().lock() {
        if queue.len() >= COMPLETION_CAPACITY {
            queue.pop_front();
            tracing::warn!("sender notice queue reached capacity");
        }
        queue.push_back(notice);
    }
}

/// Tells the member who asked Chet in a Group, once, that the host never sent
/// the request. The caller holds the Group's write permit, so the notice is
/// written before it reports success and a retry cannot repeat it.
pub(in crate::ops) fn tell_sender_not_sent_to_chet(
    home: &HomeLayout,
    group_id: &str,
    event_id: &str,
    delivery_id: &str,
) -> Result<(), crate::dispatch::OpError> {
    drain::notify_sender(
        home,
        &SenderNotice {
            group_id: group_id.to_owned(),
            event_id: event_id.to_owned(),
            recipient: cccc_core::actors::CHET_SERVICE_PRINCIPAL.to_owned(),
            delivery_id: delivery_id.to_owned(),
            uncertain: false,
        },
    )
}
