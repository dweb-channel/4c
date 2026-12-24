//! Deduplicated user notification formatting and ledger delivery for automatic
//! fallback switching. Separated from scanning/state coordination to keep each
//! module focused on a single responsibility.
use cccc_contracts::{Actor, ActorRuntime};
use cccc_core::fallback_auto::{self, FallbackReason};
use cccc_core::{GroupStore, ledger};
use chrono::{DateTime, Local};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[allow(clippy::too_many_arguments)]
pub(super) fn append_user_message_once(
    store: &GroupStore,
    group_id: &str,
    actor_id: &str,
    actor_generation: &str,
    cycle_key: &str,
    kind: &str,
    text: &str,
    meta: Value,
) -> std::io::Result<bool> {
    let ledger_path = store.ledger_path(group_id)?;
    let event_id = derived_notice_id(group_id, actor_id, actor_generation, cycle_key, kind);
    if ledger::find_event(&ledger_path, &event_id)?.is_some() {
        return Ok(false);
    }
    let event = fallback_auto::build_user_notice_event(group_id, event_id, text, meta);
    ledger::append(&ledger_path, &event)?;
    Ok(true)
}

fn derived_notice_id(
    group_id: &str,
    actor_id: &str,
    actor_generation: &str,
    cycle_key: &str,
    kind: &str,
) -> String {
    Sha256::digest(format!(
        "cccc.fallback_auto:{group_id}:{actor_id}:{actor_generation}:{cycle_key}:{kind}"
    ))[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn display_actor_name(actor: &Actor) -> String {
    let title = actor.title.trim();
    if title.is_empty() {
        actor.id.clone()
    } else {
        title.to_owned()
    }
}

pub(super) fn runtime_display_label(wire_name: &str) -> String {
    match wire_name {
        "claude" => "Claude".into(),
        "codex" => "Codex".into(),
        "antigravity" => "AGY".into(),
        "gemini" => "Gemini".into(),
        "opencode" => "OpenCode".into(),
        "hermes" => "Hermes".into(),
        "deepseek" => "DeepSeek".into(),
        "qoder" => "Qoder".into(),
        "kimi" => "Kimi".into(),
        "pi" => "Pi".into(),
        other => other.to_owned(),
    }
}

/// Formats an RFC 3339 UTC timestamp into the user's local timezone (never raw UTC).
pub(super) fn format_local_reset_time(
    resets_at_utc: &str,
    now_local: DateTime<Local>,
) -> Option<String> {
    let parsed = DateTime::parse_from_rfc3339(resets_at_utc)
        .ok()?
        .with_timezone(&Local);
    if parsed.date_naive() == now_local.date_naive() {
        Some(parsed.format("%H:%M").to_string())
    } else {
        Some(parsed.format("%m-%d %H:%M").to_string())
    }
}

pub(super) fn format_switched_message(
    primary_runtime: ActorRuntime,
    reason: FallbackReason,
    actor_label: &str,
    fallback_label: &str,
    resets_at: Option<&str>,
    start_error: Option<&str>,
) -> String {
    let primary_label = runtime_display_label(primary_runtime.wire_name());
    let cause = match reason {
        FallbackReason::UsageLimit => "额度用完了",
        FallbackReason::BillingError => "余额用完了",
    };
    let mut message =
        format!("{primary_label} {cause}，{actor_label} 已换成 {fallback_label} 继续。");
    if reason != FallbackReason::BillingError
        && let Some(formatted) = resets_at.and_then(|at| format_local_reset_time(at, Local::now()))
    {
        message.push_str(&format!("预计 {formatted} 恢复。"));
    }
    if let Some(error) = start_error {
        message.push_str(&format!("但启动备用进程失败：{error}"));
    }
    message
}

pub(super) fn format_recovered_message(primary_runtime: ActorRuntime, actor_label: &str) -> String {
    let primary_label = runtime_display_label(primary_runtime.wire_name());
    format!("{primary_label} 额度已恢复，可以随时将 {actor_label} 切回主配置。")
}

pub(super) fn format_failed_message(
    primary_runtime: ActorRuntime,
    reason: FallbackReason,
    actor_label: &str,
    error_reason: &str,
) -> String {
    let primary_label = runtime_display_label(primary_runtime.wire_name());
    let cause = match reason {
        FallbackReason::UsageLimit => "额度用完了",
        FallbackReason::BillingError => "余额用完了",
    };
    format!("{primary_label} {cause}，但 {actor_label} 自动切到备用配置失败：{error_reason}。")
}

pub(super) fn format_ambiguous_rate_limit_message(
    primary_runtime: ActorRuntime,
    actor_label: &str,
) -> String {
    let primary_label = runtime_display_label(primary_runtime.wire_name());
    format!(
        "{primary_label} 遇到限流报错，但目前无法确认是否已用完额度，{actor_label} 未自动切换。如果已停在报错上，可以手动切换到备用配置。"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaitDirection {
    ToFallback,
    ToPrimary,
}

impl WaitDirection {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::ToFallback => "to_fallback",
            Self::ToPrimary => "to_primary",
        }
    }
}

pub(super) fn format_waiting_confirmation_message(
    actor_label: &str,
    runtime: ActorRuntime,
    direction: WaitDirection,
) -> String {
    let label = runtime_display_label(runtime.wire_name());
    match (direction, runtime) {
        (WaitDirection::ToFallback, _) => format!(
            "{actor_label} 已切到 {label}，但仍在终端等待确认（如工作目录信任提示），请前往终端确认后继续。"
        ),
        (WaitDirection::ToPrimary, ActorRuntime::Claude) => format!(
            "{actor_label} 已切回 {label}，但正在终端等待选择（如是否继续原会话），请前往终端确认后继续。"
        ),
        (WaitDirection::ToPrimary, _) => {
            format!("{actor_label} 已切回 {label}，但仍在终端等待确认，请前往终端确认后继续。")
        }
    }
}
