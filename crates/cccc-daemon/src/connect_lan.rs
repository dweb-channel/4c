//! Connect LAN peer transport (CCCC_CONNECT_V1 "LAN peer transport").
//!
//! The QUIC/iroh endpoint is implemented outside this crate and registered by the `cccc`
//! binary, like the device-session gateway. This module owns the policy: when to listen,
//! which peers to dial, cooldowns, and how an inbound request reaches `connect_peer_receive`.
//! A LAN request carries the same signed proof as HTTP; the transport only adds a pinned
//! QUIC peer key.
use crate::dispatch_concurrency::DispatchLocks;
use base64::Engine;
use cccc_contracts::{
    DaemonRequest,
    connect::{ConnectLanHint, ConnectPeerAuthorization, ConnectPeerOperation, ConnectPeerRequest},
};
use cccc_core::{
    HomeLayout, connect, connect_groups, connect_lan, connect_peer,
    instance_identity::InstanceIdentity,
};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::time::Instant;

#[cfg(test)]
#[path = "connect_lan_tests.rs"]
mod tests;

pub const MAX_PROOF_FRAME: usize = 4 * 1024;
pub const MAX_OPERATION_FRAME: usize = 14 * 1024 * 1024;
const HTTP_ONLY_FOR: Duration = Duration::from_secs(600);
const SEND_LIMIT: Duration = Duration::from_secs(15);

/// Whether a failed send may have reached the peer.
#[derive(Debug)]
pub enum LanSendError {
    /// The operation frame was not completely written; HTTP may carry the same request.
    NotSent(String),
    /// The request may have been received; the outbox must recover it.
    Unconfirmed(String),
}

/// Inbound requests, called by the endpoint for each stream.
pub trait ConnectLanInbound: Send + Sync + 'static {
    /// Authenticate the proof frame and the QUIC peer key before the operation is read.
    fn authorize(&self, peer_key: [u8; 32], proof: &[u8]) -> Result<(), String>;
    /// Run an authorized request; the result is the daemon response frame.
    fn handle(
        &self,
        peer_key: [u8; 32],
        proof: Vec<u8>,
        operation: Vec<u8>,
    ) -> BoxFuture<'static, Result<Vec<u8>, String>>;
}

/// The QUIC endpoint. Every method runs on the daemon runtime.
pub trait ConnectLanHost: Send + Sync + 'static {
    /// Bind the endpoint with the instance key on `port` (0 picks one); returns the bound port.
    fn start(
        &self,
        home: HomeLayout,
        seed: [u8; 32],
        port: u16,
        inbound: Arc<dyn ConnectLanInbound>,
    ) -> BoxFuture<'static, anyhow::Result<u16>>;
    /// Close the endpoint and its connections.
    fn stop(&self, home: HomeLayout) -> BoxFuture<'static, ()>;
    /// Send one request on a fresh stream to the pinned key at the given direct addresses.
    fn send(
        &self,
        home: HomeLayout,
        peer_key: [u8; 32],
        addresses: Vec<SocketAddr>,
        proof: Vec<u8>,
        operation: Vec<u8>,
        maximum: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, LanSendError>>;
}

static HOST: OnceLock<Arc<dyn ConnectLanHost>> = OnceLock::new();

/// Register the endpoint implementation for this process. Later registrations are ignored.
pub fn register(host: Arc<dyn ConnectLanHost>) {
    let _ = HOST.set(host);
}

fn host() -> Option<Arc<dyn ConnectLanHost>> {
    HOST.get().cloned()
}

#[derive(Default)]
struct PeerState {
    failures: u32,
    cool_until: Option<Instant>,
    http_only_until: Option<Instant>,
    route: Option<&'static str>,
    observed_at: Option<String>,
}

#[derive(Default)]
struct HomeState {
    port: Option<u16>,
    error: Option<String>,
    peers: HashMap<String, PeerState>,
}

fn states() -> &'static Mutex<HashMap<PathBuf, HomeState>> {
    static STATES: OnceLock<Mutex<HashMap<PathBuf, HomeState>>> = OnceLock::new();
    STATES.get_or_init(Default::default)
}

