//! Chet's own files with their history, and how it follows up by itself.
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post, put},
};
use cccc_core::HomeLayout;
use cccc_core::chet_personal::{
    documents::{self, File},
    proactive::{self, Settings},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io;
use uuid::Uuid;

use super::chet::require_interactive_web;
use crate::{
    AppState,
    api::{ApiError, ApiResult, success},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/chet/personal", get(overview))
        .route("/api/v1/chet/personal/files/{file}", put(save))
        .route("/api/v1/chet/personal/changes/{id}", get(snapshot))
        .route("/api/v1/chet/personal/changes/{id}/restore", post(restore))
        .route("/api/v1/chet/personal/proactive", put(update_proactive))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    text: String,
    base_revision: String,
}

fn map_error(error: documents::Error) -> ApiError {
    use documents::Error;
    let message = error.to_string();
    match error {
        Error::Conflict => ApiError::conflict("chet_file_changed", message, json!({})),
        Error::Secret => ApiError::bad_code("chet_file_secret", message, json!({})),
        Error::TooLong => ApiError::bad_code("chet_file_too_long", message, json!({})),
        Error::Linked => ApiError::conflict("chet_file_linked", message, json!({})),
        Error::UnknownChange => ApiError::not_found_code("chet_change_not_found", message),
        Error::Io(error) => match error.kind() {
            io::ErrorKind::NotFound => {
                ApiError::not_found_code("chet_not_found", "This Chet does not exist")
            }
            io::ErrorKind::InvalidInput => {
                ApiError::bad_code("chet_proactive_invalid", error.to_string(), json!({}))
            }
            _ => {
                tracing::warn!(%error, "Chet's files are unavailable");
                ApiError::unavailable(
                    "chet_personal_unavailable",
                    "Chet's files could not be accessed.",
                )
            }
        },
    }
}

/// Run a change, then answer with everything the page shows.
async fn answer(
    state: &AppState,
    change: impl FnOnce(&HomeLayout) -> Result<(), documents::Error> + Send + 'static,
) -> ApiResult {
    blocking(state, |home| {
        change(home)?;
        view(home)
    })
    .await
}

async fn blocking(
    state: &AppState,
    work: impl FnOnce(&HomeLayout) -> Result<Value, documents::Error> + Send + 'static,
) -> ApiResult {
    require_interactive_web(state)?;
    let home = state.home.clone();
    tokio::task::spawn_blocking(move || work(&home))
        .await
        .map_err(|_| map_error(io::Error::other("task failed").into()))?
        .map(success)
        .map_err(map_error)
}

fn view(home: &HomeLayout) -> Result<Value, documents::Error> {
    let files = documents::list(home)?;
    let goals = files
        .iter()
        .find(|document| document.file == File::Goals)
        .map(|document| documents::open_goals(&document.text))
        .unwrap_or_default();
    // Each text is read on its own, when the user looks at that change.
    let changes = documents::history(home)?
        .into_iter()
        .map(|change| {
            json!({
                "id":change.id,
                "at":change.at,
                "file":change.file,
                "origin":change.origin,
                "excerpt":change.excerpt,
                "added":change.added,
                "removed":change.removed,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "files":files,
        "goals":goals,
        "changes":changes,
        "proactive":proactive::settings(home)?,
        "checked_at":proactive::patrol(home)?.checked_at,
        "briefings":proactive::briefings(home)?,
    }))
}

async fn overview(State(state): State<AppState>) -> ApiResult {
    answer(&state, |_| Ok(())).await
}

async fn save(
    State(state): State<AppState>,
    Path(file): Path<File>,
    Json(body): Json<Save>,
) -> ApiResult {
    answer(&state, move |home| {
        documents::save(home, file, &body.text, &body.base_revision)
    })
    .await
}

/// The text that restoring this change brings back.
async fn snapshot(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult {
    blocking(&state, move |home| {
        documents::history(home)?
            .into_iter()
            .find(|change| change.id == id)
            .map(|change| json!({"text":change.snapshot}))
            .ok_or(documents::Error::UnknownChange)
    })
    .await
}

async fn restore(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult {
    answer(&state, move |home| documents::restore(home, id)).await
}

async fn update_proactive(
    State(state): State<AppState>,
    Json(settings): Json<Settings>,
) -> ApiResult {
    answer(&state, move |home| {
        proactive::save_settings(home, settings)?;
        Ok(())
    })
    .await
}
