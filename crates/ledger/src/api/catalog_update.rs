use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::json;

use super::errors::ApiError;
use super::AppState;
use crate::catalog::job::JobStatus;

/// The job status plus when the catalog was last imported (persisted, so it survives a restart).
#[derive(Serialize)]
pub struct StatusBody {
    #[serde(flatten)]
    job: JobStatus,
    last_updated_at: Option<String>,
}

async fn status_body(state: &AppState) -> Result<StatusBody, ApiError> {
    let db = state.db.clone();
    let last_updated_at = tokio::task::spawn_blocking(move || {
        db.with(|c| Ok(c.query_row("SELECT imported_at FROM catalog_state", [], |r| r.get(0))?))
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))??;
    Ok(StatusBody {
        job: state.catalog_job.status(),
        last_updated_at,
    })
}

pub async fn status(State(state): State<AppState>) -> Result<Json<StatusBody>, ApiError> {
    Ok(Json(status_body(&state).await?))
}

/// 202 with the job status, or 409 `busy` carrying the running job's status so the UI can join it.
pub async fn start(State(state): State<AppState>) -> Result<Response, ApiError> {
    let started = state.catalog_job.start();
    let body = status_body(&state).await?;
    Ok(match started {
        Ok(()) => (StatusCode::ACCEPTED, Json(body)).into_response(),
        Err(_) => (
            StatusCode::CONFLICT,
            Json(json!({
                "detail": "A catalog update is already running.",
                "code": "busy",
                "status": body,
            })),
        )
            .into_response(),
    })
}
