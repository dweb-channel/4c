//! Normalization of Codex `app-server` JSON-RPC notifications and interactive
//! server requests into CCCC's canonical structured stream events.
//!
//! Used exclusively when Codex runs in `RuntimeMode::Structured` for a Group
//! actor or a voice role. Default TUI Codex keeps raw `app-server` frames
//! untouched.

use super::tool_facts::{Change, result_text};
use crate::ops::codex_voice_analyst::{ProtocolEvent, ToolActivity, ToolFacts};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;

const MAX_PLAN_ENTRIES: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentMessagePhase {
    Commentary,
    PartialAnswer,
    FinalAnswer,
}

impl AgentMessagePhase {
    fn from_value(value: Option<&Value>) -> Option<Self> {
        match value.and_then(Value::as_str).map(str::trim) {
            Some("commentary") => Some(Self::Commentary),
            Some("partial_answer") => Some(Self::PartialAnswer),
            Some("final_answer") => Some(Self::FinalAnswer),
            _ => None,
        }
    }
}

/// Stateful per-connection normalizer for Codex `app-server` notifications.
///
/// Tracks `agentMessage.phase` from `item/started` so `item/agentMessage/delta`
/// frames (which carry only `itemId`) can drop `commentary` narration while
/// keeping `final_answer` / `partial_answer` and falling back to `direct_reply`
/// segmentation when `phase` is absent.
///
/// Sub-agents share the connection but run on threads of their own, so each
/// thread keeps its own turn.
#[derive(Debug, Default)]
pub(super) struct CodexStreamNormalizer {
    threads: HashMap<String, TurnItems>,
}

#[derive(Debug, Default)]
struct TurnItems {
    item_phases: HashMap<String, Option<AgentMessagePhase>>,
    streamed_items: HashSet<String>,
    reasoning_parts_seen: HashSet<String>,
}

impl CodexStreamNormalizer {
    pub(super) fn normalize(&mut self, message: Value) -> Vec<Value> {
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return Vec::new();
        };
        let params = message.get("params").unwrap_or(&Value::Null);
        let thread = thread_id(params);
        if matches!(method, "turn/started" | "turn/completed") {
            self.threads.remove(thread);
            return vec![message];
        }
        if method == "turn/plan/updated" {
            return plan_updated(params);
        }
        if !method.starts_with("item/") {
            // Session, rate-limit and status notifications consumed by `output.rs`.
            return vec![message];
        }
        let items = self.threads.entry(thread.to_owned()).or_default();
        match method {
            "item/started" => items.handle_item_started(params),
            "item/completed" => items.handle_item_completed(params),
            "item/agentMessage/delta" => items.handle_agent_message_delta(message),
            "item/reasoning/summaryPartAdded" => items.handle_reasoning_part_added(params),
            "item/reasoning/summaryTextDelta" => items.handle_reasoning_text_delta(params),
            _ => vec![message],
        }
    }
}

/// The thread a notification or request names, or `""`.
fn thread_id(params: &Value) -> &str {
    params["threadId"].as_str().unwrap_or_default().trim()
}

impl TurnItems {
    fn handle_item_started(&mut self, params: &Value) -> Vec<Value> {
        let Some(item) = params.get("item") else {
            return Vec::new();
        };
        let item_type = item.get("type").and_then(Value::as_str).unwrap_or_default();
        let item_id = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if item_type == "agentMessage" {
            if !item_id.is_empty() {
                let phase = AgentMessagePhase::from_value(item.get("phase"));
                self.item_phases.insert(item_id.to_owned(), phase);
            }
            return Vec::new();
        }
        tool_activity_event(params, item, "started")
            .into_iter()
            .collect()
    }

