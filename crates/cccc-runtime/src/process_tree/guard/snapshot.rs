//! Recovery snapshots, watch-list parsing, and record views.

use super::*;

/// Reconcile an old, separately owned ledger without replacing this process's
/// current guard. The caller must hold the old owner's exclusive instance lock.
pub(in crate::process_tree) fn recover_ledger(ledger: &Path) -> io::Result<()> {
    let _offline = offline_lock();
    if active_for(ledger) {
        return Err(io::Error::other("owned process guard is already active"));
    }
    let (mut records, ledger_temps) = read_ledger_sources(ledger).map_err(|error| {
        let name = ledger
            .file_name()
            .map(|name| name.to_string_lossy().escape_debug().to_string())
            .unwrap_or_else(|| "<unknown>".to_owned());
        io::Error::new(
            error.kind(),
            format!("cannot read Web process ledger {name}: {:?}", error.kind()),
        )
    })?;
    // The watchdog list is persisted before the ledger. Include it even if
    // the ledger is absent or older, including an interrupted atomic write.
    let (watch_entries, mut watch_paths) = read_recovery_watch_lists(ledger)?;
    watch_paths.extend(ledger_temps);
    records.extend(watch_entries);
    normalize_source_records(&mut records)?;
    let retained = reconcile_records(records);
    if retained.is_empty() {
        // Do not let an old watchdog wake later and act on a replacement.
        // Failure to delete any list keeps recovery pending.
        for path in watch_paths {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        match std::fs::remove_file(ledger) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        return Ok(());
    }
    write_ledger_atomically(ledger, &Ledger::new(retained.clone()).to_disk_bytes()?)?;
    remove_watch_paths(&watch_paths)?;
    report_retained(&retained);
    Err(io::Error::other(
        "owned process recovery is not yet confirmed",
    ))
}

pub(super) fn read_recovery_watch_lists(ledger: &Path) -> io::Result<(Vec<Record>, Vec<PathBuf>)> {
    let Some(directory) = ledger.parent() else {
        return Ok((Vec::new(), Vec::new()));
    };
    let directory = match std::fs::read_dir(directory) {
        Ok(directory) => directory,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((Vec::new(), Vec::new()));
        }
        Err(error) => return Err(error),
    };
    let prefix = watch_list_prefix(ledger);
    let mut files = directory.collect::<io::Result<Vec<_>>>()?;
    files.sort_by_key(std::fs::DirEntry::file_name);
    let mut entries = Vec::new();
    let mut paths = Vec::new();
    for entry in files {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(&prefix)
            || !(name.ends_with(".watchdog")
                || name.ends_with(".watchdog.tmp")
                || name.contains(".watchdog.tmp."))
        {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "guard watch source is not a regular file",
            ));
        }
        let path = entry.path();
        let text = File::open(&path)
            .and_then(read_ledger_bytes)
            .and_then(|bytes| {
                String::from_utf8(bytes).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid guard watch encoding")
                })
            })
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "cannot read process watch list {}: {:?}; review it with `cccc daemon process-recovery`",
                        name.escape_debug(),
                        error.kind()
                    ),
                )
            })?;
        entries.extend(
            parse_watch_text(&text, entry.file_name().as_bytes()).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "invalid process watch list {}; review it with `cccc daemon process-recovery`",
                        name.escape_debug()
                    ),
                )
            })?,
        );
        paths.push(path);
    }
    Ok((entries, paths))
}

pub(super) fn parse_watch_text(text: &str, source: &[u8]) -> io::Result<Vec<Record>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid guard watch source");
    // A partial write can contain parseable numeric prefixes; the writer adds
    // a newline only after constructing the complete list.
    if !text.ends_with('\n') {
        return Err(invalid());
    }
    if text.trim_start().starts_with('{') {
        let watch: NativeWatch = serde_json::from_str(text).map_err(|_| invalid())?;
        return watch.records().map(|(_, records)| records);
    }
    let mut fields = text.split_whitespace();
    let observed_at: u64 = fields
        .next()
        .ok_or_else(invalid)?
        .parse()
        .map_err(|_| invalid())?;
    if observed_at == 0 {
        return Err(invalid());
    }
    let mut fields = fields.peekable();
    if fields.peek() == Some(&"v2") {
        fields.next();
        fields
            .map(|field| parse_v2_watch_entry(field, observed_at))
            .collect()
    } else {
        let mut entries = Vec::new();
        for field in fields {
            let (pgid, spawned_at) = field.split_once(':').ok_or_else(invalid)?;
            entries.push(LedgerEntry {
                pgid: pgid.parse().map_err(|_| invalid())?,
                spawned_at: spawned_at.parse().map_err(|_| invalid())?,
                observed_at,
            });
        }
        legacy_records(entries, source)
    }
}

