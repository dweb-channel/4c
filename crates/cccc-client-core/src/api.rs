use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use cccc_contracts::companion::PairingExchangeRequest;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, redirect};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::ClientError;
use crate::credentials::Credential;
use crate::sse::{Decoder, Frame};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// The Host sends a keep-alive every 15 seconds.
const STREAM_SILENCE: Duration = Duration::from_secs(45);

/// Connection pools shared by every Host.
#[derive(Clone)]
pub(crate) struct Http {
    calls: Client,
    streams: Client,
}

impl Http {
    pub fn new() -> Result<Self, ClientError> {
        // Following a redirect would hand the device credential to another address.
        let builder = || {
            Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .redirect(redirect::Policy::none())
        };
        let build = |builder: reqwest::ClientBuilder| {
            builder
                .build()
                .map_err(|error| ClientError::unavailable(describe(&error)))
        };
        Ok(Self {
            calls: build(builder().timeout(REQUEST_TIMEOUT))?,
            streams: build(builder().read_timeout(STREAM_SILENCE))?,
        })
    }

    pub async fn exchange_pairing<T: DeserializeOwned>(
        &self,
        base: &Url,
        request: &PairingExchangeRequest,
    ) -> Result<T, ClientError> {
        let url = endpoint(base, &["devices", "pairing", "exchange"])?;
        decode(send(self.calls.post(url).json(request)).await?).await
    }
}

/// Seconds to add to this device's clock to match the Host's.
pub(crate) type ClockOffset = Arc<AtomicI64>;

/// One Host as this device sees it.
#[derive(Clone)]
pub(crate) struct HostApi {
    pub http: Http,
    pub base: Url,
    pub host_id: String,
    pub device_id: String,
    pub credential: Arc<Credential>,
    pub clock: ClockOffset,
}

#[derive(Deserialize)]
struct Identity {
    host_id: String,
    server_time: i64,
}

impl HostApi {
    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, ClientError> {
        let mut url = endpoint(&self.base, path)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        decode(self.call(&self.http.calls, Method::GET, &url, None).await?).await
    }

    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &[&str],
        body: &Value,
    ) -> Result<T, ClientError> {
        let url = endpoint(&self.base, path)?;
        decode(
            self.call(&self.http.calls, Method::POST, &url, Some(body))
                .await?,
        )
        .await
    }

    pub async fn delete(&self, path: &[&str]) -> Result<Value, ClientError> {
        let url = endpoint(&self.base, path)?;
        decode(
            self.call(&self.http.calls, Method::DELETE, &url, None)
                .await?,
        )
        .await
    }

    pub async fn events(&self) -> Result<EventStream, ClientError> {
        let url = endpoint(&self.base, &["events", "stream"])?;
        let response = self
            .call(&self.http.streams, Method::GET, &url, None)
            .await?;
        Ok(EventStream {
            response,
            decoder: Decoder::default(),
        })
    }

    /// Sends a request and returns only a successful response. `Revoked` clears
    /// local data, so a refused signature first has to prove that this is the
    /// paired Host and that the clocks agree.
    async fn call(
        &self,
        client: &Client,
        method: Method,
        url: &Url,
        body: Option<&Value>,
    ) -> Result<Response, ClientError> {
        let first = self.attempt(client, &method, url, body).await;
        if !matches!(first, Err(ClientError::Revoked)) {
            return first;
        }
        let identity = self.identity().await?;
        if identity.host_id != self.host_id {
            return Err(ClientError::HostMismatch);
        }
        let offset = identity.server_time - chrono::Utc::now().timestamp();
        self.clock.store(offset, Ordering::Relaxed);
        // The Host refused before doing anything, so repeating a write is safe.
        self.attempt(client, &method, url, body).await
    }

    async fn attempt(
        &self,
        client: &Client,
        method: &Method,
        url: &Url,
        body: Option<&Value>,
    ) -> Result<Response, ClientError> {
        let timestamp = chrono::Utc::now().timestamp() + self.clock.load(Ordering::Relaxed);
        let target = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_owned(),
        };
        let signature = self
            .credential
            .sign_request(method.as_str(), &target, timestamp);
        let mut request = client
            .request(method.clone(), url.clone())
            .header("x-cccc-device-id", &self.device_id)
            .header("x-cccc-device-timestamp", timestamp)
            .header("x-cccc-device-signature", signature);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = send(request).await?;
        if response.status() == StatusCode::OK {
            Ok(response)
        } else {
            Err(refusal(response).await)
        }
    }

    async fn identity(&self) -> Result<Identity, ClientError> {
        let url = endpoint(&self.base, &["host", "identity"])?;
        let identity = decode(send(self.http.calls.get(url)).await?).await;
        // Whatever goes wrong here, a refusal included, proves nothing.
        identity.map_err(|_| ClientError::unavailable("the Host could not be identified"))
    }
}

pub(crate) struct EventStream {
    response: Response,
    decoder: Decoder,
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

fn endpoint(base: &Url, path: &[&str]) -> Result<Url, ClientError> {
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|()| ClientError::invalid("invalid Host address"))?
        .clear()
        .extend(["api", "v1"])
        .extend(path);
    Ok(url)
}

async fn send(request: RequestBuilder) -> Result<Response, ClientError> {
    request
        .send()
        .await
        .map_err(|error| ClientError::unavailable(describe(&error)))
}

/// Only the Host's own envelope counts as an answer. A captive portal or proxy
/// page never completes an action or revokes a device.
async fn decode<T: DeserializeOwned>(response: Response) -> Result<T, ClientError> {
    if response.status() != StatusCode::OK {
        return Err(refusal(response).await);
    }
    let mut body: Value = response
        .json()
        .await
        .map_err(|error| ClientError::unavailable(describe(&error)))?;
    if body["ok"] != true {
        return Err(ClientError::unavailable("not a CCCC response"));
    }
    serde_json::from_value(body["result"].take())
        .map_err(|error| ClientError::unavailable(format!("unexpected response: {error}")))
}

async fn refusal(response: Response) -> ClientError {
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();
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
    let temporary = status.is_server_error()
        || matches!(
            status,
            StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS
        )
        || ["_busy", "_unavailable", "_unconfirmed"]
            .iter()
            .any(|suffix| code.ends_with(suffix));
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
