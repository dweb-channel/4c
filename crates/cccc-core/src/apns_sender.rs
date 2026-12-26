//! Real iOS APNs ES256 JWT signer and HTTP/2 wake-only push dispatcher.
//!
//! Security & operational properties:
//! - Reads the Apple `.p8` PKCS#8 private key silently in-process from
//!   `ApnsConfig::private_key_path`; never logs, echoes, or persists the key or JWT.
//! - Caches the signed ES256 JWT in memory for at most 45 minutes (Apple permits
//!   60 minutes) and automatically rotates on expiry or config change.
//! - Sends strictly wake-only JSON envelopes (`build_apns_wake_envelope`) over
//!   HTTP/2 with zero message text.
//! - Automatically removes permanently invalid tokens from `PushDeviceStore`
//!   when Apple returns `410 Gone`, `BadDeviceToken`, `Unregistered`, or
//!   `DeviceTokenNotForTopic`.

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use cccc_contracts::needs_you::NeedsYouKind;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::HomeLayout;
use crate::push_devices::{
    ApnsConfig, ApnsDeliveryTarget, ApnsWakeTransport, PushDeviceStore, build_apns_wake_envelope,
};

/// Apple rejects APNs provider tokens older than 60 minutes; rotate at 45 min.
const JWT_CACHE_TTL_SECONDS: u64 = 45 * 60;
const APNS_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct CachedJwt {
    token: String,
    issued_at: u64,
    key_id: String,
    team_id: String,
    private_key_path: PathBuf,
    key_modified: Option<SystemTime>,
    key_len: u64,
}

impl CachedJwt {
    fn matches(
        &self,
        config: &ApnsConfig,
        now_unix: u64,
        key_modified: Option<SystemTime>,
        key_len: u64,
    ) -> bool {
        self.key_id == config.key_id
            && self.team_id == config.team_id
            && self.private_key_path == config.private_key_path
            && self.key_modified == key_modified
            && self.key_len == key_len
            && now_unix.saturating_sub(self.issued_at) < JWT_CACHE_TTL_SECONDS
    }
}

fn file_fingerprint(path: &std::path::Path) -> (Option<SystemTime>, u64) {
    match std::fs::metadata(path) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(_) => (None, 0),
    }
}

/// Outcome of a single APNs HTTP/2 delivery attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApnsSendOutcome {
    Delivered,
    InvalidToken { status: u16, reason: String },
    TransientFailure { status: Option<u16>, reason: String },
}

/// Summary of a batch wake dispatch across all registered APNs devices.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApnsBatchReport {
    pub delivered: usize,
    pub removed_invalid: usize,
    pub failed: usize,
}

/// Reusable APNs HTTP/2 sender with in-memory ES256 JWT caching.
/// Designed to run inside a blocking worker (`spawn_blocking`) so `cccc-core`
/// stays free of a direct `tokio` dependency while keeping HTTP/2 pooling.
pub struct Http2ApnsSender {
    client: Client,
    jwt_cache: Mutex<Option<CachedJwt>>,
    base_url_override: Option<String>,
}

impl Http2ApnsSender {
    pub fn new() -> io::Result<Self> {
        // With `reqwest`'s `rustls-tls` + `http2` features enabled, HTTPS
        // endpoints negotiate HTTP/2 via TLS ALPN (`h2`) automatically.
        let client = Client::builder()
            .https_only(true)
            .timeout(APNS_REQUEST_TIMEOUT)
            .build()
            .map_err(|err| {
                io::Error::other(format!("failed to build APNs HTTP/2 client: {err}"))
            })?;
        Ok(Self {
            client,
            jwt_cache: Mutex::new(None),
            base_url_override: None,
        })
    }

    /// Test-only constructor pointing at a local HTTP loopback mock server.
    #[cfg(test)]
    fn with_base_url_for_test(base_url: String) -> io::Result<Self> {
        let client = Client::builder()
            .timeout(APNS_REQUEST_TIMEOUT)
            .build()
            .map_err(|err| io::Error::other(format!("failed to build test APNs client: {err}")))?;
        Ok(Self {
            client,
            jwt_cache: Mutex::new(None),
            base_url_override: Some(base_url),
        })
    }

