//! Web UI branding (product name and icon) the shell mirrors natively.
//!
//! The daemon serves the branding settings at the public
//! `GET /api/v1/branding` and a PNG app icon at `/apple-touch-icon.png`
//! (a redirect to the custom PNG logo/favicon, or the default logo). The
//! shell polls the cheap JSON, and only refetches the icon when
//! `updated_at` changes.

use std::io;
use std::time::Duration;

use crate::{WebTarget, http_get};

/// Product name the daemon reports when none is configured.
pub const DEFAULT_PRODUCT_NAME: &str = "CCCC";
/// Path of the daemon's PNG app icon.
pub const APP_ICON_PATH: &str = "/apple-touch-icon.png";

const BRANDING_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_BRANDING_BYTES: usize = 64 * 1024;
/// Icons bigger than this are not app icons; skip rather than decode.
pub const MAX_ICON_BYTES: usize = 2 * 1024 * 1024;

/// Branding settings relevant to the native window.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Branding {
    /// Configured product name, or [`DEFAULT_PRODUCT_NAME`].
    pub product_name: String,
    /// Changes whenever any branding setting or asset changes.
    pub updated_at: Option<String>,
    /// Whether a custom logo or favicon is configured. Without one the
    /// shell keeps its bundled app icon.
    pub has_custom_icon: bool,
}

impl Branding {
    /// Window title: the configured name, or `default_title` when the
    /// product name was never customized.
    pub fn window_title<'a>(&'a self, default_title: &'a str) -> &'a str {
        if self.product_name == DEFAULT_PRODUCT_NAME {
            default_title
        } else {
            &self.product_name
        }
    }
}

/// Parse the `GET /api/v1/branding` success envelope.
pub fn parse_branding(body: &[u8]) -> Option<Branding> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    if value.get("ok") != Some(&serde_json::Value::Bool(true)) {
        return None;
    }
    let branding = value.get("result")?.get("branding")?;
    let product_name = branding
        .get("product_name")
        .and_then(serde_json::Value::as_str)
        .map(|name| name.trim().chars().take(120).collect::<String>())
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
        .unwrap_or_else(|| DEFAULT_PRODUCT_NAME.to_owned());
    let updated_at = branding
        .get("updated_at")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let flag = |key: &str| {
        branding
            .get(key)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    };
    Some(Branding {
        product_name,
        updated_at,
        has_custom_icon: flag("has_custom_logo_icon") || flag("has_custom_favicon"),
    })
}

/// Read the branding settings from the Web UI at `target`.
pub fn fetch_branding(target: &WebTarget) -> io::Result<Branding> {
    let response = http_get(
        target,
        "/api/v1/branding",
        MAX_BRANDING_BYTES,
        BRANDING_TIMEOUT,
    )?;
    if response.status != 200 {
        return Err(io::Error::other(format!(
            "branding returned HTTP {}",
            response.status
        )));
    }
    parse_branding(&response.body)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unexpected branding payload"))
}

/// Fetch the PNG app icon, following at most one same-origin redirect.
pub fn fetch_app_icon(target: &WebTarget) -> io::Result<Vec<u8>> {
    let mut path = APP_ICON_PATH.to_owned();
    for _ in 0..2 {
        let response = http_get(target, &path, MAX_ICON_BYTES, BRANDING_TIMEOUT)?;
        match response.status {
            200 => {
                if response.content_type.as_deref() != Some("image/png")
                    || !response.body.starts_with(b"\x89PNG\r\n\x1a\n")
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "app icon is not a PNG",
                    ));
                }
                return Ok(response.body);
            }
            301 | 302 | 303 | 307 | 308 => {
                path = same_origin_path(response.location.as_deref()).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "icon redirect leaves the daemon",
                    )
                })?;
            }
            status => {
                return Err(io::Error::other(format!("app icon returned HTTP {status}")));
            }
        }
    }
    Err(io::Error::other("too many icon redirects"))
}

/// Accept only absolute paths on the same origin as redirect targets.
fn same_origin_path(location: Option<&str>) -> Option<String> {
    let location = location?.trim();
    (location.starts_with('/')
        && !location.starts_with("//")
        && !location
            .chars()
            .any(|c| c.is_whitespace() || c.is_control()))
    .then(|| location.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branding_envelope_parses_name_and_revision() {
        let body = br#"{"ok":true,"result":{"branding":{"product_name":" Acme Ops ","logo_icon_url":"/x","updated_at":"2026-12-07T00:00:00Z"}}}"#;
        let branding = parse_branding(body).expect("branding");
        assert_eq!(branding.product_name, "Acme Ops");
        assert_eq!(branding.updated_at.as_deref(), Some("2026-12-07T00:00:00Z"));
        assert_eq!(branding.window_title("4C"), "Acme Ops");
        assert!(!branding.has_custom_icon);
        let custom = parse_branding(
            br#"{"ok":true,"result":{"branding":{"product_name":"X","has_custom_favicon":true}}}"#,
        )
        .expect("branding");
        assert!(custom.has_custom_icon);
    }

    #[test]
    fn default_or_unusable_names_keep_the_shell_title() {
        for body in [
            br#"{"ok":true,"result":{"branding":{"product_name":"CCCC"}}}"#.as_slice(),
            br#"{"ok":true,"result":{"branding":{"product_name":"   "}}}"#.as_slice(),
            br#"{"ok":true,"result":{"branding":{"product_name":"a\nb"}}}"#.as_slice(),
            br#"{"ok":true,"result":{"branding":{}}}"#.as_slice(),
        ] {
            let branding = parse_branding(body).expect("branding");
            assert_eq!(branding.window_title("4C"), "4C");
            assert_eq!(branding.updated_at, None);
        }
    }

    #[test]
    fn foreign_payloads_are_rejected() {
        for body in [
            b"<html></html>".as_slice(),
            br#"{"ok":false,"error":{}}"#.as_slice(),
            br#"{"ok":true,"result":{}}"#.as_slice(),
        ] {
            assert_eq!(parse_branding(body), None);
        }
    }

    #[test]
    fn redirects_must_stay_on_the_daemon() {
        assert_eq!(
            same_origin_path(Some("/api/v1/branding/assets/logo_icon?v=1")).as_deref(),
            Some("/api/v1/branding/assets/logo_icon?v=1")
        );
        for location in [
            None,
            Some("https://evil.example/x.png"),
            Some("//evil.example/x.png"),
            Some("relative.png"),
            Some("/a b"),
        ] {
            assert_eq!(same_origin_path(location), None, "{location:?}");
        }
    }
}
