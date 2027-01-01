//! `POST /api/sync/run/` starts the sync job; `GET /api/sync/run/` is its status.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use super::AppState;
use crate::sync::job::SyncState;

pub async fn status(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!(state.sync_jobs.status()))
}

/// 202 with the job status, or 409 `busy` carrying the running job's status so the UI can join it. A `market`
/// parameter (old clients) is ignored.
pub async fn start(State(state): State<AppState>) -> Response {
    let started = state.sync_jobs.start();
    let body = state.sync_jobs.status();
    match started {
        Ok(()) => (StatusCode::ACCEPTED, Json(body)).into_response(),
        Err(_) => {
            // the sync's own state tells who holds the lock: not a sync, so a shipment
            let detail = if body.state == SyncState::Running {
                "A sync is already running."
            } else {
                "A shipment is running: try again when it ends."
            };
            (
                StatusCode::CONFLICT,
                Json(json!({
                    "detail": detail,
                    "code": "busy",
                    "status": body,
                })),
            )
                .into_response()
        }
    }
}
