use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use super::AppState;
use crate::catalog::job::JobStatus;

pub async fn status(State(state): State<AppState>) -> Json<JobStatus> {
    Json(state.catalog_job.status())
}

/// 202 with the job status, or 409 `busy` carrying the running job's status so the UI can join it.
pub async fn start(State(state): State<AppState>) -> Response {
    match state.catalog_job.start() {
        Ok(()) => (StatusCode::ACCEPTED, Json(state.catalog_job.status())).into_response(),
        Err(_) => (
            StatusCode::CONFLICT,
            Json(json!({
                "detail": "A catalog update is already running.",
                "code": "busy",
                "status": state.catalog_job.status(),
            })),
        )
            .into_response(),
    }
}
