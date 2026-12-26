use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cccc_contracts::companion::{
    PairingExchangeRequest, pairing_signing_material, request_signing_material,
};
use ed25519_dalek::{SECRET_KEY_LENGTH, SecretKey, Signer, SigningKey};
use serde::Deserialize;
use url::{Host, Url};

use crate::ClientError;
use crate::api::parse_base_url;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(feature = "mobile", derive(uniffi::Error))]
pub enum SecureStoreError {
    #[error("{detail}")]
    Failed { detail: String },
}

/// The platform's own secret storage: Keychain on Apple, Keystore on Android.
/// Private keys go here and nowhere else.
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
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub relay_url: Option<String>,
    #[serde(default)]
    pub host_e2ee_public_key: Option<String>,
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

    /// Where to pair: the address the caller gives, otherwise the one in the code.
    pub(crate) fn address(&self, given: Option<&str>) -> Result<Url, ClientError> {
        if let Some(given) = given {
            return parse_base_url(given);
        }
        let missing = || ClientError::invalid("the pairing code has no address for this device");
        let url = parse_base_url(self.base_url.as_deref().ok_or_else(missing)?)?;
        // A Host opened as `localhost` writes that into its code. On any other
        // device it would point back at the device itself.
        let only_local = match url.host() {
            Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
            Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
            Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
            None => true,
        };
        if only_local { Err(missing()) } else { Ok(url) }
    }
}

/// One Host's device key. Deliberately has no `Debug`.
pub(crate) struct Credential(SigningKey);

impl Credential {
    pub fn generate() -> Result<Self, ClientError> {
        let mut seed = [0u8; SECRET_KEY_LENGTH];
        getrandom::fill(&mut seed).map_err(|error| ClientError::SecureStorage {
            detail: error.to_string(),
        })?;
        Ok(Self(SigningKey::from_bytes(&seed)))
    }

    pub fn load(store: &Arc<dyn SecureStore>, name: &str) -> Result<Self, ClientError> {
        let seed: Option<SecretKey> = store
            .load(name.to_owned())?
            .and_then(|secret| secret.try_into().ok());
        let seed = seed.ok_or_else(|| ClientError::SecureStorage {
            detail: "device key is missing".into(),
        })?;
        Ok(Self(SigningKey::from_bytes(&seed)))
    }

    pub fn save(&self, store: &Arc<dyn SecureStore>, name: &str) -> Result<(), ClientError> {
        Ok(store.save(name.to_owned(), self.0.to_bytes().to_vec())?)
    }

    pub fn pairing_request(&self, qr: &PairingQr, device_name: &str) -> PairingExchangeRequest {
        let material = pairing_signing_material(&qr.pairing_id, &qr.pairing_code, &qr.host_id);
        PairingExchangeRequest {
            pairing_id: qr.pairing_id.clone(),
            pairing_code: qr.pairing_code.clone(),
            device_name: device_name.to_owned(),
            public_key: STANDARD.encode(self.0.verifying_key().as_bytes()),
            signature: self.sign(&material),
            issue_device_token: Some(false),
        }
    }

    pub fn sign_request(&self, method: &str, path_and_query: &str, timestamp: i64) -> String {
        self.sign(&request_signing_material(method, path_and_query, timestamp))
    }

    fn sign(&self, material: &[u8]) -> String {
        STANDARD.encode(self.0.sign(material).to_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::PairingQr;

    #[test]
    fn the_code_supplies_a_reachable_address_unless_one_is_given() {
        let qr = |address: &str| {
            let payload = serde_json::json!({"v": 1, "host_id": "h", "pairing_id": "p",
                "pairing_code": "c", "expires_at": "2999-01-01T00:00:00Z", "base_url": address});
            PairingQr::parse(&payload.to_string()).expect("code")
        };
        let lan = qr("http://192.168.1.42:8848");
        let address = |given| lan.address(given).map(String::from);
        assert_eq!(address(None), Ok("http://192.168.1.42:8848/".into()));
        assert_eq!(
            address(Some("https://mac.test")),
            Ok("https://mac.test/".into())
        );
        for local in [
            "http://localhost:8848",
            "http://127.0.0.1:8848",
            "http://[::1]:8848",
        ] {
            assert!(qr(local).address(None).is_err(), "{local}");
        }
    }
}
