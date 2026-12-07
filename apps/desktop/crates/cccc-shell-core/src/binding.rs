//! Where the daemon Web UI actually listens.
//!
//! The daemon CLI resolves its Web binding from, in order: explicit flags,
//! the saved Web Access setting, `CCCC_WEB_HOST`/`CCCC_WEB_PORT`, and the
//! default. Once it serves, it records the binding it really bound in
//! `<CCCC_HOME>/daemon/web_runtime.json`. The shell reads that record
//! instead of re-implementing the precedence (and parsing the YAML
//! settings), so a saved custom port or host is followed automatically.
//! When no record exists yet the shell falls back to the environment port.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

use crate::{DEFAULT_WEB_HOST, DaemonConfig};

/// Largest runtime record the shell will read. The real file is a few
/// hundred bytes; anything bigger is not a daemon record.
const MAX_RUNTIME_RECORD_BYTES: u64 = 64 * 1024;

/// A Web UI address the shell can connect to and open in its window.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WebTarget {
    /// Host to connect to: an IP literal (IPv6 without brackets) or a name.
    pub host: String,
    /// TCP port.
    pub port: u16,
}

impl WebTarget {
    /// Loopback target on `port`.
    pub fn loopback(port: u16) -> Self {
        Self {
            host: DEFAULT_WEB_HOST.to_owned(),
            port,
        }
    }

    /// Build a target from the host the daemon *bound*. Wildcard and
    /// `localhost` bindings are reachable on IPv4 loopback, which is also
    /// the address that keeps the Web UI treating the shell as local.
    pub fn from_bound(host: &str, port: u16) -> Option<Self> {
        if port == 0 {
            return None;
        }
        let host = host.trim().trim_start_matches('[').trim_end_matches(']');
        let host = match host {
            "" | "0.0.0.0" | "::" | "localhost" => DEFAULT_WEB_HOST,
            other => other,
        };
        if host
            .chars()
            .any(|c| c.is_whitespace() || c == '/' || c == '@')
        {
            return None;
        }
        Some(Self {
            host: host.to_owned(),
            port,
        })
    }

    /// `host:port` as it appears in a URL authority or `Host:` header.
    pub fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// URL the window opens once the Web UI is ready.
    pub fn web_url(&self) -> String {
        format!("http://{}/", self.authority())
    }

    /// Resolve to a socket address. IP literals never touch DNS.
    pub fn socket_addr(&self) -> Option<SocketAddr> {
        if let Ok(ip) = self.host.parse::<IpAddr>() {
            return Some(SocketAddr::new(ip, self.port));
        }
        (self.host.as_str(), self.port)
            .to_socket_addrs()
            .ok()?
            .next()
    }

    /// Whether the target is on this machine's loopback interface.
    pub fn is_loopback(&self) -> bool {
        self.host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }
}

impl Default for WebTarget {
    fn default() -> Self {
        Self::loopback(crate::DEFAULT_WEB_PORT)
    }
}

/// What the running daemon recorded about its Web UI.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiveRuntime {
    /// Where it listens.
    pub target: WebTarget,
    /// Per-start identifier; `/api/v1/ready?challenge=` echoes it.
    pub runtime_id: Option<String>,
    /// Daemon version. Records written before the version was added have
    /// none, which means the daemon predates this shell.
    pub version: Option<String>,
}

/// Parse the contents of `web_runtime.json`.
pub fn parse_live_runtime(bytes: &[u8]) -> Option<LiveRuntime> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let host = value.get("host")?.as_str()?;
    let port = u16::try_from(value.get("port")?.as_u64()?).ok()?;
    let text = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty() && value.len() <= 128)
            .map(str::to_owned)
    };
    Some(LiveRuntime {
        target: WebTarget::from_bound(host, port)?,
        runtime_id: text("runtime_id"),
        version: text("version"),
    })
}

/// Read `<home>/daemon/web_runtime.json`, if a daemon recorded one.
pub fn read_live_runtime(home: &Path) -> Option<LiveRuntime> {
    let bytes = read_regular_file(
        &home.join("daemon").join("web_runtime.json"),
        MAX_RUNTIME_RECORD_BYTES,
    )?;
    parse_live_runtime(&bytes)
}

