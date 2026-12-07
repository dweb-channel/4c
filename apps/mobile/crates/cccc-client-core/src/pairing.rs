//! Pairing payload: what the desktop/Web UI shows as a QR code and the
//! phone scans. Format (v1), a single URL so any QR scanner degrades
//! gracefully:
//!
//! `cccc://pair?v=1&endpoint=<url-encoded https origin>&token=<access token>&name=<label>`
//!
//! The token is an existing daemon access token (Bearer auth, see
//! `crates/cccc-web/src/auth.rs`); pairing mints nothing new. The payload
//! is a bearer credential: treat a screenshot of the QR like a password.

use std::fmt;

/// Longest accepted payload. A QR code at a scannable density holds far
/// less; anything longer is not ours.
const MAX_PAYLOAD_BYTES: usize = 2048;
/// Access tokens are short opaque strings; bound them so a hostile payload
/// cannot stuff megabytes into secure storage.
const MAX_TOKEN_BYTES: usize = 512;
const MAX_NAME_CHARS: usize = 80;

fn parse_port(raw: &str) -> Result<u16, PairingError> {
    let port: u16 = raw.parse().map_err(|_| PairingError::BadEndpoint)?;
    if port == 0 {
        return Err(PairingError::BadEndpoint);
    }
    Ok(port)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// Normalized origin: `https://host[:port]`, no path/query/fragment.
    origin: String,
}

impl Endpoint {
    pub fn parse(raw: &str) -> Result<Self, PairingError> {
        let raw = raw.trim();
        // Remote access reaches the daemon through a tunnel (Cloudflare
        // Tunnel / Tailscale / Connect), all of which terminate TLS.
        // Plain http would send the bearer token in clear text, so only
        // loopback http is accepted (emulator / USB-forwarded dev).
        let (scheme, rest) = raw.split_once("://").ok_or(PairingError::BadEndpoint)?;
        if scheme != "https" && scheme != "http" {
            return Err(PairingError::BadEndpoint);
        }
        if rest.is_empty()
            || rest.contains(['/', '?', '#', '@', '\\'])
            || rest.chars().any(char::is_whitespace)
        {
            return Err(PairingError::BadEndpoint);
        }
        // A bracketed IPv6 host contains colons of its own, so the port
        // split must respect the brackets: `[::1]` and `[::1]:8848` are
        // both origins, and neither may fall into the hostname path.
        let (host, port) = if let Some(after_bracket) = rest.strip_prefix('[') {
            let (inside, tail) = after_bracket
                .split_once(']')
                .ok_or(PairingError::BadEndpoint)?;
            if inside.is_empty()
                || !inside
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'))
            {
                return Err(PairingError::BadEndpoint);
            }
            let port = match tail {
                "" => None,
                _ => Some(parse_port(
                    tail.strip_prefix(':').ok_or(PairingError::BadEndpoint)?,
                )?),
            };
            (format!("[{inside}]"), port)
        } else {
            let (host, port) = match rest.rsplit_once(':') {
                Some((host, port)) if !host.is_empty() && !port.is_empty() => {
                    (host, Some(parse_port(port)?))
                }
                _ => (rest, None),
            };
            // DNS labels: non-empty, alphanumeric/hyphen, no leading or
            // trailing hyphen. This refuses "..", "a..b", "-x", and ":"
            // shapes that a character whitelist alone would wave through
            // to fail later, less clearly, in the transport.
            let valid_host = !host.is_empty()
                && host.split('.').all(|label| {
                    !label.is_empty()
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                });
            if !valid_host {
                return Err(PairingError::BadEndpoint);
            }
            (host.to_owned(), port)
        };
        let host = host.as_str();
        let loopback = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
        if scheme == "http" && !loopback {
            return Err(PairingError::InsecureEndpoint);
        }
        let origin = match port {
            Some(port) => format!("{scheme}://{host}:{port}"),
            None => format!("{scheme}://{host}"),
        };
        Ok(Self { origin })
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.origin, path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    pub endpoint: Endpoint,
    pub token: String,
    pub name: String,
}

impl Pairing {
    pub fn parse(payload: &str) -> Result<Self, PairingError> {
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(PairingError::TooLarge);
        }
        let query = payload
            .trim()
            .strip_prefix("cccc://pair?")
            .ok_or(PairingError::NotPairing)?;
        let mut version = None;
        let mut endpoint = None;
        let mut token = None;
        let mut name = String::new();
        let mut seen_name = false;
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').ok_or(PairingError::Malformed)?;
            let value = percent_decode(value)?;
            // A duplicated key is ambiguous about which value pairs;
            // refuse it for the same reason unknown keys are refused.
            match key {
                "v" if version.is_none() => version = Some(value),
                "endpoint" if endpoint.is_none() => endpoint = Some(value),
                "token" if token.is_none() => token = Some(value),
                "name" if !seen_name => {
                    seen_name = true;
                    name = value;
                }
                // Unknown keys are refused, not ignored: a future field
                // could change meaning, and silently dropping it would
                // pair against semantics we do not understand.
                _ => return Err(PairingError::Malformed),
            }
        }
        if version.as_deref() != Some("1") {
            return Err(PairingError::UnsupportedVersion);
        }
        let endpoint = Endpoint::parse(&endpoint.ok_or(PairingError::Malformed)?)?;
        let token = token.ok_or(PairingError::Malformed)?;
        if token.is_empty()
            || token.len() > MAX_TOKEN_BYTES
            || token.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(PairingError::BadToken);
        }
        let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
        Ok(Self {
            endpoint,
            token,
            name,
        })
    }
}

