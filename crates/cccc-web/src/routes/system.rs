use axum::extract::{Extension, Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use cccc_contracts::ActorRuntime;
use serde_json::{Value, json};

use crate::AppState;
use crate::api::{ApiError, ApiResult, call, object, success};
use crate::auth::Principal;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/ping", get(ping))
        .route("/api/v1/health", get(health))
        .route("/api/v1/ready", get(ready))
        .route("/api/v1/host-status", get(host_status))
        .route("/api/v1/usage-limits", get(usage_limits))
        .route("/api/v1/runtimes", get(runtimes))
        .route("/api/v1/acp-plugins", get(acp_plugins))
        .route("/api/v1/runtimes/{runtime}/models", get(runtime_models))
        .route(
            "/api/v1/observability",
            get(observability_get).put(observability_update),
        )
        .route(
            "/api/v1/registry/reconcile",
            get(reconcile_preview).post(reconcile_apply),
        )
}

#[derive(serde::Deserialize)]
struct PingQuery {
    #[serde(default)]
    include_home: bool,
}

#[derive(serde::Deserialize)]
struct ReadyQuery {
    #[serde(default)]
    challenge: String,
}

async fn ping(
    State(state): State<AppState>,
    Query(query): Query<PingQuery>,
    principal: Option<Extension<Principal>>,
) -> ApiResult {
    let response = call(&state, "ping", Default::default()).await?;
    if principal.is_none() {
        return Ok(success(json!({"status":"ok"})));
    }
    let include_local_paths = query.include_home && principal.is_some_and(|value| value.is_admin);
    let mut daemon = response.0["result"].clone();
    if !include_local_paths && let Some(value) = daemon.as_object_mut() {
        value.remove("executable");
    }
    let assets = crate::web_assets_info();
    let mut result = json!({
        "daemon": daemon,
        "version": env!("CARGO_PKG_VERSION"),
        "build": cccc_core::build_info::current(),
        "web": {
            "assets_id": assets.as_ref().map(|info| &info.assets_id),
            "entry_script": assets.as_ref().map(|info| &info.entry_script),
            "mode": state.web_mode.as_str(),
            "read_only": state.web_mode.is_read_only()
        }
    });
    if include_local_paths {
        result["home"] = json!(state.home.root().to_string_lossy());
        result["executable"] = json!(std::env::current_exe().ok());
    }
    Ok(success(result))
}
async fn health(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
) -> ApiResult {
    let mut response = call(&state, "ping", Default::default()).await?;
    if principal.is_none() {
        return Ok(success(json!({"status":"ok"})));
    }
    response
        .0
        .get_mut("result")
        .and_then(Value::as_object_mut)
        .map(|value| value.insert("status".into(), Value::String("ok".into())));
    if let Some(value) = response.0["result"].as_object_mut() {
        value.remove("executable");
    }
    Ok(response)
}
async fn ready(
    State(state): State<AppState>,
    Query(query): Query<ReadyQuery>,
    principal: Option<Extension<Principal>>,
) -> Json<Value> {
    if principal.is_some() {
        return success(json!({"web":"ready","runtime_id":state.runtime_id}));
    }
    let proof = cccc_core::web_runtime_proof::sign(&state.runtime_proof_key, &query.challenge);
    success(match proof {
        Some(proof) => json!({"web":"ready","runtime_id":state.runtime_id,"proof":proof}),
        None => json!({"web":"ready"}),
    })
}

async fn host_status(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let result = call(&state, "host_status", Default::default()).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], result))
}

#[derive(serde::Deserialize)]
struct UsageLimitsQuery {
    #[serde(default)]
    refresh: bool,
}

const ANTIGRAVITY_PROBE_TIMEOUT_SECS: u64 = 8;
const ANTIGRAVITY_AUTO_REFRESH_INTERVAL_SECS: i64 = 300;

