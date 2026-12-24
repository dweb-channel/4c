//! Connect LAN peer transport state: the administrator setting and signed peer hints.
//! Hints are routing suggestions only; every request still carries its own signed proof.
use crate::{HomeLayout, connect_peer, fs, local_network};
use cccc_contracts::connect::{
    CONNECT_LAN_HINT_LIFETIME_SECONDS, CONNECT_LAN_HINT_VERSION, CONNECT_LAN_MAX_ADDRESSES,
    ConnectLanHint,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};

#[cfg(test)]
#[path = "connect_lan_tests.rs"]
mod tests;

/// `connect.lan_transport`. On by default; the port is persisted once bound so cached
/// peer hints survive a restart.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Whether an administrator fixed the port, rather than the daemon recording its bind.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub port_fixed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            port: None,
            port_fixed: false,
        }
    }
}

fn settings_path(home: &HomeLayout) -> PathBuf {
    home.root().join("state/connect/lan.json")
}

pub fn load_settings(home: &HomeLayout) -> io::Result<Settings> {
    match fs::read_json(&settings_path(home)) {
        Ok(settings) => Ok(settings),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(error),
    }
}

/// The settings to run with. Settings that cannot be read may have been turned off, so
/// they do not fall back to the default.
pub fn effective_settings(home: &HomeLayout) -> Settings {
    load_settings(home).unwrap_or(Settings {
        enabled: false,
        ..Settings::default()
    })
}

pub fn save_settings(home: &HomeLayout, settings: &Settings) -> io::Result<()> {
    fs::with_exclusive_lock(&home.root().join("state/connect/lan.lock"), || {
        fs::write_secret_json(&settings_path(home), settings)
    })
}

/// Record the port the listener actually bound, unless an administrator fixed one.
pub fn record_bound_port(home: &HomeLayout, port: u16) -> io::Result<()> {
    fs::with_exclusive_lock(&home.root().join("state/connect/lan.lock"), || {
        let mut settings = load_settings(home)?;
        if settings.port_fixed || settings.port == Some(port) {
            return Ok(());
        }
        settings.port = Some(port);
        fs::write_secret_json(&settings_path(home), &settings)
    })
}

/// Addresses offered to authenticated peers: shareable interface addresses plus loopback,
/// so two Homes on one host can also connect. Bounded to the hint limit.
pub fn advertised(port: u16) -> Vec<String> {
    let mut addresses = local_network::addresses()
        .unwrap_or_default()
        .into_iter()
        .map(|address| SocketAddr::new(address.ip, port).to_string())
        .take(CONNECT_LAN_MAX_ADDRESSES - 1)
        .collect::<Vec<_>>();
    addresses.push(SocketAddr::from((Ipv4Addr::LOCALHOST, port)).to_string());
    addresses
}

pub fn issue(addresses: Vec<String>) -> ConnectLanHint {
    ConnectLanHint {
        v: CONNECT_LAN_HINT_VERSION,
        addresses,
        expires_at: (Utc::now() + chrono::Duration::seconds(CONNECT_LAN_HINT_LIFETIME_SECONDS))
            .to_rfc3339_opts(SecondsFormat::Millis, true),
    }
}

/// Check a received hint and return its dialable addresses. Loopback is accepted;
/// the QUIC handshake pins the peer key, so a wrong local listener cannot impersonate it.
pub fn validate_hint(hint: &ConnectLanHint) -> Result<Vec<SocketAddr>, String> {
    let expires = DateTime::parse_from_rfc3339(&hint.expires_at)
        .map_err(|_| "invalid LAN hint expiry")?
        .with_timezone(&Utc);
    let now = Utc::now();
    if hint.v != CONNECT_LAN_HINT_VERSION
        || hint.addresses.len() > CONNECT_LAN_MAX_ADDRESSES
        || expires <= now
        || expires > now + chrono::Duration::seconds(CONNECT_LAN_HINT_LIFETIME_SECONDS + 30)
    {
        return Err("LAN hint is expired, too long-lived or unsupported".into());
    }
    hint.addresses
        .iter()
        .map(|raw| {
            let socket: SocketAddr = raw.parse().map_err(|_| "invalid LAN hint address")?;
            if socket.port() == 0
                || !(socket.ip().is_loopback() || local_network::is_shareable(socket.ip()))
            {
                return Err("LAN hint contains an address that cannot be dialed".into());
            }
            Ok(socket)
        })
        .collect()
}

