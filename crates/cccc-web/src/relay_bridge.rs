//! Host-side outbound blind relay bridge (`AppState::relay`).
//!
//! Security boundary:
//! - Decrypts `RelayEnvelope` using the host's X25519 key (`relay_e2ee.key`).
//! - Dispatches the decrypted HTTP request into the local Axum `Router` with a
//!   **non-loopback** `Host: relay.cccc.invalid` header and **NO** loopback
//!   `ConnectInfo<SocketAddr>`. Therefore `local_browser_auth::allowed` is
//!   always `false` and every relayed call must pass `auth.rs` companion
//!   Ed25519 signature, scope, and `allowed_groups` enforcement.
//! - Encrypts the local HTTP response with an independent ephemeral X25519
//!   keypair before returning it through the blind relay.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderName, HeaderValue, Method, Request, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cccc_contracts::relay::{
    MAX_RELAY_BODY_BYTES, RelayEnvelope, RelayHttpHeader, RelayHttpRequestPayload,
    RelayHttpResponsePayload, RelayWireMessage, relay_host_hello_signing_material,
};
use cccc_contracts::relay_crypto::{open_request, seal_response};
use cccc_core::HomeLayout;
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::relay_config::{RelayConfig, RelayE2eeIdentity};
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, Semaphore, broadcast, mpsc};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

const MAX_CONCURRENT_RELAY_RPCS: usize = 32;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const PING_INTERVAL: Duration = Duration::from_secs(30);
const INITIAL_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
const WAKE_DEBOUNCE: Duration = Duration::from_secs(2);
const APPROVAL_POLL_INTERVAL: Duration = Duration::from_secs(30);
const RELAY_SYNTHETIC_HOST: &str = "relay.cccc.invalid";

/// Trailing-edge wake throttle: emits immediately when outside the debounce
/// window, and coalesces bursts inside the window by urgency so the final wake
/// is flushed right when cooldown ends (never drops trailing events).
struct WakeThrottle {
    debounce: Duration,
    last_sent: Option<Instant>,
    pending: Option<&'static str>,
}

impl WakeThrottle {
    fn new(debounce: Duration) -> Self {
        Self {
            debounce,
            last_sent: None,
            pending: None,
        }
    }

    fn record(&mut self, kind: &'static str, now: Instant) -> Option<&'static str> {
        let ready = self
            .last_sent
            .is_none_or(|prev| now.saturating_duration_since(prev) >= self.debounce);
        if ready {
            self.last_sent = Some(now);
            self.pending = None;
            return Some(kind);
        }
        self.pending = Some(match self.pending {
            Some(existing) if wake_urgency(existing) >= wake_urgency(kind) => existing,
            _ => kind,
        });
        None
    }

    fn next_flush_deadline(&self) -> Option<Instant> {
        self.pending?;
        self.last_sent.map(|prev| prev + self.debounce)
    }

    fn flush_due(&mut self, now: Instant) -> Option<&'static str> {
        let kind = self.pending?;
        let ready = self
            .last_sent
            .is_none_or(|prev| now.saturating_duration_since(prev) >= self.debounce);
        if ready {
            self.last_sent = Some(now);
            self.pending = None;
            Some(kind)
        } else {
            None
        }
    }
}

fn wake_urgency(kind: &str) -> u8 {
    match kind {
        "waiting_approval" => 4,
        "waiting_reply" => 3,
        "member_error" => 2,
        _ => 1,
    }
}