static ANTIGRAVITY_PROBE_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn refresh_antigravity_account_usage(home: &cccc_core::HomeLayout) -> Result<bool, String> {
    use std::sync::atomic::Ordering;
    if ANTIGRAVITY_PROBE_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(false);
    }
    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            ANTIGRAVITY_PROBE_RUNNING.store(false, Ordering::Release);
        }
    }
    let _guard = ResetGuard;

    let Some(scope_key) = cccc_core::usage_limits::account_scope_key(
        ActorRuntime::Antigravity,
        &std::collections::BTreeMap::new(),
    ) else {
        return Ok(false);
    };
    let report = cccc_core::usage_limits::antigravity_cli::probe_local(
        std::time::Duration::from_secs(ANTIGRAVITY_PROBE_TIMEOUT_SECS),
    )?;
    if let Some(report) = report {
        cccc_core::usage_limits::record_account_now(home, &scope_key, report)
            .map_err(|error| error.to_string())?;
        return Ok(true);
    }
    Ok(false)
}

fn find_latest_account_for_runtime(
    home: &cccc_core::HomeLayout,
    accounts: &[cccc_core::usage_limits::UsageRecord],
    runtime: ActorRuntime,
) -> Option<cccc_core::usage_limits::UsageRecord> {
    let default_scope =
        cccc_core::usage_limits::account_scope_key(runtime, &std::collections::BTreeMap::new());
    if let Some(scope) = default_scope.as_deref()
        && let Some(record) = cccc_core::usage_limits::read_account(home, scope)
            .filter(|rec| cccc_core::usage_limits::source_matches_runtime(&rec.source, runtime))
    {
        return Some(record);
    }
    accounts
        .iter()
        .filter(|rec| cccc_core::usage_limits::source_matches_runtime(&rec.source, runtime))
        .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
        .cloned()
}

fn record_needs_auto_refresh(
    record: Option<&cccc_core::usage_limits::UsageRecord>,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    let Some(record) = record else {
        return true;
    };
    let Ok(updated) = chrono::DateTime::parse_from_rfc3339(&record.updated_at) else {
        return true;
    };
    (now - updated.with_timezone(&chrono::Utc)).num_seconds()
        >= ANTIGRAVITY_AUTO_REFRESH_INTERVAL_SECS
}

async fn usage_limits(
    State(state): State<AppState>,
    Query(query): Query<UsageLimitsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let home = state.home.clone();
    let force_refresh = query.refresh;
    let payload = tokio::task::spawn_blocking(move || {
        let mut agy_error: Option<String> = None;
        if force_refresh && let Err(error) = refresh_antigravity_account_usage(&home) {
            agy_error = Some(error);
        }

        let now = chrono::Utc::now();
        let accounts = cccc_core::usage_limits::list_accounts(&home);
        let agy_record =
            find_latest_account_for_runtime(&home, &accounts, ActorRuntime::Antigravity);
        let mut refreshing = false;

        // 非强制刷新时，如本机存在 agy 且尚无缓存或超过 5 分钟，后台静默探测一次，绝不阻塞首屏。
        if !force_refresh
            && record_needs_auto_refresh(agy_record.as_ref(), now)
            && !ANTIGRAVITY_PROBE_RUNNING.load(std::sync::atomic::Ordering::Acquire)
        {
            let bg_home = home.clone();
            if cccc_core::usage_limits::antigravity_cli::is_available() {
                refreshing = true;
                std::thread::spawn(move || {
                    if let Err(error) = refresh_antigravity_account_usage(&bg_home) {
                        tracing::debug!(%error, "background antigravity usage probe failed");
                    }
                });
            }
        }

        let ordered = [
            (ActorRuntime::Claude, "Claude Code"),
            (ActorRuntime::Antigravity, "Antigravity"),
            (ActorRuntime::Codex, "Codex"),
        ];
        let mut providers = Vec::new();
        for (runtime, display_name) in ordered {
            let record = if runtime == ActorRuntime::Antigravity {
                agy_record.clone()
            } else {
                find_latest_account_for_runtime(&home, &accounts, runtime)
            };
            let error = if runtime == ActorRuntime::Antigravity {
                agy_error.clone()
            } else {
                None
            };
            if record.is_none() && error.is_none() {
                continue;
            }
            providers.push(json!({
                "runtime": runtime.wire_name(),
                "display_name": display_name,
                "usage": record
                    .as_ref()
                    .map_or(Value::Null, |rec| cccc_core::usage_limits::projection(rec, now)),
                "error": error,
            }));
        }

        json!({
            "providers": providers,
            "refreshing": refreshing,
        })
    })
    .await
    .map_err(|_| ApiError::unavailable("usage_limits_failed", "Could not read usage limits"))?;

    Ok(([(header::CACHE_CONTROL, "no-store")], success(payload)))
}

