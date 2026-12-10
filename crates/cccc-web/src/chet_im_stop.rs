//! `/stop` from a private IM chat routed to Chet.
//!
//! The owner's `/stop` acts only on its own chat. It is coordinated with the
//! Web's Chet IM owner through one gate, held by the owner from its stop check
//! to the end of a submission and by `/stop` while it looks at the input in
//! hand. An input is therefore either seen by `/stop` as submitted, and
//! cancelled through the Runtime, or found stopped by the owner before it is
//! submitted. Inputs never claimed are settled in history. Everything `/stop`
//! settles is recorded as covered by its single reply.
use std::collections::{HashMap, HashSet};
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use cccc_client::DaemonClient;
use cccc_contracts::DaemonRequest;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::codex_voice::CodexVoiceSessions;

/// How long `/stop` waits for the outcome of an input it cancelled through the
/// Runtime before leaving its reply to the ordinary delivery.
const OUTCOME_WAIT: Duration = Duration::from_secs(15);

type Chat = (String, String);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    /// Taken from the waiting list; maybe claimed, not yet submitted.
    Claiming,
    /// Handed to Chet.
    Submitted,
}

/// State shared by the Chet IM owner, `/stop` and the reply workers.
#[derive(Default)]
pub(crate) struct ChetImStops {
    gate: tokio::sync::Mutex<()>,
    stops: StdMutex<HashMap<Chat, u64>>,
    in_hand: StdMutex<Option<(Uuid, Chat, Phase)>>,
    /// Chats whose outcomes are being reported by `/stop`, with how many
    /// holders keep each quiet.
    quiet: StdMutex<HashMap<Chat, usize>>,
    /// IM inputs handed to Chet and not yet settled, so a reply worker can
    /// tell which chat a running turn answers.
    submitted: StdMutex<HashMap<Uuid, cccc_contracts::chet::ImInput>>,
}

impl ChetImStops {
    fn stops_of(&self, chat: &Chat) -> u64 {
        lock(&self.stops).get(chat).copied().unwrap_or_default()
    }

    /// Whether a reply worker must leave this chat's outcomes to `/stop`.
    pub(crate) fn is_quiet(&self, bridge_group_id: &str, chat_id: &str) -> bool {
        lock(&self.quiet).contains_key(&(bridge_group_id.to_owned(), chat_id.to_owned()))
    }

    /// The IM input with this ID, while Chet is answering it.
    pub(crate) fn submitted_input(&self, id: Uuid) -> Option<cccc_contracts::chet::ImInput> {
        lock(&self.submitted).get(&id).cloned()
    }

    /// Record an input as being in Chet's hands until the guard drops.
    pub(crate) fn hand_over(
        &self,
        id: Uuid,
        input: &cccc_contracts::chet::ImInput,
    ) -> HandedOver<'_> {
        lock(&self.submitted).insert(id, input.clone());
        HandedOver { stops: self, id }
    }

    fn quiet(&self, chat: &Chat) -> Quiet<'_> {
        *lock(&self.quiet).entry(chat.clone()).or_default() += 1;
        Quiet {
            stops: self,
            chat: chat.clone(),
        }
    }
}

/// Keeps reply workers off a chat while its outcomes are being covered.
struct Quiet<'a> {
    stops: &'a ChetImStops,
    chat: Chat,
}

impl Drop for Quiet<'_> {
    fn drop(&mut self) {
        let mut quiet = lock(&self.stops.quiet);
        if let Some(count) = quiet.get_mut(&self.chat) {
            *count -= 1;
            if *count == 0 {
                quiet.remove(&self.chat);
            }
        }
    }
}

/// Keeps an input listed as in Chet's hands.
pub(crate) struct HandedOver<'a> {
    stops: &'a ChetImStops,
    id: Uuid,
}

impl Drop for HandedOver<'_> {
    fn drop(&mut self) {
        lock(&self.stops.submitted).remove(&self.id);
    }
}

fn lock<T>(mutex: &StdMutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The owner's hold on one input, from before its claim to its settlement.
pub(crate) struct InHand<'a> {
    stops: &'a ChetImStops,
    chat: Chat,
    stops_before: u64,
}

