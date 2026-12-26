use super::*;

#[tokio::test]
async fn absent_api_routes_and_mutations_do_not_return_a_successful_spa_page() {
    for path in [
        "/api/v1/missing",
        "/api/group-bridge/session/send",
        "/mcp/group-bridge",
    ] {
        let response = static_asset(axum::http::Method::POST, path.parse().expect("URI")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    }
    let response = static_asset(axum::http::Method::POST, "/workspace".parse().expect("URI")).await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);

    // 路径穿越请求必须直接 404，不得回退 SPA index.html
    for bad in [
        "/../etc/passwd",
        "/ui/../../etc/passwd",
        "/ui/assets/%2e%2e/%2e%2e/secret",
    ] {
        let response = static_asset(axum::http::Method::GET, bad.parse().expect("URI")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{bad}");
    }
}
