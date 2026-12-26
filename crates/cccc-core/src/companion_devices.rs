//! Short-lived QR pairing and per-device Ed25519 identity management for
//! companion clients (mobile / PWA).
//!
//! Security properties:
//! - Pairing codes and bearer device tokens are stored only as SHA-256 hashes
//!   in `0600` secret YAML files under `$CCCC_HOME`.
//! - Pairing sessions expire after a short TTL (default 5 min, max 15 min) and
//!   are single-use.
//! - Every device proves possession of its Ed25519 private key during pairing.
//! - Revocation clears the device's token hash, sets `revoked_at`, and takes
//!   effect immediately on the next request without an in-memory allowlist.

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine;
use cccc_contracts::companion::{
    DeviceScope, PairedDeviceView, PairingExchangeRequest, PairingExchangeResponse,
    PairingSessionCreateRequest, PairingSessionResponse, pairing_signing_material,
    request_signing_material,
};
use cccc_contracts::utc_now;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use uuid::Uuid;

use crate::HomeLayout;
use crate::fs::{read_yaml, with_exclusive_lock, write_secret_yaml};
use crate::instance_identity::InstanceIdentity;

const DEFAULT_PAIRING_TTL_SECONDS: u64 = 300;
const MIN_PAIRING_TTL_SECONDS: u64 = 30;
const MAX_PAIRING_TTL_SECONDS: u64 = 900;
const MAX_SIGNATURE_SKEW_SECONDS: i64 = 300;
const MAX_LABEL_CHARS: usize = 120;
const MAX_PAIRING_FAILED_ATTEMPTS: u32 = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredPairingSession {
    pairing_id: String,
    code_hash: String,
    label: String,
    scopes: Vec<DeviceScope>,
    #[serde(default)]
    allowed_groups: Vec<String>,
    created_at: String,
    expires_at: String,
    #[serde(default)]
    failed_attempts: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PairingSessionsDoc {
    #[serde(default)]
    sessions: BTreeMap<String, StoredPairingSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredDevice {
    device_id: String,
    device_name: String,
    public_key: String,
    token_hash: String,
    scopes: Vec<DeviceScope>,
    #[serde(default)]
    allowed_groups: Vec<String>,
    paired_at: String,
    #[serde(default)]
    last_seen_at: Option<String>,
    #[serde(default)]
    revoked_at: Option<String>,
}

impl StoredDevice {
    fn is_active(&self) -> bool {
        self.revoked_at.is_none()
    }

    fn to_view(&self) -> PairedDeviceView {
        PairedDeviceView {
            device_id: self.device_id.clone(),
            device_name: self.device_name.clone(),
            public_key: self.public_key.clone(),
            scopes: self.scopes.clone(),
            allowed_groups: self.allowed_groups.clone(),
            paired_at: self.paired_at.clone(),
            last_seen_at: self.last_seen_at.clone(),
            revoked_at: self.revoked_at.clone(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct DevicesDoc {
    #[serde(default)]
    devices: BTreeMap<String, StoredDevice>,
}

/// Authenticated companion device context attached to an incoming request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedDevice {
    pub device_id: String,
    pub device_name: String,
    pub scopes: Vec<DeviceScope>,
    pub allowed_groups: Vec<String>,
}

impl AuthenticatedDevice {
    #[must_use]
    pub fn has_scope(&self, scope: DeviceScope) -> bool {
        self.scopes.contains(&scope)
    }
}

#[derive(Debug, Clone)]
pub struct CompanionDeviceStore {
    home: HomeLayout,
}

impl CompanionDeviceStore {
    pub fn new(home: HomeLayout) -> io::Result<Self> {
        home.initialize().map_err(io::Error::other)?;
        Ok(Self { home })
    }

    /// Creates a short-lived, single-use QR pairing session.
    pub fn create_pairing_session(
        &self,
        request: PairingSessionCreateRequest,
    ) -> io::Result<PairingSessionResponse> {
        let identity = InstanceIdentity::load_or_create(&self.home)?;
        let ttl = request
            .ttl_seconds
            .unwrap_or(DEFAULT_PAIRING_TTL_SECONDS)
            .clamp(MIN_PAIRING_TTL_SECONDS, MAX_PAIRING_TTL_SECONDS);
        let scopes = normalize_scopes(request.scopes);
        let allowed_groups = normalize_groups(request.allowed_groups);
        let label = sanitize_label(&request.label, "Companion device");
        let base_url = normalize_base_url(request.base_url.as_deref())?;
        let pairing_id = format!("pair_{}", Uuid::new_v4().simple());
        let pairing_code = random_hex(16);
        let now = Utc::now();
        let created_at = now.to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
        let expires_at = (now + Duration::seconds(ttl as i64))
            .to_rfc3339_opts(chrono::SecondsFormat::Micros, true);

        let entry = StoredPairingSession {
            pairing_id: pairing_id.clone(),
            code_hash: sha256_hex(&pairing_code),
            label: label.clone(),
            scopes: scopes.clone(),
            allowed_groups: allowed_groups.clone(),
            created_at,
            expires_at: expires_at.clone(),
            failed_attempts: 0,
        };

        self.mutate_sessions(|doc| {
            // Generating a new pairing code immediately invalidates any prior
            // unconsumed pairing session so refreshed QR codes cannot coexist.
            doc.sessions.clear();
            doc.sessions.insert(pairing_id.clone(), entry);
            Ok(())
        })?;

        let relay_cfg = crate::relay_config::RelayConfig::load(&self.home).unwrap_or_default();
        let (relay_url, host_e2ee_public_key, relay_reachable) = if relay_cfg.is_active() {
            let url = relay_cfg.http_base_url();
            let e2ee_pk = crate::relay_config::RelayE2eeIdentity::load_or_create(&self.home)
                .ok()
                .map(|id| id.public_key_b64());
            let reachable = url.is_some();
            (url, e2ee_pk, reachable)
        } else {
            (None, None, false)
        };

        let mut qr_map = serde_json::json!({
            "v": 1,
            "host_id": identity.peer_id,
            "host_public_key": identity.public_key_b64,
            "pairing_id": pairing_id,
            "pairing_code": pairing_code,
            "expires_at": expires_at,
        });
        if let Some(ref url) = base_url
            && let Some(obj) = qr_map.as_object_mut()
        {
            obj.insert("base_url".into(), serde_json::Value::String(url.clone()));
        }
        if let Some(ref r_url) = relay_url
            && let Some(obj) = qr_map.as_object_mut()
        {
            obj.insert("relay_url".into(), serde_json::Value::String(r_url.clone()));
        }
        if let Some(ref e2ee_pk) = host_e2ee_public_key
            && let Some(obj) = qr_map.as_object_mut()
        {
            obj.insert(
                "host_e2ee_public_key".into(),
                serde_json::Value::String(e2ee_pk.clone()),
            );
        }
        let qr_payload = qr_map.to_string();

        let lan_reachable = base_url.as_deref().is_none_or(|url| {
            url::Url::parse(url)
                .map(|parsed| !crate::local_network::is_loopback_url(&parsed))
                .unwrap_or(true)
        });

        Ok(PairingSessionResponse {
            pairing_id,
            pairing_code,
            host_id: identity.peer_id,
            host_public_key: identity.public_key_b64,
            label,
            scopes,
            allowed_groups,
            expires_at,
            base_url,
            lan_reachable,
            relay_url,
            host_e2ee_public_key,
            relay_reachable,
            qr_payload,
        })
    }

    /// Immediately invalidates every outstanding pairing session under the
    /// exclusive session lock and returns how many unexpired sessions were revoked.
    pub fn revoke_all_pairing_sessions(&self) -> io::Result<usize> {
        let now = Utc::now();
        self.mutate_sessions(|doc| {
            prune_expired_sessions(doc, now);
            let revoked = doc.sessions.len();
            doc.sessions.clear();
            Ok(revoked)
        })
    }

    /// Consumes a valid QR pairing session after verifying the device's Ed25519
    /// public key and signature, minting a per-device bearer token once.
    pub fn exchange_pairing(
        &self,
        request: PairingExchangeRequest,
    ) -> io::Result<PairingExchangeResponse> {
        let pairing_id = request.pairing_id.trim();
        let pairing_code = request.pairing_code.trim();
        let public_key_b64 = request.public_key.trim();
        let signature_b64 = request.signature.trim();
        if pairing_id.is_empty() || pairing_code.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "pairing_id and pairing_code are required",
            ));
        }

        let public_key = decode_ed25519_public_key(public_key_b64)?;
        let identity = InstanceIdentity::load_or_create(&self.home)?;
        let material = pairing_signing_material(pairing_id, pairing_code, &identity.peer_id);
        if !verify_ed25519(&public_key, signature_b64, &material) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "invalid device Ed25519 pairing signature",
            ));
        }

        enum SessionOutcome {
            Consumed(StoredPairingSession),
            InvalidCode { exhausted: bool },
        }

        let now = Utc::now();
        let outcome = self.mutate_sessions(|doc| {
            prune_expired_sessions(doc, now);
            let Some(existing) = doc.sessions.get_mut(pairing_id) else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "pairing session is missing, expired, or already used",
                ));
            };
            if !constant_time_eq(&existing.code_hash, &sha256_hex(pairing_code)) {
                existing.failed_attempts = existing.failed_attempts.saturating_add(1);
                let exhausted = existing.failed_attempts >= MAX_PAIRING_FAILED_ATTEMPTS;
                if exhausted {
                    doc.sessions.remove(pairing_id);
                }
                // Return Ok so the updated failed_attempts / removal is persisted atomically.
                return Ok(SessionOutcome::InvalidCode { exhausted });
            }
            // Single-use: remove immediately upon verified match.
            let consumed = doc.sessions.remove(pairing_id).ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "pairing session already consumed")
            })?;
            Ok(SessionOutcome::Consumed(consumed))
        })?;
        let session = match outcome {
            SessionOutcome::Consumed(session) => session,
            SessionOutcome::InvalidCode { exhausted: true } => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "pairing session invalidated after too many failed attempts",
                ));
            }
            SessionOutcome::InvalidCode { exhausted: false } => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "invalid pairing code",
                ));
            }
        };

        let device_name = sanitize_label(&request.device_name, &session.label);
        let device_id = format!("dev_{}", Uuid::new_v4().simple());
        let issue_token = request.issue_device_token.unwrap_or(true);
        let (device_token, token_hash) = if issue_token {
            let token = format!("dev_{}", random_hex(32));
            let hash = sha256_hex(&token);
            (token, hash)
        } else {
            (String::new(), String::new())
        };
        let now_str = utc_now();

        let stored = StoredDevice {
            device_id: device_id.clone(),
            device_name,
            public_key: public_key_b64.to_owned(),
            token_hash,
            scopes: session.scopes,
            allowed_groups: session.allowed_groups,
            paired_at: now_str,
            last_seen_at: None,
            revoked_at: None,
        };
        let view = stored.to_view();

        self.mutate_devices(|doc| {
            doc.devices.insert(device_id, stored);
            Ok(())
        })?;

        Ok(PairingExchangeResponse {
            host_id: identity.peer_id,
            device: view,
            device_token,
        })
    }

    pub fn list(&self) -> io::Result<Vec<PairedDeviceView>> {
        let mut items: Vec<_> = self
            .load_devices()?
            .devices
            .values()
            .map(StoredDevice::to_view)
            .collect();
        items.sort_by(|left, right| right.paired_at.cmp(&left.paired_at));
        Ok(items)
    }

    /// Revokes a paired device immediately and clears its stored token hash.
    /// Returns `Ok(None)` when no device matches `device_id`.
    pub fn revoke(&self, device_id: &str) -> io::Result<Option<PairedDeviceView>> {
        let device_id = device_id.trim();
        if device_id.is_empty() {
            return Ok(None);
        }
        self.mutate_devices(|doc| {
            let Some(entry) = doc.devices.get_mut(device_id) else {
                return Ok(None);
            };
            if entry.revoked_at.is_none() {
                entry.revoked_at = Some(utc_now());
            }
            entry.token_hash.clear();
            Ok(Some(entry.to_view()))
        })
    }

    /// Looks up an active device by its bearer `dev_...` token (live disk read
    /// so revocation takes effect immediately).
    pub fn authenticate_token(&self, raw_token: &str) -> io::Result<Option<AuthenticatedDevice>> {
        let token = raw_token.trim();
        if !token.starts_with("dev_") || token.len() < 12 {
            return Ok(None);
        }
        let target_hash = sha256_hex(token);
        let doc = self.load_devices()?;
        let found = doc.devices.values().find(|device| {
            device.is_active()
                && !device.token_hash.is_empty()
                && constant_time_eq(&device.token_hash, &target_hash)
        });
        Ok(found.map(to_authenticated))
    }

    /// Verifies a per-request Ed25519 signature against the stored active device
    /// public key and a bounded replay window (±300s).
    pub fn authenticate_signed_request(
        &self,
        device_id: &str,
        timestamp: i64,
        signature_b64: &str,
        method: &str,
        path_and_query: &str,
    ) -> io::Result<Option<AuthenticatedDevice>> {
        let device_id = device_id.trim();
        if device_id.is_empty() || signature_b64.trim().is_empty() {
            return Ok(None);
        }
        let now = Utc::now().timestamp();
        if (now - timestamp).abs() > MAX_SIGNATURE_SKEW_SECONDS {
            return Ok(None);
        }
        let doc = self.load_devices()?;
        let Some(device) = doc.devices.get(device_id) else {
            return Ok(None);
        };
        if !device.is_active() {
            return Ok(None);
        }
        let Ok(public_key) = decode_ed25519_public_key(&device.public_key) else {
            return Ok(None);
        };
        let material = request_signing_material(method, path_and_query, timestamp);
        if !verify_ed25519(&public_key, signature_b64.trim(), &material) {
            return Ok(None);
        }
        Ok(Some(to_authenticated(device)))
    }

    pub fn devices_path(&self) -> PathBuf {
        self.home.root().join("companion_devices.yaml")
    }

    pub fn sessions_path(&self) -> PathBuf {
        self.home.root().join("companion_pairing_sessions.yaml")
    }

    fn load_devices(&self) -> io::Result<DevicesDoc> {
        let path = self.devices_path();
        if !path.exists() {
            return Ok(DevicesDoc::default());
        }
        read_yaml(&path)
    }

    fn mutate_devices<T>(
        &self,
        edit: impl FnOnce(&mut DevicesDoc) -> io::Result<T>,
    ) -> io::Result<T> {
        let path = self.devices_path();
        let lock = self.home.root().join("companion_devices.lock");
        with_exclusive_lock(&lock, || {
            let mut doc = if path.exists() {
                read_yaml(&path)?
            } else {
                DevicesDoc::default()
            };
            let outcome = edit(&mut doc)?;
            write_secret_yaml(&path, &doc)?;
            Ok(outcome)
        })
    }

    fn mutate_sessions<T>(
        &self,
        edit: impl FnOnce(&mut PairingSessionsDoc) -> io::Result<T>,
    ) -> io::Result<T> {
        let path = self.sessions_path();
        let lock = self.home.root().join("companion_pairing_sessions.lock");
        with_exclusive_lock(&lock, || {
            let mut doc = if path.exists() {
                read_yaml(&path)?
            } else {
                PairingSessionsDoc::default()
            };
            let outcome = edit(&mut doc)?;
            write_secret_yaml(&path, &doc)?;
            Ok(outcome)
        })
    }
}

