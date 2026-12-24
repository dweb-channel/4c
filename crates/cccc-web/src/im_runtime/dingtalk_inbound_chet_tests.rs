//! T1056 B9–B11: the DingTalk attachment downloader that IM inputs to Chet
//! reuse. A failed attachment never costs the others, files are stored by
//! content in the receiving Group's blobs, and the Group path's size limit
//! applies. Driven through the real two-step download against a fake server.
use super::*;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use cccc_core::GroupStore;
use std::sync::Mutex;

const PICTURE: &[u8] = b"fake png bytes";
const REPORT: &[u8] = b"fake pdf bytes";

struct FakeToken;

#[async_trait::async_trait]
impl AttachmentMedia for FakeToken {
    async fn upload(&self, _: &[u8], _: &str, _: &str, _: &str) -> Result<String, String> {
        unreachable!("inbound downloads never upload")
    }

    async fn access_token(&self) -> Result<String, String> {
        Ok("inbound-token".into())
    }
}

#[derive(Clone, Default)]
struct Server {
    base: Arc<Mutex<String>>,
    /// (token header, request body) of each download-code exchange.
    exchanges: Arc<Mutex<Vec<(String, Value)>>>,
}

async fn exchange(
    State(server): State<Server>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let token = headers
        .get("x-acs-dingtalk-access-token")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    server
        .exchanges
        .lock()
        .expect("exchanges")
        .push((token, body.clone()));
    let code = body["downloadCode"].as_str().unwrap_or_default();
    match code {
        "no-url" => Json(json!({})).into_response(),
        "refused" => (StatusCode::FORBIDDEN, "no").into_response(),
        _ => {
            let base = server.base.lock().expect("base").clone();
            Json(json!({"downloadUrl": format!("{base}/files/{code}")})).into_response()
        }
    }
}

async fn file(Path(code): Path<String>) -> Response {
    match code.as_str() {
        "picture" => PICTURE.to_vec().into_response(),
        "report" => REPORT.to_vec().into_response(),
        "huge" => vec![0_u8; (MAX_ATTACHMENT_BYTES + 1) as usize].into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "broken").into_response(),
    }
}

use super::super::inbound_attachments::MAX_ATTACHMENT_BYTES;

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    group_id: String,
    downloader: DingTalkAttachmentDownloader,
    server: Server,
}

impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group_id = GroupStore::new(home.clone())
            .expect("store")
            .create("inbound", "")
            .expect("group")
            .group_id;
        let server = Server::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        *server.base.lock().expect("base") = base.clone();
        let app = Router::new()
            .route("/v1.0/robot/messageFiles/download", post(exchange))
            .route("/files/{code}", get(file))
            .with_state(server.clone());
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("fake DingTalk");
        });
        let downloader = DingTalkAttachmentDownloader {
            token_client: Arc::new(FakeToken),
            http: reqwest::Client::new(),
            robot_code: "robot-inbound".into(),
            openapi_endpoint: base,
        };
        Self {
            _temp: temp,
            home,
            group_id,
            downloader,
            server,
        }
    }

    async fn download(&self, message: &ChatbotMessage) -> Vec<Value> {
        self.download_counted(message).await.files
    }

    async fn download_counted(&self, message: &ChatbotMessage) -> ReceivedFiles {
        self.downloader
            .materialize(&self.home, &self.group_id, message)
            .await
    }

    fn blob_files(&self) -> Vec<String> {
        let dir = GroupStore::new(self.home.clone())
            .expect("store")
            .state_dir(&self.group_id)
            .expect("state")
            .join("blobs");
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

fn rich_text(codes: &[&str]) -> ChatbotMessage {
    let items: Vec<Value> = codes
        .iter()
        .map(|code| json!({"type":"picture","downloadCode":code}))
        .collect();
    ChatbotMessage::from_value(&json!({
        "msgtype":"richText",
        "content":{"richText":items}
    }))
    .expect("message")
}

fn file_message(code: &str, name: &str) -> ChatbotMessage {
    ChatbotMessage::from_value(&json!({
        "msgtype":"file",
        "content":{"downloadCode":code,"fileName":name}
    }))
    .expect("message")
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(bytes))
}

