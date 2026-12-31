//! Low-level journal framing, scanning, backward reading, and fsync helpers.

use super::*;

pub(super) fn ensure_child(parent: &Path, name: &str) -> io::Result<()> {
    let path = parent.join(name);
    match fs::create_dir(&path) {
        Ok(()) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
            }
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => {}
        Err(error) => return Err(error),
    }
    sync_dir(parent)
}

pub(super) fn marker(lock: &mut File) -> Result<bool, Error> {
    match lock.metadata().map_err(Error::Rejected)?.len() {
        0 => Ok(false),
        len if len == INITIALIZED.len() as u64 => {
            lock.seek(SeekFrom::Start(0)).map_err(Error::Rejected)?;
            let mut bytes = vec![0; INITIALIZED.len()];
            lock.read_exact(&mut bytes).map_err(Error::Rejected)?;
            if bytes == INITIALIZED {
                Ok(true)
            } else {
                Err(Error::Corrupt)
            }
        }
        len if len < INITIALIZED.len() as u64 => {
            lock.seek(SeekFrom::Start(0)).map_err(Error::Rejected)?;
            let mut bytes = vec![0; len as usize];
            lock.read_exact(&mut bytes).map_err(Error::Rejected)?;
            if INITIALIZED.starts_with(&bytes) {
                Ok(false)
            } else {
                Err(Error::Corrupt)
            }
        }
        _ => Err(Error::Corrupt),
    }
}

pub(super) fn seek_after_boundary(
    file: &mut File,
    start: u64,
    floor: u64,
    length: u64,
) -> Result<(), Error> {
    if start < floor || start > length {
        return Err(Error::Invalid("invalid history cursor"));
    }
    file.seek(SeekFrom::Start(start - 1))
        .map_err(Error::Rejected)?;
    let mut boundary = [0];
    file.read_exact(&mut boundary).map_err(Error::Rejected)?;
    if boundary[0] != b'\n' {
        return Err(Error::Invalid("history cursor is not a record boundary"));
    }
    Ok(())
}

/// Byte boundary of the last complete record. A reader holds a shared lock,
/// so an incomplete suffix cannot belong to a concurrently active writer.
pub(super) fn complete_end(file: &mut File) -> Result<u64, Error> {
    let length = file.metadata().map_err(Error::Rejected)?.len();
    let floor = HEADER.len() as u64;
    if length < floor {
        return Err(Error::Corrupt);
    }
    file.seek(SeekFrom::Start(length - 1))
        .map_err(Error::Rejected)?;
    let mut last = [0];
    file.read_exact(&mut last).map_err(Error::Rejected)?;
    if last[0] == b'\n' {
        return Ok(length);
    }
    let start = length.saturating_sub(MAX_LINE).max(floor - 1);
    file.seek(SeekFrom::Start(start)).map_err(Error::Rejected)?;
    let mut tail = vec![0; (length - start) as usize];
    file.read_exact(&mut tail).map_err(Error::Rejected)?;
    tail.iter()
        .rposition(|byte| *byte == b'\n')
        .map(|index| start + index as u64 + 1)
        .filter(|end| *end >= floor)
        .ok_or(Error::Corrupt)
}

pub(super) fn check_header(file: &mut File) -> Result<(), Error> {
    let mut header = vec![0; HEADER.len()];
    file.read_exact(&mut header).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            Error::Corrupt
        } else {
            Error::Rejected(error)
        }
    })?;
    if header == HEADER {
        Ok(())
    } else {
        Err(Error::Corrupt)
    }
}

