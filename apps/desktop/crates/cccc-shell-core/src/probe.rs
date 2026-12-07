//! Readiness probing for the daemon Web UI.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use crate::WebTarget;

/// Overall budget for one probe exchange. The daemon is on loopback, so a
/// healthy answer arrives in milliseconds; 800ms is generous headroom that
/// still keeps the readiness poll responsive.
const PROBE_TIMEOUT: Duration = Duration::from_millis(800);
const MAX_PROBE_RESPONSE_BYTES: usize = 8192;

/// Transport used by the Web UI readiness probe.
///
/// The production transport is a short-lived loopback TCP connection. Tests
/// inject a fake transport so request construction and response parsing can
/// be verified without opening sockets.
pub trait ProbeTransport {
    /// Send `request` to `address` and return the response bytes.
    fn exchange(
        &self,
        address: SocketAddr,
        request: &[u8],
        timeout: Duration,
    ) -> io::Result<Vec<u8>>;
}

/// TCP transport for the production readiness probe.
#[derive(Clone, Copy, Debug, Default)]
pub struct TcpProbeTransport;

impl ProbeTransport for TcpProbeTransport {
    fn exchange(
        &self,
        address: SocketAddr,
        request: &[u8],
        timeout: Duration,
    ) -> io::Result<Vec<u8>> {
        exchange_limited(address, request, timeout, MAX_PROBE_RESPONSE_BYTES)
    }
}

/// One HTTP/1.0 exchange with a single deadline and a response cap.
fn exchange_limited(
    address: SocketAddr,
    request: &[u8],
    timeout: Duration,
    max_bytes: usize,
) -> io::Result<Vec<u8>> {
    // One deadline for the whole exchange, not per operation: a
    // service that drips one byte just inside each read timeout must
    // not stall the probe (and with it the readiness loop) forever.
    let deadline = Instant::now() + timeout;
    let mut stream = TcpStream::connect_timeout(&address, remaining(deadline)?)?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(remaining(deadline)?))?;
    stream.write_all(request)?;

    let mut response = Vec::new();
    let mut buffer = [0_u8; 8192];
    while response.len() < max_bytes {
        stream.set_read_timeout(Some(remaining(deadline)?))?;
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                let remaining = max_bytes - response.len();
                response.extend_from_slice(&buffer[..count.min(remaining)]);
            }
            Err(_) if !response.is_empty() => break,
            Err(error) => return Err(error),
        }
    }
    Ok(response)
}

/// Probe the daemon Web UI on `127.0.0.1:port`.
///
/// The probe uses the daemon's unauthenticated `/api/v1/ready` endpoint and
/// verifies the response body, so an unrelated HTTP service occupying the
/// port is not mistaken for 4C.
pub fn probe_web_ui(port: u16) -> bool {
    probe_web_ui_with_transport(port, &TcpProbeTransport)
}

/// Probe the daemon Web UI using an injected transport.
pub fn probe_web_ui_with_transport(port: u16, transport: &dyn ProbeTransport) -> bool {
    probe_target_with_transport(&WebTarget::loopback(port), transport)
}

/// Probe the daemon Web UI at `target` (see [`probe_web_ui`]).
pub fn probe_target(target: &WebTarget) -> bool {
    probe_target_with_transport(target, &TcpProbeTransport)
}

/// Probe `target` using an injected transport.
pub fn probe_target_with_transport(target: &WebTarget, transport: &dyn ProbeTransport) -> bool {
    let Some(address) = target.socket_addr() else {
        return false;
    };
    let request = get_request(target, "/api/v1/ready");
    transport
        .exchange(address, request.as_bytes(), PROBE_TIMEOUT)
        .is_ok_and(|response| parse_probe_response(&response))
}

fn get_request(target: &WebTarget, path: &str) -> String {
    format!(
        "GET {path} HTTP/1.0\r\n\
         Host: {}\r\n\
         Accept: application/json\r\n\
         User-Agent: cccc-desktop-shell\r\n\
         Connection: close\r\n\
         \r\n",
        target.authority()
    )
}

/// A small HTTP response read by [`http_get`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpResponse {
    /// Status code.
    pub status: u16,
    /// `Content-Type`, lowercased, without parameters.
    pub content_type: Option<String>,
    /// `Location` header, for redirects.
    pub location: Option<String>,
    /// Decoded body.
    pub body: Vec<u8>,
}

