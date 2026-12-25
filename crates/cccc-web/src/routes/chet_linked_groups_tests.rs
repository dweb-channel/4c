use crate::{WebMode, app_with_mode};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use cccc_contracts::AgentRuntimeSettings;
use cccc_core::{
    GroupStore, HomeLayout, access_tokens::AccessTokenStore, chet_linked_groups, chets,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    router: Router,
    admin_token: String,
    user_token: String,
}

fn fixture(mode: WebMode) -> Fixture {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let tokens = AccessTokenStore::new(home.clone()).expect("tokens");
    let admin_token = tokens
        .create("admin", vec![], true, None)
        .expect("admin")
        .token;
    let user_token = tokens
        .create("viewer", vec![], false, None)
        .expect("viewer")
        .token;
    Fixture {
        router: app_with_mode(home.clone(), mode),
        _temp: temp,
        home,
        admin_token,
        user_token,
    }
}

impl Fixture {
    async fn call(
        &self,
        token: &str,
        method: &str,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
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

    async fn admin(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.admin_token, method, path, body).await
    }

    async fn start_daemon(&self) -> tokio::task::JoinHandle<()> {
        let mut daemons = super::super::remote_maintenance_test_daemon::TestDaemons::new();
        let daemon = daemons.spawn(self.home.clone());
        daemons
            .started(&cccc_client::DaemonClient::new(self.home.clone()))
            .await;
        daemon
    }

    async fn stop_daemon(&self, daemon: tokio::task::JoinHandle<()>) {
        let _ = cccc_client::DaemonClient::new(self.home.clone())
            .call(&cccc_contracts::DaemonRequest {
                v: 1,
                op: "shutdown".into(),
                args: Default::default(),
            })
            .await;
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), daemon).await;
    }
}

