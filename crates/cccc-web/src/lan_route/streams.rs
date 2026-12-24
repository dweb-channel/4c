use super::base::{Base, page_may_set};
use super::frame::{self, CHUNK, Kind, WINDOW, encode};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, Uri, header};
use futures_util::{SinkExt, StreamExt};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::service::TowerToHyperService;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::AbortHandle;
use tokio_tungstenite::tungstenite::{Message, protocol::CloseFrame};
use tower::ServiceExt;

const MAX_STREAMS: usize = 256;
/// The largest WebSocket message a page may send; a terminal paste is far below it.
const MAX_MESSAGE: usize = 8 * 1024 * 1024;
/// What the page has sent and no handler has taken yet, over all streams of a route.
const MAX_HELD: usize = 32 * 1024 * 1024;
/// Frames of a full window, with room for bodies the page cut smaller.
const QUEUED_PARTS: usize = 4 * WINDOW / CHUNK;

type Outgoing = mpsc::Sender<Vec<u8>>;

/// The page's open requests and WebSockets. Dropping it stops them all, as a closed
/// connection would.
pub(super) struct Streams {
    router: Router,
    base: Base,
    outgoing: Outgoing,
    open: HashMap<u32, Stream>,
    held: Arc<Semaphore>,
}

struct Stream {
    task: AbortHandle,
    /// Request body or socket messages; gone once the page has ended them.
    parts: Option<mpsc::Sender<Held>>,
    credit: Arc<Semaphore>,
    /// The WebSocket message being put together.
    message: Vec<u8>,
    message_held: Option<OwnedSemaphorePermit>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A part and its share of `MAX_HELD`, given back once a handler takes it.
type Held = (Part, Option<OwnedSemaphorePermit>);

enum Part {
    Body(Bytes),
    Message(Message),
}

#[derive(Deserialize)]
struct Head {
    method: String,
    path: String,
    #[serde(default)]
    headers: Vec<(String, String)>,
    /// Exact body size, when the request has one.
    body: Option<u64>,
}

#[derive(Deserialize)]
struct SocketHead {
    path: String,
}

#[derive(Deserialize)]
struct CloseBody {
    code: u16,
    #[serde(default)]
    reason: String,
}

impl Streams {
    pub(super) fn new(router: Router, base: Base, outgoing: Outgoing) -> Self {
        Self {
            router,
            base,
            outgoing,
            open: HashMap::new(),
            held: Arc::new(Semaphore::new(MAX_HELD)),
        }
    }

    /// Returns the frame that tells the page when its stream had to be dropped.
    #[must_use]
    pub(super) fn receive(
        &mut self,
        id: u32,
        kind: Kind,
        payload: &[u8],
        peer: SocketAddr,
    ) -> Option<Vec<u8>> {
        let kept = match kind {
            Kind::Head | Kind::Socket => {
                self.start(id, kind, payload, peer);
                true
            }
            Kind::Data => payload.is_empty() || self.body(id, payload),
            Kind::End => {
                if let Some(stream) = self.open.get_mut(&id) {
                    stream.parts = None;
                }
                true
            }
            Kind::Cancel => {
                self.open.remove(&id);
                true
            }
            Kind::Credit => {
                if let (Some(stream), Ok(bytes)) = (self.open.get(&id), payload.try_into()) {
                    let bytes = u32::from_be_bytes(bytes) as usize;
                    // More room than the window means a page that miscounts, not more room.
                    let room = WINDOW.saturating_sub(stream.credit.available_permits());
                    stream.credit.add_permits(bytes.min(room));
                }
                true
            }
            Kind::TextPart | Kind::BinaryPart | Kind::Text | Kind::Binary => {
                self.message(id, kind, payload)
            }
            Kind::Close => {
                let frame = serde_json::from_slice::<CloseBody>(payload)
                    .ok()
                    .map(|body| CloseFrame {
                        code: body.code.into(),
                        reason: body.reason.into(),
                    });
                self.part(id, (Part::Message(Message::Close(frame)), None))
            }
            Kind::Ping | Kind::Pong => true,
        };
        if kept {
            return None;
        }
        self.open.remove(&id);
        Some(encode(id, Kind::Cancel, b"more than this stream can take"))
    }

