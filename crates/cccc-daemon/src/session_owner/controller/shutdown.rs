//! Owner shutdown, offline stop, owner discovery, and delivery recovery tracking.

use super::*;

pub(in crate::session_owner) fn finish(
    home: &HomeLayout,
    mode: ShutdownMode,
    request_id: String,
) -> io::Result<ShutdownReport> {
    let controller = for_home(home)?;
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    let mut held = BTreeSet::new();
    let mut report = finish_clients(clients, mode, request_id, &mut held)?;
    if mode == ShutdownMode::PreserveAgents {
        let remote = crate::session_owner::remote::read(
            home,
            std::time::Instant::now() + Duration::from_secs(5),
            &held,
        )?;
        if !remote.refusals.is_empty() {
            return Err(io::Error::other(
                "saved remote member resources could not be confirmed",
            ));
        }
        report.unconfirmed.extend(remote.active);
    }
    // Do not remove on failure before collecting the report; a failed Stop
    // still owns resources and must remain discoverable to an offline Stop.
    controllers().lock().map_err(poisoned)?.remove(home.root());
    Ok(report)
}

pub(super) struct RetirementCheck {
    client: Arc<Client>,
    before: io::Result<OwnerSnapshot>,
    error: io::Error,
    stop_admitted: bool,
}

