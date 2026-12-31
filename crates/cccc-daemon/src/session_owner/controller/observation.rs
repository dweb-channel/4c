//! Maintenance observation, Chet/browser routing, member snapshots, and factory lookup.

use super::*;

/// An observation made without the Group write permit. Its captured scope
/// permits local decisions only, even if an owner was added after capture.
#[derive(Default)]
pub(crate) struct OwnerObservations {
    source: ObservationSource,
    snapshots: Arc<crate::session_owner::projection::Snapshots>,
    exited_terminals: Vec<OwnedTerminalExit>,
    provider_exits: Vec<OwnedProviderExit>,
}

#[derive(Default)]
enum ObservationSource {
    #[default]
    Local,
    Captured {
        controller: Arc<Controller>,
        revision: u64,
    },
    Unavailable(PathBuf),
}

impl OwnerObservations {
    pub(crate) fn unavailable(home: &HomeLayout) -> Self {
        Self {
            source: ObservationSource::Unavailable(home.root().to_path_buf()),
            ..Self::default()
        }
    }

    pub(crate) fn is_current(&self) -> bool {
        match &self.source {
            ObservationSource::Local => true,
            ObservationSource::Unavailable(_) => false,
            ObservationSource::Captured {
                controller,
                revision,
            } => {
                controller.revision.load(Ordering::Acquire) == *revision
                    && for_home(&controller.home)
                        .is_ok_and(|current| Arc::ptr_eq(&current, controller))
            }
        }
    }

    pub(crate) fn with_scope<T>(&self, read: impl FnOnce() -> T) -> T {
        let home = match &self.source {
            ObservationSource::Local => return read(),
            ObservationSource::Captured { controller, .. } => controller.home.root(),
            ObservationSource::Unavailable(home) => home.as_path(),
        };
        let snapshots = if self.is_current() {
            self.snapshots.clone()
        } else {
            Arc::default()
        };
        crate::session_owner::projection::captured(home, snapshots, read)
    }

    pub(crate) fn exited_terminals(&self) -> &[OwnedTerminalExit] {
        &self.exited_terminals
    }

    pub(crate) fn provider_exits(&self, group_id: &str) -> Vec<OwnedProviderExit> {
        self.provider_exits
            .iter()
            .filter(|exit| exit.actor.group_id == group_id)
            .cloned()
            .collect()
    }

    pub(crate) fn exit_group_ids(&self) -> Vec<String> {
        self.exited_terminals
            .iter()
            .map(|exit| exit.status.group_id.clone())
            .chain(
                self.provider_exits
                    .iter()
                    .map(|exit| exit.actor.group_id.clone()),
            )
            .collect()
    }
}

pub(in crate::session_owner) fn observe_owners_for_maintenance(
    home: &HomeLayout,
) -> io::Result<OwnerObservations> {
    let controller = for_home(home)?;
    let revision = controller.revision.load(Ordering::Acquire);
    let mut observed = OwnerObservations {
        source: ObservationSource::Captured {
            controller: controller.clone(),
            revision,
        },
        ..Default::default()
    };
    for client in clients_for_observation(home)? {
        let snapshots = client.owner_snapshot().map(|snapshot| {
            for terminal in snapshot.group_terminals.into_iter().flatten() {
                if terminal.state == GroupTerminalState::Exited
                    && let Ok(Some(held)) =
                        group_terminal_registration(&controller, &terminal.target.group_id)
                    && held.target == terminal.target
                    && Arc::ptr_eq(&held.client, &client)
                    && let Err(error) = change_group_terminal(&controller, &held, GroupTerminalAction::Stop)
                {
                    tracing::debug!(kind = ?error.kind(), "Group terminal exit cleanup remains unconfirmed");
                }
            }
            snapshot.actors
        });
        match &snapshots {
            Ok(members) => {
                let starts = controller
                    .members
                    .lock()
                    .map_err(poisoned)?
                    .values()
                    .filter(|entry| Arc::ptr_eq(&client, &entry.client) && entry.start_pending)
                    .cloned()
                    .collect::<Vec<_>>();
                for start in starts {
                    let _ = settle_start(&controller, &start);
                }
                for snapshot in members
                    .iter()
                    .filter(|member| member.observation_error.is_none())
                {
                    observe_exit(&mut observed, &controller, &client, snapshot)?;
                }
            }
            Err(error) => {
                tracing::debug!(owner_id = %client.address.owner_id, kind = ?error.kind(), "session owner could not be observed for maintenance")
            }
        }
        Arc::make_mut(&mut observed.snapshots).insert(
            client.address.instance.clone(),
            crate::session_owner::projection::capture(snapshots),
        );
    }
    Ok(observed)
}

