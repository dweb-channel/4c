use super::client::{self, Client};
use super::facade::{ExitConfirmation, OwnedProviderExit, OwnedTerminalExit};
use super::protocol::{
    ActorRef, ActorSnapshot, ExecutionFact, Failure, GroupTerminalAction, GroupTerminalRead,
    GroupTerminalRef, GroupTerminalState, Mutation, OperationId, OperationSource, OperationState,
    OwnerSnapshot, PreparedLaunch,
};
use super::receipt::{AgentIdentity, ShutdownMode, ShutdownReport};
use super::transport::Paths;
use cccc_core::HomeLayout;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

type OwnerClients = BTreeMap<String, Arc<Client>>;

struct Controller {
    home: HomeLayout,
    clients: Mutex<OwnerClients>,
    members: Mutex<BTreeMap<(String, String), Arc<MemberRegistration>>>,
    /// The holder of each Chet; None is the first one.
    chets: Mutex<BTreeMap<Option<String>, Arc<Client>>>,
    group_terminals: Mutex<BTreeMap<String, GroupTerminalRegistration>>,
    construction: Mutex<()>,
    revision: AtomicU64,
    deliveries: Mutex<BTreeMap<OperationSource, OperationId>>,
    recoveries: Mutex<BTreeMap<DeliveryRecoveryKey, (String, bool)>>,
}

type DeliveryRecoveryKey = (String, String, String, String);

// Only the Start caller keeps this alive. A confirmed Stop must not
// let a delayed Start reply put a stopped member back into service.
#[derive(Default)]
struct StartWaiter {
    stopped: AtomicBool,
}

struct MemberRegistration {
    client: Arc<Client>,
    actor: ActorRef,
    // Retain the operation identity across promotion of a pending Start, so
    // a concurrent Stop can remove this registration without removing a new one.
    start: Option<OperationId>,
    start_pending: bool,
    waiter: Weak<StartWaiter>,
    terminal_exited: AtomicBool,
    confirmed_exit: ExitConfirmation,
}

#[derive(Clone)]
struct GroupTerminalRegistration {
    client: Arc<Client>,
    target: GroupTerminalRef,
    start: Option<OperationId>,
}

impl MemberRegistration {
    fn pending_start(&self) -> Option<&OperationId> {
        self.start.as_ref().filter(|_| self.start_pending)
    }
}

fn member_key(actor: &ActorRef) -> (String, String) {
    (actor.group_id.clone(), actor.actor_id.clone())
}

