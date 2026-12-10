//! T1054: POST /api/im/route, through the real router and auth. Only a
//! private chat whose one person is known can be switched to Chet; that
//! person is fixed on the record as its owner.
use super::*;
use axum::http::StatusCode;

struct RouteFixture {
    _temp: tempfile::TempDir,
    router: axum::Router,
    state: AppState,
    token: String,
    group_id: String,
    shutdown: tokio::sync::broadcast::Sender<()>,
}

impl RouteFixture {
    fn new(authorized: Value) -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("initialize");
        let store = GroupStore::new(home.clone()).expect("store");
        let group_id = store.create("Route test", "").expect("group").group_id;
        let token = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", vec![], true, None)
            .expect("admin")
            .token;
        let (shutdown, _) = tokio::sync::broadcast::channel(1);
        let (router, _, _, state) = crate::app_with_shutdown(
            home,
            shutdown.clone(),
            crate::WebMode::Normal,
            None,
            crate::LiveBinding {
                host: "127.0.0.1".into(),
                port: 0,
            },
            "route-test".into(),
        );
        update(&state, &group_id, |value| {
            value["authorized"] = authorized;
            Ok(())
        })
        .expect("seed authorized chats");
        Self {
            _temp: temp,
            router,
            state,
            token,
            group_id,
            shutdown,
        }
    }

    async fn post(&self, body: Value) -> (StatusCode, Value) {
        use tower::ServiceExt;
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/im/route")
            .header(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {}", self.token),
            )
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .expect("request");
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("body");
        // axum rejects a body it cannot parse with plain text, before the handler.
        let value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        (status, value)
    }

    fn stored(&self, chat_id: &str) -> Value {
        load(&self.state, &self.group_id).expect("state")["authorized"]
            .as_array()
            .expect("authorized")
            .iter()
            .find(|item| item["chat_id"] == chat_id)
            .cloned()
            .expect("chat record")
    }
}

impl Drop for RouteFixture {
    fn drop(&mut self) {
        let _ = self.shutdown.send(());
    }
}

fn chats() -> Value {
    json!([
        {"chat_id":"cid-direct","thread_id":"","platform":"dingtalk",
         "chat_type":"direct","owner_user_id":"staff-owner","owner_name":"Owner"},
        {"chat_id":"cid-group","thread_id":"","platform":"dingtalk","chat_type":"group"},
        {"chat_id":"cid-legacy","thread_id":"","platform":"dingtalk"},
        {"chat_id":"cid-nobody","thread_id":"","platform":"dingtalk","chat_type":"direct"}
    ])
}

fn body(group_id: &str, chat_id: &str, thread_id: Value, route: &str) -> Value {
    json!({"group_id":group_id,"chat_id":chat_id,"thread_id":thread_id,"route":route})
}

#[tokio::test]
async fn group_chat_cannot_be_routed_to_chet() {
    let fixture = RouteFixture::new(chats());
    let (status, response) = fixture
        .post(body(&fixture.group_id, "cid-group", json!(""), "chet"))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert_eq!(response["error"]["code"], "route_requires_direct_chat");
    assert!(fixture.stored("cid-group").get("route").is_none());
}

#[tokio::test]
async fn chat_of_unknown_type_cannot_be_routed_to_chet() {
    // A record from before chat types were stored, with no message seen since.
    let fixture = RouteFixture::new(chats());
    let (status, response) = fixture
        .post(body(&fixture.group_id, "cid-legacy", json!(""), "chet"))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert_eq!(response["error"]["code"], "route_requires_direct_chat");
}

#[tokio::test]
async fn private_chat_without_a_known_person_is_refused() {
    let fixture = RouteFixture::new(chats());
    let (status, response) = fixture
        .post(body(&fixture.group_id, "cid-nobody", json!(""), "chet"))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert_eq!(response["error"]["code"], "route_owner_unknown");
    assert!(fixture.stored("cid-nobody").get("route").is_none());
}

#[tokio::test]
async fn private_chat_switches_to_chet_and_back_keeping_its_owner() {
    let fixture = RouteFixture::new(chats());
    // The Web sends the thread as the number 0 when there is none (c530f0457).
    for thread_id in [json!(0), json!(""), Value::Null] {
        let (status, response) = fixture
            .post(body(&fixture.group_id, "cid-direct", thread_id, "chet"))
            .await;
        assert_eq!(status, StatusCode::OK, "{response}");
        assert_eq!(response["result"]["route"], "chet");
    }
    let stored = fixture.stored("cid-direct");
    assert_eq!(stored["route"], "chet");
    assert_eq!(stored["chat_type"], "direct");
    assert_eq!(stored["owner_user_id"], "staff-owner");

    let (status, response) = fixture
        .post(body(&fixture.group_id, "cid-direct", json!(0), "group"))
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["result"]["route"], "group");
    let stored = fixture.stored("cid-direct");
    assert_eq!(stored["route"], "group");
    assert_eq!(stored["owner_user_id"], "staff-owner");
}

#[tokio::test]
async fn any_chat_may_be_set_back_to_its_group() {
    let fixture = RouteFixture::new(chats());
    let (status, response) = fixture
        .post(body(&fixture.group_id, "cid-group", json!(""), "group"))
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["result"]["route"], "group");
}

#[tokio::test]
async fn unknown_chat_route_or_thread_is_rejected() {
    let fixture = RouteFixture::new(chats());
    let (status, response) = fixture
        .post(body(&fixture.group_id, "cid-missing", json!(""), "chet"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
    // A thread the record does not have is a different chat target.
    let (status, _) = fixture
        .post(body(&fixture.group_id, "cid-direct", json!(7), "chet"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = fixture
        .post(body(&fixture.group_id, "cid-direct", json!(true), "chet"))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = fixture
        .post(body(
            &fixture.group_id,
            "cid-direct",
            json!(""),
            "elsewhere",
        ))
        .await;
    assert!(status.is_client_error(), "unknown route value: {status}");
    assert!(fixture.stored("cid-direct").get("route").is_none());
}
