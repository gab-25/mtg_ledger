//! `/api/collection/`, `/api/collection/{id}/` and `GET /api/choices/`.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::game::GameParam;
use super::{ApiError, AppState};
use crate::collection::items::{self, AddForm, ItemError, ItemForm};
use crate::collection::query;
use crate::domain::{Condition, Language, ListingStatus};

pub async fn list(
    _: GameParam,
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let db = state.db.clone();
    let body = tokio::task::spawn_blocking(move || db.with(|conn| query::list(conn, &params)))
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))??;
    Ok(Json(body))
}

/// The choices of the card and listing forms: conditions, languages, listing statuses.
pub async fn choices(_: GameParam) -> Json<Value> {
    macro_rules! pairs {
        ($t:ty) => {
            <$t>::ALL
                .iter()
                .map(|c| json!([c.code(), c.label()]))
                .collect::<Vec<_>>()
        };
    }
    Json(json!({
        "conditions": pairs!(Condition),
        "languages": pairs!(Language),
        "listing_statuses": pairs!(ListingStatus),
    }))
}

impl From<ItemError> for ApiError {
    fn from(e: ItemError) -> Self {
        match e {
            ItemError::Invalid(fields) => ApiError::Invalid(fields),
            ItemError::NotFound => ApiError::NotFound,
            ItemError::Db(e) => e.into(),
        }
    }
}

/// `{"messages": [{"level": "success", "text": ...}], ...}`.
pub(super) fn success(status: StatusCode, text: String, id: Option<i64>) -> Response {
    let mut body = json!({"messages": [{"level": "success", "text": text}]});
    if let Some(id) = id {
        body["id"] = json!(id);
    }
    (status, Json(body)).into_response()
}

pub(super) async fn blocking<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&mut rusqlite::Connection) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        let mut out = None;
        db.with(|conn| {
            out = Some(f(conn));
            Ok(())
        })?;
        out.expect("the closure ran")
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))?
}

/// An item id of the path; a path that is not a number is no item.
fn item_id(id: &str) -> Result<i64, ApiError> {
    id.parse().map_err(|_| ApiError::NotFound)
}

/// `POST /api/collection/`: copies of a catalog printing.
pub async fn add(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let (id, merged, added, name) = blocking(&state, move |conn| {
        let (id, merged, added) = items::add(conn, AddForm::from_json(&body))?;
        let name = query::row(conn, id)?
            .and_then(|r| r["name"].as_str().map(str::to_owned))
            .unwrap_or_default();
        Ok((id, merged, added, name))
    })
    .await?;
    let (status, text) = if merged {
        (
            StatusCode::OK,
            format!("Added {added}× {name} to the copies you already had."),
        )
    } else {
        (StatusCode::CREATED, format!("Added {added}× {name}."))
    };
    Ok(success(status, text, Some(id)))
}

/// `GET /api/collection/{id}/`.
pub async fn item(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = item_id(&id)?;
    let mut row = blocking(&state, move |conn| {
        let Some(mut row) = query::row(conn, id)? else {
            return Err(ApiError::NotFound);
        };
        let has_listing: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM listing WHERE item_id = ?1 AND pending_delete = 0)",
                [id],
                |r| r.get(0),
            )
            .map_err(crate::Error::from)?;
        row["has_listing"] = json!(has_listing);
        Ok(row)
    })
    .await?;
    row["game"] = json!("mtg");
    Ok(Json(row))
}

/// `PUT /api/collection/{id}/`.
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let id = item_id(&id)?;
    let name = blocking(&state, move |conn| {
        Ok(items::update(conn, id, ItemForm::from_json(&body))?)
    })
    .await?;
    Ok(success(StatusCode::OK, format!("Saved {name}."), None))
}

/// `DELETE /api/collection/{id}/`.
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let id = item_id(&id)?;
    let name = blocking(&state, move |conn| Ok(items::delete(conn, id)?)).await?;
    let name = name.ok_or(ApiError::NotFound)?;
    Ok(success(
        StatusCode::OK,
        format!("Removed {name} from the collection."),
        None,
    ))
}

fn plural(n: i64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// `POST /api/collection/bulk/`: an action on several items; ids that are not in the collection are ignored.
pub async fn bulk(
    _: GameParam,
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let form = items::BulkForm::from_json(&body).map_err(ApiError::Invalid)?;
    let location = match &form.action {
        items::BulkAction::SetLocation(l) => Some(l.clone()),
        items::BulkAction::Delete => None,
    };
    let n = blocking(&state, move |conn| Ok(items::bulk(conn, &form)?)).await?;
    let (level, text) = match (n, &location) {
        (0, _) => (
            "warning",
            "None of the selected items is in this collection.".to_string(),
        ),
        (n, Some(loc)) if !loc.is_empty() => {
            ("success", format!("Moved {} to {loc}.", plural(n, "item")))
        }
        (n, Some(_)) => (
            "success",
            format!("Cleared the location of {}.", plural(n, "item")),
        ),
        (n, None) => (
            "success",
            format!("Removed {} from the collection.", plural(n, "item")),
        ),
    };
    Ok((
        StatusCode::OK,
        Json(json!({"messages": [{"level": level, "text": text}], "count": n})),
    )
        .into_response())
}
