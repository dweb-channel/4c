//! Watchdog process spawning, heartbeat persistence, and atomic watch-list publishing.

use super::*;

/// Terminate what a previous owner using `ledger` left behind, then record this
/// process's groups there. A process that already guards another ledger (a daemon
/// restarted for another home) moves to it with a new watchdog. Returns false when
/// `ledger` is already the current one.
pub(in crate::process_tree) fn enable(ledger: &Path) -> io::Result<bool> {
    let _offline = offline_lock();
    let mut guard = guard();
    if guard.as_ref().is_some_and(|guard| guard.ledger == ledger) {
        return Ok(false);
    }
    if guard.as_ref().is_some_and(|current| {
        !current.groups.is_empty()
            || !current.retained.is_empty()
            || !current.intents.is_empty()
            || !current.retrying.is_empty()
    }) {
        return Err(io::Error::other(
            "cannot change process guard while ownership remains unresolved",
        ));
    }
    if let Some(directory) = ledger.parent() {
        std::fs::create_dir_all(directory)?;
    }
    let (mut records, ledger_temps) = read_ledger_sources(ledger)?;
    let (watch_entries, mut watch_paths) = read_recovery_watch_lists(ledger)?;
    watch_paths.extend(ledger_temps);
    records.extend(watch_entries);
    normalize_source_records(&mut records)?;
    let retained = reconcile_records(records);
    let watch_list = instance_watch_list(ledger);
    write_watch_list(&watch_list, &[])?;
    let watchdog = spawn_watchdog(&watch_list)?;
    let current = match guard.as_mut() {
        Some(current) => {
            // Empty the old list first: closing the old pipe wakes its watchdog.
            // A removed old home leaves no list, which that watchdog also ignores.
            let _ = write_watch_list(&current.watch_list, &[]);
            current.ledger = ledger.to_path_buf();
            current.watch_list = watch_list;
            current.watchdog = watchdog;
            current.retained = retained;
            current.intents.clear();
            current.sources_clean = false;
            current
        }
        None => {
            start_heartbeat()?;
            guard.insert(Guard {
                ledger: ledger.to_path_buf(),
                watch_list,
                watchdog,
                groups: Vec::new(),
                retained,
                intents: Vec::new(),
                sources_clean: false,
                published: true,
                retrying: std::collections::HashSet::new(),
            })
        }
    };
    persist(current)?;
    // Only discard source watches once all retained evidence has reached the
    // ledger. A crash or write error before this point leaves the sources.
    remove_watch_paths(&watch_paths)?;
    current.sources_clean = true;
    Ok(true)
}

/// Release this process's guard for `ledger` once its owner has shut down
/// cleanly, so later launches in the process stop writing to that home. The
/// guard stays, and false is returned, for another ledger or while any group,
/// retained record, launch intent or unconfirmed publication remains: those
/// keep the abrupt-exit semantics. Called with the process registry lock held.
pub(in crate::process_tree) fn release(ledger: &Path) -> io::Result<bool> {
    let _offline = offline_lock();
    let mut slot = guard();
    let Some(current) = slot.as_mut() else {
        return Ok(false);
    };
    if current.ledger != ledger
        || !current.groups.is_empty()
        || !current.retained.is_empty()
        || !current.intents.is_empty()
        || !current.retrying.is_empty()
        || !current.evidence_clean()
    {
        return Ok(false);
    }
    // The next owner of this home finds an empty ledger.
    persist(current)?;
    let Some(released) = slot.take() else {
        return Ok(false);
    };
    // Closing the pipe wakes the watchdog, which finds an empty or missing list.
    drop(released.watchdog);
    remove_watch_paths(&[released.watch_list])?;
    Ok(true)
}

/// Publish the complete owned set. Called with the process registry lock held,
/// which forced exit also needs. Local file I/O here can block on the filesystem;
/// the watchdog reads the result from disk, so publication does not wait on it.
pub(in crate::process_tree) fn publish(groups: &[OwnedGroup]) -> io::Result<()> {
    let mut guard = guard();
    let Some(guard) = guard.as_mut() else {
        return Ok(());
    };
    guard.groups = groups.to_vec();
    persist(guard)
}

/// One heartbeat serves every guard this process enables, including after a
/// released guard is replaced.
pub(super) fn start_heartbeat() -> io::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("cccc-owned-groups-heartbeat".into())
        .spawn(heartbeat)
        .map(drop)
        .inspect_err(|_| STARTED.store(false, Ordering::Release))
}

/// Refresh the last confirmed observation for groups that remain owned.
pub(super) fn heartbeat() {
    loop {
        std::thread::sleep(HEARTBEAT);
        if let Some(guard) = guard().as_mut()
            && let Err(error) = persist(guard)
        {
            crate::diagnostic(format_args!(
                "could not refresh owned process groups: {error}"
            ));
        }
    }
}

