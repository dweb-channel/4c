//! Which top-level pages the shell window may show.
//!
//! The window shows the bundled fallback page and the daemon Web UI. Other
//! top-level pages open in the system browser instead, so a link cannot
//! replace the app with a page it has no way back from. Frames inside the
//! Web UI (Connect remote workbenches, presentation previews) are not
//! top-level pages and are never subject to this policy.
//!
//! The functions take URL parts rather than a URL type so the core stays
//! free of GUI and URL-parsing dependencies.

use std::net::IpAddr;

use crate::WebTarget;

/// What the shell should do with a top-level page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TopLevelPolicy {
    /// Show it in the window.
    Allow,
    /// Open it in the system browser and keep the window where it was.
    OpenExternally,
    /// Neither show nor hand off (unknown schemes).
    Block,
}

/// Decide what to do with a top-level page at `scheme://host:port`.
/// `port` is the explicit or scheme-default port.
pub fn top_level_policy(
    target: Option<&WebTarget>,
    scheme: &str,
    host: Option<&str>,
    port: Option<u16>,
) -> TopLevelPolicy {
    if is_app_page(scheme, host) || is_daemon_page(target, scheme, host, port) {
        return TopLevelPolicy::Allow;
    }
    match scheme {
        "http" | "https" | "mailto" => TopLevelPolicy::OpenExternally,
        _ => TopLevelPolicy::Block,
    }
}

/// The bundled fallback page and Tauri's internal pages.
pub fn is_app_page(scheme: &str, host: Option<&str>) -> bool {
    match scheme {
        "tauri" | "asset" | "about" => true,
        "http" | "https" => host == Some("tauri.localhost"),
        _ => false,
    }
}

/// The daemon Web UI origin. A loopback target also matches the other
/// loopback spellings (`localhost`, `[::1]`) on the same port.
pub fn is_daemon_page(
    target: Option<&WebTarget>,
    scheme: &str,
    host: Option<&str>,
    port: Option<u16>,
) -> bool {
    let Some(target) = target else {
        return false;
    };
    let Some(host) = host.map(|host| host.trim_start_matches('[').trim_end_matches(']')) else {
        return false;
    };
    scheme == "http"
        && port == Some(target.port)
        && (host.eq_ignore_ascii_case(&target.host)
            || (target.is_loopback() && is_loopback_host(host)))
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loopback() -> WebTarget {
        WebTarget::loopback(8848)
    }

    #[test]
    fn fallback_and_internal_pages_are_allowed() {
        for (scheme, host) in [
            ("tauri", Some("localhost")),
            ("http", Some("tauri.localhost")),
            ("https", Some("tauri.localhost")),
            ("about", None),
            ("asset", Some("localhost")),
        ] {
            assert_eq!(
                top_level_policy(None, scheme, host, None),
                TopLevelPolicy::Allow,
                "{scheme}://{host:?}"
            );
        }
    }

    #[test]
    fn daemon_origin_is_allowed_including_loopback_aliases() {
        let target = loopback();
        for host in ["127.0.0.1", "localhost", "[::1]", "LOCALHOST"] {
            assert_eq!(
                top_level_policy(Some(&target), "http", Some(host), Some(8848)),
                TopLevelPolicy::Allow,
                "{host}"
            );
        }
    }

    #[test]
    fn other_ports_schemes_and_hosts_leave_the_window() {
        let target = loopback();
        for (scheme, host, port) in [
            ("http", Some("127.0.0.1"), Some(9000)),
            ("https", Some("127.0.0.1"), Some(8848)),
            ("https", Some("github.com"), Some(443)),
            ("http", Some("192.168.1.5"), Some(8848)),
            ("mailto", None, None),
        ] {
            assert_eq!(
                top_level_policy(Some(&target), scheme, host, port),
                TopLevelPolicy::OpenExternally,
                "{scheme}://{host:?}:{port:?}"
            );
        }
        assert_eq!(
            top_level_policy(Some(&target), "file", None, None),
            TopLevelPolicy::Block
        );
        assert_eq!(
            top_level_policy(Some(&target), "javascript", None, None),
            TopLevelPolicy::Block
        );
    }

    #[test]
    fn non_loopback_target_matches_only_its_host() {
        let target = WebTarget::from_bound("192.168.1.20", 9000).expect("target");
        assert!(is_daemon_page(
            Some(&target),
            "http",
            Some("192.168.1.20"),
            Some(9000)
        ));
        assert!(!is_daemon_page(
            Some(&target),
            "http",
            Some("127.0.0.1"),
            Some(9000)
        ));
    }

    #[test]
    fn nothing_is_the_daemon_before_it_is_found() {
        assert!(!is_daemon_page(None, "http", Some("127.0.0.1"), Some(8848)));
        assert_eq!(
            top_level_policy(None, "http", Some("127.0.0.1"), Some(8848)),
            TopLevelPolicy::OpenExternally
        );
    }
}
