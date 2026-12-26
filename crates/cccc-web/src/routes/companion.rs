//! Companion API routes (Epic #21 / Issue #22):
//! - `GET /api/v1/needs-you` — cross-group lightweight Needs You summary
//! - `POST /api/v1/devices/pairing` — create short-lived QR pairing session (admin)
//! - `POST /api/v1/devices/pairing/exchange` — redeem pairing with Ed25519 key (public)
//! - `GET /api/v1/devices` — list paired companion devices (admin)
//! - `DELETE /api/v1/devices/{device_id}` — revoke device immediately + purge push tokens (admin)
//! - `GET/POST /api/v1/push/devices` & `DELETE /api/v1/push/devices/{push_device_id}` — wake-only push registry

use axum::extract::{ConnectInfo, Extension, Path, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use cccc_contracts::companion::{
    PairingExchangeRequest, PairingSessionCreateRequest, PushDeviceRegisterRequest, PushPlatform,
};
use cccc_contracts::relay::RelaySettingsUpdateRequest;
use cccc_core::companion_devices::{AuthenticatedDevice, CompanionDeviceStore};
use cccc_core::instance_identity::InstanceIdentity;
use cccc_core::push_devices::{ApnsConfig, PushDeviceStore};
use cccc_core::relay_config::{RelayConfig, RelayE2eeIdentity};
use serde_json::{Map, json};
use std::net::SocketAddr;

use crate::AppState;
use crate::api::{ApiError, ApiResult, call, success};
use crate::auth::Principal;
use crate::auth_rate_limit::{extract_client_ip, rate_limited_response};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/host/identity", get(host_identity))
        .route("/api/v1/needs-you", get(needs_you))
        .route(
            "/api/v1/devices/pairing",
            post(create_pairing).delete(revoke_pairing),
        )
        .route("/api/v1/devices/pairing/exchange", post(exchange_pairing))
        .route("/api/v1/devices", get(list_devices))
        .route("/api/v1/devices/{device_id}", delete(revoke_device))
        .route(
            "/api/v1/push/devices",
            get(list_push_devices).post(register_push_device),
        )
        .route(
            "/api/v1/push/devices/{push_device_id}",
            delete(unregister_push_device),
        )
        .route("/api/v1/push/status", get(push_status))
        .route(
            "/api/v1/relay/settings",
            get(get_relay_settings).put(update_relay_settings),
        )
}

/// Public, read-only host identity endpoint so companion clients receiving 401
/// can distinguish a revoked device from a LAN/DHCP host swap before discarding
/// local drafts or credentials.
async fn host_identity(State(state): State<AppState>) -> ApiResult {
    let home = state.home.clone();
    let payload = tokio::task::spawn_blocking(move || {
        let identity = InstanceIdentity::load_or_create(&home)?;
        let mut obj = Map::new();
        obj.insert("host_id".into(), json!(identity.peer_id));
        obj.insert("host_public_key".into(), json!(identity.public_key_b64));
        obj.insert("server_time".into(), json!(chrono::Utc::now().timestamp()));
        let relay_cfg = RelayConfig::load(&home).unwrap_or_default();
        if relay_cfg.is_active() {
            if let Some(relay_url) = relay_cfg.http_base_url() {
                obj.insert("relay_url".into(), json!(relay_url));
            }
            if let Ok(e2ee) = RelayE2eeIdentity::load_or_create(&home) {
                obj.insert("host_e2ee_public_key".into(), json!(e2ee.public_key_b64()));
            }
        }
        Ok::<_, std::io::Error>(serde_json::Value::Object(obj))
    })
    .await
    .map_err(|_| ApiError::unavailable("host_identity_failed", "host identity task failed"))?
    .map_err(map_io_error)?;
    Ok(success(payload))
}

async fn get_relay_settings(State(state): State<AppState>) -> ApiResult {
    let home = state.home.clone();
    let status = state.relay.status();
    let view = tokio::task::spawn_blocking(move || {
        let cfg = RelayConfig::load(&home)?;
        let e2ee = RelayE2eeIdentity::load_or_create(&home)?;
        Ok::<_, std::io::Error>(cfg.to_view(&e2ee, status.connected, status.last_error))
    })
    .await
    .map_err(|_| ApiError::unavailable("relay_settings_failed", "relay settings task failed"))?
    .map_err(map_io_error)?;
    Ok(success(json!(view)))
}