async fn runtimes(State(state): State<AppState>) -> ApiResult {
    let home = state.home.clone();
    let result = tokio::task::spawn_blocking(move || {
        let mut entries = cccc_runtime::detect_runtimes()
            .into_iter()
            .map(|runtime| json!(runtime))
            .collect::<Vec<_>>();
        // 仅在本机存在可用自定义 ACP 插件时将 acp_plugin 标记为可用，避免未安装插件时占位误导。
        let acp_plugin_available = cccc_core::acp_plugins::list_plugins(&home)
            .into_iter()
            .any(|plugin| plugin.available);
        entries.push(json!({
            "name": ActorRuntime::AcpPlugin.wire_name(),
            "display_name": "ACP Plugin",
            "available": acp_plugin_available,
            "command": "",
            "recommended_command": "",
            "path": Value::Null,
        }));
        runtime_catalog_value(entries)
    })
    .await
    .map_err(|_| {
        ApiError::unavailable(
            "runtime_detection_failed",
            "Could not detect local Runtimes",
        )
    })?;
    Ok(success(result))
}

async fn acp_plugins(State(state): State<AppState>) -> ApiResult {
    let home = state.home.clone();
    let plugins = tokio::task::spawn_blocking(move || cccc_core::acp_plugins::list_plugins(&home))
        .await
        .map_err(|_| {
            ApiError::unavailable("acp_plugins_failed", "Could not scan local ACP plugins")
        })?;
    Ok(success(json!({ "plugins": plugins })))
}

#[derive(serde::Deserialize)]
struct RuntimeModelsQuery {
    #[serde(default)]
    refresh: bool,
}

/// A listing this young is served from memory; older ones are fetched again, so
/// a newly released model appears within minutes.
const RUNTIME_MODELS_TTL: std::time::Duration = std::time::Duration::from_secs(15 * 60);

type ModelCache = tokio::sync::Mutex<Option<(std::time::Instant, Value)>>;
static CODEX_MODELS: ModelCache = tokio::sync::Mutex::const_new(None);
static ANTIGRAVITY_MODELS: ModelCache = tokio::sync::Mutex::const_new(None);

/// The models an installed Runtime CLI offers: Codex through `model/list`,
/// Antigravity through `agy models`. Other Runtimes have no listing.
async fn runtime_models(
    principal: Option<Extension<Principal>>,
    Path(runtime): Path<String>,
    Query(query): Query<RuntimeModelsQuery>,
) -> ApiResult {
    if !principal.is_some_and(|value| value.is_admin) {
        return Err(ApiError::forbidden("administrator access required"));
    }
    let (actor_runtime, program_name, cache) = match runtime.as_str() {
        "codex" => (ActorRuntime::Codex, "codex", &CODEX_MODELS),
        "antigravity" => (ActorRuntime::Antigravity, "agy", &ANTIGRAVITY_MODELS),
        _ => {
            return Err(ApiError::not_found_code(
                "runtime_models_unsupported",
                "This Runtime does not list its models",
            ));
        }
    };
    // Held across the listing so concurrent pickers share one CLI process.
    let mut cached = cache.lock().await;
    if !query.refresh
        && let Some((fetched, value)) = cached.as_ref()
        && fetched.elapsed() < RUNTIME_MODELS_TTL
    {
        return Ok(success(value.clone()));
    }
    let environment =
        cccc_runtime::unicode_environment().collect::<std::collections::BTreeMap<_, _>>();
    let cwd = std::env::temp_dir();
    let program =
        cccc_runtime::resolve_launch_executable(actor_runtime, program_name, &environment, &cwd)
            .ok_or_else(|| {
                ApiError::not_found_code("runtime_not_installed", "The Runtime CLI was not found")
            })?;
    let listing = match actor_runtime {
        ActorRuntime::Codex => cccc_runtime::list_codex_models(&program, &cwd).await,
        _ => cccc_runtime::list_antigravity_models(&program, &cwd).await,
    }
    .map_err(|_| {
        ApiError::unavailable(
            "runtime_models_unavailable",
            "Could not list the Runtime's models",
        )
    })?;
    let value = json!({
        "models": listing.models,
        "complete": listing.complete,
        "fetched_at": chrono::Utc::now().to_rfc3339(),
    });
    // An incomplete listing is shown but not kept, so the next open retries.
    if listing.complete && !listing.models.is_empty() {
        *cached = Some((std::time::Instant::now(), value.clone()));
    }
    Ok(success(value))
}

