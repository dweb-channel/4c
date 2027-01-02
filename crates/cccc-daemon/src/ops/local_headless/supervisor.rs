mod control;
mod delivery;
mod launch;

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};

use cccc_contracts::{Actor, ActorRuntime, RunnerKind};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::Map;

use super::{HeadlessStatus, Session, poisoned};

#[cfg(all(test, unix))]
use cccc_contracts::Event;
#[cfg(all(test, unix))]
use std::sync::atomic::AtomicBool;

pub(crate) use control::{
    cancel_turn, respond_interaction, respond_permission, structured_state, switch_model,
};
#[cfg(test)]
pub use delivery::submit_batch;
#[cfg(test)]
pub(super) use delivery::{reconcile_owner_submission, submit_managed_terminal_input};
pub(crate) use delivery::{submit_batch_marked, submit_prepared};
pub(super) use launch::{attach_managed, launch_managed};
pub(crate) use launch::{legacy_codex_server, precheck_config, start_deepseek};

// Reachable from the `output` sibling module's session-level settle test,
// which needs the same fake control socket.
#[cfg(all(test, unix))]
#[path = "control_fixture.rs"]
pub(in crate::ops::local_headless) mod control_fixture;
#[cfg(all(test, unix))]
#[path = "shutdown_tests.rs"]
mod shutdown_tests;
#[cfg(all(test, unix))]
#[path = "viewer_detach_tests.rs"]
mod viewer_detach_tests;

pub(super) type Key = (String, String);

fn sessions() -> &'static RwLock<HashMap<Key, Arc<Session>>> {
    static SESSIONS: OnceLock<RwLock<HashMap<Key, Arc<Session>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn starts() -> &'static (Mutex<HashSet<Key>>, Condvar) {
    static STARTS: OnceLock<(Mutex<HashSet<Key>>, Condvar)> = OnceLock::new();
    STARTS.get_or_init(|| (Mutex::new(HashSet::new()), Condvar::new()))
}

pub(super) struct StartGuard {
    key: Key,
}

impl StartGuard {
    pub(super) fn acquire(key: &Key) -> io::Result<Self> {
        let (active, changed) = starts();
        let mut active = active.lock().map_err(|_| poisoned())?;
        while active.contains(key) {
            active = changed.wait(active).map_err(|_| poisoned())?;
        }
        active.insert(key.clone());
        Ok(Self { key: key.clone() })
    }
}

impl Drop for StartGuard {
    fn drop(&mut self) {
        let (active, changed) = starts();
        if let Ok(mut active) = active.lock() {
            active.remove(&self.key);
            changed.notify_all();
        }
    }
}

#[must_use]
pub fn supports(actor: &Actor) -> bool {
    uses_managed_session(actor)
}

/// Runtimes whose start can wait on the user in the member's terminal: a
/// Claude confirmation, or Hermes's first setup. When that ends before the
/// member connects, automatic starts pause until the user starts it again.
pub(crate) fn pauses_after_confirmation(runtime: ActorRuntime) -> bool {
    matches!(runtime, ActorRuntime::Claude | ActorRuntime::Hermes)
}

/// A Claude member runs on CCCC's own PTY unless it asks for Claude's
/// background session: that mode (`--bg`) adds a fixed rule against pushing to
/// or merging into the default branch.
pub(super) fn uses_managed_session(actor: &Actor) -> bool {
    actor.external_session_id.is_empty()
        && ((actor.runtime == ActorRuntime::Claude
            && (actor.background_session || actor.runner == RunnerKind::Headless))
            || matches!(
                actor.runtime,
                ActorRuntime::Codex
                    | ActorRuntime::Opencode
                    | ActorRuntime::Kilo
                    | ActorRuntime::Deepseek
                    | ActorRuntime::Pi
                    | ActorRuntime::Hermes
            )
            || actor.runtime.uses_direct_reply_stream(actor.runtime_mode))
}

