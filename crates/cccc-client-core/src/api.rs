use std::sync::Arc;
use std::time::Duration;

use cccc_contracts::companion::PairingExchangeRequest;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, redirect};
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

/// One Host as this device sees it.
#[derive(Clone)]
pub(crate) struct HostApi {
    http: Http,
    base: Url,
    device_id: String,
    credential: Arc<Credential>,
}

impl HostApi {
    pub fn new(http: Http, base: Url, device_id: String, credential: Arc<Credential>) -> Self {
        Self {
            http,
            base,
            device_id,
            credential,
        }
    }

    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, ClientError> {
        let mut url = endpoint(&self.base, path)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        decode(send(self.signed(&self.http.calls, Method::GET, url)).await?).await
    }

    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &[&str],
        body: &Value,
    ) -> Result<T, ClientError> {
        let url = endpoint(&self.base, path)?;
        let request = self.signed(&self.http.calls, Method::POST, url).json(body);
        decode(send(request).await?).await
    }

    pub async fn delete(&self, path: &[&str]) -> Result<Value, ClientError> {
        let url = endpoint(&self.base, path)?;
        decode(send(self.signed(&self.http.calls, Method::DELETE, url)).await?).await
    }

    pub async fn events(&self) -> Result<EventStream, ClientError> {
        let url = endpoint(&self.base, &["events", "stream"])?;
        let request = self
            .signed(&self.http.streams, Method::GET, url)
            .header("accept", "text/event-stream");
        let response = send(request).await?;
        if response.status() != StatusCode::OK {
            return Err(refusal(response).await);
        }
        Ok(EventStream {
            response,
            decoder: Decoder::default(),
        })
    }

    fn signed(&self, client: &Client, method: Method, url: Url) -> RequestBuilder {
        let timestamp = chrono::Utc::now().timestamp();
        let target = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_owned(),
        };
        let signature = self
            .credential
            .sign_request(method.as_str(), &target, timestamp);
        client
            .request(method, url)
            .bearer_auth(self.credential.token())
            .header("x-cccc-device-id", &self.device_id)
            .header("x-cccc-device-timestamp", timestamp)
            .header("x-cccc-device-signature", signature)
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
