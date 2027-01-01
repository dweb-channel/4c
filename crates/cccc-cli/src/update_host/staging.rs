//! Release installer download, phase execution, staging, and candidate self-check.

use super::*;

pub(super) type PrepareFailure = (Option<Transaction>, UpdateRejection);

/// Fetch the target release's installer, have it stage the release, and check
/// the staged program. Nothing running is stopped and nothing is replaced.
pub(super) async fn prepare(
    context: &UpdateContext,
    id: &str,
    version: &str,
    mode: UpdateMode,
) -> Result<Prepared, PrepareFailure> {
    let install_dir = context
        .release_dir()
        .map_err(|error| (None, rejection("update_unavailable", format!("{error:#}"))))?
        .to_path_buf();
    let source = Source::Release {
        install_dir: install_dir.clone(),
    };
    let transaction = Transaction::create(&context.home, id, source.clone()).map_err(|error| {
        (
            None,
            rejection(
                "update_prepare_failed",
                format!("could not create the update directory: {error}"),
            ),
        )
    })?;
    let fail = |code: &str, message: String| (Some(transaction.clone()), rejection(code, message));
    let installer = download_installer(version).await.map_err(|error| {
        fail(
            "update_download_failed",
            format!("could not download the CCCC {version} installer: {error:#}"),
        )
    })?;
    // Read, never run, before it is accepted: an installer that predates
    // phases would ignore them and install everything in one go.
    check_installer(&installer, version).map_err(|error| {
        fail(
            "update_candidate_rejected",
            format!("CCCC {version} cannot be installed this way: {error:#}"),
        )
    })?;
    write_installer(&transaction.script(), &installer).map_err(|error| {
        fail(
            "update_prepare_failed",
            format!("could not keep the CCCC {version} installer: {error:#}"),
        )
    })?;
    let run = run_phase(
        context,
        &transaction,
        "prepare",
        Some(version),
        PREPARE_TIMEOUT,
    )
    .await
    .map_err(|error| {
        fail(
            "update_prepare_failed",
            format!("the CCCC installer could not prepare {version}: {error:#}"),
        )
    })?;
    let staged = install_dir.join(format!("{PROGRAM}.cccc-install.{}", transaction.id));
    match run.value("CCCC_INSTALL_STAGED").filter(|_| run.success) {
        Some(reported) if Path::new(reported) == staged => {}
        Some(reported) => {
            return Err(fail(
                "update_prepare_failed",
                format!(
                    "the CCCC installer staged {reported} instead of {}",
                    staged.display()
                ),
            ));
        }
        None => {
            return Err(fail(
                "update_prepare_failed",
                format!(
                    "the CCCC installer could not prepare {version}: {}",
                    run.failure_summary()
                ),
            ));
        }
    }
    let check = self_check(&staged).await.map_err(|error| {
        fail(
            "update_candidate_rejected",
            format!("CCCC {version} did not pass its self-check: {error:#}"),
        )
    })?;
    if check.version != version {
        return Err(fail(
            "update_candidate_rejected",
            format!(
                "the staged program reports version {} instead of {version}",
                check.version
            ),
        ));
    }
    if !check.relay_schemas.contains(&RELAY_SCHEMA)
        || !check
            .capabilities
            .intent_schemas
            .contains(&attended_update::INTENT_SCHEMA)
    {
        return Err(fail(
            "update_candidate_rejected",
            format!("CCCC {version} cannot finish an update started by this version"),
        ));
    }
    // Whether this release can take the agents over is known only now, from
    // what it declares; the daemon decides again when it is asked to stop.
    if mode == UpdateMode::Keep {
        let mut decision =
            cccc_daemon::session_owner::preservation_check(&context.home, &check.capabilities)
                .await;
        if !decision.allowed {
            name_refusals(&context.home, &mut decision);
            return Err(fail("keep_refused", keep_refused(&decision)));
        }
    }
    Ok(Prepared {
        transaction: transaction.clone(),
        version: version.into(),
        mode,
        target: BuildIdentity {
            version: check.version,
            source_id: check.build.source_id,
        },
        capabilities: check.capabilities,
        source,
    })
}

