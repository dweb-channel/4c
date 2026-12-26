use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cccc_contracts::companion::PairingExchangeRequest;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, redirect};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::time::Instant;
use url::Url;

use crate::ClientError;
use crate::credentials::Credential;
use crate::relay::Relay;
use crate::sse::{Decoder, Frame};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// With a relay to fall back on, an address that does not answer is given up sooner.
const QUICK_CONNECT_TIMEOUT: Duration = Duration::from_millis(2500);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// The Host sends a keep-alive every 15 seconds.
const STREAM_SILENCE: Duration = Duration::from_secs(45);
/// How often a relayed connection checks whether the direct address is back.
const DIRECT_CHECK: Duration = Duration::from_secs(5);

/// Connection pools shared by every Host.
#[derive(Clone)]
pub(crate) struct Http {
    calls: Client,
    streams: Client,
    quick_calls: Client,
    quick_streams: Client,
}

impl Http {
    pub fn new() -> Result<Self, ClientError> {
        // Following a redirect would hand the device credential to another address.
        let builder = || {
            Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .redirect(redirect::Policy::none())
        };
        // A pooled connection from the last network would hang instead of failing.
        let quick = || {
            builder()
                .connect_timeout(QUICK_CONNECT_TIMEOUT)
                .pool_max_idle_per_host(0)
        };
        let build = |builder: reqwest::ClientBuilder| {
            builder
                .build()
                .map_err(|error| ClientError::unavailable(describe(&error)))
        };
        Ok(Self {
            calls: build(builder().timeout(REQUEST_TIMEOUT))?,
            streams: build(builder().read_timeout(STREAM_SILENCE))?,
            quick_calls: build(quick().timeout(REQUEST_TIMEOUT))?,
            quick_streams: build(quick().read_timeout(STREAM_SILENCE))?,
        })
    }
}

/// How a request reaches the Host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Via {
    Direct,
    Relay,
}

/// The way that worked last, which the next request tries first.
pub(crate) struct Route(Mutex<(Via, Option<Instant>)>);

impl Route {
    pub fn new(via: Via) -> Self {
        Self(Mutex::new((via, None)))
    }

    pub fn via(&self) -> Via {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    fn switch(&self, via: Via) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0 = via;
    }

    /// Whether it is time to look for the direct address again; `true` once per period.
    fn check_direct(&self) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let due = state.0 == Via::Relay && state.1.is_none_or(|at| at <= Instant::now());
        if due {
            state.1 = Some(Instant::now() + DIRECT_CHECK);
        }
        due
    }
}

/// Seconds to add to this device's clock to match the Host's.
pub(crate) type ClockOffset = Arc<AtomicI64>;

/// The ways to one Host, before any device credential is involved.
#[derive(Clone)]
pub(crate) struct Link {
    pub http: Http,
    pub host_id: String,
    pub direct: Option<Url>,
    pub relay: Option<Relay>,
}

/// One Host as this device sees it.
#[derive(Clone)]
pub(crate) struct HostApi {
    pub link: Link,
    pub device_id: String,
    pub credential: Arc<Credential>,
    pub clock: ClockOffset,
    pub route: Arc<Route>,
}

#[derive(Deserialize)]
pub(crate) struct Identity {
    pub host_id: String,
    server_time: i64,
    #[serde(default)]
    pub relay_url: Option<String>,
    #[serde(default)]
    pub host_e2ee_public_key: Option<String>,
}

/// What the Host answered, whichever way it came. `body` is null unless it is JSON.
pub(crate) struct Answer {
    pub status: StatusCode,
    pub body: Value,
}

