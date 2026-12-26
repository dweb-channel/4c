//! T1056 B12/B13: the not-ready notice a Chet-routed private chat receives
//! while its message waits because Chet cannot start. Driven through the
//! Group's notice step and the real DingTalk sender, against a fake DingTalk.
use super::*;
use axum::{Json as AxumJson, Router, extract::State, routing::post};
use std::sync::Mutex as StdMutex;

struct FakeToken;

#[async_trait]
impl super::super::dingtalk_outbound_media::AttachmentMedia for FakeToken {
    async fn upload(&self, _: &[u8], _: &str, _: &str, _: &str) -> Result<String, String> {
        unreachable!("notices carry no files")
    }

    async fn access_token(&self) -> Result<String, String> {
        Ok("notice-token".into())
    }
}

#[derive(Clone, Default)]
struct Fake {
    sent: Arc<StdMutex<Vec<(String, Value)>>>,
    failing: Arc<StdMutex<bool>>,
}

async fn capture(
    State(fake): State<Fake>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    AxumJson(body): AxumJson<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    fake.sent
        .lock()
        .expect("sent")
        .push((uri.path().to_owned(), body));
    if *fake.failing.lock().expect("failing") {
        return (axum::http::StatusCode::BAD_GATEWAY, "down").into_response();
    }
    AxumJson(json!({"processQueryKey":"accepted"})).into_response()
}

struct Fixture {
    _temp: tempfile::TempDir,
    sender: DingTalkOutboundSender,
    fake: Fake,
    notices: crate::chet_im_notice::NoticeLimiter,
}

const BRIDGE: &str = "g_bridge";
const ROBOT: &str = "robot-1";

impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let fake = Fake::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let app = Router::new()
            .route("/v1.0/robot/oToMessages/batchSend", post(capture))
            .route("/v1.0/robot/groupMessages/send", post(capture))
            .with_state(fake.clone());
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("fake DingTalk");
        });
        let sender = DingTalkOutboundSender::for_test(
            home,
            BRIDGE,
            Arc::new(FakeToken),
            base,
            "fallback-robot".into(),
        );
        Self {
            _temp: temp,
            sender,
            fake,
            notices: Default::default(),
        }
    }

    /// One pass of the Group's notice step; returns what DingTalk received.
    async fn pass(&mut self, status: Value, work: &Value) -> Vec<(String, Value)> {
        send_not_ready_notices(
            &status,
            &mut self.notices,
            work,
            BRIDGE,
            ROBOT,
            &self.sender,
        )
        .await;
        std::mem::take(&mut *self.fake.sent.lock().expect("sent"))
    }
}

fn waiting(chat_id: &str, sender_id: &str, message_id: &str) -> Value {
    waiting_on(BRIDGE, ROBOT, chat_id, sender_id, message_id)
}

fn waiting_on(group: &str, robot: &str, chat: &str, sender: &str, message: &str) -> Value {
    json!({"id": uuid::Uuid::new_v4(), "input": {
        "platform":"dingtalk","robot_code":robot,"chat_id":chat,"message_id":message,
        "sender_id":sender,"sender_name":"Owner","group_id":group,"text":"hi",
        "has_attachments":false
    }})
}

fn not_ready(code: &str) -> Value {
    json!({"generation": null, "start_problem": {"code": code}})
}

fn notice(sent: &(String, Value)) -> (String, Value, String) {
    let (path, body) = sent;
    let params: Value =
        serde_json::from_str(body["msgParam"].as_str().expect("msgParam")).expect("params JSON");
    (path.clone(), body["userIds"].clone(), params.to_string())
}

