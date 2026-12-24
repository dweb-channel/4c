//! A direct route for a page opened from this instance's public address by a browser on the
//! same network. The page asks for it over the ordinary route; WebRTC data channels between
//! private addresses then carry its API requests and WebSockets. No STUN or relay server is
//! involved, so it only ever connects devices that can already reach each other.
//!
//! The route carries requests, not authority: each one passes the same middleware, with the
//! credentials and origin of the request that opened the route.
mod base;
mod frame;
mod peer;
mod streams;

use crate::AppState;
use crate::api::{ApiError, ApiResult, success};
use crate::auth::Principal;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::routing::post;
use axum::{Json, RequestExt, Router};
use cccc_core::access_tokens::token_id;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::oneshot;

/// Open pages at once. Each holds a UDP socket per network interface.
const MAX_ROUTES: usize = 64;
/// So one credential cannot keep everyone else on the public address.
const MAX_ROUTES_PER_TOKEN: usize = 12;
const MAX_OFFER_BYTES: usize = 64 * 1024;

/// The open routes and the credential each was opened with.
#[derive(Default)]
pub(crate) struct LanRoutes {
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    next: u64,
    routes: HashMap<u64, (String, oneshot::Sender<()>)>,
}

/// A place among the open routes, given back when dropped.
struct Lease {
    id: u64,
    routes: Arc<LanRoutes>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.routes.open().routes.remove(&self.id);
    }
}

impl LanRoutes {
    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The receiver resolves when the route has to end.
    fn lease(self: &Arc<Self>, token: &str) -> Option<(Lease, oneshot::Receiver<()>)> {
        let mut open = self.open();
        let own = open.routes.values().filter(|(of, _)| of == token).count();
        if open.routes.len() >= MAX_ROUTES || own >= MAX_ROUTES_PER_TOKEN {
            return None;
        }
        let id = open.next;
        open.next += 1;
        let (end, ended) = oneshot::channel();
        open.routes.insert(id, (token.to_owned(), end));
        let routes = Arc::clone(self);
        Some((Lease { id, routes }, ended))
    }

    /// Signing out leaves the token valid, so the routes that carry it are ended here. Another
    /// browser still signed in with it opens a new one.
    pub(crate) fn end(&self, principal: &Principal) {
        self.end_token(&token_id(&principal.raw_token));
    }

    pub(crate) fn end_token(&self, token: &str) {
        self.open().routes.retain(|_, (of, _)| of != token);
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/lan_route", post(open))
        .layer(DefaultBodyLimit::max(MAX_OFFER_BYTES))
}

#[derive(serde::Deserialize)]
struct Offer {
    sdp: String,
}

async fn open(State(state): State<AppState>, request: Request) -> ApiResult {
    if state.web_mode.is_read_only() || disabled() {
        return Err(ApiError::forbidden("the LAN route is turned off here"));
    }
    let Some(principal) = request.extensions().get::<Principal>() else {
        return Err(ApiError::forbidden("sign in to open a LAN route"));
    };
    let token = token_id(&principal.raw_token);
    let base = base::Base::from_offer(request.headers(), request.uri());
    let Json(offer) = request
        .extract::<Json<Offer>, _>()
        .await
        .map_err(|_| ApiError::bad("an SDP offer is required"))?;
    let lease = state
        .lan_routes
        .lease(&token)
        .ok_or_else(|| ApiError::unavailable("lan_route_busy", "too many open LAN routes"))?;
    let addresses = cccc_core::local_network::addresses()
        .unwrap_or_default()
        .into_iter()
        .map(|address| address.ip)
        .collect::<Vec<_>>();
    let answer = peer::start(state, base, &offer.sdp, &addresses, lease)
        .await
        .map_err(|error| ApiError::bad(format!("the LAN route cannot start: {error}")))?;
    Ok(success(json!({ "sdp": answer })))
}

/// `CCCC_WEB_LAN_ROUTE=off` keeps every page on the address it was opened from.
fn disabled() -> bool {
    std::env::var("CCCC_WEB_LAN_ROUTE").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        )
    })
}

#[cfg(test)]
#[path = "lan_route/tests.rs"]
mod tests;
