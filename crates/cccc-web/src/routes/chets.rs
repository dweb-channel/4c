//! The user's further Chets. `/api/v1/chets/{id}/chet/…` and `/api/v1/chets/{id}/codex_voice/…`
//! answer like the first Chet's own routes, for that Chet.
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    response::{IntoResponse, Response},
    routing::{any, get, patch},
};
use cccc_core::{HomeLayout, chets, codex_voice_settings};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io;
use tower::ServiceExt;

use super::codex_voice::parse_analyst_settings;
use crate::{
    AppState,
    api::{ApiError, ApiResult, success},
    codex_voice::restart::VoiceGateError,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/chets", get(list).post(create))
        .route("/api/v1/chets/{id}", patch(rename).delete(remove))
        .route("/api/v1/chets/{id}/{*rest}", any(forward))
}

fn require_interactive_web(state: &AppState) -> Result<(), ApiError> {
    if state.web_mode.is_read_only() {
        return Err(ApiError::forbidden_code(
            "read_only",
            "The global assistant is not available in read-only Web mode.",
        ));
    }
    Ok(())
}

fn api_error(error: io::Error) -> ApiError {
    match error.kind() {
        io::ErrorKind::NotFound => {
            ApiError::not_found_code("chet_not_found", "This Chet does not exist")
        }
        io::ErrorKind::AlreadyExists => {
            ApiError::conflict("chet_name_taken", error.to_string(), json!({}))
        }
        io::ErrorKind::InvalidInput => {
            ApiError::bad_code("chet_invalid", error.to_string(), json!({}))
        }
        io::ErrorKind::QuotaExceeded => {
            ApiError::conflict("chet_limit", error.to_string(), json!({}))
        }
        _ => {
            tracing::warn!(%error, "the list of Chets is unavailable");
            ApiError::unavailable("chets_unavailable", "The list of Chets could not be read.")
        }
    }
}

fn view(home: &HomeLayout, chet: &chets::Chet) -> Value {
    json!({
        "id":chet.id,
        "name":chet.name,
        "folder":chets::folder(home, &chet.id),
        "runtime":codex_voice_settings::configured_runtime(home, &chet.settings)
            .unwrap_or(chet.settings.runtime),
        "created_at":chet.created_at,
    })
}

async fn list(State(state): State<AppState>) -> ApiResult {
    require_interactive_web(&state)?;
    let mut items = Vec::new();
    for chet in chets::list(&state.home).map_err(api_error)? {
        let mut item = view(&state.home, &chet);
        let home = state.home.for_chet(&chet.id);
        item["status"] = match state.codex_voice.further(&home).await {
            Ok(sessions) => sessions.chet_user_status(&home).unwrap_or(Value::Null),
            Err(_) => Value::Null,
        };
        items.push(item);
    }
    Ok(success(json!({"chets":items})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
    settings: Value,
}

async fn create(State(state): State<AppState>, Json(body): Json<Create>) -> ApiResult {
    require_interactive_web(&state)?;
    let settings = parse_analyst_settings(body.settings).map_err(|error| {
        ApiError::bad_code("codex_voice_settings_invalid", error.to_string(), json!({}))
    })?;
    // A Profile must not be deleted between this check and the new link to it.
    let _binding = settings
        .uses_profile()
        .then(|| cccc_core::profiles::try_chet_binding_lock(&state.home))
        .transpose()
        .map_err(|_| {
            ApiError::conflict(
                "chet_profile_busy",
                "The Runtime Profile is being changed. Try again.",
                json!({}),
            )
        })?;
    codex_voice_settings::resolve_existing(&state.home, &settings, &Default::default()).map_err(
        |error| ApiError::bad_code("codex_voice_settings_invalid", error.to_string(), json!({})),
    )?;
    let chet = chets::create(&state.home, &body.name, settings).map_err(api_error)?;
    Ok(success(json!({"chet":view(&state.home, &chet)})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    name: String,
}

async fn rename(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Rename>,
) -> ApiResult {
    require_interactive_web(&state)?;
    let chet = chets::rename(&state.home, &id, &body.name).map_err(api_error)?;
    Ok(success(json!({"chet":view(&state.home, &chet)})))
}

async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    require_interactive_web(&state)?;
    chets::get(&state.home, &id).map_err(api_error)?;
    state
        .codex_voice
        .remove_further(&state.home.for_chet(&id))
        .await?;
    Ok(success(
        json!({"id":id,"folder":chets::folder(&state.home, &id)}),
    ))
}

/// The same handlers as the first Chet's, with the state of this one.
async fn forward(
    State(state): State<AppState>,
    Path((id, rest)): Path<(String, String)>,
    mut request: Request,
) -> Result<Response, ApiError> {
    require_interactive_web(&state)?;
    chets::get(&state.home, &id).map_err(api_error)?;
    let home = state.home.for_chet(&id);
    let codex_voice = state
        .codex_voice
        .further(&home)
        .await
        .map_err(VoiceGateError::into_api_error)?;
    let scoped = AppState {
        client: cccc_client::DaemonClient::new(home.clone()).without_voice_origin(),
        home,
        codex_voice,
        ..state
    };
    let query = request
        .uri()
        .query()
        .map(|query| format!("?{query}"))
        .unwrap_or_default();
    *request.uri_mut() = format!("/api/v1/{rest}{query}")
        .parse()
        .map_err(|_| ApiError::not_found("Unknown Chet route"))?;
    // The inner routes would add their path parameters to the ones matched here, so hand
    // over only what the handlers use.
    let mut outer = std::mem::take(request.extensions_mut());
    let extensions = request.extensions_mut();
    if let Some(upgrade) = outer.remove::<hyper::upgrade::OnUpgrade>() {
        extensions.insert(upgrade);
    }
    if let Some(principal) = outer.remove::<crate::auth::Principal>() {
        extensions.insert(principal);
    }
    let routes: Router = super::chet::further_routes()
        .merge(super::codex_voice::further_routes())
        .with_state(scoped);
    Ok(routes.oneshot(request).await.into_response())
}

#[cfg(test)]
#[path = "chets_tests.rs"]
mod tests;
