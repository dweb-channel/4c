//! One Claude turn, told in the events every managed adapter publishes.
use super::super::pi_rpc::call_detail;
use super::super::tool_facts::{Change, result_text};
use super::super::{ProtocolEvent, ToolActivity, ToolFacts};
use super::{AnalystEvent, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use tokio::sync::broadcast;

/// Where a turn's events go.
pub(super) struct Feed {
    pub(super) events: broadcast::Sender<AnalystEvent>,
    pub(super) generation: String,
    pub(super) thread: String,
}

impl Feed {
    /// A frame about the session rather than one of its turns.
    pub(super) fn notify(&self, method: &str, mut params: Value) {
        params["threadId"] = json!(self.thread);
        self.send(json!({"method":method,"params":params}), None);
    }

    pub(super) fn publish(&self, turn: &str, event: ProtocolEvent<'_>, input: Option<&str>) {
        self.send(event.frame(&self.thread, turn), input);
    }

    fn send(&self, message: Value, input: Option<&str>) {
        let _ = self.events.send(AnalystEvent {
            generation: self.generation.clone(),
            message,
            requested_delegation_id: input.map(str::to_owned),
        });
    }
}

struct ToolCall {
    title: String,
    detail: String,
    facts: ToolFacts,
    /// Kept for edits only, whose result does not always say what changed.
    input: Value,
}

/// A turn Claude is running. Subagents work inside it, but what they write
/// (`parent_tool_use_id`) never gets here.
pub(super) struct Turn {
    pub(super) id: String,
    /// The UUID of the submitted input this turn answers.
    pub(super) input: Option<String>,
    pub(super) cancelling: bool,
    /// Messages whose text already arrived in pieces.
    streamed: BTreeSet<String>,
    message: String,
    wrote: bool,
    failure: Option<(String, String)>,
    tools: BTreeMap<String, ToolCall>,
}

impl Turn {
    /// `submitted` holds the input's UUID and the submission it came from.
    pub(super) fn start(feed: &Feed, id: String, submitted: Option<(String, &str)>) -> Self {
        feed.publish(
            &id,
            ProtocolEvent::TurnStarted,
            submitted.as_ref().map(|(_, delegation)| *delegation),
        );
        Self {
            id,
            input: submitted.map(|(uuid, _)| uuid),
            cancelling: false,
            streamed: BTreeSet::new(),
            message: String::new(),
            wrote: false,
            failure: None,
            tools: BTreeMap::new(),
        }
    }

    fn publish(&self, feed: &Feed, event: ProtocolEvent<'_>) {
        feed.publish(&self.id, event, None);
    }

    fn write(&mut self, feed: &Feed, item: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        self.wrote = true;
        self.publish(
            feed,
            ProtocolEvent::MessageDelta {
                item: Some(item),
                delta: text,
            },
        );
    }

    fn wrote_item(&self, feed: &Feed, item: &str, text: &str) {
        self.publish(feed, ProtocolEvent::message(Some(item), text));
    }

    pub(super) fn observe(&mut self, feed: &Feed, record: &Value) {
        match record["type"].as_str().unwrap_or_default() {
            "stream_event" => self.stream(feed, &record["event"]),
            "assistant" => self.assistant(feed, record),
            "user" => self.tool_results(feed, record),
            _ => {}
        }
    }

    fn stream(&mut self, feed: &Feed, event: &Value) {
        if event["type"] == "message_start" {
            self.message = event["message"]["id"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            return;
        }
        if event["type"] != "content_block_delta" {
            return;
        }
        let delta = &event["delta"];
        match delta["type"].as_str() {
            Some("text_delta") => {
                let item = self.message.clone();
                self.streamed.insert(item.clone());
                self.write(feed, &item, delta["text"].as_str().unwrap_or_default());
            }
            Some("thinking_delta") => {
                if let Some(text) = delta["thinking"].as_str().filter(|text| !text.is_empty()) {
                    self.publish(feed, ProtocolEvent::ThoughtDelta(text));
                }
            }
            _ => {}
        }
    }

    fn assistant(&mut self, feed: &Feed, record: &Value) {
        let message = &record["message"];
        let item = message["id"].as_str().unwrap_or_default();
        let blocks = message["content"].as_array().into_iter().flatten();
        for block in blocks {
            match block["type"].as_str() {
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default();
                    // Claude reports a failed request as a message of its own.
                    if let Some(code) = record["error"].as_str() {
                        self.failure = Some((code.to_owned(), text.trim().to_owned()));
                        continue;
                    }
                    if !self.streamed.contains(item) {
                        self.write(feed, item, text);
                    }
                    if !text.is_empty() {
                        self.wrote_item(feed, item, text);
                    }
                }
                Some("tool_use" | "server_tool_use" | "mcp_tool_use") => {
                    self.tool_started(feed, block);
                }
                _ => {}
            }
        }
    }

    fn tool_started(&mut self, feed: &Feed, block: &Value) {
        let (Some(id), Some(title)) = (block["id"].as_str(), block["name"].as_str()) else {
            return;
        };
        let input = &block["input"];
        if title == "TodoWrite" {
            let entries = input["todos"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|todo| json!({"content":todo["content"],"status":todo["status"]}))
                .collect::<Vec<_>>();
            self.publish(feed, ProtocolEvent::Plan(entries.into()));
            return;
        }
        if self.tools.contains_key(id) {
            return;
        }
        let call = ToolCall {
            title: title.chars().take(400).collect(),
            detail: detail(title, input),
            input: if item_type(title) == "fileChange" || title == "MultiEdit" {
                input.clone()
            } else {
                Value::Null
            },
            facts: ToolFacts::of_call(title, input),
        };
        self.tool_activity(feed, id, &call, "started");
        self.tools.insert(id.to_owned(), call);
    }

    fn tool_results(&mut self, feed: &Feed, record: &Value) {
        let blocks = record["message"]["content"].as_array();
        for block in blocks.into_iter().flatten() {
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            if let Some(mut call) = self.tools.remove(id) {
                let failed = block["is_error"] == true;
                if !failed && call.facts.kind.as_deref() == Some("patch") {
                    for change in changes(&call.input, &record["tool_use_result"]) {
                        call.facts.add_change(change);
                    }
                }
                call.facts.finish(&result_text(&block["content"]), failed);
                let phase = if failed { "failed" } else { "completed" };
                self.tool_activity(feed, id, &call, phase);
            }
        }
    }

    fn tool_activity(&self, feed: &Feed, id: &str, call: &ToolCall, phase: &str) {
        self.publish(
            feed,
            ProtocolEvent::Tool(ToolActivity {
                title: &call.title,
                item: Some(id),
                phase: Some(phase),
                item_type: Some(item_type(&call.title)),
                detail: Some(&call.detail),
                facts: call.facts.clone(),
            }),
        );
    }

    /// `result` ended the turn. `refusal` is a reason of CCCC's own.
    pub(super) fn finish(mut self, feed: &Feed, result: &Value, refusal: Option<&str>) {
        let failed = result["is_error"] == true || result["subtype"] != "success";
        let aborted = result["terminal_reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("aborted"));
        if let Some(reason) = refusal {
            return self.end(feed, "failed", Some(json!({"message":reason})));
        }
        if self.cancelling || aborted {
            return self.end(feed, "interrupted", None);
        }
        if !failed {
            // A turn can end without a reply of its own: a hook that held the
            // input back leaves its message only here.
            if !self.wrote
                && let Some(text) = result["result"].as_str().filter(|text| !text.is_empty())
            {
                self.write(feed, "result", text);
                self.wrote_item(feed, "result", text);
            }
            return self.end(feed, "completed", None);
        }
        let (code, message) = self.failure.take().unwrap_or_default();
        let reason = [
            message,
            result["errors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("; "),
            result["result"].as_str().unwrap_or_default().to_owned(),
            result["terminal_reason"]
                .as_str()
                .or(result["subtype"].as_str())
                .map(|reason| format!("Claude Code ended the turn: {reason}"))
                .unwrap_or_default(),
        ]
        .into_iter()
        .find(|reason| !reason.trim().is_empty())
        .unwrap_or_else(|| "Claude Code ended the turn without a reason".to_owned());
        self.end(feed, "failed", Some(json!({"code":code,"message":reason})));
    }

    pub(super) fn end(self, feed: &Feed, status: &str, error: Option<Value>) {
        feed.publish(&self.id, ProtocolEvent::completed(status, error), None);
    }
}

/// The activity categories a Codex trace uses, so the Web labels them alike.
fn item_type(tool: &str) -> &'static str {
    match tool {
        "Bash" => "commandExecution",
        "Edit" | "Write" | "NotebookEdit" => "fileChange",
        _ if tool.starts_with("mcp__") => "mcpToolCall",
        _ => "toolCall",
    }
}

/// What an accepted edit changed: Claude's own patch where it gives one, the
/// arguments otherwise.
fn changes(input: &Value, result: &Value) -> Vec<Change> {
    let hunks = result["structuredPatch"].as_array();
    if let Some(hunks) = hunks.filter(|hunks| !hunks.is_empty()) {
        let lines = hunks
            .iter()
            .filter_map(|hunk| hunk["lines"].as_array())
            .flatten()
            .filter_map(Value::as_str);
        return vec![Change::from_unified(std::iter::once("@@").chain(lines))];
    }
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    if let Some(edits) = input["edits"].as_array() {
        return edits
            .iter()
            .map(|edit| Change::between(&text(&edit["old_string"]), &text(&edit["new_string"])))
            .collect();
    }
    let new = ["new_string", "content", "new_source"]
        .iter()
        .find_map(|field| input[*field].as_str());
    new.map(|new| Change::between(&text(&input["old_string"]), new))
        .into_iter()
        .collect()
}

/// A program or file name, under the rule Pi's calls follow.
fn detail(tool: &str, input: &Value) -> String {
    match tool {
        "Bash" => call_detail("bash", &json!({"command":input["command"]})),
        "Read" | "Edit" | "Write" => call_detail("read", &json!({"path":input["file_path"]})),
        "NotebookEdit" => call_detail("read", &json!({"path":input["notebook_path"]})),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_call_tells_what_it_changed() {
        let (events, mut receiver) = tokio::sync::broadcast::channel(16);
        let feed = Feed {
            events,
            generation: "g".into(),
            thread: "t".into(),
        };
        let mut turn = Turn::start(&feed, "turn-1".into(), None);
        let mut facts = |name: &str, input: Value, content: Value, result: Value| {
            turn.observe(
                &feed,
                &json!({"type":"assistant","message":{"id":"m","content":[
                {"type":"tool_use","id":"c","name":name,"input":input}]}}),
            );
            turn.observe(
                &feed,
                &json!({"type":"user","tool_use_result":result,"message":{"content":[
                {"type":"tool_result","tool_use_id":"c","content":content}]}}),
            );
            let mut last = Value::Null;
            while let Ok(event) = receiver.try_recv() {
                last = event.message["params"]["facts"].clone();
            }
            last
        };
        assert_eq!(
            facts(
                "Edit",
                json!({"file_path":"/w/a.rs","old_string":"a\nb","new_string":"a\nc"}),
                json!("updated"),
                Value::Null
            ),
            json!({"kind":"patch","file_paths":["/w/a.rs"],"diff":[1,1],"output":"-b\n+c"})
        );
        // Overwriting a file: only Claude knows what was there before.
        assert_eq!(
            facts(
                "Write",
                json!({"file_path":"/w/a.rs","content":"a\nd"}),
                json!("updated"),
                json!({"structuredPatch":[{"lines":[" a","-c","+d"]}]})
            )["diff"],
            json!([1, 1])
        );
        assert_eq!(
            facts(
                "Bash",
                json!({"command":"ls -a"}),
                json!([{"type":"text","text":"a.rs"}]),
                Value::Null
            ),
            json!({"kind":"command","command":"ls -a","output":"a.rs"})
        );
    }
}
