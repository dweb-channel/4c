//! Attended update `--resume`, offline recovery, cleanup, and child reaping.

use super::*;

/// What `--resume` hands the host: the transaction to confirm once the daemon
/// is ready and the Web listens on the new program.
pub(crate) struct Resumed {
    pub transaction: Transaction,
    pub record: RelayRecord,
}

/// `cccc update --resume`: start the host again from the recorded launch.
pub(crate) async fn resume(home: HomeLayout, dir: PathBuf) -> Result<crate::web_host::LaunchExit> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    reap_inherited_children();
    let transaction = Transaction::open(&home, &dir)?;
    let record = transaction.read_relay()?;
    let launch = record.launch.clone();
    let terminal = {
        use std::io::IsTerminal;
        launch.terminal && std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
    };
    let web_mode = launch.web_mode()?;
    match &record.outcome {
        RelayOutcome::Applied | RelayOutcome::LocalReady => {
            crate::web_host::launch_resumed(
                home,
                launch.host,
                launch.port,
                web_mode,
                terminal,
                Resumed {
                    transaction,
                    record,
                },
            )
            .await
        }
        RelayOutcome::Abandoned { stage, reason } => {
            cccc_runtime::diagnostic(format_args!(
                "[cccc] CCCC was not updated to {} ({stage}: {reason}); starting CCCC {} again",
                record.to_version, record.from_version
            ));
            record_result(&home, &record, "abandoned", agents_not_observed());
            transaction.remove();
            let result = crate::host_state::UpdateResult {
                transaction: transaction.id.clone(),
                failed: true,
                message: format!(
                    "CCCC {} started again: it was not updated to {} ({stage}: {reason}).",
                    record.from_version, record.to_version
                ),
            };
            crate::web_host::launch_after_abandoned(
                home,
                launch.host,
                launch.port,
                web_mode,
                terminal,
                result,
            )
            .await
        }
    }
}

/// `cccc update --recover`: finish an interrupted update from what its
/// installer reports. While the previous program is kept, the update is undone.
/// Once the installer reports it gone, the installed version the user confirmed
/// is kept, after it proves to be that build. An update that never reserved
/// this home's startup replaced nothing, so only its files are cleaned up. A
/// local restart replaced nothing either, so it is given up.
pub(crate) async fn recover(home: &HomeLayout, dir: &Path) -> Result<()> {
    // The intent first: when it cannot be used, its error says how to get out,
    // even if the transaction directory is gone.
    let active = attended_update::active(home)?;
    let transaction = Transaction::open(home, dir)?;
    let Some(intent) = active.filter(|intent| intent.transaction_id == transaction.id) else {
        return clean_up(home, &transaction).await;
    };
    let Some(install_dir) = intent.source.release_dir() else {
        return recover_local(home, &transaction, &intent);
    };
    let context = UpdateContext::for_installation(home, install_dir.to_path_buf());
    // Proves that the update host has exited and that no daemon runs for this
    // home while files are restored or kept.
    let _daemon_lock = attended_update::claim_stopped(home, &transaction.id)?;
    if !transaction.script().is_file() {
        bail!(
            "update {} is damaged: its installer {} is missing, so what it changed cannot be told; nothing was changed. \
             After checking {} by hand, remove {} to start CCCC again",
            transaction.id,
            transaction.script().display(),
            install_dir.display(),
            home.root().join("update/active.json").display()
        );
    }
    let target = &intent.target;
    let run = run_phase(&context, &transaction, "abort", None, PHASE_TIMEOUT).await?;
    if run.aborted(&transaction) {
        attended_update::disarm(home, &transaction.id)?;
        record_recovered(home, &transaction, target, &intent.source, "undone");
        transaction.remove();
        println!(
            "The interrupted update was undone; the previous CCCC is in place. Start CCCC again with `cccc`."
        );
        return Ok(());
    }
    if run.success || !run.reported("CCCC_INSTALL_COMMITTED", &target.version) {
        bail!(
            "could not undo update {}: {}; it still holds this CCCC home, and this command can be run again",
            transaction.id,
            run.problem()
        );
    }
    // The previous program is gone. Keep the version the user confirmed, once
    // the installed program proves to be the build this update installed.
    let check = self_check(&context.executable).await.with_context(|| {
        format!(
            "update {} cannot be undone, and the installed program did not pass its self-check; nothing was changed",
            transaction.id
        )
    })?;
    if check.version != target.version || check.build.source_id != target.source_id {
        bail!(
            "update {} cannot be undone, and the installed program is not the CCCC {} it installed; nothing was changed",
            transaction.id,
            target.version
        );
    }
    let run = run_phase(&context, &transaction, "confirm", None, PHASE_TIMEOUT).await?;
    if !(run.success && run.reported("CCCC_INSTALL_CONFIRMED", &target.version)) {
        bail!(
            "could not finish update {}: {}; this command can be run again",
            transaction.id,
            run.problem()
        );
    }
    attended_update::disarm(home, &transaction.id)?;
    record_recovered(home, &transaction, target, &intent.source, "kept");
    transaction.remove();
    println!(
        "The update had already replaced the previous program, so CCCC {} stays installed. CCCC is not running; start it with `cccc`.",
        target.version
    );
    Ok(())
}

