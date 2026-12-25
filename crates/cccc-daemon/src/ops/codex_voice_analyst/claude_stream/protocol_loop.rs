use super::events::{Feed, Turn};
use super::interactions::Interaction;
use super::{
    AnalystEvent, Cards, Command, EXIT_TIMEOUT, MANAGED_AGENT_DISCONNECTED_METHOD, Reply,
    StreamContext, Value, closed_error, framing, json,
};
use crate::ops::codex_voice_analyst::ProtocolEvent;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::process::ChildStdin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, mpsc};

const TOOLS_MISSING: &str =
    "Claude Code could not connect to CCCC's tools. Restart it and try again.";
const CLOSED: &str = "the Claude Code session was closed";
const ENDED: &str = "Claude Code exited or its output became unreadable";
const WRITE_FAILED: &str = "Claude Code stopped reading its input";

/// An input Claude has and has not begun to answer.
struct Submitted {
    turn_id: String,
    uuid: String,
    delegation_id: String,
}

enum Pending {
    Initialize(Reply<()>),
    Interrupt(Vec<Reply<bool>>),
}

struct Session {
    stdin: Arc<Mutex<ChildStdin>>,
    feed: Feed,
    context: StreamContext,
    session_id: String,
    submitted: Option<Submitted>,
    turn: Option<Turn>,
    pending: HashMap<String, Pending>,
    interactions: BTreeMap<String, Interaction>,
    cards: Cards,
    busy: Arc<AtomicBool>,
    tools_missing: bool,
}

/// The session cannot go on, with the reason to report.
type Fatal = &'static str;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    stdin: ChildStdin,
    mut commands: mpsc::Receiver<Command>,
    mut frames: mpsc::Receiver<io::Result<Value>>,
    events: broadcast::Sender<AnalystEvent>,
    context: StreamContext,
    cards: Cards,
    running: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
) {
    let mut session = Session {
        stdin: Arc::new(Mutex::new(stdin)),
        feed: Feed {
            events,
            generation: context.generation.clone(),
            thread: context.session_id.clone(),
        },
        session_id: context.session_id.clone(),
        context,
        submitted: None,
        turn: None,
        pending: HashMap::new(),
        interactions: BTreeMap::new(),
        cards,
        busy,
        tools_missing: false,
    };
    let reason = loop {
        let step = tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Close) | None => Err(CLOSED),
                Some(command) => session.command(command).await,
            },
            frame = frames.recv() => match frame {
                Some(Ok(record)) => session.record(&record).await,
                _ => Err(ENDED),
            },
        };
        session.note_busy();
        if let Err(reason) = step {
            break reason;
        }
    };
    running.store(false, Ordering::Release);
    session.busy.store(false, Ordering::Release);
    session.retire(|_| true);
    let Session {
        stdin,
        feed,
        pending,
        ..
    } = session;
    for pending in pending.into_values() {
        match pending {
            Pending::Initialize(response) => drop(response.send(Err(closed_error()))),
            Pending::Interrupt(responses) => {
                for response in responses {
                    let _ = response.send(Err(closed_error()));
                }
            }
        }
    }
    let expected = reason == CLOSED;
    feed.notify(
        MANAGED_AGENT_DISCONNECTED_METHOD,
        json!({"reason":reason,"expected":expected}),
    );
    // Claude saves the conversation and leaves once its input ends.
    drop(stdin);
    if expected {
        let _ = tokio::time::timeout(EXIT_TIMEOUT, async {
            while matches!(frames.recv().await, Some(Ok(_))) {}
        })
        .await;
    }
}

impl Session {
    fn note_busy(&self) {
        self.busy.store(
            self.turn.is_some() || self.submitted.is_some(),
            Ordering::Release,
        );
    }

    async fn write(&self, message: Value) -> Result<(), Fatal> {
        framing::write(&self.stdin, message)
            .await
            .map_err(|_| WRITE_FAILED)
    }

