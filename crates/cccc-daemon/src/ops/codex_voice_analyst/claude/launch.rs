use super::super::SessionPurpose;
use super::{
    LAUNCH_TIMEOUT,
    client::ClaudeClient,
    command,
    confirmation::{self, ConfirmationLaunch},
    control,
    jobs::{
        Job, await_settled, find_live_job, kill_and_confirm, parse_short_id, rollback_named_job,
        rollback_started_job, validate_session_id, validate_worker_version, wait_for_job,
    },
    resume_binding::{self, Rebuild},
    resume_failure, workspace_trust,
};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

const MAX_LAUNCH_OUTPUT_BYTES: usize = 64 * 1024;

pub(in super::super) struct LaunchedClaude {
    pub(in super::super) protocol: ClaudeClient,
    pub(in super::super) session_id: String,
    pub(in super::super) resumed: bool,
    pub(in super::super) tui_command: Vec<String>,
    pub(in super::super) environment: BTreeMap<String, String>,
    pub(in super::super) cleanup_paths: Vec<PathBuf>,
}

#[derive(Debug)]
pub(in super::super) struct LaunchFailure {
    pub(in super::super) error: io::Error,
    /// False when a PATH-only candidate found a live job and selected a new
    /// conversation instead. Its startup error is not a failed resume.
    pub(in super::super) resume_selected: bool,
    /// Proof from this launch or an authoritative rollback, never its error kind.
    pub(in super::super) job_absence_confirmed: bool,
}

pub(in super::super) async fn launch(
    prepared: command::PreparedClaude,
    cwd: &Path,
    generation: &str,
    purpose: SessionPurpose,
    requested_session_id: Option<&str>,
    cold_only: bool,
    rebuild: Option<&Rebuild<'_>>,
) -> Result<LaunchedClaude, LaunchFailure> {
    let mut resume_selected = requested_session_id.is_some();
    let mut job_absence_confirmed = true;
    launch_inner(
        prepared,
        cwd,
        generation,
        purpose,
        requested_session_id,
        cold_only,
        rebuild,
        &mut resume_selected,
        &mut job_absence_confirmed,
    )
    .await
    .map_err(|error| LaunchFailure {
        error,
        resume_selected,
        job_absence_confirmed,
    })
}

