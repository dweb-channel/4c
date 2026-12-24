use crate::{WebMode, app_with_mode};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use cccc_core::{HomeLayout, access_tokens::AccessTokenStore, chets};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    router: Router,
    token: String,
}

fn fixture(mode: WebMode) -> Fixture {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", vec![], true, None)
        .expect("admin")
        .token;
    Fixture {
        router: app_with_mode(home.clone(), mode),
        _temp: temp,
        home,
        token,
    }
}

impl Fixture {
    async fn start_daemon(&self) -> tokio::task::JoinHandle<()> {
        let mut daemons = super::super::remote_maintenance_test_daemon::TestDaemons::new();
        let daemon = daemons.spawn(self.home.clone());
        daemons
            .started(&cccc_client::DaemonClient::new(self.home.clone()))
            .await;
        daemon
    }

    async fn call(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(if body.is_null() {
                        Body::empty()
                    } else {
                        Body::from(body.to_string())
                    })
                    .expect("request"),
            )
            .await
            .expect("response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }
}

#[tokio::test]
async fn a_new_chet_answers_on_its_own_routes_without_touching_the_first() {
    let f = fixture(WebMode::Normal);
    let daemon = f.start_daemon().await;
    let settings = json!({"runtime":"antigravity","runtime_mode":"acp"});
    let (status, body) = f
        .call(
            "POST",
            "/api/v1/chets",
            json!({"name":"Ops","settings":settings}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["chet"]["id"], "ops");
    let folder = body["result"]["chet"]["folder"].as_str().expect("folder");
    assert!(std::path::Path::new(folder).join("SOUL.md").is_file());

    let (status, body) = f
        .call(
            "POST",
            "/api/v1/chets",
            json!({"name":"ops","settings":settings}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "chet_name_taken");

    let (_, body) = f.call("GET", "/api/v1/chets", Value::Null).await;
    assert_eq!(body["result"]["chets"][0]["name"], "Ops");
    assert_eq!(body["result"]["chets"][0]["runtime"], "antigravity");
    assert_eq!(
        body["result"]["chets"][0]["status"]["manually_stopped"],
        false
    );

    let own = "/api/v1/chets/ops/codex_voice/analyst-settings";
    let (_, body) = f.call("GET", own, Value::Null).await;
    assert_eq!(body["result"]["settings"]["runtime"], "antigravity");
    let (_, body) = f
        .call("GET", "/api/v1/codex_voice/analyst-settings", Value::Null)
        .await;
    assert!(body["result"]["settings"]["runtime"].is_null());

    // A route with its own path parameter still finds it, and refuses the stale Chet.
    let (status, body) = f
        .call(
            "POST",
            "/api/v1/chets/ops/codex_voice/analysts/absent/control",
            json!({"action":"cancel"}),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"]["code"], "analyst_control_failed");

    let (status, _) = f
        .call("POST", "/api/v1/chets/ops/chet/stop", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(chets::manually_stopped(&f.home.for_chet("ops")).expect("flag"));
    assert!(!chets::manually_stopped(&f.home).expect("flag"));

    for (path, code) in [
        ("/api/v1/chets/ops/chet/unattended", StatusCode::NOT_FOUND),
        ("/api/v1/chets/ops/groups", StatusCode::NOT_FOUND),
        ("/api/v1/chets/nobody/chet/status", StatusCode::NOT_FOUND),
        ("/api/v1/chets/ops/chet/status", StatusCode::OK),
    ] {
        assert_eq!(f.call("GET", path, Value::Null).await.0, code, "{path}");
    }

    let (_, body) = f
        .call("PATCH", "/api/v1/chets/ops", json!({"name":"Operations"}))
        .await;
    assert_eq!(body["result"]["chet"]["name"], "Operations");
    // Claude's launch settings hold a copy of the private environment.
    let [first_settings, own_settings] = ["voice-analyst", "voice-analyst:ops"].map(|owner| {
        use sha2::Digest;
        let digest = format!("{:x}", sha2::Sha256::digest(owner.as_bytes()));
        let path = f
            .home
            .daemon_dir()
            .join("claude-managed")
            .join(format!("{}.json", &digest[..24]));
        std::fs::create_dir_all(path.parent().expect("parent")).expect("directory");
        std::fs::write(&path, "{}").expect("settings");
        path
    });
    let (status, _) = f.call("DELETE", "/api/v1/chets/ops", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!own_settings.exists());
    assert!(first_settings.is_file());
    // A request that passed its first check before the delete brings nothing back.
    let late = std::sync::Arc::new(crate::codex_voice::CodexVoiceSessions::default())
        .further(&f.home.for_chet("ops"))
        .await;
    assert_eq!(
        late.err(),
        Some(crate::codex_voice::restart::VoiceGateError::ChetGone)
    );
    let (_, body) = f.call("GET", "/api/v1/chets", Value::Null).await;
    assert_eq!(body["result"]["chets"], json!([]));
    assert!(std::path::Path::new(folder).join("SOUL.md").is_file());
    daemon.abort();
}

#[tokio::test]
async fn an_exhibit_and_a_non_admin_see_no_chets() {
    let f = fixture(WebMode::Exhibit);
    chets::create(&f.home, "Ops", Default::default()).expect("create");
    for path in ["/api/v1/chets", "/api/v1/chets/ops/chet/history"] {
        assert_eq!(
            f.call("GET", path, Value::Null).await.0,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    let mut f = fixture(WebMode::Normal);
    chets::create(&f.home, "Ops", Default::default()).expect("create");
    f.token = AccessTokenStore::new(f.home.clone())
        .expect("tokens")
        .create("member", vec![], false, None)
        .expect("member")
        .token;
    for path in ["/api/v1/chets", "/api/v1/chets/ops/chet/history"] {
        assert_eq!(
            f.call("GET", path, Value::Null).await.0,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
}
