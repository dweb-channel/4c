use super::events::{ActiveTurn, ToolCall, publish};
use crate::ops::codex_voice_analyst::tool_facts::{Change, result_text};
use crate::ops::codex_voice_analyst::{AnalystEvent, ProtocolEvent, ToolFacts};
use serde_json::{Value, json};
use std::collections::HashMap;
use tokio::sync::broadcast;

pub(super) fn remember_tool_call(update: &Value, tool_calls: &mut HashMap<String, ToolCall>) {
    let Some(id) = update.get("toolCallId").and_then(Value::as_str) else {
        return;
    };
    let entry = tool_calls.entry(id.to_owned()).or_default();
    if let Some(title) = update.get("title").and_then(Value::as_str) {
        entry.title = title.to_owned();
    }
    if let Some(raw_input) = update.get("rawInput") {
        entry.raw_input = raw_input.clone();
    }
    if let Some(kind) = update.get("kind").and_then(Value::as_str) {
        entry.kind = kind.to_owned();
    }
    // Both replace what an earlier frame gave, as ACP defines.
    if update["locations"].is_array() {
        entry.locations = update["locations"].clone();
    }
    if update["content"].is_array() {
        entry.content = update["content"].clone();
    }
}

/// What the call is known to do so far, with its outcome once it has one.
pub(super) fn tool_facts(call: &ToolCall, update: &Value, phase: Option<&str>) -> ToolFacts {
    let mut facts = ToolFacts::of_call(&call.title, &call.raw_input);
    let known = match call.kind.as_str() {
        "read" => Some("read"),
        "search" => Some("search"),
        "edit" | "delete" | "move" => Some("patch"),
        "execute" => Some("command"),
        "fetch" => Some("web"),
        "think" => Some("tool"),
        _ => None,
    };
    if let Some(kind) = known {
        facts.set_kind(kind);
    }
    let diffs = call
        .content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "diff")
        .collect::<Vec<_>>();
    if !diffs.is_empty() {
        facts.set_kind("patch");
    }
    for place in call
        .locations
        .as_array()
        .into_iter()
        .flatten()
        .chain(diffs.iter().copied())
    {
        facts.add_path(place["path"].as_str().unwrap_or_default());
    }
    // Some agents give a command only as the title, in backquotes.
    if facts.kind.as_deref() == Some("command") && facts.command.is_none() {
        facts.command = call
            .title
            .strip_prefix('`')
            .and_then(|title| title.strip_suffix('`'))
            .map(str::to_owned);
    }
    let failed = phase == Some("failed");
    if !failed && phase != Some("completed") {
        return facts;
    }
    if !failed {
        for diff in diffs {
            let text = |field: &str| diff[field].as_str().unwrap_or_default();
            facts.add_change(Change::between(text("oldText"), text("newText")));
        }
    }
    facts.finish(&output_text(&call.content, &update["rawOutput"]), failed);
    facts
}

/// The readable text of a result. A provider's own record of the call is not.
fn output_text(content: &Value, raw_output: &Value) -> String {
    let blocks = content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "content")
        .map(|block| block["content"].clone())
        .collect::<Vec<_>>();
    let text = result_text(&Value::Array(blocks));
    if !text.trim().is_empty() {
        return text;
    }
    raw_output
        .as_str()
        .or_else(|| {
            [
                "formatted_output",
                "aggregated_output",
                "output",
                "stdout",
                "stderr",
                "error",
            ]
            .iter()
            .filter_map(|field| raw_output[*field].as_str())
            .find(|text| !text.trim().is_empty())
        })
        .or_else(|| raw_output.pointer("/output/OkayOutput")?.as_str())
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn publish_mcp_result(
    update: &Value,
    tool_calls: &mut HashMap<String, ToolCall>,
    events: &broadcast::Sender<AnalystEvent>,
    generation: &str,
    session_id: &str,
    active: Option<&ActiveTurn>,
) {
    let Some(turn) = active else { return };
    let Some(id) = update.get("toolCallId").and_then(Value::as_str) else {
        return;
    };
    let remembered = tool_calls.remove(id).unwrap_or_default();
    let raw_output = &update["rawOutput"];
    if raw_output.get("type").and_then(Value::as_str) != Some("mcp_tool_result") {
        return;
    }
    let server = raw_output
        .get("server_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let tool = raw_output
        .get("tool_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if server.is_empty() || tool.is_empty() {
        return;
    }
    let text = raw_output
        .pointer("/output/OkayOutput")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let structured = serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
    let result = if structured.is_null() {
        json!({"content":[{"type":"text","text":text}]})
    } else {
        json!({
            "content":[{"type":"text","text":text}],
            "structuredContent":structured,
        })
    };
    publish(
        events,
        generation,
        ProtocolEvent::item(json!({
            "id":id,
            "type":"mcpToolCall",
            "status":"completed",
            "server":server,
            "tool":tool,
            "title":remembered.title,
            "arguments":{"tool_arguments":remembered.raw_input},
            "result":result,
        }))
        .frame(session_id, &turn.turn_id),
    );
}
