//! `/api/listings/`: the listings of every market, an item's listings and their form, bulk pause/resume/delete.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::collection::blocking;
use super::game::GameParam;
use super::{ApiError, AppState};
use crate::sale::listings::{self, BulkAction, BulkForm};

fn messages(level: &str, text: String) -> Value {
    json!({"level": level, "text": text})
}

fn item_id(id: &str) -> Result<i64, ApiError> {
    id.parse().map_err(|_| ApiError::NotFound)
}

/// `GET /api/listings/`.
pub async fn list(
    _: GameParam,
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let body = blocking(&state, move |conn| Ok(listings::list(conn, &params)?)).await?;
    Ok(Json(body))
}

/// `GET /api/listings/{item_id}/`.
pub async fn item(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = item_id(&id)?;
    let body = blocking(&state, move |conn| Ok(listings::detail(conn, id)?)).await?;
    Ok(Json(body.ok_or(ApiError::NotFound)?))
}

/// `PUT /api/listings/{item_id}/`.
pub async fn save(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let id = item_id(&id)?;
    let name = blocking(&state, move |conn| Ok(listings::save(conn, id, &body)?)).await?;
    Ok(
        Json(json!({"messages": [messages("success", format!("Listing for {name} saved."))]}))
            .into_response(),
    )
}

/// `DELETE /api/listings/{item_id}/?market=`.
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let id = item_id(&id)?;
    let market = listings::parse_market(
        params
            .get("market")
            .map(|m| Value::String(m.clone()))
            .as_ref(),
    )
    .map_err(ApiError::Invalid)?;
    let found = blocking(&state, move |conn| Ok(listings::delete(conn, id, market)?)).await?;
    if !found {
        return Err(ApiError::NotFound);
    }
    Ok((
        StatusCode::OK,
        Json(json!({"messages": [messages("success", "Listing removed.".into())]})),
    )
        .into_response())
}

/// `POST /api/listings/bulk/`.
pub async fn bulk(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let form = BulkForm::from_json(&body).map_err(ApiError::Invalid)?;
    let action = form.action;
    let n = blocking(&state, move |conn| Ok(listings::bulk(conn, &form)?)).await?;
    let s = if n == 1 { "" } else { "s" };
    let text = match action {
        BulkAction::Pause => format!("Paused {n} listing{s}."),
        BulkAction::Resume => {
            format!("Resumed {n} listing{s}: they will be published by the next sync.")
        }
        BulkAction::Delete => format!("Removed {n} listing{s}."),
    };
    let level = if n > 0 { "success" } else { "warning" };
    Ok((
        StatusCode::OK,
        Json(json!({"messages": [messages(level, text)], "count": n})),
    )
        .into_response())
}
