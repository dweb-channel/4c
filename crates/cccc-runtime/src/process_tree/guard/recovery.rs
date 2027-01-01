//! Active and locked-ledger process recovery actions (retry, accept, inspect).

use super::*;

pub(super) struct OpaqueSource {
    path: PathBuf,
    view: RecoveryRecord,
}

/// Inventory one owner's recognized files without exposing their contents.
/// A readable but malformed artifact can be reviewed as a whole; unreadable
/// or non-regular sources remain diagnostics and cannot be accepted.
pub(super) fn inspect_locked_sources(
    ledger: &Path,
) -> io::Result<(Vec<Record>, Vec<OpaqueSource>, Vec<RecoveryDiagnostic>)> {
    let directory = ledger
        .parent()
        .ok_or_else(|| io::Error::other("missing ledger directory"))?;
    let ledger_name = ledger
        .file_name()
        .ok_or_else(|| io::Error::other("missing ledger name"))?;
    let ledger_text = ledger_name.to_string_lossy();
    let temporary_prefix = format!("{ledger_text}.tmp");
    let watch_prefix = watch_list_prefix(ledger);
    let files = match std::fs::read_dir(directory) {
        Ok(files) => files,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((Vec::new(), Vec::new(), Vec::new()));
        }
        Err(error) => return Err(error),
    };
    let mut files = files.collect::<io::Result<Vec<_>>>()?;
    files.sort_by_key(std::fs::DirEntry::file_name);
    let mut records = Vec::new();
    let mut opaque = Vec::new();
    let mut diagnostics = Vec::new();
    for file in files {
        let name = file.file_name();
        let text = name.to_string_lossy();
        let ledger_source = name == ledger_name
            || text == temporary_prefix
            || text.starts_with(&format!("{temporary_prefix}."));
        let watch_source = text.starts_with(&watch_prefix)
            && (text.ends_with(".watchdog")
                || text.ends_with(".watchdog.tmp")
                || text.contains(".watchdog.tmp."));
        if !ledger_source && !watch_source {
            continue;
        }
        let bytes = match file.file_type() {
            Ok(kind) if kind.is_file() => File::open(file.path()).and_then(read_ledger_bytes),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "not a regular file",
            )),
            Err(error) => Err(error),
        };
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(error) => {
                diagnostics.extend(
                    diagnostic_snapshot(error, diagnostic_path(ledger, Some(&name))).diagnostics,
                );
                continue;
            }
        };
        let parsed = if ledger_source {
            parse_ledger_records(&bytes, name.as_bytes())
        } else {
            std::str::from_utf8(&bytes)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid watch encoding"))
                .and_then(|text| parse_watch_text(text, name.as_bytes()))
        };
        match parsed {
            Ok(items) => records.extend(items),
            Err(_) => {
                let version_hash = Sha256::digest(&bytes);
                let version = version_hash
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let mut digest = Sha256::new();
                digest.update(b"cccc-opaque-process-evidence-v1\0");
                digest.update(name.as_bytes());
                let hash = digest.finalize();
                let mut id = [0; 16];
                id.copy_from_slice(&hash[..16]);
                id[6] = (id[6] & 0x0f) | 0x80;
                id[8] = (id[8] & 0x3f) | 0x80;
                opaque.push(OpaqueSource {
                    path: file.path(),
                    view: RecoveryRecord {
                        id: uuid::Uuid::from_bytes(id).to_string(),
                        version,
                        kind: "opaque_evidence",
                        created_at_unix_seconds: None,
                        origin: "unknown",
                        reason: "evidence_invalid",
                        retryable: false,
                        acceptance_supported: true,
                    },
                });
            }
        }
    }
    normalize_source_records(&mut records)?;
    Ok((records, opaque, diagnostics))
}

pub(crate) fn list_locked_ledger(ledger: &Path) -> Result<RecoverySnapshot, RecoveryError> {
    let _offline = offline_lock();
    if active_for(ledger) {
        return Err(RecoveryError::Unavailable);
    }
    match inspect_locked_sources(ledger) {
        Ok((records, opaque, diagnostics)) => {
            let normal_acceptance = opaque.is_empty() && diagnostics.is_empty();
            let mut result = snapshot(records, normal_acceptance, false)?;
            result.diagnostics = diagnostics;
            result
                .records
                .extend(opaque.into_iter().map(|source| source.view));
            Ok(result)
        }
        Err(error) => Ok(diagnostic_snapshot(error, diagnostic_path(ledger, None))),
    }
}

