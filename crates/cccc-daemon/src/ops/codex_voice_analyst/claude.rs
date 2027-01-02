#[cfg(all(test, unix))]
use super::MANAGED_AGENT_DISCONNECTED_METHOD;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

mod client;
mod command;
mod confirmation;
mod control;
mod jobs;
mod launch;
mod resume_binding;
mod resume_failure;
mod secretary_owner;
#[cfg(test)]
mod tests;
mod transcript;
mod transcript_ack;
#[cfg(all(test, unix))]
mod transcript_autonomous_client_tests;
mod transcript_buffer;
mod transcript_continuity;
mod transcript_follower;
#[cfg(all(test, unix))]
mod transcript_move_client_tests;
mod transcript_path;
mod workspace_trust;

pub(super) use client::ClaudeClient;
pub(in crate::ops) use command::validate_model_flag;
pub(crate) use command::{
    capture_host_environment, config_path as claude_config_dir,
    load_settings as load_claude_settings,
};
pub(super) use command::{prepare, prepare_with_host};
pub(crate) use confirmation::ConfirmationLaunch;
pub(super) use confirmation::launch as confirmation_launch;
use jobs::{
    find_live_job, kill_and_confirm, parse_job_required, retryable_control_error, valid_short_id,
    validate_session_id, validate_worker_version,
};
pub(super) use launch::{LaunchFailure, launch};
pub(super) use resume_binding::Rebuild;
pub(super) use resume_failure::diagnostic as resume_diagnostic;
#[cfg(test)]
use transcript_follower::TranscriptFollower;
pub(super) use workspace_trust::untrusted_workspace;

const LAUNCH_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_STATE_BYTES: u64 = 512 * 1024;

pub(crate) fn analyst_confirmation_error(
    home: &cccc_core::HomeLayout,
    runtime: &cccc_core::codex_voice_settings::ResolvedAgentRuntime,
    workspace: &Path,
    untrusted: bool,
) -> io::Result<io::Error> {
    let prepared = command::refused_analyst(home, runtime)?;
    Ok(if untrusted {
        workspace_trust::WorkspaceUntrusted::error(
            workspace,
            ConfirmationLaunch::from_prepared(&prepared),
        )
    } else {
        confirmation::disclaimer(workspace, &prepared)
    })
}

#[cfg(test)]
pub(super) fn workspace_refusal(detail: &str, workspace: &Path) -> Option<io::Error> {
    workspace_refusal_with(detail, workspace, "claude")
}

#[cfg(test)]
pub(super) fn workspace_refusal_with(
    detail: &str,
    workspace: &Path,
    executable: &str,
) -> Option<io::Error> {
    workspace_trust::WorkspaceUntrusted::from_refusal(
        detail,
        workspace,
        ConfirmationLaunch {
            executable: executable.into(),
            config_dir: workspace.to_owned(),
            environment: BTreeMap::new(),
            arguments: Vec::new(),
        },
    )
}

pub(super) fn remove_actor_settings(
    home: &cccc_core::HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> io::Result<()> {
    command::remove_settings_owner(home, &format!("actor:{group_id}:{actor_id}"))
}

pub(super) fn remove_chet_settings(home: &cccc_core::HomeLayout) -> io::Result<()> {
    command::remove_settings_owner(home, &command::analyst_settings_owner(home))
}

pub(super) fn secretary_owner_path(cwd: &Path) -> io::Result<PathBuf> {
    secretary_owner::path(cwd)
}

pub(super) async fn cleanup_secretary_owner(
    home: &cccc_core::HomeLayout,
    cwd: &Path,
) -> io::Result<()> {
    secretary_owner::cleanup(home, cwd).await
}

pub(super) fn analyst_settings_owner(home: &cccc_core::HomeLayout) -> String {
    command::analyst_settings_owner(home)
}

pub(super) fn settings_path(home: &cccc_core::HomeLayout, owner: &str) -> PathBuf {
    command::settings_path(home, owner)
}

/// The configuration directory, holding credentials and transcripts, that a
/// managed launch with `environment` uses. `host` is the environment its
/// launcher inherits; without one, this process's.
pub(in crate::ops) fn config_dir(
    environment: &BTreeMap<String, String>,
    host: Option<&BTreeMap<String, String>>,
) -> io::Result<PathBuf> {
    let captured;
    let host = match host {
        Some(host) => host,
        None => {
            captured = capture_host_environment(cccc_runtime::unicode_environment());
            &captured
        }
    };
    command::config_path(&command::launcher_environment(environment, host))
}
