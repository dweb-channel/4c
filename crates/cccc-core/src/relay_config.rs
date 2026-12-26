//! Host-side blind relay configuration (`$CCCC_HOME/relay.yaml`) and persistent
//! X25519 E2EE keypair (`$CCCC_HOME/relay_e2ee.key`), both stored `0600`.

use cccc_contracts::relay::{RelaySettingsUpdateRequest, RelaySettingsView};
use cccc_contracts::relay_crypto::{
    decode_key_b64, e2ee_key_fingerprint, encode_key_b64, generate_x25519_secret_key,
    x25519_public_key_from_secret,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io;
use std::path::PathBuf;

use crate::HomeLayout;
use crate::fs::{read_yaml, with_exclusive_lock, write_secret_bytes, write_secret_yaml};

const DEFAULT_E2EE_ENABLED: bool = true;

const fn default_e2ee_enabled() -> bool {
    DEFAULT_E2EE_ENABLED
}

/// Persisted host relay configuration stored in `$CCCC_HOME/relay.yaml` (`0600`).
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelayConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub relay_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_token: Option<String>,
    #[serde(default = "default_e2ee_enabled")]
    pub e2ee_enabled: bool,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            relay_url: String::new(),
            auth_token: None,
            e2ee_enabled: DEFAULT_E2EE_ENABLED,
        }
    }
}

impl fmt::Debug for RelayConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RelayConfig")
            .field("enabled", &self.enabled)
            .field("relay_url", &self.relay_url)
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "[redacted]"),
            )
            .field("e2ee_enabled", &self.e2ee_enabled)
            .finish()
    }
}

impl RelayConfig {
    pub fn path(home: &HomeLayout) -> PathBuf {
        home.root().join("relay.yaml")
    }

    pub fn load(home: &HomeLayout) -> io::Result<Self> {
        let path = Self::path(home);
        if !path.exists() {
            return Ok(Self::default());
        }
        read_yaml(&path)
    }

    pub fn save(home: &HomeLayout, config: &Self) -> io::Result<()> {
        home.initialize().map_err(io::Error::other)?;
        let path = Self::path(home);
        let lock = home.root().join("relay.lock");
        with_exclusive_lock(&lock, || write_secret_yaml(&path, config))
    }

    /// Validates and persists an incremental settings update from `PUT /api/v1/relay/settings`.
    pub fn update(home: &HomeLayout, patch: RelaySettingsUpdateRequest) -> io::Result<Self> {
        home.initialize().map_err(io::Error::other)?;
        let path = Self::path(home);
        let lock = home.root().join("relay.lock");
        with_exclusive_lock(&lock, || {
            let mut config = if path.exists() {
                read_yaml(&path)?
            } else {
                Self::default()
            };
            if let Some(enabled) = patch.enabled {
                config.enabled = enabled;
            }
            if let Some(raw_url) = patch.relay_url {
                config.relay_url = normalize_relay_url(&raw_url)?;
            }
            if patch.clear_auth_token.unwrap_or(false) {
                config.auth_token = None;
            } else if let Some(token) = patch.auth_token {
                let trimmed = token.trim();
                if trimmed.is_empty() {
                    config.auth_token = None;
                } else {
                    if trimmed.chars().any(char::is_control) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "relay auth_token must not contain control characters",
                        ));
                    }
                    config.auth_token = Some(trimmed.to_owned());
                }
            }
            if let Some(e2ee) = patch.e2ee_enabled {
                config.e2ee_enabled = e2ee;
            }
            if config.enabled && config.relay_url.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "relay_url is required when enabling blind relay",
                ));
            }
            write_secret_yaml(&path, &config)?;
            Ok(config)
        })
    }

    /// Returns true when relay mode is enabled and configured with a valid URL.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.enabled && !self.relay_url.trim().is_empty()
    }

    /// Returns the HTTP(S) base URL exposed to companion clients (QR & host/identity).
    #[must_use]
    pub fn http_base_url(&self) -> Option<String> {
        let trimmed = self.relay_url.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return None;
        }
        let mut parsed = url::Url::parse(trimmed).ok()?;
        let new_scheme = match parsed.scheme() {
            "https" | "wss" => "https",
            "http" | "ws" => "http",
            _ => return None,
        };
        parsed.set_scheme(new_scheme).ok()?;
        Some(parsed.as_str().trim_end_matches('/').to_owned())
    }

    /// Returns the WebSocket connect URL (`/v1/host/connect`) for the host bridge.
    #[must_use]
    pub fn ws_connect_url(&self) -> Option<String> {
        let trimmed = self.relay_url.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return None;
        }
        let mut parsed = url::Url::parse(trimmed).ok()?;
        let new_scheme = match parsed.scheme() {
            "https" | "wss" => "wss",
            "http" | "ws" => "ws",
            _ => return None,
        };
        parsed.set_scheme(new_scheme).ok()?;
        let base_path = parsed.path().trim_end_matches('/');
        let full_path = if base_path.ends_with("/v1/host/connect") {
            base_path.to_owned()
        } else {
            format!("{base_path}/v1/host/connect")
        };
        parsed.set_path(&full_path);
        Some(parsed.to_string())
    }

    #[must_use]
    pub fn to_view(
        &self,
        e2ee: &RelayE2eeIdentity,
        connected: bool,
        last_error: Option<String>,
    ) -> RelaySettingsView {
        RelaySettingsView {
            enabled: self.enabled,
            relay_url: self.relay_url.clone(),
            e2ee_enabled: self.e2ee_enabled,
            host_e2ee_public_key: e2ee.public_key_b64(),
            e2ee_fingerprint: e2ee.fingerprint(),
            auth_token_configured: self
                .auth_token
                .as_deref()
                .is_some_and(|token| !token.trim().is_empty()),
            connected,
            last_error,
        }
    }
}