// B9: one attachment fails, the other is kept, stored by content in the
// receiving Group's blobs; the failure count is what the message advertised
// minus what was stored.
#[tokio::test]
async fn a_failed_attachment_keeps_the_others() {
    let fixture = Fixture::new().await;
    let message = rich_text(&["picture", "broken"]);
    let result = fixture.download_counted(&message).await;
    let failed = result.failed();
    let stored = result.files;

    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!(failed, 1);
    let picture = &stored[0];
    assert_eq!(picture["kind"], "image");
    assert_eq!(picture["sha256"], sha256(PICTURE));
    assert_eq!(picture["bytes"], PICTURE.len());
    assert_eq!(
        picture["path"],
        format!("state/blobs/{}", sha256(PICTURE)),
        "content-addressed path inside the Group's state"
    );
    assert_eq!(picture["source_media_id"], "picture");
    let on_disk = cccc_core::blobs::resolve(
        &fixture.home,
        &fixture.group_id,
        picture["path"].as_str().expect("path"),
    )
    .expect("stored in the receiving Group");
    assert_eq!(std::fs::read(on_disk).expect("blob"), PICTURE);
    // The failed one leaves nothing behind.
    assert_eq!(fixture.blob_files(), vec![sha256(PICTURE)]);

    // Each code was exchanged with the bridge's robot and its token.
    let exchanges = fixture.server.exchanges.lock().expect("exchanges").clone();
    assert_eq!(exchanges.len(), 2);
    for (token, body) in &exchanges {
        assert_eq!(token, "inbound-token");
        assert_eq!(body["robotCode"], "robot-inbound");
    }
}

// B9: every way a single download can fail costs only that attachment.
#[tokio::test]
async fn every_download_failure_is_contained() {
    let fixture = Fixture::new().await;
    let message = rich_text(&["no-url", "refused", "broken", "report"]);
    let result = fixture.download_counted(&message).await;
    let failed = result.failed();
    let stored = result.files;
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!(stored[0]["sha256"], sha256(REPORT));
    assert_eq!(failed, 3);
    assert_eq!(fixture.blob_files(), vec![sha256(REPORT)]);
}

// B10: a redelivery downloads the same content to the same path and stores
// no second file, so the first record's paths stay valid.
#[tokio::test]
async fn a_redelivered_message_stores_nothing_new() {
    let fixture = Fixture::new().await;
    let message = file_message("report", "report.pdf");
    let first = fixture.download(&message).await;
    let again = fixture.download(&message).await;
    assert_eq!(first, again);
    assert_eq!(first[0]["title"], "report.pdf");
    assert_eq!(first[0]["mime_type"], "application/pdf");
    assert_eq!(first[0]["kind"], "file");
    assert_eq!(fixture.blob_files(), vec![sha256(REPORT)]);

    // A redelivery that now also gets the attachment that failed before only
    // adds that file; what the first one stored is untouched.
    let partial = fixture.download(&rich_text(&["picture", "broken"])).await;
    let complete = fixture.download(&rich_text(&["picture", "report"])).await;
    assert_eq!(complete[0], partial[0]);
    assert_eq!(complete.len(), 2);
    let mut expected = vec![sha256(PICTURE), sha256(REPORT)];
    expected.sort();
    assert_eq!(fixture.blob_files(), expected);
}

// B11: the Group path's 10 MiB limit applies, and a refused file is not kept.
#[tokio::test]
async fn an_oversized_attachment_is_refused_and_not_stored() {
    let fixture = Fixture::new().await;
    let message = rich_text(&["huge", "picture"]);
    let result = fixture.download_counted(&message).await;
    let failed = result.failed();
    let stored = result.files;
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!(stored[0]["sha256"], sha256(PICTURE));
    assert_eq!(failed, 1);
    assert_eq!(
        fixture.blob_files(),
        vec![sha256(PICTURE)],
        "no partial or temporary file is left"
    );
}
