use super::managed_protocol::{
    NATIVE_PERMISSIONS, NO_INTERACTIONS, NO_PENDING_CANCEL, unsupported,
};
use super::*;
use serde_json::json;
use std::time::Duration;

/// The whole cancel, from asking the loop to seeing the turn end. Hermes
/// ended a cancelled turn in about 0.3 s in real runs.
const HERMES_STOP_SETTLE: Duration = Duration::from_secs(2);

/// What stopping did to a prompt this client had written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopInterrupt {
    /// No prompt of this client needed interrupting before it closed.
    None,
    /// The Runtime confirmed the prompt ended.
    Settled,
    /// The cancel was requested and the terminal outcome is unknown.
    Requested,
    /// The cancel could not be confirmed written; what the turn does after
    /// the client closed is unknown.
    Unconfirmed,
}

impl StopInterrupt {
    pub(crate) fn as_str(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Settled => Some("settled"),
            Self::Requested => Some("interrupt_requested"),
            Self::Unconfirmed => Some("unconfirmed"),
        }
    }
}

fn codex_account_ready(result: &Value) -> bool {
    match result["requiresOpenaiAuth"].as_bool() {
        Some(false) => true,
        Some(true) => matches!(
            result["account"]["type"].as_str(),
            Some("apiKey" | "chatgpt")
        ),
        None => false,
    }
}

#[test]
fn only_known_accounts_or_explicitly_disabled_auth_skip_the_codex_hold() {
    for kind in ["chatgpt", "apiKey"] {
        assert!(codex_account_ready(
            &json!({"requiresOpenaiAuth": true, "account":{"type":kind}})
        ));
    }
    assert!(codex_account_ready(
        &json!({"requiresOpenaiAuth": false, "account":null})
    ));
    for result in [
        json!({"requiresOpenaiAuth":true, "account":null}),
        json!({"requiresOpenaiAuth":true, "account":{"type":"unknown"}}),
        json!({"account":{"type":"apiKey"}}),
        json!({"requiresOpenaiAuth":"false"}),
    ] {
        assert!(!codex_account_ready(&result));
    }
}