/// Validates that a user-supplied relay URL uses `http`, `https`, `ws`, or `wss`
/// and has a valid host without whitespace or control characters.
pub fn normalize_relay_url(raw: &str) -> io::Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "relay_url must not contain whitespace or control characters",
        ));
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "relay_url must be a valid http(s):// or ws(s):// URL",
        )
    })?;
    if !matches!(parsed.scheme(), "http" | "https" | "ws" | "wss") || parsed.host_str().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "relay_url must use http://, https://, ws://, or wss:// with a host",
        ));
    }
    Ok(trimmed.to_owned())
}

/// Persistent host X25519 keypair stored in `$CCCC_HOME/relay_e2ee.key` (`0600`).
#[derive(Clone)]
pub struct RelayE2eeIdentity {
    secret: [u8; 32],
    public: [u8; 32],
}

impl fmt::Debug for RelayE2eeIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RelayE2eeIdentity")
            .field("public_key", &self.public_key_b64())
            .field("fingerprint", &self.fingerprint())
            .field("secret", &"[redacted]")
            .finish()
    }
}

impl RelayE2eeIdentity {
    pub fn path(home: &HomeLayout) -> PathBuf {
        home.root().join("relay_e2ee.key")
    }

    pub fn load_or_create(home: &HomeLayout) -> io::Result<Self> {
        home.initialize().map_err(io::Error::other)?;
        let path = Self::path(home);
        let lock = home.root().join("relay_e2ee.lock");
        with_exclusive_lock(&lock, || {
            if path.exists() {
                let raw = std::fs::read_to_string(&path)?;
                let secret = decode_key_b64(&raw).map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid persisted relay_e2ee.key",
                    )
                })?;
                return Ok(Self::from_secret(secret));
            }
            let secret = generate_x25519_secret_key();
            let encoded = format!("{}\n", encode_key_b64(&secret));
            write_secret_bytes(&path, encoded.as_bytes())?;
            Ok(Self::from_secret(secret))
        })
    }

    fn from_secret(secret: [u8; 32]) -> Self {
        let public = x25519_public_key_from_secret(&secret);
        Self { secret, public }
    }

    #[must_use]
    pub fn secret_key(&self) -> &[u8; 32] {
        &self.secret
    }

    #[must_use]
    pub fn public_key(&self) -> &[u8; 32] {
        &self.public
    }

    #[must_use]
    pub fn public_key_b64(&self) -> String {
        encode_key_b64(&self.public)
    }

    #[must_use]
    pub fn fingerprint(&self) -> String {
        e2ee_key_fingerprint(&self.public)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_config_and_e2ee_key_persist_0600_and_redact_secrets() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");

        let e2ee_first = RelayE2eeIdentity::load_or_create(&home).expect("create e2ee");
        let e2ee_second = RelayE2eeIdentity::load_or_create(&home).expect("reload e2ee");
        assert_eq!(e2ee_first.public_key(), e2ee_second.public_key());
        assert!(!format!("{e2ee_first:?}").contains(&encode_key_b64(e2ee_first.secret_key())));

        // Invalid URL scheme is rejected.
        assert!(
            RelayConfig::update(
                &home,
                RelaySettingsUpdateRequest {
                    enabled: Some(true),
                    relay_url: Some("ftp://bad.example".into()),
                    ..Default::default()
                }
            )
            .is_err()
        );

        let updated = RelayConfig::update(
            &home,
            RelaySettingsUpdateRequest {
                enabled: Some(true),
                relay_url: Some("https://relay.example.com/".into()),
                auth_token: Some("super-secret-relay-token".into()),
                clear_auth_token: None,
                e2ee_enabled: Some(true),
            },
        )
        .expect("update relay config");

        assert!(updated.is_active());
        assert_eq!(
            updated.http_base_url().as_deref(),
            Some("https://relay.example.com")
        );
        assert_eq!(
            updated.ws_connect_url().as_deref(),
            Some("wss://relay.example.com/v1/host/connect")
        );
        assert!(!format!("{updated:?}").contains("super-secret-relay-token"));

        let view = updated.to_view(&e2ee_first, false, None);
        assert!(view.auth_token_configured);
        assert!(
            !serde_json::to_string(&view)
                .expect("json")
                .contains("super-secret-relay-token")
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [RelayConfig::path(&home), RelayE2eeIdentity::path(&home)] {
                let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "secret file must be 0600: {}", path.display());
            }
        }
    }
}
