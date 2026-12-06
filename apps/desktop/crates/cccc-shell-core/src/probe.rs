//! Readiness probing for the daemon Web UI.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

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
        let mut stream = TcpStream::connect_timeout(&address, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        stream.write_all(request)?;

        let mut response = Vec::new();
        let mut buffer = [0_u8; 1024];
        while response.len() < MAX_PROBE_RESPONSE_BYTES {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    let remaining = MAX_PROBE_RESPONSE_BYTES - response.len();
                    response.extend_from_slice(&buffer[..count.min(remaining)]);
                }
                Err(_) if !response.is_empty() => break,
                Err(error) => return Err(error),
            }
        }
        Ok(response)
    }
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
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let request = format!(
        "GET /api/v1/ready HTTP/1.0\r\n\
         Host: 127.0.0.1:{port}\r\n\
         Accept: application/json\r\n\
         User-Agent: cccc-desktop-shell\r\n\
         Connection: close\r\n\
         \r\n"
    );
    transport
        .exchange(address, request.as_bytes(), PROBE_TIMEOUT)
        .is_ok_and(|response| parse_probe_response(&response))
}

/// Parse an HTTP response from `/api/v1/ready`.
///
/// A ready response is HTTP 200 with the standard success envelope and
/// `"web":"ready"` in the result. Whitespace in the JSON body is ignored.
pub fn parse_probe_response(response: &[u8]) -> bool {
    let Some((headers, body)) = split_response(response) else {
        return false;
    };
    let Some(status_line) = headers.split(|byte| *byte == b'\n').next() else {
        return false;
    };
    let status_line = String::from_utf8_lossy(status_line);
    let mut parts = status_line.split_whitespace();
    let Some(version) = parts.next() else {
        return false;
    };
    let Some(status) = parts.next() else {
        return false;
    };
    if !version.starts_with("HTTP/") || status != "200" {
        return false;
    }

    let compact_body: Vec<u8> = body
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    contains(&compact_body, br#""ok":true"#) && contains(&compact_body, br#""web":"ready""#)
}

fn split_response(response: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(index) = find(response, b"\r\n\r\n") {
        return Some((&response[..index], &response[index + 4..]));
    }
    let index = find(response, b"\n\n")?;
    Some((&response[..index], &response[index + 2..]))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    find(haystack, needle).is_some()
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
