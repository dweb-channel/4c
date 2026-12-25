use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cccc_contracts::companion::{
    PairingExchangeRequest, pairing_signing_material, request_signing_material,
};
use ed25519_dalek::{Signer, SigningKey};
use serde::Deserialize;

use crate::ClientError;

const SEED_BYTES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(feature = "mobile", derive(uniffi::Error))]
pub enum SecureStoreError {
    #[error("{detail}")]
    Failed { detail: String },
}

/// The platform's own secret storage: Keychain on Apple, Keystore on Android.
/// Private keys and device tokens go here and nowhere else.
#[cfg_attr(feature = "mobile", uniffi::export(with_foreign))]
pub trait SecureStore: Send + Sync {
    /// `None` only when nothing is stored under `name`; a locked store is an error.
    fn load(&self, name: String) -> Result<Option<Vec<u8>>, SecureStoreError>;
    fn save(&self, name: String, secret: Vec<u8>) -> Result<(), SecureStoreError>;
    fn delete(&self, name: String) -> Result<(), SecureStoreError>;
}

/// The content of the QR code a Host shows for pairing.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct PairingQr {
    v: u32,
    pub host_id: String,
    pub pairing_id: String,
    pub pairing_code: String,
    pub expires_at: String,
}

impl PairingQr {
    pub fn parse(payload: &str) -> Result<Self, ClientError> {
        let qr: Self = serde_json::from_str(payload.trim())
            .map_err(|_| ClientError::invalid("not a CCCC pairing code"))?;
        if qr.v != 1 {
            return Err(ClientError::invalid("unsupported pairing code version"));
        }
        if qr.host_id.is_empty() || qr.pairing_id.is_empty() || qr.pairing_code.is_empty() {
            return Err(ClientError::invalid("incomplete pairing code"));
        }
        let expires = chrono::DateTime::parse_from_rfc3339(&qr.expires_at)
            .map_err(|_| ClientError::invalid("incomplete pairing code"))?;
        if expires <= chrono::Utc::now() {
            return Err(ClientError::invalid("pairing code expired"));
        }
        Ok(qr)
    }
}

/// One Host's device key and bearer token. Deliberately has no `Debug`.
pub(crate) struct Credential {
    key: SigningKey,
    token: String,
}

impl Credential {
    pub fn generate() -> Result<Self, ClientError> {
        let mut seed = [0u8; SEED_BYTES];
        getrandom::fill(&mut seed).map_err(|error| ClientError::SecureStorage {
            detail: error.to_string(),
        })?;
        Ok(Self {
            key: SigningKey::from_bytes(&seed),
            token: String::new(),
        })
    }

    pub fn with_token(mut self, token: String) -> Self {
        self.token = token;
        self
    }

    pub fn load(store: &Arc<dyn SecureStore>, name: &str) -> Result<Self, ClientError> {
        let secret = store.load(name.to_owned())?;
        let missing = || ClientError::SecureStorage {
            detail: "device key is missing".into(),
        };
        let secret = secret.ok_or_else(missing)?;
        let (seed, token) = secret
            .split_first_chunk::<SEED_BYTES>()
            .ok_or_else(missing)?;
        Ok(Self {
            key: SigningKey::from_bytes(seed),
            token: String::from_utf8(token.to_vec()).map_err(|_| missing())?,
        })
    }

    pub fn save(&self, store: &Arc<dyn SecureStore>, name: &str) -> Result<(), ClientError> {
        let mut secret = self.key.to_bytes().to_vec();
        secret.extend_from_slice(self.token.as_bytes());
        Ok(store.save(name.to_owned(), secret)?)
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn pairing_request(&self, qr: &PairingQr, device_name: &str) -> PairingExchangeRequest {
        let material = pairing_signing_material(&qr.pairing_id, &qr.pairing_code, &qr.host_id);
        PairingExchangeRequest {
            pairing_id: qr.pairing_id.clone(),
            pairing_code: qr.pairing_code.clone(),
            device_name: device_name.to_owned(),
            public_key: STANDARD.encode(self.key.verifying_key().as_bytes()),
            signature: self.sign(&material),
        }
    }

    pub fn sign_request(&self, method: &str, path_and_query: &str, timestamp: i64) -> String {
        self.sign(&request_signing_material(method, path_and_query, timestamp))
    }

    fn sign(&self, material: &[u8]) -> String {
        STANDARD.encode(self.key.sign(material).to_bytes())
    }
}
