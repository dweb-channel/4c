use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Offer {
    Queued,
    /// The member's runtime is being switched. A claimed job was already
    /// given back as unsubmitted, so the switch's own dispatch offers it again.
    Held,
    /// The event already holds an in-flight slot in the worker or completion queue.
    AlreadyInFlight,
    Refused,
}

pub(super) fn enqueue(job: DeliveryJob) -> Offer {
    let key = (job.group.group_id.clone(), job.actor.id.clone());
    let Ok(mut map) = workers().lock() else {
        return Offer::Refused;
    };
    if is_fenced(&key.0, &key.1) {
        // Settled under the worker map: the fence is lifted only afterwards.
        if job.claimed
            && let Err(error) = crate::ops::runtime_delivery::append_state_with_owner(
                &job.home,
                &key.0,
                &key.1,
                &job.actor.created_at,
                &job.event.id,
                job.transport,
                crate::ops::runtime_delivery::DeliveryOutcome::Unsubmitted(
                    "held while the member's runtime was switched",
                ),
                crate::ops::runtime_delivery::OwnerAcknowledgement::NotOffered,
            )
        {
            tracing::warn!(message = %error.message, "failed to give back held runtime delivery");
        }
        return Offer::Held;
    }
    let worker = map.entry(key.clone()).or_insert_with(|| spawn_worker(&key));
    let Some(sender) = worker.sender.as_ref() else {
        return Offer::Refused;
    };
    match sender.try_send(job) {
        Ok(()) => {
            worker.wake.notify();
            Offer::Queued
        }
        Err(TrySendError::Full(_)) => {
            tracing::warn!(group_id = %key.0, actor_id = %key.1, "PTY delivery queue is full");
            Offer::Refused
        }
        Err(TrySendError::Disconnected(job)) => {
            let replacement = spawn_worker(&key);
            let result = replacement
                .sender
                .as_ref()
                .is_some_and(|sender| sender.try_send(job).is_ok());
            if result {
                replacement.wake.notify();
            }
            let stale = map.insert(key, replacement);
            drop(map);
            if let Some(stale) = stale {
                stale.shutdown();
            }
            if result {
                Offer::Queued
            } else {
                Offer::Refused
            }
        }
    }
}

