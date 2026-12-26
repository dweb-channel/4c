use super::*;

#[test]
fn host_status_is_private_admin_data() {
    for method in [Method::GET, Method::HEAD] {
        for path in ["/api/v1/host-status", "/api/v1/usage-limits"] {
            assert!(!is_public(&method, path), "{path}");
            assert!(requires_admin(&method, path), "{path}");
        }
    }
}

#[test]
fn group_authorization_uses_the_decoded_route_identity() {
    let id = "g_one";
    let encoded = percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC);
    let path = format!("/api/v1/groups/{encoded}/pins");
    let resolved = group_from_path(&path).expect("Group identity");
    assert_eq!(resolved, id);
    let principal = Principal {
        user_id: "fixture".into(),
        allowed_groups: vec![id.into()],
        is_admin: false,
        raw_token: String::new(),
    };
    assert!(principal.allows(&resolved));
    let other = group_from_path("/api/v1/groups/g_other/pins").expect("other Group identity");
    assert!(!principal.allows(&other));
    assert!(requires_admin(&Method::DELETE, &path));
    // A Group token that may set a member's avatar may also reset it.
    let avatar = "/api/v1/groups/g_one/actors/peer/avatar";
    for method in [Method::POST, Method::PUT, Method::DELETE] {
        assert!(!requires_admin(&method, avatar), "{method}");
    }
    assert!(requires_admin(
        &Method::DELETE,
        "/api/v1/groups/g_one/actors/peer"
    ));
    assert!(requires_admin(&Method::DELETE, "/api/v1/groups/g_one"));
    // A member named `avatar` is still removed only by an administrator.
    assert!(requires_admin(
        &Method::DELETE,
        "/api/v1/groups/g_one/actors/avatar"
    ));
    assert!(requires_admin(
        &Method::DELETE,
        "/api/v1/groups/g_one/actors/peer/avatar/extra"
    ));
    assert_eq!(group_from_path("/api/v1/groups/copy/preview_import"), None);
}

#[test]
fn direct_connection_management_never_becomes_a_public_peer_endpoint() {
    for method in [Method::GET, Method::POST] {
        assert!(requires_admin(&method, "/api/v1/connect/direct"));
        assert!(!is_public(&method, "/api/v1/connect/direct"));
    }
}

#[test]
fn process_recovery_requires_an_administrator_for_reads_and_changes() {
    for method in [Method::GET, Method::HEAD, Method::POST] {
        for suffix in ["daemon", "web", "web/retry", "web/accept"] {
            let path = format!("/api/v1/process-recovery/{suffix}");
            assert!(requires_admin(&method, &path));
            assert!(!is_public(&method, &path));
        }
    }
}

#[test]
fn web_mods_are_readable_by_any_viewer_but_only_an_administrator_changes_them() {
    for path in ["/api/v1/web_mods", "/api/v1/web_mods/files/glass/style.css"] {
        assert!(!requires_admin(&Method::GET, path), "{path}");
        // Mod files sit under /api/ so they are never served to anonymous visitors.
        assert!(!is_public(&Method::GET, path), "{path}");
    }
    for method in [Method::PUT, Method::POST, Method::DELETE] {
        assert!(requires_admin(&method, "/api/v1/web_mods/glass/enabled"));
    }
}

#[test]
fn group_terminal_requires_an_administrator() {
    for method in [Method::GET, Method::POST] {
        for tail in [
            "",
            "/start",
            "/stop",
            "/ws",
            "/invite",
            "/end-collab",
            "/pause",
            "/lock",
            "/unlock",
            "/paste-clear",
        ] {
            let path = format!("/api/v1/groups/g_one/group-terminal{tail}");
            assert!(requires_admin(&method, &path));
            assert!(!is_public(&method, &path));
        }
    }
    assert!(!requires_admin(
        &Method::GET,
        "/api/v1/groups/g_one/actors/group-terminal/term"
    ));
}

#[test]
fn attended_update_requires_an_administrator() {
    for (method, path) in [
        (Method::GET, "/api/v1/update/status"),
        (Method::POST, "/api/v1/update/start"),
        (Method::PUT, "/api/v1/update/automatic"),
        (Method::POST, "/api/v1/update/notice/dismiss"),
    ] {
        assert!(requires_admin(&method, path));
        assert!(!is_public(&method, path));
    }
}

#[test]
fn chet_history_and_inputs_require_administrator_authority() {
    for method in [Method::GET, Method::HEAD, Method::POST, Method::PUT] {
        for path in [
            "/api/v1/chet/history",
            "/api/v1/chet/status",
            "/api/v1/chet/inputs",
            "/api/v1/chet/unattended",
        ] {
            assert!(requires_admin(&method, path));
            assert!(!is_public(&method, path));
        }
    }
}