impl Controller {
    fn changed(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    fn registration(
        &self,
        group: &str,
        actor: &str,
    ) -> io::Result<Option<Arc<MemberRegistration>>> {
        Ok(self
            .members
            .lock()
            .map_err(poisoned)?
            .get(&(group.to_owned(), actor.to_owned()))
            .cloned())
    }

    fn remember_start(
        &self,
        client: &Arc<Client>,
        actor: &ActorRef,
        operation: &OperationId,
        waiter: Weak<StartWaiter>,
    ) -> io::Result<Arc<MemberRegistration>> {
        let entry = Arc::new(MemberRegistration {
            client: client.clone(),
            actor: actor.clone(),
            start: Some(operation.clone()),
            start_pending: true,
            waiter,
            terminal_exited: AtomicBool::new(false),
            confirmed_exit: Default::default(),
        });
        self.members
            .lock()
            .map_err(poisoned)?
            .insert(member_key(actor), entry.clone());
        self.changed();
        Ok(entry)
    }

    fn confirm_stop(&self, registration: &Arc<MemberRegistration>) -> io::Result<()> {
        let mut members = self.members.lock().map_err(poisoned)?;
        let key = member_key(&registration.actor);
        if let Some(member) = members.get(&key)
            && (Arc::ptr_eq(member, registration)
                || (registration.start.is_some() && member.start == registration.start))
        {
            if let Some(waiter) = member.waiter.upgrade() {
                // Keep the receipt reachable if the caller leaves without reading it.
                waiter.stopped.store(true, Ordering::Release);
            } else if member.pending_start().is_none() {
                members.remove(&key);
            } else {
                return Ok(());
            }
            self.changed();
        }
        Ok(())
    }
}

fn controllers() -> &'static Mutex<BTreeMap<PathBuf, Arc<Controller>>> {
    static CONTROLLERS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<Controller>>>> = OnceLock::new();
    CONTROLLERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Discovery and takeover under the home lock. Incompatible or unavailable ownership is a
/// startup failure, never an empty registry that permits duplicate restoration.
pub(super) fn initialize(home: &HomeLayout) -> io::Result<super::StartupRetained> {
    let clients = discover(home)?;
    let mut retained = super::StartupRetained::default();
    let mut members: BTreeMap<_, Arc<MemberRegistration>> = BTreeMap::new();
    let mut group_terminals = BTreeMap::new();
    let mut chets = BTreeMap::new();
    for client in clients.values() {
        client.take_control()?;
        let observed = client.owner_snapshot()?;
        for (chet, _) in observed.held_chets() {
            if chets.insert(chet, client.clone()).is_some() {
                return Err(io::Error::other("Chet is registered with multiple holders"));
            }
        }
        for terminal in observed.group_terminals.iter().flatten() {
            let target = terminal.target.clone();
            if terminal.state == GroupTerminalState::Running {
                retained
                    .group_terminals
                    .push(target.identity(&client.address.owner_id));
            }
            let registration = GroupTerminalRegistration {
                client: client.clone(),
                target: target.clone(),
                start: None,
            };
            if group_terminals
                .insert(target.group_id.clone(), registration)
                .is_some()
            {
                return Err(io::Error::other(format!(
                    "Group {} has a terminal in multiple session owners",
                    target.group_id
                )));
            }
        }
        for snapshot in &observed.actors {
            let actor = snapshot.actor.clone();
            let key = member_key(&actor);
            if let Some(previous) = members.get(&key) {
                return Err(io::Error::other(format!(
                    "member {}/{} is registered with both session owners {} and {}",
                    actor.group_id,
                    actor.actor_id,
                    previous.client.address.owner_id,
                    client.address.owner_id,
                )));
            }
            members.insert(
                key,
                Arc::new(MemberRegistration {
                    client: client.clone(),
                    actor,
                    start: None,
                    start_pending: false,
                    waiter: Weak::new(),
                    terminal_exited: AtomicBool::new(terminal_exited(snapshot)),
                    confirmed_exit: Default::default(),
                }),
            );
        }
        retained.agents.extend(
            observed
                .actors
                .iter()
                .filter(|snapshot| running(snapshot))
                .map(|snapshot| identity(&snapshot.actor, &client.address.owner_id)),
        );
        // Startup takeover proves resource retention, not that Web has
        // reconnected. Its current-epoch PagesSet supplies that later fact.
        retained.agents.extend(
            observed
                .browsers
                .iter()
                .filter(|browser| {
                    browser.resource.state == super::browser::BrowserResourceState::Ready
                })
                .flat_map(|browser| browser.identities()),
        );
    }
    let controller = Arc::new(Controller {
        home: home.clone(),
        clients: Mutex::new(clients),
        members: Mutex::new(members),
        chets: Mutex::new(chets),
        group_terminals: Mutex::new(group_terminals),
        construction: Mutex::new(()),
        revision: AtomicU64::new(0),
        deliveries: Mutex::new(BTreeMap::new()),
        recoveries: Mutex::new(BTreeMap::new()),
    });
    controllers()
        .lock()
        .map_err(poisoned)?
        .insert(home.root().to_path_buf(), controller.clone());
    retire_unused_factories(&controller);
    Ok(retained)
}

/// Only a positive Retired reply permits forgetting a now non-default owner.
/// The owner checks its resources and unsettled facts under admission fencing.
fn retire_unused_factory(controller: &Controller, client: &Arc<Client>) {
    let default: io::Result<String> = cccc_core::fs::read_json(
        &controller
            .home
            .daemon_dir()
            .join("session-owners/default.json"),
    );
    if !default.is_ok_and(|default| default != client.address.owner_id) {
        return;
    }
    if let Err(error) = client.retire() {
        tracing::debug!(owner_id = %client.address.owner_id, kind = ?error.kind(), "old session factory still retains resources or unconfirmed retirement");
        return;
    }
    if let Ok(mut clients) = controller.clients.lock()
        && clients
            .get(&client.address.owner_id)
            .is_some_and(|stored| Arc::ptr_eq(stored, client))
    {
        clients.remove(&client.address.owner_id);
        if let Ok(mut members) = controller.members.lock() {
            members.retain(|_, member| !Arc::ptr_eq(&member.client, client));
        }
        if let Ok(mut chets) = controller.chets.lock() {
            chets.retain(|_, current| !Arc::ptr_eq(current, client));
        }
        if let Ok(mut terminals) = controller.group_terminals.lock() {
            terminals.retain(|_, terminal| !Arc::ptr_eq(&terminal.client, client));
        }
        controller.changed();
    }
}

fn retire_unused_factories(controller: &Controller) {
    let clients = match controller.clients.lock() {
        Ok(clients) => clients.values().cloned().collect::<Vec<_>>(),
        Err(_) => return,
    };
    for client in clients {
        retire_unused_factory(controller, &client);
    }
}

/// A completed Stop or final delivery acknowledgement may release an old factory.
fn retire_after_acknowledgement(client: &Arc<Client>) {
    let controllers = match controllers().lock() {
        Ok(controllers) => controllers.values().cloned().collect::<Vec<_>>(),
        Err(_) => return,
    };
    for controller in controllers {
        let registered = controller.clients.lock().is_ok_and(|clients| {
            clients
                .get(&client.address.owner_id)
                .is_some_and(|stored| Arc::ptr_eq(stored, client))
        });
        if registered {
            retire_unused_factory(&controller, client);
        }
    }
}

pub(super) fn enabled(home: &HomeLayout) -> bool {
    controllers()
        .lock()
        .is_ok_and(|controllers| controllers.contains_key(home.root()))
}

pub(super) fn require_available(
    home: &HomeLayout,
    group: Option<&str>,
    actor: Option<&str>,
) -> io::Result<()> {
    if let Some((group, actor)) = group.zip(actor)
        && super::projection::captured_home().as_deref() == Some(home.root())
    {
        return snapshot(group, actor).map(drop);
    }
    let controller = for_home(home)?;
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    for client in clients {
        for snapshot in client.projected_snapshots()?.iter() {
            if group.is_none_or(|group| snapshot.actor.group_id == group)
                && actor.is_none_or(|actor| snapshot.actor.actor_id == actor)
                && let Some(error) = &snapshot.observation_error
            {
                return Err(io::Error::other(error.clone()));
            }
        }
    }
    Ok(())
}

fn for_home(home: &HomeLayout) -> io::Result<Arc<Controller>> {
    controllers()
        .lock()
        .map_err(poisoned)?
        .get(home.root())
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotConnected,
                "session owner controller is not installed",
            )
        })
}

