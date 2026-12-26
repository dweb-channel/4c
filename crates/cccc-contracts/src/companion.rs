use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::needs_you::NeedsYouKind;

/// Least-privilege capability scopes granted to a paired companion device.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DeviceScope {
    Read,
    Reply,
    Approve,
}

impl DeviceScope {
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[Self::Read, Self::Reply, Self::Approve]
    }
}

/// Request to create a short-lived QR pairing session (admin-only).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairingSessionCreateRequest {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub scopes: Vec<DeviceScope>,
    #[serde(default)]
    pub allowed_groups: Vec<String>,
    #[serde(default)]
    pub ttl_seconds: Option<u64>,
    #[serde(default)]
    pub base_url: Option<String>,
}

/// Short-lived pairing session emitted for QR rendering on the host UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairingSessionResponse {
    pub pairing_id: String,
    pub pairing_code: String,
    pub host_id: String,
    pub host_public_key: String,
    pub label: String,
    pub scopes: Vec<DeviceScope>,
    pub allowed_groups: Vec<String>,
    pub expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// False when the Web server is bound only to loopback (e.g. `127.0.0.1`)
    /// and no external/tunnel `base_url` was supplied, so the UI warns the user
    /// instead of rendering an unreachable LAN QR code.
    #[serde(default = "default_true")]
    pub lan_reachable: bool,
    /// Optional self-hosted blind relay HTTP(S) base URL when relay mode is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    /// Base64-encoded 32-byte X25519 public key used for E2EE relay envelopes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_e2ee_public_key: Option<String>,
    /// True when the host has an enabled blind relay endpoint usable remotely.
    #[serde(default)]
    pub relay_reachable: bool,
    pub qr_payload: String,
}

const fn default_true() -> bool {
    true
}

/// Pairing redemption request proving ownership of the device's Ed25519 keypair.
///
/// The client signs `cccc-pair-v1:{pairing_id}:{pairing_code}:{host_id}` using
/// its Ed25519 private key and supplies the base64-encoded 32-byte public key
/// and 64-byte signature.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairingExchangeRequest {
    pub pairing_id: String,
    pub pairing_code: String,
    pub device_name: String,
    pub public_key: String,
    pub signature: String,
    /// Set to `Some(false)` for signature-only clients that do not want a
    /// bearer `dev_...` token minted or hashed on the host.
    #[serde(default)]
    pub issue_device_token: Option<bool>,
}

/// Non-sensitive metadata describing a paired companion device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairedDeviceView {
    pub device_id: String,
    pub device_name: String,
    pub public_key: String,
    pub scopes: Vec<DeviceScope>,
    pub allowed_groups: Vec<String>,
    pub paired_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
}

/// Result returned once on successful pairing completion.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairingExchangeResponse {
    pub host_id: String,
    pub device: PairedDeviceView,
    /// Per-device bearer credential (`dev_...`), returned once at pairing time.
    /// The host stores only its SHA-256 hash.
    pub device_token: String,
}

/// Native mobile or browser push transport target.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PushPlatform {
    Apns,
    Fcm,
    WebPush,
}

/// Request to register a wake-only push token for the caller's device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PushDeviceRegisterRequest {
    pub platform: PushPlatform,
    pub device_token: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub sandbox: bool,
}

/// Desensitized view of a registered wake-only push target (never echoes the raw token).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PushDeviceView {
    pub push_device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    pub platform: PushPlatform,
    pub sandbox: bool,
    pub registered_at: String,
    pub updated_at: String,
}

/// Event kind carried in a wake-only push notification.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PushWakeEventKind {
    WaitingReply,
    WaitingApproval,
    MemberError,
    DoneUnread,
}

impl From<NeedsYouKind> for PushWakeEventKind {
    fn from(kind: NeedsYouKind) -> Self {
        match kind {
            NeedsYouKind::WaitingReply => Self::WaitingReply,
            NeedsYouKind::WaitingApproval => Self::WaitingApproval,
            NeedsYouKind::MemberError => Self::MemberError,
            NeedsYouKind::DoneUnread => Self::DoneUnread,
        }
    }
}

/// Strict wake-only push payload.
///
/// By construction, this struct carries ONLY `host_id` and `event_kind` —
/// zero message body, zero group title, zero actor name — so third-party push
/// relays (APNs/FCM) never observe conversation content.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PushWakePayload {
    pub host_id: String,
    pub event_kind: PushWakeEventKind,
}

impl PushWakePayload {
    #[must_use]
    pub fn from_needs_you(host_id: impl Into<String>, kind: NeedsYouKind) -> Self {
        Self {
            host_id: host_id.into(),
            event_kind: kind.into(),
        }
    }
}

/// Receipt envelope returned for offline-idempotent approval/reply operations.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IdempotentActionReceipt {
    pub idempotency_key: String,
    pub action: String,
    pub replayed: bool,
    pub receipt: Value,
    pub recorded_at: String,
}

/// Canonical signing payload for QR pairing key-ownership proof.
#[must_use]
pub fn pairing_signing_material(pairing_id: &str, pairing_code: &str, host_id: &str) -> Vec<u8> {
    format!("cccc-pair-v1:{pairing_id}:{pairing_code}:{host_id}").into_bytes()
}

/// Canonical signing payload for per-request Ed25519 device authentication.
#[must_use]
pub fn request_signing_material(method: &str, path_and_query: &str, timestamp: i64) -> Vec<u8> {
    format!(
        "cccc-req-v1\n{}\n{}\n{}",
        method.trim().to_ascii_uppercase(),
        path_and_query.trim(),
        timestamp
    )
    .into_bytes()
}
