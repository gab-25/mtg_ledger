use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use rusqlite::{params_from_iter, types::Value as Sql, Connection};
use serde_json::{json, Map, Value};

use super::auth::{cookie, csrf_cookie_header, random_token, CSRF_COOKIE};
use super::collection::{blocking, success};
use super::errors::ApiError;
use super::AppState;
use crate::collection::items::{checkbox, fail, field, keep, text, FieldErrors, REQUIRED};
use crate::domain::Condition;

/// `GET /api/auth/csrf/`: 204, and the `csrftoken` cookie is (re)set when the browser has none.
pub async fn csrf(headers: HeaderMap) -> Response {
    let mut res = StatusCode::NO_CONTENT.into_response();
    if cookie(&headers, CSRF_COOKIE).is_none_or(|c| c.is_empty()) {
        res.headers_mut()
            .append(SET_COOKIE, csrf_cookie_header(&random_token()));
    }
    res
}

struct Account {
    first_name: String,
    last_name: String,
    email: String,
    shop_name: String,
}

fn account(conn: &Connection) -> rusqlite::Result<Account> {
    conn.query_row(
        "SELECT first_name, last_name, email, shop_name FROM settings WHERE id = 1",
        [],
        |r| {
            Ok(Account {
                first_name: r.get(0)?,
                last_name: r.get(1)?,
                email: r.get(2)?,
                shop_name: r.get(3)?,
            })
        },
    )
}

/// `GET /api/me/`: the single local user, the sidebar counters and the markets' connections.
pub async fn me(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (joined, user, counts, markets, last_seen) = blocking(&state, |conn| {
        let imported_at: Option<String> =
            conn.query_row("SELECT imported_at FROM catalog_state", [], |r| r.get(0))?;
        let n = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0));
        let counts = json!({
            "pending_changes": n("SELECT COUNT(*) FROM listing WHERE status = 'to_publish' AND price_cents IS NOT NULL")?,
            "unpriced": n("SELECT COUNT(*) FROM listing WHERE status = 'to_publish' AND price_cents IS NULL")?,
            "orders_to_ship": n("SELECT COUNT(*) FROM \"order\" WHERE state = 'paid'")?,
            "copies": n("SELECT COALESCE(SUM(quantity), 0) FROM collection_item")?,
            "live_listings": n("SELECT COUNT(*) FROM listing WHERE status = 'published' AND pending_delete = 0")?,
            "orders_to_pack": crate::orders::query::to_pack_count(conn)?,
            "shipment_problems": crate::orders::query::problem_count(conn)?,
            "rules_on": n("SELECT COUNT(*) FROM repricing_rule WHERE enabled = 1 AND draft = 0")?,
            "rules_total": n("SELECT COUNT(*) FROM repricing_rule")?,
            "lots_to_process": n("SELECT COUNT(*) FROM purchase_lot WHERE status IN ('in_post', 'received', 'grading')")?,
        });
        Ok((imported_at, account(conn)?, counts, crate::sync::market_states(conn)?, crate::sync::last_sync(conn)?))
    })
    .await?;
    let joined = joined.unwrap_or_else(|| Utc::now().to_rfc3339());
    let full_name = format!("{} {}", user.first_name, user.last_name)
        .trim()
        .to_owned();
    Ok(Json(json!({
        "user": {
            "username": "local", "first_name": user.first_name, "last_name": user.last_name,
            "full_name": full_name, "email": user.email,
            "is_staff": false, "date_joined": joined, "last_login": null, "shop_name": user.shop_name,
        },
        "counts": counts,
        "markets": markets,
        "extension": {"paired": true, "last_seen_at": last_seen},
    })))
}

const INVALID_EMAIL: &str = "Enter a valid email address.";

