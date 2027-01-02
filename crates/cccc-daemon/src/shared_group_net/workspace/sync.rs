use super::super::{Request, Response, active_member, blocking, call, direct_address, wake};
use super::{
    Ask, Drafts, Key, Lane, MAX_HASHES, PAGE, RETRY, Reply, Running, attend, begin, drafts,
    has_folder, lock, other, root, supporting, with_history, with_store,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use cccc_core::HomeLayout;
use cccc_core::shared_group::SharedGroupStore;
use cccc_core::shared_workspace_v2::store::WorkspaceStore;
use cccc_core::shared_workspace_v2::{
    ImportOutcome, SaveRecord, record_id, verify_record_standalone,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Answer an active member. Runs on the inbound blocking worker.
pub(in super::super) fn serve(
    home: &HomeLayout,
    peer: &str,
    group_id: &str,
    ask: Ask,
) -> io::Result<Reply> {
    let members = SharedGroupStore::new(home, group_id)?;
    active_member(&members, peer).ok_or_else(|| other("not a member of this Group"))?;
    if !has_folder(home, group_id) {
        return Ok(Reply::Nothing);
    }
    let known = match ask {
        Ask::State => drafts(home, group_id)?,
        _ => Drafts::default(),
    };
    with_history(home, group_id, |store| {
        let engine = store.engine();
        Ok(match ask {
            Ask::State => Reply::State {
                heads: engine.author_heads().clone(),
                cutoffs: engine.cutoffs().cloned(),
                proofs: engine.equivocation_proofs(),
                voided: engine.voided_headers(),
                drafts: Box::new(known),
            },
            Ask::Records {
                author,
                from,
                limit,
            } => {
                let mut records = Vec::new();
                let mut size = 0;
                for record in engine.export_author_records(&author, from).take(limit) {
                    size += serde_json::to_vec(&record)?.len();
                    if size > PAGE && !records.is_empty() {
                        break;
                    }
                    records.push(record);
                }
                Reply::Records { records }
            }
            Ask::Files { hashes } => {
                let (mut files, mut large) = (Vec::new(), Vec::new());
                let mut size = 0;
                for hash in hashes.into_iter().take(MAX_HASHES) {
                    let Some((data, total)) = engine.blobs().read_part(&hash, 0, PAGE) else {
                        continue;
                    };
                    if data.len() as u64 != total {
                        large.push(hash);
                        continue;
                    }
                    // Checked while reading. A damaged file is fetched anew instead of sent.
                    let Some(data) = engine.blobs().load(&hash) else {
                        continue;
                    };
                    if size + data.len() > PAGE && !files.is_empty() {
                        break;
                    }
                    size += data.len();
                    files.push((hash, STANDARD.encode(data.as_slice())));
                }
                Reply::Files { files, large }
            }
            Ask::Part { hash, offset } => {
                let (data, size) = engine
                    .blobs()
                    .read_part(&hash, offset, PAGE)
                    .ok_or_else(|| other("unknown file"))?;
                Reply::Part {
                    data: STANDARD.encode(data),
                    size,
                }
            }
        })
    })
}

/// When the latest complete pull from each member began.
fn pulled() -> &'static Mutex<BTreeMap<Lane, Instant>> {
    static PULLED: OnceLock<Mutex<BTreeMap<Lane, Instant>>> = OnceLock::new();
    PULLED.get_or_init(Default::default)
}

/// Whether the owner has everything a leaving member shared. Its later saves will not count.
/// A member whose files cannot be reached must still be able to leave.
pub(in super::super) fn may_leave(home: &HomeLayout, group_id: &str, peer: &str) -> bool {
    const LONGEST: Duration = Duration::from_secs(2 * 60);
    static ASKED: OnceLock<Mutex<BTreeMap<Lane, Instant>>> = OnceLock::new();
    if !has_folder(home, group_id) {
        return true;
    }
    let lane = (
        home.root().to_path_buf(),
        group_id.to_owned(),
        super::super::key_bytes(peer),
    );
    let mut asked = lock(ASKED.get_or_init(Default::default));
    let since = *asked.entry(lane.clone()).or_insert_with(Instant::now);
    let complete = lock(pulled()).get(&lane).is_some_and(|at| *at > since);
    let done = complete || since.elapsed() > LONGEST;
    if done {
        asked.remove(&lane);
    }
    done
}

/// Pull from a member in the background, so a large file never delays the chat.
pub(in super::super) fn spawn_pull(
    home: &HomeLayout,
    group_id: &str,
    peer: [u8; 32],
    addresses: Vec<String>,
) {
    static WAIT: OnceLock<Mutex<BTreeMap<Lane, Instant>>> = OnceLock::new();
    let wait = WAIT.get_or_init(Default::default);
    let lane = (home.root().to_path_buf(), group_id.to_owned(), Some(peer));
    if lock(wait).get(&lane).is_some_and(|t| *t > Instant::now()) {
        return;
    }
    let Some(running) = Running::start(home, group_id, Some(peer)) else {
        return;
    };
    let (home, group_id) = (home.clone(), group_id.to_owned());
    tokio::spawn(async move {
        let _running = running;
        let started = Instant::now();
        let result = pull(&home, &group_id, peer, &addresses).await;
        if result.is_ok() {
            lock(pulled()).insert(lane.clone(), started);
        }
        match result {
            Ok(true) => {
                attend(&home, &group_id);
                wake(&home);
            }
            Ok(false) if has_folder(&home, &group_id) => {}
            Ok(false) => {
                lock(wait).insert(lane, Instant::now() + RETRY);
            }
            Err(error) => {
                tracing::debug!(%error, group_id, "could not pull the shared folder");
                lock(wait).insert(lane, Instant::now() + RETRY);
            }
        }
    });
}

/// Fetch everything a member has and this instance lacks. True if the history grew.
pub(in super::super) async fn pull(
    home: &HomeLayout,
    group_id: &str,
    peer: [u8; 32],
    addresses: &[String],
) -> io::Result<bool> {
    // One at a time per Group, so two members do not send the same files.
    static PULLS: OnceLock<Mutex<BTreeMap<Key, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let turn = lock(PULLS.get_or_init(Default::default))
        .entry((home.root().to_path_buf(), group_id.to_owned()))
        .or_default()
        .clone();
    let _turn = turn.lock().await;
    let source = Source {
        home,
        group_id,
        peer,
        // Files travel over direct connections only, as before.
        addresses: addresses
            .iter()
            .filter(|a| direct_address(a).is_some())
            .cloned()
            .collect(),
    };
    let reply = source.ask(Ask::State).await?;
    if matches!(reply, Reply::Nothing | Reply::State { .. }) {
        let lane = (home.root().to_path_buf(), group_id.to_owned(), Some(peer));
        lock(supporting()).insert(lane);
    }
    let Reply::State {
        heads,
        cutoffs,
        proofs,
        voided,
        drafts,
    } = reply
    else {
        return match reply {
            Reply::Nothing => Ok(false),
            _ => Err(other("unexpected reply")),
        };
    };
    if !has_folder(home, group_id) {
        // Only the owner starts a folder. Any member that has it can pass it on.
        let roster = SharedGroupStore::new(home, group_id)?.roster()?;
        if !heads.contains_key(&roster.owner().handle) {
            return Ok(false);
        }
        let drafts = drafts.verified(&roster)?;
        let (home, group_id) = (home.clone(), group_id.to_owned());
        blocking(move || begin(&home, &group_id, |_| Ok(drafts))).await?;
    }
    let mut changed = source
        .store(move |store| {
            let engine = store.engine_mut();
            let mut changed = false;
            if let Some(next) = cutoffs
                && engine.cutoffs().is_none_or(|own| next.epoch > own.epoch)
            {
                engine.apply_workspace_cutoffs(next).map_err(other)?;
                changed = true;
            }
            for proof in proofs {
                changed |= engine.import_equivocation_proof(proof).map_err(other)?;
            }
            for header in voided {
                changed |= engine.import_voided_header(header).map_err(other)?;
            }
            Ok(changed)
        })
        .await?;
    let lost = source
        .store(|store| Ok(store.engine().blobs().lost()))
        .await?;
    if !lost.is_empty()
        && let Err(error) = source.files(lost).await
    {
        tracing::debug!(%error, group_id, "could not repair the shared folder history");
    }
    // A save can build on another author's save, so repeat until nothing moves. Trouble
    // with one author never keeps the others' saves away.
    loop {
        let (mut moved, mut trouble) = (false, None);
        for (author, (last, id)) in &heads {
            match source.author(author, *last, id).await {
                Ok(more) => moved |= more,
                Err(error) => {
                    tracing::debug!(%error, group_id, author, "could not pull a member's saves");
                    let gone = error.kind() == io::ErrorKind::ConnectionAborted;
                    trouble = Some(error);
                    if gone {
                        break;
                    }
                }
            }
        }
        changed |= moved;
        match trouble {
            Some(error) if !changed => return Err(error),
            None if moved => {}
            _ => return Ok(changed),
        }
    }
}

enum Next {
    Fetch(u64, String),
    Compare(u64, String),
    Fork(u64),
}

struct Source<'a> {
    home: &'a HomeLayout,
    group_id: &'a str,
    peer: [u8; 32],
    addresses: Vec<String>,
}

