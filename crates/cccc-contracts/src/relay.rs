//! Blind relay & X25519/AES-256-GCM end-to-end encryption wire contracts.
//!
//! Security guarantee:
//! - The relay server only ever sees `RelayEnvelope` routing metadata
//!   (`v`, `host_id`, `request_id`, `ephemeral_public_key`, `nonce`, `ciphertext`)
//!   and optional body-less wake events (`host_id`, `event_kind`).
//! - HTTP method, path, query, headers (including companion signatures/tokens),
//!   and request/response bodies are encrypted end-to-end between client and host.

use serde::{Deserialize, Serialize};

pub const RELAY_PROTOCOL_VERSION: u8 = 1;
pub const MAX_RELAY_ENVELOPE_BYTES: usize = 4 * 1024 * 1024;
/// Raw HTTP body limit (2 MiB): after inner `body_b64` + outer `ciphertext`
/// base64 expansion (~1.78x) and JSON envelope framing, the wire frame stays
/// safely under `MAX_RELAY_ENVELOPE_BYTES` (4 MiB).
pub const MAX_RELAY_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Encrypted envelope blindly forwarded between companion clients and a host.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelayEnvelope {
    pub v: u8,
    pub host_id: String,
    pub request_id: String,
    /// Base64-encoded 32-byte ephemeral X25519 public key for forward secrecy.
    pub ephemeral_public_key: String,
    /// Base64-encoded 12-byte random AES-256-GCM nonce.
    pub nonce: String,
    /// Base64-encoded AES-256-GCM ciphertext (with 16-byte authentication tag).
    pub ciphertext: String,
}

/// Single HTTP header pair carried inside an encrypted relay payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelayHttpHeader {
    pub name: String,
    pub value: String,
}

/// Plaintext HTTP request payload before E2EE encryption (never visible to relay).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelayHttpRequestPayload {
    pub method: String,
    pub path_and_query: String,
    #[serde(default)]
    pub headers: Vec<RelayHttpHeader>,
    #[serde(default)]
    pub body_b64: String,
}

/// Plaintext HTTP response payload before E2EE encryption (never visible to relay).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelayHttpResponsePayload {
    pub status: u16,
    #[serde(default)]
    pub headers: Vec<RelayHttpHeader>,
    #[serde(default)]
    pub body_b64: String,
}

/// WebSocket wire messages exchanged between a CCCC Host and `cccc relay serve`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RelayWireMessage {
    /// First frame sent by host proving ownership of `host_id` via Ed25519.
    HostHello {
        host_id: String,
        host_public_key: String,
        timestamp: i64,
        signature: String,
    },
    /// Confirmation returned by relay once `HostHello` verifies.
    HostWelcome {
        host_id: String,
        server_time: i64,
    },
    /// Encrypted RPC request forwarded from a client to the host.
    RpcRequest {
        envelope: RelayEnvelope,
    },
    /// Encrypted RPC response returned from the host to the waiting client.
    RpcResponse {
        envelope: RelayEnvelope,
    },
    /// Transport/decryption error returned when an encrypted response cannot be produced.
    RpcError {
        request_id: String,
        status: u16,
        code: String,
        message: String,
    },
    /// Body-less wake signal broadcast over the relay SSE stream for `host_id`.
    Wake {
        host_id: String,
        event_kind: String,
    },
    /// Optional E2EE event envelope forwarded over the relay SSE stream.
    EncryptedEvent {
        envelope: RelayEnvelope,
    },
    Ping {
        ts: i64,
    },
    Pong {
        ts: i64,
    },
}

/// Desensitized host relay configuration view returned by `GET/PUT /api/v1/relay/settings`.
/// Never echoes the raw `auth_token` back to HTTP callers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelaySettingsView {
    pub enabled: bool,
    pub relay_url: String,
    pub e2ee_enabled: bool,
    pub host_e2ee_public_key: String,
    pub e2ee_fingerprint: String,
    pub auth_token_configured: bool,
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// Admin update payload for `PUT /api/v1/relay/settings`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelaySettingsUpdateRequest {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub relay_url: Option<String>,
    #[serde(default)]
    pub auth_token: Option<String>,
    #[serde(default)]
    pub clear_auth_token: Option<bool>,
    #[serde(default)]
    pub e2ee_enabled: Option<bool>,
}

/// Canonical Ed25519 signing material for `RelayWireMessage::HostHello`.
#[must_use]
pub fn relay_host_hello_signing_material(host_id: &str, timestamp: i64) -> Vec<u8> {
    format!("cccc-relay-host-v1:{host_id}:{timestamp}").into_bytes()
}