#[test]
fn shared_voice_services_require_admin_but_task_controls_follow_the_group() {
    for method in [Method::GET, Method::PUT, Method::POST] {
        assert!(requires_admin(&method, "/api/v1/voice-secretary/settings"));
        assert!(requires_admin(&method, "/api/v1/voice/asr/models"));
    }
    assert!(requires_admin(
        &Method::POST,
        "/api/v1/groups/g/assistants/voice_secretary/models/install"
    ));
    for path in [
        "/api/v1/voice-secretary/runtime",
        "/api/v1/voice-secretary/runtime/reset",
        "/api/v1/voice-secretary/runtime/start",
        "/api/v1/voice-secretary/term",
    ] {
        assert!(requires_admin(&Method::GET, path));
        assert!(requires_admin(&Method::POST, path));
    }
    for action in ["cancel", "retry", "handoff", "candidate"] {
        assert!(!requires_admin(
            &Method::POST,
            &format!("/api/v1/groups/g/assistants/voice_secretary/tasks/t/{action}")
        ));
    }
}

#[test]
fn legacy_profiles_stay_admin_only_while_scoped_profiles_use_user_policy() {
    assert!(!requires_admin(&Method::GET, "/api/v1/profiles"));
    assert!(requires_admin(&Method::POST, "/api/v1/actor_profiles"));
    assert!(requires_admin(
        &Method::GET,
        "/api/v1/actor_profiles/ap_one/env_private"
    ));
    assert!(requires_admin(
        &Method::GET,
        "/api/v1/codex_voice/calls/active"
    ));
    assert!(requires_admin(&Method::GET, "/api/v1/codex_voice/targets"));
    assert!(requires_admin(
        &Method::PUT,
        "/api/v1/codex_voice/analyst-settings"
    ));
    assert!(requires_admin(
        &Method::GET,
        "/api/v1/codex_voice/analysts/a_one/terminal"
    ));
    assert!(!requires_admin(&Method::GET, "/api/v1/groups/g_one/actors"));
}

#[test]
fn tracker_credentials_are_admin_only_while_imports_follow_group_access() {
    for method in [Method::GET, Method::PUT] {
        assert!(requires_admin(
            &method,
            "/api/v1/groups/g_one/trackers/settings"
        ));
    }
    assert!(!requires_admin(
        &Method::POST,
        "/api/v1/groups/g_one/trackers/import"
    ));
    assert_eq!(
        group_from_path("/api/v1/groups/g_one/trackers/import").as_deref(),
        Some("g_one")
    );
}

#[test]
fn request_token_reads_split_cookie_headers_and_case_insensitive_bearer() {
    let split_cookies = Request::builder()
        .uri("/api/v1/groups")
        .header(header::COOKIE, "theme=dark")
        .header(header::COOKIE, "cccc_session=tok%2B123")
        .body(axum::body::Body::empty())
        .expect("request");
    let (token, source) = request_token(&split_cookies, "cccc_session");
    assert_eq!(token, "tok+123");
    assert!(source == TokenSource::Cookie);

    let upper_bearer = Request::builder()
        .uri("/api/v1/groups")
        .header(header::AUTHORIZATION, "BEARER secret-token")
        .body(axum::body::Body::empty())
        .expect("request");
    let (token, source) = request_token(&upper_bearer, "cccc_session");
    assert_eq!(token, "secret-token");
    assert!(source == TokenSource::Bearer);
}