/// Read at most `max_bytes` from `path` if it is a regular file.
///
/// The file is opened non-blocking on Unix and checked with `fstat` before
/// reading, so a FIFO or device planted at the path can neither block the
/// caller nor feed it endless data. Larger files are refused, not cut.
pub fn read_regular_file(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > max_bytes {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max_bytes + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max_bytes).then_some(bytes)
}

/// Resolve `CCCC_HOME` the way the daemon does: the variable when set
/// (with a leading `~` expanded), otherwise `~/.cccc`.
pub fn resolve_cccc_home(cccc_home: Option<&str>, user_home: Option<&Path>) -> Option<PathBuf> {
    match cccc_home.map(str::trim).filter(|value| !value.is_empty()) {
        Some("~") => user_home.map(Path::to_path_buf),
        Some(value) => match value
            .strip_prefix("~/")
            .or_else(|| value.strip_prefix("~\\"))
        {
            Some(rest) => user_home.map(|home| home.join(rest)),
            None => Some(PathBuf::from(value)),
        },
        None => user_home.map(|home| home.join(".cccc")),
    }
}

/// [`resolve_cccc_home`] from the current environment.
pub fn cccc_home_from_env() -> Option<PathBuf> {
    let user_home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()))
        .map(PathBuf::from);
    resolve_cccc_home(
        std::env::var("CCCC_HOME").ok().as_deref(),
        user_home.as_deref(),
    )
}

/// Finds the Web UI: the binding the daemon recorded, then the
/// environment/default loopback port from [`DaemonConfig`].
#[derive(Clone, Debug)]
pub struct WebLocator {
    home: Option<PathBuf>,
    fallback: WebTarget,
}

impl WebLocator {
    /// Locator over `home` (the daemon's `CCCC_HOME`) with `config.port`
    /// as the fallback.
    pub fn new(home: Option<PathBuf>, config: &DaemonConfig) -> Self {
        Self {
            home,
            fallback: WebTarget::loopback(config.port),
        }
    }

    /// Locator for the current environment.
    pub fn from_env(config: &DaemonConfig) -> Self {
        Self::new(cccc_home_from_env(), config)
    }

    /// The live record, read fresh on every call: a daemon that starts or
    /// restarts rewrites it.
    pub fn live(&self) -> Option<LiveRuntime> {
        self.home.as_deref().and_then(read_live_runtime)
    }

    /// Addresses to try, most specific first, without duplicates.
    pub fn candidates(&self) -> Vec<WebTarget> {
        let mut targets = Vec::with_capacity(2);
        if let Some(live) = self.live() {
            targets.push(live.target);
        }
        if !targets.contains(&self.fallback) {
            targets.push(self.fallback.clone());
        }
        targets
    }

