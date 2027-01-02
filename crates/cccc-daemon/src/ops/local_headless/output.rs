use super::{ActiveTurn, Session, events};
use crate::ops::codex_voice_analyst::{
    INPUT_READ_METHOD, ProtocolEvent, RAW_OUTPUT_CHARS, ToolActivity, event_turn_id,
    redact_tool_text, sanitize_multiline_diagnostic, submitted_input,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Name the message a started turn answers, from the input the provider says
/// opened it. A turn nobody submitted has none: it is shown, never sent.
pub(super) fn bind_source(
    session: &Session,
    event: &mut crate::ops::codex_voice_analyst::AnalystEvent,
) {
    if ProtocolEvent::parse(&event.message) != Some(ProtocolEvent::TurnStarted) {
        return;
    }
    let source = event.requested_delegation_id.as_deref().and_then(|input| {
        session
            .delivery_sources
            .lock()
            .ok()
            .and_then(|mut sources| sources.take(input))
    });
    if let Some(params) = event.message["params"].as_object_mut() {
        match source {
            Some(source) => params.insert("event_id".into(), json!(source)),
            None => params.remove("event_id"),
        };
    }
}

pub(super) fn handle_message(session: &Session, message: Value) {
    // Account limits are not part of any turn; record them for the Actor.
    if crate::ops::usage_limits::observe_managed_message(
        &session.home,
        &session.group_id,
        &session.actor_id,
        session.usage_scope_key.as_deref(),
        &message,
    ) {
        return;
    }
    if message.get("id").is_some() {
        if message.get("method").and_then(Value::as_str).is_some() {
            respond_unsupported_server_request(session, &message);
        }
        return;
    }
    handle_announced_message(session, message);
}

// Keep the original message as the stream anchor. A later input changes the
// current task only once the provider actually reads it, including on replay.
fn turn_fields(generation: &str, turn_id: &str, active: Option<&ActiveTurn>) -> Map<String, Value> {
    let mut data = Map::from_iter([
        ("turn_id".into(), json!(turn_id)),
        ("stream_id".into(), json!(format!("{generation}:{turn_id}"))),
    ]);
    if let Some(turn) = active.filter(|turn| turn.turn_id == turn_id) {
        if let Some(source) = &turn.event_id {
            data.insert("event_id".into(), json!(source));
        }
        if let Some(source) = turn.joined.last() {
            data.insert("active_input_event_id".into(), json!(source));
        }
    }
    data
}

// Reuse the existing headless journal and frontend projection. Store only the
// normalized, selected event fields, never opaque protocol/configuration frames.
fn project_structured_event(session: &Session, message: &Value) {
    let Some(event) = ProtocolEvent::parse(message) else {
        return;
    };
    let turn_id = event_turn_id(message).unwrap_or_default();
    let mut data = turn_fields(
        session.managed.generation(),
        turn_id,
        session
            .active_turn
            .lock()
            .ok()
            .as_deref()
            .and_then(Option::as_ref),
    );
    let kind = match event {
        ProtocolEvent::TurnStarted => "headless.turn.started",
        ProtocolEvent::MessageDelta { delta, .. } => {
            if let Ok(mut active) = session.active_turn.lock()
                && let Some(turn) = active.as_mut()
            {
                super::direct_reply::append_text(&mut turn.segments.current_segment, delta);
            }
            data.insert("delta".into(), json!(delta));
            "headless.message.delta"
        }
        ProtocolEvent::ThoughtDelta(delta) => {
            let delta = sanitize_multiline_diagnostic(delta, &session.journal_private);
            if delta.is_empty() {
                return;
            }
            data.insert(
                "stream_id".into(),
                json!(format!(
                    "{}:{turn_id}:thinking",
                    session.managed.generation()
                )),
            );
            data.insert("phase".into(), json!("thinking"));
            data.insert("delta".into(), json!(delta));
            "headless.message.delta"
        }
        ProtocolEvent::Plan(entries) => {
            match plan_activity(&session.journal_private, &entries, turn_id) {
                Some(activity) => {
                    data.extend(activity);
                    "headless.activity.updated"
                }
                None => return,
            }
        }
        ProtocolEvent::ApprovalRequired { .. } => {
            crate::server_apns_wake::notify_urgent_change();
            data.insert("summary".into(), json!("Permission confirmation required"));
            data.insert("kind".into(), json!("approval"));
            "headless.activity.updated"
        }
        ProtocolEvent::Tool(call) => {
            match tool_activity(&session.journal_private, &call, turn_id) {
                Some((kind, activity)) => {
                    if let Ok(mut active) = session.active_turn.lock()
                        && let Some(turn) = active.as_mut()
                        && turn.turn_id == turn_id
                    {
                        turn.note_activity(
                            kind,
                            &activity,
                            session.managed.runtime() == cccc_contracts::ActorRuntime::Antigravity,
                        );
                    }
                    data.extend(activity);
                    kind
                }
                None => return,
            }
        }
        ProtocolEvent::TurnCompleted { .. } | ProtocolEvent::ItemCompleted(_) => return,
    };
    emit(session, kind, data);
}

/// A tool call the adapter identified as started or finished. Anonymous
/// progress titles stay out of the journal.
pub(in crate::ops) fn tool_activity(
    private: &[String],
    call: &ToolActivity<'_>,
    turn_id: &str,
) -> Option<(&'static str, Map<String, Value>)> {
    let item_id = call.item.filter(|id| !id.is_empty())?;
    let phase = call.phase?;
    // Redact before shortening, so the cut cannot split a private value.
    let redact = |text: &str| crate::ops::codex_voice_analyst::sanitize_diagnostic(text, private);
    let tool = redact(call.title).chars().take(400).collect::<String>();
    let item_type = call.item_type.unwrap_or("toolCall");
    let detail = redact(call.detail.unwrap_or_default());
    let (kind, status, summary) = match phase {
        "started" => ("headless.activity.started", "started", tool.clone()),
        "completed" => ("headless.activity.completed", "completed", tool.clone()),
        // The outcome leads, so a narrow trace that cuts the summary still shows it.
        "failed" => (
            "headless.activity.completed",
            "failed",
            format!("Failed: {tool}"),
        ),
        "updated" => ("headless.activity.updated", "updated", tool.clone()),
        _ => return None,
    };
    let mut activity = Map::from_iter([
        ("activity_id".into(), json!(format!("{turn_id}:{item_id}"))),
        ("kind".into(), json!(kind_of(call))),
        ("status".into(), json!(status)),
        ("summary".into(), json!(summary)),
        ("tool_name".into(), json!(tool)),
        ("raw_item_type".into(), json!(item_type)),
    ]);
    if !detail.is_empty() {
        let field = if item_type == "commandExecution" {
            "command"
        } else {
            "detail"
        };
        activity.insert(field.into(), json!(detail));
    }
    insert_facts(private, call, &mut activity);
    Some((kind, activity))
}

fn kind_of<'a>(call: &'a ToolActivity<'_>) -> &'a str {
    call.facts
        .kind
        .as_deref()
        .unwrap_or(match call.item_type.unwrap_or_default() {
            "commandExecution" => "command",
            "fileChange" => "patch",
            "webSearch" => "web",
            _ => "tool",
        })
}

const MAX_COMMAND_CHARS: usize = 400;
const MAX_QUERY_CHARS: usize = 200;
const MAX_PATH_CHARS: usize = 400;
const MAX_OUTPUT_CHARS: usize = 1200;

/// What the call works on and what came of it. Every text is redacted whole
/// and only then shortened.
fn insert_facts(private: &[String], call: &ToolActivity<'_>, activity: &mut Map<String, Value>) {
    let facts = &call.facts;
    let redact = |text: &str| redact_tool_text(text, private);
    let line = |text: &str, limit: usize| {
        let words = redact(text);
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        words.chars().take(limit).collect::<String>()
    };
    if let Some(command) = &facts.command {
        activity.insert("command".into(), json!(line(command, MAX_COMMAND_CHARS)));
    }
    if let Some(query) = &facts.query {
        activity.insert("query".into(), json!(line(query, MAX_QUERY_CHARS)));
    }
    if !facts.file_paths.is_empty() {
        let paths = facts
            .file_paths
            .iter()
            .map(|path| line(path, MAX_PATH_CHARS))
            .collect::<Vec<_>>();
        activity.insert("file_paths".into(), json!(paths));
    }
    if let Some((added, removed)) = facts.diff {
        activity.insert("diff_added".into(), json!(added));
        activity.insert("diff_removed".into(), json!(removed));
    }
    let Some(output) = facts.output.as_deref() else {
        return;
    };
    // CCCC's own tools answer with receipts and with messages shown elsewhere.
    // A file that keeps credentials has them in shapes nothing recognizes.
    if call.title.contains("cccc_")
        || facts.file_paths.iter().any(|path| keeps_credentials(path))
        || facts.command.as_deref().is_some_and(|command| {
            command
                .split(|c: char| c.is_whitespace() || "'\"=<>|;&()".contains(c))
                .any(keeps_credentials)
        })
    {
        return;
    }
    let safe = redact(output);
    // An output cut on its way here may end inside a private value. That end is
    // out of sight unless redaction took most of the text before it.
    if output.chars().count() >= RAW_OUTPUT_CHARS && safe.chars().count() < RAW_OUTPUT_CHARS / 2 {
        return;
    }
    let shown = safe.chars().take(MAX_OUTPUT_CHARS).collect::<String>();
    if !shown.trim().is_empty() {
        activity.insert("output_preview".into(), json!(shown));
    }
}

fn keeps_credentials(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = name.to_ascii_lowercase();
    let example = [".example", ".sample", ".template"]
        .iter()
        .any(|end| name.ends_with(end));
    (!example && (name == ".env" || name.starts_with(".env.") || name.ends_with(".env")))
        || [".pem", ".key", ".p12", ".pfx", ".keystore"]
            .iter()
            .any(|end| name.ends_with(end))
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || matches!(
            name.as_str(),
            ".netrc"
                | ".npmrc"
                | ".pypirc"
                | ".git-credentials"
                | "credentials"
                | "auth.json"
                | "credentials.json"
                | "printenv"
                | "env"
        )
}

pub(in crate::ops) fn plan_activity(
    private: &[String],
    raw_entries: &[Value],
    turn_id: &str,
) -> Option<Map<String, Value>> {
    let mut entries = Vec::new();
    let mut completed = 0usize;
    let mut active_label = None;
    for entry in raw_entries.iter().take(24) {
        let raw_content = entry["content"].as_str().unwrap_or_default().trim();
        if raw_content.is_empty() {
            continue;
        }
        let content: String =
            crate::ops::codex_voice_analyst::sanitize_diagnostic(raw_content, private)
                .chars()
                .take(240)
                .collect();
        let status = match entry["status"].as_str() {
            Some("completed") => {
                completed += 1;
                "completed"
            }
            Some("in_progress") => {
                if active_label.is_none() {
                    active_label = Some(content.clone());
                }
                "in_progress"
            }
            _ => "pending",
        };
        let mut obj = json!({ "content": content, "status": status });
        if let Some(priority) = entry["priority"].as_str() {
            obj["priority"] = json!(priority);
        }
        entries.push(obj);
    }
    if entries.is_empty() {
        return None;
    }
    let total = entries.len();
    let summary = match active_label {
        Some(label) => format!("Plan ({completed}/{total}): {label}"),
        None => format!("Plan ({completed}/{total})"),
    };
    Some(Map::from_iter([
        ("activity_id".into(), json!(format!("{turn_id}:plan"))),
        ("kind".into(), json!("plan")),
        (
            "status".into(),
            json!(if completed == total {
                "completed"
            } else {
                "updated"
            }),
        ),
        ("summary".into(), json!(summary)),
        ("plan_entries".into(), Value::Array(entries)),
    ]))
}

/// Fields the launch overwrites: CCCC's location and identity, and its CLI.
/// The CCCC entry precedes the member's private PATH value.
const WRITTEN_AT_LAUNCH: [&str; 4] = ["CCCC_HOME", "CCCC_GROUP_ID", "CCCC_ACTOR_ID", "CCCC_CLI"];

/// Private values for managed diagnostics and the activity journal. Every
/// value of the member's explicit launch environment is private, except the
/// fields the launch overwrites. Inherited values count under credential names
/// or when they carry authorization headers or URLs with user information.
pub(in crate::ops) fn journal_private_values(
    snapshot: &BTreeMap<String, String>,
    launch_environment: &BTreeMap<String, String>,
    process_environment: impl IntoIterator<Item = (String, String)>,
) -> Vec<String> {
    let launched_path = snapshot
        .get("PATH")
        .filter(|value| !value.is_empty())
        .and_then(|_| launch_environment.get("PATH"));
    let mut values = snapshot
        .iter()
        .filter(|(key, _)| !WRITTEN_AT_LAUNCH.contains(&key.as_str()))
        .map(|(_, value)| value)
        .chain(launched_path)
        .chain(
            launch_environment
                .iter()
                .filter(|(key, value)| inherited_private_value(key, value))
                .map(|(_, value)| value),
        )
        .cloned()
        .chain(
            process_environment
                .into_iter()
                .filter(|(key, value)| inherited_private_value(key, value))
                .map(|(_, value)| value),
        )
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    values.sort_unstable();
    values.dedup();
    values
}

fn inherited_private_value(key: &str, value: &str) -> bool {
    let normalized = key.to_ascii_lowercase();
    crate::ops::actor_secrets::sensitive_key(key)
        || matches!(
            normalized.as_str(),
            "pgpassword" | "mysql_pwd" | "docker_auth_config" | "npm_config__auth"
        )
        || (normalized.starts_with("npm_config_//") && normalized.ends_with(":_auth"))
        || value.split_once(':').is_some_and(|(header, credentials)| {
            let header = header.trim();
            (header.eq_ignore_ascii_case("authorization")
                || header.eq_ignore_ascii_case("proxy-authorization"))
                && !credentials.trim().is_empty()
        })
        || address_has_user_information(&normalized, value)
}

fn address_has_user_information(key: &str, value: &str) -> bool {
    let value = value.trim();
    if !value.contains('@') {
        return false;
    }
    // The HTTP client also accepts a proxy authority without a scheme.
    let parsed = if value.contains("://") {
        url::Url::parse(value)
    } else if matches!(key, "http_proxy" | "https_proxy" | "all_proxy") {
        url::Url::parse(&format!("http://{value}"))
    } else {
        return false;
    };
    parsed.is_ok_and(|url| !url.username().is_empty() || url.password().is_some())
}

fn respond_unsupported_server_request(session: &Session, message: &Value) {
    let Some(id) = message.get("id") else {
        return;
    };
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let _ = session.respond_error(
        id.clone(),
        json!({
            "code":-32601,
            "message":format!("CCCC headless does not support provider request: {method}")
        }),
    );
}

fn handle_announced_message(session: &Session, message: Value) {
    // Codex sub-agents run on their own threads and announce their own turns.
    // Those are not this Actor's terminal turn; treating one as an overlap
    // would stop a healthy session the moment the model delegates work.
    if is_foreign_thread(session.managed.thread_id(), &message) {
        return;
    }
    if message["method"] == "cccc/pendingInput" {
        let id = message["params"]["turnId"].as_str().map(str::to_owned);
        session.set_status(if id.is_some() { "working" } else { "idle" }, id);
        return;
    }
    if message["method"] == "cccc/backgroundMessage"
        && session.managed.runtime() == cccc_contracts::ActorRuntime::Deepseek
    {
        let params = &message["params"];
        if let (Some(id), Some(text)) = (params["messageId"].as_str(), params["text"].as_str()) {
            // One committed harness message, outside a CCCC prompt. Finish
            // the stream without manufacturing a turn or a reply receipt.
            let stream = format!("{}:background:{id}", session.managed.generation());
            let mut data = Map::from_iter([("stream_id".into(), json!(stream))]);
            data.insert("delta".into(), json!(text));
            emit(session, "headless.message.delta", data.clone());
            data.remove("delta");
            emit(session, "headless.message.completed", data);
        }
        return;
    }
    let event = ProtocolEvent::parse(&message);
    if event == Some(ProtocolEvent::TurnStarted) {
        if handle_managed_turn_started(session, &message) && session.managed.projects_live_stream()
        {
            project_structured_event(session, &message);
        }
        return;
    }
    if matches!(event, Some(ProtocolEvent::TurnCompleted { .. })) {
        complete_turn(session, &message);
        return;
    }
    if is_foreign_turn(session, &message) {
        return;
    }
    if message["method"] == INPUT_READ_METHOD {
        note_joined_input(session, &message);
        return;
    }
    if session.managed.projects_live_stream() {
        project_structured_event(session, &message);
    }
    if message.get("method").and_then(Value::as_str) == Some("thread/status/changed") {
        let flags = message
            .pointer("/params/status/activeFlags")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let waiting = flags.iter().any(|flag| {
            matches!(
                flag.as_str(),
                Some("waitingOnApproval" | "waitingOnUserInput")
            )
        });
        let background_work = flags
            .iter()
            .any(|flag| flag.as_str() == Some("backgroundWork"));
        let status_type = message
            .pointer("/params/status/type")
            .and_then(Value::as_str);
        let task = active_context(session);
        if waiting {
            session.set_status("waiting", task);
        } else if status_type == Some("active")
            && task.is_some()
            && session
                .status
                .lock()
                .is_ok_and(|state| state.status == "waiting")
        {
            session.set_status("working", task);
        } else if task.is_none()
            && background_work
            && status_type == Some("active")
            && session
                .status
                .lock()
                .is_ok_and(|state| state.status == "idle")
        {
            session.set_status("working", None);
        } else if task.is_none()
            && status_type == Some("idle")
            && session
                .status
                .lock()
                .is_ok_and(|state| state.status == "working" && state.task_id.is_none())
        {
            session.set_status("idle", None);
        }
    }
}

/// True when the notification names a thread other than the session's own.
/// Notifications without a `threadId` (non-Codex providers, lifecycle
/// messages) always belong to the session.
fn is_foreign_thread(session_thread_id: &str, message: &Value) -> bool {
    !session_thread_id.is_empty()
        && message
            .pointer("/params/threadId")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_some_and(|thread_id| !thread_id.is_empty() && thread_id != session_thread_id)
}

/// Remember a message the running turn read, so its reply can answer that message. The
/// input that opened the turn has already given up its binding.
fn note_joined_input(session: &Session, message: &Value) {
    // An unscoped echo cannot prove which turn read the input. Preserve its binding
    // for the matching receipt instead of attributing it to whichever turn is open.
    if event_turn_id(message).is_none() {
        return;
    }
    let Some(source) = message["params"]["clientId"]
        .as_str()
        .and_then(|id| submitted_input(session.managed.generation(), id))
        .and_then(|input| session.delivery_sources.lock().ok()?.take(input))
    else {
        return;
    };
    if let Ok(mut active) = session.active_turn.lock()
        && let Some(turn) = active.as_mut()
    {
        // Commentary before a correction is still visible in the activity feed,
        // but is not the final answer to the newly read message.
        turn.segments = Default::default();
        turn.joined.push(source);
        if session.managed.projects_live_stream() {
            let data = turn_fields(session.managed.generation(), &turn.turn_id, Some(turn));
            drop(active);
            emit(session, "headless.turn.progress", data);
        }
    }
}

fn is_foreign_turn(session: &Session, message: &Value) -> bool {
    let Some(turn_id) = event_turn_id(message) else {
        return false;
    };
    let Ok(active) = session.active_turn.lock() else {
        return true;
    };
    active
        .as_ref()
        .is_none_or(|turn| !turn.turn_id.is_empty() && turn.turn_id != turn_id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartedTurnDisposition {
    Adopted,
    Matched,
    Conflict,
}

fn handle_managed_turn_started(session: &Session, message: &Value) -> bool {
    let turn_id = message
        .pointer("/params/turn/id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(turn_id) = turn_id else {
        return false;
    };
    let source = message["params"]["event_id"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match observe_started_turn(&session.active_turn, turn_id, source) {
        StartedTurnDisposition::Adopted => {
            session.set_status("working", Some(turn_id.to_owned()));
            true
        }
        StartedTurnDisposition::Matched => true,
        StartedTurnDisposition::Conflict => {
            tracing::warn!(
                group_id = %session.group_id,
                actor_id = %session.actor_id,
                turn_id,
                "managed Actor reported an overlapping terminal turn; stopping the inconsistent session"
            );
            let _ = session.stop();
            false
        }
    }
}

fn observe_started_turn(
    active_turn: &std::sync::Mutex<Option<ActiveTurn>>,
    turn_id: &str,
    source: Option<&str>,
) -> StartedTurnDisposition {
    let Ok(mut active_turn) = active_turn.lock() else {
        return StartedTurnDisposition::Conflict;
    };
    match active_turn.as_mut() {
        Some(active) if active.turn_id == turn_id => {
            if active.event_id.is_none() {
                active.event_id = source.map(str::to_owned);
            }
            StartedTurnDisposition::Matched
        }
        Some(_) => StartedTurnDisposition::Conflict,
        None => {
            *active_turn = Some(ActiveTurn {
                turn_id: turn_id.to_owned(),
                event_id: source.map(str::to_owned),
                joined: Vec::new(),
                segments: super::direct_reply::TurnTextSegments::default(),
                waits: Default::default(),
            });
            StartedTurnDisposition::Adopted
        }
    }
}

fn complete_turn(session: &Session, message: &Value) {
    let Ok(mut active_turn) = session.active_turn.lock() else {
        return;
    };
    let Some(current) = active_turn.as_ref() else {
        return;
    };
    let turn_id = current.turn_id.clone();
    let Some(settled) = settle_decision(&turn_id, message) else {
        // A completion for some other turn is not this session's to settle.
        return;
    };
    let source = current.event_id.clone();
    let mut data = turn_fields(session.managed.generation(), &turn_id, Some(current));
    let segments = current.segments.clone();
    let draft_field = current.waits.draft_field();
    let mut sources = current.joined.clone();
    sources.splice(0..0, source.clone());
    active_turn.take();
    drop(active_turn);
    let completed_ok = matches!(settled.outcome, TurnSettle::Completed);
    let cancelled = matches!(settled.outcome, TurnSettle::Cancelled);
    // A completed turn is not automatically a successful turn. Providers report
    // failure out of band (ACP stopReason, a model API error surfaced as an
    // errored assistant message), and reporting "idle" for a rejected turn hid
    // a broken lane behind a healthy one. Classify before settling.
    //
    // A confirmed cancellation is deliberately NOT a failure. It is usually
    // an operator interrupt, a cccc cancel_turn, or the owner's Esc, and
    // marking a deliberate stop as an error would train every reader to
    // ignore the error state. It stays visible in history without claiming
    // breakage.
    if session.managed.projects_live_stream() {
        emit(session, "headless.message.completed", data.clone());
    }
    data.insert("status".into(), json!(settled.status));
    let kind = match settled.outcome {
        TurnSettle::Failed(reason) => {
            let reason = sanitize_multiline_diagnostic(&reason, &session.journal_private);
            let error = &message["params"]["turn"]["error"];
            if session.managed.runtime() == cccc_contracts::ActorRuntime::Deepseek
                && error["code"].is_string()
            {
                data.insert(
                    "error".into(),
                    json!({"code":error["code"],"message":reason}),
                );
            } else {
                data.insert("error".into(), json!(reason));
            }
            record_managed_turn_failure_signal(session, error, &reason, source.as_deref());
            #[cfg(not(test))]
            if session.managed.runtime() == cccc_contracts::ActorRuntime::Antigravity
                && is_quota_or_rate_limit_error(error, &reason)
            {
                cccc_core::usage_limits::antigravity_cli::spawn_probe_if_due(
                    session.home.clone(),
                    true,
                );
            }
            session.set_status_with_reason("error", None, Some(reason));
            "headless.turn.failed"
        }
        TurnSettle::Cancelled => {
            session.set_status("idle", None);
            "headless.turn.cancelled"
        }
        TurnSettle::Completed => {
            let _ = cccc_core::fallback_auto::remove_signal(
                &session.home,
                &session.group_id,
                &session.actor_id,
            );
            #[cfg(not(test))]
            if session.managed.runtime() == cccc_contracts::ActorRuntime::Antigravity {
                cccc_core::usage_limits::antigravity_cli::spawn_probe_if_due(
                    session.home.clone(),
                    false,
                );
            }
            session.set_status("idle", None);
            "headless.turn.completed"
        }
    };
    // Native successful completion keeps its existing status-only handling.
    // Structured providers and non-success outcomes close this stream once.
    if session.managed.projects_live_stream() || kind != "headless.turn.completed" {
        emit(session, kind, data);
    }
    if !session.managed.bridges_direct_reply() {
        return;
    }
    // Only successful completion can publish to chat. A cancelled stream
    // may be mid-sentence, even if a timer was still active.
    let pending = if completed_ok {
        let text = super::direct_reply::select_final_reply_text(&segments);
        super::direct_reply::maybe_publish_reply(
            &session.home,
            &session.group_id,
            &session.actor_id,
            session.managed.generation(),
            &turn_id,
            &sources,
            &text,
        )
        .map(|source| (source, None))
    } else if cancelled && let Some(field) = draft_field {
        super::direct_reply::cancelled_wait_draft(
            &session.home,
            &session.group_id,
            &session.actor_id,
            &sources,
            &segments,
        )
        .map(|(source, draft)| (source, Some((field, draft))))
    } else {
        None
    };
    if let Some((source, draft)) = pending {
        let mut notice = turn_fields(session.managed.generation(), &turn_id, None);
        notice.insert("event_id".into(), json!(source));
        notice.insert(
            "actor_generation".into(),
            json!(session.workspace.actor_generation),
        );
        if let Some((field, draft)) = draft {
            notice.insert(
                field.into(),
                json!(redact_tool_text(&draft, &session.journal_private)),
            );
        }
        emit(session, "headless.reply.unpublished", notice);
    }
}

/// Detects quota / rate-limit errors so Antigravity can urgently refresh usage
/// limits (bypassing the normal 2-minute turn cooldown) to capture reset times.
#[cfg(not(test))]
fn is_quota_or_rate_limit_error(error: &Value, reason: &str) -> bool {
    let code = error
        .get("code")
        .and_then(Value::as_str)
        .or_else(|| error.get("type").and_then(Value::as_str))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let lower = reason.to_ascii_lowercase();
    [
        "quota",
        "rate_limit",
        "rate limit",
        "resource_exhausted",
        "exhausted",
        "billing",
        "too many requests",
        "429",
    ]
    .iter()
    .any(|needle| code.contains(needle) || lower.contains(needle))
}

/// Captures managed turn failures (including the interrupted `source_event_id`)
/// so automatic fallback can evaluate quota errors and hand off the interrupted message.
fn record_managed_turn_failure_signal(
    session: &Session,
    error: &Value,
    reason: &str,
    source_event_id: Option<&str>,
) {
    use cccc_contracts::ActorRuntime;
    use cccc_core::fallback_auto;

    let runtime = session.managed.runtime();
    let error_code = error
        .get("code")
        .and_then(Value::as_str)
        .or_else(|| error.get("type").and_then(Value::as_str))
        .unwrap_or_default()
        .trim();
    let lower_reason = reason.to_ascii_lowercase();
    let classified = match runtime {
        ActorRuntime::Claude => {
            if error_code.eq_ignore_ascii_case("billing_error")
                || lower_reason.contains("billing_error")
            {
                Some("billing_error")
            } else if error_code.eq_ignore_ascii_case("rate_limit")
                || lower_reason.contains("rate_limit")
            {
                Some("rate_limit")
            } else {
                None
            }
        }
        ActorRuntime::Codex => {
            // For Codex, quota exhaustion comes from `usage_limits`; record the
            // failed turn's event id so an automatic switch hands off the interrupted work.
            source_event_id.map(|_| "turn_failed")
        }
        _ => None,
    };
    let Some(signal_error) = classified else {
        return;
    };
    let details = (!reason.trim().is_empty()).then(|| reason.chars().take(1024).collect());
    let _ = fallback_auto::write_signal(
        &session.home,
        &session.group_id,
        &session.actor_id,
        "",
        runtime,
        "managed_turn_failed",
        signal_error,
        details,
        None,
        source_event_id.map(str::to_owned),
    );
}

/// How a turn completion settles.
#[derive(Debug)]
enum TurnSettle {
    Completed,
    Cancelled,
    Failed(String),
}

/// Decide how a turn completion settles. `None` means the completion names a
/// different turn and must be ignored; this is the guard that existed before
/// failure classification and must keep applying to both outcomes.
fn settle_decision(active_turn_id: &str, message: &Value) -> Option<TurnOutcome> {
    let reported_turn_id = message
        .pointer("/params/turn/id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !reported_turn_id.is_empty()
        && !active_turn_id.is_empty()
        && reported_turn_id != active_turn_id
    {
        return None;
    }
    Some(turn_outcome(message))
}

/// Normalise a turn completion into (status, error).
///
/// Claude (`claude/transcript.rs`) and the ACP adapters
/// (`acp/events.rs::settle_turn`) both publish `params.turn.status` plus
/// `params.turn.error`. Codex republishes the provider frame unchanged. Missing
/// status keeps the legacy completed handling unless an error is present;
/// unknown explicit statuses fail without claiming business success.
/// `error` may be a string or an object; select only diagnostic text.
fn turn_outcome(message: &Value) -> TurnOutcome {
    let status = message
        .pointer("/params/turn/status")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("completed")
        .to_ascii_lowercase();
    let error = message
        .pointer("/params/turn/error")
        .filter(|error| !error.is_null())
        .map(error_text);
    let outcome = settle_outcome(&status, error);
    let status = match &outcome {
        TurnSettle::Completed => "completed",
        TurnSettle::Cancelled => "cancelled",
        TurnSettle::Failed(_) => "failed",
    };
    TurnOutcome {
        status: status.to_owned(),
        outcome,
    }
}

fn error_text(error: &Value) -> String {
    match error {
        Value::String(text) if !text.trim().is_empty() => text.trim().to_owned(),
        Value::String(_) => "turn failed without a reported reason".to_owned(),
        Value::Object(_) => ["message", "error", "detail", "reason"]
            .into_iter()
            .find_map(|field| {
                error
                    .get(field)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "turn failed without a reported reason".to_owned()),
        _ => "turn failed without a reported reason".to_owned(),
    }
}

#[cfg(all(test, unix))]
#[path = "output_tests.rs"]
mod delivery_tests;

struct TurnOutcome {
    status: String,
    outcome: TurnSettle,
}

fn settle_outcome(status: &str, error: Option<String>) -> TurnSettle {
    // A cancellation is a deliberate stop, not a fault. `acp/events.rs` and
    // `claude/transcript.rs` both publish "cancelled" for an operator
    // interrupt, so it must not read as an error.
    if matches!(status, "cancelled" | "canceled" | "interrupted") {
        return TurnSettle::Cancelled;
    }
    if status == "completed" && error.is_none() {
        return TurnSettle::Completed;
    }
    TurnSettle::Failed(error.unwrap_or_else(|| match status {
        "failed" => "provider reported the turn failed without a reason".to_owned(),
        _ => "provider reported an unsupported terminal status".to_owned(),
    }))
}

fn active_context(session: &Session) -> Option<String> {
    session
        .active_turn
        .lock()
        .ok()?
        .as_ref()
        .map(|turn| turn.turn_id.clone())
}

pub(super) fn emit(session: &Session, kind: &str, data: Map<String, Value>) {
    if let Err(error) = events::append(
        &session.home,
        &session.group_id,
        &session.actor_id,
        kind,
        data,
    ) {
        tracing::warn!(%error, group_id = %session.group_id, actor_id = %session.actor_id, "failed to append headless event");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_started_turn_is_adopted_then_matches_its_id_and_rejects_an_overlap() {
        let active_turn = std::sync::Mutex::new(None);
        for (id, expected) in [
            ("turn-terminal", StartedTurnDisposition::Adopted),
            ("turn-terminal", StartedTurnDisposition::Matched),
            ("turn-overlap", StartedTurnDisposition::Conflict),
        ] {
            assert_eq!(
                observe_started_turn(&active_turn, id, None),
                expected,
                "{id}"
            );
            assert_eq!(
                active_turn
                    .lock()
                    .expect("active turn")
                    .as_ref()
                    .expect("adopted turn")
                    .turn_id,
                "turn-terminal"
            );
        }
    }

    /// Classify a completion the way `complete_turn` does, including the
    /// turn-id guard. `None` means the turn was ignored; otherwise the settle
    /// decision, with its normalized terminal status.
    fn classify(active_turn_id: &str, message: Value) -> Option<(TurnSettle, String)> {
        let outcome = settle_decision(active_turn_id, &message)?;
        Some((outcome.outcome, outcome.status))
    }

    fn failed_reason(settled: &(TurnSettle, String)) -> &str {
        match &settled.0 {
            TurnSettle::Failed(reason) => reason,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    // Claude publishes status+error via claude/transcript.rs settle_turn.
    // ACP (OpenCode/Kilo) publishes the same shape via acp/events.rs settle_turn.
    // Codex republishes the provider frame unchanged.
    const CLAUDE_FAILED: &str = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"id":"turn-1","status":"failed","error":"ACP turn stopped: provider_error"}}}"#;
    const ACP_OPENCODE_FAILED: &str = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"id":"turn-1","status":"failed","error":"ACP turn stopped: max_tokens"}}}"#;
    const CODEX_FAILED: &str = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"id":"turn-1","status":"failed","error":{"message":"reasoning encrypted_content was not issued to this caller","code":"api_error"}}}}"#;

    #[test]
    fn failed_completions_report_the_provider_reason_or_an_explicit_fallback() {
        for (runtime, fixture, expected) in [
            ("claude", CLAUDE_FAILED, "ACP turn stopped"),
            ("opencode", ACP_OPENCODE_FAILED, "ACP turn stopped"),
            ("codex", CODEX_FAILED, "encrypted_content"),
        ] {
            let settled = classify("turn-1", fixture_parse(fixture)).expect("settled");
            assert!(
                failed_reason(&settled).contains(expected),
                "{runtime}: {settled:?}"
            );
        }
        for (turn, reason) in [
            (
                json!({"id":"turn-1","status":"completed","error":"partial failure"}),
                "partial failure",
            ),
            (
                json!({"id":"turn-1","status":"failed"}),
                "provider reported the turn failed without a reason",
            ),
        ] {
            let settled = classify(
                "turn-1",
                json!({"method":"turn/completed","params":{"turn":turn}}),
            )
            .expect("settled");
            assert_eq!(failed_reason(&settled), reason, "{turn}");
        }
    }

    #[test]
    fn cancellation_and_success_remain_distinct_in_provider_completions() {
        for (id, turn, cancelled) in [
            (
                "turn-1",
                json!({"id":"turn-1","status":"cancelled","error":null}),
                true,
            ),
            (
                "turn-1",
                json!({"id":"turn-1","status":"canceled","error":null}),
                true,
            ),
            (
                "turn-1",
                json!({"id":"turn-1","status":"interrupted","error":null}),
                true,
            ),
            (
                "turn-1",
                json!({"id":"turn-1","status":"cancelled","error":"operator interrupt"}),
                true,
            ),
            (
                "turn-1",
                json!({"id":"turn-1","status":"completed","error":null}),
                false,
            ),
            ("turn-1", json!({"id":"turn-1"}), false),
            ("turn-2", json!({"id":"turn-2","status":"completed"}), false),
        ] {
            let settled = classify(
                id,
                json!({"method":"turn/completed","params":{"turn":turn}}),
            )
            .expect("settled");
            assert!(
                matches!(
                    (settled.0, cancelled),
                    (TurnSettle::Cancelled, true) | (TurnSettle::Completed, false)
                ),
                "{turn}"
            );
        }
    }

    fn fixture_parse(fixture: &str) -> Value {
        serde_json::from_str(fixture.trim()).expect("fixture json")
    }
}
