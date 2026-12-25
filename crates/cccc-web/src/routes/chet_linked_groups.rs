use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    routing::get,
};
use cccc_core::chet_linked_groups::{self, LinkedGroupsError};
use serde::Deserialize;
use serde_json::json;

use super::chet::require_interactive_web;
use crate::{
    AppState,
    api::{ApiError, ApiResult, success},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/chet/linked_groups",
        get(get_linked_groups).put(update_linked_groups),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateLinkedGroups {
    group_ids: Vec<String>,
}

fn map_error(error: LinkedGroupsError) -> ApiError {
    match error {
        LinkedGroupsError::Invalid(message) => {
            ApiError::bad_code("chet_linked_groups_invalid", message, json!({}))
        }
        LinkedGroupsError::ChetNotFound => {
            ApiError::not_found_code("chet_not_found", "This Chet does not exist")
        }
        LinkedGroupsError::Io(error) => {
            tracing::warn!(%error, "Chet linked Groups state is unavailable");
            ApiError::unavailable(
                "chet_linked_groups_unavailable",
                "Chet linked Groups could not be accessed.",
            )
        }
    }
}

async fn get_linked_groups(State(state): State<AppState>) -> ApiResult {
    require_interactive_web(&state)?;
    let home = state.home.clone();
    let group_ids = tokio::task::spawn_blocking(move || chet_linked_groups::get(&home))
        .await
        .map_err(|_| {
            ApiError::unavailable(
                "chet_linked_groups_unavailable",
                "Chet linked Groups could not be read.",
            )
        })?
        .map_err(map_error)?;
    Ok(success(json!({ "group_ids": group_ids })))
}

async fn update_linked_groups(
    State(state): State<AppState>,
    payload: Result<Json<UpdateLinkedGroups>, JsonRejection>,
) -> ApiResult {
    require_interactive_web(&state)?;
    let Json(body) = payload.map_err(|rejection| {
        ApiError::bad_code(
            "chet_linked_groups_invalid",
            rejection.body_text(),
            json!({}),
        )
    })?;
    let home = state.home.clone();
    let group_ids =
        tokio::task::spawn_blocking(move || chet_linked_groups::set(&home, &body.group_ids))
            .await
            .map_err(|_| {
                ApiError::unavailable(
                    "chet_linked_groups_unavailable",
                    "Chet linked Groups could not be saved.",
                )
            })?
            .map_err(map_error)?;
    Ok(success(json!({ "group_ids": group_ids })))
}

#[cfg(test)]
#[path = "chet_linked_groups_tests.rs"]
mod tests;
