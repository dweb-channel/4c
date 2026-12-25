//! What a session asks of its provider connection, whichever one it has.
//!
//! A new protocol implements `RuntimeProtocol` and takes its place in
//! `ManagedProtocol` and `dispatch!`; whatever it does not support keeps the
//! answer given here.
use super::*;
use serde_json::json;
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) const NO_PENDING_CANCEL: &str =
    "Runtime does not support pending managed input cancellation";
pub(super) const NATIVE_PERMISSIONS: &str =
    "This Runtime handles permissions in its native terminal";
pub(super) const NO_INTERACTIONS: &str = "Runtime does not expose managed interactions";
const NO_STEERING: &str = "this managed Runtime does not support safe in-turn steering";
const NO_RESPONSES: &str = "This managed Runtime does not expose generic JSON-RPC responses";

pub(super) fn unsupported<T>(reason: &str) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::Unsupported, reason))
}

pub(super) enum ManagedProtocol {
    Codex(ProtocolClient),
    Acp(AcpClient),
    Hermes(hermes_gateway::HermesGateway),
    OpenCode(opencode::v2::OpenCodeClient),
    Claude(ClaudeClient),
    ClaudeStream(claude_stream::ClaudeStreamClient),
    Pi(PiRpcClient),
}

/// Runs one `RuntimeProtocol` call on whichever protocol a session has.
macro_rules! dispatch {
    ($protocol:expr, $call:ident($($argument:expr),*)) => {
        dispatch!(@each $protocol, client => RuntimeProtocol::$call(client, $($argument),*))
    };
    ($protocol:expr, $call:ident($($argument:expr),*).await) => {
        dispatch!(@each $protocol, client => RuntimeProtocol::$call(client, $($argument),*).await)
    };
    (@each $protocol:expr, $client:ident => $body:expr) => {
        match $protocol {
            ManagedProtocol::Codex($client) => $body,
            ManagedProtocol::Acp($client) => $body,
            ManagedProtocol::Hermes($client) => $body,
            ManagedProtocol::OpenCode($client) => $body,
            ManagedProtocol::Claude($client) => $body,
            ManagedProtocol::ClaudeStream($client) => $body,
            ManagedProtocol::Pi($client) => $body,
        }
    };
}
pub(super) use dispatch;

/// Requests about permissions and unstarted input reach only a session that
/// owns its conversation; elsewhere the provider's terminal answers them.
pub(super) trait RuntimeProtocol {
    fn events(&self) -> &broadcast::Sender<AnalystEvent>;

    fn subscribe(&self) -> broadcast::Receiver<AnalystEvent> {
        self.events().subscribe()
    }

    fn running(&self) -> bool {
        true
    }

    /// Whether the provider can go on with this conversation later. `resumed`
    /// tells that this session already did.
    fn resumable(&self, _resumed: bool) -> bool {
        true
    }

    /// Submits an input and answers with its turn.
    async fn start(&self, session: &AnalystSession, input: &str, text: &str) -> io::Result<String>;

    /// Ends a started turn.
    async fn interrupt(&self, session: &AnalystSession, turn: &str) -> io::Result<()>;

    /// Cancels an input by the ID it was submitted under.
    async fn cancel_input(&self, _session: &AnalystSession, _input: &str) -> io::Result<()> {
        unsupported(NO_PENDING_CANCEL)
    }

    /// Cancels the prompt this client wrote, before the provider reports it
    /// started too. Answers whether there was one.
    async fn cancel_written(&self, _session: &AnalystSession) -> io::Result<bool> {
        Ok(false)
    }

    /// Whether `cancel_written` had a prompt to cancel when read.
    fn has_open_prompt(&self) -> bool {
        false
    }

    /// Cancels the written prompt and waits for its end, all within `bound`.
    async fn cancel_and_settle(
        &self,
        _session: &AnalystSession,
        _bound: Duration,
    ) -> acp::CancelOutcome {
        acp::CancelOutcome::NoTurn
    }

    async fn steer(&self, _session: &AnalystSession, _turn: &str, _text: &str) -> io::Result<()> {
        unsupported(NO_STEERING)
    }

    fn permissions(&self) -> Vec<Value> {
        Vec::new()
    }

    async fn respond_permission(&self, _request: &str, _allow: bool) -> io::Result<()> {
        unsupported(NATIVE_PERMISSIONS)
    }