fn percent_decode(value: &str) -> Result<String, PairingError> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = bytes.get(i + 1..i + 3).ok_or(PairingError::Malformed)?;
                let hex = std::str::from_utf8(hex).map_err(|_| PairingError::Malformed)?;
                out.push(u8::from_str_radix(hex, 16).map_err(|_| PairingError::Malformed)?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| PairingError::Malformed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingError {
    NotPairing,
    UnsupportedVersion,
    Malformed,
    TooLarge,
    BadEndpoint,
    InsecureEndpoint,
    BadToken,
}

impl fmt::Display for PairingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::NotPairing => "not a 4C pairing code",
            Self::UnsupportedVersion => "pairing code version is not supported; update the app",
            Self::Malformed => "pairing code is malformed",
            Self::TooLarge => "pairing code is too large",
            Self::BadEndpoint => "pairing endpoint is not a valid origin",
            Self::InsecureEndpoint => {
                "pairing endpoint must use https (http is only allowed for loopback)"
            }
            Self::BadToken => "pairing token is invalid",
        };
        f.write_str(message)
    }
}

impl std::error::Error for PairingError {}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str =
        "cccc://pair?v=1&endpoint=https%3A%2F%2Fhome.example.ts.net&token=tok_abc123&name=Home";

    #[test]
    fn parses_a_well_formed_payload() {
        let pairing = Pairing::parse(GOOD).expect("valid payload");
        assert_eq!(pairing.endpoint.origin(), "https://home.example.ts.net");
        assert_eq!(pairing.token, "tok_abc123");
        assert_eq!(pairing.name, "Home");
    }

    #[test]
    fn refuses_plain_http_remote_endpoints() {
        let payload = GOOD.replace("https%3A", "http%3A");
        assert_eq!(
            Pairing::parse(&payload),
            Err(PairingError::InsecureEndpoint)
        );
    }

    #[test]
    fn allows_loopback_http_for_dev() {
        let endpoint = Endpoint::parse("http://127.0.0.1:8848").expect("loopback");
        assert_eq!(endpoint.origin(), "http://127.0.0.1:8848");
    }

    #[test]
    fn refuses_userinfo_paths_and_unknown_keys() {
        for bad in [
            "https://user@evil.example",
            "https://evil.example/path",
            "https://evil.example?x=1",
            "javascript://evil.example",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            Pairing::parse(&format!("{GOOD}&admin=1")),
            Err(PairingError::Malformed)
        );
    }

    #[test]
    fn bracketed_ipv6_hosts_parse_with_and_without_port() {
        for (raw, origin) in [
            ("http://[::1]", "http://[::1]"),
            ("http://[::1]:8848", "http://[::1]:8848"),
            ("https://[2001:db8::1]", "https://[2001:db8::1]"),
        ] {
            assert_eq!(
                Endpoint::parse(raw).expect("ipv6 origin").origin(),
                origin,
                "{raw}"
            );
        }
        // Plain http to a non-loopback IPv6 host is still refused.
        assert_eq!(
            Endpoint::parse("http://[2001:db8::1]"),
            Err(PairingError::InsecureEndpoint)
        );
    }

    #[test]
    fn refuses_malformed_hosts_and_duplicate_keys() {
        for bad in [
            "https://..",
            "https://a..b",
            "https://-bad.example",
            "https://bad-.example",
            "https://:",
            "https://[::1",
            "https://[::1]extra",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            Pairing::parse(&format!("{GOOD}&token=tok_other")),
            Err(PairingError::Malformed)
        );
    }

    #[test]
    fn refuses_wrong_version_and_oversized_payloads() {
        assert_eq!(
            Pairing::parse(&GOOD.replace("v=1", "v=2")),
            Err(PairingError::UnsupportedVersion)
        );
        assert_eq!(
            Pairing::parse(&"x".repeat(MAX_PAYLOAD_BYTES + 1)),
            Err(PairingError::TooLarge)
        );
    }

    #[test]
    fn refuses_whitespace_tokens_and_bad_percent_escapes() {
        assert_eq!(
            Pairing::parse(&GOOD.replace("tok_abc123", "tok%20abc")),
            Err(PairingError::BadToken)
        );
        assert_eq!(
            Pairing::parse(&GOOD.replace("Home", "%zz")),
            Err(PairingError::Malformed)
        );
    }
}
