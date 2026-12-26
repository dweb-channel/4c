//! Stateless zero-knowledge blind relay server (`cccc relay serve`).
//!
//! Security guarantees:
//! - Never sees HTTP paths, headers, credentials, or message bodies: only routes
//!   opaque `RelayEnvelope` ciphertexts and body-less wake signals.
//! - Never logs ciphertexts, tokens, or business payloads.
//! - Verifies Ed25519 `HostHello` signatures AND binds `host_id` to the derived
//!   libp2p-style peer ID of `host_public_key`, preventing `host_id` hijacking.
//! - Optionally enforces a shared relay access token (`--auth-token-env`) on
//!   both host tunnel connects and client RPC/SSE requests.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cccc_contracts::relay::{
    MAX_RELAY_ENVELOPE_BYTES, RELAY_PROTOCOL_VERSION, RelayEnvelope, RelayWireMessage,
    relay_host_hello_signing_material,
};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use futures_util::{SinkExt, Stream, StreamExt};
use serde_json::json;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, RwLock, Semaphore, broadcast, mpsc, oneshot};

const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(25);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HANDSHAKE_SKEW_SECONDS: i64 = 300;
const MAX_CONCURRENT_RPCS: usize = 256;
const HOST_OUTBOUND_QUEUE: usize = 128;
const SSE_BROADCAST_CAPACITY: usize = 64;

#[derive(Clone)]
pub struct RelayServerConfig {
    pub auth_token: Option<String>,
    pub rpc_timeout: Duration,
    pub max_envelope_bytes: usize,
}

impl Default for RelayServerConfig {
    fn default() -> Self {
        Self {
            auth_token: None,
            rpc_timeout: DEFAULT_RPC_TIMEOUT,
            max_envelope_bytes: MAX_RELAY_ENVELOPE_BYTES,
        }
    }
}

#[derive(Clone)]
enum RelaySseItem {
    Wake { event_kind: String },
    Envelope(RelayEnvelope),
}

struct ConnectedHost {
    connection_id: u64,
    tx: mpsc::Sender<RelayWireMessage>,
}

type RpcWaiter = oneshot::Sender<Result<RelayEnvelope, (StatusCode, String, String)>>;

struct PendingRpc {
    host_id: String,
    tx: RpcWaiter,
}

#[derive(Clone)]
pub struct RelayState {
    config: RelayServerConfig,
    next_conn_id: Arc<AtomicU64>,
    hosts: Arc<RwLock<HashMap<String, ConnectedHost>>>,
    pending_rpcs: Arc<Mutex<HashMap<String, PendingRpc>>>,
    event_channels: Arc<RwLock<HashMap<String, broadcast::Sender<RelaySseItem>>>>,
    rpc_semaphore: Arc<Semaphore>,
}

impl RelayState {
    pub fn new(config: RelayServerConfig) -> Self {
        Self {
            config,
            next_conn_id: Arc::new(AtomicU64::new(1)),
            hosts: Arc::new(RwLock::new(HashMap::new())),
            pending_rpcs: Arc::new(Mutex::new(HashMap::new())),
            event_channels: Arc::new(RwLock::new(HashMap::new())),
            rpc_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_RPCS)),
        }
    }

    pub async fn connected_hosts(&self) -> usize {
        self.hosts.read().await.len()
    }

    async fn subscribe_host_events(&self, host_id: &str) -> broadcast::Receiver<RelaySseItem> {
        {
            let guard = self.event_channels.read().await;
            if let Some(tx) = guard.get(host_id) {
                return tx.subscribe();
            }
        }
        let mut guard = self.event_channels.write().await;
        let tx = guard
            .entry(host_id.to_owned())
            .or_insert_with(|| broadcast::channel(SSE_BROADCAST_CAPACITY).0);
        tx.subscribe()
    }

    async fn publish_host_event(&self, host_id: &str, item: RelaySseItem) {
        let guard = self.event_channels.read().await;
        if let Some(tx) = guard.get(host_id) {
            let _ = tx.send(item);
        }
    }

    async fn cancel_pending_for_host(&self, host_id: &str) {
        let mut pending = self.pending_rpcs.lock().await;
        let keys: Vec<String> = pending
            .iter()
            .filter(|(_, entry)| entry.host_id == host_id)
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            if let Some(entry) = pending.remove(&key) {
                let _ = entry.tx.send(Err((
                    StatusCode::SERVICE_UNAVAILABLE,
                    "host_offline".into(),
                    "host disconnected before responding".into(),
                )));
            }
        }
    }
}

