//! Shared Group replication between member instances (CCCC_SHARED_GROUP_V1 §3, §5, §8).
//!
//! The QUIC/iroh endpoint lives outside this crate and is registered by the `cccc`
//! binary, like the Connect LAN endpoint. This module owns the policy: who may
//! ask for what, the join handshake on the owner, and the pull-based sync loop.
//! Every replica pulls what it lacks from each member it can reach; a sync
//! request also tells the receiver to pull back, so new events spread quickly.
use cccc_contracts::Event;
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::shared_group::import::{ImportOutcome, export, import_with};
use cccc_core::shared_group::join_key::{JoinKey, OwnerAddr};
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

#[cfg(test)]
#[path = "shared_group_net_tests.rs"]
mod tests;

pub const MAX_FRAME: usize = 14 * 1024 * 1024;
const ROUND: Duration = Duration::from_secs(3);
const FETCH_BATCH: usize = 512;
const MAX_ADDRESSES: usize = 16;

/// Inbound requests, one per QUIC stream, from an authenticated peer key.
pub trait SharedGroupInbound: Send + Sync + 'static {
    fn handle(
        &self,
        peer_key: [u8; 32],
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

/// Most relay URLs kept for one member (§12).
const MAX_RELAYS: usize = 2;
/// Most relays one endpoint chooses its home relay from.
const MAX_HOME_CANDIDATES: usize = 8;

/// A member-hosted relay URL in its normal form, or `None` for anything else.
/// Relay URLs travel in the same `addresses` lists as `ip:port` entries; a
/// replica that predates relays keeps only the entries that parse as sockets.
fn relay_url(raw: &str) -> Option<String> {
    if raw.parse::<SocketAddr>().is_ok() {
        return None;
    }
    cccc_core::session_nodes::normalize_relay_url(raw).ok()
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
    Fetch {
        group_id: String,
        author: String,
        from_seq: u64,
        limit: usize,
    },
    /// A member asks the owner to remove it (§15), once the owner holds every
    /// event it wrote, up to `final_seq`.
    Leave { group_id: String, final_seq: u64 },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Response {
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
    Left {
        roster: Roster,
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
}

fn shared_dir(home: &HomeLayout) -> PathBuf {
    home.root().join("state").join("shared_groups")
}

fn peers_path(home: &HomeLayout, group_id: &str) -> PathBuf {
    shared_dir(home).join(group_id).join("peers.json")
}

fn load_peers(home: &HomeLayout, group_id: &str) -> Peers {
    read_json(&peers_path(home, group_id)).unwrap_or_default()
}

fn note_peer(home: &HomeLayout, group_id: &str, handle: &str, advertised: &[String]) {
    // Direct addresses first, then at most MAX_RELAYS relay URLs (§12).
    let mut addresses: Vec<String> = advertised
        .iter()
        .filter(|address| address.parse::<SocketAddr>().is_ok())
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
    let mut peers = load_peers(home, group_id);
    if peers.addresses.get(handle) != Some(&addresses) {
        peers.addresses.insert(handle.to_owned(), addresses);
        if let Err(error) = write_secret_json(&peers_path(home, group_id), &peers) {
            tracing::debug!(%error, "could not save shared Group peer addresses");
        }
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

/// Answer one request. Runs on a blocking thread: it reads and writes files.
pub(crate) fn answer(home: &HomeLayout, peer_key: [u8; 32], request: Request) -> Response {
    let peer = key_b64(peer_key);
    match request {
        Request::Join {
            group_id,
            key_id,
            secret,
            name,
            addresses,
        } => match admit(home, &group_id, &key_id, &secret, &peer, &name) {
            Ok((roster, handle)) => {
                note_peer(home, &group_id, &handle, &addresses);
                let group = GroupStore::new(home.clone()).and_then(|store| store.load(&group_id));
                let (title, topic) = group.map_or_else(
                    |_| (String::new(), String::new()),
                    |group| (group.title, group.topic),
                );
                Response::Joined {
                    roster,
                    title,
                    topic,
                }
            }
            Err(error) => refused(error.to_string()),
        },
        Request::Sync {
            group_id,
            roster,
            vv: their_vv,
            addresses,
        } => {
            let Ok(store) = SharedGroupStore::new(home, &group_id) else {
                return refused("unknown Group");
            };
            let Some(handle) = active_member(&store, &peer) else {
                // A removed member, or any member of a dissolved Group, learns the
                // final roster and nothing else, so its replica turns read-only.
                return match store.roster() {
                    Ok(roster) if roster.member_by_key(&peer).is_some() => Response::Synced {
                        roster,
                        vv: VersionVector::new(),
                        peers: BTreeMap::new(),
                    },
                    _ => refused("not a member of this Group"),
                };
            };
            // A newer roster spreads from whoever has it; only the owner signs one.
            let mut news = false;
            if let Ok(current) = store.roster()
                && roster.epoch > current.epoch
            {
                match store.save_roster(&roster) {
                    Ok(()) => news = true,
                    Err(error) => tracing::debug!(%error, "ignored a shared Group roster"),
                }
            }
            note_peer(home, &group_id, &handle, &addresses);
            // The peer is back: pull from it now rather than after its retry wait (§8),
            // but only when it holds something to pull. Waking on every sync would
            // have two idle members wake each other without end.
            note_reach(home, peer_key, true);
            let ours = store
                .state()
                .map(|state| state.version_vector())
                .unwrap_or_default();
            news |= missing(&ours, &their_vv).iter().any(|(author, from, _)| {
                // An event held here for the clock (§10) is not news: only
                // time releases it, and the periodic round retries.
                !refused_before(home, &group_id, peer_key, author, *from)
                    && !cccc_core::shared_group::import::is_waiting(home, &group_id, author, *from)
            });
            if news {
                wake(home);
            }
            match (store.roster(), store.state()) {
                (Ok(roster), Ok(state)) => Response::Synced {
                    roster,
                    vv: state.version_vector(),
                    peers: load_peers(home, &group_id).addresses,
                },
                _ => refused("this replica is unavailable"),
            }
        }
        Request::Fetch {
            group_id,
            author,
            from_seq,
            limit,
        } => {
            let Ok(store) = SharedGroupStore::new(home, &group_id) else {
                return refused("unknown Group");
            };
            if active_member(&store, &peer).is_none() {
                return refused("not a member of this Group");
            }
            match export(home, &group_id, &author, from_seq, limit.min(FETCH_BATCH)) {
                Ok(events) => Response::Events { events },
                Err(error) => refused(error.to_string()),
            }
        }
        Request::Leave {
            group_id,
            final_seq,
        } => match apply_leave(home, &group_id, &peer, final_seq) {
            Ok(Some(roster)) => Response::Left { roster },
            Ok(None) => {
                wake(home);
                refused("the owner is still catching up with this member")
            }
            Err(error) => refused(error.to_string()),
        },
    }
}

/// The owner changes its roster (§15): `change` edits it with this replica's
/// state at hand, then the owner signs and saves it and tells the others.
pub fn owner_change(
    home: &HomeLayout,
    group_id: &str,
    change: impl FnOnce(
        &mut Roster,
        &cccc_core::shared_group::store::ReplicaState,
    ) -> Result<(), RosterError>,
) -> io::Result<Roster> {
    let store = SharedGroupStore::new(home, group_id)?;
    let identity = InstanceIdentity::load(home)?;
    let roster = store.locked(|| {
        let mut roster = store.roster()?;
        if roster.owner_key != identity.public_key_b64 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "only the owner changes the members of a shared Group",
            ));
        }
        let before = roster.epoch;
        change(&mut roster, &store.state()?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        if roster.epoch != before {
            roster.sign(&identity)?;
            store.save_roster(&roster)?;
        }
        Ok(roster)
    })?;
    wake(home);
    Ok(roster)
}

/// The owner removes a leaving member once it holds that member's last event.
/// `None` means not yet: the owner pulls first and the member asks again.
fn apply_leave(
    home: &HomeLayout,
    group_id: &str,
    peer: &str,
    final_seq: u64,
) -> io::Result<Option<Roster>> {
    let store = SharedGroupStore::new(home, group_id)?;
    let roster = store.roster()?;
    let member = roster
        .member_by_key(peer)
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "not a member"))?;
    if member.removed.is_some() || roster.dissolved {
        return Ok(Some(roster));
    }
    let handle = member.handle.clone();
    if store.state()?.head(&handle).seq < final_seq {
        return Ok(None);
    }
    owner_change(home, group_id, |roster, state| {
        roster.remove(&handle, state.head(&handle).seq)
    })
    .map(Some)
}

fn active_member(store: &SharedGroupStore, peer: &str) -> Option<String> {
    let roster = store.roster().ok()?;
    roster
        .member_by_key(peer)
        .filter(|member| member.removed.is_none() && !roster.dissolved)
        .map(|member| member.handle.clone())
}

/// The owner admits a joiner (§5): check the key, add the member, sign the roster.
fn admit(
    home: &HomeLayout,
    group_id: &str,
    key_id: &str,
    secret: &str,
    peer: &str,
    name: &str,
) -> io::Result<(Roster, String)> {
    let store = SharedGroupStore::new(home, group_id)?;
    let identity = InstanceIdentity::load(home)?;
    store.locked(|| {
        let mut roster = store.roster()?;
        if roster.owner_key != identity.public_key_b64 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "only the owner admits members",
            ));
        }
        let mut keys = store.keys()?;
        let record = keys
            .iter_mut()
            .find(|record| record.key_id == key_id)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::PermissionDenied, "this key is not valid")
            })?;
        let mut checked = record.clone();
        checked
            .admit(secret, peer, chrono::Utc::now())
            .map_err(|refusal| io::Error::new(io::ErrorKind::PermissionDenied, refusal))?;
        let name = name.trim();
        let name = if name.is_empty() { "Member" } else { name };
        let (handle, added) = roster
            .admit_avoiding(peer, name, &known_agent_ids(home, group_id))
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))?;
        if added {
            roster.sign(&identity)?;
            store.save_roster(&roster)?;
        }
        *record = checked;
        store.save_keys(&keys)?;
        Ok((roster, handle))
    })
}