pub(super) fn spawn_worker(key: &Key) -> DeliveryWorker {
    let (sender, receiver) = mpsc::sync_channel::<DeliveryJob>(QUEUE_CAPACITY);
    let name = format!("cccc-delivery:{}:{}", key.0, key.1);
    let cancelled = Arc::new(AtomicBool::new(false));
    let thread_cancelled = Arc::clone(&cancelled);
    let replaced = Arc::new(AtomicBool::new(false));
    let thread_replaced = Arc::clone(&replaced);
    let wake = Arc::new(WakeSignal::new());
    let thread_wake = Arc::clone(&wake);
    let thread = std::thread::Builder::new().name(name).spawn(move || {
        let mut preamble_session = String::new();
        // Deferred work whose submission may have started. Only a runtime
        // replacement reads it: such work is never offered to the new owner.
        let mut attempted = HashSet::<String>::new();
        let mut deferred = Vec::new();
        let mut deferred_failures: u32 = 0;
        let mut last_wake_seq = thread_wake.snapshot();
        let mut wakes = actor_delivery_worker::WakeBudget::default();
        while !thread_cancelled.load(Ordering::Acquire) {
            let mut batch = if deferred.is_empty() {
                let Ok(job) = receiver.recv() else {
                    break;
                };
                vec![job]
            } else {
                match thread_wake.wait_or_wake(
                    deferred_retry_delay(deferred_failures),
                    &thread_cancelled,
                    last_wake_seq,
                ) {
                    WaitOutcome::Cancelled => break,
                    WaitOutcome::Woken => {
                        // 收到回合空闲唤醒或新消息入队，立刻重置退避计数并重投。
                        deferred_failures = 0;
                    }
                    WaitOutcome::TimedOut => {}
                }
                let mut batch = std::mem::take(&mut deferred);
                if attempted.is_empty() && batch.len() < BATCH_CAPACITY {
                    match receiver.try_recv() {
                        Ok(job) => batch.push(job),
                        Err(mpsc::TryRecvError::Empty) => {}
                        Err(mpsc::TryRecvError::Disconnected) => break,
                    }
                }
                batch
            };
            if attempted.is_empty() && actor_delivery_worker::merges_batches(&batch[0]) {
                while batch.len() < BATCH_CAPACITY {
                    match receiver.try_recv() {
                        Ok(job) => batch.push(job),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => break,
                    }
                }
            }
            let mut delivered = false;
            let mut terminal_reason = None;
            // 在本轮提交尝试前拍下唤醒序号，避免提交碰壁与回合结束竞态丢唤醒。
            last_wake_seq = thread_wake.snapshot();
            // Only split an unattempted batch. An uncertain handoff must keep its exact identity.
            let selected = if attempted.is_empty() {
                thread_wake
                    .priority
                    .lock()
                    .ok()
                    .and_then(|p| p.select(&mut batch))
            } else {
                None
            };
            let tail = if selected.is_some() {
                batch.split_off(1)
            } else {
                Vec::new()
            };
            let steer = selected.as_ref().and_then(|request| request.steer.as_ref());
            let mut refused = false;
            for attempt in 0..3 {
                match actor_delivery_worker::process_batch_tracked(
                    &mut batch,
                    &mut preamble_session,
                    &thread_cancelled,
                    &mut attempted,
                    &mut wakes,
                    steer,
                ) {
                    actor_delivery_worker::BatchOutcome::Delivered => {
                        delivered = true;
                        break;
                    }
                    actor_delivery_worker::BatchOutcome::Terminal(reason) => {
                        terminal_reason = Some(reason);
                        break;
                    }
                    actor_delivery_worker::BatchOutcome::RetryBusy => {
                        refused = true;
                        // 对方明确处于忙碌回合，立刻退出快重试循环并挂起等待 idle 唤醒。
                        break;
                    }
                    actor_delivery_worker::BatchOutcome::Retry => {}
                }
                if thread_cancelled.load(Ordering::Acquire) {
                    break;
                }
                match thread_wake.wait_or_wake(
                    std::time::Duration::from_millis(250 * (attempt + 1)),
                    &thread_cancelled,
                    last_wake_seq,
                ) {
                    WaitOutcome::Cancelled => break,
                    WaitOutcome::Woken => {
                        last_wake_seq = thread_wake.snapshot();
                    }
                    WaitOutcome::TimedOut => {}
                }
            }
            if let Some(reason) = terminal_reason {
                close_jobs(&batch, &attempted, &reason);
                deferred_failures = 0;
                // Work queued behind it takes its turn with the starts already
                // spent: it would meet the same failure, once per message.
                match receiver.try_recv() {
                    Ok(job) => deferred.push(job),
                    Err(_) => wakes = Default::default(),
                }
            } else if !delivered {
                deferred = batch;
                deferred_failures = deferred_failures.saturating_add(1);
            } else {
                deferred_failures = 0;
                wakes = Default::default();
            }
            if let Some(request) = selected {
                let waiting = deferred.iter().any(|job| job.event.id == request.id);
                if let Ok(mut priorities) = thread_wake.priority.lock() {
                    priorities.settle(&request.id, waiting, refused);
                }
                deferred.extend(tail);
                if !waiting && !deferred.is_empty() {
                    thread_wake.notify();
                }
            }
            attempted.retain(|id| deferred.iter().any(|job: &DeliveryJob| &job.event.id == id));
        }
        let replacing = thread_replaced.load(Ordering::Acquire);
        for job in deferred.into_iter().chain(receiver.try_iter()) {
            use crate::ops::runtime_delivery::OwnerAcknowledgement;
            let reason = DeliveryReason::from("delivery worker stopped before runtime acceptance");
            if !job.claimed {
                release_in_flight(&job);
                continue;
            }
            if crate::session_owner::enabled(&job.home)
                && crate::session_owner::maintenance_selected(&job.home)
                && job.actor.external_session_id.is_empty()
            {
                if !attempted.contains(&job.event.id) {
                    finish_job_with_owner(
                        &job,
                        CompletedDelivery::Unsubmitted(reason),
                        OwnerAcknowledgement::NotOffered,
                    );
                } else {
                    // The execution task belongs to its owner. The next
                    // controller queries it before settling this durable claim.
                    release_in_flight(&job);
                }
                continue;
            }
            // Each native handoff marks its own attempted input. A stopped
            // whole-turn transport may have received it before any acceptance
            // result; calling it failed would authorize an automatic replay.
            let native = !job.actor.external_session_id.is_empty();
            let (outcome, acknowledgement) = if attempted.contains(&job.event.id) {
                (
                    CompletedDelivery::Ambiguous(
                        if replacing {
                            "runtime replaced while this delivery was being submitted"
                        } else {
                            "runtime stopped after submission before its outcome was confirmed"
                        }
                        .into(),
                    ),
                    OwnerAcknowledgement::AfterWritePermit { known_only: true },
                )
            } else if replacing || native {
                (
                    CompletedDelivery::Unsubmitted(reason),
                    OwnerAcknowledgement::NotOffered,
                )
            } else {
                (
                    CompletedDelivery::Failed(reason),
                    OwnerAcknowledgement::NotOffered,
                )
            };
            finish_job_with_owner(&job, outcome, acknowledgement);
        }
    });
    let thread = match thread {
        Ok(thread) => Some(thread),
        Err(error) => {
            tracing::warn!(%error, "failed to start actor delivery worker");
            None
        }
    };
    DeliveryWorker {
        sender: thread.as_ref().map(|_| sender),
        cancelled,
        replaced,
        wake,
        #[cfg(test)]
        shutdown_hook: None,
        thread,
    }
}

pub(in crate::ops) fn deferred_retry_delay(failures: u32) -> std::time::Duration {
    let exponent = failures.saturating_sub(1).min(4);
    let delay = std::time::Duration::from_millis(250 * (1_u64 << exponent));
    delay.min(DEFERRED_RETRY_MAX)
}