    async fn respond_interaction(&self, _request: &str, _reply: Value) -> io::Result<()> {
        unsupported(NO_INTERACTIONS)
    }

    async fn respond(&self, _id: Value, _result: Value) -> io::Result<()> {
        unsupported(NO_RESPONSES)
    }

    async fn respond_error(&self, _id: Value, _error: Value) -> io::Result<()> {
        unsupported(NO_RESPONSES)
    }

    /// Expects an input typed into the provider's terminal.
    async fn register_native_input(&self, input: &str, text: &str) -> io::Result<()>;

    async fn forget_native_input(&self, _input: &str) -> io::Result<()> {
        Ok(())
    }

    async fn close(&self) -> io::Result<()>;

    /// Best-effort stop request for sessions that are not owned process trees.
    /// Process-backed providers are children and die with this process.
    async fn kill_request(&self) -> io::Result<()> {
        Ok(())
    }
}

impl RuntimeProtocol for ProtocolClient {
    fn events(&self) -> &broadcast::Sender<AnalystEvent> {
        &self.events
    }

    async fn start(&self, session: &AnalystSession, input: &str, text: &str) -> io::Result<String> {
        let result = self
            .request(
                "turn/start",
                json!({
                    "threadId":session.thread_id,
                    "input":[{"type":"text","text":text}],
                    "clientUserMessageId":format!("cccc-voice:{}:{input}", session.generation),
                    "responsesapiClientMetadata":{
                        "cccc_voice_generation":session.generation,
                        CODEX_TURN_CORRELATION_KEY:input,
                    }
                }),
                REQUEST_TIMEOUT,
            )
            .await?;
        result
            .pointer("/turn/id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                io::Error::other(
                    "Codex app-server accepted a delegation without returning a turn id",
                )
            })
    }

    async fn interrupt(&self, session: &AnalystSession, turn: &str) -> io::Result<()> {
        self.request(
            "turn/interrupt",
            json!({"threadId":session.thread_id,"turnId":turn}),
            REQUEST_TIMEOUT,
        )
        .await
        .map(drop)
    }

    // Codex names the turn when it accepts the input; a start holds this lock
    // until then.
    async fn cancel_input(&self, session: &AnalystSession, input: &str) -> io::Result<()> {
        let turn = match session.delegations.lock().await.get(input) {
            Some(DelegationState::Started(receipt)) => receipt.turn_id.clone(),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "Codex is not running this input",
                ));
            }
        };
        let turn = required_value(&turn, "turn_id")?;
        RuntimeProtocol::interrupt(self, session, turn).await
    }

    async fn steer(&self, session: &AnalystSession, turn: &str, text: &str) -> io::Result<()> {
        self.request(
            "turn/steer",
            json!({
                "threadId":session.thread_id,
                "expectedTurnId":turn,
                "input":[{"type":"text","text":text}],
            }),
            REQUEST_TIMEOUT,
        )
        .await
        .map(drop)
    }

    fn permissions(&self) -> Vec<Value> {
        self.permissions()
    }

    async fn respond_permission(&self, request: &str, allow: bool) -> io::Result<()> {
        self.respond_permission(request, allow).await
    }

    async fn respond_interaction(&self, request: &str, reply: Value) -> io::Result<()> {
        self.respond_interaction(request, reply).await
    }

    async fn respond(&self, id: Value, result: Value) -> io::Result<()> {
        self.respond(id, result).await
    }

    async fn respond_error(&self, id: Value, error: Value) -> io::Result<()> {
        self.respond_error(id, error).await
    }

    // Codex uses exact turn/steer whenever an active turn id exists. The only native-input
    // fallback is the short thread-start admission window, whose next turn is correlated
    // by the lifecycle owner.
    async fn register_native_input(&self, _input: &str, _text: &str) -> io::Result<()> {
        Ok(())
    }

    async fn close(&self) -> io::Result<()> {
        self.close().await;
        Ok(())
    }
}

impl RuntimeProtocol for AcpClient {
    fn events(&self) -> &broadcast::Sender<AnalystEvent> {
        &self.events
    }

    fn resumable(&self, _resumed: bool) -> bool {
        self.resumable()
    }

    async fn start(&self, session: &AnalystSession, input: &str, text: &str) -> io::Result<String> {
        self.start_prompt(&session.thread_id, input, text).await
    }

