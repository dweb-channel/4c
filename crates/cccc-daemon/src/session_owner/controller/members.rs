//! Member launch lifecycle, replacement coordination, and `OwnedTarget` mutations.

use super::*;

pub(in crate::session_owner) fn start(
    home: &HomeLayout,
    actor: ActorRef,
    launch: PreparedLaunch,
) -> io::Result<ActorSnapshot> {
    start_with_wait(home, actor, launch, |client, operation| {
        client.wait(operation, Duration::from_secs(60))
    })
}

pub(super) fn start_with_wait(
    home: &HomeLayout,
    actor: ActorRef,
    launch: PreparedLaunch,
    wait: impl FnOnce(&Client, &OperationId) -> io::Result<serde_json::Value>,
) -> io::Result<ActorSnapshot> {
    let controller = for_home(home)?;
    let _construction = controller.construction.lock().map_err(poisoned)?;
    resolve_start(&controller, &actor)?;
    // Changing the default owner cannot authorize replacing old resources.
    // Their registration must first be removed by a confirmed native Stop.
    if snapshot_from(
        clients_for_observation(home)?,
        &actor.group_id,
        &actor.actor_id,
    )?
    .is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "member is still registered; confirm its stop before starting it again",
        ));
    }
    let (client, created_factory) = current_factory(&controller)?;
    // Publish and reserve its first Start before another constructor can make
    // this factory non-default and retire it as empty. Only admission is under
    // this lock; provider initialization still waits outside it.
    let mut tracked = None;
    let waiter = Arc::new(StartWaiter::default());
    let admission = client.mutate_tracked(
        Mutation::Start {
            actor: actor.clone(),
            launch: Box::new(launch),
        },
        |operation| {
            tracked = Some(controller.remember_start(
                &client,
                &actor,
                operation,
                Arc::downgrade(&waiter),
            )?);
            Ok(())
        },
    );
    if let Err(error) = &admission
        && error.get_ref().is_some_and(|cause| cause.is::<Failure>())
        && let Some(registration) = &tracked
    {
        replace_start(&controller, registration, None)?;
    }
    let operation = admission?;
    drop(_construction);
    let result = wait(&client, &operation);
    if let Some(registration) = &tracked {
        if let Ok(value) = &result {
            let snapshot: ActorSnapshot =
                serde_json::from_value(value.clone()).map_err(io::Error::other)?;
            if same_member(&snapshot.actor, &actor) {
                replace_start(&controller, registration, Some(snapshot.actor))?;
            }
            client.acknowledge(&operation)?;
        } else {
            // An execution error can leave an occupied reservation. Resolve
            // what the original owner can prove without replaying the Start.
            drop(waiter);
            let _ = settle_start(&controller, registration);
        }
    }
    let mut snapshot: ActorSnapshot = serde_json::from_value(result?).map_err(io::Error::other)?;
    if let Some(terminal) = &mut snapshot.terminal {
        terminal.launch = snapshot.terminal_launch;
    }
    // A new factory is ready. Failure to retire an old one must not undo Start.
    if created_factory {
        retire_unused_factories(&controller);
    } else {
        retire_unused_factory(&controller, &client);
    }
    Ok(snapshot)
}

pub(super) fn same_member(first: &ActorRef, second: &ActorRef) -> bool {
    first.group_id == second.group_id
        && first.actor_id == second.actor_id
        && first.actor_created_at == second.actor_created_at
}

pub(super) fn replace_start(
    controller: &Controller,
    previous: &Arc<MemberRegistration>,
    actor: Option<ActorRef>,
) -> io::Result<()> {
    let mut members = controller.members.lock().map_err(poisoned)?;
    let key = member_key(&previous.actor);
    if members
        .get(&key)
        .is_some_and(|current| Arc::ptr_eq(current, previous))
    {
        let stopped = previous
            .waiter
            .upgrade()
            .is_some_and(|w| w.stopped.load(Ordering::Acquire));
        if let Some(actor) = actor.filter(|_| !stopped) {
            members.insert(
                key,
                Arc::new(MemberRegistration {
                    client: previous.client.clone(),
                    actor,
                    start: previous.start.clone(),
                    start_pending: false,
                    waiter: Weak::new(),
                    terminal_exited: AtomicBool::new(false),
                    confirmed_exit: Default::default(),
                }),
            );
        } else {
            members.remove(&key);
        }
        controller.changed();
    }
    Ok(())
}

