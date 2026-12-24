use super::base::Base;
use super::frame::{self, CHUNK, Kind, WINDOW, encode};
use super::streams::Streams;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::ConnectInfo;
use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use cccc_core::HomeLayout;
use cccc_core::access_tokens::AccessTokenStore;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use str0m::change::SdpAnswer;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

const PEER: SocketAddr = SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 20)),
    5000,
);

fn offered(headers: &[(&'static str, &str)]) -> Base {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.append(*name, value.parse().expect("header"));
    }
    Base::from_offer(&map, &"/api/v1/lan_route".parse().expect("uri"))
}

struct Page {
    streams: Streams,
    frames: mpsc::Receiver<Vec<u8>>,
}

impl Page {
    fn new(router: Router, base: Base) -> Self {
        let (outgoing, frames) = mpsc::channel(32);
        Self {
            streams: Streams::new(router, base, outgoing),
            frames,
        }
    }

    fn send(&mut self, id: u32, kind: Kind, payload: &[u8]) {
        let refused = self.streams.receive(id, kind, payload, PEER);
        assert!(refused.is_none(), "stream {id} was dropped");
    }

    async fn next(&mut self) -> (u32, Kind, Vec<u8>) {
        let frame = tokio::time::timeout(Duration::from_secs(5), self.frames.recv())
            .await
            .expect("a frame in time")
            .expect("an open route");
        let (id, kind, payload) = frame::decode(&frame).expect("a known frame");
        (id, kind, payload.to_vec())
    }

    /// What the upload handler got, reading the route meanwhile as a real one does.
    async fn stored(&mut self, seen: &mut mpsc::Receiver<Option<usize>>) -> Option<Option<usize>> {
        loop {
            tokio::select! {
                stored = seen.recv() => return stored,
                _ = self.frames.recv() => {}
            }
        }
    }

    async fn response(&mut self, id: u32) -> (u64, Vec<u8>) {
        let (from, kind, head) = self.next().await;
        assert_eq!((from, kind), (id, Kind::Head));
        let head: Value = serde_json::from_slice(&head).expect("head");
        let mut body = Vec::new();
        loop {
            match self.next().await {
                (_, Kind::Data, bytes) => {
                    let room = (bytes.len() as u32).to_be_bytes();
                    self.send(id, Kind::Credit, &room);
                    body.extend(bytes);
                }
                (_, Kind::End, _) => return (head["status"].as_u64().expect("status"), body),
                other => panic!("unexpected frame {:?}", other.1),
            }
        }
    }
}

fn get_head(path: &str) -> Vec<u8> {
    json!({"method": "GET", "path": path, "headers": []})
        .to_string()
        .into_bytes()
}

#[tokio::test]
async fn a_request_keeps_the_identity_that_opened_the_route_whatever_the_page_claims() {
    let router = Router::new().route(
        "/api/v1/echo",
        get(
            |ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap| async move {
                let all = |name: &str| {
                    headers
                        .get_all(name)
                        .iter()
                        .map(|value| value.to_str().unwrap_or("").to_owned())
                        .collect::<Vec<_>>()
                };
                axum::Json(json!({
                    "peer": peer.to_string(), "cookie": all("cookie"), "host": all("host"),
                    "origin": all("origin"), "for": all("x-forwarded-for"),
                    "real": all("x-real-ip"), "accept": all("accept"),
                }))
            },
        ),
    );
    let base = offered(&[
        ("host", "d-1.example"),
        ("cookie", "session=mine"),
        ("origin", "https://d-1.example"),
    ]);
    let mut page = Page::new(router, base);
    let head = json!({"method": "GET", "path": "/api/v1/echo", "headers": [
        ["cookie", "session=other"], ["host", "127.0.0.1:8848"], ["Origin", "http://127.0.0.1:8848"],
        ["x-forwarded-for", "127.0.0.1"], ["X-Real-IP", "127.0.0.1"], ["accept", "text/plain"],
    ]});
    page.send(1, Kind::Head, head.to_string().as_bytes());
    let (status, body) = page.response(1).await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).expect("json"),
        json!({
            "peer": "192.168.1.20:5000", "cookie": ["session=mine"], "host": ["d-1.example"],
            "origin": ["https://d-1.example"], "for": ["192.168.1.20"], "real": [],
            "accept": ["text/plain"],
        })
    );
}