type Headers = Vec<(&'static str, String)>;

impl Link {
    fn direct(&self) -> Result<&Url, ClientError> {
        self.direct
            .as_ref()
            .ok_or_else(|| ClientError::unavailable("no address for this Host"))
    }

    fn relay(&self) -> Result<&Relay, ClientError> {
        self.relay
            .as_ref()
            .ok_or_else(|| ClientError::unavailable("no relay for this Host"))
    }

    fn direct_request(
        &self,
        client: &Client,
        method: &Method,
        target: &str,
        headers: Headers,
    ) -> Result<RequestBuilder, ClientError> {
        let url = self
            .direct()?
            .join(target)
            .map_err(|_| ClientError::invalid("invalid Host address"))?;
        Ok(headers
            .into_iter()
            .fold(client.request(method.clone(), url), |request, header| {
                request.header(header.0, header.1)
            }))
    }

    async fn send(
        &self,
        via: Via,
        method: &Method,
        target: &str,
        headers: Headers,
        body: Option<&Value>,
    ) -> Result<Answer, ClientError> {
        match via {
            Via::Direct => {
                let client = if self.relay.is_some() {
                    &self.http.quick_calls
                } else {
                    &self.http.calls
                };
                let mut request = self.direct_request(client, method, target, headers)?;
                if let Some(body) = body {
                    request = request.json(body);
                }
                Ok(read(send(request).await?).await)
            }
            Via::Relay => {
                self.relay()?
                    .call(
                        &self.http.calls,
                        &self.host_id,
                        method,
                        target,
                        headers,
                        body,
                    )
                    .await
            }
        }
    }

    pub async fn identity(&self, via: Via) -> Result<Identity, ClientError> {
        let target = target(&["host", "identity"], &[])?;
        let answer = self.send(via, &Method::GET, &target, Vec::new(), None);
        let answer = if via == Via::Direct && self.relay.is_some() {
            tokio::time::timeout(QUICK_CONNECT_TIMEOUT, answer)
                .await
                .unwrap_or_else(|_| Err(ClientError::unavailable("timed out")))
        } else {
            answer.await
        };
        // Whatever goes wrong here, a refusal included, proves nothing.
        answer
            .and_then(decode)
            .map_err(|_| ClientError::unavailable("the Host could not be identified"))
    }

    /// The code works once, so the way is chosen before it is used.
    pub async fn exchange_pairing<T: DeserializeOwned>(
        &self,
        request: &PairingExchangeRequest,
    ) -> Result<(Via, T), ClientError> {
        let via = if self.relay.is_none() || self.is_direct().await {
            Via::Direct
        } else {
            Via::Relay
        };
        let target = target(&["devices", "pairing", "exchange"], &[])?;
        let body = serde_json::to_value(request)?;
        let answer = self
            .send(via, &Method::POST, &target, Vec::new(), Some(&body))
            .await?;
        Ok((via, decode(answer)?))
    }

    /// Whether this very Host answers at its direct address.
    async fn is_direct(&self) -> bool {
        self.direct.is_some()
            && self
                .identity(Via::Direct)
                .await
                .is_ok_and(|identity| identity.host_id == self.host_id)
    }
}

impl HostApi {
    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, ClientError> {
        self.call(Method::GET, &target(path, query)?, None).await
    }

    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &[&str],
        body: &Value,
    ) -> Result<T, ClientError> {
        self.call(Method::POST, &target(path, &[])?, Some(body))
            .await
    }

    pub async fn delete(&self, path: &[&str]) -> Result<Value, ClientError> {
        self.call(Method::DELETE, &target(path, &[])?, None).await
    }

    /// The usable ways, the last one that worked first. While the relay is in use,
    /// the direct address is looked for in the background, so nothing waits for it.
    fn ways(&self) -> Vec<Via> {
        let mut ways = Vec::new();
        if self.link.direct.is_some() {
            ways.push(Via::Direct);
        }
        if self.link.relay.is_some() {
            ways.push(Via::Relay);
        }
        if ways.len() == 2 && self.route.via() == Via::Relay {
            ways.reverse();
            if self.route.check_direct() {
                let (link, route) = (self.link.clone(), self.route.clone());
                tokio::spawn(async move {
                    if link.is_direct().await {
                        route.switch(Via::Direct);
                    }
                });
            }
        }
        ways
    }

    /// Tries each way until the Host answers. Every request may be repeated: writes
    /// carry a key or say the same thing twice.
    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        target: &str,
        body: Option<&Value>,
    ) -> Result<T, ClientError> {
        let mut failed = ClientError::unavailable("no address for this Host");
        for (tried, via) in self.ways().into_iter().enumerate() {
            match self.verified(via, &method, target, body).await {
                Err(error) if unreached(&error) => failed = error,
                answered => {
                    // Only a real change: the direct address may have been found meanwhile.
                    if tried > 0 {
                        self.route.switch(via);
                    }
                    return answered;
                }
            }
        }
        Err(failed)
    }

    /// `Revoked` clears local data, so a refused signature first has to prove that
    /// this is the paired Host and that the clocks agree.
    async fn verified<T: DeserializeOwned>(
        &self,
        via: Via,
        method: &Method,
        target: &str,
        body: Option<&Value>,
    ) -> Result<T, ClientError> {
        let attempt = async || {
            let headers = self.signature(method, target);
            decode(self.link.send(via, method, target, headers, body).await?)
        };
        match attempt().await {
            Err(ClientError::Revoked) => {}
            answered => return answered,
        }
        self.match_clock(via).await?;
        // The Host refused before doing anything, so repeating a write is safe.
        attempt().await
    }

    async fn match_clock(&self, via: Via) -> Result<(), ClientError> {
        let identity = self.link.identity(via).await?;
        if identity.host_id != self.link.host_id {
            return Err(ClientError::HostMismatch);
        }
        let offset = identity.server_time - chrono::Utc::now().timestamp();
        self.clock.store(offset, Ordering::Relaxed);
        Ok(())
    }

    fn signature(&self, method: &Method, target: &str) -> Headers {
        let timestamp = chrono::Utc::now().timestamp() + self.clock.load(Ordering::Relaxed);
        let signature = self
            .credential
            .sign_request(method.as_str(), target, timestamp);
        vec![
            ("x-cccc-device-id", self.device_id.clone()),
            ("x-cccc-device-timestamp", timestamp.to_string()),
            ("x-cccc-device-signature", signature),
        ]
    }

    pub async fn events(&self) -> Result<EventStream, ClientError> {
        let mut failed = ClientError::unavailable("no address for this Host");
        for (tried, via) in self.ways().into_iter().enumerate() {
            let opened = match via {
                Via::Direct => self.direct_events().await,
                Via::Relay => {
                    let relay = self.link.relay()?;
                    relay
                        .events(&self.link.http.streams, &self.link.host_id)
                        .await
                }
            };
            match opened {
                Ok(response) => {
                    if tried > 0 {
                        self.route.switch(via);
                    }
                    return Ok(EventStream {
                        response,
                        decoder: Decoder::default(),
                        via,
                    });
                }
                Err(error) if unreached(&error) => failed = error,
                Err(error) => return Err(error),
            }
        }
        Err(failed)
    }

    async fn direct_events(&self) -> Result<Response, ClientError> {
        let target = target(&["events", "stream"], &[])?;
        let http = &self.link.http;
        let client = if self.link.relay.is_some() {
            &http.quick_streams
        } else {
            &http.streams
        };
        let open = async || {
            let headers = self.signature(&Method::GET, &target);
            let request = self
                .link
                .direct_request(client, &Method::GET, &target, headers)?;
            let response = send(request).await?;
            if response.status() == StatusCode::OK {
                Ok(response)
            } else {
                Err(refusal(&read(response).await))
            }
        };
        match open().await {
            Err(ClientError::Revoked) => {}
            answered => return answered,
        }
        self.match_clock(Via::Direct).await?;
        open().await
    }
}