pub(super) fn finish_clients(
    clients: Vec<Arc<Client>>,
    mode: ShutdownMode,
    request_id: String,
    held: &mut BTreeSet<crate::session_owner::remote::MemberKey>,
) -> io::Result<ShutdownReport> {
    let mut report = ShutdownReport::new(std::process::id(), request_id, mode);
    // Allow up to one owner's StopAll cleanup window for these checks together.
    // The ordinary stop and query paths keep their existing waits.
    let retirement_deadline = Instant::now() + Duration::from_secs(10);
    let mut retirements = Vec::new();
    let mut first_error = None;
    for client in clients {
        let result = (|| -> io::Result<()> {
            match mode {
                ShutdownMode::PreserveAgents => {
                    client.release()?;
                    // Verify after releasing control; the returned identities are
                    // observation at this point, not a promise of future liveness.
                    let observed = client.owner_snapshot()?;
                    for snapshot in observed.actors {
                        // A local launch overrides its next-start Runtime settings.
                        // Collect only typed member processes: a leftover browser
                        // page cannot hide the member's current remote work.
                        held.insert((
                            snapshot.actor.group_id.clone(),
                            snapshot.actor.actor_id.clone(),
                            snapshot.actor.actor_created_at.clone(),
                        ));
                        if crate::session_owner::preservation::positively_exited(&snapshot) {
                            continue;
                        }
                        if running(&snapshot) {
                            report
                                .retained
                                .push(identity(&snapshot.actor, &client.address.owner_id));
                        } else {
                            report
                                .unconfirmed
                                .push(identity(&snapshot.actor, &client.address.owner_id));
                        }
                    }
                    for browser in observed.browsers {
                        match browser.resource.state {
                            crate::session_owner::browser::BrowserResourceState::Ready => {
                                report.retained.extend(browser.identities())
                            }
                            crate::session_owner::browser::BrowserResourceState::Exited => {}
                            _ => report.unconfirmed.extend(browser.identities()),
                        }
                    }
                    for terminal in observed.group_terminals.into_iter().flatten() {
                        let identity = terminal.target.identity(&client.address.owner_id);
                        match terminal.state {
                            GroupTerminalState::Running => {
                                report.retained_group_terminals.push(identity)
                            }
                            GroupTerminalState::Exited => {}
                            GroupTerminalState::Starting | GroupTerminalState::Unconfirmed => {
                                report.unconfirmed_group_terminals.push(identity);
                            }
                        }
                    }
                }
                ShutdownMode::Stop => {
                    // A failed observation must not prevent the explicit stop.
                    let before = client.owner_snapshot();
                    let operation = match client.mutate(Mutation::StopAll) {
                        Ok(operation) => operation,
                        Err(error) if client.can_check_retirement(&error) => {
                            retirements.push(RetirementCheck {
                                client: client.clone(),
                                before,
                                error,
                                stop_admitted: false,
                            });
                            return Ok(());
                        }
                        Err(error) => return Err(error),
                    };
                    match client.wait(&operation, Duration::from_secs(60)) {
                        Ok(result) => {
                            let stopped: Vec<ActorRef> = serde_json::from_value(
                                result
                                    .get("stopped")
                                    .cloned()
                                    .ok_or_else(|| io::Error::other("missing stopped set"))?,
                            )
                            .map_err(io::Error::other)?;
                            let unconfirmed: Vec<ActorRef> = serde_json::from_value(
                                result
                                    .get("unconfirmed")
                                    .cloned()
                                    .ok_or_else(|| io::Error::other("missing unconfirmed set"))?,
                            )
                            .map_err(io::Error::other)?;
                            report.confirmed_stopped.extend(
                                stopped
                                    .iter()
                                    .map(|actor| identity(actor, &client.address.owner_id)),
                            );
                            report.unconfirmed.extend(
                                unconfirmed
                                    .iter()
                                    .map(|actor| identity(actor, &client.address.owner_id)),
                            );
                            if result
                                .get("browsers_stopped")
                                .and_then(serde_json::Value::as_bool)
                                == Some(false)
                            {
                                return Err(io::Error::other(
                                    "browser resources remain unconfirmed; the owner retains their handles",
                                ));
                            }
                            if client.address.contract >= 3
                                && result
                                    .get("chet_stopped")
                                    .and_then(serde_json::Value::as_bool)
                                    != Some(true)
                            {
                                return Err(io::Error::other("Chet shutdown is unconfirmed"));
                            }
                            if client.address.contract >= 2 {
                                let terminals: crate::session_owner::group_terminals::StoppedGroupTerminals =
                                    serde_json::from_value(
                                        result.get("group_terminals").cloned().ok_or_else(
                                            || {
                                                io::Error::other(
                                                    "missing Group terminal stop result",
                                                )
                                            },
                                        )?,
                                    )
                                    .map_err(io::Error::other)?;
                                report.stopped_group_terminals.extend(
                                    terminals
                                        .stopped
                                        .iter()
                                        .map(|target| target.identity(&client.address.owner_id)),
                                );
                                report.unconfirmed_group_terminals.extend(
                                    terminals
                                        .unconfirmed
                                        .iter()
                                        .map(|target| target.identity(&client.address.owner_id)),
                                );
                            }
                            if let Err(error) = client.acknowledge(&operation) {
                                tracing::debug!(pid = client.address.pid, kind = ?error.kind(), "stopped owner result acknowledgement is pending");
                            }
                            if unconfirmed.is_empty()
                                && !report
                                    .unconfirmed_group_terminals
                                    .iter()
                                    .any(|target| target.owner_id == client.address.owner_id)
                                && let Err(error) = client.retire()
                            {
                                tracing::warn!(pid = client.address.pid, kind = ?error.kind(), "members stopped; empty owner retirement is pending");
                            }
                        }
                        Err(error) if client.can_check_retirement(&error) => {
                            retirements.push(RetirementCheck {
                                client: client.clone(),
                                before,
                                error,
                                stop_admitted: true,
                            });
                        }
                        Err(error) => record_unconfirmed_stop(&mut report, &client, before, error)?,
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            tracing::warn!(pid = client.address.pid, kind = ?error.kind(), "owner cleanup incomplete; continuing with other owners");
            first_error.get_or_insert(error);
        }
    }
    // Try each owner's normal stop before waiting on another stop to retire it.
    for RetirementCheck {
        client,
        before,
        error,
        stop_admitted,
    } in retirements
    {
        if client.confirm_retirement(retirement_deadline) {
            record_retired_owner(&mut report, &client, before);
            continue;
        }
        let result = if stop_admitted {
            record_unconfirmed_stop(&mut report, &client, before, error)
        } else {
            Err(error)
        };
        if let Err(error) = result {
            tracing::warn!(pid = client.address.pid, kind = ?error.kind(), "owner cleanup remains unconfirmed after checking retirement");
            first_error.get_or_insert(error);
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Ok(report)
}

pub(super) fn record_unconfirmed_stop(
    report: &mut ShutdownReport,
    client: &Client,
    before: io::Result<OwnerSnapshot>,
    error: io::Error,
) -> io::Result<()> {
    let Ok(before) = before else {
        return Err(error);
    };
    // An empty result cannot describe a failed stop of a login-only browser.
    if !before.held_chets().is_empty()
        || (before.actors.is_empty()
            && before.browsers.is_empty()
            && before.group_terminals.as_ref().is_none_or(Vec::is_empty))
        || before.browsers.iter().any(|browser| {
            browser.resource.state != crate::session_owner::browser::BrowserResourceState::Exited
                && browser.identities().next().is_none()
        })
    {
        return Err(error);
    }
    report.unconfirmed.extend(observed_members(&before, client));
    report
        .unconfirmed_group_terminals
        .extend(observed_group_terminals(&before, client));
    Ok(())
}

pub(super) fn record_retired_owner(
    report: &mut ShutdownReport,
    client: &Client,
    before: io::Result<OwnerSnapshot>,
) {
    tracing::info!(
        pid = client.address.pid,
        member_snapshot_available = before.is_ok(),
        "session owner retired during stop"
    );
    if let Ok(before) = before {
        report
            .confirmed_stopped
            .extend(observed_members(&before, client));
        report
            .stopped_group_terminals
            .extend(observed_group_terminals(&before, client));
    }
}

pub(super) fn observed_group_terminals<'a>(
    snapshot: &'a OwnerSnapshot,
    client: &'a Client,
) -> impl Iterator<Item = crate::session_owner::GroupTerminalIdentity> + 'a {
    snapshot
        .group_terminals
        .iter()
        .flatten()
        .map(|terminal| terminal.target.identity(&client.address.owner_id))
}

pub(super) fn observed_members<'a>(
    snapshot: &'a OwnerSnapshot,
    client: &'a Client,
) -> impl Iterator<Item = AgentIdentity> + 'a {
    snapshot
        .actors
        .iter()
        .map(|member| identity(&member.actor, &client.address.owner_id))
        .chain(
            snapshot
                .browsers
                .iter()
                .flat_map(|browser| browser.identities()),
        )
}

pub(in crate::session_owner) fn stop_offline(
    home: &HomeLayout,
) -> anyhow::Result<Option<ShutdownReport>> {
    let _lock = cccc_core::fs::try_exclusive_lock(&home.daemon_dir().join("ccccd.lock"))?
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::WouldBlock,
                "daemon still owns its home; cannot stop retained agents offline",
            )
        })?;
    // An ordinary stop withdraws an earlier Keep even when it fails, so that
    // receipt no longer hands its agents to an update.
    crate::session_owner::receipt::clear_shutdown_report(home)?;
    let (clients, discovery_error) = discover_all(home)?;
    // A holder can own a login window with no member in the shutdown report.
    if clients.is_empty() && discovery_error.is_none() {
        return Ok(None);
    }
    let stopped = finish_clients(
        clients.into_values().collect(),
        ShutdownMode::Stop,
        uuid::Uuid::new_v4().simple().to_string(),
        &mut BTreeSet::new(),
    );
    if let Some(error) = discovery_error {
        return Err(error.into());
    }
    let report = stopped?;
    crate::session_owner::receipt::write_shutdown_report(home, &report)?;
    Ok(Some(report))
}

