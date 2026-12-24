use axum::Json;
use serde_json::{json, Value};

pub async fn list() -> Json<Value> {
    Json(json!([{"slug": "mtg", "name": "Magic: The Gathering"}]))
}
