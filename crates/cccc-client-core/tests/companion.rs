use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use cccc_client_core::{
    ActionRequest, ActionState, ClientCore, ClientError, CoreEvent, HostStatus, SecureStore,
    SecureStoreError, TransportMode,
};
use cccc_contracts::DaemonRequest;
use cccc_contracts::companion::{PairingSessionCreateRequest, PushPlatform};
use cccc_contracts::relay_crypto::{e2ee_key_fingerprint, encode_key_b64};
use cccc_core::companion_devices::CompanionDeviceStore;
use cccc_core::push_devices::PushDeviceStore;
use cccc_core::relay_config::{RelayConfig, RelayE2eeIdentity};
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Value, json};

#[derive(Default)]
struct Secrets(Mutex<HashMap<String, Vec<u8>>>);

impl Secrets {
    fn count(&self) -> usize {
        self.0.lock().expect("secrets").len()
    }
}

impl SecureStore for Secrets {
    fn load(&self, name: String) -> Result<Option<Vec<u8>>, SecureStoreError> {
        Ok(self.0.lock().expect("secrets").get(&name).cloned())
    }
    fn save(&self, name: String, secret: Vec<u8>) -> Result<(), SecureStoreError> {
        self.0.lock().expect("secrets").insert(name, secret);
        Ok(())
    }
    fn delete(&self, name: String) -> Result<(), SecureStoreError> {
        self.0.lock().expect("secrets").remove(&name);
        Ok(())
    }
}

struct Client {
    core: Arc<ClientCore>,
    secrets: Arc<Secrets>,
    database: std::path::PathBuf,
    _folder: tempfile::TempDir,
}

fn client() -> Client {
    let folder = tempfile::tempdir().expect("folder");
    let database = folder.path().join("cache.sqlite");
    let secrets = Arc::new(Secrets::default());
    Client {
        core: open(&database, &secrets),
        secrets,
        database,
        _folder: folder,
    }
}

fn open(database: &std::path::Path, secrets: &Arc<Secrets>) -> Arc<ClientCore> {
    ClientCore::open(database.display().to_string(), secrets.clone()).expect("client")
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move { axum::serve(listener, app).await });
    format!("http://{address}")
}

/// An address where nothing listens.
async fn nowhere() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    format!("http://{}", listener.local_addr().expect("address"))
}

