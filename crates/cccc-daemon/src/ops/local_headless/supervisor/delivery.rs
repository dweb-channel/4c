use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use cccc_contracts::event::DeliveryEvidence;
use cccc_contracts::{Actor, ActorRuntime, Event};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, json};

use super::lookup;
use crate::ops::codex_voice_analyst::sanitize_multiline_diagnostic;
use crate::ops::local_headless::{BatchSubmission, Session, TurnTarget, block_on_managed};

#[cfg(test)]
pub fn submit_batch(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_events: &[Event],
    cancelled: &AtomicBool,
) -> BatchSubmission {
    submit_batch_marked(
        home,
        group,
        actor,
        source_events,
        cancelled,
        &AtomicBool::new(false),
        None,
        None,
    )
}

/// As [`submit_batch`], setting `started` right before input is handed to the
/// managed session or written to its terminal. Input may have arrived even
/// when the submission then reports `Deferred`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn submit_batch_marked(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_events: &[Event],
    cancelled: &AtomicBool,
    started: &AtomicBool,
    target: Option<&crate::session_owner::OwnedTarget>,
    steer: Option<&TurnTarget>,
) -> BatchSubmission {
    #[cfg(not(unix))]
    let _ = target;
    #[cfg(unix)]
    if crate::session_owner::enabled(home) {
        let Some(text) = crate::ops::actor_delivery_render::render_batch_with_mail_context(
            home,
            group,
            &actor.id,
            source_events,
        ) else {
            return BatchSubmission::Deferred;
        };
        return match crate::session_owner::submit(
            home,
            group,
            actor,
            source_events,
            &text,
            cancelled,
            started,
            target,
            steer,
        ) {
            Ok(result) => {
                let reached_input = result
                    .get("started")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(true);
                started.store(reached_input, Ordering::Release);
                let outcome = BatchSubmission::from_owner_result(&result);
                reconcile_owner_submission(outcome, reached_input)
            }
            Err(error)
                if !started.load(Ordering::Acquire)
                    || (error.kind() == io::ErrorKind::Interrupted
                        && crate::session_owner::maintenance_selected(home)) =>
            {
                BatchSubmission::Deferred
            }
            Err(_) => BatchSubmission::Unconfirmed,
        };
    }
    let Some(item) = lookup(&(group.group_id.clone(), actor.id.clone())) else {
        return BatchSubmission::Deferred;
    };
    if !item.running()
        || (item.managed.runtime() == ActorRuntime::Deepseek && source_events.len() != 1)
    {
        return BatchSubmission::Deferred;
    }
    if cancelled.load(Ordering::Acquire) {
        return BatchSubmission::Deferred;
    }
    item.admit_batch(source_events, || {
        let Some(delivery) = crate::ops::actor_delivery_render::render_batch_with_mail_context(
            home,
            group,
            &actor.id,
            source_events,
        ) else {
            return BatchSubmission::Deferred;
        };
        submit_prepared_admitted(
            home,
            group,
            actor,
            source_events,
            &delivery,
            cancelled,
            started,
            &item,
            steer,
        )
    })
}

impl Session {
    pub(super) fn steer_target(&self) -> Option<TurnTarget> {
        if !self.managed.supports_priority_input()
            || !self.managed.owns_conversation()
            || !self.managed.permissions().is_empty()
            || !self.running()
        {
            return None;
        }
        Some(TurnTarget {
            generation: self.managed.generation().to_owned(),
            turn_id: self.active_turn.lock().ok()?.as_ref()?.turn_id.clone(),
        })
    }

    fn submit_steer(
        &self,
        target: &TurnTarget,
        events: &[Event],
        text: &str,
        cancelled: &AtomicBool,
        started: &AtomicBool,
    ) -> BatchSubmission {
        let [event] = events else {
            return BatchSubmission::Busy;
        };
        if event.by != "user"
            || self.steer_target().as_ref() != Some(target)
            || cancelled.load(Ordering::Acquire)
        {
            return BatchSubmission::Busy;
        }
        let input = format!("actor-delivery:{}", event.id);
        let Ok(mut bindings) = self.delivery_sources.lock() else {
            return BatchSubmission::Deferred;
        };
        bindings.bind(&input, event.id.clone());
        drop(bindings);
        started.store(true, Ordering::Release);
        let result = block_on_managed(self.managed.priority_input(&target.turn_id, &input, text));
        match result {
            // Only an input-read event may move reply attribution to this message.
            Ok(()) => BatchSubmission::Accepted(Some(DeliveryEvidence::ChannelAccepted)),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Unsupported
                ) =>
            {
                if let Ok(mut sources) = self.delivery_sources.lock() {
                    sources.take(&input);
                }
                started.store(false, Ordering::Release);
                BatchSubmission::Busy
            }
            // Unknown after a write: never retry as a new turn.
            Err(_) => BatchSubmission::Unconfirmed,
        }
    }
}

