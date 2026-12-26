//! Pure-Rust X25519 + AES-256-GCM end-to-end encryption primitives shared by
//! host (`cccc-core` / `cccc-web`) and companion clients (`cccc-client-core`).
//!
//! Zero C dependencies so iOS and Android NDK cross-compilation stays frictionless.
//!
//! Forward-secrecy protocol (v1):
//! 1. Request (`client -> host`):
//!    - Client generates an ephemeral X25519 keypair `(c_eph_sk, c_eph_pk)`.
//!    - Shared secret `ss_req = X25519(c_eph_sk, host_pk)`.
//!    - Key `k_req = SHA256("cccc-relay-req-v1" || len(host_id) || host_id
//!                          || len(request_id) || request_id || c_eph_pk || host_pk || ss_req)`.
//!    - Encrypts JSON `RelayHttpRequestPayload` with AES-256-GCM, random 96-bit
//!      nonce, and AAD `"cccc-relay-req-v1:1:{host_id}:{request_id}:{c_eph_pk_b64}"`.
//! 2. Response (`host -> client`, Noise-style dual-DH `ee + se`):
//!    - Host generates a fresh ephemeral X25519 keypair `(h_eph_sk, h_eph_pk)`.
//!    - Ephemeral DH `ss_eph = X25519(h_eph_sk, c_eph_pk)` (forward secrecy).
//!    - Authenticated DH `ss_auth = X25519(host_sk, c_eph_pk)` (proves host
//!      possession of `host_sk`; a blind relay cannot forge responses).
//!    - Key `k_resp = SHA256("cccc-relay-resp-v2" || len(host_id) || host_id
//!                           || len(request_id) || request_id || h_eph_pk || c_eph_pk
//!                           || host_pk || ss_eph || ss_auth)`.
//!    - Encrypts JSON `RelayHttpResponsePayload` with AES-256-GCM, random 96-bit
//!      nonce, and AAD `"cccc-relay-resp-v2:1:{host_id}:{request_id}:{h_eph_pk_b64}"`.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rand::RngCore;
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use thiserror::Error;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::relay::{
    RELAY_PROTOCOL_VERSION, RelayEnvelope, RelayHttpRequestPayload, RelayHttpResponsePayload,
};

const REQUEST_DOMAIN: &str = "cccc-relay-req-v1";
const RESPONSE_DOMAIN: &str = "cccc-relay-resp-v2";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RelayCryptoError {
    #[error("unsupported relay protocol version: {0}")]
    UnsupportedVersion(u8),
    #[error("invalid X25519 key encoding or length")]
    InvalidKey,
    #[error("invalid AES-GCM nonce encoding or length")]
    InvalidNonce,
    #[error("invalid base64 or JSON relay payload")]
    InvalidPayload,
    #[error("relay envelope metadata mismatch")]
    MetadataMismatch,
    #[error("relay E2EE encryption failed")]
    EncryptFailed,
    #[error("relay E2EE decryption or authentication failed")]
    DecryptFailed,
}

/// Generates a fresh 32-byte X25519 secret key from OS randomness.
#[must_use]
pub fn generate_x25519_secret_key() -> [u8; 32] {
    StaticSecret::random_from_rng(OsRng).to_bytes()
}

/// Derives the corresponding 32-byte X25519 public key from a 32-byte secret.
#[must_use]
pub fn x25519_public_key_from_secret(secret: &[u8; 32]) -> [u8; 32] {
    let sk = StaticSecret::from(*secret);
    PublicKey::from(&sk).to_bytes()
}

#[must_use]
pub fn encode_key_b64(key: &[u8; 32]) -> String {
    STANDARD.encode(key)
}

pub fn decode_key_b64(encoded: &str) -> Result<[u8; 32], RelayCryptoError> {
    let raw = STANDARD
        .decode(encoded.trim())
        .map_err(|_| RelayCryptoError::InvalidKey)?;
    raw.as_slice()
        .try_into()
        .map_err(|_| RelayCryptoError::InvalidKey)
}