fn to_authenticated(device: &StoredDevice) -> AuthenticatedDevice {
    AuthenticatedDevice {
        device_id: device.device_id.clone(),
        device_name: device.device_name.clone(),
        scopes: device.scopes.clone(),
        allowed_groups: device.allowed_groups.clone(),
    }
}

fn prune_expired_sessions(doc: &mut PairingSessionsDoc, now: DateTime<Utc>) {
    doc.sessions.retain(|_, session| {
        DateTime::parse_from_rfc3339(&session.expires_at)
            .map(|ts| ts.with_timezone(&Utc) > now)
            .unwrap_or(false)
    });
}

fn normalize_scopes(scopes: Vec<DeviceScope>) -> Vec<DeviceScope> {
    if scopes.is_empty() {
        return DeviceScope::all().to_vec();
    }
    let set: BTreeSet<_> = scopes.into_iter().collect();
    set.into_iter().collect()
}

fn normalize_groups(groups: Vec<String>) -> Vec<String> {
    let mut set = BTreeSet::new();
    for group in groups {
        let trimmed = group.trim();
        if !trimmed.is_empty() {
            set.insert(trimmed.to_owned());
        }
    }
    set.into_iter().collect()
}

fn sanitize_label(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    let chosen = if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    };
    chosen.chars().take(MAX_LABEL_CHARS).collect()
}