/// Every agent ID this Group has ever known (§6): current local agents, every
/// sealed event's author principal, and every agent card, removed ones included,
/// since the history keeps them and a new replica verifies that history.
fn known_agent_ids(home: &HomeLayout, group_id: &str) -> Vec<String> {
    let Ok(groups) = GroupStore::new(home.clone()) else {
        return Vec::new();
    };
    let mut ids: std::collections::BTreeSet<String> = groups
        .load(group_id)
        .map(|group| {
            cccc_core::actors::visible(&group)
                .map(|actor| actor.id.clone())
                .collect()
        })
        .unwrap_or_default();
    let events = groups
        .ledger_path(group_id)
        .and_then(|ledger| cccc_core::ledger::read_all(&ledger))
        .unwrap_or_default();
    for event in events
        .iter()
        .filter(|event| cccc_core::shared_group::SgMeta::of(event).is_some())
    {
        if !event.by.is_empty() && event.by != "system" && !event.by.starts_with("user") {
            ids.insert(event.by.clone());
        }
        if let Some(id) = event
            .data
            .get("actor")
            .and_then(|actor| actor.get("id"))
            .and_then(serde_json::Value::as_str)
        {
            ids.insert(id.to_owned());
        }
    }
    ids.into_iter().collect()
}

/// A key the owner hands out (§5).
pub fn create_key(
    home: &HomeLayout,
    group_id: &str,
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
    max_uses: Option<u32>,
) -> io::Result<JoinKey> {
    let store = SharedGroupStore::new(home, group_id)?;
    let identity = InstanceIdentity::load(home)?;
    let roster = store.roster()?;
    if roster.owner_key != identity.public_key_b64 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "only the owner creates join keys",
        ));
    }
    let key = JoinKey::create(
        group_id,
        &roster.owner_key,
        OwnerAddr {
            addresses: local_addresses(home),
            relays: own_relay(home).into_iter().collect(),
        },
        expires_at,
        max_uses,
    );
    store.locked(|| {
        let mut keys = store.keys()?;
        keys.push(KeyRecord::of(&key));
        store.save_keys(&keys)
    })?;
    Ok(key)
}