pub(super) fn observe_exit(
    observed: &mut OwnerObservations,
    controller: &Controller,
    client: &Arc<Client>,
    snapshot: &ActorSnapshot,
) -> io::Result<()> {
    use crate::ops::actor_runtime::OwnerIdentity;

    let stopped = snapshot.terminal.as_ref().filter(|status| !status.running);
    if stopped.is_none() && !snapshot.provider_exited && !terminal_exited(snapshot) {
        return Ok(());
    }
    let actor = &snapshot.actor;
    let entry = controller
        .registration(&actor.group_id, &actor.actor_id)?
        .filter(|entry| {
            Arc::ptr_eq(client, &entry.client)
                && !entry.start_pending
                && same_member(&entry.actor, actor)
        });
    if terminal_exited(snapshot)
        && let Some(entry) = &entry
        && entry.actor == *actor
    {
        entry.terminal_exited.store(true, Ordering::Release);
    }
    // A setup terminal can acquire a managed generation without another Start.
    // Reconciliation compares the full event ID before sharing a confirmation.
    let confirmed = entry
        .filter(|entry| {
            entry.actor.generation.is_none() || entry.actor.generation == actor.generation
        })
        .map(|entry| Arc::clone(&entry.confirmed_exit));
    if snapshot.provider_exited {
        observed.provider_exits.push(OwnedProviderExit {
            actor: identity(actor, &client.address.owner_id),
            confirmed: confirmed.clone(),
        });
    }
    if let Some(status) = stopped {
        if let Some(managed) = &snapshot.managed_status {
            // Detach at the original holder outside the Group permit.
            if managed.pid.is_some() {
                let detach = Mutation::DetachViewer {
                    actor: actor.clone(),
                };
                if let Err(error) = wait_viewer_detach(client, detach) {
                    tracing::debug!(%error, "managed terminal detachment remains unconfirmed");
                }
            }
        } else if !matches!(
            snapshot.owner.as_ref().map(|owner| &owner.identity),
            Some(OwnerIdentity::Managed {
                generation: Some(_)
            })
        ) {
            // A detached viewer can outlive managed_status. Only the provider
            // reports that generation's exit, even before provider_exited arrives.
            observed.exited_terminals.push(OwnedTerminalExit {
                status: status.clone(),
                actor_created_at: actor.actor_created_at.clone(),
                confirmed,
            });
        }
    }
    Ok(())
}

pub(super) fn wait_viewer_detach(client: &Client, detach: Mutation) -> io::Result<()> {
    let operation = client.mutate(detach)?;
    let result = client.wait(&operation, Duration::from_secs(5));
    if matches!(
        client.query(&operation),
        Ok(OperationState::Finished { .. })
    ) {
        client.acknowledge(&operation)?;
    }
    result.map(drop)
}

