//! Input registration, claiming, IM delivery, and voice delegation operations on `Store`.

use super::*;

impl Store {
    pub fn register_input(&self, id: Uuid, request: TextRequest) -> Result<Registration, Error> {
        self.register_input_with_quote(id, request)
            .map(|(status, _)| status)
    }

    /// Return only the excerpt kept in history, including on a retry.
    pub fn register_input_with_quote(
        &self,
        id: Uuid,
        request: TextRequest,
    ) -> Result<(Registration, Option<TextQuote>), Error> {
        self.register_input_for_dispatch(id, request)
            .map(|registration| (registration.status, registration.quote))
    }

    /// Resolve the referenced record in the same locked, Chet-scoped scan
    /// that checks the submitted ID. No second lookup or client text is needed.
    pub fn register_input_for_dispatch(
        &self,
        id: Uuid,
        request: TextRequest,
    ) -> Result<TextRegistration, Error> {
        self.register_input_with(id, request, |file, data| {
            file.write_all(data)?;
            file.sync_all()
        })
    }

    pub(super) fn register_input_with(
        &self,
        id: Uuid,
        mut request: TextRequest,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<TextRegistration, Error> {
        if id.is_nil() {
            return Err(Error::Invalid("an input ID is required"));
        }
        validate_text_request(&request).map_err(Error::Invalid)?;
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let mut existing = None;
        let mut quote = None;
        self.scan(|record| {
            if record.id() == id {
                match record {
                    Record::Input { request: prior, .. } if existing.is_none() => {
                        existing = Some(prior);
                    }
                    _ => return Err(Error::IdConflict),
                }
            } else if request.reply_to == Some(record.id()) {
                quote = record.into_text_quote();
            }
            Ok(())
        })?;
        if let Some(mut prior) = existing {
            // Compare only client-supplied fields, even if excerpt rules change.
            let saved = prior.quote.take();
            if prior != request {
                return Err(Error::IdConflict);
            }
            return Ok(TextRegistration {
                status: self.confirm_existing()?,
                quote: saved,
                model_quote: None,
            });
        }
        if request.reply_to.is_some() && quote.is_none() {
            return Err(Error::Invalid("invalid reply_to"));
        }
        let preview = quote.as_ref().map(TextQuote::preview);
        request.quote = preview.clone();
        self.append_with(
            &Record::Input {
                id,
                created_at: cccc_contracts::utc_now(),
                request,
            },
            write,
        )?;
        Ok(TextRegistration {
            status: Registration::Inserted,
            quote: preview,
            model_quote: quote.map(TextQuote::for_model),
        })
    }

    pub fn record_voice_delegation(
        &self,
        id: Uuid,
        delegation: VoiceDelegation,
    ) -> Result<Registration, Error> {
        if id.is_nil()
            || delegation.call_id.trim().is_empty()
            || delegation.call_id.len() > 128
            || delegation.delegation_id.trim().is_empty()
            || delegation.delegation_id.len() > 512
            || delegation.text.trim().is_empty()
            || delegation.text.len() > 32 * 1024
        {
            return Err(Error::Invalid("invalid Voice delegation"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let mut existing = false;
        self.scan(|record| {
            if record.id() == id {
                match record {
                    Record::VoiceDelegation {
                        delegation: prior, ..
                    } if prior == delegation && !existing => existing = true,
                    _ => return Err(Error::IdConflict),
                }
            }
            Ok(())
        })?;
        if existing {
            return self.confirm_existing();
        }
        self.append(&Record::VoiceDelegation {
            id,
            created_at: cccc_contracts::utc_now(),
            delegation,
        })?;
        Ok(Registration::Inserted)
    }

    /// Register a Group source at most once. The source fields are references
    /// supplied by the owner; this store does not authorize or inspect the
    /// Group ledger. The caller must validate them before admission.
    ///
    /// An `Existing` result is evidence of a prior record, not permission to
    /// replay model work. A caller that lost confirmation must reconcile any
    /// separate admission state before deciding what to do.
    pub fn register_group_input(&self, input: GroupInput) -> Result<(Uuid, Registration), Error> {
        self.register_group_input_with_mode(input, false)
    }

    pub fn register_group_input_with_mode(
        &self,
        input: GroupInput,
        progress_only: bool,
    ) -> Result<(Uuid, Registration), Error> {
        if progress_only && !matches!(input.sender, GroupInputSender::Actor { .. }) {
            return Err(Error::Invalid("only members can report progress"));
        }
        self.register_group_input_with(input, progress_only, |file, data| {
            file.write_all(data)?;
            file.sync_all()
        })
    }

    /// Claim one Group input before attempting Runtime admission. An uncertain
    /// append is reconciled by retrying this claim, never by resubmitting work.
    pub fn claim_group_input(&self, input_id: Uuid) -> Result<Registration, Error> {
        self.claim_group_input_with(input_id, |file, data| {
            file.write_all(data)?;
            file.sync_all()
        })
    }

    fn claim_group_input_with(
        &self,
        input_id: Uuid,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<Registration, Error> {
        if input_id.is_nil() {
            return Err(Error::Invalid("input ID is required"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let id = Uuid::new_v4();
        let mut found = false;
        let mut claimed = false;
        self.scan(|record| {
            if record.id() == id {
                return Err(Error::IdConflict);
            }
            match record {
                Record::GroupInput {
                    id,
                    progress_only: false,
                    ..
                } if id == input_id => found = true,
                Record::GroupDispatch {
                    input_id: prior, ..
                }
                | Record::Receipt {
                    input_id: prior, ..
                }
                | Record::NotStarted {
                    input_id: prior, ..
                } if prior == input_id => claimed = true,
                Record::Result { input_ids, .. } if input_ids.contains(&input_id) => claimed = true,
                _ => {}
            }
            Ok(())
        })?;
        if !found {
            return Err(Error::UnknownInput);
        }
        if claimed {
            return self.confirm_existing();
        }
        self.append_with(
            &Record::GroupDispatch {
                id,
                created_at: cccc_contracts::utc_now(),
                input_id,
            },
            write,
        )?;
        Ok(Registration::Inserted)
    }

    /// Register one private IM message once per provider delivery. A
    /// redelivery, or the same robot bound in another Group, returns the
    /// existing input; its Group label stays the first one recorded, and so do
    /// its attachments: downloads that came out differently on a redelivery
    /// are not a different message.
    pub fn register_im_input(&self, input: ImInput) -> Result<(Uuid, Registration), Error> {
        let valid = |value: &str| !value.is_empty() && value.trim() == value && value.len() <= 4096;
        if !valid(&input.platform)
            || !valid(&input.robot_code)
            || !valid(&input.chat_id)
            || !valid(&input.message_id)
            || !valid(&input.sender_id)
            || !valid(&input.group_id)
            || input.sender_name.len() > 4096
            || input.text.len() > 64 * 1024
            || (input.text.trim().is_empty() && !input.has_attachments)
            || (!input.attachments.is_empty() && !input.has_attachments)
            || input.attachments.len() > MAX_IM_ATTACHMENTS
            || input.attachments_failed as usize > MAX_IM_ATTACHMENTS
            || input.attachments.iter().any(|file| {
                !valid(&file.kind)
                    || !valid(&file.path)
                    || !valid(&file.sha256)
                    || file.title.len() > 4096
                    || file.mime_type.len() > 4096
            })
        {
            return Err(Error::Invalid("invalid IM input"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let id = Uuid::new_v4();
        let mut collision = false;
        let mut existing = None;
        self.scan(|record| {
            collision |= record.id() == id;
            if let Record::ImInput {
                id, input: prior, ..
            } = record
                && prior.platform == input.platform
                && prior.robot_code == input.robot_code
                && prior.message_id == input.message_id
            {
                let same_message = prior.chat_id == input.chat_id
                    && prior.sender_id == input.sender_id
                    && prior.text == input.text
                    && prior.has_attachments == input.has_attachments;
                if !same_message {
                    return Err(Error::IdConflict);
                }
                if existing.replace(id).is_some() {
                    return Err(Error::Corrupt);
                }
            }
            Ok(())
        })?;
        if let Some(id) = existing {
            return Ok((id, self.confirm_existing()?));
        }
        if collision {
            return Err(Error::IdConflict);
        }
        self.append(&Record::ImInput {
            id,
            created_at: cccc_contracts::utc_now(),
            input,
        })?;
        Ok((id, Registration::Inserted))
    }

    /// Claim one IM input before attempting Runtime admission. An uncertain
    /// append is reconciled by retrying this claim, never by resubmitting work.
    pub fn claim_im_input(&self, input_id: Uuid) -> Result<Registration, Error> {
        if input_id.is_nil() {
            return Err(Error::Invalid("input ID is required"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let id = Uuid::new_v4();
        let mut found = false;
        let mut claimed = false;
        self.scan(|record| {
            if record.id() == id {
                return Err(Error::IdConflict);
            }
            match record {
                Record::ImInput { id, .. } if id == input_id => found = true,
                Record::ImDispatch {
                    input_id: prior, ..
                }
                | Record::Receipt {
                    input_id: prior, ..
                }
                | Record::NotStarted {
                    input_id: prior, ..
                } if prior == input_id => claimed = true,
                Record::Result { input_ids, .. } if input_ids.contains(&input_id) => claimed = true,
                _ => {}
            }
            Ok(())
        })?;
        if !found {
            return Err(Error::UnknownInput);
        }
        if claimed {
            return self.confirm_existing();
        }
        self.append(&Record::ImDispatch {
            id,
            created_at: cccc_contracts::utc_now(),
            input_id,
        })?;
        Ok(Registration::Inserted)
    }

    /// Record the one delivery attempt for an IM input's answer. A later call
    /// for the same input confirms the first record instead of adding another.
    pub fn record_im_delivery(
        &self,
        input_id: Uuid,
        status: ImDeliveryStatus,
        error: String,
    ) -> Result<Registration, Error> {
        if input_id.is_nil() || error.len() > 4 * 1024 {
            return Err(Error::Invalid("invalid IM delivery"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let id = Uuid::new_v4();
        let mut found = false;
        let mut answered = false;
        let mut delivered = false;
        self.scan(|record| {
            if record.id() == id {
                return Err(Error::IdConflict);
            }
            match record {
                Record::ImInput { id, .. } if id == input_id => found = true,
                Record::Result { input_ids, .. } if input_ids.contains(&input_id) => {
                    answered = true
                }
                Record::NotStarted {
                    input_id: prior, ..
                } if prior == input_id => answered = true,
                Record::ImDelivery {
                    input_id: prior, ..
                } if prior == input_id => delivered = true,
                _ => {}
            }
            Ok(())
        })?;
        if !found {
            return Err(Error::UnknownInput);
        }
        if !answered {
            return Err(Error::Invalid("the IM input has no outcome to deliver"));
        }
        if delivered {
            return self.confirm_existing();
        }
        self.append(&Record::ImDelivery {
            id,
            created_at: cccc_contracts::utc_now(),
            input_id,
            status,
            error,
        })?;
        Ok(Registration::Inserted)
    }

    /// Settle as not started, with reason `cancelled`, every IM input from
    /// one chat that has no claim and no outcome yet, returning their IDs in
    /// history order. A claimed input is left alone, and a repeated call
    /// settles nothing more.
    pub fn cancel_waiting_im_inputs(
        &self,
        bridge_group_id: &str,
        chat_id: &str,
    ) -> Result<Vec<Uuid>, Error> {
        if bridge_group_id.trim().is_empty() || chat_id.trim().is_empty() {
            return Err(Error::Invalid("Group and chat are required"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let mut waiting: Vec<Uuid> = Vec::new();
        let mut settled = HashSet::new();
        self.scan(|record| {
            match record {
                Record::ImInput { id, input, .. }
                    if input.group_id == bridge_group_id && input.chat_id == chat_id =>
                {
                    waiting.push(id)
                }
                Record::ImDispatch { input_id, .. }
                | Record::Receipt { input_id, .. }
                | Record::NotStarted { input_id, .. } => {
                    settled.insert(input_id);
                }
                Record::Result { input_ids, .. } => settled.extend(input_ids),
                _ => {}
            }
            Ok(())
        })?;
        waiting.retain(|id| !settled.contains(id));
        for input_id in &waiting {
            self.append(&Record::NotStarted {
                id: Uuid::new_v4(),
                created_at: cccc_contracts::utc_now(),
                input_id: *input_id,
                reason: StartFailure::Cancelled,
            })?;
        }
        Ok(waiting)
    }

    /// IM inputs still waiting for the Runtime, and finished ones whose
    /// outcome has not been delivered back to their chat, in history order.
    pub fn im_work(&self) -> Result<ImWork, Error> {
        let mut inputs: Vec<(Uuid, ImInput)> = Vec::new();
        let mut claimed = HashSet::new();
        let mut delivered = HashSet::new();
        let mut outcomes: HashMap<Uuid, ImOutcome> = HashMap::new();
        let Some((_lock, mut file)) = self.reader()? else {
            return Ok(ImWork::default());
        };
        let end = complete_end(&mut file)?;
        file.seek(SeekFrom::Start(HEADER.len() as u64))
            .map_err(Error::Rejected)?;
        let mut reader = BufReader::new(file.take(end - HEADER.len() as u64));
        while let Some(line) = read_line(&mut reader)? {
            let record: Record = serde_json::from_slice(&line).map_err(|_| Error::Corrupt)?;
            match record {
                Record::ImInput { id, input, .. } => inputs.push((id, input)),
                Record::ImDispatch { input_id, .. } | Record::Receipt { input_id, .. } => {
                    claimed.insert(input_id);
                }
                Record::NotStarted {
                    input_id, reason, ..
                } => {
                    claimed.insert(input_id);
                    outcomes.insert(input_id, ImOutcome::NotStarted(reason));
                }
                Record::Result {
                    id,
                    input_ids,
                    outcome,
                    ..
                } => {
                    for input_id in input_ids {
                        claimed.insert(input_id);
                        outcomes.insert(input_id, ImOutcome::Result(id, outcome.clone()));
                    }
                }
                Record::ImDelivery { input_id, .. } => {
                    delivered.insert(input_id);
                }
                _ => {}
            }
        }
        let mut work = ImWork::default();
        for (id, input) in inputs {
            if !claimed.contains(&id) {
                work.waiting.push((id, input));
            } else if !delivered.contains(&id)
                && let Some(outcome) = outcomes.remove(&id)
            {
                work.undelivered.push((id, input, outcome));
            }
        }
        Ok(work)
    }

    fn register_group_input_with(
        &self,
        input: GroupInput,
        progress_only: bool,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<(Uuid, Registration), Error> {
        let valid = |value: &str| !value.is_empty() && value.trim() == value && value.len() <= 4096;
        if !valid(&input.group_id)
            || !valid(&input.group_generation)
            || input.group_generation == "legacy:"
            || !valid(&input.event_id)
            || input
                .reply_to
                .as_ref()
                .is_some_and(|parent| !valid(parent) || parent == &input.event_id)
            || match &input.sender {
                GroupInputSender::User => false,
                GroupInputSender::Actor {
                    actor_id,
                    actor_generation,
                } => !valid(actor_id) || !valid(actor_generation) || actor_generation == "legacy:",
            }
        {
            return Err(Error::Invalid("invalid Group input source"));
        }
        let mut lock = self.writer()?;
        self.initialize(&mut lock)?;
        let id = Uuid::new_v4();
        let mut collision = false;
        let mut existing = None;
        self.scan(|record| {
            collision |= record.id() == id;
            if let Record::GroupInput {
                id,
                input: prior,
                progress_only: prior_progress,
                ..
            } = record
                && prior.group_id == input.group_id
                && prior.group_generation == input.group_generation
                && prior.event_id == input.event_id
            {
                if prior != input || prior_progress != progress_only {
                    return Err(Error::IdConflict);
                }
                if existing.replace(id).is_some() {
                    return Err(Error::Corrupt);
                }
            }
            Ok(())
        })?;
        if let Some(id) = existing {
            return Ok((id, self.confirm_existing()?));
        }
        if collision {
            return Err(Error::IdConflict);
        }
        self.append_with(
            &Record::GroupInput {
                id,
                created_at: cccc_contracts::utc_now(),
                input,
                progress_only,
            },
            write,
        )?;
        Ok((id, Registration::Inserted))
    }
}
