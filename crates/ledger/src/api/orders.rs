//! `/api/orders/`: the sale orders of every market, picking and packing them, pick lists and packing slips
//! (`ledger/api/orders.py`).

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

use super::collection::blocking;
use super::{ApiError, AppState};
use crate::collection::items::checkbox;
use crate::collection::timestamp;
use crate::domain::OrderState;
use crate::orders::query;
use crate::orders::shipments::today;

fn id_of(id: &str) -> Result<i64, ApiError> {
    id.parse().map_err(|_| ApiError::NotFound)
}

fn invalid(field: &str, message: &str) -> ApiError {
    ApiError::Invalid(HashMap::from([(
        field.to_owned(),
        vec![message.to_owned()],
    )]))
}

/// The JSON body of a request; empty (or not JSON) reads as no fields.
fn body_of(bytes: &Bytes) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

fn message(level: &str, text: String) -> Value {
    json!({"level": level, "text": text})
}

/// `GET /api/orders/`.
pub async fn list(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let body = blocking(&state, move |conn| Ok(query::list(conn, &params)?)).await?;
    Ok(Json(body))
}

/// `GET /api/orders/{id}/`.
pub async fn order(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let body = blocking(&state, move |conn| Ok(query::detail(conn, id)?)).await?;
    Ok(Json(body.ok_or(ApiError::NotFound)?))
}

/// `PATCH /api/orders/{id}/items/{item_id}/`: tick (or untick) a line as picked.
pub async fn order_item(
    State(state): State<AppState>,
    Path((id, item)): Path<(String, String)>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let (id, item) = (id_of(&id)?, id_of(&item)?);
    let body = body_of(&bytes);
    let picked = match body.get("picked") {
        None => return Err(invalid("picked", "This field is required.")),
        Some(_) => checkbox(&body, "picked"),
    };
    let answer = blocking(&state, move |conn| {
        Ok(query::set_picked(conn, id, item, picked)?)
    })
    .await?;
    Ok(Json(answer.ok_or(ApiError::NotFound)?))
}

/// The order of the request when it is still to be shipped: 404 when there is none, 409 when it is not.
fn open_order(conn: &rusqlite::Connection, id: i64) -> Result<query::Summary, ApiError> {
    let order = query::summary(conn, id)?.ok_or(ApiError::NotFound)?;
    if !OrderState::from_code(&order.state).is_some_and(OrderState::is_open) {
        return Err(ApiError::Blocked(format!(
            "Order #{} is no longer to be shipped.",
            order.code
        )));
    }
    Ok(order)
}

/// `POST /api/orders/{id}/pack/`.
pub async fn pack(
    State(state): State<AppState>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let force = checkbox(&body_of(&bytes), "force");
    let body = blocking(&state, move |conn| {
        let order = open_order(conn, id)?;
        if order.picked_count < order.items_count && !force {
            return Err(ApiError::Blocked(
                "Pick every line first, or pack it anyway.".into(),
            ));
        }
        let queue = query::to_pack_queue(conn, today())?;
        if order.packed_at.is_none() {
            let now = timestamp();
            conn.execute(
                "UPDATE \"order\" SET packed_at = ?2, updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
        }
        Ok(json!({
            "messages": [message("success", format!("Order #{} packed.", order.code))],
            "next_id": query::next_after(&queue, id),
        }))
    })
    .await?;
    Ok(Json(body))
}

/// `POST /api/orders/{id}/unpack/`.
pub async fn unpack(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let body = blocking(&state, move |conn| {
        let order = open_order(conn, id)?;
        if order.packed_at.is_some() {
            conn.execute(
                "UPDATE \"order\" SET packed_at = NULL, updated_at = ?2 WHERE id = ?1",
                params![id, timestamp()],
            )?;
        }
        Ok(json!({"messages": [message("success", format!("Order #{} is back to pack.", order.code))]}))
    })
    .await?;
    Ok(Json(body))
}

const NOTE_MAX: usize = 1000;

/// The issue note of a body: stripped, blank when absent; a field error when too long.
fn note_of(body: &Value) -> Result<String, ApiError> {
    let note = match body.get("note") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(other) => other.to_string().trim().to_owned(),
    };
    let length = note.chars().count();
    if length > NOTE_MAX {
        return Err(invalid(
            "note",
            &format!("Ensure this value has at most {NOTE_MAX} characters (it has {length})."),
        ));
    }
    Ok(note)
}

/// `POST /api/orders/{id}/issue/`: note a problem on an order; a blank note clears it.
pub async fn issue(
    State(state): State<AppState>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let body = body_of(&bytes);
    let body = blocking(&state, move |conn| {
        let code: String = conn
            .query_row("SELECT code FROM \"order\" WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or(ApiError::NotFound)?;
        let note = note_of(&body)?;
        let now = timestamp();
        let at = (!note.is_empty()).then(|| now.clone());
        conn.execute(
            "UPDATE \"order\" SET issue_note = ?2, issue_at = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, note, at, now],
        )?;
        let text = if note.is_empty() {
            format!("Issue cleared on order #{code}.")
        } else {
            format!("Issue noted on order #{code}.")
        };
        Ok(json!({"messages": [message("success", text)]}))
    })
    .await?;
    Ok(Json(body))
}

/// The ids of `?ids=`: comma-separated order numbers, without repeats.
fn ids_of(params: &HashMap<String, String>) -> Result<Vec<i64>, ApiError> {
    let raw = params.get("ids").map(String::as_str).unwrap_or("");
    let mut ids = Vec::new();
    for part in raw.split(',').filter(|p| !p.trim().is_empty()) {
        let id: i64 = part
            .trim()
            .parse()
            .map_err(|_| invalid("ids", "Enter comma-separated order ids."))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// `GET /api/orders/pick-list/?ids=`.
pub async fn pick_list(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let ids = ids_of(&params)?;
    let body = blocking(&state, move |conn| Ok(query::pick_list(conn, &ids)?)).await?;
    Ok(Json(body).into_response())
}

/// `GET /api/orders/slips/?ids=`.
pub async fn slips(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let ids = ids_of(&params)?;
    let body = blocking(&state, move |conn| {
        let shop: Option<String> = conn
            .query_row("SELECT shop_name FROM settings WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(query::slips(conn, &ids, &shop.unwrap_or_default())?)
    })
    .await?;
    Ok(Json(body).into_response())
}