impl<'a> InHand<'a> {
    pub(crate) fn take(stops: &'a ChetImStops, id: Uuid, group_id: &str, chat_id: &str) -> Self {
        let chat = (group_id.to_owned(), chat_id.to_owned());
        let stops_before = stops.stops_of(&chat);
        *lock(&stops.in_hand) = Some((id, chat.clone(), Phase::Claiming));
        Self {
            stops,
            chat,
            stops_before,
        }
    }

    /// Hold the gate until the submission ends. `None` means a `/stop` for
    /// this chat arrived since the input was taken: it must not be submitted.
    pub(crate) async fn submit_gate(&self) -> Option<tokio::sync::MutexGuard<'a, ()>> {
        let gate = self.stops.gate.lock().await;
        (self.stops.stops_of(&self.chat) == self.stops_before).then_some(gate)
    }

    /// Called under the gate once Chet accepted the input.
    pub(crate) fn submitted(&self) {
        if let Some((_, _, phase)) = lock(&self.stops.in_hand).as_mut() {
            *phase = Phase::Submitted;
        }
    }

    /// Settle a claimed input a `/stop` reached before its submission. The
    /// `/stop` reply already counted it.
    pub(crate) async fn settle_stopped(&self, daemon: &DaemonClient, input_id: Uuid) {
        let _quiet = self.stops.quiet(&self.chat);
        if let Err(error) = call(
            daemon,
            "chet_history_not_started",
            json!({"by":"user","id":Uuid::new_v4(),"input_id":input_id,"reason":"cancelled"}),
        )
        .await
        {
            tracing::warn!(%error, "Could not record a stopped IM input");
            return;
        }
        cover(daemon, input_id).await;
    }
}

impl Drop for InHand<'_> {
    fn drop(&mut self) {
        lock(&self.stops.in_hand).take();
    }
}

/// What one `/stop` did, for its reply.
#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct StopSummary {
    pub stopped_turn: bool,
    pub cancelled_waiting: usize,
    pub shared_turn: bool,
    pub still_runs: bool,
}

impl StopSummary {
    pub(crate) fn reply(&self) -> String {
        let mut reply = String::new();
        if self.stopped_turn {
            reply.push_str("已停止当前回复。");
        } else if self.shared_turn {
            reply.push_str("当前回复包含其他会话的内容，暂无法从钉钉停止。");
        }
        if self.still_runs {
            reply.push_str("你刚才的消息已进入处理队列，无法停止，仍会继续执行。");
        }
        if self.cancelled_waiting > 0 {
            reply.push_str("已取消排队中的消息。");
        }
        if reply.is_empty() {
            reply.push_str("当前没有正在处理的回复。");
        }
        reply
    }
}

/// Stop this chat's work. Only the chat's own inputs are touched.
pub(crate) async fn stop_chat(
    daemon: &DaemonClient,
    sessions: &CodexVoiceSessions,
    bridge_group_id: &str,
    chat_id: &str,
) -> Result<StopSummary> {
    let stops = sessions.chet_im_stops();
    let chat: Chat = (bridge_group_id.to_owned(), chat_id.to_owned());
    let _quiet = stops.quiet(&chat);
    stop_quietly(daemon, sessions, &stops, &chat).await
}

