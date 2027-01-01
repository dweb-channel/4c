//! Durable facts for the global assistant. A registered input is not proof
//! that a Runtime received or completed it.
use cccc_contracts::chet::{GroupInput, GroupInputSender, ImDeliveryStatus, ImInput};

mod progress;
pub use progress::Progress;

/// Only the validated ledger source can make a Chet input display-only.
#[must_use]
pub fn is_progress(event: &cccc_contracts::Event) -> bool {
    event.kind == "chat.message"
        && !matches!(
            event.by.as_str(),
            "" | "system" | "user" | crate::actors::CHET_SERVICE_PRINCIPAL
        )
        && event.data.get("progress_only") == Some(&serde_json::Value::Bool(true))
        && event
            .data
            .get("message_mode")
            .and_then(serde_json::Value::as_str)
            == Some("send")
        && event
            .data
            .get("question")
            .is_none_or(serde_json::Value::is_null)
        && event
            .data
            .get("to")
            .and_then(serde_json::Value::as_array)
            .is_some_and(
                |to| matches!(to.as_slice(), [id] if id == crate::actors::CHET_SERVICE_PRINCIPAL),
            )
}

use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File, Metadata, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::UNIX_EPOCH,
};
use uuid::Uuid;

mod journal;
mod model;
mod store_core;
mod store_inputs;
mod store_queries;

pub use model::{
    Error, ForwardPage, GroupContext, GroupInputFact, GroupInputKey, GroupInputStage,
    GroupInputStates, ImOutcome, ImWork, Outcome, OwnInput, Page, Receipt, Record, Registration,
    StartFailure, TextAttachment, TextQuote, TextRegistration, TextRequest, Transcript,
    TranscriptRole, VoiceDelegation, group_wait_expired_id, valid_group_context,
    validate_text_request,
};
pub use store_core::Store;

use journal::{
    check_header, complete_end, ensure_child, marker, read_line, read_previous,
    scan_group_input_states, seek_after_boundary, sync_dir,
};
use model::{HEADER, INITIALIZED, MAX_IM_ATTACHMENTS, MAX_LINE, MAX_PAGE_BYTES};
use store_core::{
    CachedGroupInputStates, JournalFingerprint, cached_states_for, file_identity,
    invalidate_cached_states, is_lock_contended, modified_nanos, store_cached_states,
};

#[cfg(test)]
mod tests;