    /// Clears any cached ES256 JWT so the next request re-reads `.p8` and re-signs.
    pub fn invalidate_jwt_cache(&self) {
        if let Ok(mut guard) = self.jwt_cache.lock() {
            *guard = None;
        }
    }

    /// Returns a cached APNs ES256 JWT or mints a fresh one from `config`.
    /// Automatically invalidates when the `.p8` file's mtime or size changes.
    pub fn bearer_jwt(&self, config: &ApnsConfig) -> io::Result<String> {
        let now = unix_now_seconds();
        let (key_modified, key_len) = file_fingerprint(&config.private_key_path);
        if let Ok(guard) = self.jwt_cache.lock()
            && let Some(cached) = guard.as_ref()
            && cached.matches(config, now, key_modified, key_len)
        {
            return Ok(cached.token.clone());
        }
        let pem = config.read_private_key_pem()?;
        let token = sign_apns_jwt(&config.key_id, &config.team_id, &pem, now)?;
        if let Ok(mut guard) = self.jwt_cache.lock() {
            *guard = Some(CachedJwt {
                token: token.clone(),
                issued_at: now,
                key_id: config.key_id.clone(),
                team_id: config.team_id.clone(),
                private_key_path: config.private_key_path.clone(),
                key_modified,
                key_len,
            });
        }
        Ok(token)
    }

    /// Sends one wake-only APNs notification to `target`.
    pub fn send_target(
        &self,
        config: &ApnsConfig,
        target: &ApnsDeliveryTarget,
        envelope: &Value,
    ) -> io::Result<ApnsSendOutcome> {
        let jwt = self.bearer_jwt(config)?;
        let url = match &self.base_url_override {
            Some(base) => format!(
                "{}/3/device/{}",
                base.trim_end_matches('/'),
                target.device_token
            ),
            None => target.endpoint_url(),
        };
        let response = match self
            .client
            .post(&url)
            .header("authorization", format!("bearer {jwt}"))
            .header("apns-topic", config.bundle_id.trim())
            .header("apns-push-type", "alert")
            .header("apns-priority", "10")
            .json(envelope)
            .send()
        {
            Ok(resp) => resp,
            Err(err) => {
                return Ok(ApnsSendOutcome::TransientFailure {
                    status: None,
                    reason: sanitize_transport_error(&err),
                });
            }
        };

        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(ApnsSendOutcome::Delivered);
        }

        let body_text = response.text().unwrap_or_default();
        let reason = serde_json::from_str::<Value>(&body_text)
            .ok()
            .and_then(|val| val.get("reason").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| format!("http_{status}"));

        if status == 403 {
            // Apple rejected the provider JWT (e.g. InvalidProviderToken / ExpiredProviderToken);
            // drop the cached token immediately instead of waiting 45 minutes.
            self.invalidate_jwt_cache();
        }