    async fn interrupt(&self, session: &AnalystSession, _turn: &str) -> io::Result<()> {
        self.cancel(&session.thread_id).await
    }

    async fn cancel_input(&self, session: &AnalystSession, input: &str) -> io::Result<()> {
        self.cancel_input(&session.thread_id, Some(input))
            .await
            .map(drop)
    }

    async fn cancel_written(&self, session: &AnalystSession) -> io::Result<bool> {
        self.cancel_current(&session.thread_id).await
    }

    fn has_open_prompt(&self) -> bool {
        self.has_open_prompt()
    }

    async fn cancel_and_settle(
        &self,
        session: &AnalystSession,
        bound: Duration,
    ) -> acp::CancelOutcome {
        self.cancel_and_settle(&session.thread_id, bound).await
    }

    fn permissions(&self) -> Vec<Value> {
        self.permissions()
    }

    async fn respond_permission(&self, request: &str, allow: bool) -> io::Result<()> {
        self.respond_permission(request, allow).await
    }

    async fn respond_interaction(&self, request: &str, reply: Value) -> io::Result<()> {
        self.respond_interaction(request, reply).await
    }

    async fn respond(&self, id: Value, result: Value) -> io::Result<()> {
        self.respond(id, result).await
    }

    async fn respond_error(&self, id: Value, error: Value) -> io::Result<()> {
        self.respond_error(id, error).await
    }

    async fn register_native_input(&self, input: &str, text: &str) -> io::Result<()> {
        self.register_native_input(input, text).await
    }

    async fn forget_native_input(&self, input: &str) -> io::Result<()> {
        self.forget_native_input(input).await
    }

    async fn close(&self) -> io::Result<()> {
        if !self.close().await {
            tracing::warn!("managed ACP client did not close in time and was aborted");
        }
        Ok(())
    }
}

impl RuntimeProtocol for hermes_gateway::HermesGateway {
    fn events(&self) -> &broadcast::Sender<AnalystEvent> {
        &self.events
    }

    fn running(&self) -> bool {
        self.running()
    }

    fn resumable(&self, _resumed: bool) -> bool {
        self.resumable()
    }

    async fn start(&self, _: &AnalystSession, input: &str, text: &str) -> io::Result<String> {
        self.start_prompt(input, text).await
    }

    async fn interrupt(&self, _: &AnalystSession, turn: &str) -> io::Result<()> {
        self.cancel_turn(turn).await
    }

    async fn cancel_input(&self, _: &AnalystSession, input: &str) -> io::Result<()> {
        self.cancel_pending(input).await.map(drop)
    }

    async fn cancel_written(&self, _: &AnalystSession) -> io::Result<bool> {
        self.cancel_current().await
    }

    fn has_open_prompt(&self) -> bool {
        self.has_open_prompt()
    }

    async fn cancel_and_settle(&self, _: &AnalystSession, bound: Duration) -> acp::CancelOutcome {
        self.cancel_and_settle(bound).await
    }

    fn permissions(&self) -> Vec<Value> {
        self.permissions()
    }

    async fn respond_permission(&self, request: &str, allow: bool) -> io::Result<()> {
        self.respond_permission(request, allow).await
    }

    async fn respond_interaction(&self, request: &str, reply: Value) -> io::Result<()> {
        let allow = reply["allow"].as_bool().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Hermes approval requires an allow or deny decision",
            )
        })?;
        self.respond_permission(request, allow).await
    }

    async fn register_native_input(&self, _input: &str, _text: &str) -> io::Result<()> {
        unsupported("Hermes host prompts use the Gateway")
    }

    async fn close(&self) -> io::Result<()> {
        self.close().await;
        Ok(())
    }
}

impl RuntimeProtocol for opencode::v2::OpenCodeClient {
    fn events(&self) -> &broadcast::Sender<AnalystEvent> {
        self.event_sender()
    }

    fn running(&self) -> bool {
        self.running()
    }

    async fn start(&self, _: &AnalystSession, input: &str, text: &str) -> io::Result<String> {
        self.start_prompt(input, text).await
    }

    async fn interrupt(&self, _: &AnalystSession, turn: &str) -> io::Result<()> {
        self.cancel(turn).await
    }