pub(super) fn persist(guard: &mut Guard) -> io::Result<()> {
    let observed_at = now();
    let entries = guard
        .groups
        .iter()
        .map(|group| {
            Record::ProcessGroup(GroupRecord {
                id: group.id,
                source_id: None,
                pgid: group.pgid,
                spawned_at: group.spawned_at,
                observed_at,
                origin: group.origin.clone(),
                evidence: group.evidence.clone(),
            })
        })
        .chain(guard.retained.iter().cloned())
        .chain(
            guard
                .intents
                .iter()
                .map(|intent| Record::LaunchIntent(intent.entry.clone())),
        )
        .collect::<Vec<_>>();
    // Retained groups are unproven, so only the owned set reaches the watchdog.
    let document = Ledger::new(entries);
    let result = document.to_disk_bytes().and_then(|bytes| {
        write_watch_list_at(&guard.watch_list, &guard.groups, observed_at)
            .and_then(|()| write_ledger_atomically(&guard.ledger, &bytes))
    });
    guard.published = result.is_ok();
    result
}

/// Each instance's watchdog reads only its own list. A shared list would let a
/// watchdog that reads late terminate groups of the instance that replaced it.
pub(super) fn instance_watch_list(ledger: &Path) -> PathBuf {
    let instance = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let mut name = watch_list_prefix(ledger);
    name.push_str(&format!("{}-{instance}.watchdog", std::process::id()));
    ledger.with_file_name(name)
}

pub(super) fn watch_list_prefix(ledger: &Path) -> String {
    let stem = ledger
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    format!("{stem}.")
}

pub(super) fn remove_watch_paths(paths: &[PathBuf]) -> io::Result<()> {
    for path in paths {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(super) fn write_watch_list(path: &Path, groups: &[OwnedGroup]) -> io::Result<()> {
    write_watch_list_at(path, groups, now())
}

#[cfg(not(target_os = "macos"))]
pub(super) fn write_watch_list_at(
    path: &Path,
    groups: &[OwnedGroup],
    observed_at: u64,
) -> io::Result<()> {
    let mut line = observed_at.to_string();
    #[cfg(target_os = "linux")]
    let mut versioned = false;
    for group in groups {
        #[cfg(target_os = "linux")]
        if let GroupEvidence::Captured(identity) = &group.evidence
            && group.origin.as_ref() == Some(&identity.origin)
            && identity.origin.valid()
            && group.pgid > 1
            && group.spawned_at != 0
        {
            let Some(origin) = identity.origin.linux() else {
                continue;
            };
            let time_namespace = origin
                .time_namespace
                .map_or_else(|| "-".to_owned(), |inode| inode.to_string());
            let proof = match identity.strength {
                IdentityStrength::Pidfs { inode } if inode != 0 => format!("p{inode}"),
                IdentityStrength::Approximate { reason } => match reason {
                    UnavailableReason::PidfdUnavailable => "a1".to_owned(),
                    UnavailableReason::PidfdDenied => "a2".to_owned(),
                    UnavailableReason::LegacyPidfd => "a3".to_owned(),
                },
                _ => continue,
            };
            if !versioned {
                line.push_str(" v2");
                versioned = true;
            }
            line.push_str(&format!(
                " {}:{}:{}:{}:{}:{}:{}:{}",
                group.pgid,
                group.spawned_at,
                identity.start_ticks,
                origin.boot_id,
                origin.pid_namespace,
                time_namespace,
                group.id,
                proof
            ));
        }
        #[cfg(not(target_os = "linux"))]
        {
            line.push(' ');
            line.push_str(&format!("{}:{}", group.pgid, group.spawned_at));
        }
    }
    line.push('\n');
    write_atomically(path, line.as_bytes())
}

#[cfg(target_os = "macos")]
pub(super) fn write_watch_list_at(
    path: &Path,
    groups: &[OwnedGroup],
    observed_at: u64,
) -> io::Result<()> {
    let records = groups
        .iter()
        .filter(|group| matches!(group.evidence, GroupEvidence::DarwinCaptured(_)))
        .map(|group| {
            Record::ProcessGroup(GroupRecord {
                id: group.id,
                source_id: None,
                pgid: group.pgid,
                spawned_at: group.spawned_at,
                observed_at,
                origin: group.origin.clone(),
                evidence: group.evidence.clone(),
            })
        })
        .collect();
    if observed_at == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "watch publication time is unavailable",
        ));
    }
    let ledger = Ledger::new(records);
    ledger.validate()?;
    let watch = NativeWatch::Darwin {
        written_at: observed_at,
        ledger,
    };
    let mut bytes = serde_json::to_vec(&watch).map_err(io::Error::other)?;
    bytes.push(b'\n');
    write_atomically(path, &bytes)
}

pub(super) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish_atomically(path, |file| file.write_all(bytes))
}

/// `create_new` makes the temporary file this call's own. If writing it fails
/// (a full disk, for example), it holds no complete evidence and would stop the
/// next owner as unreadable, so it is removed; this process keeps its state and
/// publishes again. A complete file whose rename fails stays as evidence, and
/// files left by an earlier interrupted owner are never touched here.
pub(super) fn publish_atomically(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".tmp.{}", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = write(&mut file).and_then(|()| file.flush());
    drop(file);
    if let Err(error) = written {
        if let Err(cleanup) = std::fs::remove_file(&temporary) {
            crate::diagnostic(format_args!(
                "could not remove an unfinished process guard file: {cleanup}"
            ));
        }
        return Err(error);
    }
    std::fs::rename(temporary, path)
}