pub(super) fn resolve_start(controller: &Controller, actor: &ActorRef) -> io::Result<()> {
    if let Some(registration) = controller.registration(&actor.group_id, &actor.actor_id)?
        && registration.start_pending
    {
        if registration.waiter.upgrade().is_some() {
            return Err(unresolved_start());
        }
        registration.client.take_control()?;
        settle_start(controller, &registration)?;
    }
    Ok(())
}

pub(super) fn unresolved_start() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "previous member start is unconfirmed",
    )
}

pub(super) fn settle_start(
    controller: &Controller,
    registration: &Arc<MemberRegistration>,
) -> io::Result<()> {
    let Some(operation) = registration.pending_start() else {
        return Ok(());
    };
    let client = &registration.client;
    // Acknowledging a finished operation removes the result from the owner.
    // Recovery can take over only when the original caller has left.
    if registration.waiter.upgrade().is_some() {
        return Err(unresolved_start());
    }
    let (resolved, finished) = match client.query(operation)? {
        OperationState::NotAdmitted => (None, false),
        OperationState::Finished { .. } => {
            let actor = &registration.actor;
            let observed = client.snapshots()?.into_iter().find(|snapshot| {
                snapshot.actor.group_id == actor.group_id
                    && snapshot.actor.actor_id == actor.actor_id
            });
            match observed {
                Some(snapshot) if same_member(&snapshot.actor, actor) => {
                    (Some(snapshot.actor), true)
                }
                None => (None, true),
                _ => return Err(unresolved_start()),
            }
        }
        OperationState::Pending | OperationState::Unknown => return Err(unresolved_start()),
    };
    let released = resolved.is_none();
    replace_start(controller, registration, resolved)?;
    if finished {
        match client.acknowledge(operation) {
            Ok(()) if released => retire_unused_factory(controller, client),
            Ok(()) => {}
            Err(error) => {
                tracing::debug!(%error, "completed member start acknowledgement is pending")
            }
        }
    }
    Ok(())
}

pub(crate) struct OwnedTarget {
    pub(super) controller: Arc<Controller>,
    pub(super) registration: Arc<MemberRegistration>,
    pub(super) snapshot: ActorSnapshot,
    pub(super) observed: crate::session_owner::projection::Members,
}

impl OwnedTarget {
    pub(crate) fn observe<T>(&self, read: impl FnOnce() -> T) -> T {
        crate::session_owner::projection::captured(
            self.controller.home.root(),
            Arc::new(BTreeMap::from([(
                self.registration.client.address.instance.clone(),
                Ok(Arc::from([self.snapshot.clone()])),
            )])),
            read,
        )
    }

    pub(super) fn require_registration(&self) -> io::Result<()> {
        let actor = &self.snapshot.actor;
        let registration = self
            .controller
            .registration(&actor.group_id, &actor.actor_id)?;
        if for_home(&self.controller.home)
            .is_ok_and(|current| Arc::ptr_eq(&current, &self.controller))
            && registration.is_some_and(|entry| Arc::ptr_eq(&entry, &self.registration))
        {
            return Ok(());
        }
        Err(io::Error::other(
            "member registration changed before the operation",
        ))
    }

    pub(crate) fn stop(&self) -> io::Result<Option<cccc_runtime::SessionStatus>> {
        let actor = &self.snapshot.actor;
        self.require_registration()?;
        let client = &self.registration.client;
        let operation = client.mutate(Mutation::Stop {
            actor: actor.clone(),
        })?;
        client.wait(&operation, Duration::from_secs(60))?;
        self.controller.confirm_stop(&self.registration)?;
        if let Err(error) = client.acknowledge(&operation) {
            tracing::debug!(kind = ?error.kind(), "confirmed member stop acknowledgement is pending");
        } else {
            retire_unused_factory(&self.controller, client);
        }
        Ok(self.snapshot.terminal.clone().map(|mut status| {
            status.running = false;
            status
        }))
    }