#[tokio::test]
async fn only_the_api_is_carried_and_never_sign_in() {
    let mut page = Page::new(Router::new().fallback(|| async { "reached" }), offered(&[]));
    for (id, path) in [
        "/ui/index.html",
        "/api/v1/web_access/session",
        "/api/v1/web_access/exchange",
        "/api/v1/access-tokens",
        "/api/v1/membership",
        "/api/v1/lan_route",
        "http://other.example/api/v1/groups",
        "/mcp/x",
    ]
    .iter()
    .enumerate()
    {
        let id = id as u32 + 1;
        page.send(id, Kind::Head, &get_head(path));
        let (from, kind, _) = page.next().await;
        assert_eq!((from, kind), (id, Kind::Cancel), "{path}");
    }
}

#[tokio::test]
async fn a_large_body_waits_for_room_and_does_not_hold_up_other_requests() {
    let router = Router::new()
        .route("/api/v1/large", get(|| async { vec![7_u8; 3 * WINDOW] }))
        .route("/api/v1/small", get(|| async { "small" }));
    let mut page = Page::new(router, offered(&[]));
    page.send(1, Kind::Head, &get_head("/api/v1/large"));
    let mut received = 0;
    while received < WINDOW {
        if let (1, Kind::Data, bytes) = page.next().await {
            received += bytes.len();
        }
    }
    assert_eq!(received, WINDOW);
    // Nothing more of it comes until the page has read some.
    page.send(2, Kind::Head, &get_head("/api/v1/small"));
    let (status, body) = page.response(2).await;
    assert_eq!((status, body.as_slice()), (200, &b"small"[..]));
    page.send(1, Kind::Credit, &(CHUNK as u32).to_be_bytes());
    let (id, kind, bytes) = page.next().await;
    assert_eq!((id, kind, bytes.len()), (1, Kind::Data, CHUNK));
}

fn upload_router() -> (Router, mpsc::Receiver<Option<usize>>) {
    let (stored, seen) = mpsc::channel(4);
    let router = Router::new().route(
        "/api/v1/upload",
        post(move |body: Body| async move {
            let read = axum::body::to_bytes(body, usize::MAX).await;
            let _ = stored.send(read.as_ref().ok().map(Bytes::len)).await;
            match read {
                Ok(_) => StatusCode::OK,
                Err(_) => StatusCode::BAD_REQUEST,
            }
        }),
    );
    (router, seen)
}

#[tokio::test]
async fn an_upload_arrives_whole_or_not_at_all() {
    let head = |size: usize| {
        json!({"method": "POST", "path": "/api/v1/upload", "headers": [], "body": size})
            .to_string()
            .into_bytes()
    };
    let (router, mut seen) = upload_router();
    let mut page = Page::new(router, offered(&[]));
    page.send(1, Kind::Head, &head(2 * WINDOW));
    let (mut sent, mut room) = (0, WINDOW);
    while sent < 2 * WINDOW {
        if room < CHUNK {
            let (_, kind, credit) = page.next().await;
            assert_eq!(kind, Kind::Credit);
            room += u32::from_be_bytes(credit.try_into().expect("credit")) as usize;
            continue;
        }
        page.send(1, Kind::Data, &[1; CHUNK]);
        sent += CHUNK;
        room -= CHUNK;
    }
    page.send(1, Kind::End, &[]);
    assert_eq!(page.stored(&mut seen).await, Some(Some(2 * WINDOW)));

    // Ended early, as by a page that miscounted.
    page.send(2, Kind::Head, &head(2 * CHUNK));
    page.send(2, Kind::Data, &[1; CHUNK]);
    page.send(2, Kind::End, &[]);
    assert_eq!(page.stored(&mut seen).await, Some(None));

    // The route went away half way: the handler never sees a finished body.
    page.send(3, Kind::Head, &head(2 * CHUNK));
    page.send(3, Kind::Data, &[1; CHUNK]);
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(page);
    assert!(!matches!(seen.recv().await, Some(Some(_))));
}

