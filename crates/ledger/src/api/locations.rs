//! `/api/locations/`, `/api/locations/{id}/` and `/api/locations/suggest/`.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use serde_json::{json, Value};

use super::collection::{blocking, success};
use super::{ApiError, AppState};
use crate::collection::locations::{self, LocationForm};

fn location_id(id: &str) -> Result<i64, ApiError> {
    id.parse().map_err(|_| ApiError::NotFound)
}

/// `GET /api/locations/`: `{"results": [{id, code, capacity, used, free, note}]}`.
pub async fn list(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let rows = blocking(&state, move |conn| Ok(locations::list(conn, &params)?)).await?;
    Ok(Json(json!({"results": rows})))
}

/// `POST /api/locations/`.
pub async fn create(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let (id, code) = blocking(&state, move |conn| {
        Ok(locations::create(conn, LocationForm::from_json(&body))?)
    })
    .await?;
    Ok(success(
        StatusCode::CREATED,
        format!("Location {code} added."),
        Some(id),
    ))
}

/// `PATCH /api/locations/{id}/`.
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let id = location_id(&id)?;
    let code = blocking(&state, move |conn| {
        Ok(locations::update(conn, id, LocationForm::from_json(&body))?)
    })
    .await?;
    Ok(success(
        StatusCode::OK,
        format!("Location {code} saved."),
        None,
    ))
}

/// `DELETE /api/locations/{id}/`.
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let id = location_id(&id)?;
    let code = blocking(&state, move |conn| Ok(locations::delete(conn, id)?))
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(success(
        StatusCode::OK,
        format!("Location {code} deleted."),
        None,
    ))
}

/// `GET /api/locations/suggest/?copies=`: `{"code": ...}`.
pub async fn suggest(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let raw = params.get("copies").map_or("1", |s| s.as_str()).trim();
    let invalid =
        |m: &str| ApiError::Invalid(HashMap::from([("copies".to_string(), vec![m.to_string()])]));
    let digits = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid("A whole number."));
    }
    let copies = match raw.parse::<i64>() {
        Ok(n) => n,
        Err(_) if raw.starts_with('-') => return Err(invalid("At least 1.")),
        Err(_) => return Ok(Json(json!({"code": null}))),
    };
    if copies < 1 {
        return Err(invalid("At least 1."));
    }
    let code = blocking(&state, move |conn| Ok(locations::suggest(conn, copies)?)).await?;
    Ok(Json(json!({"code": code})))
}