async fn update_relay_settings(
    State(state): State<AppState>,
    Json(body): Json<RelaySettingsUpdateRequest>,
) -> ApiResult {
    let home = state.home.clone();
    let (cfg, e2ee) = tokio::task::spawn_blocking(move || {
        let cfg = RelayConfig::update(&home, body)?;
        let e2ee = RelayE2eeIdentity::load_or_create(&home)?;
        Ok::<_, std::io::Error>((cfg, e2ee))
    })
    .await
    .map_err(|_| ApiError::unavailable("relay_settings_failed", "relay update task failed"))?
    .map_err(map_io_error)?;
    state.relay.notify_config_changed();
    let status = state.relay.status();
    let view = cfg.to_view(&e2ee, status.connected, status.last_error);
    Ok(success(json!(view)))
}

async fn needs_you(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult {
    let mut args = Map::new();
    // Scope cross-group projection strictly to groups this principal may access.
    if !principal.is_admin && !principal.allowed_groups.iter().any(|g| g == "*") {
        args.insert("allowed_groups".into(), json!(principal.allowed_groups));
    }
    let Json(mut body) = call(&state, "needs_you_summary", args).await?;
    // Chet is a global admin assistant; merge its live in-process approvals for
    // admin callers so `/api/v1/needs-you` remains the single decision outlet.
    if principal.is_admin {
        let chet_approvals = state.codex_voice.pending_chet_approvals();
        if !chet_approvals.is_empty()
            && let Some(result) = body
                .get_mut("result")
                .and_then(serde_json::Value::as_object_mut)
        {
            result.insert("chet_approvals".into(), json!(chet_approvals));
        }
    }
    Ok(Json(body))
}

async fn create_pairing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut body): Json<PairingSessionCreateRequest>,
) -> ApiResult {
    let explicit_base_url = body
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let lan_reachable = if let Some(url) = explicit_base_url {
        !is_loopback_or_unspecified_url(&url)
    } else {
        let (derived, reachable) = derive_pairing_base_url(&state, &headers);
        body.base_url = derived;
        reachable
    };
    let home = state.home.clone();
    let mut session = tokio::task::spawn_blocking(move || {
        CompanionDeviceStore::new(home)?.create_pairing_session(body)
    })
    .await
    .map_err(|_| ApiError::unavailable("pairing_failed", "pairing task failed"))?
    .map_err(map_io_error)?;
    session.lan_reachable = lan_reachable;
    Ok(success(json!(session)))
}

async fn revoke_pairing(State(state): State<AppState>) -> ApiResult {
    let home = state.home.clone();
    let revoked_count = tokio::task::spawn_blocking(move || {
        CompanionDeviceStore::new(home)?.revoke_all_pairing_sessions()
    })
    .await
    .map_err(|_| ApiError::unavailable("pairing_revoke_failed", "pairing revoke task failed"))?
    .map_err(map_io_error)?;
    Ok(success(json!({ "revoked_count": revoked_count })))
}

/// Derives a clean `http(s)://...` base URL from `Origin` or `Host` + TLS state
/// when the pairing request omits an explicit `base_url`.
///
/// Only rewrites loopback/unspecified hosts (`localhost`, `127.0.0.1`, `::1`,
/// `0.0.0.0`) to a LAN IPv4 when the Web server is actually bound to a
/// non-loopback address (`state.live_binding.host`); otherwise keeps the
/// original address and marks `lan_reachable = false` so the UI never shows a
/// fake unreachable QR code or silently widens network exposure.
fn derive_pairing_base_url(state: &AppState, headers: &HeaderMap) -> (Option<String>, bool) {
    let raw = if let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().trim_end_matches('/'))
        .filter(|value| {
            let lower = value.to_ascii_lowercase();
            (lower.starts_with("http://") || lower.starts_with("https://"))
                && !value
                    .chars()
                    .any(|ch| ch.is_control() || ch.is_whitespace())
        }) {
        Some(origin.to_owned())
    } else if let Some(origin) = crate::request_origin::served_origin(state, headers) {
        Some(origin.trim_end_matches('/').to_owned())
    } else {
        headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|host| {
                let scheme = if crate::request_origin::is_https(state, headers) {
                    "https"
                } else {
                    "http"
                };
                format!("{scheme}://{host}")
            })
    };
    let Some(raw) = raw else {
        return (None, !is_loopback_bind_host(&state.live_binding.host));
    };
    let (resolved, reachable) =
        resolve_pairing_base_url(&raw, &state.live_binding.host, preferred_lan_ipv4());
    (Some(resolved), reachable)
}