fn with_state<T>(home: &HomeLayout, f: impl FnOnce(&mut HomeState) -> T) -> T {
    let mut states = states().lock().unwrap_or_else(|poison| poison.into_inner());
    f(states.entry(home.root().to_path_buf()).or_default())
}

fn peer_key_name(binding: &connect_peer::PeerBinding) -> String {
    binding
        .group
        .as_ref()
        .map_or_else(|| binding.remote.instance_id.clone(), |g| g.id.clone())
}

fn decode_key(public_key: &str) -> Option<[u8; 32]> {
    base64::engine::general_purpose::STANDARD
        .decode(public_key)
        .ok()?
        .try_into()
        .ok()
}

/// The hint this instance offers: its listening addresses, or none while not listening.
pub(crate) fn local_hint(home: &HomeLayout) -> ConnectLanHint {
    let port = with_state(home, |state| state.port);
    connect_lan::issue(port.map(connect_lan::advertised).unwrap_or_default())
}

pub(crate) fn listening(home: &HomeLayout) -> bool {
    with_state(home, |state| state.port.is_some())
}

/// Whether a request to this binding would try the LAN path now.
pub(crate) fn usable(home: &HomeLayout, binding: &connect_peer::PeerBinding) -> bool {
    host().is_some()
        && listening(home)
        && !cooling(home, binding)
        && current(home, binding).is_some()
}

fn current(home: &HomeLayout, binding: &connect_peer::PeerBinding) -> Option<Vec<SocketAddr>> {
    if binding
        .group
        .as_ref()
        .is_some_and(|g| cccc_contracts::direct::is_direct(&g.id))
    {
        return None;
    }
    connect_lan::current_addresses(home, binding)
}

fn cooling(home: &HomeLayout, binding: &connect_peer::PeerBinding) -> bool {
    let key = peer_key_name(binding);
    with_state(home, |state| {
        state
            .peers
            .get(&key)
            .and_then(|peer| peer.cool_until)
            .is_some_and(|until| until > Instant::now())
    })
}

/// A peer that rejected `transport` is not asked again for ten minutes.
pub(crate) fn wants_hint(home: &HomeLayout, binding: &connect_peer::PeerBinding) -> bool {
    let key = peer_key_name(binding);
    listening(home)
        && with_state(home, |state| {
            state
                .peers
                .get(&key)
                .and_then(|peer| peer.http_only_until)
                .is_none_or(|until| until <= Instant::now())
        })
}

pub(crate) fn mark_http_only(home: &HomeLayout, binding: &connect_peer::PeerBinding) {
    let key = peer_key_name(binding);
    connect_lan::forget_hint(home, binding);
    with_state(home, |state| {
        state.peers.entry(key).or_default().http_only_until = Some(Instant::now() + HTTP_ONLY_FOR);
    });
}

pub(crate) fn record_route(
    home: &HomeLayout,
    binding: &connect_peer::PeerBinding,
    route: &'static str,
) {
    let key = peer_key_name(binding);
    with_state(home, |state| {
        let peer = state.peers.entry(key).or_default();
        peer.route = Some(route);
        peer.observed_at = Some(cccc_contracts::utc_now());
        if route == "lan" {
            peer.failures = 0;
            peer.cool_until = None;
        }
    });
}

fn cool_down(home: &HomeLayout, binding: &connect_peer::PeerBinding) {
    let key = peer_key_name(binding);
    with_state(home, |state| {
        let peer = state.peers.entry(key).or_default();
        let seconds = (30_u64 << peer.failures.min(4)).min(300);
        peer.failures = peer.failures.saturating_add(1);
        peer.cool_until = Some(Instant::now() + Duration::from_secs(seconds));
    });
}

pub(crate) enum Attempt {
    /// The LAN path was not tried.
    Skipped,
    /// The LAN path failed before the request was complete; HTTP may carry it.
    NotSent,
    /// The peer's daemon response, or an unconfirmed failure for the outbox.
    Done(Result<Value, String>),
}

