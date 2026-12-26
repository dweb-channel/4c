//! Subscription usage limits on the Actor read surfaces.
//!
//! Providers record normalized reports through `cccc_core::usage_limits`;
//! this module projects them onto `actor_list` and `actor.activity` rows as
//! `usage_limits`, and captures the reports that arrive on a managed
//! session's protocol stream.

pub(crate) mod claude_statusline;
#[cfg(test)]
mod tests;

use cccc_contracts::{Actor, ActorRuntime};
use cccc_core::HomeLayout;
use cccc_core::usage_limits::{self, codex_app_server};
use serde_json::Value;
use std::collections::BTreeMap;

/// The local account a member uses, so members on one account share its latest
/// report. A session on a paired device is never on this machine's account.
pub(crate) fn actor_account_scope(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
    runtime: ActorRuntime,
) -> Option<String> {
    if !matches!(
        runtime,
        ActorRuntime::Claude | ActorRuntime::Codex | ActorRuntime::Antigravity
    ) {
        return None;
    }
    if !actor.external_session_id.is_empty() {
        if cccc_core::session_nodes::is_remote_source(&actor.external_session_id) {
            return None;
        }
        if let Ok(session) = cccc_core::local_sessions::read(home, &actor.external_session_id) {
            let dir = match runtime {
                ActorRuntime::Claude => session.claude_config_dir.as_deref(),
                ActorRuntime::Codex => session.codex_home.as_deref(),
                _ => None,
            };
            if let Some(dir) = dir {
                return usage_limits::account_scope_key_from_dir(runtime, dir, None);
            }
        }
        return usage_limits::account_scope_key(runtime, &BTreeMap::new());
    }

    // The environment a launch gets: a linked Profile's own, never the
    // member's dormant one. Unreadable values leave the account unknown.
    let env = super::actor_secrets::effective_values(home, group_id, actor).ok()?;
    usage_limits::account_scope_key(runtime, &env)
}

/// The Actor's `usage_limits` field: its last normalized report, or null when
/// its runtime has not reported one.
pub(crate) fn actor_field(home: &HomeLayout, group_id: &str, actor: &Actor) -> Value {
    let runtime =
        super::actor_profile_runtime::configured_runtime(home, actor).unwrap_or(actor.runtime);
    let scope = actor_account_scope(home, group_id, actor, runtime);
    let now = chrono::Utc::now();
    usage_limits::read_effective(home, group_id, &actor.id, runtime, scope.as_deref(), now)
        .map_or(Value::Null, |record| usage_limits::projection(&record, now))
}

/// A short key that changes whenever the projected report does.
pub(crate) fn fingerprint(field: &Value) -> String {
    if field.is_null() {
        return String::new();
    }
    serde_json::to_string(field).unwrap_or_default()
}

/// Record a usage report a managed session announced. Returns true when the
/// message was one, so it needs no further handling.
pub(crate) fn observe_managed_message(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    scope_key: Option<&str>,
    message: &Value,
) -> bool {
    let runtime = match message.get("method").and_then(Value::as_str) {
        Some(codex_app_server::NOTIFICATION) => ActorRuntime::Codex,
        Some(usage_limits::claude_statusline::STREAM_NOTIFICATION) => ActorRuntime::Claude,
        _ => return false,
    };
    let previous = usage_limits::read_effective(
        home,
        group_id,
        actor_id,
        runtime,
        scope_key,
        chrono::Utc::now(),
    );
    let report = if runtime == ActorRuntime::Claude {
        message.pointer("/params/info").and_then(|info| {
            usage_limits::claude_statusline::merge_rate_limit(previous.as_ref(), info)
        })
    } else {
        message
            .pointer("/params/rateLimits")
            .and_then(|limits| codex_app_server::merge(previous.as_ref(), limits))
    };
    if let Some(report) = report
        && let Err(error) =
            usage_limits::record_now_for_scope(home, group_id, actor_id, scope_key, report)
    {
        tracing::debug!(%error, group_id, actor_id, "failed to record usage limits");
    }
    true
}
