use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use serde_json::{json, Value};

use super::auth::{cookie, csrf_cookie_header, random_token, CSRF_COOKIE};
use super::errors::ApiError;
use super::game::GameParam;
use super::AppState;

/// `GET /api/auth/csrf/`: 204, and the `csrftoken` cookie is (re)set when the browser has none.
pub async fn csrf(headers: HeaderMap) -> Response {
    let mut res = StatusCode::NO_CONTENT.into_response();
    if cookie(&headers, CSRF_COOKIE).is_none_or(|c| c.is_empty()) {
        res.headers_mut()
            .append(SET_COOKIE, csrf_cookie_header(&random_token()));
    }
    res
}

/// `GET /api/me/`: the single local user; later plans fill the counters.
pub async fn me(_: GameParam, State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let db = state.db.clone();
    let imported_at: Option<String> = tokio::task::spawn_blocking(move || {
        db.with(|c| Ok(c.query_row("SELECT imported_at FROM catalog_state", [], |r| r.get(0))?))
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))??;
    let joined = imported_at.unwrap_or_else(|| Utc::now().to_rfc3339());
    let market = |code: &str, name: &str| json!({"code": code, "name": name, "connected": true, "status": "never", "last_sync": null, "handle": ""});
    Ok(Json(json!({
        "user": {
            "username": "local", "first_name": "", "last_name": "", "full_name": "", "email": "",
            "is_staff": false, "date_joined": joined, "last_login": null, "shop_name": "",
        },
        "counts": {
            "pending_changes": 0, "unpriced": 0, "orders_to_ship": 0, "copies": 0, "live_listings": 0,
            "orders_to_pack": 0, "shipment_problems": 0, "rules_on": 0, "rules_total": 0, "lots_to_process": 0,
        },
        "markets": [market("cm", "Cardmarket"), market("ct", "CardTrader")],
        "extension": {"paired": true, "last_seen_at": null},
    })))
}
