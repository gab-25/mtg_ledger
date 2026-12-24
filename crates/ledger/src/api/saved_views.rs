//! `/api/collection/views/` and `/api/collection/views/{id}/`: the saved collection views.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::collection::blocking;
use super::game::GameParam;
use super::{ApiError, AppState};
use crate::collection::saved_views::{self, ViewForm};

fn view_id(id: &str) -> Result<i64, ApiError> {
    id.parse().map_err(|_| ApiError::NotFound)
}

fn saved(status: StatusCode, view: Value) -> Response {
    let text = format!(
        "View “{}” saved.",
        view["name"].as_str().unwrap_or_default()
    );
    let mut body = json!({"messages": [{"level": "success", "text": text}], "view": view});
    if status == StatusCode::CREATED {
        body["id"] = view["id"].clone();
    }
    (status, Json(body)).into_response()
}

/// `GET /api/collection/views/`: `{"results": [{id, name, query, position, created_at}]}`.
pub async fn list(_: GameParam, State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let rows = blocking(&state, |conn| Ok(saved_views::list(conn)?)).await?;
    Ok(Json(json!({"results": rows})))
}

/// `POST /api/collection/views/`.
pub async fn create(
    _: GameParam,
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let view = blocking(&state, move |conn| {
        Ok(saved_views::save(conn, None, ViewForm::from_json(&body))?)
    })
    .await?;
    Ok(saved(StatusCode::CREATED, view))
}

/// `PATCH /api/collection/views/{id}/`.
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let id = view_id(&id)?;
    let view = blocking(&state, move |conn| {
        Ok(saved_views::save(
            conn,
            Some(id),
            ViewForm::from_json(&body),
        )?)
    })
    .await?;
    Ok(saved(StatusCode::OK, view))
}

/// `DELETE /api/collection/views/{id}/`.
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let id = view_id(&id)?;
    let name = blocking(&state, move |conn| Ok(saved_views::delete(conn, id)?))
        .await?
        .ok_or(ApiError::NotFound)?;
    let text = format!("View “{name}” deleted.");
    Ok(Json(json!({"messages": [{"level": "success", "text": text}]})).into_response())
}