pub fn router(config: RelayServerConfig) -> Router {
    let limit = config.max_envelope_bytes;
    let state = RelayState::new(config);
    router_with_state(state, limit)
}

pub fn router_with_state(state: RelayState, max_envelope_bytes: usize) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/host/connect", get(host_connect))
        .route(
            "/v1/relay/{host_id}/rpc",
            post(client_rpc).layer(DefaultBodyLimit::max(max_envelope_bytes)),
        )
        .route("/v1/relay/{host_id}/events", get(client_events))
        .with_state(state)
}

pub async fn serve(listen: &str, config: RelayServerConfig) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(listen).await?;
    let addr = listener.local_addr()?;
    tracing::info!(
        %addr,
        auth_required = config.auth_token.is_some(),
        "CCCC blind relay server listening"
    );
    let app = router(config);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

async fn healthz(State(state): State<RelayState>) -> impl IntoResponse {
    let connected_hosts = state.connected_hosts().await;
    Json(json!({
        "ok": true,
        "connected_hosts": connected_hosts,
    }))
}

async fn host_connect(
    State(state): State<RelayState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !authorize_relay_request(&state.config, &headers) {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "relay_auth_required",
            "valid relay auth token required",
        );
    }
    let max_frame = state.config.max_envelope_bytes.saturating_add(64 * 1024);
    ws.max_message_size(max_frame)
        .max_frame_size(max_frame)
        .on_upgrade(move |socket| serve_host_socket(socket, state))
}

