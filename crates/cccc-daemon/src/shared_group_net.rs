//! Shared Group replication between member instances (CCCC_SHARED_GROUP_V1 §3, §5, §8).
//!
//! The QUIC/iroh endpoint lives outside this crate and is registered by the `cccc`
//! binary, like the Connect LAN endpoint. This module owns the policy: who may
//! ask for what, the join handshake on the owner, and the pull-based sync loop.
//! Every replica pulls what it lacks from each member it can reach; a sync
//! request also tells the receiver to pull back, so new events spread quickly.
use cccc_contracts::Event;
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::shared_group::import::{ImportOutcome, eligible_for_delivery, export, import_with};
use cccc_core::shared_group::join_key::{
    JoinKey, MAX_ADDRESSES, MAX_RELAYS, OwnerAddr, direct_address, relay_address, validate_group_id,
};
use cccc_core::shared_group::store::KeyRecord;
use cccc_core::shared_group::{Roster, RosterError, SharedGroupStore, VersionVector, missing};
use cccc_core::{GroupStore, HomeLayout, fs::read_json, fs::write_secret_json};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

mod attachments;
mod conflicts;
mod departures;
pub(crate) mod presence;
mod tasks;
mod workspace;
pub(crate) mod workspace_cleanup;

pub use attachments::fetch_attachment;
pub(crate) use departures::prepare_delete;
pub use tasks::{TaskReadError, read_tasks};
pub(crate) use workspace::attend as attend_folder;
pub use workspace::{
    add_folder, compare_conflict, continue_draft, decide_deletions, draft_retired,
    finish_agent_folders, folder_change, folder_history, folder_restore, folder_status,
    has_agent_folder, has_folder, members_to_update, open_agent_folder, ready as folder_ready,
    resolve_conflict, start_folder, waiting_decisions,
};

#[cfg(test)]
#[path = "shared_group_net_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "shared_group_net_delete_tests.rs"]
mod delete_tests;

pub const MAX_FRAME: usize = 14 * 1024 * 1024;
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 14 * 1024 * 1024;
const ROUND: Duration = Duration::from_secs(3);
const FETCH_BATCH: usize = 512;

/// Inbound requests, one per QUIC stream, from an authenticated peer key.
pub trait SharedGroupInbound: Send + Sync + 'static {
    fn handle(
        &self,
        peer_key: [u8; 32],
        paths: Vec<String>,
        request: Vec<u8>,
    ) -> BoxFuture<'static, Result<Vec<u8>, String>>;
}

/// The QUIC endpoint. Every method runs on the daemon runtime.
pub trait SharedGroupHost: Send + Sync + 'static {
    /// Bind with the instance key on `port` (0 picks one); returns the bound port.
    fn start(
        &self,
        home: HomeLayout,
        seed: [u8; 32],
        port: u16,
        inbound: Arc<dyn SharedGroupInbound>,
    ) -> BoxFuture<'static, anyhow::Result<u16>>;
    fn stop(&self, home: HomeLayout) -> BoxFuture<'static, ()>;
    /// One request on a fresh stream to the pinned key at the given direct
    /// addresses, or through the given relays (§12) when no direct path works.
    fn send(
        &self,
        home: HomeLayout,
        peer_key: [u8; 32],
        addresses: Vec<SocketAddr>,
        relays: Vec<String>,
        request: Vec<u8>,
    ) -> BoxFuture<'static, Result<Vec<u8>, String>>;
    /// The relays this endpoint may choose its home relay from, each with the
    /// auth token to present there, if any (§12).
    fn set_relays(&self, _home: HomeLayout, _relays: Vec<RelayRoute>) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
    /// The relay this endpoint is reachable through now, to advertise (§12).
    fn home_relay(&self, _home: HomeLayout) -> BoxFuture<'static, Option<String>> {
        Box::pin(async { None })
    }
}

/// A relay this instance's endpoint uses (§12), and the auth token it presents
/// there: only a joiner presents one, its join key, at the owner's relay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayRoute {
    pub url: String,
    pub token: Option<String>,
}

/// Most relays one endpoint chooses its home relay from.
const MAX_HOME_CANDIDATES: usize = 8;

/// A member-hosted relay URL in its normal form, or `None` for anything else.
/// Relay URLs travel in the same `addresses` lists as `ip:port` entries; a
/// replica that predates relays keeps only the entries that parse as sockets.
fn relay_url(raw: &str) -> Option<String> {
    relay_address(raw)
}

/// This instance's own relay, while it hosts one (§12).
pub fn own_relay(home: &HomeLayout) -> Option<String> {
    cccc_core::session_nodes::relay_status(home)
        .ok()
        .filter(|status| status.effective)
        .and_then(|status| status.public_url)
}