#[tokio::test]
async fn loopback_invalid_or_revoked_explicit_credentials_never_escalate_to_local_admin() {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use base64::Engine;
    use cccc_contracts::companion::{
        DeviceScope, PairingExchangeRequest, PairingSessionCreateRequest, pairing_signing_material,
        request_signing_material,
    };
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::Value;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    let temp = tempfile::tempdir().expect("tempdir");
    let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
    home.initialize().expect("init");

    // 零 admin token 状态下注册一个只读伴侣设备，同时覆盖 tokens.is_empty() 与回环防提权路径。
    let store = CompanionDeviceStore::new(home.clone()).expect("companion store");
    let pairing = store
        .create_pairing_session(PairingSessionCreateRequest {
            label: "Loopback QA".into(),
            scopes: vec![DeviceScope::Read],
            allowed_groups: vec![],
            ttl_seconds: Some(120),
            base_url: Some("http://127.0.0.1:8848".into()),
        })
        .expect("create pairing");
    let signing = SigningKey::from_bytes(&[9u8; 32]);
    let pub_b64 =
        base64::engine::general_purpose::STANDARD.encode(signing.verifying_key().as_bytes());
    let pair_sig = base64::engine::general_purpose::STANDARD.encode(
        signing
            .sign(&pairing_signing_material(
                &pairing.pairing_id,
                &pairing.pairing_code,
                &pairing.host_id,
            ))
            .to_bytes(),
    );
    let exchanged = store
        .exchange_pairing(PairingExchangeRequest {
            pairing_id: pairing.pairing_id,
            pairing_code: pairing.pairing_code,
            device_name: "QA Phone".into(),
            public_key: pub_b64,
            signature: pair_sig,
            issue_device_token: Some(false),
        })
        .expect("exchange");
    let device_id = exchanged.device.device_id;

    let router = crate::app(home.clone());
    let loopback = |mut req: Request| {
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 51234))));
        req
    };
    let read_json = |resp: Response| async move {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("body");
        serde_json::from_slice::<Value>(&bytes).expect("json")
    };
    let sign = |method: &str, path: &str, ts: i64| {
        base64::engine::general_purpose::STANDARD.encode(
            signing
                .sign(&request_signing_material(method, path, ts))
                .to_bytes(),
        )
    };
    let ts = chrono::Utc::now().timestamp();

    // 1. 伪造签名或单缺签名头访问管理员接口：必须 401 auth_required，绝不回退 local 返回 200。
    for forged in [
        loopback(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/devices")
                .header(header::HOST, "127.0.0.1:8848")
                .header("x-cccc-device-id", &device_id)
                .header("x-cccc-device-timestamp", ts.to_string())
                .header("x-cccc-device-signature", "AAAA_invalid_signature")
                .body(Body::empty())
                .expect("forged sig"),
        ),
        loopback(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/devices")
                .header(header::HOST, "127.0.0.1:8848")
                .header("x-cccc-device-id", &device_id)
                .body(Body::empty())
                .expect("partial header"),
        ),
        loopback(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/devices")
                .header(header::HOST, "127.0.0.1:8848")
                .header(header::AUTHORIZATION, "Bearer invalid-token")
                .body(Body::empty())
                .expect("invalid bearer"),
        ),
    ] {
        let resp = router.clone().oneshot(forged).await.expect("resp");
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(read_json(resp).await["error"]["code"], "auth_required");
    }

    // 2. 撤销伴侣设备后，在回环连接下继续用其签名访问受保护接口必须立即 401 auth_required。
    store.revoke(&device_id).expect("revoke");
    let revoked_req = loopback(
        Request::builder()
            .method(Method::GET)
            .uri("/api/v1/needs-you")
            .header(header::HOST, "127.0.0.1:8848")
            .header("x-cccc-device-id", &device_id)
            .header("x-cccc-device-timestamp", ts.to_string())
            .header(
                "x-cccc-device-signature",
                sign("GET", "/api/v1/needs-you", ts),
            )
            .body(Body::empty())
            .expect("revoked req"),
    );
    let resp = router.clone().oneshot(revoked_req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(read_json(resp).await["error"]["code"], "auth_required");

    // 3. 公开端点在携带已撤销/无效显式凭据时仍正常放行（供客户端校验 host_id/server_time）。
    let public_req = loopback(
        Request::builder()
            .method(Method::GET)
            .uri("/api/v1/host/identity")
            .header(header::HOST, "127.0.0.1:8848")
            .header("x-cccc-device-id", &device_id)
            .header("x-cccc-device-timestamp", ts.to_string())
            .header(
                "x-cccc-device-signature",
                sign("GET", "/api/v1/host/identity", ts),
            )
            .body(Body::empty())
            .expect("public req"),
    );
    let resp = router.clone().oneshot(public_req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::OK);

    // 4. 保留本地浏览器兼容：不带显式 Bearer/设备头、仅带过期 Cookie 的回环请求仍回退 local。
    let browser_req = loopback(
        Request::builder()
            .method(Method::GET)
            .uri("/api/v1/devices")
            .header(header::HOST, "127.0.0.1:8848")
            .header(header::COOKIE, "cccc_session=stale-expired-cookie")
            .body(Body::empty())
            .expect("browser req"),
    );
    let resp = router.clone().oneshot(browser_req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn companion_scope_blocks_interactive_ws_ai_inbox_read_and_im_endpoints() {
    use axum::body::Body;
    use base64::Engine;
    use cccc_contracts::companion::{
        DeviceScope, PairingExchangeRequest, PairingSessionCreateRequest, pairing_signing_material,
    };
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::Value;
    use tower::ServiceExt;

    let temp = tempfile::tempdir().expect("tempdir");
    let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
    home.initialize().expect("init");
    let store = CompanionDeviceStore::new(home.clone()).expect("companion store");
    let pairing = store
        .create_pairing_session(PairingSessionCreateRequest {
            label: "Scope Guard".into(),
            scopes: vec![DeviceScope::Read, DeviceScope::Reply],
            allowed_groups: vec!["g_demo".into()],
            ttl_seconds: Some(120),
            base_url: None,
        })
        .expect("pairing");
    let sk = SigningKey::from_bytes(&[11u8; 32]);
    let pk = base64::engine::general_purpose::STANDARD.encode(sk.verifying_key().as_bytes());
    let sig = base64::engine::general_purpose::STANDARD.encode(
        sk.sign(&pairing_signing_material(
            &pairing.pairing_id,
            &pairing.pairing_code,
            &pairing.host_id,
        ))
        .to_bytes(),
    );
    let token = store
        .exchange_pairing(PairingExchangeRequest {
            pairing_id: pairing.pairing_id,
            pairing_code: pairing.pairing_code,
            device_name: "Phone".into(),
            public_key: pk,
            signature: sig,
            issue_device_token: Some(true),
        })
        .expect("exchange")
        .device_token;

    let router = crate::app(home);
    let read_json = |resp: Response| async move {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("body");
        serde_json::from_slice::<Value>(&bytes).expect("json")
    };

    // P0-1: 伴侣设备无论是否携带 WS Upgrade 头，都严禁访问交互式终端、浏览器表面及其他非事件流 WS。
    for (uri, upgrade) in [
        ("/api/v1/groups/g_demo/actors/codex-1/term", true),
        ("/api/v1/groups/g_demo/actors/codex-1/term", false),
        (
            "/api/v1/groups/g_demo/presentation/browser_surface/ws",
            true,
        ),
        (
            "/api/v1/groups/g_demo/presentation/browser_surface/session?slot=slot-1",
            false,
        ),
        ("/api/v1/groups/g_demo/assistants/voice/ws", true),
    ] {
        let mut builder = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        if upgrade {
            builder = builder
                .header(header::UPGRADE, "websocket")
                .header(header::CONNECTION, "Upgrade");
        }
        let resp = router
            .clone()
            .oneshot(builder.body(Body::empty()).expect("req"))
            .await
            .expect("resp");
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "must block {uri}");
        assert_eq!(read_json(resp).await["error"]["code"], "scope_denied");
    }

    // P0-2: 伴侣设备严禁通过 /inbox/{actor_id}/read 篡改 AI 成员游标；仅允许 user / @user。
    let ai_read = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/groups/g_demo/inbox/claude-1/read")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"event_id":"ev_1"}"#))
        .expect("ai read");
    let resp = router.clone().oneshot(ai_read).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(read_json(resp).await["error"]["code"], "scope_denied");

    // P2-2: 伴侣设备禁止访问 /api/im/*（含 pending 绑定码查询）。
    let im_pending = Request::builder()
        .method(Method::GET)
        .uri("/api/im/pending?group_id=g_demo")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .expect("im pending");
    let resp = router.clone().oneshot(im_pending).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(read_json(resp).await["error"]["code"], "scope_denied");

    // 允许项核验：只读事件流 WS 与 user 已读路径均通过 companion_scope_allows。
    let device = AuthenticatedDevice {
        device_id: "dev_1".into(),
        device_name: "Phone".into(),
        scopes: vec![DeviceScope::Read, DeviceScope::Reply],
        allowed_groups: vec!["g_demo".into()],
    };
    let events_ws = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/events/ws")
        .header(header::UPGRADE, "websocket")
        .body(Body::empty())
        .expect("events ws");
    assert!(companion_scope_allows(&device, &events_ws));
    for allowed_read in [
        "/api/v1/groups/g_demo/inbox/user/read",
        "/api/v1/groups/g_demo/inbox/%40user/read",
        "/api/v1/groups/g_demo/messages/ev_1/reply-request/cancel",
    ] {
        let req = Request::builder()
            .method(Method::POST)
            .uri(allowed_read)
            .body(Body::empty())
            .expect("user reply action");
        assert!(companion_scope_allows(&device, &req), "{allowed_read}");
    }
    let read_only = AuthenticatedDevice {
        device_id: "dev_ro".into(),
        device_name: "Watch".into(),
        scopes: vec![DeviceScope::Read],
        allowed_groups: vec!["g_demo".into()],
    };
    let cancel_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/groups/g_demo/messages/ev_1/reply-request/cancel")
        .body(Body::empty())
        .expect("cancel req");
    assert!(!companion_scope_allows(&read_only, &cancel_req));
}