    async fn request(&mut self, request: Value, pending: Pending) -> Result<(), Fatal> {
        let id = format!("cccc-{}", uuid::Uuid::new_v4().simple());
        self.pending.insert(id.clone(), pending);
        self.write(json!({"type":"control_request","request_id":id,"request":request}))
            .await
    }

    async fn command(&mut self, command: Command) -> Result<(), Fatal> {
        match command {
            Command::Initialize { response } => {
                self.request(
                    json!({"subtype":"initialize","hooks":null}),
                    Pending::Initialize(response),
                )
                .await
            }
            Command::Prompt {
                delegation_id,
                text,
                response,
            } => self.prompt(delegation_id, &text, response).await,
            Command::Cancel {
                delegation_id,
                turn_id,
                response,
            } => {
                self.cancel(delegation_id.as_deref(), turn_id.as_deref(), response)
                    .await
            }
            Command::Interaction {
                request_id,
                reply,
                response,
            } => self.interaction(&request_id, &reply, response).await,
            Command::Close => Err(CLOSED),
        }
    }

    async fn prompt(
        &mut self,
        delegation_id: String,
        text: &str,
        response: Reply<String>,
    ) -> Result<(), Fatal> {
        let interrupting = self
            .pending
            .values()
            .any(|pending| matches!(pending, Pending::Interrupt(_)));
        if self.turn.is_some() || self.submitted.is_some() || interrupting {
            let _ = response.send(Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Claude Code is still working on another turn",
            )));
            return Ok(());
        }
        let submitted = Submitted {
            turn_id: format!("claude-{}", uuid::Uuid::new_v4().simple()),
            uuid: uuid::Uuid::new_v4().to_string(),
            delegation_id,
        };
        let written = self
            .write(json!({
                "type":"user",
                "message":{"role":"user","content":text},
                "parent_tool_use_id":null,
                "session_id":self.session_id,
                "uuid":submitted.uuid,
            }))
            .await;
        if let Err(reason) = written {
            let _ = response.send(Err(closed_error()));
            return Err(reason);
        }
        // The turn is announced once Claude says which input it answers. Until
        // then the member is only shown as busy.
        self.status("active");
        let turn_id = submitted.turn_id.clone();
        self.submitted = Some(submitted);
        self.note_busy();
        let _ = response.send(Ok(turn_id));
        Ok(())
    }

    fn status(&self, kind: &str) {
        let flags: &[&str] = if kind == "active" {
            &["backgroundWork"]
        } else {
            &[]
        };
        self.feed.notify(
            "thread/status/changed",
            json!({"status":{"type":kind,"activeFlags":flags}}),
        );
    }

    async fn cancel(
        &mut self,
        delegation_id: Option<&str>,
        turn_id: Option<&str>,
        response: Reply<bool>,
    ) -> Result<(), Fatal> {
        let current = self.turn.as_ref().map(|turn| turn.id.as_str());
        let submitted = self.submitted.as_ref();
        if current.is_none() && submitted.is_none() {
            let _ = response.send(Ok(false));
            return Ok(());
        }
        let known = turn_id.is_none_or(|id| {
            current == Some(id) || submitted.is_some_and(|input| input.turn_id == id)
        }) && delegation_id
            .is_none_or(|id| submitted.is_none_or(|input| input.delegation_id == id));
        if !known {
            let _ = response.send(Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Claude Code is not running that turn",
            )));
            return Ok(());
        }
        // A second request to stop the same turn waits for the first.
        for pending in self.pending.values_mut() {
            if let Pending::Interrupt(waiting) = pending {
                waiting.push(response);
                return Ok(());
            }
        }
        if let Some(turn) = &mut self.turn {
            turn.cancelling = true;
        }
        self.interrupt(vec![response]).await
    }

    async fn interrupt(&mut self, waiting: Vec<Reply<bool>>) -> Result<(), Fatal> {
        self.retire(|_| true);
        self.request(
            json!({"subtype":"interrupt","cancel_queued":true}),
            Pending::Interrupt(waiting),
        )
        .await
    }

    async fn interaction(
        &mut self,
        token: &str,
        reply: &Value,
        response: Reply<()>,
    ) -> Result<(), Fatal> {
        let Some(interaction) = self.interactions.get(token) else {
            let _ = response.send(Err(io::Error::new(
                io::ErrorKind::NotFound,
                "This request was already settled",
            )));
            return Ok(());
        };
        let answer = match interaction.answer(reply) {
            Ok(answer) => answer,
            Err(error) => {
                let _ = response.send(Err(error));
                return Ok(());
            }
        };
        let request_id = interaction.request_id.clone();
        self.retire(|interaction| interaction.request_id == request_id);
        let written = self
            .write(json!({"type":"control_response","response":{
                "subtype":"success","request_id":request_id,"response":answer}}))
            .await;
        let _ = response.send(written.map_err(|_| closed_error()));
        written
    }

    /// Drop the requests nobody can answer any more.
    fn retire(&mut self, settled: impl Fn(&Interaction) -> bool) {
        self.interactions
            .retain(|_, interaction| !settled(interaction));
        if let Ok(mut cards) = self.cards.lock() {
            cards.retain(|token, _| self.interactions.contains_key(token));
        }
    }

    async fn record(&mut self, record: &Value) -> Result<(), Fatal> {
        match record["type"].as_str().unwrap_or_default() {
            "control_response" => {
                self.control_response(&record["response"]);
                Ok(())
            }
            "control_request" => self.control_request(record).await,
            "control_cancel_request" => {
                self.retire(|interaction| record["request_id"] == interaction.request_id.as_str());
                Ok(())
            }
            "rate_limit_event" => {
                self.feed.notify(
                    cccc_core::usage_limits::claude_statusline::STREAM_NOTIFICATION,
                    json!({"info":record["rate_limit_info"]}),
                );
                Ok(())
            }
            "system" => self.system(record).await,
            "result" => {
                self.result(record);
                Ok(())
            }
            // A subagent's own work is not this member's answer.
            _ if !record["parent_tool_use_id"].is_null() => Ok(()),
            "stream_event" if record["event"]["type"] == "ping" => Ok(()),
            "stream_event" | "assistant" => {
                self.take_up(record);
                if self.turn.is_none() {
                    self.turn = Some(Turn::start(&self.feed, unsolicited_id(), None));
                }
                self.observe(record);
                if self.tools_missing {
                    return self.refuse().await;
                }
                Ok(())
            }
            "user" => {
                self.observe(record);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn observe(&mut self, record: &Value) {
        if let Some(turn) = &mut self.turn {
            turn.observe(&self.feed, record);
        }
    }

    /// Begin the submitted input's turn when `record` says it answers it. A
    /// turn already running took the input in between two steps: what it wrote
    /// before that answered nobody.
    fn take_up(&mut self, record: &Value) {
        let Some(input) = self.submitted.take_if(|input| answers(record, &input.uuid)) else {
            return;
        };
        self.begin(input);
    }

    fn begin(&mut self, input: Submitted) {
        if let Some(turn) = self.turn.take() {
            turn.end(&self.feed, "completed", None);
        }
        self.turn = Some(Turn::start(
            &self.feed,
            input.turn_id,
            Some((input.uuid, &input.delegation_id)),
        ));
    }

    fn control_response(&mut self, response: &Value) {
        let Some(pending) = response["request_id"]
            .as_str()
            .and_then(|id| self.pending.remove(id))
        else {
            return;
        };
        let error = (response["subtype"] != "success").then(|| {
            response["error"]
                .as_str()
                .unwrap_or("Claude Code refused the request")
                .to_owned()
        });
        match pending {
            Pending::Initialize(reply) => {
                let _ = reply.send(error.map_or(Ok(()), |error| Err(io::Error::other(error))));
            }
            Pending::Interrupt(replies) => {
                if error.is_none()
                    && let Some(input) = self.submitted.take()
                {
                    // The input was dropped before any turn took it up.
                    self.feed.publish(
                        &input.turn_id,
                        ProtocolEvent::completed("interrupted", Value::Null),
                        None,
                    );
                    if self.turn.is_none() {
                        self.status("idle");
                    }
                }
                self.note_busy();
                for reply in replies {
                    let _ = reply.send(match &error {
                        Some(error) => Err(io::Error::other(error.clone())),
                        None => Ok(true),
                    });
                }
            }
        }
    }

    async fn control_request(&mut self, record: &Value) -> Result<(), Fatal> {
        let request_id = &record["request_id"];
        let interaction = (record["request"]["subtype"] == "can_use_tool")
            .then(|| Interaction::new(record))
            .flatten();
        let Some(interaction) = interaction else {
            return self
                .write(json!({"type":"control_response","response":{
                    "subtype":"error","request_id":request_id,
                    "error":"CCCC does not support this request"}}))
                .await;
        };
        if self
            .interactions
            .values()
            .any(|known| known.request_id == interaction.request_id)
        {
            return Ok(());
        }
        let token = format!("claude-{}", uuid::Uuid::new_v4().simple());
        if let Ok(mut cards) = self.cards.lock() {
            cards.insert(
                token.clone(),
                interaction.card(&token, &self.context.private_values),
            );
        }
        self.interactions.insert(token.clone(), interaction);
        if let Some(turn) = &self.turn {
            self.feed.publish(
                &turn.id,
                ProtocolEvent::ApprovalRequired {
                    request_id: Some(&token),
                },
                None,
            );
        }
        Ok(())
    }

    async fn system(&mut self, record: &Value) -> Result<(), Fatal> {
        if record["subtype"] != "init" {
            // Thinking progress can name the input before any text does.
            if record["parent_tool_use_id"].is_null() {
                self.take_up(record);
            }
            return Ok(());
        }
        if let Some(id) = record["session_id"]
            .as_str()
            .filter(|id| *id != self.session_id)
        {
            self.session_id = id.to_owned();
            (self.context.save_session)(id);
        }
        let Some(servers) = record["mcp_servers"].as_array() else {
            return Ok(());
        };
        let ready = servers.iter().any(|server| {
            server["name"] == "cccc"
                && matches!(server["status"].as_str(), Some("connected" | "pending"))
        });
        self.tools_missing = !ready;
        if self.tools_missing {
            return self.refuse().await;
        }
        Ok(())
    }

    /// A member that cannot reach its Group must not work on unseen: stop the
    /// turn, which then ends as failed.
    async fn refuse(&mut self) -> Result<(), Fatal> {
        if self.turn.is_none()
            && let Some(input) = self.submitted.take()
        {
            self.begin(input);
        }
        match &mut self.turn {
            Some(turn) if !turn.cancelling => turn.cancelling = true,
            _ => return Ok(()),
        }
        self.interrupt(Vec::new()).await
    }

    fn result(&mut self, record: &Value) {
        self.take_up(record);
        let Some(turn) = &self.turn else {
            return;
        };
        let failed = record["is_error"] == true;
        let echoed = record["user_message_uuid"].is_string();
        let settles = match &turn.input {
            Some(uuid) => answers(record, uuid) || (!echoed && record["origin"].is_null()),
            // Finished background tasks answered together each leave an empty
            // result before the one that carries the turn.
            None => failed || record["num_turns"] != 0,
        };
        if !settles {
            return;
        }
        // Questions of the turn itself end with it.
        self.retire(|interaction| !interaction.subagent);
        if let Some(turn) = self.turn.take() {
            let refusal = self.tools_missing.then_some(TOOLS_MISSING);
            turn.finish(&self.feed, record, refusal);
        }
        if self.submitted.is_some() {
            self.status("active");
        }
    }
}

fn unsolicited_id() -> String {
    format!("claude-own-{}", uuid::Uuid::new_v4().simple())
}

/// Whether Claude says `record` belongs to the turn answering this input.
fn answers(record: &Value, uuid: &str) -> bool {
    record["user_message_uuid"] == uuid
        || record["user_message_uuids"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|id| id == uuid))
}