    fn handle_item_completed(&mut self, params: &Value) -> Vec<Value> {
        let Some(item) = params.get("item") else {
            return Vec::new();
        };
        let item_type = item.get("type").and_then(Value::as_str).unwrap_or_default();
        let item_id = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if item_type == "agentMessage" {
            let phase = AgentMessagePhase::from_value(item.get("phase"))
                .or_else(|| self.item_phases.get(item_id).copied().flatten());
            let had_delta = !item_id.is_empty() && self.streamed_items.remove(item_id);
            if !item_id.is_empty() {
                self.item_phases.remove(item_id);
            }
            if phase == Some(AgentMessagePhase::Commentary) || had_delta {
                return Vec::new();
            }
            let text = item.get("text").and_then(Value::as_str).unwrap_or_default();
            if text.is_empty() {
                return Vec::new();
            }
            return vec![frame(
                params,
                ProtocolEvent::MessageDelta {
                    item: Some(item_id),
                    delta: text,
                },
            )];
        }
        let phase = if item_failed(item_type, item) {
            "failed"
        } else {
            "completed"
        };
        tool_activity_event(params, item, phase)
            .into_iter()
            .collect()
    }

    fn handle_agent_message_delta(&mut self, message: Value) -> Vec<Value> {
        let item_id = message
            .pointer("/params/itemId")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if !item_id.is_empty() {
            if let Some(Some(AgentMessagePhase::Commentary)) = self.item_phases.get(item_id) {
                return Vec::new();
            }
            self.streamed_items.insert(item_id.to_owned());
        }
        vec![message]
    }

    fn handle_reasoning_part_added(&mut self, params: &Value) -> Vec<Value> {
        let item_id = params
            .get("itemId")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        let summary_index = params
            .get("summaryIndex")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if item_id.is_empty() {
            return Vec::new();
        }
        let inserted = self.reasoning_parts_seen.insert(item_id.to_owned());
        if inserted || summary_index <= 0 {
            return Vec::new();
        }
        vec![frame(params, ProtocolEvent::ThoughtDelta("\n\n"))]
    }

    fn handle_reasoning_text_delta(&mut self, params: &Value) -> Vec<Value> {
        let delta = params
            .get("delta")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if delta.is_empty() {
            return Vec::new();
        }
        if let Some(item_id) = params
            .get("itemId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            self.reasoning_parts_seen.insert(item_id.to_owned());
        }
        vec![frame(params, ProtocolEvent::ThoughtDelta(delta))]
    }
}

fn plan_updated(params: &Value) -> Vec<Value> {
    let Some(plan) = params.get("plan").and_then(Value::as_array) else {
        return Vec::new();
    };
    let entries: Vec<Value> = plan
        .iter()
        .take(MAX_PLAN_ENTRIES)
        .filter_map(|step| {
            let content = step.get("step").and_then(Value::as_str)?.trim();
            if content.is_empty() {
                return None;
            }
            let status = match step.get("status").and_then(Value::as_str) {
                Some("completed") => "completed",
                Some("inProgress" | "in_progress") => "in_progress",
                _ => "pending",
            };
            Some(json!({"content": content, "status": status}))
        })
        .collect();
    if entries.is_empty() {
        return Vec::new();
    }
    vec![frame(params, ProtocolEvent::Plan(entries.into()))]
}

fn item_failed(item_type: &str, item: &Value) -> bool {
    let status = item
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if matches!(status, "failed" | "declined" | "error") {
        return true;
    }
    match item_type {
        "commandExecution" => item
            .get("exitCode")
            .and_then(Value::as_i64)
            .is_some_and(|code| code != 0),
        "mcpToolCall" => item.get("error").is_some_and(|err| !err.is_null()),
        "dynamicToolCall" => item.get("success").and_then(Value::as_bool) == Some(false),
        _ => false,
    }
}