pub(super) fn clients_for_observation(home: &HomeLayout) -> io::Result<Vec<Arc<Client>>> {
    let controller = for_home(home)?;
    let clients = controller
        .clients
        .lock()
        .map_err(poisoned)?
        .values()
        .cloned()
        .collect();
    Ok(clients)
}

fn poisoned<T>(_: std::sync::PoisonError<T>) -> io::Error {
    io::Error::other("session owner controller lock poisoned")
}

mod delivery;
mod group_terminals;
mod members;
mod observation;
mod shutdown;

pub(crate) use group_terminals::{
    group_terminal_groups, perform_group_terminal, read_group_terminal, start_group_terminal,
};
pub(crate) use members::OwnedTarget;
pub(crate) use observation::OwnerObservations;

pub(super) use delivery::{DeliveryLookup, acknowledge_event, event_facts, submit};
pub(super) use group_terminals::group_terminal_attachment;
pub(super) use members::{perform, running_target, start};
#[cfg(test)]
pub(super) use observation::exited_terminals;
pub(super) use observation::{
    browser_resources, client_for, drain_chet, ensure_browser, mutate_browser,
    observe_owners_for_maintenance, route_chet, snapshot,
};
pub(super) use shutdown::{
    finish, forget_recovery, identity, recoveries, recovery_groups, running, stop_offline,
    track_recovery,
};

use group_terminals::{change_group_terminal, group_terminal_registration};
use members::{same_member, settle_start};
use observation::{current_factory, member_snapshot, observe_member, snapshot_from};
use shutdown::{discover, terminal_exited};

#[cfg(all(test, target_os = "linux", debug_assertions))]
use members::{replace_start, resolve_start, start_with_wait};
#[cfg(all(test, target_os = "linux", debug_assertions))]
use observation::observe_exit;
#[cfg(all(test, target_os = "linux", debug_assertions))]
use shutdown::{finish_clients, record_retired_owner};

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod tests;
