//! Outcome/receipt/transcript recording, pagination, and state queries on `Store`.

use super::*;

impl Store {
    pub fn record_result(
        &self,
        id: Uuid,
        input_ids: Vec<Uuid>,
        outcome: Outcome,
    ) -> Result<Registration, Error> {
        let inputs: HashSet<_> = input_ids.iter().copied().collect();
        if id.is_nil() || inputs.is_empty() || inputs.len() > 32 || inputs.len() != input_ids.len()
        {
            return Err(Error::Invalid("distinct input IDs are required"));
        }
        if outcome.generation.trim().is_empty()
            || outcome.turn_id.trim().is_empty()
            || outcome.status.trim().is_empty()
            || outcome.text.len() > 32 * 1024
            || outcome.error.len() > 4 * 1024
        {
            return Err(Error::Invalid("invalid result"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let mut found = HashSet::new();
        let mut existing = false;
        self.scan(|record| {
            match record {
                Record::Result {
                    id: prior_id,
                    input_ids: prior_inputs,
                    outcome: prior,
                    ..
                } if prior_id == id => {
                    if prior_inputs == input_ids && prior == outcome && !existing {
                        existing = true;
                    } else {
                        return Err(Error::IdConflict);
                    }
                }
                other if other.id() == id => return Err(Error::IdConflict),
                Record::Input { id, .. } if inputs.contains(&id) => {
                    found.insert(id);
                }
                Record::VoiceDelegation { id, .. } if inputs.contains(&id) => {
                    found.insert(id);
                }
                Record::GroupInput { id, .. } | Record::ImInput { id, .. }
                    if inputs.contains(&id) =>
                {
                    found.insert(id);
                }
                Record::Result { input_ids, .. }
                    if input_ids.iter().any(|id| inputs.contains(id)) =>
                {
                    return Err(Error::OutcomeConflict);
                }
                Record::NotStarted { input_id, .. } if inputs.contains(&input_id) => {
                    return Err(Error::OutcomeConflict);
                }
                _ => {}
            }
            Ok(())
        })?;
        if found != inputs {
            return Err(Error::UnknownInput);
        }
        if existing {
            return self.confirm_existing();
        }
        self.append(&Record::Result {
            id,
            created_at: cccc_contracts::utc_now(),
            input_ids,
            outcome,
        })?;
        Ok(Registration::Inserted)
    }

    pub fn record_receipt(
        &self,
        id: Uuid,
        input_id: Uuid,
        receipt: Receipt,
    ) -> Result<Registration, Error> {
        if id.is_nil()
            || input_id.is_nil()
            || receipt.generation.trim().is_empty()
            || receipt.turn_id.trim().is_empty()
            || receipt.generation.len() > 256
            || receipt.turn_id.len() > 256
        {
            return Err(Error::Invalid("invalid Runtime receipt"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let mut found = false;
        let mut existing = false;
        self.scan(|record| {
            match record {
                Record::Receipt {
                    id: prior_id,
                    input_id: prior_input,
                    receipt: prior,
                    ..
                } if prior_id == id => {
                    if prior_input == input_id && prior == receipt && !existing {
                        existing = true;
                    } else {
                        return Err(Error::IdConflict);
                    }
                }
                other if other.id() == id => return Err(Error::IdConflict),
                Record::Input { id, .. } if id == input_id => found = true,
                Record::VoiceDelegation { id, .. } if id == input_id => found = true,
                Record::GroupInput { id, .. } | Record::ImInput { id, .. } if id == input_id => {
                    found = true
                }
                Record::Receipt {
                    input_id: prior, ..
                } if prior == input_id => {
                    return Err(Error::ReceiptConflict);
                }
                Record::NotStarted {
                    input_id: prior, ..
                } if prior == input_id => {
                    return Err(Error::OutcomeConflict);
                }
                _ => {}
            }
            Ok(())
        })?;
        if !found {
            return Err(Error::UnknownInput);
        }
        if existing {
            return self.confirm_existing();
        }
        self.append(&Record::Receipt {
            id,
            created_at: cccc_contracts::utc_now(),
            input_id,
            receipt,
        })?;
        Ok(Registration::Inserted)
    }

    pub fn record_not_started(
        &self,
        id: Uuid,
        input_id: Uuid,
        reason: StartFailure,
    ) -> Result<Registration, Error> {
        if id.is_nil() || input_id.is_nil() {
            return Err(Error::Invalid("input and event IDs are required"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let mut found = false;
        let mut group_input = false;
        let mut existing = false;
        self.scan(|record| {
            match record {
                Record::NotStarted {
                    id: prior_id,
                    input_id: prior_input,
                    reason: prior_reason,
                    ..
                } if prior_id == id => {
                    if prior_input == input_id && prior_reason == reason && !existing {
                        existing = true;
                    } else {
                        return Err(Error::IdConflict);
                    }
                }
                other if other.id() == id => return Err(Error::IdConflict),
                Record::Input { id, .. } if id == input_id => found = true,
                Record::VoiceDelegation { id, .. } if id == input_id => found = true,
                Record::GroupInput { id, .. } if id == input_id => {
                    found = true;
                    group_input = true;
                }
                Record::ImInput { id, .. } if id == input_id => found = true,
                Record::GroupDispatch {
                    input_id: prior, ..
                } if prior == input_id && reason == StartFailure::SourceUnavailable => {
                    // Another owner may have claimed this input after a
                    // revalidation snapshot. Only a pre-claim source failure
                    // is known not to have reached the Runtime.
                    return Err(Error::OutcomeConflict);
                }
                Record::NotStarted {
                    input_id: prior, ..
                }
                | Record::Receipt {
                    input_id: prior, ..
                } if prior == input_id => {
                    return Err(Error::OutcomeConflict);
                }
                Record::Result { input_ids, .. } if input_ids.contains(&input_id) => {
                    return Err(Error::OutcomeConflict);
                }
                _ => {}
            }
            Ok(())
        })?;
        if !found {
            return Err(Error::UnknownInput);
        }
        if reason == StartFailure::SourceUnavailable && !group_input {
            return Err(Error::Invalid("source failure requires a Group input"));
        }
        if existing {
            return self.confirm_existing();
        }
        self.append(&Record::NotStarted {
            id,
            created_at: cccc_contracts::utc_now(),
            input_id,
            reason,
        })?;
        Ok(Registration::Inserted)
    }

    pub fn record_transcript(
        &self,
        id: Uuid,
        transcript: Transcript,
    ) -> Result<Registration, Error> {
        if id.is_nil()
            || transcript.call_id.trim().is_empty()
            || transcript.turn_id.trim().is_empty()
            || transcript.call_id.len() > 128
            || transcript.turn_id.len() > 256
            || transcript.seq == 0
            || transcript.text.len() > 32 * 1024
            || (transcript.complete && !transcript.final_update)
        {
            return Err(Error::Invalid("invalid transcript update"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let mut existing = false;
        self.scan(|record| {
            match record {
                Record::Transcript {
                    id: prior_id,
                    transcript: prior,
                    ..
                } if prior_id == id => {
                    if prior == transcript && !existing {
                        existing = true;
                    } else {
                        return Err(Error::IdConflict);
                    }
                }
                Record::Transcript {
                    transcript: prior, ..
                } if prior.call_id == transcript.call_id
                    && (prior.turn_id == transcript.turn_id || prior.seq == transcript.seq) =>
                {
                    return Err(Error::IdConflict);
                }
                other if other.id() == id => return Err(Error::IdConflict),
                _ => {}
            }
            Ok(())
        })?;
        if existing {
            return self.confirm_existing();
        }
        self.append(&Record::Transcript {
            id,
            created_at: cccc_contracts::utc_now(),
            transcript,
        })?;
        Ok(Registration::Inserted)
    }

    /// Read a bounded suffix. Opening an unused history does not create files.
    /// Only visited records are validated; older pages are checked when read.
    pub fn page(&self, before: Option<u64>, limit: usize) -> Result<Page, Error> {
        if !(1..=100).contains(&limit) {
            return Err(Error::Invalid("page limit must be 1..=100"));
        }
        let Some((_lock, mut file)) = self.reader()? else {
            return Ok(Page {
                records: vec![],
                before: None,
                head: 0,
            });
        };
        let floor = HEADER.len() as u64;
        let length = complete_end(&mut file)?;
        let mut end = before.unwrap_or(length);
        if end < floor || end > length {
            return Err(Error::Invalid("invalid history cursor"));
        }
        if before.is_some() {
            file.seek(SeekFrom::Start(end - 1))
                .map_err(Error::Rejected)?;
            let mut boundary = [0];
            file.read_exact(&mut boundary).map_err(Error::Rejected)?;
            if boundary[0] != b'\n' {
                return Err(Error::Invalid("history cursor is not a record boundary"));
            }
        }
        let mut rows = Vec::new();
        let mut bytes = 0;
        let mut more = false;
        while end > floor {
            let record_end = end;
            let (start, record) = read_previous(&mut file, floor, end)?;
            end = start;
            let record_bytes = record_end - start;
            if rows.len() == limit || (!rows.is_empty() && bytes + record_bytes > MAX_PAGE_BYTES) {
                more = true;
                break;
            }
            bytes += record_bytes;
            rows.push((start, record));
        }
        let before = if more {
            rows.last().map(|row| row.0)
        } else {
            None
        };
        rows.reverse();
        Ok(Page {
            records: rows.into_iter().map(|(_, record)| record).collect(),
            before,
            head: length,
        })
    }

    /// Read new facts after a previously returned byte boundary. The cursor
    /// advances only through records actually returned to the caller.
    pub fn after(&self, after: u64, limit: usize) -> Result<ForwardPage, Error> {
        self.after_at_least(after, 0, limit)
    }

    /// Validate the stored cursor even when a call starts at a later boundary.
    pub(crate) fn after_at_least(
        &self,
        after: u64,
        minimum: u64,
        limit: usize,
    ) -> Result<ForwardPage, Error> {
        if !(1..=100).contains(&limit) {
            return Err(Error::Invalid("page limit must be 1..=100"));
        }
        let Some((_lock, mut file)) = self.reader()? else {
            return if after == 0 && minimum == 0 {
                Ok(ForwardPage {
                    records: vec![],
                    next: 0,
                    has_more: false,
                })
            } else {
                Err(Error::Invalid("invalid history cursor"))
            };
        };
        let floor = HEADER.len() as u64;
        let length = complete_end(&mut file)?;
        let mut start = if after == 0 { floor } else { after };
        seek_after_boundary(&mut file, start, floor, length)?;
        if minimum > start {
            seek_after_boundary(&mut file, minimum, floor, length)?;
            start = minimum;
        }
        let mut reader = BufReader::new(file.take(length - start));
        let mut records = Vec::new();
        let mut next = start;
        let mut bytes = 0_u64;
        while records.len() < limit && next < length {
            let Some(line) = read_line(&mut reader)? else {
                return Err(Error::Corrupt);
            };
            let line_len = line.len() as u64;
            if !records.is_empty() && bytes + line_len > MAX_PAGE_BYTES {
                break;
            }
            records.push(serde_json::from_slice(&line).map_err(|_| Error::Corrupt)?);
            next += line_len;
            bytes += line_len;
        }
        Ok(ForwardPage {
            records,
            next,
            has_more: next < length,
        })
    }

    /// Resolve Group inputs referenced by a page of facts with one history
    /// scan. Other input kinds are intentionally omitted.
    pub fn find_group_inputs(&self, ids: &HashSet<Uuid>) -> Result<Vec<Record>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let Some((_lock, mut file)) = self.reader()? else {
            return Ok(Vec::new());
        };
        let end = complete_end(&mut file)?;
        file.seek(SeekFrom::Start(HEADER.len() as u64))
            .map_err(Error::Rejected)?;
        let mut reader = BufReader::new(file.take(end - HEADER.len() as u64));
        let mut seen = HashSet::new();
        let mut records = Vec::new();
        while let Some(line) = read_line(&mut reader)? {
            let record: Record = serde_json::from_slice(&line).map_err(|_| Error::Corrupt)?;
            if ids.contains(&record.id()) {
                if !seen.insert(record.id()) {
                    return Err(Error::Corrupt);
                }
                if matches!(record, Record::GroupInput { .. }) {
                    records.push(record);
                }
            }
        }
        Ok(records)
    }

    /// Reconcile an uncertain submission by its original ID without replaying it.
    pub fn find_input(&self, id: Uuid) -> Result<Option<Vec<Record>>, Error> {
        if id.is_nil() {
            return Err(Error::Invalid("input ID is required"));
        }
        let Some((_lock, mut file)) = self.reader()? else {
            return Ok(None);
        };
        let end = complete_end(&mut file)?;
        file.seek(SeekFrom::Start(HEADER.len() as u64))
            .map_err(Error::Rejected)?;
        let mut reader = BufReader::new(file.take(end - HEADER.len() as u64));
        let mut found = false;
        let mut records = Vec::new();
        while let Some(line) = read_line(&mut reader)? {
            let record: Record = serde_json::from_slice(&line).map_err(|_| Error::Corrupt)?;
            let related = match &record {
                Record::Input { id: input, .. } if *input == id => {
                    if found {
                        return Err(Error::Corrupt);
                    }
                    found = true;
                    true
                }
                Record::VoiceDelegation { id: input, .. } if *input == id => {
                    if found {
                        return Err(Error::Corrupt);
                    }
                    found = true;
                    true
                }
                Record::GroupInput { id: input, .. } if *input == id => {
                    if found {
                        return Err(Error::Corrupt);
                    }
                    found = true;
                    true
                }
                Record::ImInput { id: input, .. } if *input == id => {
                    if found {
                        return Err(Error::Corrupt);
                    }
                    found = true;
                    true
                }
                Record::GroupDispatch { input_id, .. }
                | Record::ImDispatch { input_id, .. }
                | Record::ImDelivery { input_id, .. } => *input_id == id,
                Record::Receipt { input_id, .. } => *input_id == id,
                Record::NotStarted { input_id, .. } => *input_id == id,
                Record::Result { input_ids, .. } => input_ids.contains(&id),
                _ => false,
            };
            if related {
                records.push(record);
            }
        }
        if found {
            Ok(Some(records))
        } else if records.is_empty() {
            Ok(None)
        } else {
            Err(Error::Corrupt)
        }
    }

    /// Read-only projection of Group inputs and their stages for summary views.
    /// Reuses the shared lock and dual-file integrity checks of `reader()`, but
    /// uses a non-blocking shared lock so summary polling never waits behind a
    /// concurrent writer: when the lock is contended, the last confirmed cache
    /// entry for this same Home is reused, or an error is returned if none exists.
    pub fn try_group_input_states(&self) -> Result<Arc<GroupInputStates>, Error> {
        let journal = self.journal();
        let opened = match self.reader_with_lock(true) {
            Ok(opened) => opened,
            Err(Error::Rejected(error)) if is_lock_contended(&error) => {
                if let Some(cached) = cached_states_for(&journal) {
                    return Ok(cached.states);
                }
                return Err(Error::Rejected(error));
            }
            Err(error) => {
                if matches!(error, Error::Corrupt) {
                    invalidate_cached_states(&journal);
                }
                return Err(error);
            }
        };
        let Some((_lock, mut file)) = opened else {
            invalidate_cached_states(&journal);
            return Ok(Arc::new(GroupInputStates::default()));
        };
        let metadata = file.metadata().map_err(Error::Rejected)?;
        let end = match complete_end(&mut file) {
            Ok(end) => end,
            Err(error) => {
                if matches!(error, Error::Corrupt) {
                    invalidate_cached_states(&journal);
                }
                return Err(error);
            }
        };
        let fingerprint = JournalFingerprint {
            identity: file_identity(&file, &metadata).map_err(Error::Rejected)?,
            len: metadata.len(),
            modified_nanos: modified_nanos(&metadata),
            complete_end: end,
        };
        if let Some(cached) = cached_states_for(&journal)
            && cached.fingerprint == fingerprint
        {
            return Ok(cached.states);
        }
        let scanned = scan_group_input_states(&mut file, end);
        match scanned {
            Ok(states) => {
                let states = Arc::new(states);
                store_cached_states(
                    &journal,
                    CachedGroupInputStates {
                        fingerprint,
                        states: Arc::clone(&states),
                    },
                );
                Ok(states)
            }
            Err(error) => {
                if matches!(error, Error::Corrupt) {
                    invalidate_cached_states(&journal);
                }
                Err(error)
            }
        }
    }
}