fn tool_activity_event(params: &Value, item: &Value, phase: &str) -> Option<Value> {
    let item_type = item.get("type").and_then(Value::as_str)?;
    let item_id = item
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())?;
    let (title, detail) = match item_type {
        "commandExecution" => {
            let cmd = extract_command(item.get("command"));
            let title = if cmd.is_empty() {
                "Run command".to_owned()
            } else {
                cmd.clone()
            };
            (title, cmd)
        }
        "fileChange" => {
            let paths = extract_change_paths(item.get("changes"));
            let title = match paths.as_slice() {
                [] => "Edit files".to_owned(),
                [single] => format!("Edit {single}"),
                many => format!("Edit {} files", many.len()),
            };
            (title, paths.join(", "))
        }
        "mcpToolCall" => {
            let server = item
                .get("server")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let tool = item
                .get("tool")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if tool.is_empty() {
                return None;
            }
            // Keep CCCC MCP tool names directly recognizable (`cccc_task`,
            // `cccc_agent_state`, ...) so `direct_reply` trailing-tool guards
            // and `WorkRhythmBar` label cleanup match uniformly.
            let title = if server.eq_ignore_ascii_case("cccc")
                || tool.to_ascii_lowercase().starts_with("cccc_")
                || server.is_empty()
            {
                tool.to_owned()
            } else {
                format!("{server}:{tool}")
            };
            let detail = item
                .get("error")
                .and_then(extract_error_message)
                .unwrap_or_default();
            (title, detail)
        }
        "webSearch" => {
            let query = item
                .get("query")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let title = if query.is_empty() {
                "Web search".to_owned()
            } else {
                format!("Search {query}")
            };
            (title, query.to_owned())
        }
        "dynamicToolCall" => {
            let tool = item
                .get("tool")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if tool.is_empty() {
                return None;
            }
            let namespace = item
                .get("namespace")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let title = if namespace.is_empty() {
                tool.to_owned()
            } else {
                format!("{namespace}:{tool}")
            };
            (title, String::new())
        }
        "imageView" => {
            let path = item
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let title = if path.is_empty() {
                "View image".to_owned()
            } else {
                format!("View {path}")
            };
            (title, path.to_owned())
        }
        _ => return None,
    };

    Some(frame(
        params,
        ProtocolEvent::Tool(ToolActivity {
            title: &title,
            item: Some(item_id),
            phase: Some(phase),
            item_type: Some(item_type),
            detail: (!detail.is_empty()).then_some(detail.as_str()),
            facts: tool_facts(item_type, item, phase),
        }),
    ))
}

fn tool_facts(item_type: &str, item: &Value, phase: &str) -> ToolFacts {
    let mut facts = ToolFacts::default();
    facts.set_kind(match item_type {
        "commandExecution" => "command",
        "fileChange" => "patch",
        "webSearch" => "web",
        "imageView" => "read",
        _ => "tool",
    });
    let present = |text: String| (!text.is_empty()).then_some(text);
    match item_type {
        "commandExecution" => facts.command = present(extract_command(item.get("command"))),
        "webSearch" => facts.query = item["query"].as_str().map(str::trim).map(str::to_owned),
        "imageView" => facts.add_path(item["path"].as_str().unwrap_or_default()),
        "fileChange" => {
            for path in extract_change_paths(item.get("changes")) {
                facts.add_path(&path);
            }
        }
        _ => {}
    }
    if phase == "started" {
        return facts;
    }
    let failed = phase == "failed";
    if item_type == "fileChange" && !failed {
        for change in item["changes"].as_array().into_iter().flatten() {
            let Some(diff) = change["diff"].as_str() else {
                continue;
            };
            // Codex gives the whole file for one it added or deleted.
            facts.add_change(match change["kind"]["type"].as_str() {
                Some("add") => Change::between("", diff),
                Some("delete") => Change::between(diff, ""),
                _ => Change::from_unified(diff.lines()),
            });
        }
    }
    let error = item.get("error").and_then(extract_error_message);
    let output = match item_type {
        "commandExecution" => item["aggregatedOutput"].as_str().map(str::to_owned),
        "mcpToolCall" => error.or_else(|| Some(result_text(&item["result"]["content"]))),
        "dynamicToolCall" => Some(result_text(&item["contentItems"])),
        _ => error,
    };
    facts.finish(&output.unwrap_or_default(), failed);
    facts
}