/// Choose a holder only on an explicit Launch. The selection survives an
/// uncertain exchange. A subsequent Launch must first fence the lost stream
/// and see that the original holder has neither a session nor a pending start.
pub(in crate::session_owner) fn route_chet(
    home: &HomeLayout,
    command: serde_json::Value,
) -> io::Result<serde_json::Value> {
    let controller = for_home(home)?;
    let query = crate::session_owner::chet::is_query(&command);
    let key = home.chet_key();
    let chet = key.as_deref();
    let (client, pending, created) = if crate::session_owner::chet::is_launch(&command) {
        let _permit = crate::session_owner::chet_routing::launch_permit(home)?;
        let _construction = controller.construction.lock().map_err(poisoned)?;
        let previous = controller
            .chets
            .lock()
            .map_err(poisoned)?
            .get(&key)
            .cloned();
        if let Some(previous) = previous {
            previous.take_control()?;
            let held = previous.owner_snapshot()?.held_chets();
            if held.iter().any(|(held, _)| *held == key) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Chet already has a holder",
                ));
            }
        }
        let (client, created) = current_factory(&controller)?;
        controller
            .chets
            .lock()
            .map_err(poisoned)?
            .insert(key.clone(), client.clone());
        let pending = client.submit_chet(chet, command)?;
        (client, pending, created)
    } else {
        let client = controller
            .chets
            .lock()
            .map_err(poisoned)?
            .get(&key)
            .cloned();
        let Some(client) = client else {
            return if crate::session_owner::chet::is_discover(&command) {
                Ok(serde_json::Value::Null)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "Chet has no holder",
                ))
            };
        };
        let pending = client.submit_chet(chet, command)?;
        (client, pending, false)
    };
    // The provider may still be starting or waiting for its receipt. This
    // wait holds neither the construction mutex nor the control stream.
    let (reply, occupied) = client.receive_chet(pending)?;
    if created {
        retire_unused_factories(&controller);
    } else if !occupied && !query {
        retire_unused_factory(&controller, &client);
    }
    Ok(reply)
}

pub(in crate::session_owner) fn drain_chet(home: &HomeLayout) -> io::Result<()> {
    // The daemon has closed the same start gate held through launch
    // admission. No later launch can create or replace this holder.
    let controller = for_home(home)?;
    let mut holders = Vec::<Arc<Client>>::new();
    for client in controller.chets.lock().map_err(poisoned)?.values() {
        if !holders.iter().any(|known| Arc::ptr_eq(known, client)) {
            holders.push(client.clone());
        }
    }
    // Ask every holder first, so one that fails does not leave the others running.
    let pending: Vec<_> = holders
        .iter()
        .map(|client| {
            client.submit_chet(
                None,
                serde_json::json!({"op": crate::session_owner::chet_routing::STOP_ALL_CHET}),
            )
        })
        .collect();
    let mut result = Ok(());
    for (client, pending) in holders.iter().zip(pending) {
        match pending.and_then(|pending| client.receive_chet(pending)) {
            Ok((_, false)) => {}
            Ok((_, true)) => result = Err(io::Error::other("Chet shutdown is unconfirmed")),
            Err(error) => result = Err(error),
        }
    }
    result
}

pub(in crate::session_owner) fn browser_resources(
    home: &HomeLayout,
) -> io::Result<Vec<crate::session_owner::browser::BrowserResource>> {
    let mut resources = Vec::new();
    let mut profiles = std::collections::BTreeSet::new();
    for client in clients_for_observation(home)? {
        for resource in client.browsers()? {
            if resource.owner_id != client.address.owner_id
                || resource.instance != client.address.instance
                || !profiles.insert(resource.spec.profile.clone())
            {
                return Err(io::Error::other(
                    "browser resource identity is inconsistent or multiply held",
                ));
            }
            resources.push(resource);
        }
    }
    Ok(resources)
}