pub(super) fn persist_locked_sources(
    ledger: &Path,
    records: Vec<Record>,
    sources: &[PathBuf],
) -> Result<(), RecoveryError> {
    let document = Ledger::new(records);
    let bytes = document
        .to_disk_bytes()
        .map_err(|_| RecoveryError::Unavailable)?;
    write_ledger_atomically(ledger, &bytes).map_err(|_| RecoveryError::Unavailable)?;
    remove_watch_paths(sources).map_err(|_| RecoveryError::Unavailable)
}

pub(crate) fn retry_locked_ledger(
    ledger: &Path,
    id: &str,
    version: &str,
) -> Result<RetryResult, RecoveryError> {
    let id = uuid::Uuid::parse_str(id).map_err(|_| RecoveryError::Changed)?;
    let _offline = offline_lock();
    if active_for(ledger) {
        return Err(RecoveryError::Unavailable);
    }
    let (_, opaque, diagnostics) =
        inspect_locked_sources(ledger).map_err(|_| RecoveryError::Unavailable)?;
    if let Some(source) = opaque
        .iter()
        .find(|source| source.view.id == id.to_string())
    {
        if source.view.version != version {
            return Err(RecoveryError::Changed);
        }
        return Ok(RetryResult::StillPending);
    }
    if !opaque.is_empty() || !diagnostics.is_empty() {
        return Err(RecoveryError::Unavailable);
    }
    let (mut records, sources) = locked_sources(ledger).map_err(|_| RecoveryError::Unavailable)?;
    let index = records
        .iter()
        .position(|record| record.id() == id)
        .ok_or(RecoveryError::Changed)?;
    if record_version(&records[index])? != version {
        return Err(RecoveryError::Changed);
    }
    let remaining = reconcile_records(vec![records[index].clone()]);
    let result = if remaining.is_empty() {
        records.remove(index);
        RetryResult::Cleared
    } else {
        RetryResult::StillPending
    };
    persist_locked_sources(ledger, records, &sources)?;
    Ok(result)
}

pub(crate) fn accept_locked_ledger(
    ledger: &Path,
    id: &str,
    version: &str,
) -> Result<(), RecoveryError> {
    let id = uuid::Uuid::parse_str(id).map_err(|_| RecoveryError::Changed)?;
    let _offline = offline_lock();
    if active_for(ledger) {
        return Err(RecoveryError::Unavailable);
    }
    let (_, opaque, diagnostics) =
        inspect_locked_sources(ledger).map_err(|_| RecoveryError::Unavailable)?;
    if let Some(source) = opaque
        .iter()
        .find(|source| source.view.id == id.to_string())
    {
        if source.view.version != version {
            return Err(RecoveryError::Changed);
        }
        // The exact readable artifact was reviewed as potentially containing
        // multiple unknown records. Other source files remain untouched.
        return std::fs::remove_file(&source.path).map_err(|_| RecoveryError::Unavailable);
    }
    if !opaque.is_empty() || !diagnostics.is_empty() {
        return Err(RecoveryError::Unavailable);
    }
    let (mut records, sources) = locked_sources(ledger).map_err(|_| RecoveryError::Unavailable)?;
    let index = records
        .iter()
        .position(|record| record.id() == id)
        .ok_or(RecoveryError::Changed)?;
    if record_version(&records[index])? != version {
        return Err(RecoveryError::Changed);
    }
    // First persist all source evidence and remove every absorbed source. If
    // any step fails, the reviewed record is still present and not accepted.
    if !sources.is_empty() {
        persist_locked_sources(ledger, records.clone(), &sources)?;
    }
    records.remove(index);
    persist_locked_sources(ledger, records, &[])
}

pub(super) struct RetryReservation {
    ledger: PathBuf,
    ids: Vec<uuid::Uuid>,
}

impl Drop for RetryReservation {
    fn drop(&mut self) {
        let mut current = guard();
        if let Some(current) = current
            .as_mut()
            .filter(|current| current.ledger == self.ledger)
        {
            for id in &self.ids {
                current.retrying.remove(id);
            }
        }
    }
}