    /// The environment/default fallback target.
    pub fn fallback(&self) -> &WebTarget {
        &self.fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_and_localhost_bindings_connect_on_loopback() {
        for host in ["0.0.0.0", "::", "[::]", "localhost", ""] {
            assert_eq!(
                WebTarget::from_bound(host, 9000),
                Some(WebTarget::loopback(9000)),
                "{host}"
            );
        }
    }

    #[test]
    fn specific_hosts_are_kept_and_bracketed_in_urls() {
        let lan = WebTarget::from_bound("192.168.1.20", 9000).expect("lan");
        assert_eq!(lan.web_url(), "http://192.168.1.20:9000/");
        assert!(!lan.is_loopback());
        let v6 = WebTarget::from_bound("::1", 9000).expect("v6");
        assert_eq!(v6.web_url(), "http://[::1]:9000/");
        assert!(v6.is_loopback());
        assert_eq!(
            v6.socket_addr(),
            Some(SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], 9000)))
        );
    }

    #[test]
    fn malformed_bindings_are_refused() {
        assert_eq!(WebTarget::from_bound("127.0.0.1", 0), None);
        assert_eq!(WebTarget::from_bound("evil.example/path", 80), None);
        assert_eq!(WebTarget::from_bound("user@host", 80), None);
    }

    #[test]
    fn runtime_record_parses_binding_identity_and_version() {
        let record = br#"{"pid":42,"runtime_id":"r-1","runtime_proof_key":"secret","host":"0.0.0.0","port":9100,"version":"0.4.66"}"#;
        let live = parse_live_runtime(record).expect("record");
        assert_eq!(live.target, WebTarget::loopback(9100));
        assert_eq!(live.runtime_id.as_deref(), Some("r-1"));
        assert_eq!(live.version.as_deref(), Some("0.4.66"));
    }

    #[test]
    fn records_from_older_daemons_have_no_version() {
        let record = br#"{"host":"127.0.0.1","port":8848}"#;
        let live = parse_live_runtime(record).expect("record");
        assert_eq!(live.version, None);
        assert_eq!(live.runtime_id, None);
    }

    #[test]
    fn broken_records_are_ignored() {
        for record in [
            b"".as_slice(),
            b"not json".as_slice(),
            br#"{"host":"127.0.0.1"}"#.as_slice(),
            br#"{"host":"127.0.0.1","port":70000}"#.as_slice(),
            br#"{"host":1,"port":8848}"#.as_slice(),
        ] {
            assert_eq!(parse_live_runtime(record), None);
        }
    }

    #[test]
    fn cccc_home_follows_daemon_resolution() {
        let user = Path::new("/home/u");
        assert_eq!(
            resolve_cccc_home(None, Some(user)),
            Some(PathBuf::from("/home/u/.cccc"))
        );
        assert_eq!(
            resolve_cccc_home(Some("  "), Some(user)),
            Some(PathBuf::from("/home/u/.cccc"))
        );
        assert_eq!(
            resolve_cccc_home(Some("~/alt"), Some(user)),
            Some(PathBuf::from("/home/u/alt"))
        );
        assert_eq!(
            resolve_cccc_home(Some("/srv/cccc"), Some(user)),
            Some(PathBuf::from("/srv/cccc"))
        );
        assert_eq!(resolve_cccc_home(None, None), None);
    }

    #[cfg(unix)]
    #[test]
    fn non_regular_and_oversized_files_are_not_read() {
        let temp = std::env::temp_dir().join(format!(
            "cccc-shell-core-regular-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(&temp).expect("mkdir");
        // A directory, and a FIFO, which would block a plain open().
        assert_eq!(read_regular_file(&temp, 1024), None);
        let fifo = temp.join("fifo");
        // mkfifo(1) rather than libc::mkfifo keeps the crate free of unsafe.
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .is_ok_and(|status| status.success());
        assert!(made, "mkfifo");
        {
            assert_eq!(read_regular_file(&fifo, 1024), None);
        }
        let big = temp.join("big");
        std::fs::write(&big, vec![b'x'; 2048]).expect("write");
        assert_eq!(read_regular_file(&big, 1024), None);
        assert_eq!(
            read_regular_file(&big, 4096).map(|bytes| bytes.len()),
            Some(2048)
        );
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn locator_prefers_the_live_record_then_the_fallback() {
        let temp = std::env::temp_dir().join(format!(
            "cccc-shell-core-locator-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(temp.join("daemon")).expect("mkdir");
        let config = DaemonConfig::new(8848);
        let locator = WebLocator::new(Some(temp.clone()), &config);
        assert_eq!(locator.candidates(), vec![WebTarget::loopback(8848)]);

        std::fs::write(
            temp.join("daemon").join("web_runtime.json"),
            br#"{"host":"127.0.0.1","port":9300,"version":"0.4.66"}"#,
        )
        .expect("write");
        assert_eq!(
            locator.candidates(),
            vec![WebTarget::loopback(9300), WebTarget::loopback(8848)]
        );

        std::fs::write(
            temp.join("daemon").join("web_runtime.json"),
            br#"{"host":"127.0.0.1","port":8848}"#,
        )
        .expect("write");
        assert_eq!(locator.candidates(), vec![WebTarget::loopback(8848)]);
        let _ = std::fs::remove_dir_all(&temp);
    }
}