/// A stand-in Host whose failures a test controls.
#[derive(Default)]
struct Fake {
    host_id: String,
    revoked: bool,
    summary: String,
    streams: usize,
    /// Apply the next control call, then lose the answer.
    lose_answer: bool,
    /// Body of every control call received.
    calls: Vec<Value>,
    refuse: Option<&'static str>,
    /// Seconds this Host's clock is ahead of the device's.
    clock_ahead: i64,
    /// Another Host now answers here, one that never knew the device.
    replaced: bool,
    /// The relay address and key this Host names.
    relay: Option<(&'static str, [u8; 32])>,
}

type Shared = Arc<Mutex<Fake>>;

fn refusal(status: StatusCode, code: &str) -> Response {
    let body = json!({"ok": false, "error": {"code": code, "message": "no", "details": {}}});
    (status, Json(body)).into_response()
}

async fn fake_exchange(State(fake): State<Shared>) -> Json<Value> {
    let host_id = fake.lock().expect("fake").host_id.clone();
    Json(json!({"ok": true, "result": {
        "host_id": host_id,
        "device_token": "dev_fixture-token",
        "device": {
            "device_id": format!("dev_{host_id}"), "device_name": "phone", "public_key": "",
            "scopes": ["read", "reply", "approve"], "allowed_groups": [],
            "paired_at": "2026-12-25T00:00:00Z"
        }
    }}))
}

async fn fake_identity(State(fake): State<Shared>) -> Json<Value> {
    let fake = fake.lock().expect("fake");
    let host_id = if fake.replaced {
        "someone else"
    } else {
        &fake.host_id
    };
    let server_time = chrono::Utc::now().timestamp() + fake.clock_ahead;
    let relay_url = fake.relay.map(|(url, _)| url);
    let key = fake.relay.map(|(_, key)| encode_key_b64(&key));
    Json(json!({"ok": true, "result":
        {"host_id": host_id, "host_public_key": "", "server_time": server_time,
         "relay_url": relay_url, "host_e2ee_public_key": key}}))
}

async fn fake_needs_you(State(fake): State<Shared>, headers: HeaderMap) -> Response {
    let fake = fake.lock().expect("fake");
    let signed_at = headers["x-cccc-device-timestamp"].to_str().expect("text");
    let signed_at: i64 = signed_at.parse().expect("seconds");
    let skew = chrono::Utc::now().timestamp() + fake.clock_ahead - signed_at;
    if fake.revoked || fake.replaced || skew.abs() > 300 {
        return refusal(StatusCode::UNAUTHORIZED, "auth_required");
    }
    // The same Group, member and request on every Host: only `host_id` differs.
    Json(json!({"ok": true, "result": {
        "host_id": fake.host_id, "generated_at": "2026-12-25T00:00:00Z", "total_count": 1,
        "items": [{
            "host_id": fake.host_id, "group_id": "g_1", "actor_id": "dev",
            "kind": "waiting_approval", "since": "2026-12-25T00:00:00Z", "summary": fake.summary,
            "action_payload": {"generation": "gen", "request_id": "r1", "interaction_kind": "permission"}
        }],
        "groups": []
    }}))
    .into_response()
}

async fn fake_control(
    State(fake): State<Shared>,
    Path(_): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let mut fake = fake.lock().expect("fake");
    fake.calls.push(body);
    if let Some(code) = fake.refuse {
        return refusal(StatusCode::BAD_REQUEST, code);
    }
    if std::mem::take(&mut fake.lose_answer) {
        return (StatusCode::BAD_GATEWAY, "proxy error").into_response();
    }
    Json(json!({"ok": true, "result": {"responded": true}})).into_response()
}

/// Every stream ends after one event, as a flaky network would make it.
async fn fake_stream(State(fake): State<Shared>) -> impl IntoResponse {
    fake.lock().expect("fake").streams += 1;
    let notice = json!({"v": 1, "id": "e1", "ts": "", "kind": "chat.message", "group_id": "g_1"});
    Sse::new(futures_util::stream::iter([Ok::<
        _,
        std::convert::Infallible,
    >(
        SseEvent::default().event("event").data(notice.to_string()),
    )]))
}

async fn fake_cancel_reply_request(
    State(fake): State<Shared>,
    Path((group_id, source_event_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let mut fake = fake.lock().expect("fake");
    if body != json!({}) {
        return refusal(StatusCode::BAD_REQUEST, "non_empty_cancel_body");
    }
    if let Some(code) = fake.refuse {
        let status = match code {
            "scope_denied" => StatusCode::FORBIDDEN,
            "reply_request_closed" => StatusCode::CONFLICT,
            _ => StatusCode::BAD_REQUEST,
        };
        return refusal(status, code);
    }
    fake.calls.push(json!({
        "op": "cancel_reply_request",
        "group_id": group_id,
        "source_event_id": source_event_id,
    }));
    fake.summary = "cancelled".into();
    Json(json!({"ok": true, "result": {"cancelled": true}})).into_response()
}

async fn fake_host(host_id: &str) -> (Shared, String) {
    let fake = Arc::new(Mutex::new(Fake {
        host_id: host_id.into(),
        summary: "first".into(),
        ..Fake::default()
    }));
    let app = Router::new()
        .route("/api/v1/devices/pairing/exchange", post(fake_exchange))
        .route("/api/v1/host/identity", get(fake_identity))
        .route("/api/v1/needs-you", get(fake_needs_you))
        .route("/api/v1/events/stream", get(fake_stream))
        .route(
            "/api/v1/groups/{group}/actors/{actor}/headless/control",
            post(fake_control),
        )
        .route(
            "/api/v1/groups/{group}/messages/{source_event_id}/reply-request/cancel",
            post(fake_cancel_reply_request),
        )
        .with_state(fake.clone());
    (fake, serve(app).await)
}

async fn pair_fake(client: &Client, host_id: &str) -> (Shared, String) {
    let (fake, address) = fake_host(host_id).await;
    let qr = json!({"v": 1, "host_id": host_id, "host_public_key": "", "pairing_id": "p",
        "pairing_code": "c", "expires_at": "2999-01-01T00:00:00Z"});
    client
        .core
        .clone()
        .pair(
            Some(address.clone()),
            qr.to_string(),
            "phone".into(),
            host_id.into(),
        )
        .await
        .expect("paired");
    (fake, address)
}

fn decide(allow: bool) -> ActionRequest {
    ActionRequest::Decide {
        group_id: "g_1".into(),
        actor_id: "dev".into(),
        generation: "gen".into(),
        request_id: "r1".into(),
        allow,
    }
}

fn edit(fake: &Shared, change: impl FnOnce(&mut Fake)) {
    change(&mut fake.lock().expect("fake"));
}

#[tokio::test]
async fn an_offline_or_revoked_host_leaves_the_others_working() {
    let client = client();
    let (healthy, _) = pair_fake(&client, "healthy").await;
    let (_, _) = pair_fake(&client, "offline").await;
    let (revoked, _) = pair_fake(&client, "revoked").await;
    let inbox = client.core.refresh().await.expect("inbox");
    let keys: std::collections::HashSet<_> = inbox.entries.iter().map(|e| &e.key).collect();
    assert_eq!(keys.len(), 3, "identical IDs on different Hosts stay apart");

    client
        .core
        .clone()
        .set_host_address("offline".into(), nowhere().await)
        .await
        .expect("moved");
    let waiting = client
        .core
        .submit("offline".into(), decide(true), None)
        .await
        .expect("stored offline");
    assert_eq!(waiting.state, ActionState::Pending);
    edit(&healthy, |fake| fake.summary = "second".into());
    // The answer gets lost, so this action is still waiting when the pairing is revoked.
    edit(&revoked, |fake| fake.lose_answer = true);
    let lost = client
        .core
        .submit("revoked".into(), decide(true), None)
        .await
        .expect("stored");
    assert_eq!(lost.state, ActionState::Pending);
    edit(&revoked, |fake| fake.revoked = true);

    let inbox = client.core.refresh().await.expect("inbox");
    let shown: Vec<_> = inbox
        .entries
        .iter()
        .map(|entry| (entry.host_id.as_str(), entry.summary.as_str()))
        .collect();
    assert_eq!(shown, [("healthy", "second"), ("offline", "first")]);
    let statuses: Vec<_> = inbox.hosts.iter().map(|host| host.status).collect();
    assert_eq!(
        statuses,
        [HostStatus::Online, HostStatus::Offline, HostStatus::Revoked]
    );
    // Revocation removed that Host's queue and key, and nobody else's.
    assert!(
        client
            .core
            .actions("revoked".into())
            .expect("actions")
            .is_empty()
    );
    assert_eq!(
        client
            .core
            .actions("offline".into())
            .expect("actions")
            .len(),
        1
    );
    assert_eq!(client.secrets.count(), 2);
    assert_eq!(
        client
            .core
            .submit("revoked".into(), decide(true), None)
            .await,
        Err(ClientError::Revoked)
    );
}

#[tokio::test]
async fn a_wrong_clock_or_another_host_is_not_a_revocation() {
    let client = client();
    let (fake, _) = pair_fake(&client, "host").await;
    edit(&fake, |fake| fake.clock_ahead = 3600);
    let inbox = client.core.refresh().await.expect("inbox");
    assert_eq!(inbox.hosts[0].status, HostStatus::Online);
    assert_eq!(inbox.entries.len(), 1);

    edit(&fake, |fake| {
        fake.replaced = true;
        fake.lose_answer = true;
    });
    let waiting = client.core.submit("host".into(), decide(true), None).await;
    assert_eq!(waiting.expect("stored").state, ActionState::Pending);
    assert_eq!(
        client.core.refresh_host("host".into()).await,
        Err(ClientError::HostMismatch)
    );
    let inbox = client.core.inbox().expect("inbox");
    assert_eq!(inbox.hosts[0].status, HostStatus::Offline);
    assert_eq!(inbox.entries.len(), 1);
    assert_eq!(
        client.core.actions("host".into()).expect("actions").len(),
        1
    );
    assert_eq!(client.secrets.count(), 1);
}

#[tokio::test]
async fn a_dropped_stream_reconnects_and_refreshes() {
    let client = client();
    let (fake, _) = pair_fake(&client, "host").await;
    let mut events = client.core.subscribe();
    client.core.clone().start().await.expect("started");
    let reconnected = async {
        while fake.lock().expect("fake").streams < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        edit(&fake, |fake| fake.summary = "after reconnect".into());
        while client.core.inbox().expect("inbox").entries[0].summary != "after reconnect" {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), reconnected)
        .await
        .expect("reconnected");
    client.core.stop();
    let mut seen = Vec::new();
    while let Ok(event) = events.try_recv() {
        seen.push(event);
    }
    assert!(seen.contains(&CoreEvent::MessagesChanged {
        host_id: "host".into(),
        group_id: "g_1".into()
    }));
}

#[tokio::test]
async fn an_action_is_sent_again_with_its_key_until_the_host_settles_it() {
    let client = client();
    let (fake, _) = pair_fake(&client, "host").await;
    client.core.refresh().await.expect("inbox");
    edit(&fake, |fake| fake.lose_answer = true);
    let first = client
        .core
        .submit("host".into(), decide(true), None)
        .await
        .expect("stored");
    assert_eq!(first.state, ActionState::Pending);
    // It may have arrived, so it can neither be reversed nor taken back.
    assert!(matches!(
        client.core.submit("host".into(), decide(false), None).await,
        Err(ClientError::Conflict { .. })
    ));
    assert!(
        !client
            .core
            .discard_action("host".into(), first.action_id.clone())
            .expect("discard")
    );

    // The app restarts, then a second tap repeats the same decision.
    let core = open(&client.database, &client.secrets);
    let again = core
        .submit("host".into(), decide(true), None)
        .await
        .expect("sent");
    assert_eq!(
        (&again.action_id, again.state),
        (&first.action_id, ActionState::Done)
    );
    core.refresh().await.expect("inbox");
    {
        let calls = &fake.lock().expect("fake").calls;
        assert_eq!(calls.len(), 2, "a settled action is not sent again");
        assert_eq!(calls[0], calls[1]);
        assert_eq!(calls[0]["idempotency_key"], first.action_id.as_str());
    }

    // A refusal is final, is kept for the user, and allows a new decision.
    edit(&fake, |fake| fake.refuse = Some("idempotency_conflict"));
    let request = ActionRequest::Decide {
        group_id: "g_1".into(),
        actor_id: "dev".into(),
        generation: "gen".into(),
        request_id: "r2".into(),
        allow: true,
    };
    let refused = core
        .submit("host".into(), request.clone(), None)
        .await
        .expect("refused");
    assert_eq!(refused.state, ActionState::Failed);
    assert_eq!(refused.error_code.as_deref(), Some("idempotency_conflict"));
    core.refresh().await.expect("inbox");
    assert_eq!(fake.lock().expect("fake").calls.len(), 3);
    edit(&fake, |fake| fake.refuse = None);
    let retried = core
        .submit("host".into(), request, None)
        .await
        .expect("sent");
    assert_eq!(retried.state, ActionState::Done);
}

async fn start_daemon(home: &HomeLayout) {
    let daemon_home = home.clone();
    tokio::spawn(async move { cccc_daemon::run(daemon_home).await });
    let address_file = home.daemon_dir().join("ccccd.addr.json");
    until("daemon", async || address_file.exists()).await;
}

fn ask_daemon(
    home: &HomeLayout,
    group_id: &str,
    op: &str,
    args: Value,
) -> impl Future<Output = serde_json::Map<String, Value>> + use<> {
    let client = cccc_client::DaemonClient::new(home.clone());
    let mut args = args.as_object().cloned().expect("args");
    args.insert("group_id".into(), json!(group_id));
    let op = op.to_owned();
    async move {
        let answer = client.call(&DaemonRequest { v: 1, op, args }).await;
        let answer = answer.expect("daemon call");
        assert!(answer.ok, "{:?}", answer.error);
        answer.result
    }
}

async fn until(what: &str, reached: impl AsyncFn() -> bool) {
    let waiting = async {
        while !reached().await {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"));
}

/// The whole path against the real daemon and Web server.
#[tokio::test(flavor = "multi_thread")]
async fn works_with_a_real_host_from_pairing_to_revocation() {
    let folder = tempfile::tempdir().expect("folder");
    let home = HomeLayout::from_path(folder.path().join("home")).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let group = groups.create("fixture", "").expect("group");
    start_daemon(&home).await;
    let daemon = |op: &str, args: Value| ask_daemon(&home, &group.group_id, op, args);
    daemon(
        "actor_add",
        json!({"actor_id": "lead", "runtime": "custom", "by": "user"}),
    )
    .await;
    let asked = daemon(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "request_reply", "text": "Deploy now?",
            "question": {"v": 1, "prompt": "Deploy now?", "options": [{"label": "Yes"}, {"label": "No"}]}}),
    )
    .await;
    let question = asked["event"]["id"].as_str().expect("question").to_owned();

    let web = cccc_web::app(home.clone());
    let signed_only = Router::new().fallback(any(move |request: Request| {
        let web = web.clone();
        async move {
            if request.headers().contains_key("authorization") {
                return StatusCode::IM_A_TEAPOT.into_response();
            }
            tower_call(web, request).await
        }
    }));
    let address = serve(signed_only).await;
    let devices = CompanionDeviceStore::new(home.clone()).expect("devices");
    let session = devices
        .create_pairing_session(PairingSessionCreateRequest::default())
        .expect("session");
    let client = client();
    let host = client
        .core
        .clone()
        .pair(
            Some(address.clone()),
            session.qr_payload,
            "phone".into(),
            "Mac".into(),
        )
        .await
        .expect("paired");
    let host_id = host.host_id.clone();

    let inbox = client.core.refresh().await.expect("inbox");
    assert_eq!(inbox.hosts[0].status, HostStatus::Online);
    let entry = &inbox.entries[0];
    assert_eq!(entry.event_id.as_ref(), Some(&question));
    let choices: Value =
        serde_json::from_str(entry.question_json.as_deref().expect("choices")).expect("JSON");
    let choice = choices["options"][0]["id"].as_str().expect("choice");
    client
        .core
        .register_push(
            host_id.clone(),
            PushPlatform::Apns,
            "fixture-push".into(),
            true,
        )
        .await
        .expect("push");
    let push = PushDeviceStore::new(home.clone()).expect("push");
    let registered = push.list().expect("list");
    assert_eq!(
        registered[0].device_id.as_deref(),
        Some(host.device_id.as_str())
    );

    // Decided offline, delivered once after the Host is back.
    let core = &client.core;
    let move_to = |address| core.clone().set_host_address(host_id.clone(), address);
    move_to(nowhere().await).await.expect("offline");
    for (key, request) in [
        (
            "answer-key",
            ActionRequest::Answer {
                group_id: group.group_id.clone(),
                source_event_id: question.clone(),
                option_id: Some(choice.to_owned()),
                text: Some("After lunch".into()),
            },
        ),
        (
            "send-key",
            ActionRequest::Send {
                group_id: group.group_id.clone(),
                to: vec!["user".into()],
                text: "Thanks".into(),
            },
        ),
    ] {
        let action = core
            .submit(host_id.clone(), request, Some(key.into()))
            .await
            .expect("stored");
        assert_eq!(action.state, ActionState::Pending);
    }
    move_to(address.clone()).await.expect("online");
    core.refresh().await.expect("sent");
    core.refresh().await.expect("nothing left");
    let actions = core.actions(host_id.clone()).expect("actions");
    assert!(
        actions
            .iter()
            .all(|action| action.state == ActionState::Done),
        "{actions:?}"
    );

    // The Host itself treats a repeated key as the same message.
    let repeated = tower_call(
        cccc_web::app(home.clone()),
        repeat_send(&home, &group.group_id),
    )
    .await;
    assert_eq!(repeated.status(), StatusCode::OK);

    let sync = || core.sync_messages(host_id.clone(), group.group_id.clone(), 3);
    let messages = sync().await.expect("newest");
    assert_eq!(
        messages.len(),
        3,
        "each message is there once: {messages:?}"
    );
    assert_eq!(messages[0].event_id, question);
    assert_eq!(messages[1].reply_to.as_ref(), Some(&question));
    assert_eq!(messages[2].text, "Thanks");
    let mut events = core.subscribe();
    core.clone().start().await.expect("live");
    let mut wait_for = async |wanted: CoreEvent| {
        let seen = async { while events.recv().await.expect("event") != wanted {} };
        tokio::time::timeout(Duration::from_secs(20), seen)
            .await
            .expect("live event");
    };
    wait_for(CoreEvent::InboxChanged {
        host_id: host_id.clone(),
    })
    .await;
    daemon(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "send", "text": "Later"}),
    )
    .await;
    wait_for(CoreEvent::MessagesChanged {
        host_id: host_id.clone(),
        group_id: group.group_id.clone(),
    })
    .await;
    core.stop();
    let newer = sync().await.expect("only the new one");
    assert_eq!(newer[..2], messages[1..]);
    assert_eq!(newer[2].text, "Later");

    assert_eq!(core.refresh().await.expect("inbox").entries.len(), 1);
    core.mark_read(
        host_id.clone(),
        group.group_id.clone(),
        newer[2].event_id.clone(),
    )
    .await
    .expect("read");
    assert!(core.inbox().expect("inbox").entries.is_empty());

    let reply = ActionRequest::Reply {
        group_id: group.group_id.clone(),
        event_id: newer[2].event_id.clone(),
        text: "Got it".into(),
    };
    let replied = core.submit(host_id.clone(), reply, None).await;
    let replied = replied.expect("replied");
    assert_eq!(replied.state, ActionState::Done, "{replied:?}");

    devices.revoke(&host.device_id).expect("revoked");
    let inbox = core.refresh().await.expect("inbox");
    assert_eq!(inbox.hosts[0].status, HostStatus::Revoked);
    assert!(inbox.entries.is_empty());
    let cached = core.messages(host_id.clone(), group.group_id.clone(), 10);
    assert!(cached.expect("cache").is_empty());
    assert_eq!(client.secrets.count(), 0);
}

fn repeat_send(home: &HomeLayout, group_id: &str) -> Request {
    let admin = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", vec![], true, None)
        .expect("admin");
    let body =
        json!({"text": "Thanks", "to": ["user"], "message_mode": "send", "client_id": "send-key"});
    Request::post(format!("/api/v1/groups/{group_id}/send"))
        .header("authorization", format!("Bearer {}", admin.token))
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .expect("request")
}

async fn tower_call(app: Router, request: Request) -> Response {
    use tower::ServiceExt;
    app.oneshot(request).await.expect("response")
}

/// Anyone on the network can answer at a plain HTTP address.
#[tokio::test]
async fn a_plain_address_can_name_a_relay_but_not_replace_the_hosts_key() {
    let client = client();
    let (fake, address) = pair_fake(&client, "host").await;
    let refreshed = async |url, key| {
        edit(&fake, |fake| fake.relay = Some((url, key)));
        // Setting the address again also asks about the relay again.
        let core = client.core.clone();
        core.set_host_address("host".into(), address.clone())
            .await
            .expect("address");
        client.core.refresh().await.expect("inbox").hosts.remove(0)
    };
    let known = Some(e2ee_key_fingerprint(&[1; 32]));
    let host = refreshed("https://one.test", [1; 32]).await;
    assert_eq!(host.relay_url.as_deref(), Some("https://one.test"));
    assert_eq!(host.e2ee_fingerprint, known);
    client
        .core
        .clone()
        .set_host_relay("host".into(), host.relay_url, Some(RELAY_TOKEN.into()))
        .await
        .expect("token");
    assert_eq!(client.secrets.count(), 2);

    let host = refreshed("https://two.test", [2; 32]).await;
    assert_eq!(host.relay_url.as_deref(), Some("https://one.test"));
    assert_eq!(host.e2ee_fingerprint, known);
    // The Host moved to another relay, which must not receive the token of the first.
    let host = refreshed("https://two.test", [1; 32]).await;
    assert_eq!(host.relay_url.as_deref(), Some("https://two.test"));
    assert_eq!(client.secrets.count(), 1);
    // What the user turned off stays off.
    client
        .core
        .clone()
        .set_host_relay("host".into(), None, None)
        .await
        .expect("off");
    let host = refreshed("https://two.test", [1; 32]).await;
    assert_eq!(host.relay_url, None);
}

const RELAY_TOKEN: &str = "fixture-relay-token";

async fn relay() -> String {
    serve(cccc_relay::router(cccc_relay::RelayServerConfig {
        auth_token: Some(RELAY_TOKEN.into()),
        ..Default::default()
    }))
    .await
}

/// A network path to `target` that can be cut together with its open connections.
async fn network(address: &str, target: String) -> tokio::task::JoinHandle<()> {
    let listener = tokio::net::TcpListener::bind(address.trim_start_matches("http://"))
        .await
        .expect("listener");
    tokio::spawn(async move {
        let mut open = tokio::task::JoinSet::new();
        while let Ok((mut near, _)) = listener.accept().await {
            let target = target.clone();
            open.spawn(async move {
                let mut far = tokio::net::TcpStream::connect(target).await?;
                tokio::io::copy_bidirectional(&mut near, &mut far).await
            });
        }
    })
}

/// A real Host behind a real relay. First only the relay reaches it, then a direct
/// address appears, disappears and comes back.
#[tokio::test(flavor = "multi_thread")]
async fn a_relay_reaches_the_host_whenever_the_direct_address_does_not() {
    let folder = tempfile::tempdir().expect("folder");
    let home = HomeLayout::from_path(folder.path().join("home")).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let group = groups.create("fixture", "").expect("group");
    start_daemon(&home).await;
    let daemon = |op: &str, args: Value| ask_daemon(&home, &group.group_id, op, args);
    daemon(
        "actor_add",
        json!({"actor_id": "lead", "runtime": "custom", "by": "user"}),
    )
    .await;
    let relay_url = relay().await;
    RelayConfig::update(
        &home,
        serde_json::from_value(
            json!({"enabled": true, "relay_url": relay_url, "auth_token": RELAY_TOKEN}),
        )
        .expect("settings"),
    )
    .expect("relay settings");
    let web = nowhere().await.trim_start_matches("http://").to_owned();
    let port = web.rsplit(':').next().expect("port").parse().expect("port");
    let web_home = home.clone();
    tokio::spawn(async move { cccc_web::serve(web_home, "127.0.0.1", port).await });
    until("Host connects to its relay", async || {
        let health = reqwest::get(format!("{relay_url}/healthz")).await;
        let health: Value = health.expect("relay").json().await.expect("health");
        health["connected_hosts"] == 1
    })
    .await;

    let devices = CompanionDeviceStore::new(home.clone()).expect("devices");
    let code = devices
        .create_pairing_session(PairingSessionCreateRequest::default())
        .expect("session")
        .qr_payload;
    let client = client();
    let core = &client.core;
    let pair = |token: Option<&str>| {
        core.clone().pair_with_relay_token(
            None,
            code.clone(),
            "phone".into(),
            "Mac".into(),
            token.map(str::to_owned),
        )
    };
    // Without its token the relay refuses, which does not use up the code.
    assert!(matches!(
        pair(None).await,
        Err(ClientError::Unavailable { .. })
    ));
    assert_eq!(client.secrets.count(), 0);
    let host = pair(Some(RELAY_TOKEN)).await.expect("paired");
    let host_id = host.host_id.clone();
    assert_eq!(
        (host.base_url.as_str(), host.transport_mode),
        ("", TransportMode::Relay)
    );
    let key = RelayE2eeIdentity::load_or_create(&home).expect("key");
    assert_eq!(host.e2ee_fingerprint, Some(key.fingerprint()));

    // A relay the Host is not connected to means offline, never revoked.
    let send = |text: &str| ActionRequest::Send {
        group_id: group.group_id.clone(),
        to: vec!["user".into()],
        text: text.into(),
    };
    let token = Some(RELAY_TOKEN.to_owned());
    core.clone()
        .set_host_relay(host_id.clone(), Some(relay().await), token.clone())
        .await
        .expect("other relay");
    let waiting = core.submit(host_id.clone(), send("Queued"), None).await;
    assert_eq!(waiting.expect("stored").state, ActionState::Pending);
    let shown = &core.hosts().expect("hosts")[0];
    assert_eq!(
        (shown.status, shown.transport_mode),
        (HostStatus::Offline, TransportMode::Offline)
    );
    core.clone()
        .set_host_relay(host_id.clone(), Some(relay_url.clone()), token)
        .await
        .expect("relay again");
    core.refresh().await.expect("sent");
    assert_eq!(
        core.actions(host_id.clone()).expect("actions")[0].state,
        ActionState::Done
    );

    let mut events = core.subscribe();
    core.clone().start().await.expect("live");
    let mut wait_for = async |wanted: CoreEvent| {
        let seen = async { while events.recv().await.expect("event") != wanted {} };
        tokio::time::timeout(Duration::from_secs(20), seen)
            .await
            .expect("live event");
    };
    wait_for(CoreEvent::InboxChanged {
        host_id: host_id.clone(),
    })
    .await;
    let asked = daemon(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "request_reply", "text": "Deploy?",
            "question": {"v": 1, "prompt": "Deploy?", "options": [{"label": "Yes"}, {"label": "No"}]}}),
    )
    .await;
    wait_for(CoreEvent::MessagesChanged {
        host_id: host_id.clone(),
        group_id: group.group_id.clone(),
    })
    .await;
    let question = asked["event"]["id"].as_str().expect("question").to_owned();
    let entries = core.inbox().expect("inbox").entries;
    assert_eq!(entries[0].event_id.as_ref(), Some(&question));
    let later = daemon(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "send", "text": "Later"}),
    )
    .await;
    let later = later["event"]["id"].as_str().expect("message").to_owned();
    // The Host reports only the first message of a burst.
    until("the second message", async || {
        core.inbox().expect("inbox").entries.len() == 2
    })
    .await;
    core.mark_read(host_id.clone(), group.group_id.clone(), later)
        .await
        .expect("read");
    assert_eq!(core.inbox().expect("inbox").entries.len(), 1);

    let mode = || core.hosts().expect("hosts")[0].transport_mode;
    let lan = nowhere().await;
    let direct = network(&lan, web.clone()).await;
    core.clone()
        .set_host_address(host_id.clone(), lan.clone())
        .await
        .expect("direct address");
    until("direct", async || mode() == TransportMode::Direct).await;
    let mut modes = core.subscribe();
    direct.abort();
    until("back to the relay", async || mode() == TransportMode::Relay).await;
    let sent = core.submit(host_id.clone(), send("Away"), None).await;
    assert_eq!(sent.expect("sent").state, ActionState::Done);
    let direct = network(&lan, web).await;
    until("direct again", async || {
        core.refresh_host(host_id.clone()).await.expect("refresh");
        mode() == TransportMode::Direct
    })
    .await;
    let mut changes = 0;
    while let Ok(event) = modes.try_recv() {
        changes += usize::from(matches!(event, CoreEvent::HostChanged { .. }));
    }
    assert_eq!(changes, 2, "it was never shown as offline in between");
    core.stop();
    direct.abort();

    for file in std::fs::read_dir(client.database.parent().expect("folder")).expect("files") {
        let bytes = std::fs::read(file.expect("file").path()).expect("bytes");
        let token = RELAY_TOKEN.as_bytes();
        assert!(!bytes.windows(token.len()).any(|part| part == token));
    }
    devices.revoke(&host.device_id).expect("revoked");
    let inbox = core.refresh().await.expect("inbox");
    assert_eq!(inbox.hosts[0].status, HostStatus::Revoked);
    assert_eq!(
        client.secrets.count(),
        0,
        "the relay token goes with the key"
    );
}

