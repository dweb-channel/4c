//! Arming, applying, stopping kept agents, writing relay state, and exec handoff.

use super::*;

/// Publish the startup intent right before the stop request. Until it is
/// withdrawn, only this update's relay may start a daemon for this home. The
/// relay starts whatever is at the launch path, so that must still be
/// the file that was checked.
pub(crate) fn arm(context: &UpdateContext, prepared: &Prepared) -> Result<()> {
    if let Source::Local {
        program,
        file_identity,
    } = &prepared.source
    {
        let now = FileIdentity::read(program)
            .with_context(|| format!("could not read {}", program.display()))?;
        if &now != file_identity {
            bail!(
                "{} changed after it was checked; check again",
                program.display()
            );
        }
    }
    let intent = attended_update::Intent::new(
        &context.home,
        &prepared.transaction.id,
        prepared.target.clone(),
        prepared.source.clone(),
    )?;
    attended_update::arm(&context.home, &intent)?;
    Ok(())
}

#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", test)),
    allow(dead_code)
)]
pub(crate) enum ApplyOutcome {
    /// The new files are in place.
    Applied,
    /// The installer restored the previous files, or never replaced them.
    Restored { reason: String },
    /// The files may be neither; only offline recovery can tell.
    Unknown { reason: String },
}

/// Replace the files while holding the stopped daemon's lock.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", test)),
    allow(dead_code)
)]
pub(crate) async fn apply(
    context: &UpdateContext,
    prepared: &Prepared,
    _daemon_lock: &std::fs::File,
) -> ApplyOutcome {
    let transaction = &prepared.transaction;
    match run_phase(context, transaction, "apply", None, PHASE_TIMEOUT).await {
        Ok(run) if run.success && run.reported("CCCC_INSTALL_APPLIED", &prepared.version) => {
            ApplyOutcome::Applied
        }
        Ok(run) if !run.success && run.reported("CCCC_INSTALL_ROLLED_BACK", &transaction.id) => {
            ApplyOutcome::Restored {
                reason: run.failure_summary(),
            }
        }
        // Refused before it started, or its outcome is unknown: undo explicitly.
        Ok(run) => abort_after_failed_apply(context, transaction, run.problem()).await,
        Err(error) => abort_after_failed_apply(context, transaction, format!("{error:#}")).await,
    }
}

#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", test)),
    allow(dead_code)
)]
async fn abort_after_failed_apply(
    context: &UpdateContext,
    transaction: &Transaction,
    reason: String,
) -> ApplyOutcome {
    match run_phase(context, transaction, "abort", None, PHASE_TIMEOUT).await {
        Ok(run) if run.aborted(transaction) => ApplyOutcome::Restored { reason },
        Ok(run) => ApplyOutcome::Unknown {
            reason: format!("{reason}; restoring failed: {}", run.problem()),
        },
        Err(error) => ApplyOutcome::Unknown {
            reason: format!("{reason}; restoring failed: {error:#}"),
        },
    }
}

/// Release the install lock and the staged files without touching the daemon.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", test)),
    allow(dead_code)
)]
pub(crate) async fn abort_unapplied(context: &UpdateContext, prepared: &Prepared) -> Result<()> {
    let run = run_phase(context, &prepared.transaction, "abort", None, PHASE_TIMEOUT).await?;
    if !run.aborted(&prepared.transaction) {
        bail!("{}", run.problem());
    }
    Ok(())
}

#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", test)),
    allow(dead_code)
)]
pub(crate) fn write_relay(
    context: &UpdateContext,
    prepared: &Prepared,
    outcome: RelayOutcome,
    stopped: Option<ShutdownReport>,
) -> Result<()> {
    let record = RelayRecord {
        schema: RELAY_SCHEMA,
        transaction: prepared.transaction.id.clone(),
        from_version: crate::PRODUCT_VERSION.into(),
        to_version: prepared.version.clone(),
        source_id: prepared.target.source_id.clone(),
        mode: prepared.mode.as_str().into(),
        source: prepared.source.clone(),
        launch: context.launch.clone(),
        outcome,
        stopped: relay_receipt(stopped, &prepared.capabilities.owner_contracts)?,
    };
    cccc_core::fs::write_secret_json(&prepared.transaction.relay_path(), &record)?;
    Ok(())
}