        if is_permanent_invalid_token(status, &reason) {
            Ok(ApnsSendOutcome::InvalidToken { status, reason })
        } else {
            Ok(ApnsSendOutcome::TransientFailure {
                status: Some(status),
                reason,
            })
        }
    }

    /// Dispatches a wake-only APNs payload to registered APNs devices authorized
    /// for `group_id`, purging permanently invalid tokens automatically.
    pub fn dispatch_wake_for_group(
        &self,
        home: &HomeLayout,
        group_id: &str,
        host_id: &str,
        kind: NeedsYouKind,
    ) -> io::Result<ApnsBatchReport> {
        let Some(config) = ApnsConfig::load(home)? else {
            return Ok(ApnsBatchReport::default());
        };
        let store = PushDeviceStore::new(home.clone())?;
        let targets = store.apns_targets_for_group(group_id)?;
        self.dispatch_wake_targets(&config, &store, &targets, host_id, kind)
    }

    /// Dispatches a wake-only APNs payload to all registered APNs targets,
    /// automatically purging permanently invalid tokens (`410` / `BadDeviceToken`
    /// / `Unregistered`) from `PushDeviceStore`.
    pub fn dispatch_wake_all(
        &self,
        home: &HomeLayout,
        host_id: &str,
        kind: NeedsYouKind,
    ) -> io::Result<ApnsBatchReport> {
        let Some(config) = ApnsConfig::load(home)? else {
            return Ok(ApnsBatchReport::default());
        };
        let store = PushDeviceStore::new(home.clone())?;
        let targets = store.apns_targets()?;
        self.dispatch_wake_targets(&config, &store, &targets, host_id, kind)
    }

    fn dispatch_wake_targets(
        &self,
        config: &ApnsConfig,
        store: &PushDeviceStore,
        targets: &[ApnsDeliveryTarget],
        host_id: &str,
        kind: NeedsYouKind,
    ) -> io::Result<ApnsBatchReport> {
        if targets.is_empty() {
            return Ok(ApnsBatchReport::default());
        }
        let envelope = build_apns_wake_envelope(host_id, kind);
        let mut report = ApnsBatchReport::default();

        for target in targets {
            match self.send_target(config, target, &envelope)? {
                ApnsSendOutcome::Delivered => {
                    report.delivered += 1;
                }
                ApnsSendOutcome::InvalidToken { status, reason } => {
                    let _ = store.unregister(&target.push_device_id);
                    report.removed_invalid += 1;
                    tracing::info!(
                        push_device_id = %target.push_device_id,
                        status,
                        reason = %reason,
                        "removed permanently invalid APNs device token"
                    );
                }
                ApnsSendOutcome::TransientFailure { status, reason } => {
                    report.failed += 1;
                    tracing::warn!(
                        push_device_id = %target.push_device_id,
                        ?status,
                        reason = %reason,
                        "APNs wake notification failed"
                    );
                }
            }
        }
        Ok(report)
    }
}

impl ApnsWakeTransport for Http2ApnsSender {
    fn send_wake(
        &self,
        config: &ApnsConfig,
        target: &ApnsDeliveryTarget,
        envelope: &Value,
    ) -> io::Result<()> {
        match self.send_target(config, target, envelope)? {
            ApnsSendOutcome::Delivered => Ok(()),
            ApnsSendOutcome::InvalidToken { status, reason } => Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("APNs token invalid ({status}: {reason})"),
            )),
            ApnsSendOutcome::TransientFailure { status, reason } => Err(io::Error::other(format!(
                "APNs transient failure ({status:?}: {reason})"
            ))),
        }
    }
}

/// Parses an Apple `.p8` PKCS#8 PEM private key and mints an ES256 APNs JWT.
pub fn sign_apns_jwt(
    key_id: &str,
    team_id: &str,
    p8_pem: &str,
    issued_at: u64,
) -> io::Result<String> {
    let key_id = key_id.trim();
    let team_id = team_id.trim();
    if key_id.is_empty() || team_id.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "APNs key_id and team_id must be non-empty",
        ));
    }
    let pkcs8_der = decode_pkcs8_pem(p8_pem)?;
    let keypair =
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8_der).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid EC P-256 PKCS#8 .p8 key",
            )
        })?;

    let header = URL_SAFE_NO_PAD.encode(
        json!({
            "alg": "ES256",
            "kid": key_id,
        })
        .to_string(),
    );
    let claims = URL_SAFE_NO_PAD.encode(
        json!({
            "iss": team_id,
            "iat": issued_at,
        })
        .to_string(),
    );
    let signing_input = format!("{header}.{claims}");
    let sig = keypair
        .sign(&SystemRandom::new(), signing_input.as_bytes())
        .map_err(|_| io::Error::other("APNs ES256 signing failed"))?;
    Ok(format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(sig.as_ref())
    ))
}

fn decode_pkcs8_pem(pem: &str) -> io::Result<Vec<u8>> {
    let mut in_block = false;
    let mut b64 = String::new();
    for line in pem.lines() {
        let trimmed = line.trim();
        if trimmed == "-----BEGIN PRIVATE KEY-----" {
            in_block = true;
            continue;
        }
        if trimmed == "-----END PRIVATE KEY-----" {
            break;
        }
        if in_block && !trimmed.is_empty() {
            b64.push_str(trimmed);
        }
    }
    if b64.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "APNs .p8 PEM missing PRIVATE KEY body",
        ));
    }
    STANDARD
        .decode(&b64)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid base64 in APNs .p8 PEM"))
}