/// Check the local program at the path this host was started from: it must
/// still be the file the check offered, answer its self-check as that build,
/// and be able to finish a restart this version starts. Nothing is downloaded,
/// installed or stopped; same and older versions are allowed.
pub(super) async fn prepare_local(
    context: &UpdateContext,
    launch: &LaunchProgram,
    id: &str,
    token: &str,
    source_id: &str,
    mode: UpdateMode,
) -> Result<Prepared, PrepareFailure> {
    let program = &launch.path;
    let changed = || {
        (
            None,
            rejection(
                "local_changed",
                format!(
                    "{} changed after it was checked; check again",
                    program.display()
                ),
            ),
        )
    };
    let identity = FileIdentity::read(program).map_err(|error| {
        (
            None,
            rejection(
                "local_changed",
                format!("could not read {}: {error}", program.display()),
            ),
        )
    })?;
    let matches_offer = if identity == launch.identity {
        launch.current_transaction(token) == Some(id)
    } else {
        identity.token().ok().as_deref() == Some(token)
    };
    if !matches_offer {
        return Err(changed());
    }
    let check = self_check(program).await.map_err(|error| {
        (
            None,
            rejection(
                "local_candidate_rejected",
                format!("the program did not pass its self-check: {error:#}"),
            ),
        )
    })?;
    // What answered must be the file that was checked, not one a build wrote since.
    if FileIdentity::read(program).ok().as_ref() != Some(&identity)
        || check.build.source_id != source_id
    {
        return Err(changed());
    }
    if !check.accepts_local_restart() {
        return Err((
            None,
            rejection(
                "local_candidate_rejected",
                "the program cannot finish a restart started by this version",
            ),
        ));
    }
    // A first look while CCCC still serves; the daemon decides again when it
    // is asked to stop.
    if mode == UpdateMode::Keep {
        let mut decision =
            cccc_daemon::session_owner::preservation_check(&context.home, &check.capabilities)
                .await;
        if !decision.allowed {
            name_refusals(&context.home, &mut decision);
            return Err((None, rejection("keep_refused", keep_refused(&decision))));
        }
    }
    let source = Source::Local {
        program: program.clone(),
        file_identity: identity,
    };
    let transaction = Transaction::create(&context.home, id, source.clone()).map_err(|error| {
        (
            None,
            rejection(
                "update_prepare_failed",
                format!("could not create the update directory: {error}"),
            ),
        )
    })?;
    Ok(Prepared {
        transaction,
        version: check.version.clone(),
        mode,
        target: BuildIdentity {
            version: check.version,
            source_id: check.build.source_id,
        },
        capabilities: check.capabilities,
        source,
    })
}

/// Release the install lock and the staged files of an update that was not
/// applied, then remove its directory. Only this transaction's own abort result
/// lets the directory go; otherwise its state and installer stay, so the
/// cleanup can be finished later. Without its installer nothing has run.
pub(super) async fn undo(context: &UpdateContext, transaction: &Transaction) -> Result<()> {
    if transaction.script().is_file() {
        let run = run_phase(context, transaction, "abort", None, PHASE_TIMEOUT).await?;
        if !run.aborted(transaction) {
            bail!("{}", run.problem());
        }
    }
    transaction.remove();
    Ok(())
}