async fn serve_host_socket(mut socket: WebSocket, state: RelayState) {
    // 1. Expect authenticated Ed25519 HostHello as first frame within HANDSHAKE_TIMEOUT.
    let hello = match tokio::time::timeout(HANDSHAKE_TIMEOUT, socket.recv()).await {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<RelayWireMessage>(&text).ok(),
        _ => None,
    };
    let Some(RelayWireMessage::HostHello {
        host_id,
        host_public_key,
        timestamp,
        signature,
    }) = hello
    else {
        let _ = socket.close().await;
        return;
    };

    if !verify_host_hello(&host_id, &host_public_key, timestamp, &signature) {
        tracing::warn!("rejected relay host connection with invalid HostHello signature");
        let _ = socket.close().await;
        return;
    }

    let welcome = RelayWireMessage::HostWelcome {
        host_id: host_id.clone(),
        server_time: chrono::Utc::now().timestamp(),
    };
    let Ok(welcome_json) = serde_json::to_string(&welcome) else {
        let _ = socket.close().await;
        return;
    };
    if socket
        .send(Message::Text(welcome_json.into()))
        .await
        .is_err()
    {
        return;
    }

    let connection_id = state.next_conn_id.fetch_add(1, Ordering::AcqRel);
    let (tx, mut rx) = mpsc::channel::<RelayWireMessage>(HOST_OUTBOUND_QUEUE);
    {
        let mut hosts = state.hosts.write().await;
        hosts.insert(host_id.clone(), ConnectedHost { connection_id, tx });
    }
    tracing::info!(%host_id, connection_id, "relay host tunnel connected");

    let (mut ws_sink, mut ws_stream) = socket.split();
    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let Ok(text) = serde_json::to_string(&msg) else {
                continue;
            };
            if ws_sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(frame)) = ws_stream.next().await {
        match frame {
            Message::Text(text) => {
                let Ok(wire) = serde_json::from_str::<RelayWireMessage>(&text) else {
                    continue;
                };
                match wire {
                    RelayWireMessage::RpcResponse { envelope } => {
                        if envelope.host_id != host_id {
                            continue;
                        }
                        let waiter = state.pending_rpcs.lock().await.remove(&envelope.request_id);
                        if let Some(pending) = waiter {
                            let _ = pending.tx.send(Ok(envelope));
                        }
                    }
                    RelayWireMessage::RpcError {
                        request_id,
                        status,
                        code,
                        message,
                    } => {
                        let waiter = state.pending_rpcs.lock().await.remove(&request_id);
                        if let Some(pending) = waiter {
                            let code_status =
                                StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
                            let _ = pending.tx.send(Err((code_status, code, message)));
                        }
                    }
                    RelayWireMessage::Wake {
                        host_id: wake_host,
                        event_kind,
                    } => {
                        if wake_host == host_id {
                            state
                                .publish_host_event(&host_id, RelaySseItem::Wake { event_kind })
                                .await;
                        }
                    }
                    RelayWireMessage::EncryptedEvent { envelope } => {
                        if envelope.host_id == host_id {
                            state
                                .publish_host_event(&host_id, RelaySseItem::Envelope(envelope))
                                .await;
                        }
                    }
                    RelayWireMessage::Ping { ts } => {
                        let guard = state.hosts.read().await;
                        if let Some(connected) = guard.get(&host_id)
                            && connected.connection_id == connection_id
                        {
                            let _ = connected.tx.try_send(RelayWireMessage::Pong { ts });
                        }
                    }
                    RelayWireMessage::Pong { .. }
                    | RelayWireMessage::HostHello { .. }
                    | RelayWireMessage::HostWelcome { .. }
                    | RelayWireMessage::RpcRequest { .. } => {}
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    writer.abort();
    let removed = {
        let mut hosts = state.hosts.write().await;
        if hosts
            .get(&host_id)
            .is_some_and(|entry| entry.connection_id == connection_id)
        {
            hosts.remove(&host_id);
            true
        } else {
            false
        }
    };
    if removed {
        state.cancel_pending_for_host(&host_id).await;
    }
    tracing::info!(%host_id, connection_id, "relay host tunnel disconnected");
}

async fn client_rpc(
    State(state): State<RelayState>,
    Path(host_id): Path<String>,
    headers: HeaderMap,
    Json(envelope): Json<RelayEnvelope>,
) -> Response {
    if !authorize_relay_request(&state.config, &headers) {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "relay_auth_required",
            "valid relay auth token required",
        );
    }
    if envelope.v != RELAY_PROTOCOL_VERSION
        || envelope.host_id != host_id
        || envelope.request_id.trim().is_empty()
    {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_envelope",
            "invalid relay envelope metadata",
        );
    }

    let Ok(_permit) = state.rpc_semaphore.clone().try_acquire_owned() else {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "relay_overloaded",
            "too many concurrent relay requests",
        );
    };

    let host_tx = {
        let hosts = state.hosts.read().await;
        hosts.get(&host_id).map(|h| h.tx.clone())
    };
    let Some(host_tx) = host_tx else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "host_offline",
            "target host is not connected to relay",
        );
    };

    let request_id = envelope.request_id.clone();
    let (resp_tx, resp_rx) = oneshot::channel();
    {
        let mut pending = state.pending_rpcs.lock().await;
        if pending.contains_key(&request_id) {
            return error_response(
                StatusCode::CONFLICT,
                "duplicate_request_id",
                "request_id is already in flight",
            );
        }
        pending.insert(
            request_id.clone(),
            PendingRpc {
                host_id: host_id.clone(),
                tx: resp_tx,
            },
        );
    }

    if host_tx
        .send(RelayWireMessage::RpcRequest { envelope })
        .await
        .is_err()
    {
        state.pending_rpcs.lock().await.remove(&request_id);
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "host_offline",
            "target host disconnected",
        );
    }

    match tokio::time::timeout(state.config.rpc_timeout, resp_rx).await {
        Ok(Ok(Ok(reply_envelope))) => (StatusCode::OK, Json(reply_envelope)).into_response(),
        Ok(Ok(Err((status, code, message)))) => error_response(status, &code, &message),
        Ok(Err(_)) => error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "host_offline",
            "host closed before completing request",
        ),
        Err(_) => {
            state.pending_rpcs.lock().await.remove(&request_id);
            error_response(
                StatusCode::GATEWAY_TIMEOUT,
                "relay_timeout",
                "host did not respond within relay timeout",
            )
        }
    }
}