#[tokio::test]
async fn cancel_reply_request_posts_empty_body_and_refreshes_inbox() {
    let client = client();
    let (fake, _) = pair_fake(&client, "host_cancel").await;
    client
        .core
        .cancel_reply_request("host_cancel".into(), "g_1".into(), "evt_stale".into())
        .await
        .expect("cancelled");
    let calls = fake.lock().expect("fake").calls.clone();
    assert_eq!(
        calls,
        vec![json!({
            "op": "cancel_reply_request",
            "group_id": "g_1",
            "source_event_id": "evt_stale",
        })]
    );
    let inbox = client.core.inbox().expect("inbox");
    assert_eq!(inbox.entries[0].summary, "cancelled");

    // 403 scope_denied, 409 reply_request_closed, and 400 requester_unavailable must all
    // surface as ClientError::Rejected with their exact error.code (never transient Busy).
    for (expected_status, expected_code) in [
        (403_u16, "scope_denied"),
        (409_u16, "reply_request_closed"),
        (400_u16, "requester_unavailable"),
    ] {
        edit(&fake, |f| f.refuse = Some(expected_code));
        let err = client
            .core
            .cancel_reply_request("host_cancel".into(), "g_1".into(), "evt_stale".into())
            .await
            .expect_err("expected refusal");
        match err {
            ClientError::Rejected { status, code, .. } => {
                assert_eq!(status, expected_status);
                assert_eq!(code, expected_code);
            }
            other => panic!("expected ClientError::Rejected for {expected_code}, got {other:?}"),
        }
    }
}
