//! Durable, derived Voice notification observations. The ledger owns message text.
use crate::{GroupStore, HomeLayout, chet_history, fs, ledger};
use cccc_contracts::Event;
use cccc_contracts::codex_voice::relay::VoiceTarget;
use cccc_contracts::voice_notifications::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use uuid::Uuid;

pub const ORIGIN_ENV: &str = "CCCC_VOICE_ORIGIN";
pub const ORIGIN_ARG: &str = "_voice_origin";
const MAX_REFERENCES: usize = 10_000;
const PAGE_SIZE: usize = 256;
const CHET_PAGE_SIZE: usize = 100;
const RECENT_RESULTS: usize = 128;
const MAX_STATE_BYTES: usize = 16 * 1024 * 1024;

mod presentation;
pub use presentation::{notification_prompt, verbosity_instruction};

mod delivery;
mod preferences;
mod scanner;
use delivery::suppress_output;
pub use delivery::{
    accepted, output_not_submitted, output_submitted, output_text, prepare_output, processed,
    reserve, reserve_chet_input, reserve_direct_output, reserve_output, speakable_sources,
};
use preferences::{chet_head, eligible, recipients, scope_allows, tail_id};
pub use preferences::{
    enable_target, mark_chet_viewed, mark_viewed, origin_for_launch, origin_generation,
    register_origin, register_request, require_active_origin, save_preferences,
};
#[cfg(test)]
use scanner::group_report_id;
pub use scanner::{
    ChetHistoryReport, ChetTerminalStatus, begin_direct_reports, chet_history_report,
    collect_direct_reports, scan,
};
use scanner::{group_event_candidate, has_direct_chet_input};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct GroupProgress {
    cursor: String,
    to_user_boundary: Option<String>,
    other_boundary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Origin {
    generation: String,
    thread_id: String,
    runtime: cccc_contracts::ActorRuntime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RequestSource {
    source: VoiceMessageRef,
    actor_ids: Vec<String>,
    origin: Origin,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    version: u32,
    next_sequence: u64,
    preferences: VoicePreferences,
    groups: BTreeMap<String, GroupProgress>,
    origins: BTreeMap<String, Origin>,
    requests: BTreeMap<String, RequestSource>,
    viewed: BTreeSet<VoiceMessageRef>,
    notifications: BTreeMap<String, VoiceNotification>,
    results: BTreeMap<String, VoiceNotificationResult>,
    #[serde(default)]
    chet_cursor: Option<u64>,
    #[serde(default)]
    chet_viewed: BTreeMap<String, u64>,
}

#[derive(Debug, Serialize)]
pub struct NotificationSnapshot {
    pub preferences: VoicePreferences,
    pub messages: Vec<VoiceNotification>,
    pub viewed: Vec<VoiceMessageRef>,
    pub results: Vec<VoiceNotificationResult>,
}

/// Arrival boundaries for one formal call and the results allocated before it.
pub struct DirectReportWindow {
    group_heads: BTreeMap<String, String>,
    chet_head: Option<u64>,
    first_sequence: u64,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn capacity() -> io::Error {
    io::Error::new(
        io::ErrorKind::StorageFull,
        "Voice notification reference capacity reached; no events were discarded",
    )
}

fn read(home: &HomeLayout) -> io::Result<State> {
    let file = match std::fs::File::open(home.root().join("state/codex_voice/notifications.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(State {
                version: 1,
                ..Default::default()
            });
        }
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take((MAX_STATE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_STATE_BYTES {
        return Err(capacity());
    }
    let state: State = serde_json::from_slice(&bytes)?;
    if state.version != 1 {
        return Err(invalid("unsupported Voice notification state version"));
    }
    Ok(state)
}

fn update<T>(home: &HomeLayout, change: impl FnOnce(&mut State) -> io::Result<T>) -> io::Result<T> {
    update_if_changed(home, |state| change(state).map(|value| (value, true)))
}

fn update_if_changed<T>(
    home: &HomeLayout,
    change: impl FnOnce(&mut State) -> io::Result<(T, bool)>,
) -> io::Result<T> {
    let path = home.root().join("state/codex_voice/notifications.json");
    fs::with_exclusive_lock(&path.with_extension("lock"), || {
        let mut state = read(home)?;
        let (value, changed) = change(&mut state)?;
        if !changed {
            return Ok(value);
        }
        compact(&mut state);
        if state.requests.len() + state.viewed.len() + state.notifications.len() > MAX_REFERENCES
            || state.chet_viewed.len() > MAX_REFERENCES
        {
            return Err(capacity());
        }
        if serde_json::to_vec(&state)?.len() > MAX_STATE_BYTES {
            return Err(capacity());
        }
        fs::write_secret_json(&path, &state)?;
        Ok(value)
    })
}

// Keep recent source links, but never evict unresolved or uncertain work.
fn compact(state: &mut State) {
    // Only scan creates candidates, so their source is already behind the cursor.
    // Retire a cancelled candidate and its viewed reference together. Unscanned
    // viewed refs have no candidate yet; handed-off or requested context stays.
    state.notifications.retain(|_, item| {
        let keep = item.processed
            || item.handoff.is_some()
            || eligible(&state.preferences, &state.viewed, item);
        if !keep {
            state.viewed.remove(&item.source);
        }
        keep
    });
    let mut completed = state
        .notifications
        .values()
        .filter(|item| item.processed && item.attempted)
        .map(|item| (item.sequence, item.source.key()))
        .collect::<Vec<_>>();
    completed.sort();
    let retire = completed.len().saturating_sub(RECENT_RESULTS);
    for (_, key) in completed.into_iter().take(retire) {
        if let Some(item) = state.notifications.remove(&key) {
            state.viewed.remove(&item.source);
        }
    }
    let mut completed_chet = Vec::new();
    state.results.retain(|id, result| {
        if !(result.output_submitted || result.output_suppressed) {
            return true;
        }
        if matches!(&result.direct_source, Some(VoiceDirectSource::Chet { .. })) {
            completed_chet.push((result.sequence, id.clone()));
            return true;
        }
        result
            .sources
            .iter()
            .any(|source| state.notifications.contains_key(&source.key()))
    });
    completed_chet.sort_unstable();
    let retire = completed_chet.len().saturating_sub(RECENT_RESULTS);
    for (_, id) in completed_chet.into_iter().take(retire) {
        state.results.remove(&id);
    }
    state
        .chet_viewed
        .retain(|id, head| match state.results.get(id) {
            Some(result) => !result.output_submitted && !result.output_suppressed,
            None => state.chet_cursor.is_some_and(|cursor| cursor < *head),
        });
}

fn result_status(result: &VoiceNotificationResult) -> VoiceOutputStatus {
    if result.output_suppressed {
        VoiceOutputStatus::Suppressed
    } else if result.output_submitted {
        VoiceOutputStatus::Submitted
    } else if result.output_call.is_some() {
        VoiceOutputStatus::Unconfirmed
    } else {
        VoiceOutputStatus::Ready
    }
}

/// A bounded UI projection; pending work remains in the canonical derived state.
pub fn public_snapshot(home: &HomeLayout) -> io::Result<serde_json::Value> {
    let state = read(home)?;
    let mut messages = state.notifications.values().collect::<Vec<_>>();
    messages.sort_by_key(|item| item.sequence);
    let pending = messages.iter().filter(|item| !item.processed).count();
    let handoff_unconfirmed = |item: &VoiceNotification| {
        !item.processed
            && item.handoff.as_ref().is_some_and(|handoff| {
                !handoff.accepted
                    || !state
                        .origins
                        .values()
                        .any(|origin| origin.generation == handoff.analyst_generation)
            })
    };
    let uncertain = messages
        .iter()
        .filter(|item| handoff_unconfirmed(item))
        .count()
        + state
            .results
            .values()
            .filter(|result| {
                result.output_call.is_some()
                    && !result.output_submitted
                    && !result.output_suppressed
            })
            .count();
    let start = messages.len().saturating_sub(RECENT_RESULTS);
    let messages = messages[start..]
        .iter()
        .map(|message| {
            let result = state
                .results
                .values()
                .filter(|result| result.sources.contains(&message.source))
                .max_by_key(|result| result.sequence);
            let output_status = match result {
                Some(result) => result_status(result),
                None if message.processed || handoff_unconfirmed(message) => {
                    VoiceOutputStatus::Unconfirmed
                }
                None => VoiceOutputStatus::Processing,
            };
            VoiceNotificationView {
                notification: (*message).clone(),
                output_status,
                suppression_reason: result.and_then(|result| result.suppression_reason),
            }
        })
        .collect::<Vec<_>>();
    let mut chet_reports = state
        .results
        .values()
        .filter_map(|result| match &result.direct_source {
            Some(VoiceDirectSource::Chet { result_id, .. }) => Some((result, result_id)),
            _ => None,
        })
        .collect::<Vec<_>>();
    chet_reports.sort_by_key(|(result, _)| result.sequence);
    let chet_reports = &chet_reports[chet_reports.len().saturating_sub(RECENT_RESULTS)..];
    let suppressed = messages
        .iter()
        .filter(|message| message.output_status == VoiceOutputStatus::Suppressed)
        .count()
        + chet_reports
            .iter()
            .filter(|(result, _)| result.output_suppressed)
            .count();
    let chet_reports = chet_reports
        .iter()
        .map(|(result, result_id)| {
            serde_json::json!({
                "result_id": result_id,
                "output_status": result_status(result),
                "suppression_reason": result.suppression_reason,
            })
        })
        .collect::<Vec<_>>();
    Ok(
        serde_json::json!({"messages":messages, "chet_reports":chet_reports, "pending_count":pending, "unconfirmed_count":uncertain, "suppressed_count":suppressed}),
    )
}

pub fn preferences(home: &HomeLayout) -> io::Result<VoicePreferences> {
    Ok(read(home)?.preferences)
}

pub fn snapshot(home: &HomeLayout) -> io::Result<NotificationSnapshot> {
    let state = read(home)?;
    let mut messages = state.notifications.into_values().collect::<Vec<_>>();
    messages.sort_by_key(|item| item.sequence);
    let mut results = state.results.into_values().collect::<Vec<_>>();
    results.sort_by_key(|item| item.sequence);
    Ok(NotificationSnapshot {
        preferences: state.preferences,
        messages,
        viewed: state.viewed.into_iter().collect(),
        results,
    })
}
