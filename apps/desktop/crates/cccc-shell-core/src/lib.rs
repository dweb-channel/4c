#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

//! Pure Rust daemon lifecycle logic for the 4C desktop shell.
//!
//! This crate deliberately has no GUI dependencies. It discovers the `cccc`
//! binary, probes the daemon Web UI, and starts `cccc --headless` when the
//! Web UI is not already answering. The Tauri application is a thin window
//! and updater layer over these operations.
//!
//! Closing the desktop shell must not stop the daemon: agents are expected
//! to keep working after the window closes. Nothing in this crate kills a
//! daemon process.

mod discovery;
mod ensure;
mod probe;

use std::time::Duration;

pub use discovery::{
    BinarySource, DiscoveredBinary, DiscoveryInputs, discover_binary, discover_binary_from_env,
};
pub use ensure::{
    Clock, DaemonProbe, DaemonSpawner, EnsureError, EnsureOutcome, ProcessSpawner, SpawnedDaemon,
    SystemClock, TcpDaemonProbe, ensure_daemon, ensure_daemon_with,
};
pub use probe::{
    ProbeTransport, TcpProbeTransport, parse_probe_response, probe_web_ui,
    probe_web_ui_with_transport,
};

/// Loopback host used by the desktop shell to reach the daemon Web UI.
pub const DEFAULT_WEB_HOST: &str = "127.0.0.1";

/// Default daemon Web UI port.
pub const DEFAULT_WEB_PORT: u16 = 8848;

/// Default time to wait for a spawned daemon Web UI to become ready.
///
/// A cold daemon start is normally a second or two; 30s absorbs slow disks
/// and first-run setup without leaving the fallback page spinning forever.
/// This bounds only the shell's waiting, not the daemon: on timeout the
/// daemon keeps starting and the shell keeps probing in the background.
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(30);

/// Default interval between Web UI readiness probes. Loopback probes are
/// cheap; 250ms keeps navigation snappy without busy-waiting.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Configuration for locating and starting the daemon Web UI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DaemonConfig {
    /// Loopback port where the Web UI is expected to answer.
    pub port: u16,
    /// Maximum time to wait after spawning the daemon.
    pub ready_timeout: Duration,
    /// Interval between readiness probes while waiting.
    pub poll_interval: Duration,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_WEB_PORT,
            ready_timeout: DEFAULT_READY_TIMEOUT,
            poll_interval: DEFAULT_POLL_INTERVAL,
        }
    }
}

impl DaemonConfig {
    /// Create a configuration for `port` with the default wait policy.
    pub fn new(port: u16) -> Self {
        Self {
            port,
            ..Self::default()
        }
    }

    /// Create a configuration from an optional `CCCC_WEB_PORT` value.
    pub fn from_env_value(value: Option<&str>) -> Self {
        Self::new(resolve_web_port(value))
    }

    /// Create a configuration from the current `CCCC_WEB_PORT` environment
    /// variable, falling back to [`DEFAULT_WEB_PORT`].
    pub fn from_env() -> Self {
        Self::from_env_value(std::env::var("CCCC_WEB_PORT").ok().as_deref())
    }

    /// URL the desktop window should load once the daemon is ready.
    pub fn web_url(&self) -> String {
        format!("http://{DEFAULT_WEB_HOST}:{}/", self.port)
    }
}

/// Resolve a `CCCC_WEB_PORT` value to a usable port.
///
/// Missing, empty, malformed, and zero values fall back to
/// [`DEFAULT_WEB_PORT`], matching the daemon CLI's treatment of invalid
/// environment ports.
pub fn resolve_web_port(value: Option<&str>) -> u16 {
    value
        .and_then(|value| value.trim().parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or(DEFAULT_WEB_PORT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_port_resolution_uses_valid_environment_value() {
        assert_eq!(resolve_web_port(Some(" 9001 ")), 9001);
        assert_eq!(DaemonConfig::from_env_value(Some("9001")).port, 9001);
    }

    #[test]
    fn web_port_resolution_falls_back_for_missing_or_invalid_values() {
        for value in [None, Some(""), Some("not-a-port"), Some("0"), Some("65536")] {
            assert_eq!(resolve_web_port(value), DEFAULT_WEB_PORT, "{value:?}");
        }
    }

    #[test]
    fn web_url_uses_loopback_and_configured_port() {
        assert_eq!(DaemonConfig::new(9001).web_url(), "http://127.0.0.1:9001/");
    }
}
