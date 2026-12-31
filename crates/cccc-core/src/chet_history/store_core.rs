//! Core `Store` handle, journal fingerprint cache, initialization, and low-level I/O helpers.

use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct JournalFingerprint {
    pub(super) identity: (u64, u64),
    pub(super) len: u64,
    pub(super) modified_nanos: u128,
    pub(super) complete_end: u64,
}

#[derive(Clone)]
pub(super) struct CachedGroupInputStates {
    pub(super) fingerprint: JournalFingerprint,
    pub(super) states: Arc<GroupInputStates>,
}

const GROUP_INPUT_STATE_CACHE_HOMES: usize = 8;

fn group_input_state_cache() -> &'static Mutex<VecDeque<(PathBuf, CachedGroupInputStates)>> {
    static CACHE: OnceLock<Mutex<VecDeque<(PathBuf, CachedGroupInputStates)>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

pub(super) fn cached_states_for(journal: &Path) -> Option<CachedGroupInputStates> {
    let cache = group_input_state_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache
        .iter()
        .find(|(path, _)| path == journal)
        .map(|(_, entry)| entry.clone())
}

pub(super) fn store_cached_states(journal: &Path, entry: CachedGroupInputStates) {
    let mut cache = group_input_state_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(pos) = cache.iter().position(|(path, _)| path == journal) {
        cache.remove(pos);
    }
    cache.push_back((journal.to_path_buf(), entry));
    while cache.len() > GROUP_INPUT_STATE_CACHE_HOMES {
        cache.pop_front();
    }
}

pub(super) fn invalidate_cached_states(journal: &Path) {
    let mut cache = group_input_state_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(pos) = cache.iter().position(|(path, _)| path == journal) {
        cache.remove(pos);
    }
}

#[cfg(unix)]
pub(super) fn file_identity(_file: &File, metadata: &Metadata) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
pub(super) fn file_identity(file: &File, _metadata: &Metadata) -> io::Result<(u64, u64)> {
    use std::hash::{Hash, Hasher};
    let handle = same_file::Handle::from_file(file.try_clone()?)?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    handle.hash(&mut hash);
    Ok((hash.finish(), 0))
}

pub(super) fn modified_nanos(metadata: &Metadata) -> u128 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos())
}

pub(super) fn is_lock_contended(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::WouldBlock || error.kind() == fs2::lock_contended_error().kind()
}

pub struct Store {
    pub(super) home: PathBuf,
    pub(super) root: PathBuf,
}

