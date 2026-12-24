//! Deduplicated user notification formatting and ledger delivery for automatic
//! fallback switching. Separated from scanning/state coordination to keep each
//! module focused on a single responsibility.
use cccc_contracts::{Actor, ActorRuntime, utc_now};
use cccc_core::fallback_auto::{self, AutoSwitchState, FallbackReason};
use cccc_core::fallback_primaries;
use cccc_core::{GroupStore, HomeLayout, actors, ledger};
use chrono::{DateTime, Local, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{PendingAction, should_suppress_ambiguous_notice};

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

pub(super) fn human_failure_summary(error_code: &str) -> &'static str {
    match error_code {
        "profile_not_found" => "备用配置已不存在，请重新选择备用配置",
        "fallback_same_runtime" => "备用配置与主配置运行时相同，请更换备用配置",
        "invalid_profile" | "invalid_args" | "unsupported" => {
            "备用配置无效，请检查后重试或手动切换"
        }
        "forbidden" | "permission_denied" => "当前无权使用该备用配置，请检查权限或更换备用配置",
        "fallback_not_configured" => "未配置可用的备用配置，请重新设置",
        _ => "自动切到备用配置失败，请手动切换或检查备用配置",
    }
}

pub(super) fn format_switched_message(
    primary_runtime: ActorRuntime,
    reason: FallbackReason,
    actor_label: &str,
    fallback_label: &str,
    resets_at: Option<&str>,
    start_failed: bool,
) -> String {
    let primary_label = runtime_display_label(primary_runtime.wire_name());
    let cause = match reason {
        FallbackReason::UsageLimit => "额度用完了",
        FallbackReason::BillingError => "余额用完了",
    };
    if start_failed {
        return format!(
            "{primary_label} {cause}，{actor_label} 已切到 {fallback_label}，但未能自动启动，请前往成员面板手动启动。"
        );
    }
    let mut message =
        format!("{primary_label} {cause}，{actor_label} 已换成 {fallback_label} 继续。");
    if reason != FallbackReason::BillingError
        && let Some(formatted) = resets_at.and_then(|at| format_local_reset_time(at, Local::now()))
    {
        message.push_str(&format!("预计 {formatted} 恢复。"));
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
    error_code: &str,
) -> String {
    let primary_label = runtime_display_label(primary_runtime.wire_name());
    let cause = match reason {
        FallbackReason::UsageLimit => "额度用完了",
        FallbackReason::BillingError => "余额用完了",
    };
    let summary = human_failure_summary(error_code);
    format!("{primary_label} {cause}，{actor_label} {summary}。")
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

/// Dispatches non-switching user reminders under a per-Group write lock.
pub(crate) fn execute_notice(home: &HomeLayout, action: PendingAction) {
    match action {
        PendingAction::NotifySwitched { .. } => execute_notify_switched(home, action),
        PendingAction::NotifyRecovered { .. } => execute_notify_recovered(home, action),
        PendingAction::NotifyAmbiguousRateLimit { .. } => execute_notify_ambiguous(home, action),
        PendingAction::NotifyWaitingConfirmation { .. } => {
            execute_notify_waiting_confirmation(home, action)
        }
        PendingAction::AutoSwitch { .. } => {}
    }
}

/// Appends the deterministic automatic-switch user notice at most once and
/// marks `switched_notified_cycle`, shared by live switching and crash backfill.
#[allow(clippy::too_many_arguments)]
pub(super) fn send_switched_notice_once(
    store: &GroupStore,
    group_id: &str,
    actor_id: &str,
    actor_generation: &str,
    actor_label: &str,
    primary_runtime: ActorRuntime,
    target_runtime_wire: &str,
    reason: FallbackReason,
    cycle_key: &str,
    resets_at: Option<&str>,
    start_failed: bool,
) {
    let target_label = if target_runtime_wire.trim().is_empty() {
        "备用配置".to_owned()
    } else {
        runtime_display_label(target_runtime_wire)
    };
    let text = format_switched_message(
        primary_runtime,
        reason,
        actor_label,
        &target_label,
        resets_at,
        start_failed,
    );
    if append_user_message_once(
        store,
        group_id,
        actor_id,
        actor_generation,
        cycle_key,
        "switched",
        &text,
        json!({
            "kind": "fallback_auto_switched",
            "actor_id": actor_id,
            "primary_runtime": primary_runtime.wire_name(),
            "reason": reason,
            "resets_at": resets_at,
            "cycle_key": cycle_key,
            "start_failed": start_failed,
        }),
    )
    .is_ok()
    {
        let _ = store.mutate(group_id, |doc| {
            if let Some(current) = actors::find(doc, actor_id).cloned()
                && let Some(mut state) = fallback_auto::for_actor(doc, &current)
                && state.cycle_key == cycle_key
            {
                state.switched_notified_cycle = Some(cycle_key.to_owned());
                fallback_auto::upsert(doc, state);
            }
            Ok(())
        });
    }
}

/// Backfills the automatic-switch user notice if the daemon crashed after
/// committing `group.yaml` (or after writing the ledger event before persisting
/// `switched_notified_cycle`).
fn execute_notify_switched(home: &HomeLayout, action: PendingAction) {
    let PendingAction::NotifySwitched {
        group_id,
        actor_id,
        actor_generation,
        cycle_key,
        primary_runtime,
        target_runtime,
        reason,
        resets_at,
        start_failed,
    } = action
    else {
        return;
    };
    let Ok(store) = GroupStore::new(home.clone()) else {
        return;
    };
    let Ok(group) = store.load(&group_id) else {
        return;
    };
    let Some(actor) = actors::find(&group, &actor_id).cloned() else {
        return;
    };
    if actors::generation_identity(&actor) != actor_generation
        || !fallback_primaries::is_active(&group, &actor)
        || cccc_core::runtime_switches::has_pending(&group, &actor_id)
    {
        return;
    }
    let Some(state) = fallback_auto::for_actor(&group, &actor) else {
        return;
    };
    if state.trigger != Some(cccc_core::fallback_auto::FallbackTrigger::Auto)
        || state.cycle_key != cycle_key
        || state.switched_notified_cycle.as_deref() == Some(cycle_key.as_str())
    {
        return;
    }
    let actor_label = display_actor_name(&actor);
    send_switched_notice_once(
        &store,
        &group_id,
        &actor_id,
        &actor_generation,
        &actor_label,
        primary_runtime,
        target_runtime.wire_name(),
        reason,
        &cycle_key,
        resets_at.as_deref(),
        start_failed || state.switched_start_failed,
    );
}

/// Emits the one-time primary-quota recovery reminder to the user without
/// automatically restoring the primary runtime.
pub(crate) fn execute_notify_recovered(home: &HomeLayout, action: PendingAction) {
    let PendingAction::NotifyRecovered {
        group_id,
        actor_id,
        actor_generation,
        cycle_key,
        primary_runtime,
    } = action
    else {
        return;
    };
    let Ok(store) = GroupStore::new(home.clone()) else {
        return;
    };
    let Ok(group) = store.load(&group_id) else {
        return;
    };
    let Some(actor) = actors::find(&group, &actor_id).cloned() else {
        return;
    };
    if actors::generation_identity(&actor) != actor_generation
        || !fallback_primaries::is_active(&group, &actor)
    {
        return;
    }
    let Some(state) = fallback_auto::for_actor(&group, &actor) else {
        return;
    };
    if state.reason == Some(FallbackReason::BillingError)
        || state.cycle_key != cycle_key
        || state.recovered_notified_cycle.as_deref() == Some(cycle_key.as_str())
    {
        return;
    }

    let actor_label = display_actor_name(&actor);
    let text = format_recovered_message(primary_runtime, &actor_label);
    if append_user_message_once(
        &store,
        &group_id,
        &actor_id,
        &actor_generation,
        &cycle_key,
        "recovered",
        &text,
        json!({
            "kind": "fallback_primary_recovered",
            "actor_id": actor_id,
            "primary_runtime": primary_runtime.wire_name(),
            "cycle_key": cycle_key,
        }),
    )
    .is_ok()
    {
        let _ = store.mutate(&group_id, |doc| {
            if let Some(current) = actors::find(doc, &actor_id).cloned()
                && let Some(mut state) = fallback_auto::for_actor(doc, &current)
                && state.cycle_key == cycle_key
            {
                state.recovered_notified_cycle = Some(cycle_key.clone());
                fallback_auto::upsert(doc, state);
            }
            Ok(())
        });
    }
}

fn execute_notify_ambiguous(home: &HomeLayout, action: PendingAction) {
    let PendingAction::NotifyAmbiguousRateLimit {
        group_id,
        actor_id,
        actor_generation,
        primary_runtime,
        signal_recorded_at,
        error_details,
        last_assistant_message,
    } = action
    else {
        return;
    };
    let Ok(store) = GroupStore::new(home.clone()) else {
        return;
    };
    let Ok(group) = store.load(&group_id) else {
        return;
    };
    let Some(actor) = actors::find(&group, &actor_id).cloned() else {
        return;
    };
    if actors::generation_identity(&actor) != actor_generation
        || fallback_primaries::is_active(&group, &actor)
    {
        return;
    }
    let now = Utc::now();
    let existing = fallback_auto::for_actor(&group, &actor);
    if should_suppress_ambiguous_notice(existing.as_ref(), &signal_recorded_at, now) {
        return;
    }
    let actor_label = display_actor_name(&actor);
    let text = format_ambiguous_rate_limit_message(primary_runtime, &actor_label);
    if append_user_message_once(
        &store,
        &group_id,
        &actor_id,
        &actor_generation,
        &signal_recorded_at,
        "ambiguous_rate_limit",
        &text,
        json!({
            "kind": "fallback_ambiguous_rate_limit",
            "actor_id": actor_id,
            "primary_runtime": primary_runtime.wire_name(),
            "signal_recorded_at": signal_recorded_at,
        }),
    )
    .is_ok()
    {
        let notified_at = utc_now();
        let _ = store.mutate(&group_id, |doc| {
            if let Some(current) = actors::find(doc, &actor_id).cloned()
                && actors::generation_identity(&current) == actor_generation
            {
                let mut state = fallback_auto::for_actor(doc, &current)
                    .unwrap_or_else(|| AutoSwitchState::for_new(&current));
                state.ambiguous_notified_at = Some(notified_at.clone());
                state.ambiguous_notified_signal_at = Some(signal_recorded_at.clone());
                fallback_auto::upsert(doc, state);
            }
            Ok(())
        });
        fallback_auto::append_diagnostic(
            home,
            &group_id,
            &actor_id,
            "fallback_auto",
            "rate_limit",
            error_details.as_deref(),
            last_assistant_message.as_deref(),
            "notified_ambiguous_rate_limit",
        );
    }
}

fn execute_notify_waiting_confirmation(home: &HomeLayout, action: PendingAction) {
    let PendingAction::NotifyWaitingConfirmation {
        group_id,
        actor_id,
        actor_generation,
        session_started_at,
        runtime,
        direction,
    } = action
    else {
        return;
    };
    let Ok(store) = GroupStore::new(home.clone()) else {
        return;
    };
    let Ok(group) = store.load(&group_id) else {
        return;
    };
    let Some(actor) = actors::find(&group, &actor_id).cloned() else {
        return;
    };
    let expected_fallback = direction == WaitDirection::ToFallback;
    if actors::generation_identity(&actor) != actor_generation
        || fallback_primaries::is_active(&group, &actor) != expected_fallback
    {
        return;
    }
    let Some(state) = fallback_auto::for_actor(&group, &actor) else {
        return;
    };
    if state.not_ready_notified_session.as_deref() == Some(session_started_at.as_str()) {
        return;
    }
    let actor_label = display_actor_name(&actor);
    let text = format_waiting_confirmation_message(&actor_label, runtime, direction);
    if append_user_message_once(
        &store,
        &group_id,
        &actor_id,
        &actor_generation,
        &session_started_at,
        "waiting_confirmation",
        &text,
        json!({
            "kind": "fallback_waiting_confirmation",
            "actor_id": actor_id,
            "runtime": runtime.wire_name(),
            "direction": direction.as_str(),
            "session_started_at": session_started_at,
        }),
    )
    .is_ok()
    {
        let _ = store.mutate(&group_id, |doc| {
            if let Some(current) = actors::find(doc, &actor_id).cloned()
                && actors::generation_identity(&current) == actor_generation
            {
                let mut state = fallback_auto::for_actor(doc, &current)
                    .unwrap_or_else(|| AutoSwitchState::for_new(&current));
                state.not_ready_notified_session = Some(session_started_at.clone());
                fallback_auto::upsert(doc, state);
            }
            Ok(())
        });
    }
}