/// A join waiting for the owner: kept until it succeeds or is refused.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Joining {
    pub key: JoinKey,
    pub name: String,
    /// The project directory on this computer to attach once the replica exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub refused: bool,
}

fn joining_path(home: &HomeLayout, group_id: &str) -> PathBuf {
    shared_dir(home)
        .join("joining")
        .join(format!("{group_id}.json"))
}

pub fn begin_join(
    home: &HomeLayout,
    key: JoinKey,
    name: &str,
    directory: Option<String>,
) -> io::Result<()> {
    if GroupStore::new(home.clone())?.load(&key.group_id).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "this Group already exists on this instance",
        ));
    }
    let path = joining_path(home, &key.group_id);
    std::fs::create_dir_all(path.parent().expect("joining dir"))?;
    write_secret_json(
        &path,
        &Joining {
            key,
            name: name.to_owned(),
            path: directory,
            error: None,
            refused: false,
        },
    )?;
    wake(home);
    Ok(())
}

pub fn joining(home: &HomeLayout) -> Vec<Joining> {
    let Ok(entries) = std::fs::read_dir(shared_dir(home).join("joining")) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| read_json(&entry.path()).ok())
        .collect()
}

pub(crate) fn cancel_join(home: &HomeLayout, group_id: &str) -> io::Result<()> {
    match std::fs::remove_file(joining_path(home, group_id)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn addresses(list: &[String]) -> Vec<SocketAddr> {
    list.iter()
        .filter_map(|address| address.parse().ok())
        .collect()
}

async fn call(
    home: &HomeLayout,
    peer_key: [u8; 32],
    peer_addresses: &[String],
    request: &Request,
) -> Result<Response, String> {
    let host = host().ok_or("the shared Group endpoint is not available")?;
    let targets = addresses(peer_addresses);
    let relays: Vec<String> = peer_addresses
        .iter()
        .filter_map(|raw| relay_url(raw))
        .collect();
    if targets.is_empty() && relays.is_empty() {
        return Err("no known address for this member".into());
    }
    let bytes = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    let reply = host
        .send(home.clone(), peer_key, targets, relays, bytes)
        .await?;
    serde_json::from_slice(&reply).map_err(|error| error.to_string())
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(io::Error::other)?
}

/// Finish a pending join: dial the owner, then create the local replica.
async fn complete_join(home: &HomeLayout, pending: Joining) {
    let key = pending.key.clone();
    let Some(owner) = key_bytes(&key.owner_key) else {
        return;
    };
    let request = Request::Join {
        group_id: key.group_id.clone(),
        key_id: key.key_id.clone(),
        secret: key.secret.clone(),
        name: pending.name.clone(),
        addresses: advertised(home).await,
    };
    let owner_route: Vec<String> = key
        .owner_addr
        .addresses
        .iter()
        .chain(&key.owner_addr.relays)
        .cloned()
        .collect();
    let outcome = call(home, owner, &owner_route, &request).await;
    let home = home.clone();
    let result = blocking(move || {
        let path = joining_path(&home, &key.group_id);
        match outcome {
            Ok(Response::Joined {
                roster,
                title,
                topic,
            }) => {
                create_replica(&home, &key, &roster, &title, &topic)?;
                if let Some(dir) = &pending.path {
                    attach_directory(&home, &key.group_id, dir);
                }
                std::fs::remove_file(path)
            }
            Ok(Response::Refused { reason }) => {
                let mut record = pending;
                record.error = Some(reason);
                record.refused = true;
                write_secret_json(&path, &record)
            }
            Ok(_) => Ok(()),
            Err(error) => {
                let mut record = pending;
                record.error = Some(error);
                write_secret_json(&path, &record)
            }
        }
    })
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "could not finish joining a shared Group");
    }
}

