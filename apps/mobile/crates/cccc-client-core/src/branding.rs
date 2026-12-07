//! Branding of the paired daemon (`GET /api/v1/branding`, see
//! `crates/cccc-web/src/routes/system_branding.rs`): the product name and
//! logo the user configured, shown in the app header.
//!
//! The OS launcher icon is fixed at build time and does not follow these
//! settings. The logo is fetched by the shell (never by the webview, which
//! holds no token) and handed over as a size-capped `data:` URL.

use serde_json::Value;

use crate::pairing::Pairing;
use crate::requests::{HttpRequest, authorized};

/// Largest logo the shell will accept. A header logo is a few KiB; the
/// cap keeps a hostile or misconfigured endpoint from filling memory.
pub const MAX_LOGO_BYTES: usize = 512 * 1024;

/// Bounded so a hostile endpoint cannot push a huge header string.
const MAX_PRODUCT_NAME_CHARS: usize = 80;
const MAX_ASSET_PATH_BYTES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branding {
    pub product_name: String,
    /// Same-origin path of the logo (`/ui/logo.svg` or a custom asset).
    pub logo_icon_path: Option<String>,
    /// Changes whenever the user edits branding; `None` for defaults.
    pub updated_at: Option<String>,
}

pub fn branding_request(pairing: &Pairing) -> HttpRequest {
    authorized(pairing, "GET", "/api/v1/branding", None)
}

/// Parse the branding envelope. Anything that is not a well-formed
/// response yields `None`, and the app keeps its built-in header.
pub fn parse_branding(body: &Value) -> Option<Branding> {
    if body.get("ok").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let branding = body.get("result")?.get("branding")?;
    let product_name: String = branding
        .get("product_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())?
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_PRODUCT_NAME_CHARS)
        .collect();
    let logo_icon_path = branding
        .get("logo_icon_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|path| is_logo_path(path))
        .map(str::to_owned);
    let updated_at = branding
        .get("updated_at")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Some(Branding {
        product_name,
        logo_icon_path,
        updated_at,
    })
}

/// Only same-origin paths under the daemon's branding asset routes are
/// fetched with the bearer token. An absolute or protocol-relative URL
/// would carry the token to another host; a path elsewhere on the daemon
/// is not a logo.
fn is_logo_path(path: &str) -> bool {
    path.len() <= MAX_ASSET_PATH_BYTES
        && (path.starts_with("/api/v1/branding/assets/") || path.starts_with("/ui/"))
        && !path.contains("..")
        && !path.contains(['\\', '#', '@'])
        && !path.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn logo_request(pairing: &Pairing, branding: &Branding) -> Option<HttpRequest> {
    let path = branding.logo_icon_path.as_deref()?;
    is_logo_path(path).then(|| authorized(pairing, "GET", path, None))
}

/// Normalize a response `Content-Type` to an image media type the webview
/// may show, or `None` to refuse the body.
pub fn logo_media_type(content_type: &str) -> Option<&'static str> {
    let media = content_type.split(';').next()?.trim().to_ascii_lowercase();
    match media.as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        "image/svg+xml" => Some("image/svg+xml"),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some("image/x-icon"),
        _ => None,
    }
}

/// Build the `data:` URL handed to the webview. An `<img>` never runs
/// script from an SVG, so even a hostile SVG stays inert there.
pub fn logo_data_url(media_type: &'static str, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > MAX_LOGO_BYTES {
        return None;
    }
    Some(format!("data:{media_type};base64,{}", base64(bytes)))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if index <= chunk.len() {
                out.push(TABLE[((n >> shift) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pairing() -> Pairing {
        Pairing::parse("cccc://pair?v=1&endpoint=https%3A%2F%2Fhome.example&token=tok&name=Home")
            .expect("pairing")
    }

    #[test]
    fn parses_custom_and_default_branding() {
        let custom = parse_branding(&json!({"ok":true,"result":{"branding":{
            "product_name":" Acme ","logo_icon_url":"/api/v1/branding/assets/logo_icon?v=t1",
            "favicon_url":"/api/v1/branding/assets/favicon?v=t1","updated_at":"t1"}}}))
        .expect("branding");
        assert_eq!(custom.product_name, "Acme");
        assert_eq!(
            custom.logo_icon_path.as_deref(),
            Some("/api/v1/branding/assets/logo_icon?v=t1")
        );
        assert_eq!(custom.updated_at.as_deref(), Some("t1"));

        let default = parse_branding(&json!({"ok":true,"result":{"branding":{
            "product_name":"CCCC","logo_icon_url":"/ui/logo.svg","updated_at":null}}}))
        .expect("branding");
        assert_eq!(default.logo_icon_path.as_deref(), Some("/ui/logo.svg"));
        assert_eq!(default.updated_at, None);
    }

    #[test]
    fn foreign_bodies_and_off_origin_logos_are_refused() {
        assert_eq!(parse_branding(&json!({"branding":{}})), None);
        assert_eq!(
            parse_branding(&json!({"ok":true,"result":{"branding":{"product_name":"  "}}})),
            None
        );
        for path in [
            "https://evil.example/logo.png",
            "//evil.example/logo.png",
            "/api/v1/groups/x",
            "/ui/../api/v1/access-tokens",
            "/ui/logo.svg#x",
        ] {
            let branding = parse_branding(&json!({"ok":true,"result":{"branding":{
                "product_name":"Acme","logo_icon_url":path}}}))
            .expect("branding");
            assert_eq!(branding.logo_icon_path, None, "{path}");
            assert_eq!(logo_request(&pairing(), &branding), None, "{path}");
        }
    }

    #[test]
    fn logo_request_is_same_origin_with_bearer_auth() {
        let branding = Branding {
            product_name: "Acme".into(),
            logo_icon_path: Some("/api/v1/branding/assets/logo_icon?v=t1".into()),
            updated_at: Some("t1".into()),
        };
        let request = logo_request(&pairing(), &branding).expect("request");
        assert_eq!(
            request.url,
            "https://home.example/api/v1/branding/assets/logo_icon?v=t1"
        );
        assert_eq!(request.authorization, "Bearer tok");
        assert_eq!(
            branding_request(&pairing()).url,
            "https://home.example/api/v1/branding"
        );
    }

    #[test]
    fn only_image_media_types_become_data_urls() {
        assert_eq!(
            logo_media_type("image/PNG; charset=binary"),
            Some("image/png")
        );
        assert_eq!(logo_media_type("image/svg+xml"), Some("image/svg+xml"));
        for bad in ["text/html", "application/json", "", "image/svg"] {
            assert_eq!(logo_media_type(bad), None, "{bad}");
        }
        assert_eq!(
            logo_data_url("image/png", b"hello"),
            Some("data:image/png;base64,aGVsbG8=".into())
        );
        assert_eq!(
            logo_data_url("image/png", b"hi"),
            Some("data:image/png;base64,aGk=".into())
        );
        assert_eq!(
            logo_data_url("image/png", b"abc"),
            Some("data:image/png;base64,YWJj".into())
        );
        assert_eq!(logo_data_url("image/png", b""), None);
        assert_eq!(
            logo_data_url("image/png", &vec![0; MAX_LOGO_BYTES + 1]),
            None
        );
    }
}