pub(super) fn parse_v2_watch_entry(field: &str, observed_at: u64) -> io::Result<Record> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid guard watch entry");
    let fields = field.split(':').collect::<Vec<_>>();
    if fields.len() != 8 {
        return Err(invalid());
    }
    let pgid = fields[0].parse().map_err(|_| invalid())?;
    let spawned_at = fields[1].parse().map_err(|_| invalid())?;
    let start_ticks = fields[2].parse().map_err(|_| invalid())?;
    let pid_namespace = fields[4].parse().map_err(|_| invalid())?;
    let time_namespace = match fields[5] {
        "-" => None,
        value => Some(value.parse().map_err(|_| invalid())?),
    };
    let id = uuid::Uuid::parse_str(fields[6]).map_err(|_| invalid())?;
    let strength = match fields[7] {
        "a1" => IdentityStrength::Approximate {
            reason: UnavailableReason::PidfdUnavailable,
        },
        "a2" => IdentityStrength::Approximate {
            reason: UnavailableReason::PidfdDenied,
        },
        "a3" => IdentityStrength::Approximate {
            reason: UnavailableReason::LegacyPidfd,
        },
        value => IdentityStrength::Pidfs {
            inode: value
                .strip_prefix('p')
                .and_then(|inode| inode.parse().ok())
                .ok_or_else(invalid)?,
        },
    };
    let origin = Origin::Linux(LinuxOrigin {
        boot_id: fields[3].to_owned(),
        pid_namespace,
        time_namespace,
    });
    let record = Record::ProcessGroup(GroupRecord {
        id,
        source_id: None,
        pgid,
        spawned_at,
        observed_at,
        origin: Some(origin.clone()),
        evidence: GroupEvidence::Captured(CapturedIdentity {
            origin,
            start_ticks,
            strength,
        }),
    });
    if !record.valid() {
        return Err(invalid());
    }
    Ok(record)
}

/// Retry only previously retained groups, never the current owner's live set.
pub(in crate::process_tree) fn refresh_active(ledger: &Path) -> io::Result<()> {
    {
        let current = guard();
        if current
            .as_ref()
            .is_none_or(|current| current.ledger != ledger)
        {
            return Err(io::Error::other("owned process guard is not active"));
        }
    }
    reconcile_active(ledger, None).map_err(io::Error::other)?;
    let current = guard();
    let current = current
        .as_ref()
        .filter(|current| current.ledger == ledger)
        .ok_or_else(|| io::Error::other("owned process guard is not active"))?;
    if current.retained.is_empty() && !current.has_abandoned_intent() && current.evidence_clean() {
        Ok(())
    } else {
        report_retained(&current.retained);
        Err(io::Error::other(
            "owned process recovery is not yet confirmed",
        ))
    }
}