/// Attach the directory chosen at join (§5 step 5). Best effort: the Group exists
/// either way, and the member can attach one later.
fn attach_directory(home: &HomeLayout, group_id: &str, dir: &str) {
    let attached = cccc_core::scope::detect(std::path::Path::new(dir)).and_then(|scope| {
        let store = GroupStore::new(home.clone())?;
        cccc_core::group_scope::attach(&store, group_id, scope)
    });
    if let Err(error) = attached {
        tracing::warn!(%error, group_id, "could not attach the directory chosen at join");
    }
}

fn create_replica(
    home: &HomeLayout,
    key: &JoinKey,
    roster: &Roster,
    title: &str,
    topic: &str,
) -> io::Result<()> {
    roster
        .verify()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if roster.group_id != key.group_id || roster.owner_key != key.owner_key {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the owner answered for another Group",
        ));
    }
    let identity = InstanceIdentity::load_or_create(home)?;
    if roster.member_by_key(&identity.public_key_b64).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the owner did not admit this instance",
        ));
    }
    let groups = GroupStore::new(home.clone())?;
    let now = cccc_contracts::utc_now();
    groups.import(cccc_core::GroupDoc {
        v: 1,
        group_id: key.group_id.clone(),
        generation: String::new(),
        title: if title.is_empty() {
            "Shared Group".into()
        } else {
            title.into()
        },
        topic: topic.into(),
        created_at: now.clone(),
        updated_at: now,
        running: false,
        state: cccc_contracts::GroupState::Active,
        active_scope_key: String::new(),
        scopes: Vec::new(),
        actors: Vec::new(),
        automation: serde_json::Map::new(),
        extra: serde_json::Map::new(),
    })?;
    let store = SharedGroupStore::new(home, &key.group_id)?;
    store.save_roster(roster)?;
    store.save_join_key(key)?;
    let mut state = store.state()?;
    state.joined_ms = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(0);
    store.save_state(&state)?;
    let owner_route: Vec<String> = key
        .owner_addr
        .addresses
        .iter()
        .chain(&key.owner_addr.relays)
        .cloned()
        .collect();
    note_peer(home, &key.group_id, &roster.owner().handle, &owner_route);
    Ok(())
}

