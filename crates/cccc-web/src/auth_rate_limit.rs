//! Lightweight in-memory sliding-window rate limiter for authentication failures.
//!
//! Protects credential verification endpoints (Bearer/Cookie/Device auth,
//! `/api/v1/web_access/exchange`, `/api/v1/devices/pairing/exchange`, and first
//! admin `bootstrap_token`) against brute-force guessing without penalizing
//! anonymous session checks or static/health endpoints.

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(60);
const MAX_FAILURES: usize = 10;
const MAX_BUCKETS: usize = 4096;
const MAX_IP_HEADER_CHARS: usize = 128;

#[derive(Debug)]
struct IpBucket {
    failures: VecDeque<Instant>,
    last_seen: Instant,
}

/// Sliding-window failed-authentication tracker keyed by source client IP.
#[derive(Debug)]
pub(crate) struct AuthFailureLimiter {
    window: Duration,
    max_failures: usize,
    max_buckets: usize,
    buckets: Mutex<HashMap<String, IpBucket>>,
}

impl Default for AuthFailureLimiter {
    fn default() -> Self {
        Self::new(WINDOW, MAX_FAILURES, MAX_BUCKETS)
    }
}

impl AuthFailureLimiter {
    pub(crate) fn new(window: Duration, max_failures: usize, max_buckets: usize) -> Self {
        Self {
            window,
            max_failures: max_failures.max(1),
            max_buckets: max_buckets.max(1),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Returns `Err(retry_after_secs)` if `key` has reached or exceeded the failure threshold.
    pub(crate) fn check(&self, key: Option<&str>) -> Result<(), u64> {
        self.check_at(key, Instant::now())
    }

    fn check_at(&self, key: Option<&str>, now: Instant) -> Result<(), u64> {
        let Some(key) = key.filter(|value| !value.is_empty()) else {
            return Ok(());
        };
        let Ok(mut buckets) = self.buckets.lock() else {
            return Ok(());
        };
        let Some(bucket) = buckets.get_mut(key) else {
            return Ok(());
        };
        prune_bucket(bucket, now, self.window);
        if bucket.failures.len() >= self.max_failures {
            let retry_after = retry_after_seconds(bucket, now, self.window);
            return Err(retry_after);
        }
        if bucket.failures.is_empty() {
            buckets.remove(key);
        }
        Ok(())
    }

    /// Records a failed authentication attempt for `key`.
    /// Returns `Some(retry_after_secs)` once the failure threshold is reached.
    pub(crate) fn record_failure(&self, key: Option<&str>) -> Option<u64> {
        self.record_failure_at(key, Instant::now())
    }

    fn record_failure_at(&self, key: Option<&str>, now: Instant) -> Option<u64> {
        let key = key.filter(|value| !value.is_empty())?;
        let Ok(mut buckets) = self.buckets.lock() else {
            return None;
        };
        if !buckets.contains_key(key) && buckets.len() >= self.max_buckets {
            evict_buckets(&mut buckets, now, self.window, self.max_buckets);
        }
        let bucket = buckets.entry(key.to_owned()).or_insert_with(|| IpBucket {
            failures: VecDeque::new(),
            last_seen: now,
        });
        prune_bucket(bucket, now, self.window);
        bucket.failures.push_back(now);
        bucket.last_seen = now;
        if bucket.failures.len() >= self.max_failures {
            Some(retry_after_seconds(bucket, now, self.window))
        } else {
            None
        }
    }

    /// Clears failure history for `key` after a successful authentication.
    pub(crate) fn clear(&self, key: Option<&str>) {
        let Some(key) = key.filter(|value| !value.is_empty()) else {
            return;
        };
        if let Ok(mut buckets) = self.buckets.lock() {
            buckets.remove(key);
        }
    }
}

fn prune_bucket(bucket: &mut IpBucket, now: Instant, window: Duration) {
    while bucket
        .failures
        .front()
        .is_some_and(|ts| now.saturating_duration_since(*ts) >= window)
    {
        bucket.failures.pop_front();
    }
}

fn retry_after_seconds(bucket: &IpBucket, now: Instant, window: Duration) -> u64 {
    let remaining = bucket
        .failures
        .front()
        .map(|oldest| window.saturating_sub(now.saturating_duration_since(*oldest)))
        .unwrap_or(window);
    remaining.as_secs().max(1)
}

fn evict_buckets(
    buckets: &mut HashMap<String, IpBucket>,
    now: Instant,
    window: Duration,
    max_buckets: usize,
) {
    buckets.retain(|_, bucket| {
        prune_bucket(bucket, now, window);
        !bucket.failures.is_empty()
    });
    while buckets.len() >= max_buckets {
        let oldest_key = buckets
            .iter()
            .min_by_key(|(_, bucket)| bucket.last_seen)
            .map(|(key, _)| key.clone());
        let Some(oldest_key) = oldest_key else {
            break;
        };
        buckets.remove(&oldest_key);
    }
}

/// Extracts client IP for rate-limiting.
///
/// Only trusts reverse-proxy headers (`CF-Connecting-IP`, `X-Real-IP`, first hop
/// of `X-Forwarded-For`) when the TCP peer is loopback (e.g. local `cloudflared`
/// or reverse proxy) or absent (isolated unit tests without `ConnectInfo`).
/// Direct non-loopback peers always use the socket IP so LAN/direct attackers
/// cannot spoof random forwarding headers to bypass 429 or exhaust the bucket cap.
pub(crate) fn extract_client_ip(headers: &HeaderMap, peer: Option<SocketAddr>) -> Option<String> {
    if let Some(addr) = peer {
        let canonical = addr.ip().to_canonical();
        if !canonical.is_loopback() {
            return Some(canonical.to_string());
        }
    }
    for name in ["cf-connecting-ip", "x-real-ip", "x-forwarded-for"] {
        if let Some(raw) = headers.get(name).and_then(|value| value.to_str().ok()) {
            let candidate = raw.split(',').next().unwrap_or_default().trim();
            if !candidate.is_empty()
                && candidate.len() <= MAX_IP_HEADER_CHARS
                && !candidate.chars().any(char::is_control)
            {
                return Some(candidate.to_owned());
            }
        }
    }
    peer.map(|addr| addr.ip().to_canonical().to_string())
}

pub(crate) fn rate_limited_response(retry_after_secs: u64) -> Response {
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        axum::Json(json!({
            "ok": false,
            "error": {
                "code": "auth_rate_limited",
                "message": "too many failed authentication attempts; retry later",
                "details": { "retry_after_seconds": retry_after_secs },
            },
        })),
    )
        .into_response();
    if let Ok(value) = HeaderValue::from_str(&retry_after_secs.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_threshold_clears_on_success_and_expires_after_window() {
        let limiter = AuthFailureLimiter::new(Duration::from_secs(60), 3, 2);
        let t0 = Instant::now();

        assert!(limiter.check_at(Some("203.0.113.1"), t0).is_ok());
        assert_eq!(limiter.record_failure_at(Some("203.0.113.1"), t0), None);
        assert_eq!(
            limiter.record_failure_at(Some("203.0.113.1"), t0 + Duration::from_secs(1)),
            None
        );
        let retry = limiter
            .record_failure_at(Some("203.0.113.1"), t0 + Duration::from_secs(2))
            .expect("3rd failure hits limit");
        assert!(retry >= 58);
        assert!(
            limiter
                .check_at(Some("203.0.113.1"), t0 + Duration::from_secs(3))
                .is_err()
        );

        // After sliding window expires, IP is admitted again.
        assert!(
            limiter
                .check_at(Some("203.0.113.1"), t0 + Duration::from_secs(61))
                .is_ok()
        );

        // Clearing resets failure counter immediately.
        for _ in 0..3 {
            limiter.record_failure_at(Some("203.0.113.2"), t0);
        }
        assert!(limiter.check_at(Some("203.0.113.2"), t0).is_err());
        limiter.clear(Some("203.0.113.2"));
        assert!(limiter.check_at(Some("203.0.113.2"), t0).is_ok());

        // None key is never rate-limited.
        for _ in 0..5 {
            assert_eq!(limiter.record_failure_at(None, t0), None);
        }
        assert!(limiter.check_at(None, t0).is_ok());
    }

    #[test]
    fn extracts_proxy_headers_in_priority_order_and_falls_back_to_peer_ip() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.7, 10.0.0.1"),
        );
        assert_eq!(
            extract_client_ip(&headers, None).as_deref(),
            Some("198.51.100.7")
        );
        headers.insert("x-real-ip", HeaderValue::from_static("198.51.100.8"));
        assert_eq!(
            extract_client_ip(&headers, None).as_deref(),
            Some("198.51.100.8")
        );
        headers.insert("cf-connecting-ip", HeaderValue::from_static("198.51.100.9"));
        assert_eq!(
            extract_client_ip(&headers, None).as_deref(),
            Some("198.51.100.9")
        );
        assert_eq!(
            extract_client_ip(&HeaderMap::new(), Some("127.0.0.1:4321".parse().unwrap()))
                .as_deref(),
            Some("127.0.0.1")
        );
        // Loopback proxy peer trusts forwarding headers; direct non-loopback peer ignores spoofed headers.
        assert_eq!(
            extract_client_ip(&headers, Some("127.0.0.1:4321".parse().unwrap())).as_deref(),
            Some("198.51.100.9")
        );
        assert_eq!(
            extract_client_ip(&headers, Some("192.168.1.42:55555".parse().unwrap())).as_deref(),
            Some("192.168.1.42")
        );
        assert_eq!(extract_client_ip(&HeaderMap::new(), None), None);
    }
}
