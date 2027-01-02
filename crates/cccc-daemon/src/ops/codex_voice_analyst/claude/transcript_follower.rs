use super::{
    MAX_STATE_BYTES, resume_failure, transcript_buffer, transcript_continuity, transcript_path,
};
use serde_json::Value;
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

const TRANSCRIPT_READY_TIMEOUT: Duration = Duration::from_secs(10);
pub(super) const PARTIAL_TAIL_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TRANSCRIPT_READ_BYTES: u64 = 256 * 1024;
const MAX_TRANSCRIPT_LINE_BYTES: usize = 2 * 1024 * 1024;

async fn transcript_file_identity(file: &tokio::fs::File) -> io::Result<same_file::Handle> {
    // Retain an open handle: file identifiers must not be recycled between polls.
    // same-file uses stable platform APIs, including on our Windows MSRV.
    same_file::Handle::from_file(file.try_clone().await?.into_std().await)
}

pub(super) struct TranscriptFollower {
    state_path: PathBuf,
    config_dir: PathBuf,
    session_id: String,
    path: Option<PathBuf>,
    identity: Option<same_file::Handle>,
    offset: u64,
    pub(super) partial: Vec<u8>,
    pub(super) partial_since: Option<tokio::time::Instant>,
    skip_existing: bool,
    discovered_from_store: bool,
    stale_published_path: Option<PathBuf>,
    continuity: transcript_continuity::Continuity,
}

impl TranscriptFollower {
    pub(super) fn new(
        state_path: PathBuf,
        config_dir: PathBuf,
        session_id: String,
        skip_existing: bool,
    ) -> Self {
        Self {
            state_path,
            config_dir,
            session_id,
            path: None,
            identity: None,
            offset: 0,
            partial: Vec::new(),
            partial_since: None,
            skip_existing,
            discovered_from_store: false,
            stale_published_path: None,
            continuity: transcript_continuity::Continuity::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn set_continuity_timeout(&mut self, timeout: Duration) {
        self.continuity = std::mem::take(&mut self.continuity).with_timeout(timeout);
    }

    pub(super) async fn initialize(&mut self) -> io::Result<()> {
        // A fresh Agent View job does not create linkScanPath or its transcript
        // until the first prompt. Validate an already-published path now, but
        // let poll() discover a fresh transcript after control admission.
        if !self.skip_existing {
            return self.discover_path().await;
        }
        let deadline = tokio::time::Instant::now() + TRANSCRIPT_READY_TIMEOUT;
        loop {
            match self.discover_path().await {
                Ok(()) => {}
                Err(error)
                    if error.kind() == io::ErrorKind::NotFound
                        && tokio::time::Instant::now() < deadline => {}
                Err(error) => return Err(error),
            }
            if self.path.is_some() {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(resume_failure::Rejection::MissingHistory.error());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub(super) async fn poll(&mut self) -> io::Result<Vec<Value>> {
        let active = self.path.is_some();
        let result = self.poll_inner().await;
        if active {
            self.continuity.settle(result)
        } else {
            result
        }
    }

    async fn poll_inner(&mut self) -> io::Result<Vec<Value>> {
        self.discover_path().await?;
        let Some(path) = self.path.as_ref() else {
            return Ok(Vec::new());
        };
        let mut file = tokio::fs::File::open(path).await?;
        let metadata = file.metadata().await?;
        if self.identity.as_ref() != Some(&transcript_file_identity(&file).await?) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude transcript file was replaced while the session was active",
            ));
        }
        if metadata.len() < self.offset {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude transcript was truncated while the session was active",
            ));
        }
        if metadata.len() == self.offset {
            self.require_complete_tail()?;
            return Ok(Vec::new());
        }
        file.seek(std::io::SeekFrom::Start(self.offset)).await?;
        let wanted = metadata
            .len()
            .saturating_sub(self.offset)
            .min(MAX_TRANSCRIPT_READ_BYTES);
        let mut bytes = Vec::with_capacity(wanted as usize);
        file.take(wanted).read_to_end(&mut bytes).await?;
        self.offset = self.offset.saturating_add(bytes.len() as u64);
        self.continuity.consume(&bytes);
        self.partial.extend(bytes);
        let records =
            transcript_buffer::take_records(&mut self.partial, MAX_TRANSCRIPT_LINE_BYTES)?;
        self.partial_since = (!self.partial.is_empty()).then(tokio::time::Instant::now);
        Ok(records)
    }