fn runtime_catalog_value(runtimes: Vec<Value>) -> Value {
    let available = runtimes
        .iter()
        .filter(|runtime| runtime["available"] == true)
        .map(|runtime| runtime["name"].clone())
        .collect::<Vec<_>>();
    let runtimes = runtimes
        .into_iter()
        .map(|mut value| {
            let parsed = serde_json::from_value::<ActorRuntime>(value["name"].clone()).ok();
            // A native ACP mode runs the same program; a runtime with a separate ACP
            // program (Vibe) reports its own record, which is kept.
            if value.get("mode_availability").is_none()
                && parsed.is_some_and(ActorRuntime::supports_acp_mode)
            {
                value["mode_availability"] =
                    json!({"default":value["available"],"acp":value["available"]});
            }
            if let Some(runtime) = parsed {
                value["supported_modes"] = json!(runtime.supported_modes());
                value["default_mode"] = json!(runtime.default_mode());
                value["voice_mode"] = json!(runtime.voice_mode());
                value["category"] = json!(runtime.category());
                value["supports_auto_fallback"] = json!(runtime.supports_auto_fallback());
            } else {
                value["supports_auto_fallback"] = json!(false);
            }
            value
        })
        .collect::<Vec<_>>();
    json!({"available":available,"runtimes":runtimes})
}
async fn observability_get(State(state): State<AppState>) -> ApiResult {
    call(&state, "observability_get", Default::default()).await
}
async fn observability_update(State(state): State<AppState>, Json(body): Json<Value>) -> ApiResult {
    call(
        &state,
        "observability_update",
        object(json!({"by":body.get("by").cloned().unwrap_or_else(|| json!("user")),"patch":observability_patch(&body)})),
    )
    .await
}

fn observability_patch(body: &Value) -> serde_json::Map<String, Value> {
    let mut patch = serde_json::Map::new();
    if let Some(value) = body.get("developer_mode") {
        patch.insert("developer_mode".into(), value.clone());
    }
    for (request_key, section, nested_key) in [
        (
            "terminal_transcript_per_actor_bytes",
            "terminal_transcript",
            "per_actor_bytes",
        ),
        (
            "terminal_ui_scrollback_lines",
            "terminal_ui",
            "scrollback_lines",
        ),
        (
            "peer_runtime_visibility",
            "runtime_visibility",
            "peer_runtime",
        ),
        (
            "assistant_runtime_visibility",
            "runtime_visibility",
            "assistant_runtime",
        ),
    ] {
        let Some(value) = body.get(request_key) else {
            continue;
        };
        patch
            .entry(section)
            .or_insert_with(|| Value::Object(serde_json::Map::new()))
            .as_object_mut()
            .expect("observability section is an object")
            .insert(nested_key.into(), value.clone());
    }
    patch
}
async fn reconcile_preview(State(state): State<AppState>) -> ApiResult {
    call(
        &state,
        "registry_reconcile",
        object(json!({"remove_missing":false,"by":"user"})),
    )
    .await
}