/// Computes a human-verifiable 64-bit fingerprint (`XXXX-XXXX-XXXX-XXXX`) of an
/// X25519 public key so users can compare host and companion E2EE keys.
#[must_use]
pub fn e2ee_key_fingerprint(public_key: &[u8; 32]) -> String {
    let digest = Sha256::digest(public_key);
    format!(
        "{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    )
}

/// Encrypts an HTTP request payload for `host_id` using a fresh client ephemeral
/// X25519 keypair. Returns `(envelope, client_ephemeral_secret)` so the caller
/// can decrypt the forward-secret response envelope.
pub fn seal_request(
    host_id: &str,
    request_id: &str,
    host_public_key: &[u8; 32],
    payload: &RelayHttpRequestPayload,
) -> Result<(RelayEnvelope, [u8; 32]), RelayCryptoError> {
    let host_id = host_id.trim();
    let request_id = request_id.trim();
    if host_id.is_empty() || request_id.is_empty() {
        return Err(RelayCryptoError::MetadataMismatch);
    }

    let client_eph_secret = generate_x25519_secret_key();
    let client_eph_public = x25519_public_key_from_secret(&client_eph_secret);
    let shared = diffie_hellman(&client_eph_secret, host_public_key)?;
    let aes_key = derive_request_aes_key(
        REQUEST_DOMAIN,
        host_id,
        request_id,
        &client_eph_public,
        host_public_key,
        &shared,
    );

    let plaintext = serde_json::to_vec(payload).map_err(|_| RelayCryptoError::InvalidPayload)?;
    let eph_b64 = encode_key_b64(&client_eph_public);
    let aad = build_aad(
        REQUEST_DOMAIN,
        RELAY_PROTOCOL_VERSION,
        host_id,
        request_id,
        &eph_b64,
    );
    let (nonce_b64, ciphertext_b64) = encrypt_aes_gcm(&aes_key, &aad, &plaintext)?;

    Ok((
        RelayEnvelope {
            v: RELAY_PROTOCOL_VERSION,
            host_id: host_id.to_owned(),
            request_id: request_id.to_owned(),
            ephemeral_public_key: eph_b64,
            nonce: nonce_b64,
            ciphertext: ciphertext_b64,
        },
        client_eph_secret,
    ))
}

/// Decrypts an incoming client request envelope on the host using the host's
/// persistent X25519 secret key. Returns `(payload, client_ephemeral_public)`.
pub fn open_request(
    host_secret_key: &[u8; 32],
    expected_host_id: &str,
    envelope: &RelayEnvelope,
) -> Result<(RelayHttpRequestPayload, [u8; 32]), RelayCryptoError> {
    if envelope.v != RELAY_PROTOCOL_VERSION {
        return Err(RelayCryptoError::UnsupportedVersion(envelope.v));
    }
    if envelope.host_id != expected_host_id || envelope.request_id.trim().is_empty() {
        return Err(RelayCryptoError::MetadataMismatch);
    }

    let client_eph_public = decode_key_b64(&envelope.ephemeral_public_key)?;
    let host_public = x25519_public_key_from_secret(host_secret_key);
    let shared = diffie_hellman(host_secret_key, &client_eph_public)?;
    let aes_key = derive_request_aes_key(
        REQUEST_DOMAIN,
        &envelope.host_id,
        &envelope.request_id,
        &client_eph_public,
        &host_public,
        &shared,
    );

    let aad = build_aad(
        REQUEST_DOMAIN,
        envelope.v,
        &envelope.host_id,
        &envelope.request_id,
        &envelope.ephemeral_public_key,
    );
    let plaintext = decrypt_aes_gcm(&aes_key, &aad, &envelope.nonce, &envelope.ciphertext)?;
    let payload: RelayHttpRequestPayload =
        serde_json::from_slice(&plaintext).map_err(|_| RelayCryptoError::InvalidPayload)?;
    Ok((payload, client_eph_public))
}

/// Encrypts an HTTP response payload on the host using Noise-style dual DH:
/// - `ss_eph = X25519(h_eph_sk, c_eph_pk)` for forward secrecy (`ee`);
/// - `ss_auth = X25519(host_sk, c_eph_pk)` to authenticate the host (`se`) so
///   a malicious relay holding only `c_eph_pk` and `host_pk` cannot forge responses.
pub fn seal_response(
    host_id: &str,
    request_id: &str,
    host_secret_key: &[u8; 32],
    client_ephemeral_public: &[u8; 32],
    payload: &RelayHttpResponsePayload,
) -> Result<RelayEnvelope, RelayCryptoError> {
    let host_id = host_id.trim();
    let request_id = request_id.trim();
    if host_id.is_empty() || request_id.is_empty() {
        return Err(RelayCryptoError::MetadataMismatch);
    }

    let host_public = x25519_public_key_from_secret(host_secret_key);
    let host_eph_secret = generate_x25519_secret_key();
    let host_eph_public = x25519_public_key_from_secret(&host_eph_secret);
    let ss_eph = diffie_hellman(&host_eph_secret, client_ephemeral_public)?;
    let ss_auth = diffie_hellman(host_secret_key, client_ephemeral_public)?;
    let aes_key = derive_response_aes_key(
        RESPONSE_DOMAIN,
        host_id,
        request_id,
        &host_eph_public,
        client_ephemeral_public,
        &host_public,
        &ss_eph,
        &ss_auth,
    );

    let plaintext = serde_json::to_vec(payload).map_err(|_| RelayCryptoError::InvalidPayload)?;
    let eph_b64 = encode_key_b64(&host_eph_public);
    let aad = build_aad(
        RESPONSE_DOMAIN,
        RELAY_PROTOCOL_VERSION,
        host_id,
        request_id,
        &eph_b64,
    );
    let (nonce_b64, ciphertext_b64) = encrypt_aes_gcm(&aes_key, &aad, &plaintext)?;

    Ok(RelayEnvelope {
        v: RELAY_PROTOCOL_VERSION,
        host_id: host_id.to_owned(),
        request_id: request_id.to_owned(),
        ephemeral_public_key: eph_b64,
        nonce: nonce_b64,
        ciphertext: ciphertext_b64,
    })
}

/// Decrypts and authenticates a response envelope on the client using both the
/// ephemeral request secret key (`ee`) and the pinned `host_public_key` (`se`).
pub fn open_response(
    client_ephemeral_secret: &[u8; 32],
    host_public_key: &[u8; 32],
    expected_host_id: &str,
    expected_request_id: &str,
    envelope: &RelayEnvelope,
) -> Result<RelayHttpResponsePayload, RelayCryptoError> {
    if envelope.v != RELAY_PROTOCOL_VERSION {
        return Err(RelayCryptoError::UnsupportedVersion(envelope.v));
    }
    if envelope.host_id != expected_host_id || envelope.request_id != expected_request_id {
        return Err(RelayCryptoError::MetadataMismatch);
    }

    let host_eph_public = decode_key_b64(&envelope.ephemeral_public_key)?;
    let client_eph_public = x25519_public_key_from_secret(client_ephemeral_secret);
    let ss_eph = diffie_hellman(client_ephemeral_secret, &host_eph_public)?;
    let ss_auth = diffie_hellman(client_ephemeral_secret, host_public_key)?;
    let aes_key = derive_response_aes_key(
        RESPONSE_DOMAIN,
        &envelope.host_id,
        &envelope.request_id,
        &host_eph_public,
        &client_eph_public,
        host_public_key,
        &ss_eph,
        &ss_auth,
    );

    let aad = build_aad(
        RESPONSE_DOMAIN,
        envelope.v,
        &envelope.host_id,
        &envelope.request_id,
        &envelope.ephemeral_public_key,
    );
    let plaintext = decrypt_aes_gcm(&aes_key, &aad, &envelope.nonce, &envelope.ciphertext)?;
    serde_json::from_slice(&plaintext).map_err(|_| RelayCryptoError::InvalidPayload)
}

fn diffie_hellman(secret: &[u8; 32], peer_public: &[u8; 32]) -> Result<[u8; 32], RelayCryptoError> {
    let sk = StaticSecret::from(*secret);
    let pk = PublicKey::from(*peer_public);
    let shared = sk.diffie_hellman(&pk).to_bytes();
    if shared == [0u8; 32] {
        return Err(RelayCryptoError::InvalidKey);
    }
    Ok(shared)
}

fn derive_request_aes_key(
    domain: &str,
    host_id: &str,
    request_id: &str,
    ephemeral_pk: &[u8; 32],
    recipient_pk: &[u8; 32],
    shared_secret: &[u8; 32],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain.as_bytes());
    hasher.update((host_id.len() as u64).to_be_bytes());
    hasher.update(host_id.as_bytes());
    hasher.update((request_id.len() as u64).to_be_bytes());
    hasher.update(request_id.as_bytes());
    hasher.update(ephemeral_pk);
    hasher.update(recipient_pk);
    hasher.update(shared_secret);
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

#[allow(clippy::too_many_arguments)]
fn derive_response_aes_key(
    domain: &str,
    host_id: &str,
    request_id: &str,
    host_ephemeral_pk: &[u8; 32],
    client_ephemeral_pk: &[u8; 32],
    host_pk: &[u8; 32],
    ss_eph: &[u8; 32],
    ss_auth: &[u8; 32],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain.as_bytes());
    hasher.update((host_id.len() as u64).to_be_bytes());
    hasher.update(host_id.as_bytes());
    hasher.update((request_id.len() as u64).to_be_bytes());
    hasher.update(request_id.as_bytes());
    hasher.update(host_ephemeral_pk);
    hasher.update(client_ephemeral_pk);
    hasher.update(host_pk);
    hasher.update(ss_eph);
    hasher.update(ss_auth);
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn build_aad(
    domain: &str,
    version: u8,
    host_id: &str,
    request_id: &str,
    ephemeral_pk_b64: &str,
) -> Vec<u8> {
    format!("{domain}:{version}:{host_id}:{request_id}:{ephemeral_pk_b64}").into_bytes()
}

fn encrypt_aes_gcm(
    aes_key: &[u8; 32],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<(String, String), RelayCryptoError> {
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(aes_key));
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| RelayCryptoError::EncryptFailed)?;
    Ok((STANDARD.encode(nonce_bytes), STANDARD.encode(ciphertext)))
}

