use super::{command, control, resume_binding};
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const JOB_READY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a live or freshly woken session may report transient activity
/// before CCCC stops waiting to attach to it.
pub(super) const LIVE_SETTLE_TIMEOUT: Duration = Duration::from_secs(3);
pub(super) const STOP_TIMEOUT: Duration = Duration::from_secs(10);
pub(super) const LIVENESS_FAILURE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub(super) struct Job {
    pub(super) short: String,
    pub(super) session_id: String,
    pub(super) cwd: PathBuf,
    pub(super) cli_version: command::Version,
}

pub(super) async fn find_live_job(
    config_dir: &Path,
    session_id: &str,
) -> io::Result<Option<(control::Endpoint, Job)>> {
    let endpoint = match control::Endpoint::resolve(config_dir) {
        Ok(endpoint) => endpoint,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let jobs = match control::list(&endpoint).await {
        Ok(jobs) => jobs,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::ConnectionAborted
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let jobs = jobs
        .iter()
        .filter(|value| value.get("sessionId").and_then(Value::as_str) == Some(session_id))
        .map(parse_job_required)
        .collect::<io::Result<Vec<_>>>()?;
    match jobs.as_slice() {
        [] => Ok(None),
        [job] => {
            endpoint.validate_credentials()?;
            Ok(Some((endpoint, job.clone())))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Claude Agent View reported duplicate live records for one session",
        )),
    }
}

pub(super) async fn wait_for_job(
    config_dir: &Path,
    short: &str,
) -> io::Result<(control::Endpoint, Job)> {
    let deadline = tokio::time::Instant::now() + JOB_READY_TIMEOUT;
    let mut last_retryable_error;
    loop {
        match control::Endpoint::resolve(config_dir) {
            Ok(endpoint) => match control::list(&endpoint).await {
                Ok(jobs) => {
                    if let Some(job) = jobs
                        .iter()
                        .find(|value| value.get("short").and_then(Value::as_str) == Some(short))
                    {
                        let job = parse_job_required(job)?;
                        match endpoint.validate_credentials() {
                            Ok(()) => return Ok((endpoint, job)),
                            Err(error) if retryable_control_error(&error) => {
                                last_retryable_error = Some(error);
                            }
                            Err(error) => return Err(error),
                        }
                    } else {
                        last_retryable_error = None;
                    }
                }
                Err(error) if retryable_control_error(&error) => {
                    last_retryable_error = Some(error);
                }
                Err(error) => return Err(error),
            },
            Err(error) if retryable_control_error(&error) => {
                last_retryable_error = Some(error);
            }
            Err(error) => return Err(error),
        }
        if tokio::time::Instant::now() >= deadline {
            let suffix = last_retryable_error
                .map(|error| format!(": {error}"))
                .unwrap_or_default();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Claude Agent View session did not become controllable{suffix}"),
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Only a new launch carrying this exact name may use this observation. Resume
/// and adoption can retain another name and must keep their unknown evidence.
pub(super) async fn rollback_named_job(config_dir: &Path, name: &str) -> io::Result<()> {
    let endpoint = control::Endpoint::resolve(config_dir)?;
    let jobs = control::list(&endpoint).await?;
    let mut matching = None;
    for job in jobs {
        let actual_name = job.get("name").ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "job listing omits launch names")
        })?;
        if !actual_name.is_null() && !actual_name.is_string() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid job launch name",
            ));
        }
        if actual_name.as_str() != Some(name) {
            continue;
        }
        let short = job
            .get("short")
            .and_then(Value::as_str)
            .filter(|short| valid_short_id(short))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "named job has no valid short id",
                )
            })?;
        if matching.replace(short.to_owned()).is_some() {
            return Err(io::Error::other("multiple jobs match this launch name"));
        }
    }
    if let Some(short) = matching {
        kill_and_confirm(&endpoint, &short).await?;
    }
    Ok(())
}

pub(super) async fn rollback_started_job(config_dir: &Path, short: &str) -> io::Result<()> {
    let endpoint = control::Endpoint::resolve(config_dir)?;
    let jobs = control::list(&endpoint).await?;
    if jobs
        .iter()
        .any(|value| value.get("short").and_then(Value::as_str) == Some(short))
    {
        kill_and_confirm(&endpoint, short).await?;
    }
    Ok(())
}