/// Reserve evidence under the guard mutex, do slow checks without that mutex,
/// then apply only the exact records reserved. A cancelled async caller does
/// not cancel the owning blocking operation.
pub(super) fn reconcile_active(
    ledger: &Path,
    wanted: Option<(uuid::Uuid, &str)>,
) -> Result<bool, RecoveryError> {
    let (selected, reservation) = {
        let mut current = guard();
        let current = current
            .as_mut()
            .filter(|current| current.ledger == ledger)
            .ok_or(RecoveryError::Unavailable)?;
        current.promote_abandoned_intents();
        if !current.retrying.is_empty() {
            return Err(RecoveryError::Unavailable);
        }
        let selected = if let Some((id, version)) = wanted {
            let record = current
                .retained
                .iter()
                .find(|record| record.id() == id)
                .ok_or(RecoveryError::Changed)?;
            if record_version(record)? != version {
                return Err(RecoveryError::Changed);
            }
            vec![record.clone()]
        } else {
            current.retained.clone()
        };
        if selected.is_empty() {
            return Ok(true);
        }
        let ids = selected.iter().map(Record::id).collect::<Vec<_>>();
        current.retrying.extend(ids.iter().copied());
        (
            selected,
            RetryReservation {
                ledger: current.ledger.clone(),
                ids,
            },
        )
    };
    let remaining = reconcile_records(selected.clone());
    let remaining_ids = remaining
        .iter()
        .map(Record::id)
        .collect::<std::collections::HashSet<_>>();
    let selected_ids = reservation
        .ids
        .iter()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    let cleared = remaining.is_empty();
    {
        let mut current = guard();
        let current = current
            .as_mut()
            .filter(|current| current.ledger == reservation.ledger)
            .ok_or(RecoveryError::Unavailable)?;
        if selected
            .iter()
            .any(|original| !current.retained.iter().any(|record| record == original))
        {
            return Err(RecoveryError::Changed);
        }
        let before = current.retained.clone();
        current.retained.retain(|record| {
            !selected_ids.contains(&record.id()) || remaining_ids.contains(&record.id())
        });
        if current.retained != before && persist(current).is_err() {
            current.retained = before;
            return Err(RecoveryError::Unavailable);
        }
    }
    drop(reservation);
    Ok(cleared)
}

pub(crate) fn retry_active(
    ledger: &Path,
    id: &str,
    version: &str,
) -> Result<RetryResult, RecoveryError> {
    let id = uuid::Uuid::parse_str(id).map_err(|_| RecoveryError::Changed)?;
    if reconcile_active(ledger, Some((id, version)))? {
        Ok(RetryResult::Cleared)
    } else {
        Ok(RetryResult::StillPending)
    }
}

pub(crate) fn accept_active(ledger: &Path, id: &str, version: &str) -> Result<(), RecoveryError> {
    let id = uuid::Uuid::parse_str(id).map_err(|_| RecoveryError::Changed)?;
    let mut current = guard();
    let current = current
        .as_mut()
        .filter(|current| current.ledger == ledger)
        .ok_or(RecoveryError::Unavailable)?;
    current.promote_abandoned_intents();
    if !current.evidence_clean() || !current.retrying.is_empty() {
        return Err(RecoveryError::Unavailable);
    }
    let index = current
        .retained
        .iter()
        .position(|record| record.id() == id)
        .ok_or(RecoveryError::Changed)?;
    if record_version(&current.retained[index])? != version {
        return Err(RecoveryError::Changed);
    }
    let removed = current.retained.remove(index);
    if persist(current).is_err() {
        current.retained.insert(index, removed);
        return Err(RecoveryError::Unavailable);
    }
    Ok(())
}

pub(super) fn report_retained(entries: &[Record]) {
    for entry in entries {
        match entry {
            Record::ProcessGroup(group) => crate::diagnostic(format_args!(
                "owned process recovery pending: pgid={} started_at={}",
                group.pgid, group.spawned_at
            )),
            Record::LaunchIntent(intent) => crate::diagnostic(format_args!(
                "owned process launch outcome is unknown: started_at={}",
                intent.created_at
            )),
        }
    }
}