impl AnalystSession {
    /// The role text for a Runtime that has no place of its own for it.
    pub(crate) fn analyst_instructions(&self) -> std::borrow::Cow<'static, str> {
        super::launch::analyst_instructions(&self.environment)
    }

    /// Check before launching this viewer. A late account change cannot tell
    /// us if the login UI still needs the user's final confirmation.
    pub(crate) async fn hold_codex_viewer(&self) -> bool {
        let ManagedProtocol::Codex(protocol) = &self.protocol else {
            return false;
        };
        let budget = Duration::from_millis(500);
        let query = protocol.request("account/read", json!({"refreshToken": false}), budget);
        // Include the time spent waiting for the command queue.
        !matches!(tokio::time::timeout(budget, query).await, Ok(Ok(result)) if codex_account_ready(&result))
    }

    pub(crate) async fn cancel_pending_input(
        &self,
        generation: &str,
        delegation_id: &str,
    ) -> io::Result<()> {
        self.require_generation(generation)?;
        let delegation_id = required_value(delegation_id, "delegation_id")?;
        if !self.owns_conversation() {
            return unsupported(NO_PENDING_CANCEL);
        }
        dispatch!(&self.protocol, cancel_input(self, delegation_id).await)
    }

    pub(crate) fn permissions(&self) -> Vec<Value> {
        if !self.owns_conversation() {
            return Vec::new();
        }
        dispatch!(&self.protocol, permissions())
    }

    pub(crate) async fn respond_permission(
        &self,
        generation: &str,
        request_id: &str,
        allow: bool,
    ) -> io::Result<()> {
        self.require_generation(generation)?;
        if !self.owns_conversation() {
            return unsupported(NATIVE_PERMISSIONS);
        }
        dispatch!(&self.protocol, respond_permission(request_id, allow).await)
    }

    pub(crate) async fn respond_interaction(
        &self,
        generation: &str,
        request_id: &str,
        reply: Value,
    ) -> io::Result<()> {
        self.require_generation(generation)?;
        if !self.owns_conversation() {
            return unsupported(NO_INTERACTIONS);
        }
        dispatch!(&self.protocol, respond_interaction(request_id, reply).await)
    }

    pub(crate) async fn register_native_input(
        &self,
        expected_generation: &str,
        delegation_id: &str,
        text: &str,
    ) -> io::Result<()> {
        self.require_generation(expected_generation)?;
        let delegation_id = required_value(delegation_id, "delegation_id")?;
        let text = required_value(text, "text")?;
        dispatch!(
            &self.protocol,
            register_native_input(delegation_id, text).await
        )
    }

    pub(crate) async fn forget_native_input(
        &self,
        expected_generation: &str,
        delegation_id: &str,
    ) -> io::Result<()> {
        self.require_generation(expected_generation)?;
        let delegation_id = required_value(delegation_id, "delegation_id")?;
        dispatch!(&self.protocol, forget_native_input(delegation_id).await)
    }

    pub(crate) async fn steer(
        &self,
        expected_generation: &str,
        turn_id: &str,
        text: &str,
    ) -> io::Result<()> {
        self.require_generation(expected_generation)?;
        let turn_id = required_value(turn_id, "turn_id")?;
        let text = required_value(text, "text")?;
        dispatch!(&self.protocol, steer(self, turn_id, text).await)
    }

    /// Cancels the ACP or stream-json prompt this session wrote even before the provider
    /// reports it started; answers whether there was one. Other protocols
    /// only cancel a started turn (`interrupt`).
    pub(crate) async fn cancel_written_prompt(
        &self,
        expected_generation: &str,
    ) -> io::Result<bool> {
        self.require_generation(expected_generation)?;
        if !self.owns_conversation() {
            return Ok(false);
        }
        dispatch!(&self.protocol, cancel_written(self).await)
    }

    /// Whether `cancel_written_prompt` had a prompt to cancel when read.
    pub(crate) fn has_cancellable_prompt(&self) -> bool {
        self.owns_conversation() && dispatch!(&self.protocol, has_open_prompt())
    }

    pub(crate) fn hermes_execution(&self) -> Option<(bool, String)> {
        match &self.protocol {
            ManagedProtocol::Hermes(gateway) => Some(gateway.execution()),
            _ => None,
        }
    }

    pub(crate) async fn interrupt(
        &self,
        expected_generation: &str,
        turn_id: &str,
    ) -> io::Result<()> {
        self.require_generation(expected_generation)?;
        let turn_id = required_value(turn_id, "turn_id")?;
        dispatch!(&self.protocol, interrupt(self, turn_id).await)
    }

    pub(crate) async fn respond_mcp_elicitation(
        &self,
        expected_generation: &str,
        request: &AnalystEvent,
        action: ElicitationAction,
    ) -> io::Result<()> {
        self.require_generation(expected_generation)?;
        if !matches!(&self.protocol, ManagedProtocol::Codex(_)) {
            // Non-Codex adapters resolve permissions inside their managed provider path;
            // they never expose a generic request id that can be answered here.
            return Ok(());
        }
        if request.generation != self.generation
            || request.message.get("method").and_then(Value::as_str)
                != Some("mcpServer/elicitation/request")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "event is not an MCP elicitation for this Voice Analyst generation",
            ));
        }
        let id = request
            .message
            .get("id")
            .filter(|id| id.is_number() || id.is_string())
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "elicitation has no id"))?;
        let content = (action == ElicitationAction::Accept).then(|| json!({}));
        let answer = json!({"action":action.as_str(),"content":content});
        dispatch!(&self.protocol, respond(id, answer).await)
    }

    /// Ask the provider to stop without waiting for confirmation or cleaning
    /// owned resources; see `RuntimeProtocol::kill_request`.
    pub(crate) async fn kill_request(&self) -> io::Result<()> {
        dispatch!(&self.protocol, kill_request().await)
    }

    pub(crate) async fn stop(&self, expected_generation: &str) -> io::Result<()> {
        self.stop_and_report(expected_generation).await.map(|_| ())
    }

    /// Stop, and report what stopping did to a turn this session started.
    pub(crate) async fn stop_and_report(
        &self,
        expected_generation: &str,
    ) -> io::Result<StopInterrupt> {
        let interrupt = self.close_for_stop(expected_generation).await?;
        lifecycle_timing::run_sync("runtime.process_cleanup", || self.cleanup_owned_resources())?;
        Ok(interrupt)
    }

    /// Voice cleanup may wait on OS processes. Keep it off the Web runtime's
    /// worker threads so a stalled child cannot prevent the deadline firing.
    pub(crate) async fn stop_for_voice(
        self: &Arc<Self>,
        expected_generation: &str,
    ) -> io::Result<()> {
        self.close_for_stop(expected_generation).await?;
        let session = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            lifecycle_timing::run_sync("runtime.process_cleanup", || {
                session.cleanup_owned_resources()
            })
        })
        .await
        .map_err(|error| {
            io::Error::other(format!("Voice process cleanup worker failed: {error}"))
        })?
    }

    async fn close_for_stop(&self, expected_generation: &str) -> io::Result<StopInterrupt> {
        self.require_generation(expected_generation)?;
        let interrupt = self.interrupt_gateway_turn().await;
        lifecycle_timing::run("runtime.protocol_close", async {
            dispatch!(&self.protocol, close().await)
        })
        .await?;
        Ok(interrupt)
    }

    /// Hermes runs each turn in its shared gateway, which finishes a turn
    /// after its last client closes, tools included. Cancel the prompt this
    /// client wrote and wait briefly for Hermes to end it; stop continues
    /// either way. Other providers end the turn with their own process.
    async fn interrupt_gateway_turn(&self) -> StopInterrupt {
        if self.runtime != ActorRuntime::Hermes {
            return StopInterrupt::None;
        }
        let outcome = dispatch!(
            &self.protocol,
            cancel_and_settle(self, HERMES_STOP_SETTLE).await
        );
        match outcome {
            acp::CancelOutcome::NoTurn => StopInterrupt::None,
            acp::CancelOutcome::Settled => StopInterrupt::Settled,
            acp::CancelOutcome::Requested => {
                tracing::warn!(
                    "Hermes did not confirm the cancelled turn ended before stop closed its client"
                );
                StopInterrupt::Requested
            }
            acp::CancelOutcome::Unconfirmed => {
                tracing::warn!(
                    "Hermes could not be confirmed to receive the cancel before stop closed its client"
                );
                StopInterrupt::Unconfirmed
            }
        }
    }

    /// Signal only processes this session owns. Remote jobs have no such local
    /// handle and still require their own confirmed protocol shutdown.
    pub(crate) fn terminate_local_processes(&self) -> io::Result<bool> {
        let mut attempted = false;
        let mut first_error = None;
        for process in self.process.iter().chain(self.auxiliary_processes.iter()) {
            attempted = true;
            if let Err(error) = process.terminate_now()
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(attempted),
        }
    }

    fn cleanup_owned_resources(&self) -> io::Result<()> {
        if let Some(process) = &self.process {
            process.stop()?;
        }
        for process in &self.auxiliary_processes {
            process.stop()?;
        }
        for path in &self.cleanup_paths {
            let removed = if path.is_dir() {
                // Owned launch directories follow their individual files in
                // this list. Unexpected contents remain an explicit failure.
                std::fs::remove_dir(path)
            } else {
                std::fs::remove_file(path)
            };
            match removed {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub(crate) fn require_generation(&self, expected: &str) -> io::Result<()> {
        if expected == self.generation {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "stale Voice Analyst generation",
            ))
        }
    }
}
