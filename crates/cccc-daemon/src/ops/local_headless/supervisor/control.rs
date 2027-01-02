use std::io;

use cccc_core::HomeLayout;

use super::lookup;
use crate::ops::codex_voice_analyst::LiveSwitch;
use crate::ops::local_headless::{block_on_managed, poisoned};

pub(crate) fn structured_state(group: &str, actor: &str) -> Option<serde_json::Value> {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group, actor) {
        Ok(Some(snapshot)) => return snapshot.structured,
        Err(_) => return None,
        Ok(None) => {}
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))?;
    // Working says whether the cancel control had a target when read: a started
    // turn, or an ACP prompt CCCC wrote that the provider has not reported started.
    let working = item.active_turn.lock().is_ok_and(|turn| turn.is_some())
        || item.managed.has_cancellable_prompt();
    Some(serde_json::json!({
        "generation": item.managed.generation(),
        "runtime": item.managed.runtime(),
        "runtime_mode": item.managed.runtime_mode(),
        "runner": if item.managed.has_native_tui() { "pty" } else { "headless" },
        "permissions": item.managed.permissions(),
        "running": item.running(),
        "working": working,
        "steer_target": item.steer_target(),
        "settings": item.managed.live_settings(),
    }))
}

pub(crate) fn respond_interaction(
    group: &str,
    actor: &str,
    generation: &str,
    request: &str,
    reply: serde_json::Value,
) -> io::Result<()> {
    #[cfg(unix)]
    if crate::session_owner::control(
        group,
        actor,
        Some(generation),
        crate::session_owner::Control::Interaction {
            request_id: request.into(),
            reply: reply.clone(),
        },
    )?
    .is_some()
    {
        return Ok(());
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "Actor is not running"))?;
    block_on_managed(item.managed.respond_interaction(generation, request, reply))
}

pub(crate) fn respond_permission(
    group: &str,
    actor: &str,
    generation: &str,
    request: &str,
    allow: bool,
) -> io::Result<()> {
    #[cfg(unix)]
    if crate::session_owner::control(
        group,
        actor,
        Some(generation),
        crate::session_owner::Control::Permission {
            request_id: request.into(),
            allow,
        },
    )?
    .is_some()
    {
        return Ok(());
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "Actor is not running"))?;
    block_on_managed(item.managed.respond_permission(generation, request, allow))
}

pub(crate) fn cancel_turn(
    group: &str,
    actor: &str,
    generation: &str,
    expected_turn_id: Option<&str>,
) -> io::Result<bool> {
    #[cfg(unix)]
    if let Some(result) = crate::session_owner::control(
        group,
        actor,
        Some(generation),
        crate::session_owner::Control::CancelTurn(expected_turn_id.map(str::to_owned)),
    )? {
        return result
            .as_bool()
            .ok_or_else(|| io::Error::other("invalid cancellation result"));
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "Actor is not running"))?;
    item.managed.require_generation(generation)?;
    let turn = item
        .active_turn
        .lock()
        .map_err(|_| poisoned())?
        .as_ref()
        .map(|turn| turn.turn_id.clone());
    if expected_turn_id.is_some() && turn.as_deref() != expected_turn_id {
        // Never fall through to cancelling a newly written, not-yet-started prompt.
        return Ok(false);
    }
    let Some(turn) = turn else {
        // An ACP or stream-json prompt can be cancelled from the moment it is written,
        // before the provider reports the turn started.
        return block_on_managed(item.managed.cancel_written_prompt(generation));
    };
    block_on_managed(item.managed.interrupt_if_current(generation, &turn))
}

/// Give a running member the model `command` names without restarting it.
pub(crate) fn switch_model(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    generation: &str,
    command: &[String],
) -> io::Result<LiveSwitch> {
    #[cfg(unix)]
    if let Some(result) = crate::session_owner::control(
        group,
        actor,
        Some(generation),
        crate::session_owner::Control::SwitchModel(command.to_vec()),
    )? {
        return serde_json::from_value(result).map_err(io::Error::other);
    }
    let item = lookup(&(group.to_owned(), actor.to_owned()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "Actor is not running"))?;
    item.managed.require_generation(generation)?;
    if item.active_turn.lock().map_err(|_| poisoned())?.is_some() {
        return Ok(LiveSwitch::restart("busy"));
    }
    let switched = block_on_managed(item.managed.switch_command(command));
    if matches!(switched, LiveSwitch::Applied { .. })
        && let Err(error) = crate::ops::runtime_session::antigravity::record_model(
            home,
            group,
            actor,
            item.managed.thread_id(),
            command,
        )
    {
        // The next start then sees a changed model and confirms it with agy.
        tracing::warn!(%error, "the switched model is not in the resume receipt");
    }
    Ok(switched)
}