fn is_loopback_bind_host(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let bare = trimmed
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(trimmed);
    bare.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

fn is_loopback_or_unspecified_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    let is_unspecified = matches!(
        parsed.host(),
        Some(url::Host::Ipv4(ip)) if ip.is_unspecified()
    ) || matches!(
        parsed.host(),
        Some(url::Host::Ipv6(ip)) if ip.is_unspecified()
    );
    cccc_core::local_network::is_loopback_url(&parsed) || is_unspecified
}

fn resolve_pairing_base_url(
    raw: &str,
    bind_host: &str,
    lan_ip: Option<std::net::Ipv4Addr>,
) -> (String, bool) {
    if !is_loopback_or_unspecified_url(raw) {
        return (raw.to_owned(), true);
    }
    // Never fabricate a LAN IP when the Web listener is bound only to loopback.
    if is_loopback_bind_host(bind_host) {
        return (raw.to_owned(), false);
    }
    let Some(lan_ip) = lan_ip else {
        return (raw.to_owned(), false);
    };
    let Ok(mut parsed) = url::Url::parse(raw) else {
        return (raw.to_owned(), false);
    };
    if parsed.set_ip_host(std::net::IpAddr::V4(lan_ip)).is_ok() {
        (parsed.as_str().trim_end_matches('/').to_owned(), true)
    } else {
        (raw.to_owned(), false)
    }
}

/// Picks an active non-loopback RFC1918 IPv4 address (`192.168.*` > `10.*` >
/// `172.16-31.*`) via `cccc_core::local_network`, falling back to `detect_lan_ipv4`.
fn preferred_lan_ipv4() -> Option<std::net::Ipv4Addr> {
    if let Ok(addrs) = cccc_core::local_network::addresses() {
        let mut best: Option<(u8, std::net::Ipv4Addr)> = None;
        for addr in addrs {
            let std::net::IpAddr::V4(ip) = addr.ip else {
                continue;
            };
            let [a, b, _, _] = ip.octets();
            let rank = if a == 192 && b == 168 {
                0
            } else if a == 10 {
                1
            } else if a == 172 && (16..=31).contains(&b) {
                2
            } else {
                continue;
            };
            if best.is_none_or(|(best_rank, _)| rank < best_rank) {
                best = Some((rank, ip));
            }
        }
        if let Some((_, ip)) = best {
            return Some(ip);
        }
    }
    crate::network::detect_lan_ipv4()
}

async fn exchange_pairing(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<PairingExchangeRequest>,
) -> Response {
    let client_ip = extract_client_ip(&headers, peer.map(|Extension(info)| info.0));
    if let Err(retry_after) = state.auth_rate_limit.check(client_ip.as_deref()) {
        return rate_limited_response(retry_after);
    }
    let home = state.home.clone();
    let result = match tokio::task::spawn_blocking(move || {
        CompanionDeviceStore::new(home)?.exchange_pairing(body)
    })
    .await
    {
        Ok(inner) => inner,
        Err(_) => {
            return ApiError::unavailable("pairing_failed", "pairing exchange task failed")
                .into_response();
        }
    };
    match result {
        Ok(paired) => {
            state.auth_rate_limit.clear(client_ip.as_deref());
            success(json!(paired)).into_response()
        }
        Err(err) => {
            if let Some(retry_after) = state.auth_rate_limit.record_failure(client_ip.as_deref()) {
                return rate_limited_response(retry_after);
            }
            map_io_error(err).into_response()
        }
    }
}

async fn list_devices(State(state): State<AppState>) -> ApiResult {
    let home = state.home.clone();
    let devices = tokio::task::spawn_blocking(move || CompanionDeviceStore::new(home)?.list())
        .await
        .map_err(|_| ApiError::unavailable("devices_failed", "device listing failed"))?
        .map_err(map_io_error)?;
    Ok(success(json!({ "devices": devices })))
}