/// A local restart changed no files, so nothing is undone:
/// once its host has exited, ordinary starts may resume, and they start
/// whatever is at the program's path now.
fn recover_local(
    home: &HomeLayout,
    transaction: &Transaction,
    intent: &attended_update::Intent,
) -> Result<()> {
    // Proves that the host has exited and that no daemon runs for this home.
    let _daemon_lock = attended_update::claim_stopped(home, &transaction.id)?;
    finish_local_recovery(home, transaction, intent)?;
    println!(
        "The interrupted restart was given up; CCCC changed no files. CCCC is not running; start it with `cccc`."
    );
    Ok(())
}

/// A normal invocation can finish an interrupted Local restart. The active
/// intent remains authoritative until the previous host and the daemon lock
/// both allow recovery.
pub(crate) fn recover_local_before_start(
    home: &HomeLayout,
) -> Result<Option<crate::host_state::UpdateResult>> {
    let Some(intent) = attended_update::active(home)? else {
        return Ok(None);
    };
    if !matches!(&intent.source, Source::Local { .. }) || !intent.holder.has_exited() {
        return Ok(None);
    }
    let _daemon_lock = match attended_update::claim_stopped(home, &intent.transaction_id) {
        Ok(lock) => lock,
        Err(error) => {
            // Another startup may have finished this Local recovery first.
            if attended_update::active(home)?.is_none() {
                return Ok(None);
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Err(error).context(
                    "Another CCCC process holds this home's daemon lock. Retry after it finishes. Run `cccc daemon status` if the lock stays busy",
                );
            }
            return Err(error.into());
        }
    };
    let transaction = Transaction::open(home, &intent.transaction_dir)?;
    finish_local_recovery(home, &transaction, &intent)?;
    let message = format!(
        "The restart to CCCC {} did not complete and was abandoned. Starting CCCC {} from the program you launched.",
        intent.target.version,
        crate::PRODUCT_VERSION,
    );
    cccc_runtime::diagnostic(format_args!("[cccc] {message}"));
    Ok(Some(crate::host_state::UpdateResult {
        transaction: transaction.id,
        failed: true,
        message,
    }))
}

pub(super) fn finish_local_recovery(
    home: &HomeLayout,
    transaction: &Transaction,
    intent: &attended_update::Intent,
) -> Result<()> {
    attended_update::disarm(home, &transaction.id)?;
    record_recovered(
        home,
        transaction,
        &intent.target,
        &intent.source,
        "abandoned",
    );
    transaction.remove();
    Ok(())
}