#[tokio::test]
async fn a_websocket_carries_messages_larger_than_a_frame_and_its_close() {
    let router = Router::new().route(
        "/api/v1/ws",
        get(|upgrade: WebSocketUpgrade, headers: HeaderMap| async move {
            let cookie = headers["cookie"].to_str().unwrap_or("").to_owned();
            upgrade.on_upgrade(async move |mut socket| {
                let _ = socket.send(Message::Text(cookie.into())).await;
                while let Some(Ok(message)) = socket.recv().await {
                    match message {
                        Message::Text(text) if text == "bye" => {
                            let close = axum::extract::ws::CloseFrame {
                                code: 4001,
                                reason: "done".into(),
                            };
                            let _ = socket.send(Message::Close(Some(close))).await;
                            return;
                        }
                        message => {
                            let _ = socket.send(message).await;
                        }
                    }
                }
            })
        }),
    );
    let mut page = Page::new(
        router,
        offered(&[("host", "d-1.example"), ("cookie", "session=mine")]),
    );
    page.send(1, Kind::Socket, br#"{"path":"/api/v1/ws?x=1"}"#);
    assert_eq!(page.next().await.1, Kind::Socket);
    assert_eq!(page.next().await, (1, Kind::Text, b"session=mine".to_vec()));
    let large = vec![9_u8; 2 * CHUNK + 5];
    for frame in frame::message(1, false, &large) {
        let (id, kind, payload) = frame::decode(&frame).expect("frame");
        page.send(id, kind, payload);
    }
    let mut back = Vec::new();
    loop {
        let (_, kind, bytes) = page.next().await;
        back.extend(bytes);
        if kind == Kind::Binary {
            break;
        }
        assert_eq!(kind, Kind::BinaryPart);
    }
    assert_eq!(back, large);
    page.send(1, Kind::Text, b"bye");
    let (_, kind, close) = page.next().await;
    assert_eq!(kind, Kind::Close);
    assert_eq!(
        serde_json::from_slice::<Value>(&close).expect("close"),
        json!({"code": 4001, "reason": "done"})
    );
}

/// A page's end of the route, as a browser would hold it.
struct Browser {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    channel: str0m::channel::ChannelId,
}

impl Browser {
    async fn open(state: &crate::AppState, base: Base) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").await.expect("socket");
        let local = socket.local_addr().expect("address");
        let mut rtc = Rtc::builder().build(Instant::now());
        rtc.add_local_candidate(Candidate::host(local, "udp").expect("candidate"));
        let mut changes = rtc.sdp_api();
        let channel = changes.add_channel("api".into());
        let (offer, pending) = changes.apply().expect("offer");
        let lease = state.lan_routes.lease("token").expect("a free route");
        let answer = super::peer::start(
            state.clone(),
            base,
            &offer.to_sdp_string(),
            &["127.0.0.1".parse().expect("ip")],
            lease,
        )
        .await
        .expect("answer");
        let answer = SdpAnswer::from_sdp_string(&answer).expect("sdp");
        rtc.sdp_api()
            .accept_answer(pending, answer)
            .expect("accept answer");
        let mut browser = Self {
            rtc,
            socket,
            local,
            channel,
        };
        browser
            .until(|event| matches!(event, Event::ChannelOpen(..)).then_some(()))
            .await;
        browser
    }

    async fn until<T>(&mut self, mut found: impl FnMut(Event) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut buffer = vec![0; 2_000];
        loop {
            assert!(
                Instant::now() < deadline,
                "the route did not answer in time"
            );
            let wake = match self.rtc.poll_output().expect("output") {
                Output::Timeout(wake) => wake,
                Output::Transmit(packet) => {
                    let _ = self
                        .socket
                        .send_to(&packet.contents, packet.destination)
                        .await;
                    continue;
                }
                Output::Event(event) => {
                    if let Some(value) = found(event) {
                        return value;
                    }
                    continue;
                }
            };
            tokio::select! {
                Ok((length, from)) = self.socket.recv_from(&mut buffer) => {
                    if let Ok(packet) =
                        Receive::new(Protocol::Udp, from, self.local, &buffer[..length])
                    {
                        self.rtc
                            .handle_input(Input::Receive(Instant::now(), packet))
                            .expect("input");
                    }
                }
                () = tokio::time::sleep_until(wake.into()) => {}
            }
            self.rtc
                .handle_input(Input::Timeout(Instant::now()))
                .expect("time");
        }
    }

    async fn status(&mut self, id: u32, path: &str) -> u64 {
        let head = encode(id, Kind::Head, &get_head(path));
        assert!(
            self.rtc
                .channel(self.channel)
                .expect("channel")
                .write(true, &head)
                .expect("write")
        );
        self.until(|event| {
            let Event::ChannelData(data) = event else {
                return None;
            };
            let (from, kind, payload) = frame::decode(&data.data)?;
            (from == id && kind == Kind::Head)
                .then(|| serde_json::from_slice::<Value>(payload).expect("head"))
        })
        .await["status"]
            .as_u64()
            .expect("status")
    }
}