pub(crate) async fn exchange(
    home: &HomeLayout,
    binding: &connect_peer::PeerBinding,
    envelope: &ConnectPeerRequest,
    maximum: usize,
) -> Attempt {
    let Some(host) = host() else {
        return Attempt::Skipped;
    };
    if !listening(home) || cooling(home, binding) {
        return Attempt::Skipped;
    }
    let (Some(addresses), Some(peer_key)) = (
        current(home, binding),
        decode_key(&binding.remote.public_key),
    ) else {
        return Attempt::Skipped;
    };
    let (Ok(proof), Ok(operation)) = (
        serde_json::to_vec(&envelope.proof),
        serde_json::to_vec(&envelope.operation),
    ) else {
        return Attempt::Skipped;
    };
    let sent = tokio::time::timeout(
        SEND_LIMIT,
        host.send(home.clone(), peer_key, addresses, proof, operation, maximum),
    )
    .await
    .unwrap_or_else(|_| Err(LanSendError::Unconfirmed("LAN request timed out".into())));
    match sent {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) => {
                record_route(home, binding, "lan");
                Attempt::Done(Ok(value))
            }
            Err(_) => {
                cool_down(home, binding);
                Attempt::Done(Err("peer request was interrupted".into()))
            }
        },
        Err(LanSendError::NotSent(error)) => {
            tracing::debug!(%error, "Connect LAN path unavailable; using HTTP");
            cool_down(home, binding);
            Attempt::NotSent
        }
        Err(LanSendError::Unconfirmed(error)) => {
            tracing::debug!(%error, "Connect LAN request is unconfirmed");
            cool_down(home, binding);
            Attempt::Done(Err("peer request was interrupted".into()))
        }
    }
}

struct Inbound {
    home: HomeLayout,
    locks: DispatchLocks,
}

impl Inbound {
    fn check_key(
        &self,
        peer_key: [u8; 32],
        proof: &ConnectPeerAuthorization,
    ) -> Result<(), String> {
        if proof
            .connection_id
            .as_deref()
            .is_some_and(cccc_contracts::direct::is_direct)
        {
            return Err("Direct connections do not use the LAN transport".into());
        }
        let binding = connect_peer::scoped_binding(
            &self.home,
            &proof.source_instance_id,
            proof.connection_id.as_deref(),
        )?;
        if decode_key(&binding.remote.public_key) != Some(peer_key) {
            return Err("QUIC peer key does not match the request source".into());
        }
        Ok(())
    }
}

impl ConnectLanInbound for Inbound {
    fn authorize(&self, peer_key: [u8; 32], proof: &[u8]) -> Result<(), String> {
        if proof.len() > MAX_PROOF_FRAME {
            return Err("Connect proof is too large".into());
        }
        let proof: ConnectPeerAuthorization =
            serde_json::from_slice(proof).map_err(|_| "invalid Connect proof")?;
        self.check_key(peer_key, &proof)?;
        connect_peer::authenticate_authorization(&self.home, &proof).map(|_| ())
    }

    fn handle(
        &self,
        peer_key: [u8; 32],
        proof: Vec<u8>,
        operation: Vec<u8>,
    ) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        let home = self.home.clone();
        let locks = self.locks.clone();
        let checked = (|| {
            let proof: ConnectPeerAuthorization =
                serde_json::from_slice(&proof).map_err(|_| "invalid Connect proof")?;
            let operation: ConnectPeerOperation =
                serde_json::from_slice(&operation).map_err(|_| "invalid Connect operation")?;
            self.check_key(peer_key, &proof)?;
            let request = ConnectPeerRequest { proof, operation };
            connect_peer::authenticate(&self.home, &request)?;
            Ok::<_, String>(request)
        })();
        Box::pin(async move {
            let request = checked?;
            let args = json!({"group_id":request.operation.target_group_id(),"envelope":request});
            let request = DaemonRequest {
                v: 1,
                op: "connect_peer_receive".into(),
                args: args.as_object().cloned().unwrap_or_default(),
            };
            let permit = locks.acquire(&request).await;
            let response = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                crate::dispatch::dispatch(&home, &request)
            })
            .await
            .map_err(|_| "Connect request handler stopped")?;
            serde_json::to_vec(&response).map_err(|error| error.to_string())
        })
    }
}