    async fn register_native_input(&self, input: &str, text: &str) -> io::Result<()> {
        self.register_native_input(input, text).await
    }

    async fn forget_native_input(&self, input: &str) -> io::Result<()> {
        self.forget_native_input(input).await
    }

    async fn close(&self) -> io::Result<()> {
        self.close().await;
        Ok(())
    }
}

impl RuntimeProtocol for ClaudeClient {
    fn events(&self) -> &broadcast::Sender<AnalystEvent> {
        &self.events
    }

    fn running(&self) -> bool {
        self.running()
    }

    async fn start(&self, _: &AnalystSession, input: &str, text: &str) -> io::Result<String> {
        self.start_prompt(input, text).await
    }

    async fn interrupt(&self, _: &AnalystSession, turn: &str) -> io::Result<()> {
        self.cancel(turn).await
    }

    async fn register_native_input(&self, input: &str, text: &str) -> io::Result<()> {
        self.register_native_input(input, text).await
    }

    async fn forget_native_input(&self, input: &str) -> io::Result<()> {
        self.forget_native_input(input).await
    }

    async fn close(&self) -> io::Result<()> {
        self.close().await
    }

    async fn kill_request(&self) -> io::Result<()> {
        self.kill_request().await
    }
}

impl RuntimeProtocol for claude_stream::ClaudeStreamClient {
    fn events(&self) -> &broadcast::Sender<AnalystEvent> {
        &self.events
    }

    fn running(&self) -> bool {
        self.running()
    }

    // Claude saves a conversation with its first input.
    fn resumable(&self, resumed: bool) -> bool {
        resumed || self.prompted()
    }

    async fn start(&self, _: &AnalystSession, input: &str, text: &str) -> io::Result<String> {
        self.start_prompt(input, text).await
    }

    async fn interrupt(&self, _: &AnalystSession, turn: &str) -> io::Result<()> {
        self.cancel(None, Some(turn)).await.map(drop)
    }

    async fn cancel_input(&self, _: &AnalystSession, input: &str) -> io::Result<()> {
        self.cancel(Some(input), None).await.map(drop)
    }

    async fn cancel_written(&self, _: &AnalystSession) -> io::Result<bool> {
        self.cancel(None, None).await
    }

    fn has_open_prompt(&self) -> bool {
        self.has_open_prompt()
    }

    fn permissions(&self) -> Vec<Value> {
        self.permissions()
    }

    async fn respond_permission(&self, request: &str, allow: bool) -> io::Result<()> {
        self.respond_permission(request, allow).await
    }

    async fn respond_interaction(&self, request: &str, reply: Value) -> io::Result<()> {
        self.respond_interaction(request, reply).await
    }

    async fn register_native_input(&self, _input: &str, _text: &str) -> io::Result<()> {
        unsupported("A structured Claude session has no native terminal")
    }

    async fn close(&self) -> io::Result<()> {
        self.close().await;
        Ok(())
    }
}

impl RuntimeProtocol for PiRpcClient {
    fn events(&self) -> &broadcast::Sender<AnalystEvent> {
        &self.events
    }

    fn running(&self) -> bool {
        self.running()
    }

    fn resumable(&self, _resumed: bool) -> bool {
        self.resumable()
    }

    async fn start(&self, session: &AnalystSession, input: &str, text: &str) -> io::Result<String> {
        self.start_prompt(&session.thread_id, input, text).await
    }

    async fn interrupt(&self, session: &AnalystSession, turn: &str) -> io::Result<()> {
        self.cancel(&session.thread_id, turn).await
    }

    async fn cancel_input(&self, session: &AnalystSession, input: &str) -> io::Result<()> {
        self.cancel_input(&session.thread_id, Some(input))
            .await
            .map(drop)
    }

    fn permissions(&self) -> Vec<Value> {
        self.permissions()
    }

    async fn respond_permission(&self, request: &str, allow: bool) -> io::Result<()> {
        self.respond_permission(request, allow).await
    }

    async fn respond_interaction(&self, request: &str, reply: Value) -> io::Result<()> {
        self.respond_interaction(request, reply).await
    }

    async fn register_native_input(&self, _input: &str, _text: &str) -> io::Result<()> {
        unsupported("Pi RPC has no native terminal attachment")
    }

    async fn close(&self) -> io::Result<()> {
        self.close().await;
        Ok(())
    }
}