async fn reconcile_apply(State(state): State<AppState>, Json(body): Json<Value>) -> ApiResult {
    let remove_missing = body
        .get("remove_missing")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    call(
        &state,
        "registry_reconcile",
        object(json!({
            "remove_missing":remove_missing,
            "by":body.get("by").and_then(Value::as_str).unwrap_or("user")
        })),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::observability_patch;
    use serde_json::json;

    #[tokio::test]
    async fn catalog_recheck_does_not_install_or_create_provider_state() {
        use axum::{
            body::Body,
            http::{Request, StatusCode, header},
        };
        use tower::ServiceExt;
        let temp = tempfile::tempdir().expect("temp");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("initialize");
        let token = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", vec![], true, None)
            .expect("admin");
        let router = crate::app(home.clone());
        for _ in 0..2 {
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/api/v1/runtimes")
                        .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("body");
            let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
            let catalog = value["result"]["runtimes"].as_array().expect("catalog");
            let info = catalog
                .iter()
                .find(|item| item["name"] == "antigravity")
                .expect("Antigravity");
            assert_eq!(info["mode_availability"]["acp"], info["available"]);
            assert_eq!(info["mode_availability"]["default"], info["available"]);
            assert_eq!(info["supported_modes"], json!(["default", "acp"]));
            assert_eq!(info["default_mode"], "default");
            assert_eq!(info["voice_mode"], "acp");
            assert_eq!(info["category"], "cli");
            assert_eq!(info["supports_auto_fallback"], false);

            let codex = catalog
                .iter()
                .find(|item| item["name"] == "codex")
                .expect("Codex");
            assert_eq!(codex["supported_modes"], json!(["default", "structured"]));
            assert_eq!(codex["default_mode"], "default");
            assert_eq!(codex["voice_mode"], "structured");
            assert_eq!(codex["category"], "cli");
            assert_eq!(codex["supports_auto_fallback"], true);

            let qoder = catalog
                .iter()
                .find(|item| item["name"] == "qoder")
                .expect("Qoder");
            assert_eq!(qoder["default_mode"], "acp");
            assert_eq!(qoder["voice_mode"], "acp");

            let web_model = catalog
                .iter()
                .find(|item| item["name"] == "web_model")
                .expect("WebModel");
            assert_eq!(web_model["category"], "web_model");
            assert_eq!(web_model["voice_mode"], serde_json::Value::Null);

            let acp_plugin = catalog
                .iter()
                .find(|item| item["name"] == "acp_plugin")
                .expect("AcpPlugin");
            assert_eq!(acp_plugin["available"], false);
            assert_eq!(acp_plugin["category"], "plugin");
            assert!(
                !value["result"]["available"]
                    .as_array()
                    .expect("available")
                    .iter()
                    .any(|name| name == "acp_plugin")
            );
        }
        assert!(!home.root().join("runtimes/antigravity-acp").exists());
        assert!(!home.root().join("state/antigravity-acp").exists());
    }

    #[tokio::test]
    async fn acp_plugin_runtime_becomes_available_only_with_usable_plugin() {
        use axum::{
            body::Body,
            http::{Request, StatusCode, header},
        };
        use tower::ServiceExt;

        let temp = tempfile::tempdir().expect("temp");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("initialize");
        let plugins_dir = home.acp_plugins_dir();
        std::fs::create_dir_all(&plugins_dir).expect("acp-plugins dir");
        let existing_exe = std::env::current_exe().expect("current_exe");
        std::fs::write(
            plugins_dir.join("demo.yaml"),
            format!(
                "id: demo\ntitle: Demo ACP\ncommand:\n  - {}\n",
                serde_json::to_string(&existing_exe.to_string_lossy()).expect("json string")
            ),
        )
        .expect("write manifest");

        let token = cccc_core::access_tokens::AccessTokenStore::new(home.clone())
            .expect("tokens")
            .create("admin", vec![], true, None)
            .expect("admin");
        let response = crate::app(home)
            .oneshot(
                Request::builder()
                    .uri("/api/v1/runtimes")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token.token))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
        let catalog = value["result"]["runtimes"].as_array().expect("catalog");
        let acp_plugin = catalog
            .iter()
            .find(|item| item["name"] == "acp_plugin")
            .expect("AcpPlugin");
        assert_eq!(acp_plugin["available"], true);
        assert!(
            value["result"]["available"]
                .as_array()
                .expect("available")
                .iter()
                .any(|name| name == "acp_plugin")
        );
    }

    #[test]
    fn observability_update_maps_flat_request_fields_to_persisted_sections() {
        let patch = observability_patch(&json!({
            "by": "user",
            "developer_mode": false,
            "log_level": "DEBUG",
            "terminal_transcript_per_actor_bytes": 10485760,
            "terminal_ui_scrollback_lines": 8000,
            "peer_runtime_visibility": "visible",
            "assistant_runtime_visibility": "visible"
        }));

        assert_eq!(
            json!(patch),
            json!({
                "developer_mode": false,
                "terminal_transcript": {"per_actor_bytes": 10485760},
                "terminal_ui": {"scrollback_lines": 8000},
                "runtime_visibility": {
                    "peer_runtime": "visible",
                    "assistant_runtime": "visible"
                }
            })
        );
    }
}