pub(super) fn record_version(record: &Record) -> Result<String, RecoveryError> {
    let bytes = serde_json::to_vec(record).map_err(|_| RecoveryError::Unavailable)?;
    let hash = Sha256::digest(bytes);
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(super) fn current_origin() -> Option<Origin> {
    #[cfg(target_os = "linux")]
    {
        crate::process_tree::linux_identity::ProcView::open()
            .ok()
            .and_then(|view| view.origin().ok())
    }
    #[cfg(target_os = "macos")]
    {
        crate::process_tree::darwin_identity::ProcessView::open()
            .ok()
            .map(|view| view.origin())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

pub(super) fn view_record(
    record: &Record,
    current: Option<&Origin>,
    sources_clean: bool,
    retrying: bool,
) -> Result<RecoveryRecord, RecoveryError> {
    let (kind, created, origin, evidence) = match record {
        Record::LaunchIntent(intent) => (
            "launch_intent",
            intent.created_at,
            intent.origin.as_ref(),
            None,
        ),
        Record::ProcessGroup(group) => (
            "process_group",
            group.spawned_at,
            group.origin.as_ref(),
            Some(&group.evidence),
        ),
    };
    let origin_label = match (origin, current) {
        (Some(previous), Some(current)) if !previous.same_platform(current) => "unknown",
        (Some(previous), Some(current)) if previous.boot_id() != current.boot_id() => {
            "previous_boot"
        }
        (Some(previous), Some(current)) if previous != current => "other_namespace",
        (Some(_), Some(_)) => "same_origin",
        _ => "unknown",
    };
    let reason = match (record, evidence, origin_label) {
        (Record::LaunchIntent(_), _, _) => "launch_incomplete",
        (_, Some(GroupEvidence::Legacy), _) => "legacy_identity",
        (_, Some(GroupEvidence::Unconfirmed), _) => "identity_unconfirmed",
        (_, _, "other_namespace") => "foreign_namespace",
        (_, _, "unknown") => "origin_unknown",
        _ => "cleanup_unconfirmed",
    };
    Ok(RecoveryRecord {
        id: record.id().to_string(),
        version: record_version(record)?,
        kind,
        created_at_unix_seconds: Some(created),
        origin: origin_label,
        reason,
        retryable: !retrying,
        acceptance_supported: sources_clean && !retrying,
    })
}

pub(crate) fn list_active(ledger: &Path) -> Result<RecoverySnapshot, RecoveryError> {
    let (records, sources_clean, retrying) = {
        let mut current = guard();
        let current = current
            .as_mut()
            .filter(|current| current.ledger == ledger)
            .ok_or(RecoveryError::Unavailable)?;
        current.promote_abandoned_intents();
        (
            current.retained.clone(),
            current.evidence_clean(),
            !current.retrying.is_empty(),
        )
    };
    snapshot(records, sources_clean, retrying)
}

pub(super) fn snapshot(
    records: Vec<Record>,
    sources_clean: bool,
    retrying: bool,
) -> Result<RecoverySnapshot, RecoveryError> {
    let origin = current_origin();
    let records = records
        .iter()
        .map(|record| view_record(record, origin.as_ref(), sources_clean, retrying))
        .collect::<Result<Vec<_>, _>>()?;
    let diagnostics = (!sources_clean)
        .then_some(RecoveryDiagnostic {
            reason: "other",
            hint: "use_offline_review",
            relative_path: None,
        })
        .into_iter()
        .collect();
    Ok(RecoverySnapshot {
        records,
        diagnostics,
    })
}

pub(super) fn locked_sources(ledger: &Path) -> io::Result<(Vec<Record>, Vec<PathBuf>)> {
    let (mut records, mut sources) = read_ledger_sources(ledger)?;
    let (watches, watch_paths) = read_recovery_watch_lists(ledger)?;
    records.extend(watches);
    sources.extend(watch_paths);
    normalize_source_records(&mut records)?;
    Ok((records, sources))
}

pub(super) fn diagnostic_snapshot(
    error: io::Error,
    relative_path: Option<String>,
) -> RecoverySnapshot {
    let (reason, hint) = match error.kind() {
        io::ErrorKind::InvalidData => ("evidence_invalid", "use_offline_review"),
        io::ErrorKind::PermissionDenied => ("evidence_unreadable", "inspect_permissions"),
        _ => ("evidence_unreadable", "inspect_storage"),
    };
    RecoverySnapshot {
        records: Vec::new(),
        diagnostics: vec![RecoveryDiagnostic {
            reason,
            hint,
            relative_path,
        }],
    }
}

// Only standard owner directories and conservative file names are exposed.
// Arbitrary external paths and source contents remain private.
pub(super) fn diagnostic_path(ledger: &Path, name: Option<&std::ffi::OsStr>) -> Option<String> {
    let parent = ledger.parent()?.file_name()?.to_str()?;
    if !matches!(parent, "daemon" | "web-processes") {
        return None;
    }
    let Some(name) = name else {
        return Some(parent.to_owned());
    };
    let name = name.to_str()?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return None;
    }
    Some(format!("{parent}/{name}"))
}