/// A peer's last signed hint, bound to the account/device/Group binding it came from.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PeerHint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    pub account_origin: String,
    pub account_id: String,
    pub local_device_id: String,
    pub remote_instance_id: String,
    pub remote_device_id: String,
    pub remote_public_key: String,
    pub hint: ConnectLanHint,
}

impl PeerHint {
    pub fn bind(binding: &connect_peer::PeerBinding, hint: ConnectLanHint) -> Self {
        Self {
            connection_id: binding.group.as_ref().map(|group| group.id.clone()),
            account_origin: binding.account_origin.clone(),
            account_id: binding.account_id.clone(),
            local_device_id: binding.local.device_id.clone(),
            remote_instance_id: binding.remote.instance_id.clone(),
            remote_device_id: binding.remote.device_id.clone(),
            remote_public_key: binding.remote.public_key.clone(),
            hint,
        }
    }

    fn matches(&self, binding: &connect_peer::PeerBinding) -> bool {
        self.connection_id.as_deref() == binding.group.as_ref().map(|group| group.id.as_str())
            && self.account_origin == binding.account_origin
            && self.account_id == binding.account_id
            && self.local_device_id == binding.local.device_id
            && self.remote_instance_id == binding.remote.instance_id
            && self.remote_device_id == binding.remote.device_id
            && self.remote_public_key == binding.remote.public_key
    }
}

fn hint_path(
    home: &HomeLayout,
    instance_id: &str,
    connection_id: Option<&str>,
) -> io::Result<PathBuf> {
    if !(16..=128).contains(&instance_id.len())
        || !instance_id.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid instance ID",
        ));
    }
    let key = match connection_id {
        Some(id) => {
            if cccc_contracts::direct::is_direct(id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Direct connections do not use the LAN transport",
                ));
            }
            uuid::Uuid::parse_str(id).map_err(io::Error::other)?;
            format!("group-{id}")
        }
        None => instance_id.to_owned(),
    };
    Ok(home
        .root()
        .join("state/connect/transport")
        .join(format!("{key}.json")))
}

pub fn save_hint(home: &HomeLayout, hint: &PeerHint) -> io::Result<()> {
    validate_hint(&hint.hint).map_err(io::Error::other)?;
    fs::write_secret_json(
        &hint_path(
            home,
            &hint.remote_instance_id,
            hint.connection_id.as_deref(),
        )?,
        hint,
    )
}

/// The current binding's unexpired dialable addresses, or none. Stale or foreign hints
/// are discarded rather than trusted.
pub fn current_addresses(
    home: &HomeLayout,
    binding: &connect_peer::PeerBinding,
) -> Option<Vec<SocketAddr>> {
    let connection_id = binding.group.as_ref().map(|group| group.id.as_str());
    let path = hint_path(home, &binding.remote.instance_id, connection_id).ok()?;
    let stored: PeerHint = fs::read_json(&path).ok()?;
    let addresses = stored
        .matches(binding)
        .then(|| validate_hint(&stored.hint).ok())
        .flatten();
    if addresses.is_none() {
        let _ = std::fs::remove_file(&path);
    }
    addresses.filter(|addresses| !addresses.is_empty())
}

pub fn forget_hint(home: &HomeLayout, binding: &connect_peer::PeerBinding) {
    let connection_id = binding.group.as_ref().map(|group| group.id.as_str());
    if let Ok(path) = hint_path(home, &binding.remote.instance_id, connection_id) {
        let _ = std::fs::remove_file(path);
    }
}