fn normalize_base_url(raw: Option<&str>) -> io::Result<Option<String>> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(None);
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://"))
        || trimmed
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "base_url must start with http:// or https://",
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

fn decode_ed25519_public_key(public_key_b64: &str) -> io::Result<Vec<u8>> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(public_key_b64)
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "device public_key must be valid base64",
            )
        })?;
    if raw.len() != 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "device public_key must be a 32-byte Ed25519 key",
        ));
    }
    Ok(raw)
}

fn verify_ed25519(public_key: &[u8], signature_b64: &str, material: &[u8]) -> bool {
    let Ok(signature) = base64::engine::general_purpose::STANDARD.decode(signature_b64) else {
        return false;
    };
    if signature.len() != 64 {
        return false;
    }
    UnparsedPublicKey::new(&ED25519, public_key)
        .verify(material, &signature)
        .is_ok()
}

fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn random_hex(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    SystemRandom::new()
        .fill(&mut buf)
        .expect("system random source unavailable");
    let mut out = String::with_capacity(num_bytes * 2);
    for byte in buf {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    let a = left.as_bytes();
    let b = right.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn ed25519_pairing_auth_and_immediate_revocation_work_with_0600_storage() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = CompanionDeviceStore::new(home).expect("store");

        let session = store
            .create_pairing_session(PairingSessionCreateRequest {
                label: "iPhone".into(),
                scopes: vec![DeviceScope::Read, DeviceScope::Reply],
                allowed_groups: vec!["g_demo".into()],
                ttl_seconds: Some(120),
                base_url: None,
            })
            .expect("create session");

        let mut seed = [0u8; 32];
        SystemRandom::new().fill(&mut seed).expect("seed");
        let keypair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("keypair");
        let pub_b64 = base64::engine::general_purpose::STANDARD.encode(keypair.public_key());
        let material =
            pairing_signing_material(&session.pairing_id, &session.pairing_code, &session.host_id);
        let sig_b64 = base64::engine::general_purpose::STANDARD.encode(keypair.sign(&material));

        let paired = store
            .exchange_pairing(PairingExchangeRequest {
                pairing_id: session.pairing_id.clone(),
                pairing_code: session.pairing_code.clone(),
                device_name: "My iPhone".into(),
                public_key: pub_b64,
                signature: sig_b64.clone(),
                issue_device_token: None,
            })
            .expect("exchange");

        // Single-use: second exchange with the same pairing session must fail.
        assert!(
            store
                .exchange_pairing(PairingExchangeRequest {
                    pairing_id: session.pairing_id,
                    pairing_code: session.pairing_code,
                    device_name: "Replay".into(),
                    public_key: paired.device.public_key.clone(),
                    signature: sig_b64,
                    issue_device_token: None,
                })
                .is_err()
        );

        // Storage files must have 0600 permissions on Unix and never store raw device token.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [store.devices_path(), store.sessions_path()] {
                let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "secret file {} must be 0600", path.display());
            }
        }
        let persisted = std::fs::read_to_string(store.devices_path()).expect("read devices");
        assert!(!persisted.contains(&paired.device_token));

        // Both bearer token and Ed25519 per-request signature authenticate while active.
        let by_token = store
            .authenticate_token(&paired.device_token)
            .expect("auth token")
            .expect("active token");
        assert_eq!(by_token.device_id, paired.device.device_id);
        assert!(by_token.has_scope(DeviceScope::Read));
        assert!(by_token.has_scope(DeviceScope::Reply));
        assert!(!by_token.has_scope(DeviceScope::Approve));

        let ts = Utc::now().timestamp();
        let req_material = request_signing_material("GET", "/api/v1/needs-you", ts);
        let req_sig = base64::engine::general_purpose::STANDARD.encode(keypair.sign(&req_material));
        let by_sig = store
            .authenticate_signed_request(
                &paired.device.device_id,
                ts,
                &req_sig,
                "GET",
                "/api/v1/needs-you",
            )
            .expect("auth sig")
            .expect("active sig");
        assert_eq!(by_sig.device_id, paired.device.device_id);

        // Revocation takes effect immediately on both authentication paths.
        let revoked = store
            .revoke(&paired.device.device_id)
            .expect("revoke")
            .expect("revoked device");
        assert!(revoked.revoked_at.is_some());
        assert!(
            store
                .authenticate_token(&paired.device_token)
                .expect("post-revoke token")
                .is_none()
        );
        assert!(
            store
                .authenticate_signed_request(
                    &paired.device.device_id,
                    ts,
                    &req_sig,
                    "GET",
                    "/api/v1/needs-you",
                )
                .expect("post-revoke sig")
                .is_none()
        );

        // Signature-only pairing (issue_device_token = Some(false)) mints no bearer token.
        let sig_only_session = store
            .create_pairing_session(PairingSessionCreateRequest::default())
            .expect("sig-only session");
        let sig_only_mat = pairing_signing_material(
            &sig_only_session.pairing_id,
            &sig_only_session.pairing_code,
            &sig_only_session.host_id,
        );
        let sig_only_sig =
            base64::engine::general_purpose::STANDARD.encode(keypair.sign(&sig_only_mat));
        let sig_only = store
            .exchange_pairing(PairingExchangeRequest {
                pairing_id: sig_only_session.pairing_id,
                pairing_code: sig_only_session.pairing_code,
                device_name: "Signature Only".into(),
                public_key: paired.device.public_key,
                signature: sig_only_sig,
                issue_device_token: Some(false),
            })
            .expect("sig-only exchange");
        assert!(sig_only.device_token.is_empty());
        assert!(
            store
                .authenticate_signed_request(
                    &sig_only.device.device_id,
                    ts,
                    &req_sig,
                    "GET",
                    "/api/v1/needs-you",
                )
                .expect("sig-only auth")
                .is_some()
        );

        // P2-1: Pairing session is invalidated after MAX_PAIRING_FAILED_ATTEMPTS wrong codes.
        let brute_session = store
            .create_pairing_session(PairingSessionCreateRequest::default())
            .expect("brute session");
        let wrong_code = "00000000000000000000000000000000";
        let wrong_mat = pairing_signing_material(
            &brute_session.pairing_id,
            wrong_code,
            &brute_session.host_id,
        );
        let wrong_sig = base64::engine::general_purpose::STANDARD.encode(keypair.sign(&wrong_mat));
        let pk = base64::engine::general_purpose::STANDARD.encode(keypair.public_key().as_ref());
        for _ in 0..MAX_PAIRING_FAILED_ATTEMPTS {
            let err = store
                .exchange_pairing(PairingExchangeRequest {
                    pairing_id: brute_session.pairing_id.clone(),
                    pairing_code: wrong_code.into(),
                    device_name: "Attacker".into(),
                    public_key: pk.clone(),
                    signature: wrong_sig.clone(),
                    issue_device_token: Some(false),
                })
                .expect_err("wrong code must fail");
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        }
        // Session is now deleted: even the real pairing code is rejected with NotFound.
        let real_mat = pairing_signing_material(
            &brute_session.pairing_id,
            &brute_session.pairing_code,
            &brute_session.host_id,
        );
        let real_sig = base64::engine::general_purpose::STANDARD.encode(keypair.sign(&real_mat));
        let err = store
            .exchange_pairing(PairingExchangeRequest {
                pairing_id: brute_session.pairing_id,
                pairing_code: brute_session.pairing_code,
                device_name: "Late Legit".into(),
                public_key: pk,
                signature: real_sig,
                issue_device_token: Some(false),
            })
            .expect_err("exhausted session must be removed");
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn creating_new_pairing_invalidates_previous_and_manual_revoke_clears_all() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = CompanionDeviceStore::new(home).expect("store");
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("pkcs8");
        let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
        let pk = base64::engine::general_purpose::STANDARD.encode(keypair.public_key().as_ref());

        let first = store
            .create_pairing_session(PairingSessionCreateRequest::default())
            .expect("first pairing");
        let second = store
            .create_pairing_session(PairingSessionCreateRequest::default())
            .expect("second pairing");
        assert_ne!(first.pairing_id, second.pairing_id);

        // First pairing session must already be invalidated by creating the second.
        let first_mat =
            pairing_signing_material(&first.pairing_id, &first.pairing_code, &first.host_id);
        let first_sig = base64::engine::general_purpose::STANDARD.encode(keypair.sign(&first_mat));
        let err = store
            .exchange_pairing(PairingExchangeRequest {
                pairing_id: first.pairing_id,
                pairing_code: first.pairing_code,
                device_name: "Old Phone".into(),
                public_key: pk.clone(),
                signature: first_sig,
                issue_device_token: Some(false),
            })
            .expect_err("refreshed pairing must invalidate previous session");
        assert_eq!(err.kind(), io::ErrorKind::NotFound);

        // Manual revoke clears the remaining active pairing session and reports count.
        assert_eq!(
            store.revoke_all_pairing_sessions().expect("revoke first"),
            1
        );
        assert_eq!(
            store.revoke_all_pairing_sessions().expect("revoke empty"),
            0
        );

        let second_mat =
            pairing_signing_material(&second.pairing_id, &second.pairing_code, &second.host_id);
        let second_sig =
            base64::engine::general_purpose::STANDARD.encode(keypair.sign(&second_mat));
        let err = store
            .exchange_pairing(PairingExchangeRequest {
                pairing_id: second.pairing_id,
                pairing_code: second.pairing_code,
                device_name: "Revoked Phone".into(),
                public_key: pk,
                signature: second_sig,
                issue_device_token: Some(false),
            })
            .expect_err("manually revoked pairing must fail");
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