pub(super) fn discover(home: &HomeLayout) -> io::Result<BTreeMap<String, Arc<Client>>> {
    let (clients, error) = discover_all(home)?;
    match error {
        Some(error) => Err(error),
        None => Ok(clients),
    }
}

// Discovery failures do not erase verified clients: an explicit offline Stop
// still reclaims every owner it can contact before returning an unknown result.
pub(super) fn discover_all(home: &HomeLayout) -> io::Result<(OwnerClients, Option<io::Error>)> {
    let directory = home.daemon_dir().join("session-owners");
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((BTreeMap::new(), None));
        }
        Err(error) => return Err(error),
    };
    let mut clients = BTreeMap::new();
    let mut first_error = None;
    for entry in entries {
        let result = (|| -> io::Result<Option<(String, Arc<Client>)>> {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                return Ok(None);
            }
            let owner_id = entry.file_name().to_string_lossy().into_owned();
            let paths = Paths::new(home, &owner_id)?;
            // A free instance lock proves only that this owner is dead. Its guard
            // ledger is retained for the next authorized construction/recovery.
            let lock = cccc_core::fs::try_exclusive_lock(&paths.lock)?;
            if lock.is_some() {
                if paths.address.exists() {
                    let reconciled = crate::session_owner::recovery::reconcile(&paths);
                    if matches!(reconciled, Ok(true)) {
                        return Ok(None);
                    }
                    let pid = client::load(home, &owner_id)
                        .ok()
                        .map(|address| address.pid.to_string())
                        .unwrap_or_else(|| "unknown".into());
                    return Err(io::Error::other(format!(
                        "session owner {owner_id} (last PID {pid}) has unconfirmed old work; no members were automatically restarted; run `cccc daemon process-recovery --owner session --owner-id {owner_id} list` to review, then retry verified cleanup or explicitly accept remaining risk; address {}, ownership evidence {}",
                        paths.address.display(),
                        paths.directory.join("owned-process-groups.json").display(),
                    )));
                }
                return Ok(None);
            }
            let address = client::load(home, &owner_id)?;
            Ok(Some((owner_id, Arc::new(Client::connect(address)?))))
        })();
        match result {
            Ok(Some((id, client))) => {
                clients.insert(id, client);
            }
            Ok(None) => {}
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    Ok((clients, first_error))
}