async fn revoke_device(State(state): State<AppState>, Path(device_id): Path<String>) -> ApiResult {
    let home = state.home.clone();
    let (revoked, purged_push) = tokio::task::spawn_blocking(move || {
        let store = CompanionDeviceStore::new(home.clone())?;
        let revoked = store.revoke(&device_id)?;
        let purged = if revoked.is_some() {
            PushDeviceStore::new(home)?.unregister_for_device(&device_id)?
        } else {
            0
        };
        Ok::<_, std::io::Error>((revoked, purged))
    })
    .await
    .map_err(|_| ApiError::unavailable("revoke_failed", "device revoke task failed"))?
    .map_err(map_io_error)?;

    let Some(device) = revoked else {
        return Err(ApiError::not_found_code(
            "device_not_found",
            "companion device not found",
        ));
    };
    Ok(success(json!({
        "revoked": true,
        "device": device,
        "purged_push_devices": purged_push,
    })))
}

async fn list_push_devices(
    State(state): State<AppState>,
    device: Option<Extension<AuthenticatedDevice>>,
) -> ApiResult {
    let home = state.home.clone();
    let caller_device_id = device.map(|Extension(d)| d.device_id);
    let devices = tokio::task::spawn_blocking(move || {
        let all = PushDeviceStore::new(home)?.list()?;
        Ok::<_, std::io::Error>(match caller_device_id {
            Some(id) => all
                .into_iter()
                .filter(|item| item.device_id.as_deref() == Some(id.as_str()))
                .collect(),
            None => all,
        })
    })
    .await
    .map_err(|_| ApiError::unavailable("push_devices_failed", "push listing failed"))?
    .map_err(map_io_error)?;
    Ok(success(json!({ "push_devices": devices })))
}

async fn register_push_device(
    State(state): State<AppState>,
    device: Option<Extension<AuthenticatedDevice>>,
    Json(mut body): Json<PushDeviceRegisterRequest>,
) -> ApiResult {
    if let Some(Extension(caller)) = device {
        // Companion devices always bind push tokens to their own authenticated identity.
        body.device_id = Some(caller.device_id);
    }
    let home = state.home.clone();
    let view = tokio::task::spawn_blocking(move || PushDeviceStore::new(home)?.register(body))
        .await
        .map_err(|_| ApiError::unavailable("push_register_failed", "push register failed"))?
        .map_err(map_io_error)?;
    Ok(success(json!({ "push_device": view })))
}

async fn unregister_push_device(
    State(state): State<AppState>,
    device: Option<Extension<AuthenticatedDevice>>,
    Path(push_device_id): Path<String>,
) -> ApiResult {
    let home = state.home.clone();
    let owner_device_id = device.map(|Extension(caller)| caller.device_id);
    let removed = tokio::task::spawn_blocking(move || {
        PushDeviceStore::new(home)?.unregister_checked(&push_device_id, owner_device_id.as_deref())
    })
    .await
    .map_err(|_| ApiError::unavailable("push_unregister_failed", "push unregister failed"))?
    .map_err(map_io_error)?;
    Ok(success(json!({ "removed": removed })))
}

/// Read-only desensitized push readiness summary. Never leaks APNs keys, IDs,
/// file paths, or device tokens.
async fn push_status(State(state): State<AppState>) -> ApiResult {
    let home = state.home.clone();
    let status = tokio::task::spawn_blocking(move || {
        let apns_configured = ApnsConfig::load(&home).ok().flatten().is_some();
        let devices = PushDeviceStore::new(home.clone())?.list()?;
        let apns_devices = devices
            .iter()
            .filter(|d| d.platform == PushPlatform::Apns)
            .count();
        let fcm_devices = devices
            .iter()
            .filter(|d| d.platform == PushPlatform::Fcm)
            .count();
        let web_push_devices = devices
            .iter()
            .filter(|d| d.platform == PushPlatform::WebPush)
            .count()
            + crate::web_push::subscription_count(&home);
        Ok::<_, std::io::Error>(json!({
            "apns_configured": apns_configured,
            "apns_devices": apns_devices,
            "fcm_devices": fcm_devices,
            "web_push_devices": web_push_devices,
        }))
    })
    .await
    .map_err(|_| ApiError::unavailable("push_status_failed", "push status check failed"))?
    .map_err(map_io_error)?;
    Ok(success(status))
}