#[tokio::test]
async fn chets_keep_independent_linked_groups_and_survive_router_restart() {
    let fix = fixture(WebMode::Normal);
    let daemon = fix.start_daemon().await;
    let store = GroupStore::new(fix.home.clone()).expect("store");
    let g1 = store.create("Alpha", "").expect("g1").group_id;
    let g2 = store.create("Beta", "").expect("g2").group_id;
    let g3 = store.create("Gamma", "").expect("g3").group_id;

    let further =
        chets::create(&fix.home, "Helper", AgentRuntimeSettings::default()).expect("further chet");
    let further_path = format!("/api/v1/chets/{}/chet/linked_groups", further.id);

    // Both start empty.
    let (status, body) = fix
        .admin("GET", "/api/v1/chet/linked_groups", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["group_ids"], json!([]));

    let (status, body) = fix.admin("GET", &further_path, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["group_ids"], json!([]));

    // PUT replaces list, preserves order, and deduplicates.
    let (status, body) = fix
        .admin(
            "PUT",
            "/api/v1/chet/linked_groups",
            json!({ "group_ids": [g2, g1, g2] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["group_ids"], json!([g2, g1]));

    let (status, body) = fix
        .admin("PUT", &further_path, json!({ "group_ids": [g3] }))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["group_ids"], json!([g3]));

    // Default Chet and further Chet do not interfere with each other.
    let (_, body) = fix
        .admin("GET", "/api/v1/chet/linked_groups", Value::Null)
        .await;
    assert_eq!(body["result"]["group_ids"], json!([g2, g1]));
    let (_, body) = fix.admin("GET", &further_path, Value::Null).await;
    assert_eq!(body["result"]["group_ids"], json!([g3]));

    // Updating linked groups does not touch runtime settings or mark restart_required.
    let (status, status_body) = fix.admin("GET", "/api/v1/chet/status", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(status_body["result"]["restart_required"], json!(true));

    // Simulate a server restart with a brand-new router over the same home.
    let restarted = app_with_mode(fix.home.clone(), WebMode::Normal);
    for (path, expected) in [
        ("/api/v1/chet/linked_groups", json!([g2, g1])),
        (further_path.as_str(), json!([g3])),
    ] {
        let response = restarted
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(path)
                    .header(header::AUTHORIZATION, format!("Bearer {}", fix.admin_token))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let parsed: Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(parsed["result"]["group_ids"], expected);
    }

    // Deleting the further Chet clears its stored linked groups file.
    let further_file = chet_linked_groups::storage_path(&fix.home.for_chet(&further.id));
    assert!(further_file.is_file());
    let (status, del_body) = fix
        .admin(
            "DELETE",
            &format!("/api/v1/chets/{}", further.id),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{del_body}");
    assert!(!further_file.exists());
    let (status, body) = fix.admin("GET", &further_path, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "chet_not_found");
    fix.stop_daemon(daemon).await;
}

#[tokio::test]
async fn get_prunes_deleted_groups_and_put_validates_limit_format_and_existence() {
    let fix = fixture(WebMode::Normal);
    let store = GroupStore::new(fix.home.clone()).expect("store");
    let mut ids = Vec::new();
    for i in 0..11 {
        ids.push(store.create(&format!("G{i}"), "").expect("group").group_id);
    }

    // 10 groups succeed; 11 distinct groups fail with chet_linked_groups_invalid.
    let (status, body) = fix
        .admin(
            "PUT",
            "/api/v1/chet/linked_groups",
            json!({ "group_ids": &ids[..10] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["group_ids"], json!(&ids[..10]));

    let (status, body) = fix
        .admin(
            "PUT",
            "/api/v1/chet/linked_groups",
            json!({ "group_ids": &ids }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "chet_linked_groups_invalid");

    // Invalid group ID format is rejected with chet_linked_groups_invalid.
    let (status, body) = fix
        .admin(
            "PUT",
            "/api/v1/chet/linked_groups",
            json!({ "group_ids": ["../bad"] }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "chet_linked_groups_invalid");

    // Deleting a linked group locally causes GET to omit it without error.
    let deleted = ids[0].clone();
    store.delete(&deleted).expect("delete");
    let (status, body) = fix
        .admin("GET", "/api/v1/chet/linked_groups", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["group_ids"], json!(&ids[1..10]));

    // PUT referencing the deleted/nonexistent group is rejected.
    let (status, body) = fix
        .admin(
            "PUT",
            "/api/v1/chet/linked_groups",
            json!({ "group_ids": [deleted] }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "chet_linked_groups_invalid");

    // Replacing with an empty list clears linked groups.
    let (status, body) = fix
        .admin(
            "PUT",
            "/api/v1/chet/linked_groups",
            json!({ "group_ids": [] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["group_ids"], json!([]));
}

#[tokio::test]
async fn read_only_exhibit_and_non_admin_requests_are_rejected() {
    {
        let fix = fixture(WebMode::Exhibit);
        let store = GroupStore::new(fix.home.clone()).expect("store");
        let g1 = store.create("Alpha", "").expect("g1").group_id;
        let further =
            chets::create(&fix.home, "Helper", AgentRuntimeSettings::default()).expect("chet");
        let further_path = format!("/api/v1/chets/{}/chet/linked_groups", further.id);

        for path in ["/api/v1/chet/linked_groups", further_path.as_str()] {
            let (status, body) = fix.admin("GET", path, Value::Null).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(body["error"]["code"], "read_only");

            let (status, body) = fix.admin("PUT", path, json!({ "group_ids": [&g1] })).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(body["error"]["code"], "read_only");
        }
    }

    // Non-admin user cannot read or update linked groups.
    let fix = fixture(WebMode::Normal);
    let store = GroupStore::new(fix.home.clone()).expect("store");
    let g1 = store.create("Alpha", "").expect("g1").group_id;
    let (status, _) = fix
        .call(
            &fix.user_token,
            "GET",
            "/api/v1/chet/linked_groups",
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = fix
        .call(
            &fix.user_token,
            "PUT",
            "/api/v1/chet/linked_groups",
            json!({ "group_ids": [g1] }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn backend_does_not_auto_inject_linked_groups_into_submitted_inputs() {
    let fix = fixture(WebMode::Normal);
    let store = GroupStore::new(fix.home.clone()).expect("store");
    let g1 = store.create("Pinned", "").expect("g1").group_id;

    let (status, _) = fix
        .admin(
            "PUT",
            "/api/v1/chet/linked_groups",
            json!({ "group_ids": [&g1] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Use an unavailable custom runtime command so registration records the exact submitted
    // groups without launching any real CLI.
    let daemon = fix.start_daemon().await;

    let mut settings = cccc_core::codex_voice_settings::load(&fix.home).expect("settings");
    settings.runtime = cccc_contracts::ActorRuntime::Custom;
    settings.command = vec!["/nonexistent/chet-linked-groups-fixture".into()];
    cccc_core::codex_voice_settings::save(&fix.home, &settings).expect("write settings");

    let input_id = Uuid::new_v4();
    let (status, submit_body) = fix
        .admin(
            "POST",
            "/api/v1/chet/inputs",
            json!({
                "id": input_id,
                "request": {
                    "text": "hello without explicit groups",
                    "context": null,
                    "groups": [],
                    "attachments": []
                }
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{submit_body}");

    let (status, found) = fix
        .admin(
            "GET",
            &format!("/api/v1/chet/inputs/{input_id}"),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let request = &found["result"]["records"][0]["request"];
    assert!(
        request
            .get("groups")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty),
        "backend must not auto-inject pinned groups into submitted inputs: {found}"
    );

    fix.stop_daemon(daemon).await;
}