async fn stop_quietly(
    daemon: &DaemonClient,
    sessions: &CodexVoiceSessions,
    stops: &ChetImStops,
    chat: &Chat,
) -> Result<StopSummary> {
    let mut summary = StopSummary::default();
    let mut cancelled_in_runtime = Vec::new();
    {
        let _gate = stops.gate.lock().await;
        *lock(&stops.stops).entry(chat.clone()).or_default() += 1;
        let in_hand = lock(&stops.in_hand)
            .clone()
            .filter(|(_, owner_chat, _)| owner_chat == chat);
        match in_hand {
            // The owner finds the stop at its gate and settles it as covered.
            Some((_, _, Phase::Claiming)) => summary.cancelled_waiting += 1,
            Some((id, _, Phase::Submitted)) => {
                let report = sessions.cancel_chet_inputs(&[id]).await?;
                summary.stopped_turn = report.cancelled_turn;
                summary.shared_turn = report.shared_turn;
                summary.still_runs = !report.not_withdrawable.is_empty();
                if !report.withdrawn.is_empty() {
                    summary.cancelled_waiting += 1;
                }
                if report.cancelled_turn || !report.withdrawn.is_empty() {
                    cancelled_in_runtime.push(id);
                }
            }
            None => {}
        }
    }
    let cancelled = call(
        daemon,
        "chet_history_im_cancel_waiting",
        json!({"by":"user","bridge_group_id":chat.0,"chat_id":chat.1}),
    )
    .await?;
    let waiting: Vec<Uuid> =
        serde_json::from_value(cancelled["cancelled"].clone()).context("cancelled IM inputs")?;
    summary.cancelled_waiting += waiting.len();
    for id in &waiting {
        cover(daemon, *id).await;
    }
    // History records a Runtime cancellation when Chet reports it.
    let deadline = tokio::time::Instant::now() + OUTCOME_WAIT;
    while !cancelled_in_runtime.is_empty() && tokio::time::Instant::now() < deadline {
        let work = call(daemon, "chet_history_im_work", json!({"by":"user"})).await?;
        let answered: HashSet<String> = work["undelivered"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["id"].as_str().map(str::to_owned))
            .collect();
        let mut pending = Vec::new();
        for id in cancelled_in_runtime {
            if answered.contains(&id.to_string()) {
                cover(daemon, id).await;
            } else {
                pending.push(id);
            }
        }
        cancelled_in_runtime = pending;
        if !cancelled_in_runtime.is_empty() {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    Ok(summary)
}

/// Record that the `/stop` reply reported this input's outcome.
pub(crate) async fn cover(daemon: &DaemonClient, input_id: Uuid) {
    if let Err(error) = call(
        daemon,
        "chet_history_im_delivery",
        json!({"by":"user","input_id":input_id,"status":"covered"}),
    )
    .await
    {
        tracing::warn!(%error, "Could not record a /stop reply as the IM delivery");
    }
}

pub(crate) async fn call(daemon: &DaemonClient, op: &str, args: Value) -> Result<Value> {
    let response = daemon
        .call(&DaemonRequest {
            v: 1,
            op: op.into(),
            args: args
                .as_object()
                .context("invalid internal request")?
                .clone(),
        })
        .await?;
    if !response.ok {
        let code = response
            .error
            .map(|error| error.code)
            .unwrap_or_else(|| "daemon_error".into());
        bail!("{op} failed ({code})");
    }
    Ok(Value::Object(response.result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_reply_says_what_was_stopped() {
        let reply = |summary: StopSummary| summary.reply();
        assert_eq!(reply(StopSummary::default()), "当前没有正在处理的回复。");
        assert_eq!(
            reply(StopSummary {
                stopped_turn: true,
                cancelled_waiting: 2,
                ..Default::default()
            }),
            "已停止当前回复。已取消排队中的消息。"
        );
        assert_eq!(
            reply(StopSummary {
                shared_turn: true,
                ..Default::default()
            }),
            "当前回复包含其他会话的内容，暂无法从钉钉停止。"
        );
        assert_eq!(
            reply(StopSummary {
                still_runs: true,
                ..Default::default()
            }),
            "你刚才的消息已进入处理队列，无法停止，仍会继续执行。"
        );
    }

    #[tokio::test]
    async fn a_stop_after_the_input_was_taken_blocks_its_submission() {
        let stops = ChetImStops::default();
        let id = Uuid::new_v4();
        let in_hand = InHand::take(&stops, id, "g_a", "cid-me");
        *lock(&stops.stops)
            .entry(("g_a".into(), "cid-me".into()))
            .or_default() += 1;
        assert!(in_hand.submit_gate().await.is_none());
    }

    #[tokio::test]
    async fn a_stop_for_another_chat_does_not_block_submission() {
        let stops = ChetImStops::default();
        let in_hand = InHand::take(&stops, Uuid::new_v4(), "g_a", "cid-me");
        *lock(&stops.stops)
            .entry(("g_a".into(), "cid-other".into()))
            .or_default() += 1;
        let gate = in_hand.submit_gate().await;
        assert!(gate.is_some());
        drop(gate);
        in_hand.submitted();
        assert_eq!(
            lock(&stops.in_hand).as_ref().map(|(_, _, phase)| *phase),
            Some(Phase::Submitted)
        );
        drop(in_hand);
        assert!(lock(&stops.in_hand).is_none());
    }
}