/// `GET path` on `target`, buffering at most `max_bytes` of response.
///
/// For small loopback reads (branding, icons). A response over the cap is
/// an error, never a silently shortened body.
pub fn http_get(
    target: &WebTarget,
    path: &str,
    max_bytes: usize,
    timeout: Duration,
) -> io::Result<HttpResponse> {
    let address = target
        .socket_addr()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Web UI address did not resolve"))?;
    let request = get_request(target, path);
    // One extra byte tells "exactly max_bytes" from "truncated".
    let raw = exchange_limited(address, request.as_bytes(), timeout, max_bytes + 1)?;
    if raw.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "response too large",
        ));
    }
    parse_http_response(&raw)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "malformed HTTP response"))
}

/// Parse a complete HTTP/1.x response.
pub fn parse_http_response(response: &[u8]) -> Option<HttpResponse> {
    let (headers, body) = split_response(response)?;
    let status_line = headers.split(|byte| *byte == b'\n').next()?;
    let status_line = String::from_utf8_lossy(status_line);
    let mut parts = status_line.split_whitespace();
    if !parts.next()?.starts_with("HTTP/") {
        return None;
    }
    let status = parts.next()?.parse::<u16>().ok()?;
    let body = if is_chunked(headers) {
        decode_chunked(body)?
    } else {
        body.to_vec()
    };
    Some(HttpResponse {
        status,
        content_type: header(headers, "content-type").map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        }),
        location: header(headers, "location"),
        body,
    })
}

fn header(headers: &[u8], name: &str) -> Option<String> {
    String::from_utf8_lossy(headers)
        .lines()
        .skip(1)
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
}

/// Parse an HTTP response from `/api/v1/ready`.
///
/// A ready response is HTTP 200 whose body is the standard success
/// envelope with `"web":"ready"` in the result. The body is parsed as
/// JSON rather than substring-matched, so an unrelated service that
/// merely quotes those strings is not mistaken for 4C.
pub fn parse_probe_response(response: &[u8]) -> bool {
    let Some(response) = parse_http_response(response) else {
        return false;
    };
    if response.status != 200 {
        return false;
    }
    let Ok(envelope) = serde_json::from_slice::<serde_json::Value>(&response.body) else {
        return false;
    };
    envelope.get("ok") == Some(&serde_json::Value::Bool(true))
        && envelope
            .get("result")
            .and_then(|result| result.get("web"))
            .and_then(serde_json::Value::as_str)
            == Some("ready")
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "probe deadline elapsed"))
}

fn is_chunked(headers: &[u8]) -> bool {
    String::from_utf8_lossy(headers).lines().any(|line| {
        let mut parts = line.splitn(2, ':');
        matches!(parts.next(), Some(name) if name.trim().eq_ignore_ascii_case("transfer-encoding"))
            && matches!(parts.next(), Some(value) if value
                    .split(',')
                    .any(|coding| coding.trim().eq_ignore_ascii_case("chunked")))
    })
}

