//! Ledger decoding, record normalization, and process-group termination reconciliation.

use super::*;

/// Read either the original list or the versioned evidence envelope. A legacy
/// item's ID binds its source name, position and fields, so replay after an
/// interrupted merge recognizes the same source without merging distinct ones.
/// Persist the result before removing any source watch list.
pub(super) fn read_ledger_records(ledger: &Path) -> io::Result<Vec<Record>> {
    let file = match File::open(ledger) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let bytes = read_ledger_bytes(file)?;
    let name = ledger
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid guard ledger name"))?;
    parse_ledger_records(&bytes, name.as_bytes())
}

pub(super) fn parse_ledger_records(bytes: &[u8], source: &[u8]) -> io::Result<Vec<Record>> {
    if bytes
        .iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace())
        == Some(b'[')
    {
        let old: Vec<LedgerEntry> = serde_json::from_slice(bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        return legacy_records(old, source);
    }
    Ok(Ledger::from_bytes(bytes)?.records)
}

pub(super) fn read_ledger_bytes(file: File) -> io::Result<Vec<u8>> {
    const MAX_LEDGER_BYTES: u64 = 16 * 1024 * 1024;
    let mut bytes = Vec::new();
    file.take(MAX_LEDGER_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_LEDGER_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "guard publication exceeds size limit",
        ));
    }
    Ok(bytes)
}

/// Read the committed ledger plus every interrupted publication. Returning an
/// error preserves the files; a partial file is never an empty owned set.
pub(super) fn read_ledger_sources(ledger: &Path) -> io::Result<(Vec<Record>, Vec<PathBuf>)> {
    let mut records = read_ledger_records(ledger)?;
    let Some(directory) = ledger.parent() else {
        return Ok((records, Vec::new()));
    };
    let Some(name) = ledger.file_name().and_then(|name| name.to_str()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid guard ledger name",
        ));
    };
    let prefix = format!("{name}.tmp");
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((records, Vec::new()));
        }
        Err(error) => return Err(error),
    };
    let mut files = entries.collect::<io::Result<Vec<_>>>()?;
    files.sort_by_key(std::fs::DirEntry::file_name);
    let mut sources = Vec::new();
    for entry in files {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name != prefix && !name.starts_with(&format!("{prefix}.")) {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "interrupted guard publication is not a regular file",
            ));
        }
        let path = entry.path();
        let bytes = read_ledger_bytes(File::open(&path)?)?;
        records.extend(parse_ledger_records(&bytes, entry.file_name().as_bytes())?);
        sources.push(path);
    }
    Ok((records, sources))
}

pub(super) fn legacy_records(entries: Vec<LedgerEntry>, source: &[u8]) -> io::Result<Vec<Record>> {
    entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            if entry.pgid <= 1 || entry.spawned_at == 0 || entry.observed_at == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid legacy guard record",
                ));
            }
            let mut digest = Sha256::new();
            digest.update(b"cccc-legacy-process-evidence-v1\0");
            digest.update((source.len() as u64).to_le_bytes());
            digest.update(source);
            digest.update((index as u64).to_le_bytes());
            digest.update(entry.pgid.to_le_bytes());
            digest.update(entry.spawned_at.to_le_bytes());
            digest.update(entry.observed_at.to_le_bytes());
            let hash = digest.finalize();
            let mut id = [0; 16];
            id.copy_from_slice(&hash[..16]);
            // RFC 9562 UUIDv8 carries this application-specific digest; the
            // fixed version/variant bits also exclude an all-zero identifier.
            id[6] = (id[6] & 0x0f) | 0x80;
            id[8] = (id[8] & 0x3f) | 0x80;
            Ok(Record::ProcessGroup(GroupRecord {
                id: uuid::Uuid::from_bytes(id),
                source_id: None,
                pgid: entry.pgid,
                spawned_at: entry.spawned_at,
                observed_at: entry.observed_at,
                origin: None,
                evidence: GroupEvidence::Legacy,
            }))
        })
        .collect()
}

/// Multiple interrupted snapshots can contain the same ID. Identical copies
/// are one item; conflicting versions must both remain visible rather than
/// selecting one without evidence of ordering.
pub(super) fn normalize_source_records(records: &mut Vec<Record>) -> io::Result<()> {
    let mut normalized: Vec<Record> = Vec::with_capacity(records.len());
    let mut seen_records = std::collections::HashSet::new();
    let mut seen_ids = std::collections::HashSet::new();
    for mut record in records.drain(..) {
        let original_record = record.original();
        if !seen_records.insert(original_record.clone()) {
            continue;
        }
        let original = serde_json::to_vec(&original_record)?;
        let mut collision = 0_u64;
        while !seen_ids.insert(record.id()) {
            let mut digest = Sha256::new();
            digest.update(b"cccc-conflicting-process-evidence-v1\0");
            digest.update(&original);
            digest.update(collision.to_le_bytes());
            let hash = digest.finalize();
            let mut id = [0; 16];
            id.copy_from_slice(&hash[..16]);
            id[6] = (id[6] & 0x0f) | 0x80;
            id[8] = (id[8] & 0x3f) | 0x80;
            let replacement = uuid::Uuid::from_bytes(id);
            if replacement == original_record.id() {
                collision += 1;
                continue;
            }
            record.set_id(replacement);
            // Keep the source identity even if the other conflicting record
            // is later cleared before an interrupted source is removed.
            record.set_source_id(Some(original_record.id()));
            collision += 1;
        }
        normalized.push(record);
    }
    *records = normalized;
    Ok(())
}

