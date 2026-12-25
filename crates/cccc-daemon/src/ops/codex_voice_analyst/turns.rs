use super::*;

impl AnalystSession {
    pub(crate) fn has_resumed_inbox(&self) -> bool {
        matches!(&self.protocol, ManagedProtocol::OpenCode(client) if client.has_resumed_inbox())
    }

    #[cfg(test)]
    pub(crate) async fn reconnect(self, expected_generation: &str) -> io::Result<Self> {
        self.require_generation(expected_generation)?;
        let Self {
            binding,
            endpoint,
            thread_id,
            remote_tui_prefix,
            environment,
            protocol,
            process,
            auxiliary_processes,
            native_tui_command,
            cleanup_paths,
            delegations,
            launch_mode,
            ..
        } = self;
        dispatch!(&protocol, close().await)?;
        drop(protocol);
        if !auxiliary_processes.is_empty()
            || native_tui_command.is_some()
            || !cleanup_paths.is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "ACP test reconnect must restart its managed topology",
            ));
        }
        Self::connect(ConnectConfig {
            binding,
            generation: uuid::Uuid::new_v4().simple().to_string(),
            endpoint,
            remote_tui_prefix,
            environment,
            resume_thread_id: Some(thread_id),
            expected: None,
            process,
            delegations: delegations.into_inner(),
            purpose: SessionPurpose::VoiceAnalyst,
            runtime_mode: launch_mode,
        })
        .await
    }

    pub(crate) async fn submit_bound_opencode(
        &self,
        generation: &str,
        id: &str,
        text: &str,
    ) -> io::Result<()> {
        self.require_generation(generation)?;
        let id = required_value(id, "delegation_id")?;
        let text = required_value(text, "text")?;
        let ManagedProtocol::OpenCode(client) = &self.protocol else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "OpenCode bound backend required",
            ));
        };
        let mut delegations = self.delegations.lock().await;
        if let Some(previous) = delegations.get(id) {
            return match previous {
                DelegationState::InboxAccepted | DelegationState::Started(_) => Ok(()),
                DelegationState::Unresolved(reason) => {
                    Err(io::Error::new(io::ErrorKind::AlreadyExists, reason.clone()))
                }
            };
        }
        match client.post_input(id, text, true).await {
            Ok(_) => {
                delegations.insert(id.to_owned(), DelegationState::InboxAccepted);
                Ok(())
            }
            Err(error) => {
                if error.kind() != io::ErrorKind::WouldBlock {
                    delegations.insert(
                        id.to_owned(),
                        DelegationState::Unresolved(error.to_string()),
                    );
                }
                Err(error)
            }
        }
    }

    pub(crate) async fn start_turn(
        &self,
        expected_generation: &str,
        delegation_id: &str,
        text: &str,
    ) -> io::Result<TurnReceipt> {
        self.require_generation(expected_generation)?;
        let delegation_id = required_value(delegation_id, "delegation_id")?;
        let text = required_value(text, "text")?;
        let mut delegations = self.delegations.lock().await;
        if let Some(state) = delegations.get(delegation_id) {
            return match state {
                DelegationState::Started(receipt) => Ok(receipt.clone()),
                DelegationState::InboxAccepted => Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "OpenCode already accepted this input; no independent turn was reserved",
                )),
                DelegationState::Unresolved(reason) => Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!(
                        "Voice Analyst delegation outcome is unresolved and will not be replayed: {reason}"
                    ),
                )),
            };
        }
        let turn_result = dispatch!(&self.protocol, start(self, delegation_id, text).await);
        let turn_id = match turn_result {
            Ok(turn_id) => turn_id,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(error);
            }
            Err(error) => {
                let message = error.to_string();
                delegations.insert(
                    delegation_id.to_owned(),
                    DelegationState::Unresolved(message),
                );
                return Err(error);
            }
        };
        let receipt = TurnReceipt {
            delegation_id: delegation_id.to_owned(),
            thread_id: self.thread_id.clone(),
            turn_id,
        };
        delegations.insert(
            delegation_id.to_owned(),
            DelegationState::Started(receipt.clone()),
        );
        Ok(receipt)
    }
}