// B12: one notice per chat however many of its messages wait, only to the
// chat's own person by one-to-one message, only for this bridge's inputs.
#[tokio::test]
async fn each_waiting_chat_gets_one_notice() {
    let mut fixture = Fixture::new().await;
    let work = json!({"waiting": [
        waiting("cid-a", "staff-a", "m1"),
        waiting("cid-a", "staff-a", "m2"),
        waiting("cid-a", "staff-a", "m3"),
        waiting("cid-b", "staff-b", "m4"),
        // Another Group's bridge, or another robot, sends its own.
        waiting_on("g_other", ROBOT, "cid-c", "staff-c", "m5"),
        waiting_on(BRIDGE, "robot-2", "cid-d", "staff-d", "m6"),
    ], "undelivered": []});
    let sent = fixture.pass(not_ready("start_timeout"), &work).await;
    let notices: Vec<_> = sent.iter().map(notice).collect();
    assert_eq!(notices.len(), 2, "{notices:?}");
    let text = crate::chet_im_notice::notice_text("start_timeout");
    for ((path, users, params), staff) in notices.iter().zip(["staff-a", "staff-b"]) {
        assert_eq!(path, "/v1.0/robot/oToMessages/batchSend");
        assert_eq!(users, &json!([staff]));
        assert!(params.contains(&text), "{params}");
    }
    assert_eq!(sent[0].1["robotCode"], ROBOT);

    // The same problem on the next passes: nothing more.
    assert!(
        fixture
            .pass(not_ready("start_timeout"), &work)
            .await
            .is_empty()
    );
    assert!(
        fixture
            .pass(not_ready("start_timeout"), &work)
            .await
            .is_empty()
    );
}

// B12: nothing while Chet runs, or when no input waits, or when Chet has no
// reported problem.
#[tokio::test]
async fn no_notice_without_a_waiting_input_and_a_start_problem() {
    let mut fixture = Fixture::new().await;
    let work = json!({"waiting": [waiting("cid-a", "staff-a", "m1")], "undelivered": []});
    let running = json!({"generation": "gen-1", "start_problem": {"code": "start_timeout"}});
    assert!(fixture.pass(running, &work).await.is_empty());
    assert!(
        fixture
            .pass(json!({"generation": null, "start_problem": null}), &work)
            .await
            .is_empty()
    );
    let empty = json!({"waiting": [], "undelivered": []});
    assert!(
        fixture
            .pass(not_ready("start_timeout"), &empty)
            .await
            .is_empty()
    );
}

// B13: a different problem is news; a successful start resets the limit, so
// the same problem afterwards notifies again.
#[tokio::test]
async fn a_new_problem_or_a_start_in_between_notifies_again() {
    let mut fixture = Fixture::new().await;
    let work = json!({"waiting": [waiting("cid-a", "staff-a", "m1")], "undelivered": []});
    assert_eq!(
        fixture.pass(not_ready("start_timeout"), &work).await.len(),
        1
    );
    let untrusted = fixture
        .pass(not_ready("claude_workspace_untrusted"), &work)
        .await;
    assert_eq!(untrusted.len(), 1);
    assert!(
        notice(&untrusted[0])
            .2
            .contains(&crate::chet_im_notice::notice_text(
                "claude_workspace_untrusted"
            ))
    );
    assert!(
        fixture
            .pass(not_ready("start_timeout"), &work)
            .await
            .is_empty()
    );

    // Chet started (a generation), then failed the same way again.
    let running = json!({"generation": "gen-1", "start_problem": null});
    assert!(fixture.pass(running, &work).await.is_empty());
    assert_eq!(
        fixture.pass(not_ready("start_timeout"), &work).await.len(),
        1
    );
}

// B13, as implemented: a notice DingTalk refused still counts toward the
// hour, so it is not retried every pass.
#[tokio::test]
async fn a_failed_notice_is_not_retried_within_the_hour() {
    let mut fixture = Fixture::new().await;
    *fixture.fake.failing.lock().expect("failing") = true;
    let work = json!({"waiting": [waiting("cid-a", "staff-a", "m1")], "undelivered": []});
    let attempted = fixture.pass(not_ready("start_timeout"), &work).await;
    assert!(!attempted.is_empty(), "one attempt was made");
    assert!(
        attempted
            .iter()
            .all(|(path, _)| path != "/v1.0/robot/groupMessages/send"),
        "a private notice never falls back to a group"
    );
    *fixture.fake.failing.lock().expect("failing") = false;
    assert!(
        fixture
            .pass(not_ready("start_timeout"), &work)
            .await
            .is_empty()
    );
}
