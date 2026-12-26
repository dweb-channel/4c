//! Chet's answers as DingTalk cards, over the real daemon and Web.
use super::*;

// ---- T1056 B1–B4: Chet's streamed answer in a DingTalk AI card, end to end:
// the real IM owner, Chet on the fake ACP runtime and the Group's real reply
// worker, against a fake DingTalk that records card and text requests.

#[derive(Clone, Default)]
struct FakeDingTalk {
    requests: Arc<std::sync::Mutex<Vec<(String, Value)>>>,
    fail_create: Arc<std::sync::atomic::AtomicBool>,
    fail_finalize: Arc<std::sync::atomic::AtomicBool>,
    base: String,
}

impl FakeDingTalk {
    async fn serve() -> (Self, String) {
        use axum::routing::{post, put};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let fake = Self {
            base: base.clone(),
            ..Self::default()
        };
        let app = axum::Router::new()
            .route("/v1.0/robot/oToMessages/batchSend", post(fake_dingtalk))
            .route("/v1.0/robot/groupMessages/send", post(fake_dingtalk))
            .route("/v1.0/card/instances/createAndDeliver", post(fake_dingtalk))
            .route("/v1.0/card/streaming", put(fake_dingtalk))
            .with_state(fake.clone());
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("fake DingTalk");
        });
        (fake, base)
    }

    fn requests(&self) -> Vec<(String, Value)> {
        self.requests.lock().expect("requests").clone()
    }

    fn creates(&self) -> Vec<Value> {
        self.of("/v1.0/card/instances/createAndDeliver")
    }

    fn frames(&self, finalize: bool) -> Vec<Value> {
        self.of("/v1.0/card/streaming")
            .into_iter()
            .filter(|body| body["isFinalize"] == finalize)
            .collect()
    }

    fn texts(&self) -> Vec<Value> {
        self.requests()
            .into_iter()
            .filter(|(path, _)| path.contains("/robot/"))
            .map(|(_, body)| body)
            .collect()
    }

    fn of(&self, path: &str) -> Vec<Value> {
        self.requests()
            .into_iter()
            .filter(|(seen, _)| seen == path)
            .map(|(_, body)| body)
            .collect()
    }
}

async fn fake_dingtalk(
    axum::extract::State(fake): axum::extract::State<FakeDingTalk>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    axum::Json(body): axum::Json<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    use std::sync::atomic::Ordering;
    let path = uri.path().to_owned();
    let fail = (path.ends_with("createAndDeliver") && fake.fail_create.load(Ordering::SeqCst))
        || (path.ends_with("/card/streaming")
            && body["isFinalize"] == true
            && fake.fail_finalize.load(Ordering::SeqCst));
    fake.requests.lock().expect("requests").push((path, body));
    if fail {
        return (axum::http::StatusCode::BAD_GATEWAY, "card unavailable").into_response();
    }
    axum::Json(json!({"processQueryKey":"accepted"})).into_response()
}