#[tokio::test]
async fn a_route_is_never_this_computer_and_ends_with_its_token() {
    let temp = tempfile::tempdir().expect("home");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("layout");
    home.initialize().expect("initialize");
    let tokens = AccessTokenStore::new(home.clone()).expect("tokens");
    let create = || {
        tokens
            .create("admin", Vec::new(), true, None)
            .expect("token")
    };
    // One administrator always stays, so the other can be revoked.
    create();
    let token = create();
    let state = crate::test_state(home);

    // Same computer, loopback peer, loopback address: still not passwordless.
    let mut local = Browser::open(&state, offered(&[("host", "127.0.0.1:8848")])).await;
    assert_eq!(local.status(1, "/api/v1/web_mods").await, 401);

    let cookie = format!("cccc_access_8848={}", token.token);
    let mut page = Browser::open(
        &state,
        offered(&[("host", "127.0.0.1:8848"), ("cookie", &cookie)]),
    )
    .await;
    assert_eq!(page.status(1, "/api/v1/web_mods").await, 200);
    tokens
        .delete(&token.token_id())
        .expect("revoke")
        .expect("a token");
    assert_eq!(page.status(2, "/api/v1/web_mods").await, 401);

    // Signing out ends the route itself and says so, instead of leaving the page to notice.
    state.lan_routes.end_token("token");
    page.until(|event| match event {
        Event::ChannelData(data) => {
            (frame::decode(&data.data)? == (0, Kind::Cancel, &[][..])).then_some(())
        }
        _ => None,
    })
    .await;
}

#[test]
fn one_credential_cannot_take_every_route_and_gives_its_own_back() {
    let routes = Arc::new(super::LanRoutes::default());
    let mut own = Vec::new();
    while let Some(lease) = routes.lease("one") {
        own.push(lease);
    }
    assert_eq!(own.len(), super::MAX_ROUTES_PER_TOKEN);
    assert!(routes.lease("other").is_some());
    own.pop();
    assert!(routes.lease("one").is_some());
}

#[test]
fn the_host_is_kept_when_the_offer_names_it_only_in_its_target() {
    let uri = "https://d-1.example/api/v1/lan_route".parse().expect("uri");
    let base = Base::from_offer(&HeaderMap::new(), &uri);
    let mut headers = HeaderMap::new();
    headers.insert("host", "lan".parse().expect("header"));
    headers.insert("cookie", "session=other".parse().expect("header"));
    base.apply(&mut headers, PEER);
    assert_eq!(headers["host"], "d-1.example");
    assert!(!headers.contains_key("cookie"));
}

#[tokio::test]
async fn a_page_cannot_make_the_host_hold_more_than_its_share() {
    assert!(frame::decode(&encode(0, Kind::Ping, &[0; 17])).is_none());
    assert!(frame::decode(&encode(1, Kind::Data, &[0; CHUNK + 1])).is_none());
    // Messages that are never finished, over several sockets.
    let mut page = Page::new(Router::new(), offered(&[]));
    let mut held = 0;
    let refused = (1..100).find_map(|id| {
        let head = br#"{"path":"/api/v1/ws"}"#;
        let _ = page.streams.receive(id, Kind::Socket, head, PEER);
        for _ in 0..256 {
            let part = [0; CHUNK];
            if let Some(frame) = page.streams.receive(id, Kind::BinaryPart, &part, PEER) {
                return Some(frame);
            }
            held += CHUNK;
        }
        None
    });
    assert!(refused.is_some());
    assert_eq!(held, 32 * 1024 * 1024);
}
