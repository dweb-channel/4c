//! Reaching a Host through a blind relay. The relay forwards sealed requests; a
//! failure it reports itself only means that the Host was not reached.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cccc_contracts::relay::{RelayEnvelope, RelayHttpHeader, RelayHttpRequestPayload};
use cccc_contracts::relay_crypto::{decode_key_b64, open_response, seal_request};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde_json::Value;
use url::Url;

use crate::ClientError;
use crate::api::{Answer, send};

/// Deliberately has no `Debug`: it holds the relay's access token.
#[derive(Clone)]
pub(crate) struct Relay {
    pub url: Url,
    pub host_key: [u8; 32],
    pub token: Option<String>,
}

impl Relay {
    /// `None` unless both parts are there and valid: without the Host's key nothing
    /// could be sealed for it.
    pub fn new(url: Option<&str>, host_key: Option<&str>, token: Option<String>) -> Option<Self> {
        Some(Self {
            url: parse_relay_url(url?).ok()?,
            host_key: decode_key_b64(host_key?).ok()?,
            token,
        })
    }

    pub async fn call(
        &self,
        client: &Client,
        host_id: &str,
        method: &Method,
        target: &str,
        headers: Vec<(&'static str, String)>,
        body: Option<&Value>,
    ) -> Result<Answer, ClientError> {
        let mut headers: Vec<_> = headers
            .into_iter()
            .map(|(name, value)| RelayHttpHeader {
                name: name.into(),
                value,
            })
            .collect();
        if body.is_some() {
            headers.push(RelayHttpHeader {
                name: "content-type".into(),
                value: "application/json".into(),
            });
        }
        let payload = RelayHttpRequestPayload {
            method: method.as_str().into(),
            path_and_query: target.into(),
            headers,
            body_b64: body
                .map(|body| STANDARD.encode(body.to_string()))
                .unwrap_or_default(),
        };
        let request_id = uuid::Uuid::new_v4().to_string();
        let (envelope, secret) = seal_request(host_id, &request_id, &self.host_key, &payload)
            .map_err(|error| ClientError::unavailable(error.to_string()))?;
        let request = client.post(self.endpoint(host_id, "rpc")?).json(&envelope);
        let envelope: RelayEnvelope = self
            .send(request)
            .await?
            .json()
            .await
            .map_err(|_| ClientError::unavailable("not a relay response"))?;
        let answer = open_response(&secret, &self.host_key, host_id, &request_id, &envelope)
            .map_err(|error| ClientError::unavailable(error.to_string()))?;
        let body = STANDARD.decode(&answer.body_b64).unwrap_or_default();
        Ok(Answer {
            status: StatusCode::from_u16(answer.status)
                .map_err(|_| ClientError::unavailable("not a CCCC response"))?,
            body: serde_json::from_slice(&body).unwrap_or_default(),
        })
    }

    /// Says when to read again. It opens whether or not the Host is connected.
    pub async fn events(&self, client: &Client, host_id: &str) -> Result<Response, ClientError> {
        let request = client.get(self.endpoint(host_id, "events")?);
        self.send(request).await
    }

    async fn send(&self, mut request: RequestBuilder) -> Result<Response, ClientError> {
        if let Some(token) = &self.token {
            request = request.header("x-cccc-relay-token", token);
        }
        let response = send(request).await?;
        if response.status() == StatusCode::OK {
            return Ok(response);
        }
        let status = response.status();
        let body: Value = response.json().await.unwrap_or_default();
        let code = body["error"]["code"].as_str().unwrap_or_default();
        Err(ClientError::unavailable(format!("relay: {status} {code}")))
    }

    fn endpoint(&self, host_id: &str, call: &str) -> Result<Url, ClientError> {
        let mut url = self.url.clone();
        url.path_segments_mut()
            .map_err(|()| ClientError::invalid("invalid relay address"))?
            .pop_if_empty()
            .extend(["v1", "relay", host_id, call]);
        Ok(url)
    }
}

/// Unlike a Host, a relay may sit below a path: nothing signs its URL.
pub(crate) fn parse_relay_url(raw: &str) -> Result<Url, ClientError> {
    let invalid = || ClientError::invalid("the relay address must look like https://relay.example");
    // The Host's own setting may name the relay by its WebSocket scheme.
    let raw = raw.trim();
    let raw = match raw.split_once("://") {
        Some(("ws", rest)) => format!("http://{rest}"),
        Some(("wss", rest)) => format!("https://{rest}"),
        _ => raw.to_owned(),
    };
    let url = Url::parse(raw.trim_end_matches('/')).map_err(|_| invalid())?;
    let plain = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if plain { Ok(url) } else { Err(invalid()) }
}

/// Header-safe, or `None` when blank.
pub(crate) fn clean_token(raw: &str) -> Result<Option<String>, ClientError> {
    let token = raw.trim();
    if !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ClientError::invalid("invalid relay access token"));
    }
    Ok((!token.is_empty()).then(|| token.to_owned()))
}