/// Release what an update that never reserved this home's startup still
/// holds: its staged files and the install lock. Nothing was replaced. Only
/// the CCCC that created it, or anyone once that CCCC has exited, may do so:
/// otherwise this could undo files a running preparation is still writing.
pub(super) async fn clean_up(home: &HomeLayout, transaction: &Transaction) -> Result<()> {
    let record = transaction.record().with_context(|| {
        format!(
            "update {} cannot be cleaned up without its record; after checking the CCCC installation for its files, remove {} by hand",
            transaction.id,
            transaction.dir.display()
        )
    })?;
    if record.creator != NativeHost::capture(std::process::id())? && !record.creator.has_exited() {
        bail!(
            "update {} belongs to CCCC process {}, whose exit is not confirmed; stop that CCCC, then run this command again",
            transaction.id,
            record.creator.pid
        );
    }
    // A local restart staged nothing.
    if matches!(record.source, Source::Local { .. }) {
        transaction.remove();
        println!("The unfinished restart was cleaned up; nothing was changed.");
        return Ok(());
    }
    if !transaction.script().is_file() {
        transaction.remove();
        println!("The unfinished update was cleaned up; the installed CCCC was not changed.");
        return Ok(());
    }
    let kept = || {
        format!(
            "its files are kept in {}, and this command can be run again",
            transaction.dir.display()
        )
    };
    let install_dir = record
        .source
        .release_dir()
        .context("the update record names no installation")?;
    let context = UpdateContext::for_installation(home, install_dir.to_path_buf());
    let run = run_phase(&context, transaction, "abort", None, PHASE_TIMEOUT)
        .await
        .with_context(|| format!("could not clean up update {}; {}", transaction.id, kept()))?;
    if run.aborted(transaction) {
        transaction.remove();
        println!("The unfinished update was cleaned up; the installed CCCC was not changed.");
        return Ok(());
    }
    // An update that was confirmed but left its directory behind: the installer
    // reports it committed. The installed program stays; only the rest goes.
    let Some(version) = run
        .value("CCCC_INSTALL_COMMITTED")
        .filter(|_| !run.success)
        .map(str::to_owned)
    else {
        bail!(
            "could not clean up update {}: {}; {}",
            transaction.id,
            run.problem(),
            kept()
        );
    };
    let confirmed = run_phase(&context, transaction, "confirm", None, PHASE_TIMEOUT)
        .await
        .with_context(|| format!("could not finish update {}; {}", transaction.id, kept()))?;
    if !(confirmed.success && confirmed.reported("CCCC_INSTALL_CONFIRMED", &version)) {
        bail!(
            "could not finish update {}: {}; {}",
            transaction.id,
            confirmed.problem(),
            kept()
        );
    }
    transaction.remove();
    println!(
        "CCCC {version} stays installed; the remaining files of update {} were removed.",
        transaction.id
    );
    Ok(())
}

pub(super) fn record_recovered(
    home: &HomeLayout,
    transaction: &Transaction,
    target: &BuildIdentity,
    source: &Source,
    result: &str,
) {
    // The relay record exists only when the host got as far as the relay.
    let relay = transaction.read_relay().ok();
    let (source, token) = result_source(source);
    let source_id = Some(target.source_id.clone());
    write_last(
        home,
        LastResult {
            transaction: transaction.id.clone(),
            from_version: relay.as_ref().map(|relay| relay.from_version.clone()),
            to_version: target.version.clone(),
            mode: relay.map(|relay| relay.mode),
            result: result.into(),
            stage: Some("recover".into()),
            reason: None,
            agents: agents_not_observed(),
            finished_at: cccc_contracts::utc_now(),
            source,
            token,
            source_id,
        },
    );
}

/// Children of the replaced program survive exec without anyone to wait for
/// them. Reap each one when it exits, without touching children started later.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn reap_inherited_children() {
    let Ok(children) = cccc_runtime::process_children::children_of(std::process::id()) else {
        return;
    };
    // An unreaped child keeps its PID, so each wait can only ever end that child.
    for pid in children {
        let Ok(pid) = i32::try_from(pid) else {
            continue;
        };
        std::thread::spawn(move || {
            let _ = nix::sys::wait::waitpid(nix::unistd::Pid::from_raw(pid), None);
        });
    }
}
