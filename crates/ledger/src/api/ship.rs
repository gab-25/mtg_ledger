//! `POST /api/orders/ship/` marks orders shipped on their markets (a backend job); `GET /api/orders/ship/` is its
//! status.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::{ApiError, AppState};
use crate::orders::ship::{ShipRequest, ShipStartError};

fn invalid(message: &str) -> ApiError {
    ApiError::Invalid(HashMap::from([(
        "orders".to_owned(),
        vec![message.to_owned()],
    )]))
}

pub async fn status(State(state): State<AppState>) -> Json<Value> {
    Json(json!(state.sync_jobs.ship().status()))
}

/// The orders of the body: a non-empty list of `{id, tracking_code}`.
fn parse(bytes: &[u8]) -> Result<Vec<ShipRequest>, ApiError> {
    let body: Value = serde_json::from_slice(bytes).map_err(|_| invalid("Invalid data."))?;
    let list = match body.get("orders") {
        None | Some(Value::Null) => return Err(invalid("This field is required.")),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(invalid("Expected a list of items.")),
    };
    if list.is_empty() {
        return Err(invalid("This list may not be empty."));
    }
    list.iter()
        .map(|o| {
            let id = o.get("id").and_then(Value::as_i64);
            let tracking = match o.get("tracking_code") {
                None | Some(Value::Null) => Some(String::new()),
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => None,
            };
            match (id, tracking) {
                (Some(id), Some(tracking_code)) => Ok(ShipRequest { id, tracking_code }),
                _ => Err(invalid(
                    "Each order needs an integer id and a text tracking_code.",
                )),
            }
        })
        .collect()
}

/// 202 with the job status, or 409 `busy` (a sync or a ship of a market of the orders is running) carrying the ship
/// status.
pub async fn start(State(state): State<AppState>, bytes: Bytes) -> Result<Response, ApiError> {
    let requests = parse(&bytes)?;
    let jobs = state.sync_jobs.clone();
    // the order lookup is a database call: off the async threads. `start` takes the markets' locks itself, inside
    // the blocking task, so no other request can slip between the check and the lock.
    let started = {
        let jobs = jobs.clone();
        tokio::task::spawn_blocking(move || jobs.ship().start(requests))
            .await
            .map_err(|e| ApiError::Internal(format!("ship task: {e}")))?
    };
    let body = jobs.ship().status();
    match started {
        Ok(()) => Ok((StatusCode::ACCEPTED, Json(body)).into_response()),
        Err(e @ (ShipStartError::Busy | ShipStartError::Running)) => {
            let detail = if matches!(e, ShipStartError::Running) {
                "A shipment is already running."
            } else {
                "A sync or shipment is running for this market."
            };
            Ok((
                StatusCode::CONFLICT,
                Json(json!({"detail": detail, "code": "busy", "status": body})),
            )
                .into_response())
        }
        Err(ShipStartError::Db(e)) => Err(e.into()),
    }
}
