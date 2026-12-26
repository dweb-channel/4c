//! What the current turn is doing, for the Chet page to show while it runs. It
//! lives with the turn and is never saved: history keeps only the result.
use super::super::codex_voice_analyst::{ProtocolEvent, redact_tool_text};
use super::super::local_headless::{plan_activity, tool_activity};
use super::*;
use serde_json::{Map, Value, json};

/// Kept before redaction, with room for a private value cut at either end.
const RAW_THINKING_BYTES: usize = 12 * 1024;
const THINKING_BYTES: usize = 8 * 1024;
const MAX_ACTIVITIES: usize = 40;
const MAX_ACTIVITY_BYTES: usize = 96 * 1024;

/// One observation of the current turn.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LiveTurn {
    pub turn_id: String,
    pub delegation_ids: Vec<String>,
    /// Grows with every change to this turn.
    pub revision: u64,
    pub thinking: String,
    pub thinking_truncated: bool,
    pub activities: Vec<Value>,
    pub text: String,
}

/// The parts of a running turn that no result keeps.
#[derive(Debug, Default)]
pub(super) struct Work {
    revision: u64,
    thinking: String,
    thinking_truncated: bool,
    activities: Vec<Map<String, Value>>,
}

impl Work {
    /// Record what an event shows of the turn.
    pub(super) fn observe(&mut self, private: &[String], event: &ProtocolEvent<'_>, turn: &str) {
        let activity = match event {
            ProtocolEvent::ThoughtDelta(delta) => {
                self.thinking.push_str(delta);
                if self.thinking.len() > RAW_THINKING_BYTES {
                    self.thinking = tail(&self.thinking, RAW_THINKING_BYTES).to_owned();
                    self.thinking_truncated = true;
                }
                None
            }
            ProtocolEvent::Tool(call) => {
                let Some((_, activity)) = tool_activity(private, call, turn) else {
                    return;
                };
                Some(activity)
            }
            ProtocolEvent::Plan(entries) => {
                let Some(activity) = plan_activity(private, entries, turn) else {
                    return;
                };
                Some(activity)
            }
            ProtocolEvent::MessageDelta { .. } | ProtocolEvent::ItemCompleted(_) => None,
            _ => return,
        };
        self.revision += 1;
        if let Some(activity) = activity {
            self.put(activity);
        }
    }

    fn put(&mut self, activity: Map<String, Value>) {
        // An update may leave out what the start already told.
        if let Some(known) = self
            .activities
            .iter_mut()
            .find(|known| known["activity_id"] == activity["activity_id"])
        {
            known.extend(activity);
        } else {
            let mut activity = activity;
            activity.insert("ts".into(), json!(cccc_contracts::utc_now()));
            self.activities.push(activity);
        }
        let size = |activity: &Map<String, Value>| {
            serde_json::to_string(activity).map_or(0, |text| text.len())
        };
        let mut bytes = self.activities.iter().map(size).sum::<usize>();
        while self.activities.len() > MAX_ACTIVITIES
            || (bytes > MAX_ACTIVITY_BYTES && self.activities.len() > 1)
        {
            bytes -= size(&self.activities.remove(0));
        }
    }
}

impl AnalystLifecycle {
    /// The current turn, or None when nothing runs that may be shown. While
    /// the lifecycle is busy this is the last observation.
    pub(crate) fn live(&self) -> Option<LiveTurn> {
        let mut last = self
            .last_live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Ok(state) = self.state.try_lock() {
            let mut live = state.active.as_ref().and_then(shown);
            drop(state);
            if let Some(live) = &mut live {
                // Whole, so a private value split between deltas is still found.
                let safe = redact_tool_text(&live.thinking, &self.private);
                let shown = tail(&safe, THINKING_BYTES);
                live.thinking_truncated |= shown.len() < safe.len();
                live.thinking = shown.to_owned();
            }
            *last = live;
        }
        last.clone()
    }
}

fn shown(active: &ActiveTurn) -> Option<LiveTurn> {
    // Another member's private result: the page says only that Chet works.
    if active
        .delegation_ids
        .iter()
        .any(|id| id.starts_with("voice-result:"))
    {
        return None;
    }
    let text = if active.result_overflowed || active.completed_text.is_empty() {
        &active.deltas
    } else {
        &active.completed_text
    };
    Some(LiveTurn {
        turn_id: active.turn_id.clone(),
        delegation_ids: active.delegation_ids.clone(),
        revision: active.work.revision,
        thinking: active.work.thinking.clone(),
        thinking_truncated: active.work.thinking_truncated,
        activities: active
            .work
            .activities
            .iter()
            .cloned()
            .map(Value::Object)
            .collect(),
        text: text.clone(),
    })
}

/// The last `limit` bytes at most, starting at a character.
fn tail(text: &str, limit: usize) -> &str {
    let mut start = text.len().saturating_sub(limit);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}