pub(super) async fn kill_and_confirm(endpoint: &control::Endpoint, short: &str) -> io::Result<()> {
    confirm_job_removal(endpoint, short)
        .await
        .map_err(unconfirmed_stop)
}

pub(super) fn unconfirmed_stop(error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("Claude Agent View stop unconfirmed; ownership retained: {error}"),
    )
}

async fn confirm_job_removal(endpoint: &control::Endpoint, short: &str) -> io::Result<()> {
    let mut kill_error = None;
    match control::list(endpoint).await {
        Ok(jobs)
            if !jobs
                .iter()
                .any(|value| value.get("short").and_then(Value::as_str) == Some(short)) =>
        {
            return Ok(());
        }
        Ok(_) => {}
        Err(error) if retryable_control_error(&error) => {}
        Err(error) => return Err(error),
    }
    if let Err(error) = control::kill(endpoint, short).await {
        kill_error = Some(error);
    }
    let deadline = tokio::time::Instant::now() + STOP_TIMEOUT;
    let mut last_error: Option<io::Error>;
    // Agent View jobs can outlive their control harness. This adapter owns a
    // job identifier, not a process identity it can verify has exited, so only
    // a successful authoritative listing without that job confirms removal.
    loop {
        match control::list(endpoint).await {
            Ok(jobs)
                if !jobs
                    .iter()
                    .any(|value| value.get("short").and_then(Value::as_str) == Some(short)) =>
            {
                return Ok(());
            }
            Ok(_) => {
                last_error = None;
            }
            Err(error) if retryable_control_error(&error) => {
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
        if tokio::time::Instant::now() >= deadline {
            let observation = last_error
                .map(|error| format!(": {error}"))
                .unwrap_or_default();
            let kill = kill_error
                .map(|error| format!("; kill request also failed: {error}"))
                .unwrap_or_default();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("job removal was not confirmed{observation}{kill}"),
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) fn retryable_control_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::WouldBlock
    )
}

pub(super) fn retryable_liveness_error(error: &io::Error) -> bool {
    retryable_control_error(error)
        || matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::TimedOut | io::ErrorKind::BrokenPipe
        )
}

pub(super) fn sustained_liveness_failure(
    failure: &mut Option<(tokio::time::Instant, String)>,
    now: tokio::time::Instant,
    error: &io::Error,
) -> Option<String> {
    let failure = failure.get_or_insert_with(|| (now, error.to_string()));
    failure.1 = error.to_string();
    (now.duration_since(failure.0) >= LIVENESS_FAILURE_TIMEOUT).then(|| failure.1.clone())
}

pub(super) fn observe_live_job(
    jobs: io::Result<Vec<Value>>,
    short: &str,
    session_id: &str,
) -> io::Result<bool> {
    let jobs = jobs?;
    let matching = jobs
        .iter()
        .filter(|value| {
            value.get("short").and_then(Value::as_str) == Some(short)
                && value.get("sessionId").and_then(Value::as_str) == Some(session_id)
        })
        .collect::<Vec<_>>();
    let [value] = matching.as_slice() else {
        return Err(io::Error::new(
            if matching.is_empty() {
                io::ErrorKind::NotFound
            } else {
                io::ErrorKind::InvalidData
            },
            if matching.is_empty() {
                "Claude Agent View temporarily does not report the managed session"
            } else {
                "Claude Agent View reported duplicate managed-session records"
            },
        ));
    };
    let job = parse_job_required(value)?;
    validate_worker_version(&job)?;
    Ok(!matches!(
        value.get("tempo").and_then(Value::as_str),
        None | Some("idle" | "blocked")
    ))
}

fn parse_job(value: &Value) -> Option<Job> {
    let short = value.get("short")?.as_str()?.trim();
    let session_id = value.get("sessionId")?.as_str()?.trim();
    let cwd = value.get("cwd")?.as_str()?.trim();
    let cli_version = command::parse_version(value.get("cliVersion")?.as_str()?)?;
    valid_short_id(short)
        .then_some(())
        .and_then(|_| validate_session_id(session_id).ok())?;
    (!cwd.is_empty()).then(|| Job {
        short: short.to_owned(),
        session_id: session_id.to_owned(),
        cwd: PathBuf::from(cwd),
        cli_version,
    })
}

pub(super) fn parse_job_required(value: &Value) -> io::Result<Job> {
    parse_job(value).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Claude Agent View returned an invalid managed-session record",
        )
    })
}