/// CCCC's own event, in the thread and turn a Codex notification names.
fn frame(params: &Value, event: ProtocolEvent<'_>) -> Value {
    let id = |field: &str| params[field].as_str().unwrap_or_default();
    event.frame(id("threadId"), id("turnId"))
}

fn extract_command(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ")
            .trim()
            .to_owned(),
        _ => String::new(),
    }
}

fn extract_change_paths(value: Option<&Value>) -> Vec<String> {
    let Some(changes) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for entry in changes {
        let path = entry
            .as_str()
            .or_else(|| entry.get("path").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(path) = path
            && !paths.iter().any(|existing| existing == path)
        {
            paths.push(path.to_owned());
        }
    }
    paths
}

fn extract_error_message(value: &Value) -> Option<String> {
    if value.is_null() {
        return None;
    }
    value
        .as_str()
        .or_else(|| value.get("message").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Interactive server-to-client requests handled in Codex `Structured` mode.
#[derive(Debug, Clone)]
enum PendingKind {
    UserInputQuestions { question_ids: Vec<String> },
    UserInputFreeText { question_id: String },
    McpElicitation,
}

#[derive(Debug, Clone)]
struct PendingEntry {
    rpc_id: Value,
    thread_id: String,
    turn_id: Option<String>,
    kind: PendingKind,
    descriptor: Value,
}

/// Tracks pending `item/tool/requestUserInput` and `mcpServer/elicitation/request`
/// server requests so CCCC's unified `ActorAcpControls` surface can render and
/// answer them instead of returning JSON-RPC `-32601`.
#[derive(Debug, Default)]
pub(super) struct CodexPendingInteractions {
    next_id: u64,
    entries: BTreeMap<String, PendingEntry>,
}

impl CodexPendingInteractions {
    /// Registers a supported Codex interactive server request and returns the
    /// canonical `cccc/approvalRequired` notification to broadcast, or `None` if
    /// the method is not an interactive request managed here.
    pub(super) fn register(&mut self, message: &Value) -> Option<Value> {
        let rpc_id = message.get("id")?.clone();
        let method = message.get("method").and_then(Value::as_str)?;
        let params = message.get("params").unwrap_or(&Value::Null);
        let thread_id = thread_id(params);
        let turn_id = params
            .get("turnId")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();

        self.next_id = self.next_id.wrapping_add(1);
        let request_id = format!("codex-interaction-{}", self.next_id);

        let (kind, descriptor) = match method {
            "item/tool/requestUserInput" => build_user_input_entry(&request_id, params)?,
            "mcpServer/elicitation/request" => build_elicitation_entry(&request_id, params),
            _ => return None,
        };
        self.entries.insert(
            request_id.clone(),
            PendingEntry {
                rpc_id,
                thread_id: thread_id.to_owned(),
                turn_id: (!turn_id.is_empty()).then(|| turn_id.to_owned()),
                kind,
                descriptor,
            },
        );
        Some(
            ProtocolEvent::ApprovalRequired {
                request_id: Some(&request_id),
            }
            .frame(thread_id, turn_id),
        )
    }

    pub(super) fn descriptors(&self) -> Vec<Value> {
        self.entries
            .values()
            .map(|entry| entry.descriptor.clone())
            .collect()
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    /// Removes pending interactions belonging to a completed/cancelled turn (plus
    /// any turn-unscoped requests on the same thread, e.g. MCP elicitations
    /// emitted without `turnId`), so stale cards never linger in the UI. A
    /// sub-agent's turn leaves the cards of every other thread alone.
    pub(super) fn clear_for_turn(&mut self, params: &Value) {
        let thread_id = thread_id(params);
        let turn_id = params["turn"]["id"].as_str().unwrap_or_default().trim();
        self.entries.retain(|_, entry| {
            let other_thread = !thread_id.is_empty()
                && !entry.thread_id.is_empty()
                && entry.thread_id != thread_id;
            let other_turn =
                !turn_id.is_empty() && entry.turn_id.as_deref().is_some_and(|id| id != turn_id);
            other_thread || other_turn
        });
    }

    /// Removes a pending interaction when Codex emits `serverRequest/resolved`.
    pub(super) fn clear_by_rpc_id(&mut self, rpc_id: &Value) {
        if rpc_id.is_null() {
            return;
        }
        self.entries.retain(|_, entry| &entry.rpc_id != rpc_id);
    }

    pub(super) fn take_permission_response(
        &mut self,
        request_id: &str,
        allow: bool,
    ) -> io::Result<(Value, Value)> {
        let entry = self.entries.get(request_id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("No pending Codex interaction with id '{request_id}'"),
            )
        })?;
        match &entry.kind {
            PendingKind::McpElicitation => {
                let entry = self.entries.remove(request_id).expect("checked entry");
                let result = if allow {
                    json!({"action": "accept", "content": {}})
                } else {
                    json!({"action": "decline", "content": null})
                };
                Ok((entry.rpc_id, result))
            }
            PendingKind::UserInputQuestions { .. } | PendingKind::UserInputFreeText { .. } => {
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Codex user input requests require a structured interaction response",
                ))
            }
        }
    }

    pub(super) fn take_interaction_response(
        &mut self,
        request_id: &str,
        reply: &Value,
    ) -> io::Result<(Value, Value)> {
        let entry = self.entries.get(request_id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("No pending Codex interaction with id '{request_id}'"),
            )
        })?;
        let response_payload = match &entry.kind {
            PendingKind::UserInputQuestions { question_ids } => {
                encode_question_answers(question_ids, reply)?
            }
            PendingKind::UserInputFreeText { question_id } => {
                encode_free_text_answer(question_id, reply)?
            }
            PendingKind::McpElicitation => encode_elicitation_reply(reply)?,
        };
        let entry = self.entries.remove(request_id).expect("checked entry");
        Ok((entry.rpc_id, response_payload))
    }
}