pub fn start(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> io::Result<()> {
    actor.runtime.require_active()?;
    start_session(home, group, actor)
}

fn start_session(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> io::Result<()> {
    if !supports(actor) {
        return Ok(());
    }
    let key = (group.group_id.clone(), actor.id.clone());
    let _start = StartGuard::acquire(&key)?;
    if lookup(&key).is_some_and(|item| item.running()) {
        return Ok(());
    }
    if pauses_after_confirmation(actor.runtime) {
        super::confirmation_pause::ensure_allowed(&key)?;
    } else if let Some(reason) = super::confirmation_pause::authentication_pause(&key, actor)?
        .filter(|reason| reason.runtime() == actor.runtime)
    {
        return Err(reason.into_io());
    } else {
        // A prior confirmation does not govern another provider's next launch.
        super::confirmation_pause::retry(&key)?;
    }
    stop_locked(&key)?;

    launch::start_managed_agent(home, group, actor, key)
}

pub fn stop(group_id: &str, actor_id: &str) -> io::Result<()> {
    let key = (group_id.to_owned(), actor_id.to_owned());
    super::workspace_trust_recovery::cancel(&key)?;
    let _start = StartGuard::acquire(&key)?;
    stop_locked(&key)
}

/// A managed Actor's runtime session is only its viewer attachment (for
/// Agent View, `claude attach <job>`), never the provider job itself. A
/// reaped viewer exit must not reap the provider; detach the terminal and
/// let the session keep running. The provider's own exit still arrives
/// through the managed-session reader. Returns `false` when the actor has no
/// tracked managed session — the exit then follows the normal record path.
pub fn detach_after_viewer_exit(group_id: &str, actor_id: &str) -> io::Result<bool> {
    #[cfg(unix)]
    if let Some(result) = crate::session_owner::control(
        group_id,
        actor_id,
        None,
        crate::session_owner::Control::DetachViewer,
    )? {
        return result
            .as_bool()
            .ok_or_else(|| io::Error::other("invalid viewer detach result"));
    }
    let key = (group_id.to_owned(), actor_id.to_owned());
    let _start = StartGuard::acquire(&key)?;
    let Some(item) = lookup(&key) else {
        return Ok(false);
    };
    if item.detach_viewer()? {
        super::output::emit(&item, "headless.session.viewer_detached", Map::new());
    }
    Ok(true)
}

/// Reopen only the native attachment to a registered, healthy provider.
/// Called by write/control paths; status reads must never launch a viewer.
pub fn ensure_viewer(group_id: &str, actor_id: &str) -> io::Result<()> {
    #[cfg(unix)]
    if crate::session_owner::control(
        group_id,
        actor_id,
        None,
        crate::session_owner::Control::EnsureViewer,
    )?
    .is_some()
    {
        return Ok(());
    }
    let key = (group_id.to_owned(), actor_id.to_owned());
    let _start = StartGuard::acquire(&key)?;
    if let Some(item) = lookup(&key)
        && item.running()
    {
        item.reattach_viewer()?;
    }
    Ok(())
}

fn stop_locked(key: &Key) -> io::Result<()> {
    // A prompt may have been registered while stop was waiting for its start.
    super::workspace_trust_recovery::cancel(key)?;
    let Some(item) = lookup(key) else {
        return Ok(());
    };
    item.stop()?;
    let mut items = sessions().write().map_err(|_| poisoned())?;
    if items
        .get(key)
        .is_some_and(|current| Arc::ptr_eq(current, &item))
    {
        items.remove(key);
    }
    Ok(())
}

fn lifecycle_keys() -> io::Result<HashSet<Key>> {
    let mut keys = sessions()
        .read()
        .map_err(|_| poisoned())?
        .keys()
        .cloned()
        .collect::<HashSet<_>>();
    keys.extend(starts().0.lock().map_err(|_| poisoned())?.iter().cloned());
    keys.extend(super::workspace_trust_recovery::keys()?);
    Ok(keys)
}

pub fn stop_group(group_id: &str) -> io::Result<()> {
    let mut actor_ids = lifecycle_keys()?
        .into_iter()
        .filter(|key| key.0 == group_id)
        .map(|key| key.1)
        .collect::<HashSet<_>>();
    // A cancelled watcher may leave its protected terminal alive after launch
    // preparation fails; it still belongs to the Group being paused.
    actor_ids.extend(super::confirmation_terminal::group_actor_ids(group_id)?);
    for actor_id in actor_ids {
        stop(group_id, &actor_id)?;
        // Group pause stops managed owners. A pending confirmation has no
        // managed owner yet, so retire its protected terminal separately.
        super::confirmation_terminal::stop_owned(group_id, &actor_id)?;
    }
    Ok(())
}

/// Stops every managed Actor concurrently. Each stop waits for its provider
/// to confirm (up to ~10s for Agent View), so a serial loop over a busy host
/// outlives the launcher's forced-exit deadline and strands the remainder.
pub fn stop_all() -> io::Result<()> {
    let keys = lifecycle_keys()?;
    for key in &keys {
        super::workspace_trust_recovery::cancel(key)?;
    }
    let failures = std::thread::scope(|scope| {
        let handles = keys
            .iter()
            .map(|(group_id, actor_id)| {
                scope.spawn(move || {
                    stop(group_id, actor_id)
                        .map_err(|error| format!("{group_id}/{actor_id}: {error}"))
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .filter_map(|handle| match handle.join() {
                Ok(Ok(())) => None,
                Ok(Err(failure)) => Some(failure),
                Err(_) => Some("stop worker panicked".into()),
            })
            .collect::<Vec<_>>()
    });
    if failures.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "failed to stop managed Actors: {}",
            failures.join("; ")
        )))
    }
}

/// Sends one stop request per managed Actor and returns without waiting for
/// confirmation. Forced launcher exit calls this because Agent View workers are
/// not owned process trees and would otherwise keep running after the exit.
pub async fn kill_all_requests() {
    let items = match sessions().read() {
        Ok(items) => items.values().cloned().collect::<Vec<_>>(),
        Err(_) => return,
    };
    let mut tasks = tokio::task::JoinSet::new();
    for item in items {
        tasks.spawn(async move {
            if let Err(error) = item.managed.kill_request().await {
                tracing::warn!(
                    %error,
                    group_id = %item.group_id,
                    actor_id = %item.actor_id,
                    "forced exit could not request a managed Actor stop"
                );
            }
        });
    }
    while tasks.join_next().await.is_some() {}
}

#[must_use]
pub fn running(group_id: &str, actor_id: &str) -> bool {
    registered_running(group_id, actor_id).unwrap_or(false)
}

/// A failed managed session still owns its attached terminal until cleanup
/// succeeds. Preserve that distinction from an independent PTY session.
pub(crate) fn registered_running(group_id: &str, actor_id: &str) -> Option<bool> {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => {
            return snapshot.owner.as_ref().and_then(|owner| {
                matches!(
                    owner.identity,
                    super::super::actor_runtime::OwnerIdentity::Managed { .. }
                        | super::super::actor_runtime::OwnerIdentity::DeepSeek { .. }
                )
                .then_some(owner.state == super::super::actor_runtime::OwnerState::Running)
            });
        }
        Err(_) => return Some(false),
        Ok(None) => {}
    }
    lookup(&(group_id.to_owned(), actor_id.to_owned())).map(|item| item.running())
}

/// The registered session's generation, and whether it is running.
pub(crate) fn registered_generation(group_id: &str, actor_id: &str) -> Option<(String, bool)> {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => {
            return snapshot.owner.and_then(|owner| match owner.identity {
                super::super::actor_runtime::OwnerIdentity::Managed {
                    generation: Some(generation),
                } => Some((
                    generation,
                    owner.state == super::super::actor_runtime::OwnerState::Running,
                )),
                _ => None,
            });
        }
        Err(_) => return None,
        Ok(None) => {}
    }
    let item = lookup(&(group_id.to_owned(), actor_id.to_owned()))?;
    Some((item.managed.generation().to_owned(), item.running()))
}