/// The stop receipt a relay carries, in a version the program it starts reads. A program
/// that reads only version 1, such as an earlier build chosen for a local restart, gets the
/// receipt without the Group terminals the stop ended; one that would lose a kept or
/// unconfirmed Group terminal that way is refused.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", test)),
    allow(dead_code)
)]
pub(super) fn relay_receipt(
    stopped: Option<ShutdownReport>,
    owner_contracts: &[u32],
) -> Result<Option<ShutdownReport>> {
    let Some(report) = stopped else {
        return Ok(None);
    };
    if cccc_daemon::session_owner::reads_group_terminal_receipts(owner_contracts) {
        return Ok(Some(report));
    }
    report.for_version_1_reader().map(Some).ok_or_else(|| {
        anyhow::anyhow!(
            "the program this update starts cannot read the kept or unconfirmed Group terminals in the stop receipt"
        )
    })
}

/// A handed-over update on its way out of the host: `main` carries it out
/// once every other part of the host has stopped.
pub(crate) struct Handoff {
    pub context: UpdateContext,
    pub prepared: Prepared,
    /// What the relay record says, for the terminal's last line.
    pub outcome: RelayOutcome,
    pub relay: Relay,
}

impl Handoff {
    /// What starts next, as the terminal interface closes for it.
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
    pub(crate) fn announcement(&self) -> String {
        match &self.outcome {
            RelayOutcome::Applied | RelayOutcome::LocalReady => {
                format!("Starting CCCC {}...", self.prepared.version)
            }
            RelayOutcome::Abandoned { stage, reason } => format!(
                "CCCC was not updated to {} ({stage}: {reason}); starting CCCC {} again...",
                self.prepared.version,
                crate::PRODUCT_VERSION
            ),
        }
    }
}

/// Replace this process with the installed program, which resumes from the
/// transaction's record. The daemon lock closes on exec; the startup intent
/// keeps ordinary starts out until the new daemon holds the lock again.
pub(crate) struct Relay {
    pub program: PathBuf,
    pub transaction: Transaction,
    pub daemon_lock: Option<std::fs::File>,
}

#[cfg(unix)]
pub(crate) fn exec(relay: &Relay) -> io::Error {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    cccc_runtime::background_command(&relay.program)
        .arg("update")
        .arg("--resume")
        .arg(&relay.transaction.dir)
        .exec()
}

/// Carry out a relay. Returns only when exec fails and the previous program
/// could not be restored and started either.
#[cfg(unix)]
pub(crate) async fn relay(context: &UpdateContext, prepared: Prepared, relay: Relay) -> Result<()> {
    let error = exec(&relay);
    let record = prepared.transaction.read_relay()?;
    if record.outcome == RelayOutcome::LocalReady {
        bail!(
            "could not start the local CCCC build ({error}); recover with `{}`",
            recovery_command(&context.home)
        );
    }
    if record.outcome == RelayOutcome::Applied {
        // Still the old image, holding the daemon lock: put the old files back.
        let reason = format!("could not start the new program: {error}");
        // The lock lives in `relay` until this function returns.
        relay
            .daemon_lock
            .as_ref()
            .context("the daemon lock was released before exec")?;
        match abort_after_failed_apply(context, &prepared.transaction, reason.clone()).await {
            ApplyOutcome::Restored { .. } => {
                attended_update::disarm(&context.home, &prepared.transaction.id)?;
                write_relay(
                    context,
                    &prepared,
                    RelayOutcome::Abandoned {
                        stage: "exec".into(),
                        reason,
                    },
                    None,
                )?;
                let retry = exec(&relay);
                bail!("could not start CCCC again after restoring it: {retry}");
            }
            ApplyOutcome::Applied | ApplyOutcome::Unknown { .. } => {}
        }
        bail!(
            "could not start the updated CCCC ({error}); recover with `{}`",
            recovery_command(&context.home)
        );
    }
    bail!("could not start CCCC again after the update was abandoned: {error}")
}

pub(crate) fn recovery_command(home: &HomeLayout) -> String {
    match attended_update::active(home) {
        Ok(Some(intent)) => intent.recovery_command(),
        _ => "cccc".into(),
    }
}

/// Why agents cannot keep running, in CCCC's own words, one reason each.
pub(crate) fn keep_refused(decision: &KeepDecision) -> String {
    let reasons = decision
        .refusals
        .iter()
        .map(refusal_text)
        .collect::<Vec<_>>();
    format!("agents cannot keep running: {}", reasons.join(" "))
}