/// The target release's own installer, so its phases match what it stages.
async fn download_installer(version: &str) -> Result<Vec<u8>> {
    let repository =
        std::env::var("CCCC_GITHUB_REPOSITORY").unwrap_or_else(|_| "dweb-channel/4c".into());
    if repository.split('/').count() != 2
        || repository.split('/').any(str::is_empty)
        || repository.bytes().any(|byte| {
            !(byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/'))
        })
    {
        bail!("CCCC_GITHUB_REPOSITORY must use the owner/repository form");
    }
    let configured = std::env::var("CCCC_RELEASE_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let base = configured
        .clone()
        .unwrap_or_else(|| format!("https://github.com/{repository}/releases"));
    let prefix = std::env::var("CCCC_RELEASE_TAG_PREFIX").unwrap_or_else(|_| "v".into());
    let url = reqwest::Url::parse(&format!(
        "{}/download/{prefix}{version}/install.sh",
        base.trim_end_matches('/')
    ))
    .context("invalid release download URL")?;
    // Like the installer itself: official downloads stay on GitHub over HTTPS;
    // an explicitly configured release location is trusted as given.
    let policy = if configured.is_some() {
        reqwest::redirect::Policy::limited(10)
    } else {
        reqwest::redirect::Policy::custom(|attempt| {
            let allowed = attempt.url().scheme() == "https"
                && attempt.url().host_str().is_some_and(|host| {
                    host == "github.com" || host.ends_with(".githubusercontent.com")
                });
            if !allowed {
                attempt.error("release asset redirected outside GitHub HTTPS")
            } else if attempt.previous().len() >= 10 {
                attempt.stop()
            } else {
                attempt.follow()
            }
        })
    };
    if configured.is_none() && url.scheme() != "https" {
        bail!("release downloads must use HTTPS");
    }
    let client = reqwest::Client::builder()
        .timeout(DOWNLOAD_TIMEOUT)
        .redirect(policy)
        .build()?;
    let mut response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, "cccc-standalone-updater")
        .send()
        .await?
        .error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > INSTALLER_MAX_BYTES {
            bail!("the installer is larger than {INSTALLER_MAX_BYTES} bytes");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// A shell installer of exactly this release that implements the phases.
pub(super) fn check_installer(body: &[u8], version: &str) -> Result<()> {
    let text = std::str::from_utf8(body).context("the installer is not UTF-8 text")?;
    if !text.starts_with("#!") {
        bail!("the downloaded file is not a shell installer");
    }
    if !text
        .lines()
        .any(|line| line == format!("DEFAULT_VERSION=\"{version}\""))
    {
        bail!("the downloaded installer does not belong to CCCC {version}");
    }
    if !text.lines().any(|line| line == INSTALLER_PHASE_API) {
        bail!("its installer cannot update a running CCCC in steps; update with `cccc update`");
    }
    Ok(())
}

/// Only a complete installer gets its name: no installer, nothing has run.
pub(super) fn write_installer(destination: &Path, body: &[u8]) -> io::Result<()> {
    let partial = destination.with_extension("sh.part");
    let written =
        write_private_file(&partial, body).and_then(|()| std::fs::rename(&partial, destination));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

#[cfg(unix)]
fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::write(path, bytes)
}

/// One installer phase's outcome. The installer reports its results as
/// `CCCC_INSTALL_*=` lines; a result counts only with the exit status the
/// installer gives it and the value this transaction expects.
pub(super) struct PhaseRun {
    pub(super) success: bool,
    pub(super) stdout: String,
    pub(super) stderr: String,
}

impl PhaseRun {
    pub(super) fn value(&self, key: &str) -> Option<&str> {
        self.stdout
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    pub(super) fn reported(&self, key: &str, expected: &str) -> bool {
        self.value(key) == Some(expected)
    }

    pub(super) fn aborted(&self, transaction: &Transaction) -> bool {
        self.success && self.reported("CCCC_INSTALL_ABORTED", &transaction.id)
    }

    /// Why the phase did not give the expected result.
    pub(super) fn problem(&self) -> String {
        if self.success {
            "the installer did not report the expected result".into()
        } else {
            self.failure_summary()
        }
    }

    pub(super) fn failure_summary(&self) -> String {
        let reason = self
            .stderr
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map(|line| line.trim_start_matches("CCCC installer: ").trim());
        reason.unwrap_or("the installer gave no reason").to_owned()
    }
}

pub(super) async fn run_phase(
    context: &UpdateContext,
    transaction: &Transaction,
    phase: &str,
    version: Option<&str>,
    timeout: Duration,
) -> Result<PhaseRun> {
    let mut command = cccc_runtime::background_command("sh");
    command
        .arg(transaction.script())
        .env("CCCC_INSTALL_PHASE", phase)
        .env("CCCC_INSTALL_TXN", &transaction.dir)
        .env("CCCC_INSTALL_DIR", context.release_dir()?)
        .env("CCCC_HOME", context.home.root())
        .env("CCCC_NO_MODIFY_PATH", "1")
        .env("CCCC_TRUSTED_EXISTING_CLI", &context.executable);
    match version {
        Some(version) => command.env("CCCC_VERSION", version),
        None => command.env_remove("CCCC_VERSION"),
    };
    // The installer runs in its own process group: when it exits, times out or
    // is dropped, nothing it started keeps running, so no later phase races it.
    let output = cccc_runtime::capture_command(&mut command, None, timeout, PHASE_OUTPUT_MAX_BYTES)
        .await
        .with_context(|| format!("the installer did not finish {phase}"))?;
    if output.stdout_truncated || output.stderr_truncated {
        bail!("the installer printed more than {PHASE_OUTPUT_MAX_BYTES} bytes during {phase}");
    }
    Ok(PhaseRun {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Runs `update --self-check` of the program at `program`: a staged release, or
/// the local program at the path a host was started from.
pub(crate) async fn self_check(program: &Path) -> Result<SelfCheck> {
    let mut command = cccc_runtime::background_tokio_command(program);
    command
        .args(["update", "--self-check"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(SELF_CHECK_TIMEOUT, command.output())
        .await
        .map_err(|_| anyhow!("the program did not answer its self-check in time"))?
        .context("could not run the program")?;
    if !output.status.success() {
        bail!("the program cannot check itself ({})", output.status);
    }
    if output.stdout.len() > SELF_CHECK_MAX_BYTES {
        bail!("the program's self-check is too large");
    }
    let check: SelfCheck =
        serde_json::from_slice(&output.stdout).context("unreadable self-check")?;
    if check.schema != SELF_CHECK_SCHEMA {
        bail!("unsupported self-check schema {}", check.schema);
    }
    Ok(check)
}