pub(crate) fn registered_workspace(
    group_id: &str,
    actor_id: &str,
) -> Option<(bool, super::super::actor_runtime::LaunchWorkspace)> {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => {
            return snapshot.owner.and_then(|owner| {
                if matches!(
                    owner.identity,
                    super::super::actor_runtime::OwnerIdentity::Managed { .. }
                        | super::super::actor_runtime::OwnerIdentity::DeepSeek { .. }
                ) {
                    snapshot.workspace.map(|workspace| {
                        (
                            owner.state == super::super::actor_runtime::OwnerState::Running,
                            workspace,
                        )
                    })
                } else {
                    None
                }
            });
        }
        Err(_) => return None,
        Ok(None) => {}
    }
    let item = lookup(&(group_id.to_owned(), actor_id.to_owned()))?;
    Some((item.running(), item.workspace.clone()))
}

#[must_use]
pub fn status(group_id: &str, actor_id: &str) -> Option<HeadlessStatus> {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => return snapshot.managed_status,
        Err(_) => return None,
        Ok(None) => {}
    }
    let item = lookup(&(group_id.to_owned(), actor_id.to_owned()))?;
    let running = item.running();
    let state = item.observed_status()?;
    if !running && state.status != "error" {
        return None;
    }
    // A failed teardown retains an owned job whose execution is unverified.
    // Keep its error visible instead of projecting it as successfully stopped.
    Some(state)
}

/// True when this managed Actor's Runtime reports no work, so an early Mail
/// notice is admitted. Actors without a managed session report no state and
/// are never idle.
pub fn ready_for_mail_notice(group_id: &str, actor_id: &str) -> bool {
    #[cfg(unix)]
    match crate::session_owner::snapshot(group_id, actor_id) {
        Ok(Some(snapshot)) => return snapshot.ready_for_mail_notice,
        Err(_) => return false,
        Ok(None) => {}
    }
    lookup(&(group_id.to_owned(), actor_id.to_owned()))
        .is_some_and(|item| item.running() && item.ready_for_mail_notice())
}

pub(super) fn lookup(key: &Key) -> Option<Arc<Session>> {
    sessions().read().ok()?.get(key).cloned()
}