fn map_io_error(error: std::io::Error) -> ApiError {
    match error.kind() {
        std::io::ErrorKind::InvalidInput => ApiError::bad(error.to_string()),
        std::io::ErrorKind::NotFound => ApiError::not_found_code("not_found", error.to_string()),
        std::io::ErrorKind::PermissionDenied => ApiError::forbidden(error.to_string()),
        _ => ApiError::unavailable("companion_store_error", error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode, header};
    use base64::Engine;
    use cccc_contracts::companion::{
        DeviceScope, pairing_signing_material, request_signing_material,
    };
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    async fn json_body(response: axum::response::Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body bytes");
        serde_json::from_slice(&bytes).expect("json body")
    }

    #[tokio::test]
    async fn pairing_scope_enforcement_push_registry_and_immediate_revocation() {
        let temp = tempfile::tempdir().expect("temp");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("init");
        let admin_token = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", vec![], true, None)
            .expect("admin");
        let router = crate::app(home.clone());

        // 1. Admin creates a read-only pairing session (base_url derived from Host header).
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/devices/pairing")
                    .header(
                        header::AUTHORIZATION,
                        format!("Bearer {}", admin_token.token),
                    )
                    .header(header::HOST, "192.168.1.42:8848")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "label": "Pocket PWA",
                            "scopes": ["read"],
                            "ttl_seconds": 120
                        })
                        .to_string(),
                    ))
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let pairing = json_body(res).await["result"].clone();
        let pairing_id = pairing["pairing_id"].as_str().expect("pairing_id");
        let pairing_code = pairing["pairing_code"].as_str().expect("pairing_code");
        let host_id = pairing["host_id"].as_str().expect("host_id");
        assert_eq!(pairing["base_url"], "http://192.168.1.42:8848");
        let qr_json: Value =
            serde_json::from_str(pairing["qr_payload"].as_str().expect("qr_payload"))
                .expect("qr json");
        assert_eq!(qr_json["base_url"], "http://192.168.1.42:8848");

        // 1b. Public GET /api/v1/host/identity requires no auth and returns only host_id + host_public_key.
        let id_res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/v1/host/identity")
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(id_res.status(), StatusCode::OK);
        let id_body = json_body(id_res).await["result"].clone();
        assert_eq!(id_body.as_object().expect("obj").len(), 3);
        assert_eq!(id_body["host_id"], host_id);
        assert_eq!(id_body["host_public_key"], pairing["host_public_key"]);
        assert!(id_body["server_time"].as_i64().is_some_and(|ts| ts > 0));

        // 1c. Only rewrite loopback to LAN IPv4 when Web is actually bound to a non-loopback address.
        let lan = Some(std::net::Ipv4Addr::new(192, 168, 1, 23));
        assert_eq!(
            super::resolve_pairing_base_url("http://localhost:8848", "127.0.0.1", lan),
            ("http://localhost:8848".into(), false)
        );
        assert_eq!(
            super::resolve_pairing_base_url("http://localhost:8848", "0.0.0.0", lan),
            ("http://192.168.1.23:8848".into(), true)
        );
        assert_eq!(
            super::resolve_pairing_base_url("https://127.0.0.1:9443", "::", lan),
            ("https://192.168.1.23:9443".into(), true)
        );
        assert_eq!(
            super::resolve_pairing_base_url("http://10.0.0.8:8848", "127.0.0.1", lan),
            ("http://10.0.0.8:8848".into(), true)
        );

        // 2. Companion device exchanges pairing publicly using its Ed25519 keypair.
        let signing = SigningKey::from_bytes(&[7u8; 32]);
        let pub_b64 =
            base64::engine::general_purpose::STANDARD.encode(signing.verifying_key().as_bytes());
        let sig_b64 = base64::engine::general_purpose::STANDARD.encode(
            signing
                .sign(&pairing_signing_material(pairing_id, pairing_code, host_id))
                .to_bytes(),
        );
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/devices/pairing/exchange")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "pairing_id": pairing_id,
                            "pairing_code": pairing_code,
                            "device_name": "iPhone 16",
                            "public_key": pub_b64,
                            "signature": sig_b64
                        })
                        .to_string(),
                    ))
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let exchanged = json_body(res).await["result"].clone();
        let device_id = exchanged["device"]["device_id"]
            .as_str()
            .expect("device_id")
            .to_owned();
        let device_token = exchanged["device_token"]
            .as_str()
            .expect("device_token")
            .to_owned();
        assert_eq!(exchanged["device"]["scopes"], json!([DeviceScope::Read]));

        // 3. Read-only device can register wake-only push token using Ed25519 signed request headers.
        let ts = chrono::Utc::now().timestamp();
        let push_sig = base64::engine::general_purpose::STANDARD.encode(
            signing
                .sign(&request_signing_material(
                    "POST",
                    "/api/v1/push/devices",
                    ts,
                ))
                .to_bytes(),
        );
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/push/devices")
                    .header("x-cccc-device-id", &device_id)
                    .header("x-cccc-device-timestamp", ts.to_string())
                    .header("x-cccc-device-signature", &push_sig)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "platform": "apns",
                            "device_token": "apns-live-token-123",
                            "sandbox": false
                        })
                        .to_string(),
                    ))
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let push_body = json_body(res).await;
        assert_eq!(push_body["result"]["push_device"]["device_id"], device_id);

        // 3b. Companion device cannot delete another device's push token (403).
        let other_push = cccc_core::push_devices::PushDeviceStore::new(home.clone())
            .expect("push store")
            .register(cccc_contracts::companion::PushDeviceRegisterRequest {
                platform: cccc_contracts::companion::PushPlatform::Fcm,
                device_token: "other-device-token".into(),
                device_id: Some("dev_other".into()),
                sandbox: false,
            })
            .expect("register other");
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri(format!(
                        "/api/v1/push/devices/{}",
                        other_push.push_device_id
                    ))
                    .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // 3c. GET /api/v1/push/status returns desensitized counts only.
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/v1/push/status")
                    .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let status_body = json_body(res).await["result"].clone();
        assert_eq!(status_body.as_object().expect("obj").len(), 4);
        assert_eq!(status_body["apns_configured"], false);
        assert_eq!(status_body["apns_devices"], 1);
        assert_eq!(status_body["fcm_devices"], 1);
        assert_eq!(status_body["web_push_devices"], 0);

        // 4. Read-only device is blocked (403 scope_denied) from reply and approval endpoints.
        for (uri, payload) in [
            (
                "/api/v1/groups/g_demo/reply",
                json!({"text": "hi", "reply_to": "e1"}),
            ),
            (
                "/api/v1/groups/g_demo/actors/codex-1/headless/control",
                json!({"generation": "g1", "action": "permission", "request_id": "r1", "allow": true}),
            ),
        ] {
            let res = router
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::POST)
                        .uri(uri)
                        .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(payload.to_string()))
                        .expect("req"),
                )
                .await
                .expect("res");
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "expected 403 on {uri}");
            assert_eq!(json_body(res).await["error"]["code"], "scope_denied");
        }

        // 5. Companion device cannot access admin device management (403 admin_required).
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/v1/devices")
                    .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // 3c. GET /api/v1/push/status returns desensitized counts only.
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/v1/push/status")
                    .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let status_body = json_body(res).await["result"].clone();
        assert_eq!(status_body.as_object().expect("obj").len(), 4);
        assert_eq!(status_body["apns_configured"], false);
        assert_eq!(status_body["apns_devices"], 1);
        assert_eq!(status_body["fcm_devices"], 1);
        assert_eq!(status_body["web_push_devices"], 0);

        // 6. Admin revokes the device -> purges push token & immediately returns 401 on next request.
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri(format!("/api/v1/devices/{device_id}"))
                    .header(
                        header::AUTHORIZATION,
                        format!("Bearer {}", admin_token.token),
                    )
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(json_body(res).await["result"]["purged_push_devices"], 1);

        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/v1/push/devices")
                    .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // 7. Admin creates a pairing session and revokes it via DELETE /api/v1/devices/pairing.
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/devices/pairing")
                    .header(
                        header::AUTHORIZATION,
                        format!("Bearer {}", admin_token.token),
                    )
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"label":"Temp","scopes":["read"]}"#))
                    .expect("create pairing"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);

        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri("/api/v1/devices/pairing")
                    .header(
                        header::AUTHORIZATION,
                        format!("Bearer {}", admin_token.token),
                    )
                    .body(Body::empty())
                    .expect("revoke pairing"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(json_body(res).await["result"]["revoked_count"], 1);
    }
}
