use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Uri, header};
use std::net::SocketAddr;

/// What identifies the browser and the address it opened. Taken from the request that opened
/// the route, which the browser itself signed with its cookie and origin; a request inside the
/// route can never set these.
#[derive(Clone)]
pub(super) struct Base {
    headers: HeaderMap,
}

const CARRIED: [&str; 14] = [
    "host",
    "cookie",
    "origin",
    "user-agent",
    "accept-language",
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-real-ip",
    "cf-connecting-ip",
    "sec-fetch-site",
    "sec-ch-ua-mobile",
    "sec-ch-ua-platform",
];

impl Base {
    pub(super) fn from_offer(offer: &HeaderMap, uri: &Uri) -> Self {
        let mut headers = HeaderMap::new();
        for name in CARRIED {
            for value in offer.get_all(name) {
                headers.append(HeaderName::from_static(name), value.clone());
            }
        }
        // HTTP/2 names the host in the request target instead.
        if !headers.contains_key(header::HOST)
            && let Some(host) = uri.authority()
            && let Ok(value) = HeaderValue::from_str(host.as_str())
        {
            headers.insert(header::HOST, value);
        }
        Self { headers }
    }

    /// `peer` is the device on the network. A request that came through the route is never
    /// "this computer", even when the browser runs here: passwordless local access belongs to
    /// the loopback address alone.
    pub(super) fn apply(&self, headers: &mut HeaderMap, peer: SocketAddr) {
        for name in CARRIED {
            headers.remove(name);
        }
        for (name, value) in &self.headers {
            headers.append(name.clone(), value.clone());
        }
        if !headers.contains_key("x-forwarded-for")
            && let Ok(value) = HeaderValue::from_str(&peer.ip().to_string())
        {
            headers.insert("x-forwarded-for", value);
        }
    }

    pub(super) fn peer_info(peer: SocketAddr) -> ConnectInfo<SocketAddr> {
        ConnectInfo(peer)
    }
}

/// Headers page JavaScript may set. A browser refuses the others in `fetch`, and so does this.
pub(super) fn page_may_set(name: &HeaderName) -> bool {
    let text = name.as_str();
    !(CARRIED.contains(&text)
        || text.starts_with("sec-")
        || text.starts_with("proxy-")
        || text.starts_with("x-forwarded-")
        || text.starts_with("cf-")
        || [
            header::CONNECTION,
            header::CONTENT_LENGTH,
            header::TRANSFER_ENCODING,
            header::UPGRADE,
            header::REFERER,
            header::TE,
            header::TRAILER,
            header::EXPECT,
            header::VIA,
            // The route has no compression of its own to undo.
            header::ACCEPT_ENCODING,
        ]
        .contains(name))
}