pub(super) fn validate_worker_version(job: &Job) -> io::Result<()> {
    // Agent View upgrades its supervisor independently of surviving workers,
    // and can migrate idle sessions to a new worker without changing identity.
    // Validate support, not equality with the launcher or a previous worker.
    if job.cli_version >= command::MIN_VERSION {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "Claude Agent View worker version {}.{}.{} is unsupported; the managed session requires {}.{}.{} or newer",
            job.cli_version.0,
            job.cli_version.1,
            job.cli_version.2,
            command::MIN_VERSION.0,
            command::MIN_VERSION.1,
            command::MIN_VERSION.2,
        ),
    ))
}

/// Whether a managed session can accept CCCC as its driver right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quiescence {
    /// The worker is at its prompt: safe to attach and send input.
    Settled,
    /// A turn is running.
    Busy,
}

/// Only `tempo` is trusted. Agent View's `inFlight` and `outcome` bookkeeping
/// is not a reliable signal for attachability: `queued` stays incremented after
/// input delivered mid-turn has already been answered, `tasks` counts background
/// monitors and shells that never stop the prompt from accepting input, and
/// `outcome` survives `--resume`. Gating on them locked sessions out forever.
fn classify_quiescence(state: &Value) -> Quiescence {
    match state.get("tempo").and_then(Value::as_str) {
        Some("idle" | "blocked") => Quiescence::Settled,
        _ => Quiescence::Busy,
    }
}

fn unsettled_error(short: &str, state: &Value) -> io::Error {
    let field = |pointer: &str| {
        state
            .pointer(pointer)
            .map(|value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .unwrap_or_else(|| "?".into())
    };
    io::Error::new(
        io::ErrorKind::WouldBlock,
        format!(
            "Claude Agent View session {short} is still running a turn (tempo={}, tasks={}, queued={}); retry once it settles, or stop it with `claude stop {short}`",
            field("/tempo"),
            field("/inFlight/tasks"),
            field("/inFlight/queued"),
        ),
    )
}

/// Wait briefly for the session to be at its prompt. For a live worker this
/// absorbs the tail of a finishing turn; for a freshly woken one it covers the
/// window between the job appearing in `list` and Agent View rewriting state.
pub(super) async fn await_settled(
    config_dir: &Path,
    job: &Job,
    expected_cwd: &Path,
) -> io::Result<Value> {
    let deadline = tokio::time::Instant::now() + LIVE_SETTLE_TIMEOUT;
    loop {
        let state = read_job_state(config_dir, job, expected_cwd)?;
        if classify_quiescence(&state) == Quiescence::Settled {
            return Ok(state);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(unsettled_error(&job.short, &state));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn read_job_state(config_dir: &Path, job: &Job, expected_cwd: &Path) -> io::Result<Value> {
    let state_path = config_dir.join("jobs").join(&job.short).join("state.json");
    let state = resume_binding::read_state(&state_path)?;
    if state.get("sessionId").and_then(Value::as_str) != Some(job.session_id.as_str())
        || state.get("daemonShort").and_then(Value::as_str) != Some(job.short.as_str())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Claude Agent View state identity does not match the control record",
        ));
    }
    let observed_cwd = job.cwd.canonicalize()?;
    if observed_cwd != expected_cwd.canonicalize()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Claude Agent View session is bound to a different working directory",
        ));
    }
    Ok(state)
}

pub(super) fn parse_short_id(text: &str) -> Option<String> {
    text.split(|character: char| !character.is_ascii_hexdigit())
        .find(|value| valid_short_id(value))
        .map(|value| value.to_ascii_lowercase())
}

pub(super) fn valid_short_id(value: &str) -> bool {
    value.len() == 8 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn validate_session_id(value: &str) -> io::Result<()> {
    uuid::Uuid::parse_str(value)
        .map(|_| ())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid Claude session id"))
}