fn is_permanent_invalid_token(status: u16, reason: &str) -> bool {
    status == 410
        || (status == 400
            && matches!(
                reason,
                "BadDeviceToken" | "Unregistered" | "DeviceTokenNotForTopic"
            ))
}

fn sanitize_transport_error(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "timeout".to_owned()
    } else if err.is_connect() {
        "connect_error".to_owned()
    } else {
        "transport_error".to_owned()
    }
}

fn unix_now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, UnparsedPublicKey};
    use cccc_contracts::companion::{PushDeviceRegisterRequest, PushPlatform};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    #[test]
    fn es256_jwt_verifies_and_410_purges_invalid_apns_token() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");

        // 1. Generate a real ephemeral EC P-256 PKCS#8 .p8 PEM key.
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .expect("generate p256");
        let verify_pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref())
                .expect("parse pair");
        let p8_pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            STANDARD.encode(pkcs8.as_ref())
        );
        let p8_path = temp.path().join("AuthKey_TEST123456.p8");
        std::fs::write(&p8_path, &p8_pem).expect("write p8");

        // Persist local apns_config.yaml (0600) and register one APNs device.
        let cfg = ApnsConfig {
            key_id: "KEY1234567".into(),
            team_id: "TEAM987654".into(),
            bundle_id: "ai.cccc.ios".into(),
            private_key_path: p8_path,
        };
        crate::fs::write_secret_yaml(&home.root().join("apns_config.yaml"), &cfg)
            .expect("write apns config");
        let store = PushDeviceStore::new(home.clone()).expect("store");
        store
            .register(PushDeviceRegisterRequest {
                platform: PushPlatform::Apns,
                device_token: "deadbeef0123456789".into(),
                device_id: Some("dev_ios".into()),
                sandbox: true,
            })
            .expect("register apns");

        // 2. Start a minimal loopback HTTP server that records the request and returns 410 Gone.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let captured = Arc::new(Mutex::new(String::new()));
        let captured_server = Arc::clone(&captured);
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            sock.set_read_timeout(Some(Duration::from_secs(5)))
                .expect("timeout");
            let mut buf = vec![0u8; 8192];
            let n = sock.read(&mut buf).expect("read");
            *captured_server.lock().expect("lock") =
                String::from_utf8_lossy(&buf[..n]).into_owned();
            let body = r#"{"reason":"Unregistered","timestamp":1735123456}"#;
            let resp = format!(
                "HTTP/1.1 410 Gone\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).expect("write");
        });

        let sender =
            Http2ApnsSender::with_base_url_for_test(format!("http://{addr}")).expect("test sender");

        // Verify JWT signature & caching directly before sending.
        let jwt_first = sender.bearer_jwt(&cfg).expect("jwt 1");
        let jwt_second = sender.bearer_jwt(&cfg).expect("jwt 2");
        assert_eq!(jwt_first, jwt_second, "JWT must be cached within 45 min");

        let parts: Vec<&str> = jwt_first.split('.').collect();
        assert_eq!(parts.len(), 3);
        let header: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).expect("hdr b64"))
                .expect("hdr json");
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).expect("clm b64"))
                .expect("clm json");
        assert_eq!(header["alg"], "ES256");
        assert_eq!(header["kid"], "KEY1234567");
        assert_eq!(claims["iss"], "TEAM987654");
        assert!(claims["iat"].as_u64().is_some());

        let sig_bytes = URL_SAFE_NO_PAD.decode(parts[2]).expect("sig b64");
        let signing_input = format!("{}.{}", parts[0], parts[1]);
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, verify_pair.public_key().as_ref())
            .verify(signing_input.as_bytes(), &sig_bytes)
            .expect("ES256 JWT signature must verify");

        // 3. Dispatch wake: 410 Gone must automatically purge the stale token.
        let report = sender
            .dispatch_wake_all(&home, "12D3KooWHost", NeedsYouKind::WaitingApproval)
            .expect("dispatch");
        server.join().expect("server");

        assert_eq!(report.delivered, 0);
        assert_eq!(report.removed_invalid, 1);
        assert!(
            store.list().expect("list").is_empty(),
            "410 Gone must purge invalid token from PushDeviceStore"
        );

        let raw_req = captured.lock().expect("captured").clone();
        let lower_req = raw_req.to_ascii_lowercase();
        assert!(raw_req.starts_with("POST /3/device/deadbeef0123456789 "));
        assert!(lower_req.contains(&format!(
            "authorization: bearer {}",
            jwt_first.to_ascii_lowercase()
        )));
        assert!(lower_req.contains("apns-topic: ai.cccc.ios"));
        assert!(lower_req.contains("apns-push-type: alert"));
        assert!(lower_req.contains("apns-priority: 10"));

        let body_str = raw_req
            .split_once("\r\n\r\n")
            .map(|(_, b)| b)
            .unwrap_or_default();
        let body_json: Value = serde_json::from_str(body_str).expect("wake json body");
        assert_eq!(body_json.as_object().expect("obj").len(), 3);
        assert_eq!(body_json["aps"]["alert"]["title"], "4C");
        assert_eq!(body_json["aps"]["alert"]["body"], "Approval needed");
        assert_eq!(body_json["aps"]["sound"], "default");
        assert_eq!(body_json["aps"]["content-available"], 1);
        assert_eq!(body_json["aps"]["mutable-content"], 1);
        assert_eq!(body_json["host_id"], "12D3KooWHost");
        assert_eq!(body_json["event_kind"], "waiting_approval");
    }

    #[test]
    fn jwt_cache_invalidates_on_p8_hot_reload_and_apns_403() {
        let temp = tempfile::tempdir().expect("tempdir");
        let make_p8 = || {
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(
                &ECDSA_P256_SHA256_FIXED_SIGNING,
                &SystemRandom::new(),
            )
            .expect("generate p256");
            format!(
                "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
                STANDARD.encode(pkcs8.as_ref())
            )
        };
        let p8_path = temp.path().join("AuthKey_HOT.p8");
        std::fs::write(&p8_path, make_p8()).expect("write p8 v1");

        let cfg = ApnsConfig {
            key_id: "KEYHOT1234".into(),
            team_id: "TEAMHOT123".into(),
            bundle_id: "ai.cccc.ios".into(),
            private_key_path: p8_path.clone(),
        };

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            let mut buf = vec![0u8; 4096];
            let _ = sock.read(&mut buf);
            let body = r#"{"reason":"InvalidProviderToken"}"#;
            let resp = format!(
                "HTTP/1.1 403 Forbidden\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).expect("write");
        });

        let sender =
            Http2ApnsSender::with_base_url_for_test(format!("http://{addr}")).expect("sender");
        let jwt_v1 = sender.bearer_jwt(&cfg).expect("jwt v1");

        // 1. 收到 APNs 403 后必须立刻清掉缓存，下次调用重新签发。
        let target = ApnsDeliveryTarget {
            push_device_id: "push_1".into(),
            device_id: None,
            device_token: "tok_403".into(),
            sandbox: true,
        };
        let envelope = build_apns_wake_envelope("host-1", NeedsYouKind::WaitingApproval);
        let outcome = sender
            .send_target(&cfg, &target, &envelope)
            .expect("send 403");
        server.join().expect("server");
        assert_eq!(
            outcome,
            ApnsSendOutcome::TransientFailure {
                status: Some(403),
                reason: "InvalidProviderToken".into(),
            }
        );
        assert!(
            sender.jwt_cache.lock().expect("lock").is_none(),
            "403 must invalidate cached JWT immediately"
        );

        // 2. 热替换同名 .p8（改变内容长度/mtime）时必须立刻失效重签，而不是继续用旧缓存。
        let jwt_before_reload = sender.bearer_jwt(&cfg).expect("jwt before reload");
        assert!(sender.jwt_cache.lock().expect("lock").is_some());
        std::fs::write(&p8_path, format!("{}\n", make_p8())).expect("write p8 v2");
        let jwt_after_reload = sender.bearer_jwt(&cfg).expect("jwt after reload");
        assert_ne!(jwt_before_reload, jwt_after_reload);
        assert_ne!(jwt_v1, jwt_after_reload);
    }
}
