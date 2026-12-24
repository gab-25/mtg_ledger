//! `/api/shipments/`: the parcels of the shipped orders and what the seller marks on them (`ledger/api/shipments.py`).

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde_json::{json, Value};

use super::collection::blocking;
use super::{ApiError, AppState};
use crate::collection::items::checkbox;
use crate::money;
use crate::orders::shipments::{self, Changes};

fn invalid(field: &str, message: String) -> ApiError {
    ApiError::Invalid(HashMap::from([(field.to_owned(), vec![message])]))
}

/// `GET /api/shipments/`.
pub async fn list(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let body = blocking(&state, move |conn| Ok(shipments::list(conn, &params)?)).await?;
    Ok(Json(body))
}

/// A text field of the body, stripped; None when the key is left out (the value stays).
fn text_of(body: &Value, key: &str, max: usize) -> Result<Option<String>, ApiError> {
    let value = match body.get(key) {
        None => return Ok(None),
        Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(other) => other.to_string().trim().to_owned(),
    };
    let length = value.chars().count();
    if length > max {
        return Err(invalid(
            key,
            format!("Ensure this value has at most {max} characters (it has {length})."),
        ));
    }
    Ok(Some(value))
}

/// The postage cost in cents: None when left out, `Some(None)` when blank (cleared).
fn postage_of(body: &Value) -> Result<Option<Option<i64>>, ApiError> {
    let raw = match body.get("postage_cost") {
        None => return Ok(None),
        Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    };
    if raw.trim().is_empty() {
        return Ok(Some(None));
    }
    money::parse(&raw)
        .map(|cents| Some(Some(cents)))
        .map_err(|e| invalid("postage_cost", e))
}

/// `PATCH /api/shipments/{id}/`.
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let id: i64 = id.parse().map_err(|_| ApiError::NotFound)?;
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let flag = |key: &str| body.get(key).map(|_| checkbox(&body, key));
    let changes = Changes {
        carrier: text_of(&body, "carrier", 80)?,
        tracking_code: text_of(&body, "tracking_code", 120)?,
        postage_cost_cents: postage_of(&body)?,
        note: text_of(&body, "note", usize::MAX)?,
        delivered: flag("delivered"),
        returned: flag("returned"),
    };
    let code = blocking(&state, move |conn| {
        Ok(shipments::update(conn, id, &changes)?)
    })
    .await?;
    let code = code.ok_or(ApiError::NotFound)?;
    Ok(Json(
        json!({"messages": [{"level": "success", "text": format!("Shipment of order #{code} updated.")}]}),
    ))
}