pub(in crate::session_owner) fn ensure_browser(
    home: &HomeLayout,
    spec: crate::session_owner::browser::BrowserLaunchSpec,
    programs: Option<crate::session_owner::browser::BrowserPrograms>,
) -> io::Result<crate::session_owner::browser::BrowserResource> {
    let controller = for_home(home)?;
    let construction = controller.construction.lock().map_err(poisoned)?;
    if let Some(resource) = browser_resources(home)?
        .into_iter()
        .find(|resource| resource.spec.profile == spec.profile)
    {
        match resource.state {
            crate::session_owner::browser::BrowserResourceState::Ready => {
                return if resource.spec.same_browser(&spec) {
                    Ok(resource)
                } else {
                    Err(io::Error::other(Failure::new(
                        "browser_settings_changed",
                        "the retained browser uses different launch settings; close it explicitly before changing them",
                    )))
                };
            }
            crate::session_owner::browser::BrowserResourceState::Exited => {
                // A confirmed exit is normal. Release the old holder's display
                // and profile lease before choosing the current launch factory.
                mutate_browser(
                    home,
                    &resource.instance,
                    Mutation::BrowserClose {
                        resource_id: resource.resource_id,
                        instance: resource.instance.clone(),
                    },
                )?;
            }
            _ => {
                return Err(io::Error::other(Failure::new(
                    "browser_unconfirmed",
                    resource.error.unwrap_or_else(|| {
                        "the requested browser profile is not yet confirmed".into()
                    }),
                )));
            }
        }
    }
    let (client, created) = current_factory(&controller)?;
    let operation = client.mutate(Mutation::BrowserEnsure { spec, programs })?;
    drop(construction);
    let result = wait_browser_operation(&client, &operation);
    if created {
        retire_unused_factories(&controller);
    }
    serde_json::from_value(result?).map_err(io::Error::other)
}

pub(in crate::session_owner) fn mutate_browser(
    home: &HomeLayout,
    instance: &str,
    mutation: Mutation,
) -> io::Result<serde_json::Value> {
    let closing = matches!(mutation, Mutation::BrowserClose { .. });
    let clients = clients_for_observation(home)?;
    // A failed launch remains closeable even when its resource cannot be
    // listed as positively observed. Find its actual owner by instance first.
    let client = clients
        .into_iter()
        .find(|client| client.address.instance == instance)
        .ok_or_else(|| {
            io::Error::other(Failure::new(
                "browser_instance_changed",
                "the browser holder instance is unavailable",
            ))
        })?;
    let operation = client.mutate(mutation)?;
    let result = wait_browser_operation(&client, &operation);
    if closing {
        retire_after_acknowledgement(&client);
    }
    result
}

pub(super) fn wait_browser_operation(
    client: &Arc<Client>,
    operation: &OperationId,
) -> io::Result<serde_json::Value> {
    let result = client.wait(operation, Duration::from_secs(60));
    if matches!(client.query(operation), Ok(OperationState::Finished { .. })) {
        client.acknowledge(operation)?;
    }
    result
}

pub(super) fn all_clients() -> io::Result<Vec<Arc<Client>>> {
    if let Some(home) = crate::session_owner::projection::captured_home() {
        let controller = controllers().lock().map_err(poisoned)?.get(&home).cloned();
        return controller.map_or_else(
            || {
                Err(io::Error::other(
                    "captured owner controller is no longer available",
                ))
            },
            |controller| clients_for_observation(&controller.home),
        );
    }
    let controllers = controllers()
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    for controller in controllers {
        result.extend(
            controller
                .clients
                .lock()
                .map_err(poisoned)?
                .values()
                .cloned(),
        );
    }
    Ok(result)
}

#[cfg(test)]
pub(in crate::session_owner) fn exited_terminals() -> io::Result<Vec<cccc_runtime::SessionStatus>> {
    let mut result = Vec::new();
    for client in all_clients()? {
        for snapshot in client.snapshots()? {
            if snapshot
                .managed_status
                .as_ref()
                .is_some_and(|status| status.pid.is_none())
            {
                continue;
            }
            if let Some(terminal) = snapshot.terminal.filter(|terminal| !terminal.running) {
                result.push(terminal);
            }
        }
    }
    Ok(result)
}