    fn message(&mut self, id: u32, kind: Kind, payload: &[u8]) -> bool {
        let Some(stream) = self.open.get_mut(&id) else {
            return true;
        };
        let Some(held) = hold(&self.held, payload.len()) else {
            return false;
        };
        match &mut stream.message_held {
            Some(all) => all.merge(held),
            none => *none = Some(held),
        }
        if stream.message.len() + payload.len() > MAX_MESSAGE {
            return false;
        }
        stream.message.extend_from_slice(payload);
        let message = match kind {
            Kind::Binary => Message::Binary(std::mem::take(&mut stream.message).into()),
            Kind::Text => match String::from_utf8(std::mem::take(&mut stream.message)) {
                Ok(text) => Message::Text(text.into()),
                Err(_) => return false,
            },
            _ => return true,
        };
        let held = stream.message_held.take();
        self.part(id, (Part::Message(message), held))
    }

    fn body(&mut self, id: u32, payload: &[u8]) -> bool {
        // Nobody takes what follows an answer that came early.
        if self.open.get(&id).is_none_or(|open| open.parts.is_none()) {
            return true;
        }
        let Some(held) = hold(&self.held, payload.len()) else {
            return false;
        };
        let body = Part::Body(Bytes::copy_from_slice(payload));
        self.part(id, (body, Some(held)))
    }

    /// False when the queue is full: the page did not keep to its window, or a socket's
    /// handler has stopped reading.
    fn part(&mut self, id: u32, part: Held) -> bool {
        let Some(parts) = self.open.get(&id).and_then(|open| open.parts.as_ref()) else {
            return true;
        };
        !matches!(
            parts.try_send(part),
            Err(mpsc::error::TrySendError::Full(_))
        )
    }

    fn start(&mut self, id: u32, kind: Kind, payload: &[u8], peer: SocketAddr) {
        self.open.retain(|_, stream| !stream.task.is_finished());
        if id == 0 || self.open.contains_key(&id) {
            return;
        }
        let full = self.open.len() >= MAX_STREAMS;
        let credit = Arc::new(Semaphore::new(WINDOW));
        let (parts, received) = mpsc::channel(QUEUED_PARTS);
        let (router, base) = (self.router.clone(), self.base.clone());
        let reply = Reply {
            id,
            outgoing: self.outgoing.clone(),
            credit: Arc::clone(&credit),
        };
        let head = payload.to_vec();
        let task = tokio::spawn(async move {
            let served = match (full, kind) {
                (true, _) => Err("too many requests at once"),
                (_, Kind::Head) => request(router, base, &head, peer, received, &reply).await,
                _ => socket(router, base, &head, peer, received, &reply).await,
            };
            if let Err(reason) = served {
                reply.send(Kind::Cancel, reason.as_bytes()).await;
            }
        })
        .abort_handle();
        self.open.insert(
            id,
            Stream {
                task,
                parts: Some(parts),
                credit,
                message: Vec::new(),
                message_held: None,
            },
        );
    }
}

fn hold(held: &Arc<Semaphore>, bytes: usize) -> Option<OwnedSemaphorePermit> {
    Arc::clone(held).try_acquire_many_owned(bytes as u32).ok()
}

struct Reply {
    id: u32,
    outgoing: Outgoing,
    credit: Arc<Semaphore>,
}

impl Reply {
    async fn send(&self, kind: Kind, payload: &[u8]) {
        // The route itself ending is what aborts this task.
        let _ = self.outgoing.send(encode(self.id, kind, payload)).await;
    }

    async fn body(&self, bytes: &[u8]) {
        for chunk in bytes.chunks(CHUNK) {
            if let Ok(permits) = self.credit.acquire_many(chunk.len() as u32).await {
                permits.forget();
            }
            self.send(Kind::Data, chunk).await;
        }
    }
}

type Served = Result<(), &'static str>;

/// Only the API travels here. Signing in and out sets cookies, which only the browser's own
/// requests can do, and a route does not open another.
fn target(path: &str) -> Result<Uri, &'static str> {
    let uri = path.parse::<Uri>().map_err(|_| "invalid path")?;
    let route = uri.path();
    let allowed = uri.authority().is_none()
        && route.starts_with("/api/v1/")
        && ![
            "/api/v1/web_access",
            "/api/v1/access-tokens",
            "/api/v1/membership",
            "/api/v1/lan_route",
        ]
        .iter()
        .any(|prefix| route.starts_with(prefix));
    allowed.then_some(uri).ok_or("not carried by this route")
}