/// What this instance advertises to other members: its direct addresses, then
/// the relay it is reachable through.
async fn advertised(home: &HomeLayout) -> Vec<String> {
    let mut list = local_addresses(home);
    let relay = match host() {
        Some(host) => host.home_relay(home.clone()).await,
        None => None,
    };
    list.extend(relay.or_else(|| own_relay(home)));
    list
}

/// Choose the relays this endpoint takes its home relay from (§12). A member
/// that hosts a relay is reachable through its own; any other member, through
/// the relays other members advertise. A pending join adds the owner's relays
/// with the join key as the token, since the joiner is in no roster yet.
async fn use_relays(home: &HomeLayout) {
    let Some(host) = host() else { return };
    let mut routes: Vec<RelayRoute> = Vec::new();
    let mut add = |url: String, token: Option<String>| {
        if let Some(existing) = routes.iter_mut().find(|route| route.url == url) {
            if token.is_some() {
                existing.token = token;
            }
        } else if routes.len() < MAX_HOME_CANDIDATES {
            routes.push(RelayRoute { url, token });
        }
    };
    for pending in joining(home).into_iter().filter(|pending| !pending.refused) {
        let key = &pending.key;
        let token =
            cccc_core::shared_group::relay_join_token(&key.group_id, &key.key_id, &key.secret);
        for url in key
            .owner_addr
            .relays
            .iter()
            .filter_map(|raw| relay_url(raw))
        {
            add(url, Some(token.clone()));
        }
    }
    if let Some(own) = own_relay(home) {
        add(own, None);
    } else {
        for group_id in SharedGroupStore::list(home).unwrap_or_default() {
            for list in load_peers(home, &group_id).addresses.values() {
                for url in list.iter().filter_map(|raw| relay_url(raw)) {
                    add(url, None);
                }
            }
        }
        for url in departures::relay_hints(home) {
            add(url, None);
        }
    }
    host.set_relays(home.clone(), routes).await;
}

static HOST: OnceLock<Arc<dyn SharedGroupHost>> = OnceLock::new();

/// Register the endpoint implementation for this process. Later registrations are ignored.
pub fn register(host: Arc<dyn SharedGroupHost>) {
    let _ = HOST.set(host);
}

