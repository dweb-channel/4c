//! Claude's own prompt for a refused Chet launch. When Claude refuses Chet's workspace as
//! untrusted, or asks for its bypass-permissions disclaimer, the Web opens the configured
//! Claude interactively there so the user can answer it in the Chet panel. Only Claude
//! records the answer; CCCC never writes it.

use super::*;
use cccc_daemon::experimental_codex_voice::{
    ClaudeConfirmationCommand, claude_confirmation_command, claude_confirmation_signature,
};
use std::time::SystemTime;

pub(crate) const TERMINAL_SCOPE: &str = "chet-confirmation-terminal";
/// Terminal generations of a confirmation prompt; analyst generations never use it.
pub(crate) const GENERATION_PREFIX: &str = "chet-confirm-";

type Signature = Vec<Option<(SystemTime, u64)>>;

pub(crate) struct ChetConfirmation {
    generation: String,
    records: Vec<PathBuf>,
    seen: Signature,
}

/// The open prompt, if any. Also decides whether a Chet start may be attempted.
#[derive(Default)]
pub(crate) struct ChetConfirmationSlot {
    current: StdMutex<Option<ChetConfirmation>>,
}

impl ChetConfirmationSlot {
    /// The generation of a prompt that is still running. A prompt that ended is forgotten.
    pub(crate) fn generation(&self) -> Option<String> {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let generation = current.as_ref()?.generation.clone();
        if running(&generation) {
            Some(generation)
        } else {
            stop(&generation);
            *current = None;
            None
        }
    }

    /// Whether a Chet start must wait: the prompt is open and Claude has not recorded an
    /// answer since it opened. A recorded change closes the prompt so the start is retried.
    pub(crate) fn blocks_start(&self) -> bool {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let Some(open) = current.as_ref() else {
            return false;
        };
        if running(&open.generation) && claude_confirmation_signature(&open.records) == open.seen {
            return true;
        }
        stop(&open.generation);
        *current = None;
        false
    }

    /// Opens Claude's prompt for a refused start, unless one is already open.
    /// Returns whether a prompt is open afterwards.
    pub(crate) fn open_for(&self, error: &anyhow::Error, workspace: &Path) -> bool {
        let Some(command) = error.chain().find_map(|cause| {
            cause
                .downcast_ref::<std::io::Error>()
                .and_then(claude_confirmation_command)
        }) else {
            return false;
        };
        let workspace = error
            .chain()
            .find_map(|cause| {
                cause
                    .downcast_ref::<std::io::Error>()
                    .and_then(cccc_daemon::experimental_codex_voice::untrusted_claude_workspace)
                    .map(Path::to_path_buf)
            })
            .unwrap_or_else(|| workspace.to_path_buf());
        self.open(command, &workspace)
    }

    fn open(&self, command: ClaudeConfirmationCommand, workspace: &Path) -> bool {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(open) = current.as_ref() {
            if running(&open.generation) {
                return true;
            }
            stop(&open.generation);
            *current = None;
        }
        // Taken before the prompt starts, so an answer recorded at once is still a change.
        let seen = claude_confirmation_signature(&command.records);
        let generation = format!("{GENERATION_PREFIX}{}", uuid::Uuid::new_v4().simple());
        let started = cccc_runtime::start(cccc_runtime::LaunchSpec {
            group_id: TERMINAL_SCOPE.into(),
            actor_id: generation.clone(),
            runner: cccc_contracts::RunnerKind::Pty,
            command: command.command,
            cwd: workspace.to_path_buf(),
            env: command.environment,
            cols: 120,
            rows: 32,
        });
        match started {
            Ok(_) => {
                *current = Some(ChetConfirmation {
                    generation,
                    records: command.records,
                    seen,
                });
                true
            }
            Err(error) => {
                tracing::warn!(%error, "Chet's Claude confirmation prompt could not be opened");
                false
            }
        }
    }

    /// Ends the prompt, as on shutdown or once Chet runs.
    pub(crate) fn close(&self) {
        if let Some(open) = self
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            stop(&open.generation);
        }
    }

    /// A browser terminal for the open prompt with this generation.
    pub(crate) fn terminal(&self, generation: &str) -> Option<ChetConfirmationTerminal> {
        (self.generation().as_deref() == Some(generation)).then(|| ChetConfirmationTerminal {
            generation: generation.to_owned(),
        })
    }

    #[cfg(test)]
    pub(crate) fn open_with(&self, command: ClaudeConfirmationCommand, workspace: &Path) -> bool {
        self.open(command, workspace)
    }
}

/// The prompt as a browser terminal target.
pub(crate) struct ChetConfirmationTerminal {
    generation: String,
}

impl ChetConfirmationTerminal {
    pub(crate) fn attach(
        &self,
        mode: cccc_runtime::TerminalAttachMode,
        takeover: bool,
        since: Option<u64>,
        prefer_snapshot: bool,
        initial_size: Option<(u16, u16)>,
    ) -> anyhow::Result<cccc_runtime::TerminalAttachment> {
        let (cols, rows) = initial_size.unwrap_or((120, 32));
        if prefer_snapshot {
            cccc_runtime::attach_with_snapshot_and_size(
                TERMINAL_SCOPE,
                &self.generation,
                mode,
                takeover,
                since,
                cols,
                rows,
            )
        } else {
            cccc_runtime::attach_with_size(
                TERMINAL_SCOPE,
                &self.generation,
                mode,
                takeover,
                since,
                cols,
                rows,
            )
        }
        .map_err(Into::into)
    }

    pub(crate) fn writable(&self, attachment_id: u64) -> anyhow::Result<bool> {
        cccc_runtime::attachment_writable(TERMINAL_SCOPE, &self.generation, attachment_id)
            .map_err(Into::into)
    }

    pub(crate) fn resize(&self, attachment_id: u64, cols: u16, rows: u16) -> anyhow::Result<bool> {
        cccc_runtime::resize_from_attachment(
            TERMINAL_SCOPE,
            &self.generation,
            attachment_id,
            cols,
            rows,
        )
        .map_err(Into::into)
    }
}

fn running(generation: &str) -> bool {
    cccc_runtime::status(TERMINAL_SCOPE, generation).is_ok_and(|status| status.running)
}

fn stop(generation: &str) {
    match cccc_runtime::stop(TERMINAL_SCOPE, generation) {
        Ok(_) | Err(cccc_runtime::RuntimeError::NotFound(_, _)) => {}
        Err(error) => tracing::warn!(%error, "failed to stop Chet's confirmation prompt"),
    }
}

#[cfg(test)]
#[path = "chet_confirmation_tests.rs"]
mod tests;
