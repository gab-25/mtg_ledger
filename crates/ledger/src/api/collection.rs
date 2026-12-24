//! `GET /api/collection/` and `GET /api/choices/`.

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::Json;
use serde_json::{json, Value};

use super::game::GameParam;
use super::{ApiError, AppState};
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