    fn require_complete_tail(&self) -> io::Result<()> {
        if self.partial_since.is_some_and(|started| {
            tokio::time::Instant::now().duration_since(started) >= PARTIAL_TAIL_TIMEOUT
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude transcript ended with an incomplete record",
            ));
        }
        Ok(())
    }

    pub(super) async fn discover_path(&mut self) -> io::Result<()> {
        let metadata = match tokio::fs::symlink_metadata(&self.state_path).await {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.len() > MAX_STATE_BYTES
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View state file failed validation",
            ));
        }
        let bytes = tokio::fs::read(&self.state_path).await?;
        let Ok(state) = serde_json::from_slice::<Value>(&bytes) else {
            // Agent View may replace this small file while it is being read;
            // retry on the next poll before declaring transcript corruption.
            return Ok(());
        };
        let published = state
            .get("linkScanPath")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let path = if let Some(value) = published {
            PathBuf::from(value)
        } else {
            if self.path.is_some() && !self.discovered_from_store {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Claude Agent View stopped publishing the active transcript",
                ));
            }
            let Some(path) = transcript_path::find(&self.config_dir, &self.session_id)? else {
                return Ok(());
            };
            self.discovered_from_store = true;
            path
        };
        let filename = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        if filename != format!("{}.jsonl", self.session_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View state referenced a different transcript identity",
            ));
        }
        let path = transcript_path::recover_missing(
            &self.config_dir,
            &self.session_id,
            path,
            self.path.as_deref(),
            &mut self.stale_published_path,
            self.skip_existing,
        )
        .await?;
        let metadata = tokio::fs::symlink_metadata(&path).await?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude transcript must be a regular file",
            ));
        }
        let canonical = tokio::fs::canonicalize(&path).await?;
        let projects = tokio::fs::canonicalize(self.config_dir.join("projects")).await?;
        if !canonical.starts_with(&projects) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Claude transcript escaped the configured session store",
            ));
        }
        let mut file = tokio::fs::File::open(&canonical).await?;
        let metadata = file.metadata().await?;
        let identity = transcript_file_identity(&file).await?;
        if let Some(current) = self.path.as_ref() {
            if current != &canonical {
                // A move must retire the old path and leave exactly one session file.
                match tokio::fs::symlink_metadata(current).await {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                    Ok(_) => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Claude transcript move left competing history files",
                        ));
                    }
                }
                let candidate = transcript_path::find(&self.config_dir, &self.session_id)?
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::NotFound,
                            "Claude relocated transcript is missing",
                        )
                    })?;
                if tokio::fs::canonicalize(candidate).await? != canonical {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Claude transcript relocation candidate changed",
                    ));
                }
                self.continuity.verify(&mut file, self.offset).await?;
                self.identity = Some(identity);
                self.path = Some(canonical);
                self.stale_published_path = None;
                return Ok(());
            }
            if current != &canonical || self.identity.as_ref() != Some(&identity) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Claude Agent View rotated the transcript while the session was active",
                ));
            }
            return Ok(());
        }
        self.offset = if self.skip_existing {
            metadata.len()
        } else {
            0
        };
        self.skip_existing = false;
        self.continuity.initialize(&mut file, self.offset).await?;
        self.identity = Some(identity);
        self.path = Some(canonical);
        Ok(())
    }
}