    pub(crate) fn member_running(
        &self,
        group_id: &str,
        actor: &cccc_contracts::Actor,
    ) -> Option<bool> {
        let Some(entry) = self.controller.registration(group_id, &actor.id).ok()? else {
            return Some(false);
        };
        if entry.start_pending || entry.actor.actor_created_at != actor.created_at {
            return None;
        }
        if entry.terminal_exited.load(Ordering::Acquire) {
            return Some(false);
        }
        if !Arc::ptr_eq(&entry.client, &self.registration.client) {
            return None;
        }
        let snapshot = self.observed.iter().find(|observed| {
            same_member(&observed.actor, &entry.actor) && observed.observation_error.is_none()
        })?;
        use crate::ops::actor_runtime::OwnerState;
        match snapshot.owner.as_ref().map(|owner| owner.state) {
            Some(OwnerState::Running) if !snapshot.provider_exited => Some(true),
            Some(OwnerState::Exited) if entry.actor.generation.is_some() => {
                (snapshot.actor == entry.actor).then_some(false)
            }
            None if snapshot
                .terminal
                .as_ref()
                .is_some_and(|terminal| terminal.running) =>
            {
                Some(true)
            }
            _ => None,
        }
    }
}

pub(in crate::session_owner) fn running_target(
    home: &HomeLayout,
    group_id: &str,
    actor: &cccc_contracts::Actor,
) -> io::Result<Option<OwnedTarget>> {
    let controller = for_home(home)?;
    let Some(entry) = controller.registration(group_id, &actor.id)? else {
        return Ok(None);
    };
    let replaced = || {
        io::Error::other(Failure::new(
            "actor_replaced",
            "member creation identity changed",
        ))
    };
    if entry.actor.actor_created_at != actor.created_at {
        return Err(replaced());
    }
    if entry.start_pending {
        return Ok(None);
    }
    let observed = entry.client.projected_snapshots()?;
    let Some(snapshot) = member_snapshot(&observed, group_id, &actor.id)?.cloned() else {
        return Ok(None);
    };
    if !same_member(&entry.actor, &snapshot.actor) {
        return Err(replaced());
    }
    if snapshot.actor.generation.is_none()
        || !running(&snapshot)
        || snapshot.owner.as_ref().is_none_or(|owner| {
            owner.state != crate::ops::actor_runtime::OwnerState::Running
                || !entry.client.supports_target(owner)
        })
    {
        return Ok(None);
    }
    Ok(Some(OwnedTarget {
        controller,
        registration: entry,
        snapshot,
        observed,
    }))
}

pub(in crate::session_owner) fn perform(
    actor: &ActorRef,
    mutation: Mutation,
) -> io::Result<serde_json::Value> {
    let stopping = matches!(&mutation, Mutation::Stop { .. });
    let client = client_for(actor)?;
    let stopping_registration = if stopping {
        let controllers = controllers().lock().map_err(poisoned)?;
        let mut target = None;
        for controller in controllers.values() {
            if let Some(entry) = controller.registration(&actor.group_id, &actor.actor_id)?
                && Arc::ptr_eq(&entry.client, &client)
                && same_member(&entry.actor, actor)
            {
                target = Some((controller.clone(), entry));
                break;
            }
        }
        target
    } else {
        None
    };
    let operation = client.mutate(mutation)?;
    let result = client.wait(&operation, Duration::from_secs(60));
    if result.is_ok()
        && let Some((controller, entry)) = stopping_registration
    {
        // Stop waits for an admitted launch to leave the backend. Its execution
        // receipt may still be publishing, so keep an unresolved entry for maintenance.
        let _ = settle_start(&controller, &entry);
        controller.confirm_stop(&entry)?;
    }
    if matches!(
        client.query(&operation),
        Ok(OperationState::Finished { .. })
    ) {
        client.acknowledge(&operation)?;
        if stopping {
            retire_after_acknowledgement(&client);
        }
    }
    result
}