/// Sync with one member: exchange rosters and version vectors, then pull what is missing.
async fn sync_member(
    home: &HomeLayout,
    group_id: &str,
    peer_key: [u8; 32],
    peer_addresses: Vec<String>,
) -> bool {
    let snapshot = {
        let (home, group_id) = (home.clone(), group_id.to_owned());
        blocking(move || {
            let store = SharedGroupStore::new(&home, &group_id)?;
            Ok((store.roster()?, store.state()?.version_vector()))
        })
        .await
    };
    let Ok((roster, vv)) = snapshot else {
        return true;
    };
    let request = Request::Sync {
        group_id: group_id.to_owned(),
        roster,
        vv: vv.clone(),
        addresses: advertised(home).await,
    };
    let Ok(Response::Synced {
        roster: theirs,
        vv: their_vv,
        peers,
    }) = call(home, peer_key, &peer_addresses, &request).await
    else {
        return false;
    };
    {
        let (home, group_id) = (home.clone(), group_id.to_owned());
        let _ = blocking(move || {
            let store = SharedGroupStore::new(&home, &group_id)?;
            if theirs.epoch > store.roster()?.epoch {
                store.save_roster(&theirs)?;
            }
            for (handle, addresses) in &peers {
                if !load_peers(&home, &group_id).addresses.contains_key(handle) {
                    note_peer(&home, &group_id, handle, addresses);
                }
            }
            Ok(())
        })
        .await;
    }
    'authors: for (author, mut from_seq, last) in missing(&vv, &their_vv) {
        if refused_before(home, group_id, peer_key, &author, from_seq) {
            continue;
        }
        while from_seq <= last {
            let fetch = Request::Fetch {
                group_id: group_id.to_owned(),
                author: author.clone(),
                from_seq,
                limit: FETCH_BATCH,
            };
            let Ok(Response::Events { events }) =
                call(home, peer_key, &peer_addresses, &fetch).await
            else {
                return true;
            };
            if events.is_empty() {
                break;
            }
            let count = events.len() as u64;
            let imported = {
                let (home, group_id) = (home.clone(), group_id.to_owned());
                blocking(move || {
                    let joined_ms = SharedGroupStore::new(&home, &group_id)?.state()?.joined_ms;
                    let mut fresh = Vec::new();
                    for event in &events {
                        let outcome = import_with(&home, &group_id, event, &mut |local| {
                            if authored_after(local, joined_ms) {
                                fresh.push(local.clone());
                            }
                        })?;
                        if let ImportOutcome::Rejected(reason) = outcome {
                            deliver(&home, &group_id, &fresh);
                            let seq = cccc_core::shared_group::SgMeta::of(event)
                                .map_or(0, |meta| meta.seq);
                            return Ok(Err((seq, reason.to_string())));
                        }
                    }
                    deliver(&home, &group_id, &fresh);
                    Ok(Ok(()))
                })
                .await
            };
            match imported {
                Ok(Ok(())) => from_seq += count,
                Ok(Err((seq, reason))) => {
                    // Skip only this author, and do not fetch the same event again.
                    note_rejection(home, group_id, peer_key, &author, seq, &reason);
                    continue 'authors;
                }
                Err(error) => {
                    tracing::warn!(group_id, %error, "could not import shared Group events");
                    return true;
                }
            }
        }
    }
    true
}