/// Django's `EmailValidator`, without the quoted local part and the IP-literal domain.
fn valid_email(email: &str) -> bool {
    let Some((user, domain)) = email.rsplit_once('@') else {
        return false;
    };
    let atom = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+/=?^_`{}|~-".contains(c);
    let user_ok = !user.is_empty()
        && user
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(atom));
    let labels: Vec<&str> = domain.trim_end_matches('.').split('.').collect();
    let label_ok = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    let tld = labels.last().copied().unwrap_or("");
    user_ok
        && domain.is_ascii()
        && labels.len() >= 2
        && labels.iter().all(label_ok)
        && tld.len() >= 2
        && !tld.chars().all(|c| c.is_ascii_digit())
}

/// A text field that keeps its stored value when the key is left out of the request.
fn text_or_keep(body: &Value, key: &str, max: usize, stored: &str) -> Result<String, String> {
    if body.get(key).is_none() {
        return Ok(stored.to_owned());
    }
    text(body, key, max)
}

/// `PUT /api/account/profile/`: first name, last name, email and shop name; a key left out keeps its value.
pub async fn profile(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    blocking(&state, move |conn| {
        let stored = account(conn)?;
        let mut errors = FieldErrors::new();
        let first = keep(&mut errors, "first_name", text_or_keep(&body, "first_name", 150, &stored.first_name));
        let last = keep(&mut errors, "last_name", text_or_keep(&body, "last_name", 150, &stored.last_name));
        let email = keep(&mut errors, "email", text_or_keep(&body, "email", 254, &stored.email));
        let shop = keep(&mut errors, "shop_name", text_or_keep(&body, "shop_name", 120, &stored.shop_name));
        if let Some(e) = &email {
            if !e.is_empty() && !valid_email(e) {
                fail(&mut errors, "email", INVALID_EMAIL);
            }
        }
        if !errors.is_empty() {
            return Err(ApiError::Invalid(errors));
        }
        conn.execute(
            "UPDATE settings SET first_name = ?1, last_name = ?2, email = ?3, shop_name = ?4 WHERE id = 1",
            rusqlite::params![first, last, email, shop],
        )?;
        Ok(())
    })
    .await?;
    Ok(success(StatusCode::OK, "Profile updated.".into(), None))
}

const BOOLEANS: [&str; 3] = ["auto_import_orders", "push_prices", "hold_below_cost"];
const ROUNDINGS: [&str; 5] = ["", "0.05", "0.10", "0.50", "1.00"];

/// `GET /api/account/settings/`.
pub async fn settings(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let out = blocking(&state, |conn| Ok(read_settings(conn)?)).await?;
    Ok(Json(Value::Object(out)))
}

fn read_settings(conn: &Connection) -> rusqlite::Result<Map<String, Value>> {
    conn.query_row(
        "SELECT auto_import_orders, push_prices, hold_below_cost, default_condition, price_rounding
         FROM settings WHERE id = 1",
        [],
        |r| {
            let mut m = Map::new();
            m.insert("auto_import_orders".into(), json!(r.get::<_, bool>(0)?));
            m.insert("push_prices".into(), json!(r.get::<_, bool>(1)?));
            m.insert("hold_below_cost".into(), json!(r.get::<_, bool>(2)?));
            m.insert("default_condition".into(), json!(r.get::<_, String>(3)?));
            m.insert("price_rounding".into(), json!(r.get::<_, String>(4)?));
            Ok(m)
        },
    )
}

fn invalid_choice(s: &str) -> String {
    format!("Select a valid choice. {s} is not one of the available choices.")
}

/// `PUT /api/account/settings/`: a key left out keeps its value.
pub async fn update_settings(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    blocking(&state, move |conn| {
        let stored = read_settings(conn)?;
        let mut errors = FieldErrors::new();
        let mut values: Vec<Sql> = Vec::new();
        for name in BOOLEANS {
            let on = if body.get(name).is_some() {
                checkbox(&body, name)
            } else {
                stored[name].as_bool().unwrap_or(false)
            };
            values.push(Sql::Integer(on.into()));
        }
        // choices are validated like a ChoiceField: blank is "required" for the condition only
        let condition = if body.get("default_condition").is_some() {
            let s = text(&body, "default_condition", usize::MAX).unwrap_or_default();
            if s.is_empty() {
                fail(&mut errors, "default_condition", REQUIRED);
                None
            } else if Condition::from_code(&s).is_none() {
                fail(&mut errors, "default_condition", invalid_choice(&s));
                None
            } else {
                Some(s)
            }
        } else {
            stored["default_condition"].as_str().map(str::to_owned)
        };
        let rounding = if body.get("price_rounding").is_some() {
            let s = field(&body, "price_rounding")
                .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
                .unwrap_or_default();
            let s = s.trim().to_owned();
            if ROUNDINGS.contains(&s.as_str()) {
                Some(s)
            } else {
                fail(&mut errors, "price_rounding", invalid_choice(&s));
                None
            }
        } else {
            stored["price_rounding"].as_str().map(str::to_owned)
        };
        if !errors.is_empty() {
            return Err(ApiError::Invalid(errors));
        }
        values.push(Sql::Text(condition.unwrap_or_default()));
        values.push(Sql::Text(rounding.unwrap_or_default()));
        conn.execute(
            "UPDATE settings SET auto_import_orders = ?1, push_prices = ?2, hold_below_cost = ?3,
             default_condition = ?4, price_rounding = ?5 WHERE id = 1",
            params_from_iter(values),
        )?;
        Ok(())
    })
    .await?;
    Ok(success(StatusCode::OK, "Settings saved.".into(), None))
}

/// The CardTrader connection as the UI sees it: whether a token is saved and the seller name; never the token.
fn cardtrader_status(state: &AppState, conn: &Connection) -> Result<Value, ApiError> {
    let handle: Option<String> = conn
        .query_row(
            "SELECT handle FROM market_connection WHERE market = 'ct'",
            [],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e),
        })?;
    let set = crate::cardtrader::token::load(&state.data_dir).is_some();
    Ok(json!({"set": set, "handle": handle.unwrap_or_default()}))
}

/// `GET /api/account/cardtrader/`.
pub async fn cardtrader(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let s = state.clone();
    let out = blocking(&state, move |conn| cardtrader_status(&s, conn)).await?;
    Ok(Json(out))
}

/// `PUT /api/account/cardtrader/`: checks the token against CardTrader, then saves it and the seller name.
pub async fn set_cardtrader(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let token = body
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    if token.is_empty() {
        return Err(ApiError::Invalid(
            [(
                "token".to_owned(),
                vec!["This field may not be blank.".to_owned()],
            )]
            .into(),
        ));
    }
    let client = crate::cardtrader::client::CtClient::new(state.ct_api_base.clone(), token.clone());
    let handle = match client.whoami().await {
        Ok(h) => h,
        Err(e) => {
            let text = e.to_string();
            return Err(
                if text.contains(crate::cardtrader::client::TOKEN_REJECTED) {
                    ApiError::Invalid(
                        [(
                            "token".to_owned(),
                            vec!["CardTrader did not accept this token.".to_owned()],
                        )]
                        .into(),
                    )
                } else {
                    ApiError::BadGateway(format!(
                        "CardTrader could not be reached: {}",
                        text.replace(&token, "***")
                    ))
                },
            );
        }
    };
    let s = state.clone();
    let out = blocking(&state, move |conn| {
        crate::sync::connection(conn, crate::domain::Market::CardTrader)?;
        crate::cardtrader::token::save(&s.data_dir, &token)?;
        conn.execute(
            "UPDATE market_connection SET handle = ?1 WHERE market = 'ct'",
            [&handle],
        )?;
        cardtrader_status(&s, conn)
    })
    .await?;
    Ok(Json(out))
}

/// `DELETE /api/account/cardtrader/`: forgets the token and the seller name.
pub async fn clear_cardtrader(State(state): State<AppState>) -> Result<StatusCode, ApiError> {
    let s = state.clone();
    blocking(&state, move |conn| {
        crate::cardtrader::token::clear(&s.data_dir)?;
        conn.execute(
            "UPDATE market_connection SET handle = '' WHERE market = 'ct'",
            [],
        )?;
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