fn host() -> Option<Arc<dyn SharedGroupHost>> {
    HOST.get().cloned()
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    // An older replica can acquire the folder binding without another join.
    Folder {
        group_id: String,
    },
    Join {
        group_id: String,
        key_id: String,
        secret: String,
        name: String,
        addresses: Vec<String>,
    },
    Sync {
        group_id: String,
        roster: Roster,
        vv: VersionVector,
        addresses: Vec<String>,
    },
    Compare {
        group_id: String,
        heads: conflicts::Heads,
    },
    Fetch {
        group_id: String,
        author: String,
        from_seq: u64,
        limit: usize,
    },
    /// Read one bounded chunk of a specific signed chat attachment (§14).
    Attachment {
        group_id: String,
        event_id: String,
        seq: u64,
        sha256: String,
        offset: usize,
    },
    /// A member asks the owner to remove it (§15), once the owner holds every
    /// event it wrote, up to `final_seq`.
    Leave {
        group_id: String,
        final_seq: u64,
    },
    Workspace {
        group_id: String,
        ask: workspace::Ask,
    },
    /// What the member's agents do now. Unknown up to version 0.4.85.
    Presence {
        group_id: String,
    },
    /// One of the member's own tasks, or all its open ones (§10). Read only.
    /// Unknown up to version 0.4.87.
    Tasks {
        group_id: String,
        #[serde(default)]
        task_id: Option<String>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Response {
    Folder {
        endpoint: SocketAddr,
    },
    Joined {
        roster: Roster,
        title: String,
        topic: String,
    },
    Synced {
        roster: Roster,
        vv: VersionVector,
        peers: BTreeMap<String, Vec<String>>,
    },
    Events {
        events: Vec<Event>,
    },
    Attachment {
        offset: usize,
        data: String,
    },
    Left {
        roster: Roster,
    },
    Workspace {
        reply: workspace::Reply,
    },
    Presence {
        presence: presence::Presence,
    },
    Tasks {
        tasks: tasks::Tasks,
    },
    Refused {
        reason: String,
    },
}

/// Where each member was last seen, by handle. Hints only: the QUIC handshake pins
/// the member's key, so a wrong address fails rather than reaching someone else.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Peers {
    #[serde(default)]
    addresses: BTreeMap<String, Vec<String>>,
    // Authenticated peer key -> verified high water mark for our author.
    // Never forwarded as part of another member's address hints.
    #[serde(default)]
    received: BTreeMap<String, VersionVector>,
}

fn shared_dir(home: &HomeLayout) -> PathBuf {
    home.root().join("state").join("shared_groups")
}

fn peers_path(home: &HomeLayout, group_id: &str) -> PathBuf {
    shared_dir(home).join(group_id).join("peers.json")
}

fn load_peers(home: &HomeLayout, group_id: &str) -> Peers {
    let mut peers = read_json::<Peers>(&peers_path(home, group_id)).unwrap_or_default();
    if let Ok(roster) = SharedGroupStore::new(home, group_id).and_then(|store| store.roster()) {
        peers
            .received
            .retain(|key, _| !roster.dissolved && roster.active().any(|m| m.key == *key));
        peers.addresses.retain(|handle, _| {
            !roster.dissolved && roster.member(handle).is_some_and(|m| m.removed.is_none())
        });
    }
    peers
}

/// Local observations only. No third-party gossip or local ledger position
/// can certify a recipient, and a conflicting author has no safe prefix here.
pub(crate) fn received(
    home: &HomeLayout,
    roster: &Roster,
    state: &cccc_core::shared_group::store::ReplicaState,
    own: &cccc_core::shared_group::RosterMember,
) -> BTreeMap<String, VersionVector> {
    if roster.dissolved || own.removed.is_some() || state.conflicts.contains_key(&own.handle) {
        return BTreeMap::new();
    }
    let peers = load_peers(home, &roster.group_id);
    let last = state.head(&own.handle).seq;
    roster
        .active()
        .filter(|m| m.key != own.key)
        .filter_map(|m| {
            let seq = *peers.received.get(&m.key)?.get(&own.handle)?;
            (seq > 0 && seq <= last).then(|| {
                (
                    m.handle.clone(),
                    VersionVector::from([(own.handle.clone(), seq)]),
                )
            })
        })
        .collect()
}

fn note_peer(home: &HomeLayout, group_id: &str, handle: &str, advertised: &[String]) {
    // Direct addresses first, then at most MAX_RELAYS relay URLs (§12).
    let mut addresses: Vec<String> = advertised
        .iter()
        .filter(|address| direct_address(address).is_some())
        .take(MAX_ADDRESSES)
        .cloned()
        .collect();
    addresses.extend(
        advertised
            .iter()
            .filter_map(|raw| relay_url(raw))
            .take(MAX_RELAYS),
    );
    if addresses.is_empty() {
        return;
    }
    let Ok(store) = SharedGroupStore::new(home, group_id) else {
        return;
    };
    if let Err(error) = store.locked(|| {
        let mut peers = load_peers(home, group_id);
        if peers.addresses.get(handle) != Some(&addresses) {
            peers.addresses.insert(handle.to_owned(), addresses);
            write_secret_json(&peers_path(home, group_id), &peers)?;
        }
        Ok(())
    }) {
        tracing::debug!(%error, "could not save shared Group peer addresses");
    }
}

/// The bound UDP port, while the endpoint runs.
fn bound_port() -> &'static Mutex<BTreeMap<PathBuf, u16>> {
    static PORTS: OnceLock<Mutex<BTreeMap<PathBuf, u16>>> = OnceLock::new();
    PORTS.get_or_init(Default::default)
}

pub fn local_addresses(home: &HomeLayout) -> Vec<String> {
    let port = bound_port()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(home.root())
        .copied();
    port.map(cccc_core::connect_lan::advertised)
        .unwrap_or_default()
}

fn port_path(home: &HomeLayout) -> PathBuf {
    shared_dir(home).join("port.json")
}

fn key_b64(key: [u8; 32]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(key)
}

fn key_bytes(key: &str) -> Option<[u8; 32]> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(key)
        .ok()?
        .try_into()
        .ok()
}

fn refused(reason: impl Into<String>) -> Response {
    Response::Refused {
        reason: reason.into(),
    }
}

mod answer;
mod join;
mod runtime;
mod sync;

pub(crate) use answer::answer;
pub use answer::owner_change;
pub use join::{Joining, begin_join, create_key, folder_endpoint, joining};
pub(crate) use join::{begin_join_with_folder, cancel_join, existing_key};
pub use runtime::{round, shutdown, start_endpoint};
pub(crate) use runtime::{spawn, wake};
pub use sync::recent_errors;

use answer::{active_member, merge_roster};
#[cfg(test)]
use answer::{admit, history_page};
#[cfg(test)]
use join::create_replica;
use join::{blocking, call, complete_join};
#[cfg(test)]
use runtime::{Inbound, cooldowns, start, waker};
use runtime::{PARALLEL_PEERS, due, note_reach};
use sync::{
    PEER_BUDGET, PeerId, clear_history_errors, cursors, deliver, note_history_error, refusals,
    refused_before, sync_member, wanted,
};
#[cfg(test)]
use sync::{rotate_authors, validate_batch};