async fn client_events(
    State(state): State<RelayState>,
    Path(host_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !authorize_relay_request(&state.config, &headers) {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "relay_auth_required",
            "valid relay auth token required",
        );
    }
    let mut rx = state.subscribe_host_events(&host_id).await;
    let stream: std::pin::Pin<Box<dyn Stream<Item = Result<SseEvent, Infallible>> + Send>> =
        Box::pin(async_stream::stream! {
            yield Ok(SseEvent::default().event("connected").data(json!({"host_id": host_id}).to_string()));
            loop {
                match rx.recv().await {
                    Ok(RelaySseItem::Wake { event_kind }) => {
                        let data = json!({
                            "host_id": host_id,
                            "event_kind": event_kind,
                        })
                        .to_string();
                        yield Ok(SseEvent::default().event("wake").data(data));
                    }
                    Ok(RelaySseItem::Envelope(envelope)) => {
                        if let Ok(data) = serde_json::to_string(&envelope) {
                            yield Ok(SseEvent::default().event("envelope").data(data));
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        yield Ok(SseEvent::default().event("wake").data(json!({
                            "host_id": host_id,
                            "event_kind": "resync",
                        }).to_string()));
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

fn authorize_relay_request(config: &RelayServerConfig, headers: &HeaderMap) -> bool {
    let Some(expected) = config
        .auth_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return true;
    };
    let supplied = headers
        .get("x-cccc-relay-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .or_else(|| {
            headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().split_once(' '))
                .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
                .map(|(_, tok)| tok.trim())
                .filter(|v| !v.is_empty())
        });
    supplied.is_some_and(|token| constant_time_eq(token.as_bytes(), expected.as_bytes()))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Verifies `HostHello`: bounded timestamp skew, valid 32-byte Ed25519 public
/// key, exact libp2p peer-id derivation match with `host_id` (anti-hijack),
/// and valid Ed25519 signature over `relay_host_hello_signing_material`.
pub fn verify_host_hello(
    host_id: &str,
    host_public_key_b64: &str,
    timestamp: i64,
    signature_b64: &str,
) -> bool {
    let now = chrono::Utc::now().timestamp();
    if (now - timestamp).abs() > MAX_HANDSHAKE_SKEW_SECONDS {
        return false;
    }
    let Ok(pk_raw) = STANDARD.decode(host_public_key_b64.trim()) else {
        return false;
    };
    let Ok(pk_bytes): Result<[u8; 32], _> = pk_raw.as_slice().try_into() else {
        return false;
    };
    if derive_peer_id(&pk_bytes) != host_id {
        return false;
    }
    let Ok(verifying_key) = VerifyingKey::from_bytes(&pk_bytes) else {
        return false;
    };
    let Ok(sig_raw) = STANDARD.decode(signature_b64.trim()) else {
        return false;
    };
    let Ok(sig_bytes): Result<[u8; 64], _> = sig_raw.as_slice().try_into() else {
        return false;
    };
    let signature = Signature::from_bytes(&sig_bytes);
    let material = relay_host_hello_signing_material(host_id, timestamp);
    verifying_key.verify(&material, &signature).is_ok()
}

/// Matches `cccc_core::instance_identity::peer_id` so the relay verifies host
/// identity ownership without pulling in `cccc-core`.
fn derive_peer_id(public_key: &[u8; 32]) -> String {
    let mut protobuf = Vec::with_capacity(36);
    protobuf.extend_from_slice(&[0x08, 0x01, 0x12, 32]);
    protobuf.extend_from_slice(public_key);
    let mut multihash = Vec::with_capacity(38);
    multihash.extend_from_slice(&[0x00, protobuf.len() as u8]);
    multihash.extend_from_slice(&protobuf);
    base58_encode(&multihash)
}

fn base58_encode(raw: &[u8]) -> String {
    const ALPHABET: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let zeros = raw.iter().take_while(|byte| **byte == 0).count();
    let mut number = raw.to_vec();
    let mut encoded = Vec::new();
    while number.iter().any(|byte| *byte != 0) {
        let mut remainder = 0u16;
        for byte in &mut number {
            let value = (remainder << 8) | u16::from(*byte);
            *byte = (value / 58) as u8;
            remainder = value % 58;
        }
        encoded.push(ALPHABET[remainder as usize]);
    }
    encoded.extend(std::iter::repeat_n(ALPHABET[0], zeros));
    encoded.reverse();
    String::from_utf8(encoded).unwrap_or_default()
}

fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(json!({
            "ok": false,
            "error": {
                "code": code,
                "message": message,
                "details": {},
            }
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn host_hello_verification_prevents_hijacking_and_stale_replays() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let pk_bytes = sk.verifying_key().to_bytes();
        let pk_b64 = STANDARD.encode(pk_bytes);
        let host_id = derive_peer_id(&pk_bytes);
        let now = chrono::Utc::now().timestamp();
        let sig_b64 = STANDARD.encode(
            sk.sign(&relay_host_hello_signing_material(&host_id, now))
                .to_bytes(),
        );

        assert!(verify_host_hello(&host_id, &pk_b64, now, &sig_b64));

        // Attacker with a valid keypair trying to claim another host_id must be rejected.
        let spoofed_id = "12D3KooWAnotherHostId";
        let spoofed_sig = STANDARD.encode(
            sk.sign(&relay_host_hello_signing_material(spoofed_id, now))
                .to_bytes(),
        );
        assert!(!verify_host_hello(spoofed_id, &pk_b64, now, &spoofed_sig));

        // Stale timestamp outside ±300s window must be rejected.
        let stale_ts = now - 600;
        let stale_sig = STANDARD.encode(
            sk.sign(&relay_host_hello_signing_material(&host_id, stale_ts))
                .to_bytes(),
        );
        assert!(!verify_host_hello(&host_id, &pk_b64, stale_ts, &stale_sig));
    }
}
