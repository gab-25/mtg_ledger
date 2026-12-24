//! `POST /api/sync/run/?market=cm|ct` starts the market's sync job; `GET /api/sync/run/` is both jobs' status.

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use super::errors::ApiError;
use super::AppState;
use crate::sync::types::MarketCode;

pub async fn status(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({
        "cm": state.sync_jobs.status(MarketCode::Cm),
        "ct": state.sync_jobs.status(MarketCode::Ct),
    }))
}

fn invalid(message: &str) -> ApiError {
    ApiError::Invalid(HashMap::from([(
        "market".to_owned(),
        vec![message.to_owned()],
    )]))
}

/// 202 with the job status, or 409 `busy` carrying the running job's status so the UI can join it.
pub async fn start(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let market = match query.get("market").map(String::as_str) {
        Some("cm") => MarketCode::Cm,
        Some("ct") => MarketCode::Ct,
        Some(_) => return Err(invalid("Must be cm or ct.")),
        None => return Err(invalid("This field is required.")),
    };
    let started = state.sync_jobs.start(market);
    let body = state.sync_jobs.status(market);
    Ok(match started {
        Ok(()) => (StatusCode::ACCEPTED, Json(body)).into_response(),
        Err(_) => (
            StatusCode::CONFLICT,
            Json(json!({
                "detail": "A sync of this market is already running.",
                "code": "busy",
                "status": body,
            })),
        )
            .into_response(),
    })
}
