//! `/api/sync/`: the CardTrader page and the resolution of conflicts.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::collection::{blocking, success};
use super::{ApiError, AppState};
use crate::sync::conflicts::{self, Resolved};

/// `GET /api/sync/`.
pub async fn page(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        blocking(&state, move |conn| Ok(conflicts::page(conn, &params)?)).await?,
    ))
}

/// `POST /api/sync/conflicts/{id}/resolve/` with `{"keep": "ledger" | "remote"}`.
pub async fn resolve(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let id: i64 = id.parse().map_err(|_| ApiError::NotFound)?;
    let keep = match body.get("keep").and_then(Value::as_str) {
        Some(k @ ("ledger" | "remote")) => k.to_owned(),
        _ => String::new(),
    };
    let resolved = blocking(&state, move |conn| {
        // an unknown or closed conflict is 404 before the choice is checked
        let open: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_conflict WHERE id = ?1 AND resolution = 'open')",
            [id],
            |r| r.get(0),
        )?;
        if !open {
            return Ok(Resolved::Missing);
        }
        if keep.is_empty() {
            return Ok(Resolved::Done(String::new()));
        }
        Ok(conflicts::resolve(conn, id, &keep)?)
    })
    .await?;
    match resolved {
        Resolved::Missing => Err(ApiError::NotFound),
        Resolved::Done(name) if name.is_empty() => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({"detail": "Choose which source to keep.", "code": "invalid"})),
        )
            .into_response()),
        Resolved::Done(name) => Ok(success(
            StatusCode::OK,
            format!("Conflict on {name} resolved."),
            None,
        )),
    }
}