fn decode_chunked(body: &[u8]) -> Option<Vec<u8>> {
    let mut decoded = Vec::new();
    let mut rest = body;
    loop {
        let line_end = find(rest, b"\r\n")?;
        let size_text = std::str::from_utf8(&rest[..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Some(decoded);
        }
        let chunk_end = size.checked_add(2)?;
        if rest.len() < chunk_end || &rest[size..chunk_end] != b"\r\n" {
            return None;
        }
        decoded.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

fn split_response(response: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(index) = find(response, b"\r\n\r\n") {
        return Some((&response[..index], &response[index + 4..]));
    }
    let index = find(response, b"\n\n")?;
    Some((&response[..index], &response[index + 2..]))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FakeTransport {
        response: io::Result<Vec<u8>>,
        calls: RefCell<Vec<(SocketAddr, String, Duration)>>,
    }

    impl FakeTransport {
        fn returning(response: &[u8]) -> Self {
            Self {
                response: Ok(response.to_vec()),
                calls: RefCell::new(Vec::new()),
            }
        }

        fn failing() -> Self {
            Self {
                response: Err(io::Error::new(io::ErrorKind::ConnectionRefused, "refused")),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl ProbeTransport for FakeTransport {
        fn exchange(
            &self,
            address: SocketAddr,
            request: &[u8],
            timeout: Duration,
        ) -> io::Result<Vec<u8>> {
            self.calls.borrow_mut().push((
                address,
                String::from_utf8_lossy(request).into_owned(),
                timeout,
            ));
            match &self.response {
                Ok(response) => Ok(response.clone()),
                Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
            }
        }
    }

    #[test]
    fn probe_requests_ready_endpoint_on_loopback() {
        let transport = FakeTransport::returning(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"ok\":true,\"result\":{\"web\":\"ready\"}}",
        );

        assert!(probe_web_ui_with_transport(9001, &transport));

        let calls = transport.calls.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, SocketAddr::from(([127, 0, 0, 1], 9001)));
        assert!(calls[0].1.starts_with("GET /api/v1/ready HTTP/1.0\r\n"));
        assert!(calls[0].1.contains("Host: 127.0.0.1:9001\r\n"));
        assert_eq!(calls[0].2, PROBE_TIMEOUT);
    }

    #[test]
    fn probe_transport_failure_is_not_ready() {
        let transport = FakeTransport::failing();
        assert!(!probe_web_ui_with_transport(8848, &transport));
    }

    #[test]
    fn ready_response_allows_json_whitespace_and_lf_headers() {
        let response = b"HTTP/1.1 200 OK\nContent-Type: application/json\n\n{ \"ok\" : true, \"result\" : { \"web\" : \"ready\" } }";
        assert!(parse_probe_response(response));
    }

    #[test]
    fn non_200_response_is_not_ready() {
        let response =
            b"HTTP/1.1 503 Service Unavailable\r\n\r\n{\"ok\":true,\"result\":{\"web\":\"ready\"}}";
        assert!(!parse_probe_response(response));
    }

    #[test]
    fn unrelated_http_service_is_not_ready() {
        let response = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html>hello</html>";
        assert!(!parse_probe_response(response));
    }

    #[test]
    fn quoted_ready_strings_are_not_ready() {
        // Substring matching would accept these; JSON parsing must not.
        for response in [
            b"HTTP/1.1 200 OK\r\n\r\n<html>{\"ok\":true,\"result\":{\"web\":\"ready\"}}</html>"
                .as_slice(),
            b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":trueish,\"result\":{\"web\":\"ready\"}}".as_slice(),
            b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":true,\"result\":{\"web\":\"ready-ish\"}}".as_slice(),
        ] {
            assert!(!parse_probe_response(response));
        }
    }

    #[test]
    fn chunked_ready_response_is_ready() {
        let body = br#"{"ok":true,"result":{"web":"ready"}}"#;
        let mut response = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        response.extend_from_slice(format!("{:x}\r\n", body.len()).as_bytes());
        response.extend_from_slice(body);
        response.extend_from_slice(b"\r\n0\r\n\r\n");
        assert!(parse_probe_response(&response));
    }

    #[test]
    fn oversized_chunk_size_is_not_ready_instead_of_overflowing() {
        // usize::MAX as a chunk size must not panic on size + 2.
        let response = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n",
            usize::MAX
        );
        assert!(!parse_probe_response(response.as_bytes()));
    }

    #[test]
    fn probe_deadline_remaining_expires() {
        assert!(remaining(Instant::now() + Duration::from_secs(5)).is_ok());
        assert!(remaining(Instant::now() - Duration::from_secs(1)).is_err());
    }

    #[test]
    fn http_response_exposes_status_type_location_and_body() {
        let response = parse_http_response(
            b"HTTP/1.1 307 Temporary Redirect\r\nContent-Type: Image/PNG; q=1\r\nLocation: /ui/logo.png\r\n\r\nbody",
        )
        .expect("response");
        assert_eq!(response.status, 307);
        assert_eq!(response.content_type.as_deref(), Some("image/png"));
        assert_eq!(response.location.as_deref(), Some("/ui/logo.png"));
        assert_eq!(response.body, b"body");
    }

    #[test]
    fn probe_uses_the_target_authority() {
        let transport = FakeTransport::returning(
            b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":true,\"result\":{\"web\":\"ready\"}}",
        );
        let target = WebTarget::from_bound("::1", 9100).expect("target");
        assert!(probe_target_with_transport(&target, &transport));
        let calls = transport.calls.borrow();
        assert_eq!(
            calls[0].0,
            SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], 9100))
        );
        assert!(calls[0].1.contains("Host: [::1]:9100\r\n"));
    }

    #[test]
    fn incomplete_ready_envelope_is_not_ready() {
        for response in [
            b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":true,\"result\":{}}".as_slice(),
            b"HTTP/1.1 200 OK\r\n\r\n{\"result\":{\"web\":\"ready\"}}".as_slice(),
            b"not http".as_slice(),
            b"".as_slice(),
        ] {
            assert!(!parse_probe_response(response));
        }
    }
}
