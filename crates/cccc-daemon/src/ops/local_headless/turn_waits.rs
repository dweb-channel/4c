//! Evidence for a possible draft on cancellation. Never infer completion
//! or cancel a provider from elapsed time or from an open tool alone.
use super::{ActiveTurn, direct_reply};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
enum Tool {
    Timer,
    Command,
    Other,
}

#[derive(Debug, Default)]
pub(super) struct TurnWaits {
    // Only outstanding IDs and their start order. No commands or output.
    active: BTreeMap<String, (usize, Tool)>,
    started: usize,
    latest_finished: usize,
}

impl ActiveTurn {
    pub(super) fn note_activity(&mut self, event: &str, data: &Map<String, Value>, agy: bool) {
        let Some(id) = data
            .get("activity_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let title = data
            .get("tool_name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if event == "headless.activity.started" {
            direct_reply::on_tool_started(&mut self.segments, title);
            let kind = if direct_reply::is_long_wait_schedule_tool(title) {
                Tool::Timer
            } else if !agy {
                return;
            } else if data.get("kind").and_then(Value::as_str) == Some("command") {
                Tool::Command
            } else {
                Tool::Other
            };
            let waits = &mut self.waits;
            waits.started += 1;
            waits
                .active
                .entry(id.to_owned())
                .or_insert((waits.started, kind));
        } else if event == "headless.activity.completed"
            && let Some((order, _)) = self.waits.active.remove(id)
        {
            self.waits.latest_finished = self.waits.latest_finished.max(order);
        }
    }
}

impl TurnWaits {
    pub(super) fn draft_field(&self) -> Option<&'static str> {
        if self.active.values().any(|(_, kind)| *kind == Tool::Timer) {
            return Some("cancelled_schedule_draft");
        }
        // A foreground command alone is insufficient. A different tool
        // must have both started and finished after this command started.
        self.active
            .values()
            .any(|(order, kind)| *kind == Tool::Command && *order < self.latest_finished)
            .then_some("cancelled_command_draft")
    }
}