/// Reconcile using the origin and identity actually recorded for each group.
/// A legacy group may only be forgotten when absent in the confirmed local PID
/// view; an incomplete launch never acquires a group identity by inference.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn reconcile_records(records: Vec<Record>) -> Vec<Record> {
    use rustix::process::Signal;
    #[cfg(target_os = "linux")]
    let Ok(view) = crate::process_tree::linux_identity::ProcView::open() else {
        return records;
    };
    #[cfg(target_os = "linux")]
    let Ok(current_origin) = view.origin() else {
        return records;
    };
    #[cfg(target_os = "macos")]
    let Ok(view) = crate::process_tree::darwin_identity::ProcessView::open() else {
        return records;
    };
    #[cfg(target_os = "macos")]
    let current_origin = view.origin();
    let mut retained = Vec::with_capacity(records.len());
    let mut term_sent = Vec::with_capacity(records.len());
    for record in records {
        let record_origin = match &record {
            Record::LaunchIntent(intent) => intent.origin.as_ref(),
            Record::ProcessGroup(group) => group.origin.as_ref(),
        };
        if record_origin.is_some_and(|previous| {
            previous.same_platform(&current_origin)
                && previous.boot_id() != current_origin.boot_id()
        }) {
            // Under the accepted one-host/home premise a verified boot change
            // ends local work from that boot, without sending a signal.
            continue;
        }
        let mut sent = false;
        if let Record::ProcessGroup(group) = &record {
            if group.evidence == GroupEvidence::Legacy && group_absent(group.pgid) {
                continue;
            }
            if captured_on_this_platform(&group.evidence)
                && group.origin.as_ref() == Some(&current_origin)
            {
                if leader_and_group_absent(group.pgid) {
                    continue;
                }
                sent = view.signal_group(group, Signal::TERM).is_ok();
            }
        }
        retained.push(record);
        term_sent.push(sent);
    }

    if term_sent.iter().any(|sent| *sent) {
        wait_for_groups(&retained, &term_sent, TERMINATE_GRACE);
        for (record, sent) in retained.iter().zip(&term_sent) {
            if *sent
                && let Record::ProcessGroup(group) = record
                && !group_absent(group.pgid)
            {
                // Recheck the original evidence and every target before KILL.
                let _ = view.signal_group(group, Signal::KILL);
            }
        }
        wait_for_groups(&retained, &term_sent, Duration::from_millis(250));
    }
    retained
        .into_iter()
        .filter(|record| match record {
            Record::ProcessGroup(group) if group.evidence == GroupEvidence::Legacy => {
                !group_absent(group.pgid)
            }
            Record::ProcessGroup(group)
                if captured_on_this_platform(&group.evidence)
                    && group.origin.as_ref() == Some(&current_origin) =>
            {
                !leader_and_group_absent(group.pgid)
            }
            _ => true,
        })
        .collect()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn captured_on_this_platform(evidence: &GroupEvidence) -> bool {
    #[cfg(target_os = "linux")]
    {
        matches!(evidence, GroupEvidence::Captured(_))
    }
    #[cfg(target_os = "macos")]
    {
        matches!(evidence, GroupEvidence::DarwinCaptured(_))
    }
}

pub(super) fn leader_and_group_absent(pgid: i32) -> bool {
    // A leader can leave its original process group and later recreate it.
    // An empty PGID alone therefore does not establish that the leader ended.
    // Use signal 0 rather than a missing proc row: hidepid can make a live,
    // inaccessible process look absent in procfs. EPERM is not absence.
    rustix::process::Pid::from_raw(pgid).is_some_and(|pid| {
        matches!(
            rustix::process::test_kill_process(pid),
            Err(rustix::io::Errno::SRCH)
        ) && group_absent(pgid)
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn reconcile_records(records: Vec<Record>) -> Vec<Record> {
    records.into_iter().filter(keep_without_identity).collect()
}

/// Where no stronger identity is captured, records are released without
/// signalling. A group this version recorded on this host is released only once
/// its leader and its group have both ended; a record in the earlier format,
/// once its group has ended, as that version did. A launch intent, a record with
/// a Linux identity this platform cannot check, or a leader or group still
/// present keeps the record for review; a reused number does the same, which is
/// the conservative outcome.
#[cfg(any(test, not(any(target_os = "linux", target_os = "macos"))))]
pub(super) fn keep_without_identity(record: &Record) -> bool {
    match record {
        Record::ProcessGroup(group) if group.evidence == GroupEvidence::Legacy => {
            !group_absent(group.pgid)
        }
        Record::ProcessGroup(group)
            if group.evidence == GroupEvidence::Unconfirmed && group.origin.is_none() =>
        {
            !leader_and_group_absent(group.pgid)
        }
        _ => true,
    }
}

pub(super) fn group_absent(pgid: i32) -> bool {
    rustix::process::Pid::from_raw(pgid).is_some_and(|pid| {
        matches!(
            rustix::process::test_kill_process_group(pid),
            Err(rustix::io::Errno::SRCH)
        )
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn wait_for_groups(records: &[Record], selected: &[bool], timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while records.iter().zip(selected).any(|(record, selected)| {
        *selected && matches!(record, Record::ProcessGroup(group) if !group_absent(group.pgid))
    }) && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(25));
    }
}