impl Source<'_> {
    async fn ask(&self, ask: Ask) -> io::Result<Reply> {
        let request = Request::Workspace {
            group_id: self.group_id.to_owned(),
            ask,
        };
        match call(self.home, self.peer, &self.addresses, &request)
            .await
            .map_err(|e| io::Error::new(io::ErrorKind::ConnectionAborted, e))?
        {
            Response::Workspace { reply } => Ok(reply),
            Response::Refused { reason } => Err(other(reason)),
            _ => Err(other("unexpected reply")),
        }
    }

    async fn store<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut WorkspaceStore) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let (home, group_id) = (self.home.clone(), self.group_id.to_owned());
        blocking(move || with_store(&home, &group_id, |store, _| work(store))).await
    }

    async fn records(&self, author: &str, from: u64, limit: usize) -> io::Result<Vec<SaveRecord>> {
        let ask = Ask::Records {
            author: author.to_owned(),
            from,
            limit,
        };
        match self.ask(ask).await? {
            Reply::Records { records } => Ok(records),
            _ => Err(other("unexpected reply")),
        }
    }

    async fn record(&self, author: &str, seq: u64) -> io::Result<Option<SaveRecord>> {
        let first = self.records(author, seq, 1).await?.into_iter().next();
        Ok(first.filter(|r| r.author == author && r.seq == seq))
    }

    /// Both histories of this author differ at `seq`. Each save names the one before, so
    /// they are equal up to some save and differ from there on. That save is the proof
    /// that leads every member to the same result.
    async fn fork(&self, author: &str, seq: u64) -> io::Result<bool> {
        let (mut same, mut differs, mut proof) = (0, seq, None);
        while differs - same > 1 || proof.is_none() {
            let at = if differs - same > 1 {
                same + (differs - same) / 2
            } else {
                differs
            };
            let theirs = self
                .record(author, at)
                .await?
                .ok_or_else(|| other("unexpected saves"))?;
            let (name, id) = (author.to_owned(), record_id(&theirs));
            let equal = self
                .store(move |s| Ok(s.engine().author_save(&name, at) == Some(id.as_str())))
                .await?;
            if equal {
                if at == differs {
                    return Err(other("unexpected saves"));
                }
                same = at;
            } else {
                (differs, proof) = (at, Some(theirs));
            }
        }
        let proof = proof.expect("the loop ends with one");
        self.store(move |store| {
            let found = store.engine_mut().import_record(proof).map_err(other)?;
            Ok(matches!(found, ImportOutcome::Equivocated(_)))
        })
        .await
    }

    /// Fetch one author's saves up to `last`, whose id at the member is `id`.
    async fn author(&self, author: &str, last: u64, id: &str) -> io::Result<bool> {
        let mut moved = false;
        loop {
            let (name, id) = (author.to_owned(), id.to_owned());
            let next = self
                .store(move |store| {
                    let engine = store.engine();
                    if engine.roster().member(&name).is_none() {
                        return Ok(None);
                    }
                    // Another save under a number that is already here proves that the
                    // author signed twice.
                    if let Some(own) = engine.author_save(&name, last) {
                        return Ok((own != id).then_some(Next::Fork(last)));
                    }
                    let (seq, own) = engine
                        .author_heads()
                        .get(&name)
                        .cloned()
                        .unwrap_or_default();
                    let end = engine.cutoffs().and_then(|c| c.cutoff_for(&name));
                    if engine.paused_authors().contains_key(&name) {
                        // Already stopped, but the histories may part even earlier.
                        return Ok((seq > 0).then_some(Next::Compare(seq, own)));
                    }
                    let more = seq < end.map_or(last, |end| last.min(end));
                    Ok(more.then_some(Next::Fetch(seq + 1, own)))
                })
                .await?;
            let (from, prev) = match next {
                None => return Ok(moved),
                Some(Next::Fork(seq)) => return self.fork(author, seq).await,
                Some(Next::Compare(seq, own)) => {
                    return match self.record(author, seq).await? {
                        Some(theirs) if record_id(&theirs) != own => self.fork(author, seq).await,
                        _ => Ok(moved),
                    };
                }
                Some(Next::Fetch(from, prev)) => (from, prev),
            };
            let mut records = self.records(author, from, usize::MAX).await?;
            if from > 1 && records.first().is_some_and(|r| r.prev != prev) {
                return self.fork(author, from - 1).await;
            }
            let valid = records
                .iter()
                .zip(from..)
                .all(|(r, seq)| r.author == author && r.seq == seq);
            if records.is_empty() || !valid {
                return Err(other("unexpected saves"));
            }
            // The member may not know yet that this author was removed.
            let name = author.to_owned();
            let end = self
                .store(move |s| Ok(s.engine().cutoffs().and_then(|c| c.cutoff_for(&name))))
                .await?;
            records.retain(|r| end.is_none_or(|end| r.seq <= end));
            if records.is_empty() {
                return Ok(moved);
            }
            // Check the signatures before fetching anything they name.
            let (records, missing) = self
                .store(move |store| {
                    let mut missing = BTreeSet::new();
                    for record in &records {
                        verify_record_standalone(
                            store.engine().roster(),
                            store.engine().cutoffs(),
                            record,
                        )
                        .map_err(other)?;
                        for entry in record.tree.values() {
                            if !store.engine().blobs().contains(&entry.blob) {
                                missing.insert(entry.blob.clone());
                            }
                        }
                    }
                    Ok((records, missing))
                })
                .await?;
            self.files(missing).await?;
            let accepted = self
                .store(move |store| {
                    let mut accepted = false;
                    for record in records {
                        match store.engine_mut().import_record(record).map_err(other)? {
                            ImportOutcome::Accepted { .. } => accepted = true,
                            ImportOutcome::Duplicate { .. } => {}
                            ImportOutcome::Equivocated(_) => return Ok((true, false)),
                            ImportOutcome::Waiting { .. } => return Ok((accepted, true)),
                        }
                    }
                    Ok((accepted, false))
                })
                .await?;
            moved |= accepted.0;
            if accepted.1 || !accepted.0 {
                return Ok(moved);
            }
        }
    }

    async fn files(&self, mut missing: BTreeSet<String>) -> io::Result<()> {
        while !missing.is_empty() {
            let hashes: Vec<String> = missing.iter().take(MAX_HASHES).cloned().collect();
            let Reply::Files { files, large } = self.ask(Ask::Files { hashes }).await? else {
                return Err(other("unexpected reply"));
            };
            let before = missing.len();
            missing.retain(|hash| !files.iter().any(|(h, _)| h == hash));
            for hash in large {
                if missing.remove(&hash) {
                    self.large(hash).await?;
                }
            }
            if missing.len() == before {
                return Err(other("the member lacks a file of its own save"));
            }
            self.store(move |store| {
                for (hash, data) in files {
                    let data = STANDARD.decode(data).map_err(other)?;
                    let blobs = store.engine_mut().blobs_mut();
                    blobs.put_verified(&hash, data).map_err(other)?;
                }
                Ok(())
            })
            .await?;
        }
        Ok(())
    }

    /// An interrupted download continues where it stopped, also from another member.
    async fn large(&self, hash: String) -> io::Result<()> {
        let dir = root(self.home, self.group_id).join("parts");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(&hash);
        loop {
            let offset = std::fs::metadata(&path).map_or(0, |meta| meta.len());
            let ask = Ask::Part {
                hash: hash.clone(),
                offset,
            };
            let Reply::Part { data, size } = self.ask(ask).await? else {
                return Err(other("unexpected reply"));
            };
            let data = STANDARD.decode(data).map_err(other)?;
            let end = offset + data.len() as u64;
            if end > size || data.is_empty() && end < size {
                std::fs::remove_file(&path)?;
                return Err(other("damaged download"));
            }
            let part = path.clone();
            blocking(move || {
                std::fs::File::options()
                    .create(true)
                    .append(true)
                    .open(part)?
                    .write_all(&data)
            })
            .await?;
            if end == size {
                break;
            }
        }
        self.store(move |store| {
            let data = std::fs::read(&path)?;
            let stored = store.engine_mut().blobs_mut().put_verified(&hash, data);
            std::fs::remove_file(&path)?;
            stored.map_err(other)
        })
        .await
    }
}
