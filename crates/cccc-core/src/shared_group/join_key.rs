//! Join keys (§5): `cccc-group:` plus base64url JSON. The owner keeps only a
//! digest of the secret; the key itself is shared through a trusted channel.
use super::sha256_hex;
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use std::io;

pub const PREFIX: &str = "cccc-group:";
const MAX_ENCODED: usize = 4096;
pub const NEVER: &str = "never";

/// Where the owner can be dialed: direct `ip:port` addresses and relay URLs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerAddr {
    #[serde(default)]
    pub addresses: Vec<String>,
    #[serde(default)]
    pub relays: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinKey {
    pub v: u8,
    pub group_id: String,
    pub owner_key: String,
    pub owner_addr: OwnerAddr,
    pub key_id: String,
    pub secret: String,
    /// RFC 3339, or `never`.
    pub expires_at: String,
    #[serde(default)]
    pub max_uses: Option<u32>,
}

impl JoinKey {
    #[must_use]
    pub fn create(
        group_id: &str,
        owner_key: &str,
        owner_addr: OwnerAddr,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
        max_uses: Option<u32>,
    ) -> Self {
        let mut secret = [0u8; 32];
        SystemRandom::new()
            .fill(&mut secret)
            .expect("system random source unavailable");
        Self {
            v: 1,
            group_id: group_id.into(),
            owner_key: owner_key.into(),
            owner_addr,
            key_id: format!("sgk-{}", uuid::Uuid::new_v4().simple()),
            secret: URL_SAFE_NO_PAD.encode(secret),
            expires_at: expires_at.map_or_else(
                || NEVER.into(),
                |at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            ),
            max_uses,
        }
    }

    #[must_use]
    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(self).expect("a join key always serializes");
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(json))
    }

    pub fn decode(text: &str) -> io::Result<Self> {
        let invalid = |reason: &str| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("not a shared Group key: {reason}"),
            )
        };
        let text = text.trim();
        if text.len() > MAX_ENCODED {
            return Err(invalid("too long"));
        }
        let body = text
            .strip_prefix(PREFIX)
            .ok_or_else(|| invalid("it must start with cccc-group:"))?;
        let json = URL_SAFE_NO_PAD
            .decode(body)
            .map_err(|_| invalid("damaged encoding"))?;
        let key: Self = serde_json::from_slice(&json).map_err(|_| invalid("damaged content"))?;
        if key.v != 1 {
            return Err(invalid("made by a newer CCCC; upgrade to join"));
        }
        if key.expires_at != NEVER && chrono::DateTime::parse_from_rfc3339(&key.expires_at).is_err()
        {
            return Err(invalid("bad expiry"));
        }
        Ok(key)
    }

    #[must_use]
    pub fn secret_digest(&self) -> String {
        sha256_hex(self.secret.as_bytes())
    }

    #[must_use]
    pub fn expired(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        expired(&self.expires_at, now)
    }
}

#[must_use]
pub fn expired(expires_at: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
    expires_at != NEVER
        && chrono::DateTime::parse_from_rfc3339(expires_at).map_or(true, |at| at <= now)
}