pub(in crate::session_owner) fn snapshot(
    group: &str,
    actor: &str,
) -> io::Result<Option<ActorSnapshot>> {
    if let Some(home) = crate::session_owner::projection::captured_home() {
        let controller = controllers().lock().map_err(poisoned)?.get(&home).cloned();
        if let Some(controller) = controller
            && let Some(member) = controller.registration(group, actor)?
        {
            if member.start_pending {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "member start is unconfirmed",
                ));
            }
            return snapshot_from([member.client.clone()], group, actor);
        }
    }
    snapshot_from(all_clients()?, group, actor)
}

pub(super) fn member_snapshot<'a>(
    snapshots: &'a [ActorSnapshot],
    group: &str,
    actor: &str,
) -> io::Result<Option<&'a ActorSnapshot>> {
    let mut matches = snapshots
        .iter()
        .filter(|snapshot| snapshot.actor.group_id == group && snapshot.actor.actor_id == actor);
    let Some(snapshot) = matches.next() else {
        return Ok(None);
    };
    if let Some(error) = &snapshot.observation_error {
        return Err(io::Error::other(error.clone()));
    }
    if matches.next().is_some() {
        return Err(io::Error::other(
            "member is registered with multiple session owners",
        ));
    }
    Ok(Some(snapshot))
}

pub(super) fn snapshot_from(
    clients: impl IntoIterator<Item = Arc<Client>>,
    group: &str,
    actor: &str,
) -> io::Result<Option<ActorSnapshot>> {
    Ok(observe_member(clients, group, actor)?.map(|(_, snapshot)| snapshot))
}

pub(super) fn observe_member(
    clients: impl IntoIterator<Item = Arc<Client>>,
    group: &str,
    actor: &str,
) -> io::Result<Option<(Arc<Client>, ActorSnapshot)>> {
    let mut found = None;
    for client in clients {
        let snapshots = client.projected_snapshots()?;
        if let Some(snapshot) = member_snapshot(&snapshots, group, actor)? {
            if found.is_some() {
                return Err(io::Error::other(
                    "member is registered with multiple session owners",
                ));
            }
            found = Some((client, snapshot.clone()));
        }
    }
    Ok(found)
}

pub(in crate::session_owner) fn client_for(actor: &ActorRef) -> io::Result<Arc<Client>> {
    for client in all_clients()? {
        if client.projected_snapshots()?.iter().any(|snapshot| {
            snapshot.actor.group_id == actor.group_id
                && snapshot.actor.actor_id == actor.actor_id
                && snapshot.actor.actor_created_at == actor.actor_created_at
        }) {
            return Ok(client);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "member has no session owner",
    ))
}

/// The caller holds construction through the first mutation admission.
pub(super) fn current_factory(controller: &Controller) -> io::Result<(Arc<Client>, bool)> {
    let home = &controller.home;
    let default_path = home.daemon_dir().join("session-owners/default.json");
    let mut owner_id: String = match cccc_core::fs::read_json(&default_path) {
        Ok(id) => id,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            cccc_core::fs::write_json(&default_path, &id)?;
            id
        }
        Err(error) => return Err(error),
    };
    let existing = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .get(&owner_id)
        .cloned();
    let available = match existing {
        Some(client) if client.current_start_factory()? => Some(client),
        Some(_) => {
            // Preserve existing members on their old code; new launches use
            // this execution source. Closed factories also need a replacement.
            owner_id = uuid::Uuid::new_v4().simple().to_string();
            cccc_core::fs::write_json(&default_path, &owner_id)?;
            None
        }
        None => None,
    };
    let created_factory = available.is_none();
    let client = match available {
        Some(client) => client,
        None => {
            let client = Arc::new(client::start(home, &owner_id)?);
            controller
                .clients
                .lock()
                .map_err(poisoned)?
                .insert(owner_id, client.clone());
            controller.changed();
            client
        }
    };
    Ok((client, created_factory))
}