/// Whether an imported event was written after this replica joined (§11).
fn authored_after(event: &Event, joined_ms: u64) -> bool {
    cccc_core::shared_group::SgMeta::of(event)
        .and_then(|meta| cccc_core::shared_group::Hlc::parse(&meta.hlc))
        .is_some_and(|clock| clock.ms >= joined_ms)
}

/// Hand other members' new messages to this replica's own agents, through the
/// same path as a local message. Mail waits in the Inbox as it does locally.
fn deliver(home: &HomeLayout, group_id: &str, events: &[Event]) {
    let messages: Vec<&Event> = events
        .iter()
        .filter(|event| event.kind == "chat.message")
        .filter(|event| {
            event
                .data
                .get("message_mode")
                .and_then(serde_json::Value::as_str)
                != Some("mail")
        })
        .collect();
    if messages.is_empty() {
        return;
    }
    let Ok(group) = GroupStore::new(home.clone()).and_then(|store| store.load(group_id)) else {
        return;
    };
    for event in messages {
        let _ = crate::ops::actor_delivery::dispatch(home, &group, event);
    }
}

/// An event a peer served that failed verification, so that author is not
/// fetched from that peer again at that seq (§7: never partly applied).
type Refusals = Mutex<BTreeMap<(PathBuf, String, [u8; 32], String), u64>>;

fn refusals() -> &'static Refusals {
    static REFUSALS: OnceLock<Refusals> = OnceLock::new();
    REFUSALS.get_or_init(Default::default)
}

fn refused_before(
    home: &HomeLayout,
    group_id: &str,
    peer: [u8; 32],
    author: &str,
    from: u64,
) -> bool {
    refusals()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&(
            home.root().to_path_buf(),
            group_id.to_owned(),
            peer,
            author.to_owned(),
        ))
        .is_some_and(|seq| *seq == from)
}

/// The latest rejections per Group, newest last, for `shared_group_status` (§17).
type Errors = Mutex<BTreeMap<(PathBuf, String), Vec<serde_json::Value>>>;

fn errors() -> &'static Errors {
    static ERRORS: OnceLock<Errors> = OnceLock::new();
    ERRORS.get_or_init(Default::default)
}

const KEPT_ERRORS: usize = 20;

fn note_rejection(
    home: &HomeLayout,
    group_id: &str,
    peer: [u8; 32],
    author: &str,
    seq: u64,
    reason: &str,
) {
    tracing::warn!(
        group_id,
        author,
        seq,
        reason,
        "rejected a shared Group event from {author} at seq {seq}: {reason}"
    );
    refusals()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .insert(
            (
                home.root().to_path_buf(),
                group_id.to_owned(),
                peer,
                author.to_owned(),
            ),
            seq,
        );
    let mut all = errors().lock().unwrap_or_else(|poison| poison.into_inner());
    let list = all
        .entry((home.root().to_path_buf(), group_id.to_owned()))
        .or_default();
    list.push(serde_json::json!({
        "at": cccc_contracts::utc_now(),
        "author": author,
        "seq": seq,
        "reason": reason,
    }));
    if list.len() > KEPT_ERRORS {
        list.remove(0);
    }
}

/// Recent rejected events in this Group on this replica, newest last.
pub fn recent_errors(home: &HomeLayout, group_id: &str) -> Vec<serde_json::Value> {
    errors()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&(home.root().to_path_buf(), group_id.to_owned()))
        .cloned()
        .unwrap_or_default()
}

const PARALLEL_PEERS: usize = 8;
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

struct Cooldown {
    wait: Duration,
    until: std::time::Instant,
}

/// Members that could not be reached wait before the next attempt (§8).
type Cooldowns = Mutex<BTreeMap<(PathBuf, [u8; 32]), Cooldown>>;