pub(super) fn scan_group_input_states(
    file: &mut File,
    end: u64,
) -> Result<GroupInputStates, Error> {
    file.seek(SeekFrom::Start(HEADER.len() as u64))
        .map_err(Error::Rejected)?;
    let mut reader = BufReader::new(file.take(end - HEADER.len() as u64));
    let mut known_inputs = HashSet::<Uuid>::new();
    let mut group_keys_by_id = HashMap::<Uuid, GroupInputKey>::new();
    let mut by_source = HashMap::<GroupInputKey, GroupInputFact>::new();
    let advance = |input_id: Uuid,
                   stage: GroupInputStage,
                   known: &HashSet<Uuid>,
                   keys: &HashMap<Uuid, GroupInputKey>,
                   sources: &mut HashMap<GroupInputKey, GroupInputFact>|
     -> Result<(), Error> {
        if !known.contains(&input_id) {
            return Err(Error::Corrupt);
        }
        if let Some(key) = keys.get(&input_id)
            && let Some(fact) = sources.get_mut(key)
        {
            match (fact.stage, stage) {
                (GroupInputStage::Terminal, _) => {}
                (_, GroupInputStage::Terminal) => fact.stage = GroupInputStage::Terminal,
                (GroupInputStage::Waiting, GroupInputStage::Dispatched) => {
                    fact.stage = GroupInputStage::Dispatched;
                }
                _ => {}
            }
        }
        Ok(())
    };
    while let Some(line) = read_line(&mut reader)? {
        let record: Record = serde_json::from_slice(&line).map_err(|_| Error::Corrupt)?;
        match record {
            Record::Input { id, .. }
            | Record::VoiceDelegation { id, .. }
            | Record::ImInput { id, .. } => {
                if !known_inputs.insert(id) {
                    return Err(Error::Corrupt);
                }
            }
            Record::ImDispatch { .. } | Record::ImDelivery { .. } => {}
            Record::GroupInput {
                id,
                input,
                progress_only,
                ..
            } => {
                if !known_inputs.insert(id) {
                    return Err(Error::Corrupt);
                }
                let key = (input.group_id, input.group_generation, input.event_id);
                let sender_actor_generation = match input.sender {
                    GroupInputSender::User => None,
                    GroupInputSender::Actor {
                        actor_generation, ..
                    } => Some(actor_generation),
                };
                if by_source
                    .insert(
                        key.clone(),
                        GroupInputFact {
                            input_id: id,
                            sender_actor_generation,
                            stage: if progress_only {
                                GroupInputStage::Terminal
                            } else {
                                GroupInputStage::Waiting
                            },
                        },
                    )
                    .is_some()
                {
                    return Err(Error::Corrupt);
                }
                group_keys_by_id.insert(id, key);
            }
            Record::GroupDispatch { input_id, .. } | Record::Receipt { input_id, .. } => {
                advance(
                    input_id,
                    GroupInputStage::Dispatched,
                    &known_inputs,
                    &group_keys_by_id,
                    &mut by_source,
                )?;
            }
            Record::NotStarted { input_id, .. } => {
                advance(
                    input_id,
                    GroupInputStage::Terminal,
                    &known_inputs,
                    &group_keys_by_id,
                    &mut by_source,
                )?;
            }
            Record::Result { input_ids, .. } => {
                if input_ids.is_empty() {
                    return Err(Error::Corrupt);
                }
                for input_id in input_ids {
                    advance(
                        input_id,
                        GroupInputStage::Terminal,
                        &known_inputs,
                        &group_keys_by_id,
                        &mut by_source,
                    )?;
                }
            }
            Record::Transcript { .. } => {}
        }
    }
    Ok(GroupInputStates { by_source })
}

pub(super) fn read_line(reader: &mut impl BufRead) -> Result<Option<Vec<u8>>, Error> {
    let mut line = Vec::new();
    let count = reader
        .by_ref()
        .take(MAX_LINE + 1)
        .read_until(b'\n', &mut line)
        .map_err(Error::Rejected)?;
    if count == 0 {
        return Ok(None);
    }
    if count as u64 > MAX_LINE || line.last() != Some(&b'\n') {
        return Err(Error::Corrupt);
    }
    Ok(Some(line))
}

pub(super) fn read_previous(file: &mut File, floor: u64, end: u64) -> Result<(u64, Record), Error> {
    const CHUNK: u64 = 64 * 1024;
    file.seek(SeekFrom::Start(end - 1))
        .map_err(Error::Rejected)?;
    let mut delimiter = [0];
    file.read_exact(&mut delimiter).map_err(Error::Rejected)?;
    if delimiter[0] != b'\n' {
        return Err(Error::Corrupt);
    }
    let mut position = end - 1;
    let mut suffix = Vec::new();
    let start = loop {
        if position <= floor {
            break floor;
        }
        let chunk_start = position.saturating_sub(CHUNK).max(floor);
        let mut chunk = vec![0; (position - chunk_start) as usize];
        file.seek(SeekFrom::Start(chunk_start))
            .map_err(Error::Rejected)?;
        file.read_exact(&mut chunk).map_err(Error::Rejected)?;
        if let Some(index) = chunk.iter().rposition(|byte| *byte == b'\n') {
            let mut line = chunk[index + 1..].to_vec();
            line.extend_from_slice(&suffix);
            suffix = line;
            break chunk_start + index as u64 + 1;
        }
        chunk.extend_from_slice(&suffix);
        suffix = chunk;
        if suffix.len() as u64 >= MAX_LINE {
            return Err(Error::Corrupt);
        }
        position = chunk_start;
    };
    if suffix.len() as u64 >= MAX_LINE {
        return Err(Error::Corrupt);
    }
    let record = serde_json::from_slice(&suffix).map_err(|_| Error::Corrupt)?;
    Ok((start, record))
}

#[cfg(unix)]
pub(super) fn sync_dir(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(not(unix))]
pub(super) fn sync_dir(_path: &Path) -> io::Result<()> {
    Ok(())
}