#[allow(clippy::too_many_arguments)]
async fn launch_inner(
    prepared: command::PreparedClaude,
    cwd: &Path,
    generation: &str,
    purpose: SessionPurpose,
    mut requested_session_id: Option<&str>,
    cold_only: bool,
    rebuild: Option<&Rebuild<'_>>,
    resume_selected: &mut bool,
    job_absence_confirmed: &mut bool,
) -> io::Result<LaunchedClaude> {
    command::require_supported_version(&prepared.executable, cwd, &prepared.launch_environment)
        .await?;
    let live_job = if let Some(session_id) = requested_session_id {
        validate_session_id(session_id)?;
        find_live_job(&prepared.config_dir, session_id).await?
    } else {
        None
    };
    if cold_only && live_job.is_some() {
        // The existing worker may have work of its own and still uses the old
        // PATH. Neither adopt nor stop it, and keep its conversation.
        return Err(resume_failure::Rejection::UnverifiedBinding.error());
    }
    // A live job is never rebuilt: it is adopted only if it verifies below.
    if let Some(rebuild) = rebuild
        && live_job.is_none()
        && let Some(session_id) = requested_session_id
        && resume_binding::rebuild(&prepared, cwd, session_id, rebuild).await?
            == resume_binding::Rebuilt::Empty
    {
        // Nothing was said in it: start over with the current options.
        requested_session_id = None;
        *resume_selected = false;
    }
    // Snapshot the previous job before any respawn can replace its metadata.
    let restore = requested_session_id
        .map(|id| resume_binding::inspect(&prepared, cwd, id))
        .transpose()?;
    let skip_existing_transcript = matches!(
        restore,
        Some(resume_binding::Restore::Existing | resume_binding::Restore::Rebuild)
    );

    if requested_session_id.is_some()
        && let Some((endpoint, job)) = live_job
    {
        // No process was started by this attempt. Do not stop a job that
        // belongs to someone else or leave a launch lease on rejection.
        validate_worker_version(&job)?;
        let state = await_settled(&prepared.config_dir, &job, cwd).await?;
        resume_binding::verify(&prepared, &state)?;
        return connect_launched(
            prepared,
            endpoint,
            job,
            generation,
            true,
            skip_existing_transcript,
            false,
            job_absence_confirmed,
        )
        .await;
    }

    let name = format!(
        "cccc-{}-{}",
        match purpose {
            SessionPurpose::VoiceAnalyst => "voice-analyst",
            SessionPurpose::Actor => "actor",
            SessionPurpose::VoiceSecretary => "voice-secretary",
        },
        &generation[..generation.len().min(8)]
    );
    let rollback_name = (purpose == SessionPurpose::Actor
        && crate::session_owner::is_owner()
        && requested_session_id.is_none())
    .then(|| name.clone());
    let rollback_config = prepared.config_dir.clone();
    let mut arguments = Vec::new();
    if let Some(session_id) = requested_session_id {
        // Repeating the options of an existing job makes Agent View fork.
        // Without a job, omitting them instead restores the user's defaults.
        arguments.extend(["--bg".into(), "--resume".into(), session_id.into()]);
        if restore == Some(resume_binding::Restore::Rebuild) {
            arguments.extend(prepared.arguments.iter().cloned());
            arguments.extend(["--name".into(), name]);
        }
    } else {
        arguments.extend(prepared.arguments.iter().cloned());
        arguments.extend(["--name".into(), name, "--bg".into()]);
    }
    let mut command = command::process_command(
        &prepared.executable,
        &arguments,
        &prepared.launch_environment,
    )?;
    command
        .current_dir(cwd)
        .env_clear()
        .envs(&prepared.launch_environment)
        .kill_on_drop(true);
    *job_absence_confirmed = false;
    let result = async {
        let output = tokio::time::timeout(LAUNCH_TIMEOUT, command.output())
            .await
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Claude Agent View launch timed out",
                )
            })??;
        let output_bytes = output.stdout.len().saturating_add(output.stderr.len());
        if output_bytes > MAX_LAUNCH_OUTPUT_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View launch output exceeded its limit",
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            let detail = nonempty_detail(&stderr, &stdout);
            if let Some(error) = workspace_trust::WorkspaceUntrusted::from_refusal(
                detail,
                cwd,
                ConfirmationLaunch::from_prepared(&prepared),
            ) {
                *job_absence_confirmed = true;
                return Err(error);
            }
            if let Some(error) = confirmation::refusal(detail, cwd, &prepared) {
                *job_absence_confirmed = true;
                return Err(error);
            }
            return Err(io::Error::other(format!(
                "Claude Agent View launch failed: {detail}"
            )));
        }
        let short = parse_short_id(&stdout)
            .or_else(|| parse_short_id(&stderr))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Claude Agent View launch did not identify its managed session",
                )
            })?;
        let (endpoint, job) = match wait_for_job(&prepared.config_dir, &short).await {
            Ok(value) => value,
            Err(error) => {
                let rollback = rollback_started_job(&prepared.config_dir, &short).await;
                *job_absence_confirmed = rollback.is_ok();
                return Err(with_optional_cleanup_error(error, rollback.err()));
            }
        };
        if let Err(error) = validate_worker_version(&job) {
            let rollback = kill_and_confirm(&endpoint, &job.short).await;
            *job_absence_confirmed = rollback.is_ok();
            return Err(with_optional_cleanup_error(error, rollback.err()));
        }
        if let Some(expected) = requested_session_id
            && job.session_id != expected
        {
            let error = resume_failure::Rejection::CopiedSession.error();
            let rollback = kill_and_confirm(&endpoint, &job.short).await;
            *job_absence_confirmed = rollback.is_ok();
            return Err(with_optional_cleanup_error(error, rollback.err()));
        }
        let ready = await_settled(&prepared.config_dir, &job, cwd)
            .await
            .and_then(|state| {
                if requested_session_id.is_some() {
                    resume_binding::verify(&prepared, &state)?;
                }
                Ok(())
            });
        if let Err(error) = ready {
            let rollback = kill_and_confirm(&endpoint, &job.short).await;
            *job_absence_confirmed = rollback.is_ok();
            return Err(with_optional_cleanup_error(error, rollback.err()));
        }
        let resumed = requested_session_id.is_some();
        connect_launched(
            prepared,
            endpoint,
            job,
            generation,
            resumed,
            skip_existing_transcript,
            true,
            job_absence_confirmed,
        )
        .await
    }
    .await;
    if result.is_err()
        && !*job_absence_confirmed
        && let Some(name) = rollback_name
        && rollback_named_job(&rollback_config, &name).await.is_ok()
    {
        *job_absence_confirmed = true;
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn connect_launched(
    prepared: command::PreparedClaude,
    endpoint: control::Endpoint,
    job: Job,
    generation: &str,
    resumed: bool,
    skip_existing_transcript: bool,
    rollback_on_failure: bool,
    job_absence_confirmed: &mut bool,
) -> io::Result<LaunchedClaude> {
    let state_path = prepared
        .config_dir
        .join("jobs")
        .join(&job.short)
        .join("state.json");
    let protocol = match ClaudeClient::new(
        endpoint,
        job.short.clone(),
        job.session_id.clone(),
        state_path,
        prepared.config_dir.clone(),
        generation.to_owned(),
        skip_existing_transcript,
    )
    .await
    {
        Ok(protocol) => protocol,
        Err(error) if rollback_on_failure => {
            let endpoint = control::Endpoint::resolve(&prepared.config_dir);
            let rollback = match endpoint {
                Ok(endpoint) => kill_and_confirm(&endpoint, &job.short).await,
                Err(error) => Err(error),
            };
            *job_absence_confirmed = rollback.is_ok();
            return Err(with_optional_cleanup_error(error, rollback.err()));
        }
        Err(error) => return Err(error),
    };
    Ok(LaunchedClaude {
        protocol,
        session_id: job.session_id,
        resumed,
        tui_command: vec![prepared.executable, "attach".into(), job.short],
        environment: prepared.launch_environment,
        // Agent View persists the original --settings path in its respawn
        // metadata. The owner-scoped file must therefore outlive individual
        // processes so a stopped Actor or Analyst can resume the same session.
        cleanup_paths: Vec::new(),
    })
}

fn nonempty_detail<'a>(preferred: &'a str, fallback: &'a str) -> &'a str {
    if preferred.trim().is_empty() {
        fallback.trim()
    } else {
        preferred.trim()
    }
}

fn with_cleanup_error(primary: io::Error, cleanup: io::Error) -> io::Error {
    io::Error::new(
        primary.kind(),
        resume_failure::CleanupFailure { primary, cleanup },
    )
}

fn with_optional_cleanup_error(primary: io::Error, cleanup: Option<io::Error>) -> io::Error {
    match cleanup {
        Some(cleanup) => with_cleanup_error(primary, cleanup),
        None => primary,
    }
}