/// Whether the instance currently has any non-Direct peer authority to listen for.
fn has_peer_authority(home: &HomeLayout) -> bool {
    let linked = connect::load(home)
        .ok()
        .flatten()
        .is_some_and(|snapshot| snapshot.directory.is_some());
    linked
        || connect_groups::load(home)
            .ok()
            .flatten()
            .is_some_and(|links| !links.links.is_empty())
}

/// Keep the listener in line with the setting and current peer authority.
pub(crate) async fn run(home: HomeLayout, locks: DispatchLocks) {
    let Some(host) = host() else { return };
    let inbound: Arc<dyn ConnectLanInbound> = Arc::new(Inbound {
        home: home.clone(),
        locks,
    });
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut retry_at = Instant::now();
    loop {
        tick.tick().await;
        let work_home = home.clone();
        let desired = tokio::task::spawn_blocking(move || {
            let settings = connect_lan::load_settings(&work_home).unwrap_or_default();
            (settings.enabled && has_peer_authority(&work_home)).then_some(settings)
        })
        .await
        .ok()
        .flatten();
        let running = with_state(&home, |state| state.port);
        match (desired, running) {
            (Some(settings), None) if Instant::now() >= retry_at => {
                match start(&home, &host, &inbound, &settings).await {
                    Ok(port) => {
                        with_state(&home, |state| {
                            state.port = Some(port);
                            state.error = None;
                        });
                        let _ = connect_lan::record_bound_port(&home, port);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "Connect LAN listener could not start");
                        with_state(&home, |state| state.error = Some(error.to_string()));
                        retry_at = Instant::now() + Duration::from_secs(30);
                    }
                }
            }
            (Some(settings), Some(port))
                if settings.port_fixed && settings.port.is_some_and(|fixed| fixed != port) =>
            {
                stop(&home, &host).await;
            }
            (None, Some(_)) => stop(&home, &host).await,
            _ => {}
        }
    }
}

async fn start(
    home: &HomeLayout,
    host: &Arc<dyn ConnectLanHost>,
    inbound: &Arc<dyn ConnectLanInbound>,
    settings: &connect_lan::Settings,
) -> anyhow::Result<u16> {
    let identity = InstanceIdentity::load(home)?;
    let port = settings.port.unwrap_or(0);
    match host
        .start(home.clone(), identity.secret_seed(), port, inbound.clone())
        .await
    {
        // A remembered (not fixed) port may now be taken; any free port is acceptable.
        Err(_) if port != 0 && !settings.port_fixed => {
            host.start(home.clone(), identity.secret_seed(), 0, inbound.clone())
                .await
        }
        result => result,
    }
}

async fn stop(home: &HomeLayout, host: &Arc<dyn ConnectLanHost>) {
    host.stop(home.clone()).await;
    with_state(home, |state| {
        state.port = None;
        state.peers.clear();
    });
}

/// Release the endpoint on daemon shutdown.
pub(crate) async fn shutdown(home: &HomeLayout) {
    if let Some(host) = host() {
        stop(home, &host).await;
    }
}

/// `connect_lan_status` projection; display metadata only.
pub(crate) fn status(home: &HomeLayout) -> Value {
    let settings = connect_lan::load_settings(home).unwrap_or_default();
    with_state(home, |state| {
        let routes = state
            .peers
            .iter()
            .filter_map(|(key, peer)| {
                peer.route.map(|route| {
                    (
                        key.clone(),
                        json!({"route":route,"observed_at":peer.observed_at}),
                    )
                })
            })
            .collect::<serde_json::Map<_, _>>();
        json!({
            "enabled": settings.enabled,
            "port": settings.port,
            "port_fixed": settings.port_fixed,
            "available": host().is_some(),
            "listening": state.port.is_some(),
            "addresses": state.port.map(connect_lan::advertised).unwrap_or_default(),
            "error": state.error,
            "routes": routes,
        })
    })
}
