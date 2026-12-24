//! File persistence for passive fallback signals, local diagnostics, and
//! user-facing notification event construction.
use cccc_contracts::{Actor, ActorRuntime, Event, utc_now};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use super::{
    DIAGNOSTIC_FIELD_MAX_CHARS, DIAGNOSTICS_MAX_BYTES, FallbackSignal, SIGNAL_SCHEMA_VERSION,
};
use crate::fs::{read_json, write_json};
use crate::{HomeLayout, actors};

fn single_component(value: &str) -> bool {
    let mut parts = Path::new(value).components();
    matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    )
}

#[must_use]
pub fn signal_path(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<PathBuf> {
    if !single_component(group_id) || !single_component(actor_id) {
        return None;
    }
    Some(
        home.groups_dir()
            .join(group_id)
            .join("state")
            .join("fallback_signals")
            .join(format!("{actor_id}.json")),
    )
}

#[must_use]
pub fn diagnostics_path(home: &HomeLayout, group_id: &str) -> Option<PathBuf> {
    if !single_component(group_id) {
        return None;
    }
    Some(
        home.groups_dir()
            .join(group_id)
            .join("state")
            .join("fallback_signals")
            .join("diagnostics.jsonl"),
    )
}

/// Appends one local diagnostic record capturing raw failure fields and the
/// resulting classification/decision so first live quota events can be audited.
#[allow(clippy::too_many_arguments)]
pub fn append_diagnostic(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    source: &str,
    error: &str,
    error_details: Option<&str>,
    last_assistant_message: Option<&str>,
    decision: &str,
) {
    let Some(path) = diagnostics_path(home, group_id) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::metadata(&path).is_ok_and(|meta| meta.len() >= DIAGNOSTICS_MAX_BYTES) {
        let backup = path.with_extension("jsonl.prev");
        let _ = fs::rename(&path, backup);
    }
    let truncate = |opt: Option<&str>| {
        opt.map(str::trim).filter(|s| !s.is_empty()).map(|s| {
            s.chars()
                .take(DIAGNOSTIC_FIELD_MAX_CHARS)
                .collect::<String>()
        })
    };
    let entry = json!({
        "at": utc_now(),
        "actor_id": actor_id,
        "source": source,
        "error": error,
        "error_details": truncate(error_details),
        "last_assistant_message": truncate(last_assistant_message),
        "decision": decision,
    });
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{entry}");
    }
}

#[allow(clippy::too_many_arguments)]
pub fn write_signal(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    actor_generation: &str,
    runtime: ActorRuntime,
    source: &str,
    error: &str,
    error_details: Option<String>,
    last_assistant_message: Option<String>,
    interrupted_event_id: Option<String>,
) -> io::Result<()> {
    let path = signal_path(home, group_id, actor_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid signal owner"))?;
    let signal = FallbackSignal {
        v: SIGNAL_SCHEMA_VERSION,
        group_id: group_id.to_owned(),
        actor_id: actor_id.to_owned(),
        actor_generation: actor_generation.to_owned(),
        runtime,
        source: source.to_owned(),
        error: error.to_owned(),
        error_details,
        last_assistant_message,
        interrupted_event_id,
        recorded_at: utc_now(),
    };
    write_json(&path, &signal)
}

#[must_use]
pub fn read_signal(home: &HomeLayout, group_id: &str, actor: &Actor) -> Option<FallbackSignal> {
    let path = signal_path(home, group_id, &actor.id)?;
    let signal = read_json::<FallbackSignal>(&path).ok()?;
    let gen_matches = signal.actor_generation.is_empty()
        || signal.actor_generation == actors::generation_identity(actor);
    (signal.v == SIGNAL_SCHEMA_VERSION
        && signal.group_id == group_id
        && signal.actor_id == actor.id
        && gen_matches)
        .then_some(signal)
}

pub fn remove_signal(home: &HomeLayout, group_id: &str, actor_id: &str) -> io::Result<()> {
    let Some(path) = signal_path(home, group_id, actor_id) else {
        return Ok(());
    };
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Builds the user-facing `chat.message` event for automatic fallback notices.
/// Sets `sender_title: "CCCC"` so IM bridges (including DingTalk) display CCCC
/// rather than `system`, and keeps `to: ["user"]` so all IM relay modes forward it.
#[must_use]
pub fn build_user_notice_event(group_id: &str, event_id: String, text: &str, meta: Value) -> Event {
    let mut event = Event::new("chat.message", group_id);
    event.id = event_id;
    event.by = "system".into();
    let mut data = json!({
        "text": text,
        "to": ["user"],
        "sender_title": "CCCC",
        "message_mode": "send",
        "format": "plain",
    })
    .as_object()
    .cloned()
    .unwrap_or_default();
    data.insert("fallback_notice".into(), meta);
    event.data = data;
    event
}