/// The controller renders authorized input. The existing session alone admits
/// it, consumes its startup prompt and owns the actual provider operation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn submit_prepared(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    generation: &str,
    source_events: &[Event],
    delivery: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
    steer: Option<&TurnTarget>,
) -> BatchSubmission {
    let Some(item) = lookup(&(group.group_id.clone(), actor.id.clone())) else {
        return BatchSubmission::Deferred;
    };
    if item.managed.generation() != generation
        || (item.managed.runtime() == ActorRuntime::Deepseek && source_events.len() != 1)
        || !item.running()
        || cancelled.load(Ordering::Acquire)
    {
        return BatchSubmission::Deferred;
    }
    item.admit_batch(source_events, || {
        submit_prepared_admitted(
            home,
            group,
            actor,
            source_events,
            delivery,
            cancelled,
            started,
            &item,
            steer,
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn submit_prepared_admitted(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    source_events: &[Event],
    delivery: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
    item: &Session,
    steer: Option<&TurnTarget>,
) -> BatchSubmission {
    if let Some(target) = steer {
        return item.submit_steer(target, source_events, delivery, cancelled, started);
    }
    if item.managed.runtime() == ActorRuntime::Deepseek
        && crate::ops::deepseek_runtime::manual_restart_required(home, group, actor)
    {
        // A permanent failure can close admission before the reader has
        // observed the provider exit. This next input has not been offered.
        return BatchSubmission::Deferred;
    }
    let mut delivery = delivery.to_owned();
    let mut instruction_notice = item.workspace.clone().for_actor(actor).and_then(|scope| {
        crate::ops::instruction_files::check(
            home,
            &group.group_id,
            actor,
            &format!("headless:{}", item.managed.generation()),
            &scope.path,
        )
    });
    if let Some(notice) = &instruction_notice {
        delivery.push_str("\n\n");
        delivery.push_str(&notice.delivery_line());
    }
    // OpenCode V2's terminal is a view of the owned HTTP session. Submit plain
    // input to that session and let OpenCode choose its delivery mode.
    // Writing the terminal can be acknowledged before its composer is ready.
    if item.managed.owns_conversation() || item.managed.runtime() == ActorRuntime::Opencode {
        let id = format!(
            "actor-delivery:{}",
            source_events
                .iter()
                .map(|event| event.id.as_str())
                .collect::<Vec<_>>()
                .join(",")
        );
        let target_event_id = select_primary_source_event_id(source_events);
        let mut outcome = BatchSubmission::Deferred;
        submit_with_startup_prompt(&item.startup_prompt, &delivery, |prepared| {
            if cancelled.load(Ordering::Acquire) {
                return false;
            }
            // Bind before submitting: the turn can start before the receipt.
            if let Some(event_id) = &target_event_id
                && let Ok(mut sources) = item.delivery_sources.lock()
            {
                sources.bind(&id, event_id.clone());
            }
            started.store(true, Ordering::Release);
            match block_on_managed(async {
                tokio::select! {
                    biased;
                    result = async {
                        if item.managed.runtime() == ActorRuntime::Opencode {
                            item.managed.submit_bound_opencode(item.managed.generation(), &id, prepared).await
                        } else {
                            item.managed.start_turn(item.managed.generation(), &id, prepared).await.map(drop)
                        }
                    } => result,
                    _ = async {
                        while !cancelled.load(Ordering::Acquire) {
                            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        }
                    } => Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "Actor stopped before managed input admission was confirmed",
                    )),
                }
            }) {
                Ok(_) => {
                    outcome = BatchSubmission::Accepted(Some(DeliveryEvidence::ChannelAccepted));
                    true
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if let Ok(mut sources) = item.delivery_sources.lock() {
                        sources.take(&id);
                    }
                    // The existing delegation protocol leaves no unresolved
                    // entry for this terminal busy rejection.
                    started.store(false, Ordering::Release);
                    outcome = BatchSubmission::Busy;
                    false
                }
                Err(error) => {
                    // The provider may still have accepted the input, so its
                    // binding stays: only that input's own turn can use it.
                    let diagnostic =
                        sanitize_multiline_diagnostic(&error.to_string(), &item.journal_private);
                    tracing::warn!(
                        message = %diagnostic,
                        group_id = %group.group_id,
                        actor_id = %actor.id,
                        "Managed delivery outcome is unconfirmed; quarantining the batch"
                    );
                    if error.kind() != io::ErrorKind::Interrupted {
                        crate::ops::local_headless::output::emit(
                            item,
                            "headless.control.failed",
                            Map::from_iter([
                                ("control_kind".into(), json!("input")),
                                ("status".into(), json!("unconfirmed")),
                                (
                                    "event_id".into(),
                                    json!(source_events.first().map(|event| event.id.as_str())),
                                ),
                                (
                                    "source_event_ids".into(),
                                    json!(
                                        source_events
                                            .iter()
                                            .map(|event| &event.id)
                                            .collect::<Vec<_>>()
                                    ),
                                ),
                                ("error".into(), json!({"message":diagnostic})),
                            ]),
                        );
                    }
                    outcome = BatchSubmission::Unconfirmed;
                    false
                }
            }
        });
        if outcome.is_accepted()
            && let Some(notice) = instruction_notice.take()
        {
            notice.delivered();
        }
        return outcome;
    }
    let viewer = match item.delivery_viewer() {
        Ok(viewer) => viewer,
        Err(error) => {
            tracing::warn!(%error, group_id = %group.group_id, actor_id = %actor.id,
                "failed to re-attach managed Actor viewer for delivery");
            return BatchSubmission::Deferred;
        }
    };
    if let Some(viewer) = viewer {
        let launched = item.launched(actor);
        let mut outcome = BatchSubmission::Deferred;
        let accepted = submit_with_startup_prompt(&item.startup_prompt, &delivery, |prepared| {
            if launched.runtime == ActorRuntime::Kilo {
                outcome = submit_kilo_input(item, &viewer, &launched, prepared, cancelled, started);
            } else {
                outcome = submit_managed_viewer(&viewer, &launched, prepared, cancelled, started);
            }
            outcome.is_accepted()
        });
        if accepted && let Some(notice) = instruction_notice.take() {
            notice.delivered();
        }
        return outcome;
    }
    BatchSubmission::Deferred
}

/// The message a merged submission answers. Work queued while the member was busy
/// goes in together, so the user's message can sit beside teammates' and notices.
/// Only a turn bound to the user's message is answered automatically; a teammate
/// is always answered through the message tools.
fn select_primary_source_event_id(source_events: &[Event]) -> Option<String> {
    source_events
        .iter()
        .filter(|ev| !ev.id.trim().is_empty())
        // max_by_key keeps the last event on ties.
        .max_by_key(|ev| {
            let chat = ev.kind == "chat.message";
            let mode = ev
                .data
                .get("message_mode")
                .and_then(serde_json::Value::as_str);
            let by = ev.by.trim();
            let user = chat
                && (by == "user" || by.starts_with("user:"))
                && ev.data.get("group_chat") != Some(&serde_json::Value::Bool(true))
                && mode != Some("mail")
                && ev
                    .data
                    .get("src_group_id")
                    .and_then(serde_json::Value::as_str)
                    .is_none_or(|id| id.trim().is_empty());
            let requested = mode == Some("request_reply")
                || ev
                    .data
                    .get("reply_required")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true);
            (user, chat && requested, chat)
        })
        .map(|ev| ev.id.clone())
}

fn submit_with_startup_prompt(
    startup_prompt: &Mutex<Option<String>>,
    delivery: &str,
    submit: impl FnOnce(&str) -> bool,
) -> bool {
    let Ok(mut startup_prompt) = startup_prompt.lock() else {
        return false;
    };
    let prepared = startup_prompt.as_ref().map_or_else(
        || delivery.to_owned(),
        |prompt| format!("{prompt}\n\n{delivery}"),
    );
    // With no receipt the startup instructions accompany the next attempt.
    let accepted = submit(&prepared);
    if accepted {
        *startup_prompt = None;
    }
    accepted
}

/// Reconcile a managed terminal write using exact byte evidence:
/// - `Accepted`: full payload and submit keys written.
/// - `NotWritten`: proven 0 bytes written; resets `started` so neither non-owner
///   nor Unix session-owner treats a pre-write deferral as unconfirmed.
/// - `Uncertain`: at least 1 byte written before failure/cancellation; keeps
///   `started = true` and settles `Unconfirmed` so it is never auto-retried.
fn classify_terminal_handoff(
    started: &AtomicBool,
    submit: impl FnOnce() -> cccc_runtime::PtyHandoff,
) -> BatchSubmission {
    started.store(true, Ordering::Release);
    match submit() {
        cccc_runtime::PtyHandoff::Accepted => {
            BatchSubmission::Accepted(Some(DeliveryEvidence::TerminalWritten))
        }
        cccc_runtime::PtyHandoff::NotWritten(reason) => {
            started.store(false, Ordering::Release);
            if matches!(reason, cccc_runtime::PtyHandoffReason::StartupInputPending) {
                BatchSubmission::ViewerHeld
            } else {
                BatchSubmission::Deferred
            }
        }
        cccc_runtime::PtyHandoff::Uncertain(_) => BatchSubmission::Unconfirmed,
    }
}

#[cfg(any(unix, test))]
pub(in crate::ops::local_headless) fn reconcile_owner_submission(
    outcome: Option<BatchSubmission>,
    reached_input: bool,
) -> BatchSubmission {
    match outcome {
        Some(BatchSubmission::Deferred | BatchSubmission::Busy) if reached_input => {
            BatchSubmission::Unconfirmed
        }
        Some(outcome) => outcome,
        None => BatchSubmission::Unconfirmed,
    }
}

#[cfg(test)]
pub(in crate::ops::local_headless) fn submit_managed_terminal_input(
    group_id: &str,
    actor: &Actor,
    text: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
) -> BatchSubmission {
    let Ok(viewer) = crate::session_owner::runtime::status(group_id, &actor.id) else {
        return BatchSubmission::Deferred;
    };
    submit_managed_viewer(&viewer, actor, text, cancelled, started)
}

fn submit_managed_viewer(
    viewer: &cccc_runtime::SessionStatus,
    actor: &Actor,
    text: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
) -> BatchSubmission {
    if !viewer.running {
        return BatchSubmission::Deferred;
    }
    if actor.runtime == ActorRuntime::Codex && viewer.startup_input_pending {
        return BatchSubmission::ViewerHeld;
    }
    classify_terminal_handoff(started, || {
        crate::ops::actor_delivery::submit_terminal_text_for_session(viewer, actor, text, cancelled)
    })
}

/// Kilo enables terminal paste before its composer can receive a message.
/// The bound session's user-message event can confirm a write independently
/// of when the provider starts work.
fn submit_kilo_input(
    item: &Session,
    viewer: &cccc_runtime::SessionStatus,
    actor: &Actor,
    text: &str,
    cancelled: &AtomicBool,
    started: &AtomicBool,
) -> BatchSubmission {
    let Some(pid) = viewer.pid.filter(|_| viewer.running) else {
        return BatchSubmission::Deferred;
    };
    let generation = (pid, viewer.started_at.clone());
    let confirmed = item.viewer.lock().is_ok_and(|launch| {
        launch.as_ref().and_then(|v| v.confirmed_input.as_ref()) == Some(&generation)
    });
    let receipt = if confirmed {
        None
    } else {
        if !cccc_runtime::wait_for_new_kilo_composer(
            viewer,
            std::time::Duration::from_secs(15),
            cancelled,
        )
        .unwrap_or(false)
        {
            return BatchSubmission::Deferred;
        }
        let Ok(receipt) = item.managed.expect_kilo_user_message(text) else {
            return BatchSubmission::Deferred;
        };
        Some(receipt)
    };
    started.store(true, Ordering::Release);
    let write = crate::ops::actor_delivery::submit_viewer_text(
        viewer,
        receipt.is_some(),
        actor,
        text,
        cancelled,
    );
    if matches!(write, cccc_runtime::PtyHandoff::NotWritten(_)) {
        started.store(false, Ordering::Release);
        return BatchSubmission::Deferred;
    }
    let Some(receipt) = receipt else {
        return match write {
            cccc_runtime::PtyHandoff::Accepted => {
                BatchSubmission::Accepted(Some(DeliveryEvidence::TerminalWritten))
            }
            _ => BatchSubmission::Unconfirmed,
        };
    };
    let received = block_on_managed(async {
        tokio::time::timeout(std::time::Duration::from_secs(5), receipt).await
    });
    if !matches!(received, Ok(Ok(()))) {
        return BatchSubmission::Unconfirmed;
    }
    if let Ok(mut launch) = item.viewer.lock()
        && let Some(viewer) = launch.as_mut()
    {
        viewer.confirmed_input = Some(generation);
    }
    BatchSubmission::Accepted(Some(DeliveryEvidence::ChannelAccepted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_turn(event: &Event) -> Option<(String, String)> {
        let group = crate::ops::actor_delivery_render::test_group();
        crate::ops::actor_delivery_render::render_batch(&group, std::slice::from_ref(event)).map(
            |text| {
                (
                    text,
                    if event.kind == "system.notify" {
                        "system_notify".into()
                    } else {
                        String::new()
                    },
                )
            },
        )
    }

    #[test]
    fn headless_turn_uses_complete_envelope_and_control_semantics() {
        let mut message = Event::new("chat.message", "g_demo");
        message.by = "user".into();
        message.data = serde_json::json!({
            "text":"review",
            "to":["architect"],
            "message_mode":"request_reply",
            "reply_to":"source-event",
            "quote_text":"quoted",
            "insight":"challenge the boundary",
            "attachments":[{"path":"state/blobs/abc","title":"spec.md","bytes":12}],
            "refs":[{"kind":"task_ref","task_id":"t_1","title":"Review"}],
        })
        .as_object()
        .cloned()
        .expect("message");
        let (rendered, control) = render_turn(&message).expect("turn");
        assert!(control.is_empty());
        for expected in [
            "reply_required",
            "(reply:source-e)",
            "quoted",
            "spec.md",
            "task_ref: t_1 · Review",
            "challenge the boundary",
        ] {
            assert!(
                rendered.contains(expected),
                "missing {expected}: {rendered}"
            );
        }

        let mut notify = Event::new("system.notify", "g_demo");
        notify.data = serde_json::json!({"kind":"nudge","message":"check status"})
            .as_object()
            .cloned()
            .expect("notify");
        assert_eq!(
            render_turn(&notify).expect("notify turn").1,
            "system_notify"
        );
    }

    #[test]
    fn a_merged_submission_answers_the_user_message_in_it() {
        let event = |id: &str, kind: &str, by: &str, mode: &str| {
            let mut event = Event::new(kind, "g_demo");
            event.id = id.into();
            event.by = by.into();
            event
                .data
                .insert("message_mode".into(), serde_json::json!(mode));
            event
        };
        let user = event("user", "chat.message", "user", "send");
        let peer = event("peer", "chat.message", "ios", "send");
        let asking = event("asking", "chat.message", "design", "request_reply");
        let notice = event("notice", "system.notify", "system", "");
        let chosen = |events: &[&Event]| {
            let events: Vec<Event> = events.iter().map(|event| (*event).clone()).collect();
            select_primary_source_event_id(&events)
        };
        // The user's message was queued first and teammates' work joined it.
        assert_eq!(
            chosen(&[&user, &asking, &peer, &notice]).as_deref(),
            Some("user")
        );
        // Without one, a teammate waiting for a reply comes first, as before.
        assert_eq!(
            chosen(&[&asking, &peer, &notice]).as_deref(),
            Some("asking")
        );
        assert_eq!(chosen(&[&notice]).as_deref(), Some("notice"));
        let mut remote = event("remote", "chat.message", "user", "request_reply");
        remote.data.insert("src_group_id".into(), "another".into());
        let newer = event("newer", "chat.message", "user", "send");
        assert_eq!(chosen(&[&user, &newer, &remote]).as_deref(), Some("newer"));
    }
}