fn build_user_input_entry(request_id: &str, params: &Value) -> Option<(PendingKind, Value)> {
    let raw_questions = params.get("questions").and_then(Value::as_array)?;
    if raw_questions.is_empty() {
        return None;
    }
    let all_have_options = raw_questions.iter().all(|q| {
        q.get("options")
            .and_then(Value::as_array)
            .is_some_and(|opts| !opts.is_empty())
    });
    if all_have_options {
        let mut question_ids = Vec::with_capacity(raw_questions.len());
        let mut ui_questions = Vec::with_capacity(raw_questions.len());
        let mut title = String::new();
        for q in raw_questions {
            let id = q
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let header = q
                .get("header")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let prompt = q
                .get("question")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if title.is_empty() && !header.is_empty() {
                title = header.to_owned();
            }
            let options: Vec<Value> = q
                .get("options")
                .and_then(Value::as_array)?
                .iter()
                .filter_map(|opt| {
                    let label = opt
                        .get("label")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?;
                    let description = opt
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or_default();
                    let display = if description.is_empty() {
                        label.to_owned()
                    } else {
                        format!("{label} — {description}")
                    };
                    Some(json!({"id": label, "label": display}))
                })
                .collect();
            if options.is_empty() {
                return None;
            }
            let full_prompt = if !header.is_empty() && !prompt.is_empty() && header != prompt {
                format!("{header}: {prompt}")
            } else if !prompt.is_empty() {
                prompt.to_owned()
            } else {
                header.to_owned()
            };
            question_ids.push(id.to_owned());
            ui_questions.push(json!({
                "id": id,
                "prompt": full_prompt,
                "allowMultiple": false,
                "options": options,
            }));
        }
        let descriptor = json!({
            "request_id": request_id,
            "kind": "question",
            "title": if title.is_empty() { "Input requested" } else { title.as_str() },
            "questions": ui_questions,
        });
        Some((PendingKind::UserInputQuestions { question_ids }, descriptor))
    } else {
        let first = raw_questions.first()?;
        let question_id = first
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_owned();
        let header = first
            .get("header")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        let prompt = first
            .get("question")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        let descriptor = json!({
            "request_id": request_id,
            "kind": "pi_input",
            "title": if header.is_empty() { "Input requested" } else { header },
            "message": prompt,
        });
        Some((PendingKind::UserInputFreeText { question_id }, descriptor))
    }
}