/// Nothing was heard from the paired Host this way; another way may still work.
pub(crate) fn unreached(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Unavailable { .. } | ClientError::HostMismatch
    )
}

pub(crate) struct EventStream {
    response: Response,
    decoder: Decoder,
    pub via: Via,
}

impl EventStream {
    /// Waits for more data. An empty list is a keep-alive.
    pub async fn next(&mut self) -> Result<Vec<Frame>, ClientError> {
        let bytes = self
            .response
            .chunk()
            .await
            .map_err(|error| ClientError::unavailable(describe(&error)))?
            .ok_or_else(|| ClientError::unavailable("event stream closed"))?;
        self.decoder
            .push(&bytes)
            .ok_or_else(|| ClientError::unavailable("event stream frame is too large"))
    }
}

/// Accepts only a plain origin: the Host verifies signatures over the path it
/// receives, so a proxy that adds a prefix cannot work.
pub(crate) fn parse_base_url(raw: &str) -> Result<Url, ClientError> {
    let url = Url::parse(raw.trim()).map_err(|_| ClientError::invalid("invalid Host address"))?;
    let plain = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    if plain {
        Ok(url)
    } else {
        Err(ClientError::invalid(
            "the Host address must look like https://computer:8848",
        ))
    }
}

/// The path and query of an API call, as they are signed and sent.
fn target(path: &[&str], query: &[(&str, &str)]) -> Result<String, ClientError> {
    let invalid = || ClientError::invalid("invalid path");
    let mut url = Url::parse("http://host/").map_err(|_| invalid())?;
    url.path_segments_mut()
        .map_err(|()| invalid())?
        .clear()
        .extend(["api", "v1"])
        .extend(path);
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Ok(match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    })
}

