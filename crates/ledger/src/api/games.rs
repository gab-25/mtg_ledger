use axum::Json;

use super::game::GameParam;
use serde_json::{json, Value};

pub async fn list(_: GameParam) -> Json<Value> {
    Json(json!([{"slug": "mtg", "name": "Magic: The Gathering"}]))
}