impl Store {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        let root = home.join("state").join("chet");
        Self { home, root }
    }

    /// The conversation of the Chet that `home` is scoped to.
    pub fn for_home(home: &crate::HomeLayout) -> Self {
        if let Some(id) = home.session() {
            return Self {
                home: home.root().to_path_buf(),
                root: crate::chet_sessions::state_dir(home, id),
            };
        }
        match home.chet() {
            Some(id) => Self {
                home: home.root().to_path_buf(),
                root: crate::chets::state_dir(home, id),
            },
            None => Self::new(home.root()),
        }
    }

    pub(super) fn journal(&self) -> PathBuf {
        self.root.join("history.jsonl")
    }

    pub(super) fn lock_path(&self) -> PathBuf {
        self.root.join("history.lock")
    }

    pub(super) fn writer(&self) -> Result<File, Error> {
        ensure_child(&self.home, "state").map_err(Error::Rejected)?;
        // A further Chet's directory exists from its creation on.
        if self.root == self.home.join("state").join("chet") {
            ensure_child(&self.home.join("state"), "chet").map_err(Error::Rejected)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(self.lock_path()).map_err(Error::Rejected)?;
        file.lock_exclusive().map_err(Error::Rejected)?;
        Ok(file)
    }

    pub(super) fn initialize(&self, lock: &mut File) -> Result<(), Error> {
        let initialized = marker(lock)?;
        let mut file = match OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.journal())
        {
            Ok(mut file) if initialized => {
                check_header(&mut file)?;
                file
            }
            Ok(mut file) => {
                // Before the initialization marker is complete no record may
                // have been appended. Only repair a prefix of the header.
                let length = file.metadata().map_err(Error::Rejected)?.len();
                if length > HEADER.len() as u64 {
                    return Err(Error::Corrupt);
                }
                let mut bytes = vec![0; length as usize];
                file.read_exact(&mut bytes).map_err(Error::Rejected)?;
                if !HEADER.starts_with(&bytes) {
                    return Err(Error::Corrupt);
                }
                file.write_all(&HEADER[bytes.len()..])
                    .and_then(|()| file.sync_all())
                    .and_then(|()| sync_dir(&self.root))
                    .map_err(Error::Unknown)?;
                file
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound && initialized => {
                return Err(Error::Corrupt);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut options = OpenOptions::new();
                options.create_new(true).read(true).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options.open(self.journal()).map_err(Error::Rejected)?;
                file.write_all(HEADER)
                    .and_then(|()| file.sync_all())
                    .and_then(|()| sync_dir(&self.root))
                    .map_err(Error::Unknown)?;
                file
            }
            Err(error) => return Err(Error::Rejected(error)),
        };
        if !initialized {
            lock.seek(SeekFrom::Start(0)).map_err(Error::Rejected)?;
            lock.write_all(INITIALIZED).map_err(Error::Unknown)?;
        }
        // Reconfirm a prior complete marker whose sync acknowledgement was lost.
        lock.sync_all()
            .and_then(|()| sync_dir(&self.root))
            .map_err(Error::Unknown)?;

        // A writer holds the exclusive lock until an append has completed.
        // An unterminated suffix left by an interrupted writer was never an
        // acknowledged record. Validate the preceding records before trimming.
        let end = complete_end(&mut file)?;
        if end < file.metadata().map_err(Error::Rejected)?.len() {
            file.seek(SeekFrom::Start(HEADER.len() as u64))
                .map_err(Error::Rejected)?;
            let mut reader = BufReader::new((&mut file).take(end - HEADER.len() as u64));
            while let Some(line) = read_line(&mut reader)? {
                let _: Record = serde_json::from_slice(&line).map_err(|_| Error::Corrupt)?;
            }
            file.set_len(end)
                .and_then(|()| file.sync_all())
                .map_err(Error::Unknown)?;
        }
        Ok(())
    }

    /// Start `target`, which must be unused, with this conversation up to and including
    /// the turn of `record_id`, a user message or a reply. Inputs whose turn had not ended
    /// by then are left out, so nothing in the copy is still waiting for work.
    pub fn branch_into(&self, target: &Self, record_id: Uuid) -> Result<(), Error> {
        let mut records = Vec::new();
        if let Some(_reader) = self.reader()? {
            self.scan(|record| {
                records.push(record);
                Ok(())
            })?;
        }
        let ends = |record: &Record, input: &Uuid| match record {
            Record::Result { input_ids, .. } => input_ids.contains(input),
            Record::NotStarted { input_id, .. } => input_id == input,
            _ => false,
        };
        let at = records
            .iter()
            .position(|record| record.id() == record_id)
            .ok_or(Error::UnknownInput)?;
        let last = match &records[at] {
            Record::Result { .. } | Record::Transcript { .. } => at,
            Record::Input { id, .. }
            | Record::VoiceDelegation { id, .. }
            | Record::GroupInput { id, .. }
            | Record::ImInput { id, .. } => records
                .iter()
                .position(|record| ends(record, id))
                .ok_or(Error::BranchNotReady)?,
            _ => return Err(Error::UnknownInput),
        };
        records.truncate(last + 1);
        let ended: HashSet<Uuid> = records
            .iter()
            .flat_map(|record| match record {
                Record::Result { input_ids, .. } => input_ids.clone(),
                Record::NotStarted { input_id, .. } => vec![*input_id],
                _ => Vec::new(),
            })
            .collect();
        records.retain(|record| match record {
            Record::Input { id, .. }
            | Record::VoiceDelegation { id, .. }
            | Record::GroupInput { id, .. }
            | Record::ImInput { id, .. } => ended.contains(id),
            Record::GroupDispatch { input_id, .. }
            | Record::ImDispatch { input_id, .. }
            | Record::ImDelivery { input_id, .. }
            | Record::Receipt { input_id, .. } => ended.contains(input_id),
            Record::Result { .. } | Record::NotStarted { .. } | Record::Transcript { .. } => true,
        });
        let mut data = Vec::new();
        for record in &records {
            serde_json::to_writer(&mut data, record)
                .map_err(|_| Error::Invalid("cannot encode"))?;
            data.push(b'\n');
        }
        let mut lock = target.writer()?;
        target.initialize(&mut lock)?;
        let mut file = OpenOptions::new()
            .append(true)
            .open(target.journal())
            .map_err(Error::Rejected)?;
        if file.metadata().map_err(Error::Rejected)?.len() != HEADER.len() as u64 {
            return Err(Error::IdConflict);
        }
        file.write_all(&data)
            .and_then(|()| file.sync_all())
            .and_then(|()| sync_dir(&target.root))
            .map_err(Error::Unknown)
    }

    /// The newest answer, not counting memory upkeep, if it is among the last records.
    pub fn latest_result(&self) -> Result<Option<Uuid>, Error> {
        let mut before = None;
        for _ in 0..10 {
            let page = self.page(before, 10)?;
            let found = page.records.iter().rev().find_map(|record| match record {
                Record::Result { id, input_ids, .. }
                    if !input_ids
                        .iter()
                        .all(|id| OwnInput::of(*id) == Some(OwnInput::MemoryUpkeep)) =>
                {
                    Some(*id)
                }
                _ => None,
            });
            before = page.before;
            if found.is_some() || before.is_none() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// What was said before the input `except`, oldest first, for a Runtime that starts
    /// without its own copy of the conversation. At most `max_bytes`, the newest kept.
    pub fn earlier_text(&self, except: Uuid, max_bytes: usize) -> Result<Vec<TextQuote>, Error> {
        let mut said = Vec::new();
        let mut left = max_bytes;
        let mut before = None;
        loop {
            let page = self.page(before, 100)?;
            for record in page.records.into_iter().rev() {
                let quote = match record {
                    Record::Input { id, .. } if id == except => None,
                    // Upkeep and the like: nobody asked for these.
                    Record::Result { input_ids, .. }
                        if input_ids.iter().all(|id| OwnInput::of(*id).is_some()) =>
                    {
                        None
                    }
                    Record::VoiceDelegation { delegation, .. } => Some(TextQuote {
                        role: TranscriptRole::User,
                        text: delegation.text,
                    }),
                    Record::ImInput { input, .. } => Some(TextQuote {
                        role: TranscriptRole::User,
                        text: input.text,
                    }),
                    record => record.into_text_quote(),
                };
                let Some(mut quote) = quote.filter(|quote| !quote.text.trim().is_empty()) else {
                    continue;
                };
                if quote.text.len() > left {
                    // The end of a message says most about what came next.
                    if left > 0 {
                        let start = quote.text.ceil_char_boundary(quote.text.len() - left);
                        quote.text = format!("…{}", &quote.text[start..]);
                        said.push(quote);
                    }
                    said.reverse();
                    return Ok(said);
                }
                left -= quote.text.len();
                said.push(quote);
            }
            before = page.before;
            if before.is_none() {
                said.reverse();
                return Ok(said);
            }
        }
    }

    pub(super) fn reader(&self) -> Result<Option<(File, File)>, Error> {
        self.reader_with_lock(false)
    }

    pub(super) fn reader_with_lock(
        &self,
        nonblocking: bool,
    ) -> Result<Option<(File, File)>, Error> {
        self.finish_reader_open(File::open(self.lock_path()), nonblocking)
    }

    pub(super) fn finish_reader_open(
        &self,
        opened: io::Result<File>,
        nonblocking: bool,
    ) -> Result<Option<(File, File)>, Error> {
        let mut lock = match opened {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match (
                    fs::symlink_metadata(self.lock_path()),
                    fs::symlink_metadata(self.journal()),
                ) {
                    (Err(lock_error), Err(journal_error))
                        if lock_error.kind() == io::ErrorKind::NotFound
                            && journal_error.kind() == io::ErrorKind::NotFound =>
                    {
                        return Ok(None);
                    }
                    (Err(error), _) if error.kind() != io::ErrorKind::NotFound => {
                        return Err(Error::Rejected(error));
                    }
                    (_, Err(error)) if error.kind() != io::ErrorKind::NotFound => {
                        return Err(Error::Rejected(error));
                    }
                    // The first writer creates the lock before the journal and can
                    // race either lookup. Reopen once and take the usual shared lock.
                    _ => match File::open(self.lock_path()) {
                        Ok(lock) => lock,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            return Err(Error::Corrupt);
                        }
                        Err(error) => return Err(Error::Rejected(error)),
                    },
                }
            }
            Err(error) => return Err(Error::Rejected(error)),
        };
        if nonblocking {
            FileExt::try_lock_shared(&lock).map_err(Error::Rejected)?;
        } else {
            FileExt::lock_shared(&lock).map_err(Error::Rejected)?;
        }
        let initialized = marker(&mut lock)?;
        let mut file = match File::open(self.journal()) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !initialized => {
                return Ok(None);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Error::Corrupt),
            Err(error) => return Err(Error::Rejected(error)),
        };
        if !initialized {
            let length = file.metadata().map_err(Error::Rejected)?.len();
            if length > HEADER.len() as u64 {
                return Err(Error::Corrupt);
            }
            let mut bytes = vec![0; length as usize];
            file.read_exact(&mut bytes).map_err(Error::Rejected)?;
            return if HEADER.starts_with(&bytes) {
                Ok(None)
            } else {
                Err(Error::Corrupt)
            };
        }
        check_header(&mut file)?;
        Ok(Some((lock, file)))
    }

    pub(super) fn scan(
        &self,
        mut visit: impl FnMut(Record) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut file = File::open(self.journal()).map_err(Error::Rejected)?;
        check_header(&mut file)?;
        let mut reader = BufReader::new(file);
        while let Some(line) = read_line(&mut reader)? {
            visit(serde_json::from_slice(&line).map_err(|_| Error::Corrupt)?)?;
        }
        Ok(())
    }

    pub(super) fn append(&self, record: &Record) -> Result<(), Error> {
        self.append_with(record, |file, data| {
            file.write_all(data)?;
            file.sync_all()
        })
    }

    pub(super) fn append_with(
        &self,
        record: &Record,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<(), Error> {
        let mut data = serde_json::to_vec(record).map_err(|_| Error::Invalid("cannot encode"))?;
        data.push(b'\n');
        if data.len() as u64 > MAX_LINE {
            return Err(Error::Invalid("history record is too large"));
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.journal())
            .map_err(Error::Rejected)?;
        // The caller holds the exclusive history lock across this write.
        // A regular writable handle also permits rollback on Windows.
        let start = file.seek(SeekFrom::End(0)).map_err(Error::Rejected)?;
        if let Err(error) = write(&mut file, &data) {
            // A complete line may already be durable despite a failed sync.
            // Never remove it or authorize a replay. A proven partial write can
            // be rolled back while the exclusive writer lock is still held.
            let rollback = (|| -> io::Result<bool> {
                let length = file.metadata()?.len();
                if length < start || length >= start + data.len() as u64 {
                    return Ok(false);
                }
                let count = (length - start) as usize;
                file.seek(SeekFrom::Start(start))?;
                let mut suffix = vec![0; count];
                file.read_exact(&mut suffix)?;
                if suffix != data[..count] {
                    return Ok(false);
                }
                file.set_len(start)?;
                file.sync_all()?;
                sync_dir(&self.root)?;
                Ok(true)
            })();
            return Err(if matches!(rollback, Ok(true)) {
                Error::Rejected(error)
            } else {
                Error::Unknown(error)
            });
        }
        sync_dir(&self.root).map_err(Error::Unknown)
    }

    pub(super) fn confirm_existing(&self) -> Result<Registration, Error> {
        OpenOptions::new()
            .append(true)
            .open(self.journal())
            .and_then(|file| file.sync_all())
            .and_then(|()| sync_dir(&self.root))
            .map_err(Error::Unknown)?;
        Ok(Registration::Existing)
    }
}