async fn request(
    router: Router,
    base: Base,
    head: &[u8],
    peer: SocketAddr,
    received: mpsc::Receiver<Held>,
    reply: &Reply,
) -> Served {
    let head: Head = serde_json::from_slice(head).map_err(|_| "invalid request")?;
    let uri = target(&head.path)?;
    let method = Method::from_bytes(head.method.as_bytes()).map_err(|_| "invalid method")?;
    let mut headers = HeaderMap::new();
    for (name, value) in &head.headers {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| "invalid header")?;
        let value = HeaderValue::from_str(value).map_err(|_| "invalid header")?;
        if page_may_set(&name) {
            headers.append(name, value);
        }
    }
    base.apply(&mut headers, peer);
    let body = match head.body {
        None => Body::empty(),
        Some(size) => {
            headers.insert(header::CONTENT_LENGTH, size.into());
            request_body(size, received, reply)
        }
    };
    let mut request = Request::new(body);
    *request.method_mut() = method;
    *request.uri_mut() = uri;
    *request.headers_mut() = headers;
    request.extensions_mut().insert(Base::peer_info(peer));
    let Ok(response) = router.oneshot(request).await;
    let headers = response
        .headers()
        .iter()
        // The page could not see cookies anyway, and the browser will not store these.
        .filter(|(name, _)| **name != header::SET_COOKIE)
        .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
        .collect::<Vec<_>>();
    let head = json!({"status": response.status().as_u16(), "headers": headers});
    reply.send(Kind::Head, head.to_string().as_bytes()).await;
    let mut body = response.into_body().into_data_stream();
    while let Some(bytes) = body.next().await {
        reply
            .body(&bytes.map_err(|_| "the response was cut off")?)
            .await;
    }
    reply.send(Kind::End, &[]).await;
    Ok(())
}

/// Reading it returns room to the page. A body shorter than announced is an error, so an
/// upload cut off half way is never stored as a whole file.
fn request_body(size: u64, received: mpsc::Receiver<Held>, reply: &Reply) -> Body {
    let (id, outgoing) = (reply.id, reply.outgoing.clone());
    Body::from_stream(futures_util::stream::try_unfold(
        (received, size),
        move |(mut received, left)| {
            let outgoing = outgoing.clone();
            async move {
                if left == 0 {
                    return Ok(None);
                }
                let Some((Part::Body(bytes), _)) = received.recv().await else {
                    return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
                };
                let Some(left) = left.checked_sub(bytes.len() as u64) else {
                    return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
                };
                let credit = (bytes.len() as u32).to_be_bytes();
                let _ = outgoing.send(encode(id, Kind::Credit, &credit)).await;
                Ok(Some((bytes, (received, left))))
            }
        },
    ))
}

/// A real WebSocket upgrade against the same router, over a connection that never leaves
/// this process.
async fn socket(
    router: Router,
    base: Base,
    head: &[u8],
    peer: SocketAddr,
    mut received: mpsc::Receiver<Held>,
    reply: &Reply,
) -> Served {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let head: SocketHead = serde_json::from_slice(head).map_err(|_| "invalid request")?;
    let uri = target(&head.path)?;
    let mut request = format!("ws://lan{uri}")
        .into_client_request()
        .map_err(|_| "invalid path")?;
    base.apply(request.headers_mut(), peer);
    let (near, far) = tokio::io::duplex(256 * 1024);
    let service = tower::service_fn(move |request: Request<hyper::body::Incoming>| {
        let mut request = request.map(Body::new);
        request.extensions_mut().insert(Base::peer_info(peer));
        router.clone().oneshot(request)
    });
    // Ends with either half of the connection, so aborting this stream ends it too.
    tokio::spawn(async move {
        let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
            .serve_connection_with_upgrades(TokioIo::new(far), TowerToHyperService::new(service))
            .await;
    });
    let (socket, _) = tokio_tungstenite::client_async(request, near)
        .await
        .map_err(|_| "the socket was refused")?;
    reply.send(Kind::Socket, &[]).await;
    let (mut writer, mut reader) = socket.split();
    let close = loop {
        tokio::select! {
            message = reader.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    for frame in frame::message(reply.id, true, text.as_bytes()) {
                        let _ = reply.outgoing.send(frame).await;
                    }
                }
                Some(Ok(Message::Binary(bytes))) => {
                    for frame in frame::message(reply.id, false, &bytes) {
                        let _ = reply.outgoing.send(frame).await;
                    }
                }
                Some(Ok(Message::Close(frame))) => break frame,
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break None,
            },
            part = received.recv() => match part {
                Some((Part::Message(message), _)) => {
                    if writer.send(message).await.is_err() {
                        break None;
                    }
                }
                Some((Part::Body(_), _)) => return Err("not a request"),
                None => break None,
            }
        }
    };
    // 1006 is what a browser reports for a socket that ended without a close frame.
    let (code, reason) = close.map_or((1006, String::new()), |frame| {
        (frame.code.into(), frame.reason.to_string())
    });
    let body = json!({"code": code, "reason": reason}).to_string();
    reply.send(Kind::Close, body.as_bytes()).await;
    Ok(())
}