/// Never overwrite an earlier interrupted ledger publication: it may be the
/// only evidence that a protected child was launched. The new temporary name
/// is itself an input to the next recovery if this write is interrupted.
pub(super) fn write_ledger_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomically(path, bytes)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn watchdog_command(watch_list: &Path) -> io::Result<Command> {
    let mut command = crate::background_command("/bin/sh");
    command
        .args(["-c", WATCHDOG, "cccc-watchdog"])
        .arg(watch_list)
        .arg(WATCH_LIST_MAX_AGE.as_secs().to_string())
        .arg(TIME_TOLERANCE_SECS.to_string());
    Ok(command)
}

#[cfg(target_os = "macos")]
pub(super) fn watchdog_command(watch_list: &Path) -> io::Result<Command> {
    let executable = std::env::current_exe()?;
    if crate::running_image::ImageFile::running()?
        != crate::running_image::ImageFile::at(&executable)?
    {
        return Err(io::Error::other(
            "the running image no longer matches its watchdog launch path",
        ));
    }
    let mut command = crate::background_command(&executable);
    command.env_clear().env("PATH", "/usr/bin:/bin");
    #[cfg(debug_assertions)]
    if executable
        .parent()
        .and_then(|p| p.file_name())
        .is_some_and(|name| name == "deps")
        && executable
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.rsplit_once('-'))
            .is_some_and(|(_, hash)| {
                hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit())
            })
    {
        command
            .args(["__cccc_process_watchdog_child", "--ignored", "--nocapture"])
            .env("CCCC_TEST_PROCESS_WATCHDOG", watch_list);
        return Ok(command);
    }
    command.arg("__cccc-process-watchdog").arg(watch_list);
    Ok(command)
}

pub(super) fn spawn_watchdog(watch_list: &Path) -> io::Result<ChildStdin> {
    use std::os::unix::process::CommandExt;
    let mut command = watchdog_command(watch_list)?;
    command
        // Terminal signals to the owner's process group must not reach it.
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "macos")]
    let mut watchdog = spawn_native_watchdog(&mut command)?;
    #[cfg(not(target_os = "macos"))]
    let mut watchdog = command.spawn()?;
    // Its exit is reaped by init once the owner is gone; it never exits first.
    watchdog
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("watchdog has no stdin"))
}

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub(super) fn watchdog_signals() -> nix::sys::signal::SigSet {
    use nix::sys::signal::{SigSet, Signal};
    let mut signals = SigSet::empty();
    signals.add(Signal::SIGHUP);
    signals.add(Signal::SIGINT);
    signals
}

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub(super) fn spawn_native_watchdog(command: &mut Command) -> io::Result<std::process::Child> {
    // A stopped group receives SIGHUP when its parent exits. Start the child
    // with these signals blocked, including during exec and on every thread
    // it creates. Restore the owner's calling thread even if exec fails.
    let previous = watchdog_signals().thread_swap_mask(nix::sys::signal::SigmaskHow::SIG_BLOCK)?;
    let child = command.spawn();
    previous.thread_set_mask()?;
    child
}

#[cfg(target_os = "macos")]
pub(in crate::process_tree) fn run_native_watchdog_from_args() -> Option<io::Result<()>> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("__cccc-process-watchdog")) {
        return None;
    }
    Some(match (args.next(), args.next()) {
        (Some(path), None) => run_native_watchdog(Path::new(&path)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "watchdog requires one watch path",
        )),
    })
}

#[cfg(all(target_os = "macos", debug_assertions))]
pub(in crate::process_tree) fn run_native_watchdog_test_child() {
    let path = std::env::var_os("CCCC_TEST_PROCESS_WATCHDOG").expect("test watchdog path");
    run_native_watchdog(Path::new(&path)).expect("native watchdog");
}

#[cfg(target_os = "macos")]
pub(super) fn run_native_watchdog(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "watchdog path must be absolute",
        ));
    }
    // Match the shell watchdog's terminal-signal policy without installing
    // handlers or constructing an application runtime.
    watchdog_signals().thread_block()?;
    io::copy(&mut io::stdin().lock(), &mut io::sink())?;
    let bytes = match File::open(path).and_then(read_ledger_bytes) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if bytes.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete native watch file",
        ));
    }
    let watch: NativeWatch = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    let (written_at, records) = watch.records()?;
    if now()
        .checked_sub(written_at)
        .is_none_or(|age| age > WATCH_LIST_MAX_AGE.as_secs())
    {
        return Ok(());
    }
    // This helper is best-effort, like the Linux shell watchdog. The original
    // durable ledger remains intact, including any unconfirmed record; its
    // exit status is never a successful shutdown receipt. Normal recovery
    // independently rechecks and persists the retained set.
    let _ = reconcile_records(records);
    Ok(())
}