fn build_elicitation_entry(request_id: &str, params: &Value) -> (PendingKind, Value) {
    let server_name = params
        .get("serverName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("MCP server");
    let message = params
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let url = params
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let details = match (message.is_empty(), url.is_empty()) {
        (false, false) => Value::String(format!("{message}\n{url}")),
        (false, true) => Value::String(message.to_owned()),
        (true, false) => Value::String(url.to_owned()),
        (true, true) => Value::Null,
    };
    let mut descriptor = json!({
        "request_id": request_id,
        "kind": "mcp_elicitation",
        "title": format!("MCP confirmation: {server_name}"),
    });
    if !details.is_null() {
        descriptor["details"] = details;
    }
    (PendingKind::McpElicitation, descriptor)
}

fn encode_question_answers(question_ids: &[String], reply: &Value) -> io::Result<Value> {
    let Some(outcome) = reply.get("outcome") else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Codex question response requires an outcome object",
        ));
    };
    let kind = outcome
        .get("outcome")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match kind {
        "skipped" | "cancelled" | "rejected" => Ok(json!({"answers": {}})),
        "answered" => {
            let items = outcome
                .get("answers")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Codex answered outcome requires an answers array",
                    )
                })?;
            let mut answers_map = Map::new();
            for item in items {
                let qid = item
                    .get("questionId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "Codex question answer missing questionId",
                        )
                    })?;
                if !question_ids.iter().any(|known| known == qid) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("Unknown Codex questionId '{qid}'"),
                    ));
                }
                let selected: Vec<Value> = item
                    .get("selectedOptionIds")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|s| Value::String(s.to_owned()))
                    .collect();
                answers_map.insert(qid.to_owned(), json!({"answers": selected}));
            }
            Ok(json!({"answers": answers_map}))
        }
        other => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Unsupported Codex question outcome '{other}'"),
        )),
    }
}

fn encode_free_text_answer(question_id: &str, reply: &Value) -> io::Result<Value> {
    if reply.get("cancelled").and_then(Value::as_bool) == Some(true) {
        return Ok(json!({"answers": {}}));
    }
    let value = reply.get("value").and_then(Value::as_str).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Codex free-text input response requires string 'value' or cancelled=true",
        )
    })?;
    let mut answers_map = Map::new();
    answers_map.insert(question_id.to_owned(), json!({"answers": [value]}));
    Ok(json!({"answers": answers_map}))
}

fn encode_elicitation_reply(reply: &Value) -> io::Result<Value> {
    if let Some(allow) = reply.get("allow").and_then(Value::as_bool) {
        return Ok(if allow {
            json!({"action": "accept", "content": {}})
        } else {
            json!({"action": "decline", "content": null})
        });
    }
    let action = reply.get("action").and_then(Value::as_str).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Codex MCP elicitation reply requires 'allow' boolean or 'action'",
        )
    })?;
    match action {
        "accept" => {
            let content = reply.get("content").cloned().unwrap_or_else(|| json!({}));
            Ok(json!({"action": "accept", "content": content}))
        }
        "decline" => Ok(json!({"action": "decline", "content": null})),
        "cancel" => Ok(json!({"action": "cancel", "content": null})),
        other => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Unsupported Codex MCP elicitation action '{other}'"),
        )),
    }
}

#[cfg(test)]
#[path = "codex_events_tests.rs"]
mod tests;