pub(in crate::session_owner) fn identity(actor: &ActorRef, owner_id: &str) -> AgentIdentity {
    AgentIdentity {
        group_id: actor.group_id.clone(),
        actor_id: actor.actor_id.clone(),
        actor_created_at: actor.actor_created_at.clone(),
        generation: actor.generation.clone(),
        owner_id: Some(owner_id.into()),
    }
}
pub(in crate::session_owner) fn running(snapshot: &ActorSnapshot) -> bool {
    snapshot.observation_error.is_none()
        && !snapshot.provider_exited
        && snapshot
            .owner
            .as_ref()
            .is_some_and(|owner| owner.state == crate::ops::actor_runtime::OwnerState::Running)
}

pub(super) fn terminal_exited(snapshot: &ActorSnapshot) -> bool {
    use crate::ops::actor_runtime::{OwnerIdentity, OwnerState};
    snapshot.observation_error.is_none()
        && snapshot.owner.as_ref().is_some_and(|owner| {
            matches!(owner.identity, OwnerIdentity::Pty { .. }) && owner.state == OwnerState::Exited
        })
}

pub(in crate::session_owner) fn track_recovery(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
    transport: &str,
    known_only: bool,
) -> io::Result<()> {
    let controller = for_home(home)?;
    if known_only
        && !controller
            .deliveries
            .lock()
            .map_err(poisoned)?
            .keys()
            .any(|source| {
                source.actor.group_id == group
                    && source.actor.actor_id == actor
                    && source.actor.actor_created_at == created
                    && source.event_ids.iter().any(|id| id == event)
            })
    {
        return Ok(());
    }
    let mut recoveries = controller.recoveries.lock().map_err(poisoned)?;
    if recoveries.len() >= 4096 {
        return Err(io::Error::other(
            "retained delivery recovery capacity is full",
        ));
    }
    recoveries.insert(
        (group.into(), actor.into(), created.into(), event.into()),
        (transport.into(), known_only),
    );
    Ok(())
}

pub(in crate::session_owner) fn recovery_groups() -> Vec<String> {
    let mut groups = std::collections::BTreeSet::new();
    if let Ok(controllers) = controllers().lock() {
        for controller in controllers.values() {
            if let Ok(recoveries) = controller.recoveries.lock() {
                groups.extend(recoveries.keys().map(|(group, _, _, _)| group.clone()));
            }
        }
    }
    groups.into_iter().collect()
}

pub(in crate::session_owner) fn recoveries(
    home: &HomeLayout,
    group: &str,
) -> io::Result<Vec<crate::session_owner::DeliveryRecovery>> {
    let controller = for_home(home)?;
    Ok(controller
        .recoveries
        .lock()
        .map_err(poisoned)?
        .iter()
        .filter(|((group_id, _, _, _), _)| group_id == group)
        .map(|((_, actor, created, event), (transport, known_only))| {
            (
                actor.clone(),
                created.clone(),
                event.clone(),
                transport.clone(),
                *known_only,
            )
        })
        .collect())
}

pub(in crate::session_owner) fn forget_recovery(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    created: &str,
    event: &str,
) -> io::Result<()> {
    for_home(home)?
        .recoveries
        .lock()
        .map_err(poisoned)?
        .remove(&(group.into(), actor.into(), created.into(), event.into()));
    Ok(())
}