/// Maps ledger/activity events to body-less relay wake kinds (never leaks text).
fn classify_ledger_wake(event: &cccc_contracts::Event) -> Option<&'static str> {
    match event.kind.as_str() {
        "chat.message" => Some(if cccc_core::user_requests::is_request(event) {
            "waiting_reply"
        } else {
            "update"
        }),
        "system.notify" => Some("update"),
        kind if kind == "actor.activity" || kind.starts_with("headless.") => {
            if let Some(urgent) = event
                .data
                .get("urgent_kind")
                .and_then(serde_json::Value::as_str)
            {
                if urgent == "waiting_approval" {
                    return Some("waiting_approval");
                }
                if urgent == "member_error" {
                    return Some("member_error");
                }
            }
            let sub = event
                .data
                .get("kind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if matches!(sub, "approval" | "permission" | "interaction")
                || kind.contains("approval")
                || kind.contains("permission")
                || kind.contains("interaction")
            {
                Some("waiting_approval")
            } else if matches!(sub, "error" | "stuck") {
                Some("member_error")
            } else if event.data.get("needs_you_changed") == Some(&serde_json::Value::Bool(true)) {
                Some("update")
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Tracks newly arrived urgent items (`waiting_approval` / `member_error`) from
/// daemon's live `needs_you_summary` so in-memory permission approvals wake
/// relayed companion clients within seconds without waiting for 60s polling.
struct UrgentSummaryWatcher {
    initialized: bool,
    seen: std::collections::HashSet<String>,
}

impl UrgentSummaryWatcher {
    fn new() -> Self {
        Self {
            initialized: false,
            seen: std::collections::HashSet::new(),
        }
    }

    fn observe(
        &mut self,
        summary: &cccc_contracts::needs_you::NeedsYouSummary,
    ) -> Option<&'static str> {
        use cccc_contracts::needs_you::NeedsYouKind;
        let mut current = std::collections::HashSet::new();
        let mut strongest: Option<&'static str> = None;
        for item in &summary.items {
            let wake_kind = match item.kind {
                NeedsYouKind::WaitingApproval => "waiting_approval",
                NeedsYouKind::MemberError => "member_error",
                NeedsYouKind::WaitingReply | NeedsYouKind::DoneUnread => continue,
            };
            let fp = match item.kind {
                NeedsYouKind::WaitingApproval => {
                    let req = item.action_payload["request_id"]
                        .as_str()
                        .unwrap_or(&item.since);
                    format!("approval:{}:{}:{req}", item.group_id, item.actor_id)
                }
                _ => format!("error:{}:{}:{}", item.group_id, item.actor_id, item.since),
            };
            if self.initialized && !self.seen.contains(&fp) {
                strongest = Some(match strongest {
                    Some(prev) if wake_urgency(prev) >= wake_urgency(wake_kind) => prev,
                    _ => wake_kind,
                });
            }
            current.insert(fp);
        }
        self.seen = current;
        if !self.initialized {
            self.initialized = true;
            return None;
        }
        strongest
    }
}

#[derive(Debug, Clone, Default)]
pub struct RelayRuntimeStatus {
    pub connected: bool,
    pub last_error: Option<String>,
}

/// Shared relay bridge runtime state & reload trigger owned by `AppState`.
#[derive(Default)]
pub struct RelayRuntime {
    status: Mutex<RelayRuntimeStatus>,
    reload: Notify,
}

impl RelayRuntime {
    pub fn status(&self) -> RelayRuntimeStatus {
        self.status
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn notify_config_changed(&self) {
        self.reload.notify_one();
    }

    fn set_status(&self, connected: bool, last_error: Option<String>) {
        if let Ok(mut guard) = self.status.lock() {
            guard.connected = connected;
            guard.last_error = last_error;
        }
    }
}

pub(crate) fn spawn(state: crate::AppState, router: Router) {
    let shutdown = state.shutdown.subscribe();
    let ledger_events = state.ledger_events.clone();
    let daemon_client = state.client.clone();
    tokio::spawn(run_bridge_loop(
        state.home,
        state.relay,
        router,
        Some(ledger_events),
        Some(daemon_client),
        shutdown,
    ));
}

/// Main supervisor loop: watches `RelayConfig`, maintains the outbound WS
/// tunnel with exponential backoff, and hot-reloads on settings changes.
pub(crate) async fn run_bridge_loop(
    home: HomeLayout,
    runtime: Arc<RelayRuntime>,
    router: Router,
    ledger_events: Option<crate::ledger_event_hub::LedgerEventHub>,
    daemon_client: Option<cccc_client::DaemonClient>,
    mut shutdown: broadcast::Receiver<()>,
) {
    let mut backoff = INITIAL_BACKOFF;
    loop {
        let config = match tokio::task::spawn_blocking({
            let home = home.clone();
            move || RelayConfig::load(&home)
        })
        .await
        {
            Ok(Ok(cfg)) => cfg,
            Ok(Err(err)) => {
                runtime.set_status(false, Some(format!("relay config unreadable: {err}")));
                if wait_for_retry(&runtime, &mut shutdown, backoff).await {
                    return;
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
                continue;
            }
            Err(_) => return,
        };

        let Some(ws_url) = config
            .is_active()
            .then(|| config.ws_connect_url())
            .flatten()
        else {
            runtime.set_status(false, None);
            backoff = INITIAL_BACKOFF;
            tokio::select! {
                _ = shutdown.recv() => return,
                _ = runtime.reload.notified() => continue,
            }
        };

        let identities = tokio::task::spawn_blocking({
            let home = home.clone();
            move || -> std::io::Result<(InstanceIdentity, RelayE2eeIdentity)> {
                let host = InstanceIdentity::load_or_create(&home)?;
                let e2ee = RelayE2eeIdentity::load_or_create(&home)?;
                Ok((host, e2ee))
            }
        })
        .await;
        let (host_identity, e2ee_identity) = match identities {
            Ok(Ok(pair)) => pair,
            Ok(Err(err)) => {
                runtime.set_status(false, Some(format!("relay identity error: {err}")));
                if wait_for_retry(&runtime, &mut shutdown, backoff).await {
                    return;
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
                continue;
            }
            Err(_) => return,
        };

        let outcome = run_single_connection(
            &ws_url,
            config.auth_token.as_deref(),
            host_identity,
            e2ee_identity,
            Arc::clone(&runtime),
            router.clone(),
            ledger_events.clone(),
            daemon_client.clone(),
            &mut shutdown,
        )
        .await;

        match outcome {
            ConnectionExit::Shutdown => {
                runtime.set_status(false, None);
                return;
            }
            ConnectionExit::Reload => {
                runtime.set_status(false, None);
                backoff = INITIAL_BACKOFF;
            }
            ConnectionExit::Disconnected(reason) => {
                runtime.set_status(false, Some(reason));
                if wait_for_retry(&runtime, &mut shutdown, backoff).await {
                    return;
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }
}

enum ConnectionExit {
    Shutdown,
    Reload,
    Disconnected(String),
}

async fn wait_for_retry(
    runtime: &RelayRuntime,
    shutdown: &mut broadcast::Receiver<()>,
    delay: Duration,
) -> bool {
    tokio::select! {
        _ = shutdown.recv() => true,
        _ = runtime.reload.notified() => false,
        _ = tokio::time::sleep(delay) => false,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_single_connection(
    ws_url: &str,
    auth_token: Option<&str>,
    host_identity: InstanceIdentity,
    e2ee_identity: RelayE2eeIdentity,
    runtime: Arc<RelayRuntime>,
    router: Router,
    ledger_events: Option<crate::ledger_event_hub::LedgerEventHub>,
    daemon_client: Option<cccc_client::DaemonClient>,
    shutdown: &mut broadcast::Receiver<()>,
) -> ConnectionExit {
    let mut request = match ws_url.into_client_request() {
        Ok(req) => req,
        Err(err) => return ConnectionExit::Disconnected(format!("invalid relay ws url: {err}")),
    };
    if let Some(token) = auth_token.map(str::trim).filter(|t| !t.is_empty()) {
        let Ok(val) = HeaderValue::from_str(&format!("Bearer {token}")) else {
            return ConnectionExit::Disconnected("invalid relay auth token header".into());
        };
        request.headers_mut().insert(header::AUTHORIZATION, val);
    }

    let (mut ws, _) = tokio::select! {
        _ = shutdown.recv() => return ConnectionExit::Shutdown,
        _ = runtime.reload.notified() => return ConnectionExit::Reload,
        res = tokio_tungstenite::connect_async(request) => match res {
            Ok(connected) => connected,
            Err(err) => return ConnectionExit::Disconnected(format!("connect failed: {err}")),
        }
    };

    // Send Ed25519-signed HostHello proving ownership of host_id.
    let ts = chrono::Utc::now().timestamp();
    let material = relay_host_hello_signing_material(&host_identity.peer_id, ts);
    let signature = match host_identity.sign(&material) {
        Ok(sig) => sig,
        Err(err) => return ConnectionExit::Disconnected(format!("host hello sign failed: {err}")),
    };
    let hello = RelayWireMessage::HostHello {
        host_id: host_identity.peer_id.clone(),
        host_public_key: host_identity.public_key_b64.clone(),
        timestamp: ts,
        signature,
    };
    let Ok(hello_json) = serde_json::to_string(&hello) else {
        return ConnectionExit::Disconnected("failed to serialize HostHello".into());
    };
    if let Err(err) = ws.send(Message::Text(hello_json.into())).await {
        return ConnectionExit::Disconnected(format!("failed to send HostHello: {err}"));
    }

    // Wait for HostWelcome.
    let welcome = tokio::select! {
        _ = shutdown.recv() => return ConnectionExit::Shutdown,
        _ = runtime.reload.notified() => return ConnectionExit::Reload,
        res = tokio::time::timeout(HANDSHAKE_TIMEOUT, ws.next()) => match res {
            Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<RelayWireMessage>(&text).ok(),
            _ => None,
        }
    };
    if !matches!(welcome, Some(RelayWireMessage::HostWelcome { .. })) {
        return ConnectionExit::Disconnected("relay rejected HostHello handshake".into());
    }

    runtime.set_status(true, None);
    let host_id = host_identity.peer_id;
    let e2ee = Arc::new(e2ee_identity);
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_RELAY_RPCS));
    let (outbound_tx, mut outbound_rx) = mpsc::channel::<RelayWireMessage>(64);
    let (mut ws_sink, mut ws_stream) = ws.split();

    let writer = tokio::spawn(async move {
        while let Some(msg) = outbound_rx.recv().await {
            let Ok(text) = serde_json::to_string(&msg) else {
                continue;
            };
            if ws_sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    let mut global_events = ledger_events.map(|hub| hub.subscribe_global());
    let mut wake_throttle = WakeThrottle::new(WAKE_DEBOUNCE);
    let mut urgent_watcher = UrgentSummaryWatcher::new();
    let mut approval_poll = tokio::time::interval(APPROVAL_POLL_INTERVAL);
    approval_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut ping_interval = tokio::time::interval(PING_INTERVAL);
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let exit = loop {
        let flush_deadline = wake_throttle.next_flush_deadline();
        tokio::select! {
            _ = shutdown.recv() => break ConnectionExit::Shutdown,
            _ = runtime.reload.notified() => break ConnectionExit::Reload,
            _ = ping_interval.tick() => {
                if outbound_tx.try_send(RelayWireMessage::Ping { ts: chrono::Utc::now().timestamp() }).is_err() {
                    break ConnectionExit::Disconnected("relay outbound queue closed".into());
                }
            }
            _ = async {
                match flush_deadline {
                    Some(deadline) => tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await,
                    None => std::future::pending().await,
                }
            } => {
                if let Some(kind) = wake_throttle.flush_due(Instant::now()) {
                    let _ = outbound_tx.try_send(RelayWireMessage::Wake {
                        host_id: host_id.clone(),
                        event_kind: kind.to_owned(),
                    });
                }
            }
            _ = approval_poll.tick(), if daemon_client.is_some() => {
                if let Some(client) = daemon_client.as_ref() {
                    let req = cccc_contracts::DaemonRequest {
                        v: 1,
                        op: "needs_you_summary".into(),
                        args: Default::default(),
                    };
                    if let Ok(resp) = client.call(&req).await
                        && resp.ok
                        && let Ok(summary) = serde_json::from_value::<cccc_contracts::needs_you::NeedsYouSummary>(
                            serde_json::Value::Object(resp.result),
                        )
                        && let Some(kind) = urgent_watcher.observe(&summary)
                        && let Some(to_send) = wake_throttle.record(kind, Instant::now())
                    {
                        let _ = outbound_tx.try_send(RelayWireMessage::Wake {
                            host_id: host_id.clone(),
                            event_kind: to_send.to_owned(),
                        });
                    }
                }
            }
            ev = async {
                match &mut global_events {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if let Ok(event) = ev
                    && let Some(kind) = classify_ledger_wake(&event)
                    && let Some(to_send) = wake_throttle.record(kind, Instant::now())
                {
                    let _ = outbound_tx.try_send(RelayWireMessage::Wake {
                        host_id: host_id.clone(),
                        event_kind: to_send.to_owned(),
                    });
                }
            }
            frame = ws_stream.next() => {
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(wire) = serde_json::from_str::<RelayWireMessage>(&text) else {
                            continue;
                        };
                        if let RelayWireMessage::RpcRequest { envelope } = wire {
                            let Ok(permit) = semaphore.clone().try_acquire_owned() else {
                                let _ = outbound_tx.try_send(RelayWireMessage::RpcError {
                                    request_id: envelope.request_id,
                                    status: 429,
                                    code: "host_busy".into(),
                                    message: "host relay concurrency limit reached".into(),
                                });
                                continue;
                            };
                            let router = router.clone();
                            let e2ee = Arc::clone(&e2ee);
                            let host_id = host_id.clone();
                            let outbound_tx = outbound_tx.clone();
                            tokio::spawn(async move {
                                let _permit = permit;
                                let reply = handle_rpc_envelope(
                                    &router,
                                    &e2ee,
                                    &host_id,
                                    envelope,
                                )
                                .await;
                                let _ = outbound_tx.send(reply).await;
                            });
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        break ConnectionExit::Disconnected("relay connection closed".into());
                    }
                    Some(Err(err)) => {
                        break ConnectionExit::Disconnected(format!("relay ws error: {err}"));
                    }
                    _ => {}
                }
            }
        }
    };

    writer.abort();
    exit
}

async fn handle_rpc_envelope(
    router: &Router,
    e2ee: &RelayE2eeIdentity,
    host_id: &str,
    envelope: RelayEnvelope,
) -> RelayWireMessage {
    let request_id = envelope.request_id.clone();
    let (payload, client_eph_pk) = match open_request(e2ee.secret_key(), host_id, &envelope) {
        Ok(opened) => opened,
        Err(_) => {
            return RelayWireMessage::RpcError {
                request_id,
                status: 400,
                code: "e2ee_decrypt_failed".into(),
                message: "unable to decrypt or authenticate relay request envelope".into(),
            };
        }
    };

    let http_req = match build_non_loopback_request(&payload) {
        Ok(req) => req,
        Err(msg) => {
            return RelayWireMessage::RpcError {
                request_id,
                status: 400,
                code: "invalid_relayed_request".into(),
                message: msg,
            };
        }
    };

    let response = match router.clone().oneshot(http_req).await {
        Ok(resp) => resp,
        Err(_) => {
            return RelayWireMessage::RpcError {
                request_id,
                status: 500,
                code: "local_dispatch_failed".into(),
                message: "local router failed to process relayed request".into(),
            };
        }
    };

    let status = response.status().as_u16();
    let mut headers = Vec::new();
    for (name, value) in response.headers() {
        let lower = name.as_str();
        if matches!(
            lower,
            "connection" | "keep-alive" | "transfer-encoding" | "content-length" | "upgrade"
        ) {
            continue;
        }
        if let Ok(val_str) = value.to_str() {
            headers.push(RelayHttpHeader {
                name: lower.to_owned(),
                value: val_str.to_owned(),
            });
        }
    }

    let body_bytes = match axum::body::to_bytes(response.into_body(), MAX_RELAY_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return RelayWireMessage::RpcError {
                request_id,
                status: 502,
                code: "response_too_large".into(),
                message: "local response exceeded relay size limit".into(),
            };
        }
    };

    let resp_payload = RelayHttpResponsePayload {
        status,
        headers,
        body_b64: STANDARD.encode(&body_bytes),
    };

    match seal_response(
        host_id,
        &request_id,
        e2ee.secret_key(),
        &client_eph_pk,
        &resp_payload,
    ) {
        Ok(reply_envelope) => RelayWireMessage::RpcResponse {
            envelope: reply_envelope,
        },
        Err(_) => RelayWireMessage::RpcError {
            request_id,
            status: 500,
            code: "e2ee_encrypt_failed".into(),
            message: "failed to encrypt relay response envelope".into(),
        },
    }
}

/// Builds a local Axum request that can NEVER satisfy `local_browser_auth::allowed`:
/// - No `ConnectInfo<SocketAddr>` extension is attached.
/// - `Host` is unconditionally overwritten with `relay.cccc.invalid`.
/// - Forwarding/proxy/hop-by-hop headers are stripped.
fn build_non_loopback_request(payload: &RelayHttpRequestPayload) -> Result<Request<Body>, String> {
    let method =
        Method::from_bytes(payload.method.trim().as_bytes()).map_err(|_| "invalid HTTP method")?;
    let path_and_query = payload.path_and_query.trim();
    if !path_and_query.starts_with('/')
        || path_and_query.starts_with("//")
        || path_and_query.chars().any(char::is_control)
    {
        return Err("path_and_query must be a clean relative path starting with '/'".into());
    }
    let body_bytes = if payload.body_b64.is_empty() {
        Vec::new()
    } else {
        STANDARD
            .decode(payload.body_b64.trim())
            .map_err(|_| "invalid base64 request body")?
    };
    if body_bytes.len() > MAX_RELAY_BODY_BYTES {
        return Err("relayed request body exceeds limit".into());
    }

    let mut builder = Request::builder().method(method).uri(path_and_query);
    for hdr in &payload.headers {
        let lower = hdr.name.trim().to_ascii_lowercase();
        if lower.is_empty()
            || matches!(
                lower.as_str(),
                "host"
                    | "connection"
                    | "keep-alive"
                    | "transfer-encoding"
                    | "content-length"
                    | "upgrade"
                    | "forwarded"
                    | "x-real-ip"
                    | "cf-connecting-ip"
            )
            || lower.starts_with("x-forwarded-")
        {
            continue;
        }
        let Ok(name) = HeaderName::from_bytes(lower.as_bytes()) else {
            continue;
        };
        let Ok(value) = HeaderValue::from_str(&hdr.value) else {
            continue;
        };
        builder = builder.header(name, value);
    }
    // Unconditionally stamp a non-loopback Host so relayed calls never pass local_browser_auth.
    builder = builder.header(header::HOST, RELAY_SYNTHETIC_HOST);
    builder
        .body(Body::from(body_bytes))
        .map_err(|_| "failed to construct relayed HTTP request".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::companion::{
        DeviceScope, PairingExchangeRequest, PairingSessionCreateRequest, pairing_signing_material,
        request_signing_material,
    };
    use cccc_contracts::relay_crypto::{open_response, seal_request};
    use cccc_core::companion_devices::CompanionDeviceStore;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::Value;

    #[tokio::test]
    async fn end_to_end_blind_relay_e2ee_auth_tamper_and_non_escalation() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("init");

        // 1. Start an in-process real daemon so `/api/v1/needs-you` executes end-to-end.
        let daemon_task = tokio::spawn({
            let home = home.clone();
            async move {
                let _ = cccc_daemon::run(home).await;
            }
        });
        let daemon_client = cccc_client::DaemonClient::new(home.clone());
        let ping_req = cccc_contracts::DaemonRequest {
            v: 1,
            op: "ping".into(),
            args: Default::default(),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(resp) = daemon_client.call(&ping_req).await
                && resp.ok
            {
                break;
            }
            assert!(Instant::now() < deadline, "test daemon did not start");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        // 2. Start real cccc-relay server on an ephemeral loopback port with a shared relay token.
        let relay_token = "relay-shared-secret-token";
        let relay_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind relay");
        let relay_addr = relay_listener.local_addr().expect("relay addr");
        let relay_app = cccc_relay::router(cccc_relay::RelayServerConfig {
            auth_token: Some(relay_token.into()),
            ..Default::default()
        });
        let relay_task = tokio::spawn(async move {
            let _ = axum::serve(relay_listener, relay_app).await;
        });

        let relay_http_url = format!("http://{relay_addr}");
        RelayConfig::update(
            &home,
            cccc_contracts::relay::RelaySettingsUpdateRequest {
                enabled: Some(true),
                relay_url: Some(relay_http_url.clone()),
                auth_token: Some(relay_token.into()),
                clear_auth_token: None,
                e2ee_enabled: Some(true),
            },
        )
        .expect("save relay config");

        let host_identity = InstanceIdentity::load_or_create(&home).expect("host id");
        let e2ee_identity = RelayE2eeIdentity::load_or_create(&home).expect("e2ee id");

        // 3. Pair a read-only companion device and verify QR payload carries relay_url + host_e2ee_public_key.
        let device_store = CompanionDeviceStore::new(home.clone()).expect("device store");
        let pairing = device_store
            .create_pairing_session(PairingSessionCreateRequest {
                label: "Remote iPhone".into(),
                scopes: vec![DeviceScope::Read],
                allowed_groups: vec![],
                ttl_seconds: Some(120),
                base_url: Some("http://127.0.0.1:8848".into()),
            })
            .expect("pairing session");
        assert!(pairing.relay_reachable);
        assert_eq!(pairing.relay_url.as_deref(), Some(relay_http_url.as_str()));
        assert_eq!(
            pairing.host_e2ee_public_key.as_deref(),
            Some(e2ee_identity.public_key_b64().as_str())
        );

        let dev_sk = SigningKey::from_bytes(&[42u8; 32]);
        let dev_pk = STANDARD.encode(dev_sk.verifying_key().as_bytes());
        let pair_sig = STANDARD.encode(
            dev_sk
                .sign(&pairing_signing_material(
                    &pairing.pairing_id,
                    &pairing.pairing_code,
                    &pairing.host_id,
                ))
                .to_bytes(),
        );
        let paired = device_store
            .exchange_pairing(PairingExchangeRequest {
                pairing_id: pairing.pairing_id,
                pairing_code: pairing.pairing_code,
                device_name: "Remote iPhone".into(),
                public_key: dev_pk,
                signature: pair_sig,
                issue_device_token: Some(false),
            })
            .expect("exchange");
        let device_id = paired.device.device_id;

        // 4. Start Host outbound relay bridge pointing at local Web router.
        let local_router = crate::app(home.clone());
        let relay_runtime = Arc::new(RelayRuntime::default());
        let (shutdown_tx, shutdown_rx) = broadcast::channel(1);
        let bridge_task = tokio::spawn(run_bridge_loop(
            home.clone(),
            Arc::clone(&relay_runtime),
            local_router,
            None,
            None,
            shutdown_rx,
        ));

        // Wait until bridge connects & completes Ed25519 HostHello handshake.
        for _ in 0..50 {
            if relay_runtime.status().connected {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            relay_runtime.status().connected,
            "host relay bridge failed to connect: {:?}",
            relay_runtime.status()
        );

        let http = reqwest::Client::new();
        let rpc_url = format!("{relay_http_url}/v1/relay/{}/rpc", host_identity.peer_id);

        // 5. (Verify #4) Unauthenticated request without relay auth token is rejected (401).
        let ts = chrono::Utc::now().timestamp();
        let req_path = "/api/v1/needs-you";
        let req_sig = STANDARD.encode(
            dev_sk
                .sign(&request_signing_material("GET", req_path, ts))
                .to_bytes(),
        );
        let authed_payload = RelayHttpRequestPayload {
            method: "GET".into(),
            path_and_query: req_path.into(),
            headers: vec![
                RelayHttpHeader {
                    name: "x-cccc-device-id".into(),
                    value: device_id.clone(),
                },
                RelayHttpHeader {
                    name: "x-cccc-device-timestamp".into(),
                    value: ts.to_string(),
                },
                RelayHttpHeader {
                    name: "x-cccc-device-signature".into(),
                    value: req_sig,
                },
            ],
            body_b64: String::new(),
        };
        let (env_no_token, _) = seal_request(
            &host_identity.peer_id,
            "req-no-relay-auth",
            e2ee_identity.public_key(),
            &authed_payload,
        )
        .expect("seal");
        let resp = http
            .post(&rpc_url)
            .json(&env_no_token)
            .send()
            .await
            .expect("send no token");
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 6. (Verify #1) Paired companion device calls `GET /api/v1/needs-you` over E2EE blind relay -> 200 OK.
        let (env_ok, c_eph_sk) = seal_request(
            &host_identity.peer_id,
            "req-valid-1",
            e2ee_identity.public_key(),
            &authed_payload,
        )
        .expect("seal valid");
        let resp = http
            .post(&rpc_url)
            .header("x-cccc-relay-token", relay_token)
            .json(&env_ok)
            .send()
            .await
            .expect("send valid");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let reply_env: RelayEnvelope = resp.json().await.expect("reply envelope");
        let opened = open_response(
            &c_eph_sk,
            e2ee_identity.public_key(),
            &host_identity.peer_id,
            "req-valid-1",
            &reply_env,
        )
        .expect("open response");
        assert_eq!(opened.status, 200);
        let body_bytes = STANDARD.decode(&opened.body_b64).expect("body b64");
        let body_json: Value = serde_json::from_slice(&body_bytes).expect("body json");
        assert_eq!(body_json["ok"], true);
        assert_eq!(body_json["result"]["host_id"], host_identity.peer_id);
        assert_eq!(body_json["result"]["total_count"], 0);

        // 7. (Verify #2) Tampering ciphertext or AAD fails decryption on host (400 e2ee_decrypt_failed).
        let mut tampered = env_ok.clone();
        tampered.request_id = "req-tampered-aad".into();
        let resp = http
            .post(&rpc_url)
            .header("x-cccc-relay-token", relay_token)
            .json(&tampered)
            .send()
            .await
            .expect("send tampered");
        assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);
        let err_json: Value = resp.json().await.expect("err json");
        assert_eq!(err_json["error"]["code"], "e2ee_decrypt_failed");

        // 8. (Verify #3) Malicious relay encrypting an UNSIGNED request to admin `/api/v1/devices`
        //    even with Host: 127.0.0.1 must NEVER escalate to local admin -> strictly 401!
        let unsigned_admin_req = RelayHttpRequestPayload {
            method: "GET".into(),
            path_and_query: "/api/v1/devices".into(),
            headers: vec![RelayHttpHeader {
                name: "host".into(),
                value: "127.0.0.1:8848".into(),
            }],
            body_b64: String::new(),
        };
        let (env_forged, forged_eph_sk) = seal_request(
            &host_identity.peer_id,
            "req-relay-forge-1",
            e2ee_identity.public_key(),
            &unsigned_admin_req,
        )
        .expect("seal forged");
        let resp = http
            .post(&rpc_url)
            .header("x-cccc-relay-token", relay_token)
            .json(&env_forged)
            .send()
            .await
            .expect("send forged");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let reply_env: RelayEnvelope = resp.json().await.expect("forged reply env");
        let opened = open_response(
            &forged_eph_sk,
            e2ee_identity.public_key(),
            &host_identity.peer_id,
            "req-relay-forge-1",
            &reply_env,
        )
        .expect("open forged reply");
        assert_eq!(
            opened.status, 401,
            "relayed unsigned request must never escalate to local admin"
        );

        // 9. Companion device cannot access admin `/api/v1/relay/settings` over relay (403 admin_required).
        let settings_path = "/api/v1/relay/settings";
        let settings_sig = STANDARD.encode(
            dev_sk
                .sign(&request_signing_material("GET", settings_path, ts))
                .to_bytes(),
        );
        let settings_req = RelayHttpRequestPayload {
            method: "GET".into(),
            path_and_query: settings_path.into(),
            headers: vec![
                RelayHttpHeader {
                    name: "x-cccc-device-id".into(),
                    value: device_id,
                },
                RelayHttpHeader {
                    name: "x-cccc-device-timestamp".into(),
                    value: ts.to_string(),
                },
                RelayHttpHeader {
                    name: "x-cccc-device-signature".into(),
                    value: settings_sig,
                },
            ],
            body_b64: String::new(),
        };
        let (env_settings, settings_eph_sk) = seal_request(
            &host_identity.peer_id,
            "req-relay-settings-deny",
            e2ee_identity.public_key(),
            &settings_req,
        )
        .expect("seal settings");
        let resp = http
            .post(&rpc_url)
            .header("x-cccc-relay-token", relay_token)
            .json(&env_settings)
            .send()
            .await
            .expect("send settings");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let reply_env: RelayEnvelope = resp.json().await.expect("settings reply env");
        let opened = open_response(
            &settings_eph_sk,
            e2ee_identity.public_key(),
            &host_identity.peer_id,
            "req-relay-settings-deny",
            &reply_env,
        )
        .expect("open settings reply");
        assert_eq!(opened.status, 403);

        let _ = shutdown_tx.send(());
        let _ = tokio::time::timeout(Duration::from_secs(2), bridge_task).await;
        relay_task.abort();
        daemon_task.abort();
    }

    #[test]
    fn wake_throttle_flushes_trailing_approval_and_body_limit_fits_under_4mb_frame() {
        // Two layers of base64 expansion (~1.78x) on MAX_RELAY_BODY_BYTES must stay < 4 MiB.
        assert_eq!(MAX_RELAY_BODY_BYTES, 2 * 1024 * 1024);
        assert!((MAX_RELAY_BODY_BYTES * 16 / 9) < cccc_contracts::relay::MAX_RELAY_ENVELOPE_BYTES);

        let mut throttle = WakeThrottle::new(Duration::from_secs(2));
        let t0 = Instant::now();
        assert_eq!(throttle.record("update", t0), Some("update"));
        // Within 2s cooldown: ordinary update + urgent approval coalesce to approval without dropping.
        assert_eq!(
            throttle.record("update", t0 + Duration::from_millis(500)),
            None
        );
        assert_eq!(
            throttle.record("waiting_approval", t0 + Duration::from_millis(900)),
            None
        );
        assert!(throttle.next_flush_deadline().is_some());
        assert_eq!(throttle.flush_due(t0 + Duration::from_millis(1999)), None);
        assert_eq!(
            throttle.flush_due(t0 + Duration::from_secs(2)),
            Some("waiting_approval")
        );
        assert!(throttle.next_flush_deadline().is_none());

        let mut approval_ev = cccc_contracts::Event::new("headless.activity.updated", "g_1");
        approval_ev
            .data
            .insert("kind".into(), serde_json::json!("approval"));
        assert_eq!(classify_ledger_wake(&approval_ev), Some("waiting_approval"));
    }
}