fn cooldowns() -> &'static Cooldowns {
    static COOLDOWNS: OnceLock<Cooldowns> = OnceLock::new();
    COOLDOWNS.get_or_init(Default::default)
}

fn note_reach(home: &HomeLayout, key: [u8; 32], reached: bool) {
    let mut all = cooldowns()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let entry = (home.root().to_path_buf(), key);
    if reached {
        all.remove(&entry);
        return;
    }
    let wait = all.get(&entry).map_or(FIRST_RETRY, |cooldown| {
        (cooldown.wait * 2).min(LONGEST_RETRY)
    });
    all.insert(
        entry,
        Cooldown {
            wait,
            until: std::time::Instant::now() + wait,
        },
    );
}

/// One pass over every shared Group and pending join.
pub async fn round(home: &HomeLayout) {
    use_relays(home).await;
    for pending in joining(home).into_iter().filter(|pending| !pending.refused) {
        complete_join(home, pending).await;
    }
    let identity = match InstanceIdentity::load(home) {
        Ok(identity) => identity,
        Err(_) => return,
    };
    let Ok(groups) = SharedGroupStore::list(home) else {
        return;
    };
    for group_id in groups {
        let Ok(store) = SharedGroupStore::new(home, &group_id) else {
            continue;
        };
        let Ok(roster) = store.roster() else { continue };
        let own = roster.member_by_key(&identity.public_key_b64);
        if roster.dissolved || own.is_none_or(|own| own.removed.is_some()) {
            continue;
        }
        let peers = load_peers(home, &group_id);
        {
            let (home, group_id) = (home.clone(), group_id.clone());
            if let Err(error) =
                blocking(move || cccc_core::shared_group::agents::publish(&home, &group_id)).await
            {
                tracing::debug!(%error, "could not publish shared Group agents");
            }
        }
        {
            // Events held for the clock come due with time alone (§10), even
            // while the member that sent them is offline.
            let (home, group_id) = (home.clone(), group_id.clone());
            let released = blocking(move || {
                let joined_ms = SharedGroupStore::new(&home, &group_id)?.state()?.joined_ms;
                let mut fresh = Vec::new();
                let count =
                    cccc_core::shared_group::import::release_due(&home, &group_id, &mut |local| {
                        if authored_after(local, joined_ms) {
                            fresh.push(local.clone());
                        }
                    })?;
                deliver(&home, &group_id, &fresh);
                Ok(count)
            })
            .await;
            if let Err(error) = released {
                tracing::debug!(%error, "could not release held shared Group events");
            }
        }
        if store.is_leaving() {
            ask_to_leave(home, &store, &roster, &peers).await;
            continue;
        }
        let others: Vec<([u8; 32], Vec<String>)> = roster
            .active()
            .filter(|member| member.key != identity.public_key_b64)
            .filter_map(|member| {
                Some((
                    key_bytes(&member.key)?,
                    peers.addresses.get(&member.handle).cloned()?,
                ))
            })
            .collect();
        let due: Vec<_> = others
            .into_iter()
            .filter(|(key, _)| due(home, *key))
            .collect();
        futures_util::stream::iter(due)
            .for_each_concurrent(PARALLEL_PEERS, |(key, addresses)| {
                let group_id = group_id.clone();
                async move {
                    let reached = sync_member(home, &group_id, key, addresses).await;
                    note_reach(home, key, reached);
                }
            })
            .await;
    }
}

/// A leaving member asks the owner to apply it, and stops pulling meanwhile (§15).
/// The owner still pulls this member's last events through its own rounds.
async fn ask_to_leave(home: &HomeLayout, store: &SharedGroupStore, roster: &Roster, peers: &Peers) {
    let owner = roster.owner();
    let (Some(key), Some(addresses)) = (key_bytes(&owner.key), peers.addresses.get(&owner.handle))
    else {
        return;
    };
    let identity = match InstanceIdentity::load(home) {
        Ok(identity) => identity,
        Err(_) => return,
    };
    let Some(own) = roster.member_by_key(&identity.public_key_b64) else {
        return;
    };
    let Ok(state) = store.state() else { return };
    if !due(home, key) {
        return;
    }
    let request = Request::Leave {
        group_id: roster.group_id.clone(),
        final_seq: state.head(&own.handle).seq,
    };
    let answer = call(home, key, addresses, &request).await;
    note_reach(home, key, answer.is_ok());
    if let Ok(Response::Left { roster }) = answer
        && let Err(error) = store.save_roster(&roster)
    {
        tracing::debug!(%error, "could not save the roster after leaving");
    }
}

