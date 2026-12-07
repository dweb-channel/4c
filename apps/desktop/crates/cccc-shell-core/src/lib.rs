#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]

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

mod binding;
pub mod branding;
mod discovery;
mod ensure;
pub mod navigation;
mod probe;

use std::time::Duration;

pub use binding::{
    LiveRuntime, WebLocator, WebTarget, cccc_home_from_env, parse_live_runtime, read_live_runtime,
    read_regular_file, resolve_cccc_home,
};
pub use discovery::{
    BinarySource, DiscoveredBinary, DiscoveryInputs, discover_binary, discover_binary_from_env,
};
pub use ensure::{
    Clock, DaemonProbe, DaemonSpawner, EnsureError, EnsureOutcome, Located, ProcessSpawner,
    SpawnedDaemon, SystemClock, TcpDaemonProbe, ensure_daemon, ensure_daemon_located,
    ensure_daemon_with, find_ready_target, read_log_tail, stop_daemon_keeping_agents,
};
pub use probe::{
    HttpResponse, ProbeTransport, TcpProbeTransport, http_get, parse_http_response,
    parse_probe_response, probe_target, probe_target_with_transport, probe_web_ui,
    probe_web_ui_with_transport,
};

/// Whether a daemon reporting `daemon_version` is older than a shell at
/// `shell_version`, so restarting onto the shell's bundled daemon is an
/// upgrade. A record without a version comes from a daemon older than this
/// check, so it is outdated by definition. A newer daemon (installed
/// through the CLI, say) is never outdated: restarting onto the shell's
/// daemon would downgrade it, and older daemons may not read newer state.
/// Versions that do not parse are not compared.
pub fn daemon_is_outdated(daemon_version: Option<&str>, shell_version: &str) -> bool {
    let Some(daemon_version) = daemon_version else {
        return true;
    };
    match (parse_version(daemon_version), parse_version(shell_version)) {
        (Some(daemon), Some(shell)) => daemon < shell,
        _ => false,
    }
}

/// `MAJOR.MINOR.PATCH[-PRE][+BUILD]` ordered by semver precedence for the
/// parts 4C uses: a pre-release sorts before its release.
fn parse_version(text: &str) -> Option<((u64, u64, u64), bool, String)> {
    let text = text.trim();
    let text = text.split_once('+').map_or(text, |(core, _)| core);
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let triple = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() {
        return None;
    }
    // (triple, is_release, pre): a release (true) sorts after any
    // pre-release (false) of the same triple.
    Some((triple, pre.is_none(), pre.unwrap_or_default().to_owned()))
}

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

/// Default interval between Web UI readiness probes. A refused loopback
/// connect costs microseconds, so 100ms makes the window switch to the
/// Web UI within a frame or two of the daemon answering, without
/// busy-waiting.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(100);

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
    fn daemon_version_mismatch_or_absence_is_outdated() {
        assert!(!daemon_is_outdated(Some("0.4.66"), "0.4.66"));
        assert!(daemon_is_outdated(Some("0.4.65"), "0.4.66"));
        assert!(daemon_is_outdated(Some("0.3.99"), "0.4.0"));
        assert!(daemon_is_outdated(Some("0.4.66-rc.1"), "0.4.66"));
        assert!(daemon_is_outdated(None, "0.4.66"));
    }

    #[test]
    fn newer_or_unparseable_daemons_are_never_downgraded() {
        assert!(!daemon_is_outdated(Some("0.4.67"), "0.4.66"));
        assert!(!daemon_is_outdated(Some("0.10.0"), "0.9.9"));
        assert!(!daemon_is_outdated(Some("0.4.66"), "0.4.66-rc.1"));
        assert!(!daemon_is_outdated(Some("0.4.66+build.7"), "0.4.66"));
        assert!(!daemon_is_outdated(Some("dev"), "0.4.66"));
        assert!(!daemon_is_outdated(Some("0.4"), "0.4.66"));
    }

    #[test]
    fn web_url_uses_loopback_and_configured_port() {
        assert_eq!(DaemonConfig::new(9001).web_url(), "http://127.0.0.1:9001/");
    }
}
