//! `/api/collection/`, `/api/collection/{id}/` and `GET /api/choices/`.

use std::collections::HashMap;

use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::game::GameParam;
use super::{ApiError, AppState};
use crate::collection::csv;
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
            ItemError::OnSale => ApiError::OnSale,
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
    let (done, name) = blocking(&state, move |conn| {
        let done = items::add(conn, AddForm::from_json(&body))?;
        let name = query::row(conn, done.id)?
            .and_then(|r| r["name"].as_str().map(str::to_owned))
            .unwrap_or_default();
        Ok((done, name))
    })
    .await?;
    let added = done.added;
    let (status, mut text) = if done.merged {
        (
            StatusCode::OK,
            format!("Added {added}× {name} to the copies you already had."),
        )
    } else {
        (StatusCode::CREATED, format!("Added {added}× {name}."))
    };
    if !done.listed.is_empty() {
        text += &format!(" Listed on {}.", done.listed.join(" and "));
    }
    if !done.waiting.is_empty() {
        text += &format!(
            " Listed on {}: priced at the next sync.",
            done.waiting.join(" and ")
        );
    }
    Ok(success(status, text, Some(done.id)))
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
        _ => None,
    };
    let is_list = matches!(form.action, items::BulkAction::List(_));
    let is_delete = matches!(form.action, items::BulkAction::Delete);
    let done = blocking(&state, move |conn| Ok(items::bulk(conn, &form)?)).await?;
    let n = done.count;
    let mut messages = Vec::new();
    if n == 0 {
        messages.push(json!({
            "level": "warning",
            "text": "None of the selected items is in this collection.",
        }));
    } else if is_list {
        messages.push(json!({
            "level": "success",
            "text": format!("Listed {}.", plural(done.listed, "item")),
        }));
        if done.waiting > 0 {
            messages.push(json!({
                "level": "warning",
                "text": format!(
                    "{} will be priced at the next sync from the market.",
                    plural(done.waiting, "item")
                ),
            }));
        }
        if n - done.listed > 0 {
            messages.push(json!({
                "level": "warning",
                "text": format!(
                    "Skipped {} with no copies left or already listed.",
                    plural(n - done.listed, "item")
                ),
            }));
        }
    } else if is_delete && done.on_sale == n {
        // nothing was removed
    } else {
        let removed = n - done.on_sale;
        let text = match &location {
            Some(loc) if !loc.is_empty() => format!("Moved {} to {loc}.", plural(n, "item")),
            Some(_) => format!("Cleared the location of {}.", plural(n, "item")),
            None => format!("Removed {} from the collection.", plural(removed, "item")),
        };
        messages.push(json!({"level": "success", "text": text}));
    }
    if done.on_sale > 0 {
        messages.push(json!({
            "level": "warning",
            "text": format!(
                "{} still on sale: remove them from sale and sync first.",
                if done.on_sale == 1 { "1 item is".to_string() } else { format!("{} items are", done.on_sale) }
            ),
        }));
    }
    let count = if is_list {
        done.listed
    } else {
        n - done.on_sale
    };
    Ok((
        StatusCode::OK,
        Json(json!({"messages": messages, "count": count})),
    )
        .into_response())
}

/// The largest CSV the import takes (axum's default would stop at 2 MB).
pub const IMPORT_LIMIT: usize = 20 * 1024 * 1024;

fn file_error(message: &str) -> ApiError {
    ApiError::Invalid(HashMap::from([("file".into(), vec![message.into()])]))
}

/// `GET /api/collection/import/`: the columns of the CSV.
pub async fn import_columns(_: GameParam) -> Json<Value> {
    Json(json!({"columns": csv::FIELDS}))
}

/// `POST /api/collection/import/`: the multipart field `file` is a CSV; all of it is imported or none.
pub async fn import(
    _: GameParam,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Response, ApiError> {
    let mut file = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| file_error("The upload could not be read."))?
    {
        if field.name() == Some("file") {
            file = Some(
                field
                    .bytes()
                    .await
                    .map_err(|_| file_error("The upload could not be read."))?,
            );
        }
    }
    let Some(bytes) = file else {
        return Err(file_error("No file was submitted."));
    };
    if bytes.is_empty() {
        return Err(file_error("The submitted file is empty."));
    }
    let result = blocking(&state, move |conn| {
        csv::import(conn, &bytes).map_err(|e| match e {
            csv::CsvError::Invalid(m) => file_error(&m),
            csv::CsvError::Db(e) => e.into(),
        })
    })
    .await?;
    let mut messages = vec![json!({
        "level": "success",
        "text": format!("Imported: {} new, {} updated.", result.imported, result.merged),
    })];
    if !result.unmatched.is_empty() {
        let first: Vec<&str> = result
            .unmatched
            .iter()
            .take(10)
            .map(String::as_str)
            .collect();
        messages.push(json!({
            "level": "warning",
            "text": format!(
                "{} rows not imported (no catalog printing): {}",
                result.unmatched.len(),
                first.join("; ")
            ),
        }));
    }
    Ok((StatusCode::OK, Json(json!({"messages": messages}))).into_response())
}

/// `GET /api/collection/export/`: the whole collection as a CSV download.
pub async fn export(_: GameParam, State(state): State<AppState>) -> Result<Response, ApiError> {
    let body = blocking(&state, |conn| {
        let mut out = Vec::new();
        csv::export(conn, &mut out)?;
        Ok(out)
    })
    .await?;
    let disposition = format!(
        "attachment; filename=\"mtg-ledger-{}.csv\"",
        chrono::Local::now().format("%Y-%m-%d")
    );
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        body,
    )
        .into_response())
}