/// The text a Markdown message carries: msgParam holds it as JSON.
fn text_of(message: &Value) -> String {
    message["msgParam"]
        .as_str()
        .and_then(|param| serde_json::from_str::<Value>(param).ok())
        .and_then(|param| param["text"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Chet running and the reply worker following it, before any IM input: the
/// worker subscribes to Chet's lifecycle on its 2-second tick.
async fn card_fixture() -> (ChetHttpFixture, FakeDingTalk, tokio::task::JoinHandle<()>) {
    let fixture = ChetHttpFixture::new().await;
    let warm = post_web_input(&fixture, "warm up").await;
    fixture.wait_for(warm, "result").await;
    let (fake, base) = FakeDingTalk::serve().await;
    let worker = spawn_card_worker(&fixture, &base);
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    (fixture, fake, worker)
}

fn spawn_card_worker(fixture: &ChetHttpFixture, base: &str) -> tokio::task::JoinHandle<()> {
    crate::im_runtime::spawn_chet_replies_for_test(
        fixture.client.clone(),
        "g_bridge",
        "robot-1",
        (*fixture.state.codex_voice).clone(),
        fixture.home.clone(),
        base.to_owned(),
    )
}

async fn wait_delivery(fixture: &ChetHttpFixture, id: uuid::Uuid) -> Vec<String> {
    wait_im_kind(fixture, id, "im_delivery").await;
    // A second delivery would follow within a worker pass.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    delivery_status(&im_records(fixture, id).await)
}

fn result_text(records: &[Value]) -> String {
    records
        .iter()
        .find(|record| record["kind"] == "result")
        .and_then(|record| record["outcome"]["text"].as_str())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

// B1: the answer opens one card in the private chat and the card is finalized
// once with exactly the result's text. Finalizing is the delivery: one
// im_delivery(sent), no text message, and history keeps no partial text.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_im_answer_streams_into_one_card_finalized_once() {
    if isolated_child(
        "codex_voice::acp_regression_tests::dingtalk_cards::chet_im_answer_streams_into_one_card_finalized_once",
    ) {
        return;
    }
    let (fixture, fake, worker) = card_fixture().await;
    crate::chet_im_input::spawn(fixture.state.clone());
    let im = register_im_input(&fixture, "msg-1", "private question").await;
    let records = wait_im_kind(&fixture, im, "result").await;
    let answer = result_text(&records);
    assert!(answer.contains("private question"), "{records:?}");
    assert_eq!(wait_delivery(&fixture, im).await, vec!["sent"]);

    let creates = fake.creates();
    assert_eq!(creates.len(), 1, "{:?}", fake.requests());
    assert_eq!(creates[0]["openSpaceId"], "dtv1.card//IM_ROBOT.staff-owner");
    let finals = fake.frames(true);
    assert_eq!(finals.len(), 1, "{:?}", fake.requests());
    assert_eq!(finals[0]["content"], answer);
    assert!(fake.texts().is_empty(), "{:?}", fake.texts());
    let kinds = im_record_kinds(&fixture, im).await;
    assert!(
        kinds.iter().all(|kind| matches!(
            kind.as_str(),
            "im_input" | "im_dispatch" | "receipt" | "result" | "im_delivery"
        )),
        "no partial text is stored: {kinds:?}"
    );
    worker.abort();
    let _ = fixture.state.shutdown.send(());
    fixture.stop().await;
}

// B2: a card DingTalk refuses leaves the answer to one text message; a card
// whose finalize fails is not finalized again and the answer goes as text.
// Each records one delivery.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_im_answer_falls_back_to_text_once_when_the_card_fails() {
    if isolated_child(
        "codex_voice::acp_regression_tests::dingtalk_cards::chet_im_answer_falls_back_to_text_once_when_the_card_fails",
    ) {
        return;
    }
    use std::sync::atomic::Ordering;
    let (fixture, fake, worker) = card_fixture().await;
    crate::chet_im_input::spawn(fixture.state.clone());

    fake.fail_create.store(true, Ordering::SeqCst);
    let refused = register_im_input(&fixture, "msg-1", "first question").await;
    let records = wait_im_kind(&fixture, refused, "result").await;
    assert_eq!(wait_delivery(&fixture, refused).await, vec!["sent"]);
    assert_eq!(fake.creates().len(), 1, "{:?}", fake.requests());
    assert!(
        fake.of("/v1.0/card/streaming").is_empty(),
        "{:?}",
        fake.requests()
    );
    let texts = fake.texts();
    assert_eq!(texts.len(), 1, "{texts:?}");
    assert_eq!(text_of(&texts[0]), result_text(&records));

    fake.requests.lock().expect("requests").clear();
    fake.fail_create.store(false, Ordering::SeqCst);
    fake.fail_finalize.store(true, Ordering::SeqCst);
    let unfinished = register_im_input(&fixture, "msg-2", "second question").await;
    let records = wait_im_kind(&fixture, unfinished, "result").await;
    assert_eq!(wait_delivery(&fixture, unfinished).await, vec!["sent"]);
    assert_eq!(fake.creates().len(), 1, "{:?}", fake.requests());
    assert_eq!(
        fake.frames(true).len(),
        1,
        "finalized once: {:?}",
        fake.requests()
    );
    let texts = fake.texts();
    assert_eq!(texts.len(), 1, "{texts:?}");
    assert_eq!(text_of(&texts[0]), result_text(&records));
    worker.abort();
    let _ = fixture.state.shutdown.send(());
    fixture.stop().await;
}

// /stop on a streamed answer: the card is finalized with the stopped wording
// and the /stop reply is a separate message (deviation ①, recorded as the
// current behaviour). Nothing else is sent, and the input is covered once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_im_stop_finalizes_the_open_card_with_the_stopped_wording() {
    if isolated_child(
        "codex_voice::acp_regression_tests::dingtalk_cards::chet_im_stop_finalizes_the_open_card_with_the_stopped_wording",
    ) {
        return;
    }
    let (fixture, fake, worker) = card_fixture().await;
    crate::chet_im_input::spawn(fixture.state.clone());
    let im = register_im_input(&fixture, "msg-1", "HOLD long question").await;
    wait_until(|| fake.creates().len() == 1).await;
    assert!(fake.frames(true).is_empty());

    let summary = stop(&fixture, "cid-private").await;
    assert!(summary.stopped_turn);
    wait_im_kind(&fixture, im, "result").await;
    assert_eq!(wait_delivery(&fixture, im).await, vec!["covered"]);
    let finals = fake.frames(true);
    assert_eq!(finals.len(), 1, "{:?}", fake.requests());
    assert_eq!(finals[0]["content"], "已停止当前回复。");
    assert!(
        fake.texts().is_empty(),
        "the /stop reply itself goes through the inbound path, not this worker: {:?}",
        fake.texts()
    );
    worker.abort();
    let _ = fixture.state.shutdown.send(());
    fixture.stop().await;
}

// B4: a reply worker restarted while a card is open does not resume or
// finalize the old card; the answer then goes as text, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_im_card_left_by_a_restart_is_abandoned_and_the_answer_goes_as_text() {
    if isolated_child(
        "codex_voice::acp_regression_tests::dingtalk_cards::chet_im_card_left_by_a_restart_is_abandoned_and_the_answer_goes_as_text",
    ) {
        return;
    }
    let (fixture, fake, worker) = card_fixture().await;
    crate::chet_im_input::spawn(fixture.state.clone());
    let im = register_im_input(&fixture, "msg-1", "HOLD long question").await;
    wait_until(|| fake.creates().len() == 1).await;
    let requests_before_restart = fake.requests().len();
    worker.abort();
    let _ = worker.await;
    let restarted = spawn_card_worker(&fixture, &fake.base);
    tokio::time::sleep(Duration::from_millis(2_500)).await;

    // The turn ends after the restart; the Web's cancel records its result
    // without covering the delivery.
    let (_, status) = fixture
        .request("GET", "/api/v1/chet/status", json!(null))
        .await;
    let generation = status["result"]["generation"]
        .as_str()
        .expect("generation")
        .to_owned();
    let (code, _) = fixture
        .request(
            "POST",
            &format!("/api/v1/codex_voice/analysts/{generation}/cancel"),
            json!(null),
        )
        .await;
    assert_eq!(code, axum::http::StatusCode::OK);
    wait_im_kind(&fixture, im, "result").await;
    assert_eq!(wait_delivery(&fixture, im).await, vec!["sent"]);

    let after: Vec<_> = fake.requests()[requests_before_restart..].to_vec();
    assert!(
        after.iter().all(|(path, _)| path.contains("/robot/")),
        "the old card is neither updated nor finalized: {after:?}"
    );
    let texts = fake.texts();
    assert_eq!(texts.len(), 1, "{texts:?}");
    assert_eq!(text_of(&texts[0]), "已停止当前回复。");
    restarted.abort();
    let _ = fixture.state.shutdown.send(());
    fixture.stop().await;
}
