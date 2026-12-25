//! `cccc runtime claude-stop-failure`: passive Claude Code `StopFailure` hook
//! handler for managed members. Records quota / rate-limit failure payloads
//! from stdin for the daemon's automatic fallback evaluator and logs a local
//! diagnostic entry, printing nothing to stdout and never failing Claude.
use crate::args::ClaudeStopFailureArgs;
use cccc_contracts::ActorRuntime;
use cccc_core::fallback_auto::{self, ClaudeFailureKind};
use cccc_core::{GroupStore, HomeLayout, actors};
use serde_json::Value;
use std::io::Read;

const MAX_STDIN_BYTES: u64 = 1024 * 1024;
const SOURCE: &str = "claude_stop_failure";

pub(crate) fn run(args: &ClaudeStopFailureArgs) -> anyhow::Result<()> {
    let mut raw = Vec::new();
    let read = std::io::stdin()
        .take(MAX_STDIN_BYTES + 1)
        .read_to_end(&mut raw)
        .is_ok();
    if read
        && raw.len() as u64 <= MAX_STDIN_BYTES
        && let Some(owner) = Owner::from_args(args)
    {
        handle(&owner, &raw);
    }
    Ok(())
}

pub(crate) struct Owner {
    home: HomeLayout,
    group_id: String,
    actor_id: String,
}

impl Owner {
    fn from_args(args: &ClaudeStopFailureArgs) -> Option<Self> {
        let value = |given: &Option<String>, name: &str| {
            given
                .clone()
                .or_else(|| cccc_core::home::context_var(name))
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let home = match value(&args.home, "CCCC_HOME") {
            Some(path) => HomeLayout::from_path(path).ok()?,
            None => HomeLayout::resolve().ok()?,
        };
        Some(Self {
            home,
            group_id: value(&args.group, "CCCC_GROUP_ID")?,
            actor_id: value(&args.actor, "CCCC_ACTOR_ID")?,
        })
    }
}

/// Parses one Claude Code `StopFailure` hook JSON payload, logs a diagnostic
/// line for post-mortem inspection, and writes a fallback signal only for
/// candidate quota / rate-limit categories (`rate_limit` or `billing_error`).
pub(crate) fn handle(owner: &Owner, raw: &[u8]) -> bool {
    let Ok(payload) = serde_json::from_slice::<Value>(raw) else {
        return false;
    };
    if let Some(event_name) = payload.get("hook_event_name").and_then(Value::as_str)
        && event_name != "StopFailure"
    {
        return false;
    }
    // Official Claude Code StopFailure fields: `error`, `error_details`,
    // `last_assistant_message`. Accept `error_type` / `error_message` fallbacks.
    let error = payload
        .get("error_type")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .or_else(|| payload.get("error").and_then(Value::as_str))
        .unwrap_or_default()
        .trim();
    let details = payload
        .get("error_details")
        .and_then(Value::as_str)
        .or_else(|| payload.get("error_message").and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.chars().take(1024).collect::<String>());
    let last_assistant_message = payload
        .get("last_assistant_message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.chars().take(1024).collect::<String>());

    let kind = fallback_auto::classify_claude_failure(
        error,
        details.as_deref(),
        last_assistant_message.as_deref(),
    );
    fallback_auto::append_diagnostic(
        &owner.home,
        &owner.group_id,
        &owner.actor_id,
        SOURCE,
        error,
        details.as_deref(),
        last_assistant_message.as_deref(),
        kind.as_str(),
    );

    if matches!(kind, ClaudeFailureKind::Ignore) {
        return false;
    }

    let actor_generation = GroupStore::new(owner.home.clone())
        .ok()
        .and_then(|store| store.load(&owner.group_id).ok())
        .and_then(|group| actors::find(&group, &owner.actor_id).map(actors::generation_identity))
        .unwrap_or_default();

    fallback_auto::write_signal(
        &owner.home,
        &owner.group_id,
        &owner.actor_id,
        &actor_generation,
        ActorRuntime::Claude,
        SOURCE,
        error,
        details,
        last_assistant_message,
        None,
    )
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::Actor;

    #[test]
    fn records_stop_failure_with_last_assistant_message_and_diagnostic_log() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("hook test", "").expect("group");
        let mut actor = Actor::new("dev");
        actor.runtime = ActorRuntime::Claude;
        let actor = actors::add(&mut group, actor).expect("add actor");
        store.save(&group).expect("save");

        let owner = Owner {
            home: home.clone(),
            group_id: group.group_id.clone(),
            actor_id: actor.id.clone(),
        };

        // Auth and server overload errors must not write a signal, but are logged for diagnosis.
        assert!(!handle(
            &owner,
            br#"{"hook_event_name":"StopFailure","error":"authentication_failed","error_details":"Not logged in"}"#
        ));
        assert!(!handle(
            &owner,
            br#"{"hook_event_name":"StopFailure","error":"server_error","error_details":"529 Overloaded"}"#
        ));
        assert!(fallback_auto::read_signal(&home, &group.group_id, &actor).is_none());

        // Official StopFailure doc example ("API Error: Rate limit reached") records a signal
        // classified as `rate_limit_generic` (notify-only, not auto-switch).
        assert!(handle(
            &owner,
            br#"{"session_id":"abc123","transcript_path":"/tmp/t.jsonl","cwd":"/tmp","permission_mode":"default","hook_event_name":"StopFailure","error":"rate_limit","error_details":"429 Too Many Requests","last_assistant_message":"API Error: Rate limit reached"}"#
        ));
        let official_signal =
            fallback_auto::read_signal(&home, &group.group_id, &actor).expect("official signal");
        assert_eq!(
            official_signal.last_assistant_message.as_deref(),
            Some("API Error: Rate limit reached")
        );

        // Explicit 5-hour quota wording classifies as `rate_limit_quota_hint`.
        assert!(handle(
            &owner,
            br#"{"hook_event_name":"StopFailure","error":"rate_limit","error_details":"429 Too Many Requests","last_assistant_message":"You have reached your 5-hour limit."}"#
        ));
        let signal = fallback_auto::read_signal(&home, &group.group_id, &actor).expect("signal");
        assert_eq!(signal.error, "rate_limit");
        assert_eq!(
            signal.error_details.as_deref(),
            Some("429 Too Many Requests")
        );
        assert_eq!(
            signal.last_assistant_message.as_deref(),
            Some("You have reached your 5-hour limit.")
        );
        assert_eq!(signal.actor_generation, actors::generation_identity(&actor));

        let diag = fallback_auto::diagnostics_path(&home, &group.group_id).expect("diag path");
        let lines = std::fs::read_to_string(diag).expect("diag content");
        assert_eq!(lines.lines().count(), 4);
        assert!(lines.contains("\"decision\":\"rate_limit_generic\""));
        assert!(lines.contains("\"decision\":\"rate_limit_quota_hint\""));
        assert!(lines.contains("You have reached your 5-hour limit."));
    }
}