pub(crate) async fn send(request: RequestBuilder) -> Result<Response, ClientError> {
    request
        .send()
        .await
        .map_err(|error| ClientError::unavailable(describe(&error)))
}

async fn read(response: Response) -> Answer {
    Answer {
        status: response.status(),
        body: response.json().await.unwrap_or_default(),
    }
}

/// Only the Host's own envelope counts as an answer. A captive portal or proxy
/// page never completes an action or revokes a device.
fn decode<T: DeserializeOwned>(mut answer: Answer) -> Result<T, ClientError> {
    if answer.status != StatusCode::OK {
        return Err(refusal(&answer));
    }
    if answer.body["ok"] != true {
        return Err(ClientError::unavailable("not a CCCC response"));
    }
    serde_json::from_value(answer.body["result"].take())
        .map_err(|error| ClientError::unavailable(format!("unexpected response: {error}")))
}

fn refusal(answer: &Answer) -> ClientError {
    let Answer { status, body } = answer;
    let status = *status;
    let field = |name: &str| body["error"][name].as_str().unwrap_or_default().to_owned();
    let (code, detail) = (field("code"), field("message"));
    if body["ok"] != false || code.is_empty() {
        return ClientError::unavailable(format!("HTTP {status}"));
    }
    // A Host without any access token left answers `bootstrap_required`.
    if status == StatusCode::UNAUTHORIZED
        && matches!(code.as_str(), "auth_required" | "bootstrap_required")
    {
        return ClientError::Revoked;
    }
    // The Web server is up, but the Host behind it is not.
    if code == "daemon_unavailable" {
        return ClientError::unavailable(detail);
    }
    // Permanent reply-request rejections whose code happens to end with
    // `_unavailable` must never be retried as transient Busy errors.
    let permanent_request_rejection = matches!(
        code.as_str(),
        "requester_unavailable" | "question_unavailable"
    );
    let temporary = !permanent_request_rejection
        && (status.is_server_error()
            || matches!(
                status,
                StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS
            )
            || ["_busy", "_unavailable", "_unconfirmed"]
                .iter()
                .any(|suffix| code.ends_with(suffix)));
    if temporary {
        return ClientError::Busy { code, detail };
    }
    ClientError::Rejected {
        status: status.as_u16(),
        code,
        detail,
    }
}

/// Without the URL, which names the user's computer.
fn describe(error: &reqwest::Error) -> String {
    let kind = if error.is_timeout() {
        "timed out"
    } else if error.is_connect() {
        "could not connect"
    } else if error.is_decode() {
        "unreadable response"
    } else {
        "connection failed"
    };
    kind.into()
}