fn decrypt_aes_gcm(
    aes_key: &[u8; 32],
    aad: &[u8],
    nonce_b64: &str,
    ciphertext_b64: &str,
) -> Result<Vec<u8>, RelayCryptoError> {
    let nonce_raw = STANDARD
        .decode(nonce_b64.trim())
        .map_err(|_| RelayCryptoError::InvalidNonce)?;
    if nonce_raw.len() != 12 {
        return Err(RelayCryptoError::InvalidNonce);
    }
    let ciphertext = STANDARD
        .decode(ciphertext_b64.trim())
        .map_err(|_| RelayCryptoError::DecryptFailed)?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(aes_key));
    cipher
        .decrypt(
            Nonce::from_slice(&nonce_raw),
            Payload {
                msg: &ciphertext,
                aad,
            },
        )
        .map_err(|_| RelayCryptoError::DecryptFailed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::RelayHttpHeader;

    #[test]
    fn roundtrip_request_response_and_tamper_detection() {
        let host_sk = generate_x25519_secret_key();
        let host_pk = x25519_public_key_from_secret(&host_sk);
        assert_eq!(e2ee_key_fingerprint(&host_pk).len(), 19);

        let req = RelayHttpRequestPayload {
            method: "GET".into(),
            path_and_query: "/api/v1/needs-you".into(),
            headers: vec![RelayHttpHeader {
                name: "x-cccc-device-id".into(),
                value: "dev_1".into(),
            }],
            body_b64: String::new(),
        };

        let (envelope, client_eph_sk) =
            seal_request("12D3KooWHost", "req-1", &host_pk, &req).expect("seal request");
        // Ciphertext must never leak path or headers in plaintext.
        let wire_json = serde_json::to_string(&envelope).expect("json");
        assert!(!wire_json.contains("/api/v1/needs-you"));
        assert!(!wire_json.contains("x-cccc-device-id"));

        let (opened_req, client_eph_pk) =
            open_request(&host_sk, "12D3KooWHost", &envelope).expect("open request");
        assert_eq!(opened_req, req);

        // Tampering ciphertext must fail decryption.
        let mut tampered_ct = envelope.clone();
        let mut raw_ct = STANDARD.decode(&tampered_ct.ciphertext).expect("ct b64");
        raw_ct[0] ^= 0xFF;
        tampered_ct.ciphertext = STANDARD.encode(raw_ct);
        assert_eq!(
            open_request(&host_sk, "12D3KooWHost", &tampered_ct),
            Err(RelayCryptoError::DecryptFailed)
        );

        // Tampering AAD-bound request_id must fail decryption.
        let mut tampered_aad = envelope.clone();
        tampered_aad.request_id = "req-2".into();
        assert_eq!(
            open_request(&host_sk, "12D3KooWHost", &tampered_aad),
            Err(RelayCryptoError::DecryptFailed)
        );

        // Response roundtrip with Noise-style dual DH (PFS + host authentication).
        let resp = RelayHttpResponsePayload {
            status: 200,
            headers: vec![RelayHttpHeader {
                name: "content-type".into(),
                value: "application/json".into(),
            }],
            body_b64: STANDARD.encode(br#"{"ok":true}"#),
        };
        let resp_env = seal_response("12D3KooWHost", "req-1", &host_sk, &client_eph_pk, &resp)
            .expect("seal resp");
        let opened_resp =
            open_response(&client_eph_sk, &host_pk, "12D3KooWHost", "req-1", &resp_env)
                .expect("open resp");
        assert_eq!(opened_resp, resp);

        // Malicious relay holding only `client_eph_pk` + `host_pk` (without `host_sk`)
        // cannot forge a fake 401 response that passes client decryption.
        let attacker_sk = generate_x25519_secret_key();
        let forged_401 = RelayHttpResponsePayload {
            status: 401,
            headers: vec![],
            body_b64: STANDARD.encode(br#"{"ok":false,"error":{"code":"auth_required"}}"#),
        };
        let forged_env = seal_response(
            "12D3KooWHost",
            "req-1",
            &attacker_sk,
            &client_eph_pk,
            &forged_401,
        )
        .expect("attacker seals with wrong host_sk");
        assert_eq!(
            open_response(
                &client_eph_sk,
                &host_pk,
                "12D3KooWHost",
                "req-1",
                &forged_env
            ),
            Err(RelayCryptoError::DecryptFailed)
        );
    }
}