/// One reason, led by the agent it is about when it is about one.
pub(crate) fn refusal_text(refusal: &KeepRefusal) -> String {
    match refusal.display_name.as_ref().or(refusal.actor_id.as_ref()) {
        Some(name) => format!("{name}: {}", refusal.message),
        None => refusal.message.clone(),
    }
}

/// How the daemon answered a stop that keeps agents.
pub(crate) enum KeepingStop {
    /// It may be stopping; the receipt for this request decides what happened.
    Requested(String),
    /// It refused before choosing to stop, and stopped nothing. `withdrawn`
    /// says whether the update's intent was lifted; if not, only recovery may
    /// finish it, and it needs the update's record.
    Refused { reason: String, withdrawn: bool },
}

/// Ask the daemon to stop and keep every agent running, after it checks each
/// one again. Only a refusal it states before choosing to stop withdraws the
/// update's intent; any other answer may have stopped it.
pub(crate) async fn request_keeping_stop(
    client: &cccc_client::DaemonClient,
    home: &HomeLayout,
    prepared: &Prepared,
) -> KeepingStop {
    use cccc_client::attended_update::PreservationStopReply;
    let request_id = uuid::Uuid::new_v4().to_string();
    let reply = client
        .request_preserving_shutdown(
            std::process::id(),
            &request_id,
            &prepared.transaction.id,
            &prepared.candidate(),
        )
        .await;
    match reply {
        Ok(PreservationStopReply::Refused(mut decision)) => {
            name_refusals(home, &mut decision);
            let reason = keep_refused(&decision);
            match attended_update::disarm(home, &prepared.transaction.id) {
                Ok(()) => KeepingStop::Refused {
                    reason,
                    withdrawn: true,
                },
                // Nothing stopped, but only recovery may lift the intent now.
                Err(error) => KeepingStop::Refused {
                    reason: format!(
                        "{reason} Its update intent could not be withdrawn ({error}); after stopping CCCC, run `{}`.",
                        recovery_command(home)
                    ),
                    withdrawn: false,
                },
            }
        }
        Ok(PreservationStopReply::Requested { .. }) => KeepingStop::Requested(request_id),
        Err(error) => {
            cccc_runtime::diagnostic(format_args!(
                "[cccc] The daemon gave no clear answer to keeping agents running ({error}); waiting for its stop"
            ));
            KeepingStop::Requested(request_id)
        }
    }
}

/// Write this home's latest attended update result. Paths are fixed.
pub(crate) fn record_result(
    home: &HomeLayout,
    record: &RelayRecord,
    result: &str,
    agents: UpdateAgents,
) {
    let (stage, reason) = match &record.outcome {
        RelayOutcome::Applied | RelayOutcome::LocalReady => (None, None),
        RelayOutcome::Abandoned { stage, reason } => (Some(stage.clone()), Some(reason.clone())),
    };
    let (source, token) = result_source(&record.source);
    write_last(
        home,
        LastResult {
            transaction: record.transaction.clone(),
            from_version: Some(record.from_version.clone()),
            to_version: record.to_version.clone(),
            mode: Some(record.mode.clone()),
            result: result.into(),
            stage,
            reason,
            agents,
            finished_at: cccc_contracts::utc_now(),
            source,
            token,
            source_id: Some(record.source_id.clone()),
        },
    );
}

/// The Web closed for an update that then could not start; nothing stopped.
/// `stage` names the step that refused it.
pub(crate) fn record_not_started(
    context: &UpdateContext,
    prepared: &Prepared,
    stage: &str,
    reason: &str,
) {
    let (source, token) = result_source(&prepared.source);
    write_last(
        &context.home,
        LastResult {
            transaction: prepared.transaction.id.clone(),
            from_version: Some(crate::PRODUCT_VERSION.into()),
            to_version: prepared.version.clone(),
            mode: Some(prepared.mode.as_str().into()),
            result: "not_started".into(),
            stage: Some(stage.into()),
            reason: Some(reason.into()),
            agents: agents_not_observed(),
            finished_at: cccc_contracts::utc_now(),
            source,
            token,
            source_id: Some(prepared.target.source_id.clone()),
        },
    );
}

pub(super) fn write_last(home: &HomeLayout, last: LastResult) {
    if let Err(error) =
        cccc_core::fs::write_secret_json(&home.root().join("update/last.json"), &last)
    {
        cccc_runtime::diagnostic(format_args!("could not record the update result: {error}"));
    }
}
