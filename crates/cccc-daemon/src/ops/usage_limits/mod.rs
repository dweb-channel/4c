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

const SCOPE_ENV_KEYS: [&str; 6] = [
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "HOME",
    "USERPROFILE",
    "ANTHROPIC_BASE_URL",
    "OPENAI_BASE_URL",
];

/// 计算成员对应的本机账号作用域，用于同账号成员共享最新额度快照。
/// 远端设备上的外部会话不参与本机共享，避免把本机账号额度错挂到远端成员上。
pub(crate) fn actor_account_scope(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
    runtime: ActorRuntime,
) -> Option<String> {
    if !matches!(runtime, ActorRuntime::Claude | ActorRuntime::Codex) {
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

    let mut env = BTreeMap::new();
    let collect = |env: &mut BTreeMap<String, String>, source: &BTreeMap<String, String>| {
        for key in SCOPE_ENV_KEYS {
            if let Some(value) = source.get(key) {
                env.insert(key.to_owned(), value.clone());
            }
        }
    };
    if let Ok(profile_env) = super::actor_profile_runtime::profile_secrets(home, actor) {
        collect(&mut env, &profile_env);
    }
    collect(&mut env, &actor.env);
    if let Ok(secrets) = super::actor_secrets::values(home, group_id, &actor.id) {
        collect(&mut env, &secrets);
    }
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
    if message.get("method").and_then(Value::as_str) != Some(codex_app_server::NOTIFICATION) {
        return false;
    }
    let previous = usage_limits::read_effective(
        home,
        group_id,
        actor_id,
        ActorRuntime::Codex,
        scope_key,
        chrono::Utc::now(),
    );
    if let Some(report) = message
        .pointer("/params/rateLimits")
        .and_then(|limits| codex_app_server::merge(previous.as_ref(), limits))
        && let Err(error) =
            usage_limits::record_now_for_scope(home, group_id, actor_id, scope_key, report)
    {
        tracing::debug!(%error, group_id, actor_id, "failed to record usage limits");
    }
    true
}