/// Whether a member is out of its retry wait (§8).
fn due(home: &HomeLayout, key: [u8; 32]) -> bool {
    let now = std::time::Instant::now();
    cooldowns().lock().map_or(true, |all| {
        all.get(&(home.root().to_path_buf(), key))
            .is_none_or(|cooldown| cooldown.until <= now)
    })
}

fn wakers() -> &'static Mutex<BTreeMap<PathBuf, Arc<tokio::sync::Notify>>> {
    static WAKERS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<tokio::sync::Notify>>>> = OnceLock::new();
    WAKERS.get_or_init(Default::default)
}

fn waker(home: &HomeLayout) -> Arc<tokio::sync::Notify> {
    wakers()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .entry(home.root().to_path_buf())
        .or_default()
        .clone()
}

/// Run the next round now instead of at the next tick.
pub(crate) fn wake(home: &HomeLayout) {
    waker(home).notify_one();
}

struct Inbound {
    home: HomeLayout,
}

impl SharedGroupInbound for Inbound {
    fn handle(
        &self,
        peer_key: [u8; 32],
        request: Vec<u8>,
    ) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        let home = self.home.clone();
        Box::pin(async move {
            let request: Request =
                serde_json::from_slice(&request).map_err(|_| "malformed request".to_owned())?;
            let response = tokio::task::spawn_blocking(move || answer(&home, peer_key, request))
                .await
                .map_err(|error| error.to_string())?;
            serde_json::to_vec(&response).map_err(|error| error.to_string())
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
struct PortFile {
    port: u16,
}

/// Start the endpoint and the sync loop while this instance has a shared Group or a join.
pub(crate) fn spawn(home: &HomeLayout) {
    let Some(host) = host() else { return };
    let home = home.clone();
    tokio::spawn(async move {
        // Refresh every replica's Group document mirror, so fields added since a
        // roster last changed (such as revocations) appear after an upgrade.
        let refresh = home.clone();
        let _ = blocking(move || {
            for group_id in SharedGroupStore::list(&refresh)? {
                if let Err(error) = SharedGroupStore::new(&refresh, &group_id)?.refresh_mirror() {
                    tracing::debug!(%error, group_id, "could not refresh a shared Group mirror");
                }
            }
            Ok(())
        })
        .await;
        let wake = waker(&home);
        let mut started = false;
        loop {
            let needed = !SharedGroupStore::list(&home).unwrap_or_default().is_empty()
                || !joining(&home).is_empty();
            if needed && !started {
                started = start(&host, &home).await;
            }
            if started {
                round(&home).await;
            }
            tokio::select! {
                () = tokio::time::sleep(ROUND) => {}
                () = wake.notified() => {}
            }
        }
    });
}

/// Start the registered endpoint now, without the sync loop. For tools and tests
/// that drive rounds themselves.
pub async fn start_endpoint(home: &HomeLayout) -> bool {
    match host() {
        Some(host) => start(&host, home).await,
        None => false,
    }
}

async fn start(host: &Arc<dyn SharedGroupHost>, home: &HomeLayout) -> bool {
    let Ok(identity) = InstanceIdentity::load_or_create(home) else {
        return false;
    };
    let saved: PortFile = read_json(&port_path(home)).unwrap_or_default();
    let inbound = Arc::new(Inbound { home: home.clone() });
    match host
        .start(home.clone(), identity.secret_seed(), saved.port, inbound)
        .await
    {
        Ok(port) => {
            bound_port()
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .insert(home.root().to_path_buf(), port);
            if port != saved.port {
                let _ = write_secret_json(&port_path(home), &PortFile { port });
            }
            true
        }
        Err(error) => {
            tracing::warn!(%error, "could not start the shared Group endpoint");
            false
        }
    }
}

pub async fn shutdown(home: &HomeLayout) {
    if let Some(host) = host() {
        host.stop(home.clone()).await;
    }
    bound_port()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(home.root());
}
