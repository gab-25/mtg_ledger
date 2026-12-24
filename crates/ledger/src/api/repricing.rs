//! `/api/repricing/`: the rules, their preview, the preview and runs of the rules, the quote of a new listing and
//! the ad-hoc reprice (`ledger/api/repricing.py` of CardLedger).

use std::collections::HashMap;
use std::str::FromStr;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde_json::{json, Value};

use super::collection::blocking;
use super::{ApiError, AppState};
use crate::collection::items::{fail, FieldErrors};
use crate::domain::RunTrigger;
use crate::domain::{Condition, Language, Market};
use crate::repricing::forms::{adhoc_form, invalid as field_errors, rule_form};
use crate::repricing::repricer::{self, AdhocBasis, AdhocMode, AdhocUnit};
use crate::repricing::{store, views};
use crate::sale::listings;

fn invalid(field: &str, message: String) -> ApiError {
    let mut errors = FieldErrors::new();
    fail(&mut errors, field, message);
    ApiError::Invalid(errors)
}

/// The cost of one copy: blank is none; a comma is a decimal point; negative or not a number is an error.
fn cost(value: &str) -> Result<Option<i64>, ApiError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let value = value.replace(',', ".");
    let n = Decimal::from_str(&value).or_else(|_| Decimal::from_scientific(&value));
    match n {
        Ok(n) if !n.is_sign_negative() || n.is_zero() => Ok(Some(
            (n * Decimal::from(100))
                .round_dp_with_strategy(0, rust_decimal::RoundingStrategy::MidpointNearestEven)
                .to_i64()
                .unwrap_or(i64::MAX),
        )),
        _ => Err(invalid("cost", "Enter a number.".into())),
    }
}

/// `GET /api/repricing/quote/`: what the rules would set for a new listing of a printing on each market.
pub async fn quote(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let get = |k: &str| {
        params
            .get(k)
            .map(|v| v.trim().to_owned())
            .unwrap_or_default()
    };
    let printing = get("printing");
    let known = {
        let printing = printing.clone();
        blocking(&state, move |conn| {
            Ok(!printing.is_empty()
                && conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM printing WHERE id = ?1)",
                        [&printing],
                        |r| r.get::<_, bool>(0),
                    )
                    .map_err(crate::Error::from)?)
        })
        .await?
    };
    if !known {
        return Err(invalid("printing", "Unknown catalog printing.".into()));
    }
    let mut condition = get("condition");
    if !condition.is_empty() && Condition::from_code(&condition).is_none() {
        return Err(invalid(
            "condition",
            format!("Unknown condition '{condition}'."),
        ));
    }
    let language = get("language");
    if !language.is_empty() && Language::from_code(&language).is_none() {
        return Err(invalid(
            "language",
            format!("Unknown language '{language}'."),
        ));
    }
    let cost = cost(params.get("cost").map_or("", String::as_str))?;
    if condition.is_empty() {
        condition = "NM".into();
    }
    let language = if language.is_empty() {
        "EN".into()
    } else {
        language
    };
    let foil = matches!(get("foil").as_str(), "1" | "true");
    let quotes = blocking(&state, move |conn| {
        let sealed: bool = conn
            .query_row(
                "SELECT kind = 'sealed' FROM printing WHERE id = ?1",
                [&printing],
                |r| r.get(0),
            )
            .map_err(crate::Error::from)?;
        if sealed {
            condition = "NM".into();
        }
        Ok(listings::quote(
            conn,
            &printing,
            &condition,
            &language,
            foil,
            cost,
            Market::ALL,
        )?)
    })
    .await?;
    Ok(Json(
        json!({"markets": quotes.iter().map(|q| q.to_json()).collect::<Vec<_>>()}),
    ))
}

fn body_of(bytes: &Bytes) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

fn message(level: &str, text: impl Into<String>) -> Value {
    json!({"level": level, "text": text.into()})
}

fn rule_id(id: &str) -> Result<i64, ApiError> {
    id.parse().map_err(|_| ApiError::NotFound)
}

fn plural(n: i64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// `GET /api/repricing/rules/`: the rules by position, each with its stats.
pub async fn rules(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let results = blocking(&state, |conn| {
        let rules = store::list(conn)?;
        let stats = repricer::rule_stats(conn)?;
        Ok(rules
            .iter()
            .map(|r| r.to_json(stats.get(&r.id)))
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(json!({"results": results})))
}

/// `POST /api/repricing/rules/`.
pub async fn create_rule(
    State(state): State<AppState>,
    bytes: Bytes,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let body = body_of(&bytes);
    let (id, name) = blocking(&state, move |conn| {
        let form = rule_form(&body, None).map_err(ApiError::Invalid)?;
        Ok((store::create(conn, &form)?, form.values.name))
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"messages": [message("success", format!("Rule {name} created."))], "id": id})),
    ))
}

/// `PATCH /api/repricing/rules/{id}/`: a field left out keeps its value; `position` moves the rule.
pub async fn update_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let id = rule_id(&id)?;
    let body = body_of(&bytes);
    let name = blocking(&state, move |conn| {
        let rule = store::get(conn, id)?.ok_or(ApiError::NotFound)?;
        let form = rule_form(&body, Some(&rule)).map_err(ApiError::Invalid)?;
        store::update(conn, id, &form)?;
        Ok(form.values.name)
    })
    .await?;
    Ok(Json(
        json!({"messages": [message("success", format!("Rule {name} saved."))]}),
    ))
}

/// `DELETE /api/repricing/rules/{id}/`.
pub async fn delete_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = rule_id(&id)?;
    let name = blocking(&state, move |conn| Ok(store::delete(conn, id)?))
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Json(
        json!({"messages": [message("success", format!("Rule {name} deleted."))]}),
    ))
}

fn is_id(v: &Value) -> Option<i64> {
    v.as_i64()
}

/// `POST /api/repricing/rules/reorder/`: `{ids}` in their new order (the rules left out follow).
pub async fn reorder(State(state): State<AppState>, bytes: Bytes) -> Result<Json<Value>, ApiError> {
    let body = body_of(&bytes);
    let ids: Option<Vec<i64>> = body
        .get("ids")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().map(is_id).collect());
    let Some(ids) = ids else {
        return Err(ApiError::Invalid(field_errors(
            "ids",
            "A list of rule ids.",
        )));
    };
    let done = blocking(&state, move |conn| Ok(store::reorder(conn, &ids)?)).await?;
    done.map_err(|()| ApiError::Invalid(field_errors("ids", "Unknown or repeated rule ids.")))?;
    Ok(Json(
        json!({"messages": [message("success", "Rules reordered.")]}),
    ))
}

/// `POST /api/repricing/rules/preview/`: an unsaved rule (body: its fields; `id`: the saved rule it replaces).
pub async fn rule_preview(
    State(state): State<AppState>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let mut body = body_of(&bytes);
    if !body.is_object() {
        body = json!({});
    }
    let replace_id = match body.get("id").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(
            v.as_i64()
                .ok_or_else(|| ApiError::Invalid(field_errors("id", "A rule id.")))?,
        ),
    };
    if let Some(map) = body.as_object_mut() {
        map.remove("id");
    }
    let out = blocking(&state, move |conn| {
        let instance = match replace_id {
            Some(id) => Some(store::get(conn, id)?.ok_or(ApiError::NotFound)?),
            None => None,
        };
        let blank = body
            .get("name")
            .filter(|v| !v.is_null())
            .map(crate::collection::items::stringify)
            .is_none_or(|s| s.trim().is_empty());
        if blank {
            let name = instance.as_ref().map(|r| r.values.name.clone()).filter(|n| !n.is_empty());
            body["name"] = json!(name.unwrap_or_else(|| "New rule".into()));
        }
        let form = rule_form(&body, instance.as_ref()).map_err(ApiError::Invalid)?;
        let position = form.position.or(instance.as_ref().map(|r| r.position));
        let candidate = form.values.engine_rule(replace_id.unwrap_or(-1));
        let preview = repricer::preview_rule(conn, candidate, position.map(|p| p as usize), replace_id)?;
        Ok(json!({"matched": preview.matched, "moves": preview.moves, "up": preview.up, "down": preview.down}))
    })
    .await?;
    Ok(Json(out))
}

/// `GET /api/repricing/preview/`: a dry run of the rules on every listing.
pub async fn preview(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let wanted: Vec<&str> = params
        .get("market")
        .map_or("", String::as_str)
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect();
    if !wanted.is_empty() && !wanted.iter().any(|m| Market::from_code(m).is_some()) {
        return Err(ApiError::Invalid(field_errors(
            "market",
            &format!("Unknown market '{}'.", wanted[0]),
        )));
    }
    let out = blocking(&state, move |conn| {
        let proposals = repricer::propose(conn, None, None)?;
        let rows = views::arrange(views::moved(&proposals), &params, false);
        let mut out = views::paged(&rows, params.get("page").map(String::as_str));
        out["totals"] = views::totals(&proposals);
        out["biggest"] = Value::Array(views::biggest(&proposals, 5));
        Ok(out)
    })
    .await?;
    Ok(Json(out))
}

/// `POST /api/repricing/run/`: runs the rules now.
pub async fn run(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let done = blocking(&state, |conn| {
        Ok(repricer::run(conn, RunTrigger::Manual, None)?)
    })
    .await?;
    let text = if done.changes > 0 {
        format!(
            "Repriced {}: {} up, {} down. The next sync pushes them.",
            plural(done.changes, "listing"),
            done.raised,
            done.lowered
        )
    } else {
        "No price to change.".to_owned()
    };
    Ok(Json(json!({
        "messages": [message("success", text)], "run_id": done.id, "changes": done.changes,
        "raised": done.raised, "lowered": done.lowered,
    })))
}

/// `GET /api/repricing/runs/`.
pub async fn runs(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let results = blocking(&state, move |conn| Ok(views::runs(conn, &params)?)).await?;
    Ok(Json(json!({"results": results})))
}

/// `GET /api/repricing/runs/{id}/`: one run and its changes, paged.
pub async fn run_detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let id = rule_id(&id)?;
    let out = blocking(&state, move |conn| {
        let (mut run, rows) = views::run_with_changes(conn, id)?.ok_or(ApiError::NotFound)?;
        let rows = views::arrange(rows, &params, true);
        let page = views::paged(&rows, params.get("page").map(String::as_str));
        if let (Some(run), Some(page)) = (run.as_object_mut(), page.as_object()) {
            run.extend(page.clone());
        }
        Ok(run)
    })
    .await?;
    Ok(Json(out))
}

/// `POST /api/repricing/adhoc/`: an ad-hoc reprice of collection items (a dry run, or applied).
pub async fn adhoc(State(state): State<AppState>, bytes: Bytes) -> Result<Json<Value>, ApiError> {
    let body = body_of(&bytes);
    let ids: Option<Vec<i64>> = body
        .get("ids")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .and_then(|a| a.iter().map(is_id).collect());
    let Some(ids) = ids else {
        return Err(ApiError::Invalid(field_errors(
            "ids",
            "A non-empty list of item ids.",
        )));
    };
    let form = adhoc_form(&body).map_err(ApiError::Invalid)?;
    let out = blocking(&state, move |conn| {
        let (Some(mode), Some(unit), Some(basis)) = (
            AdhocMode::from_code(&form.mode),
            AdhocUnit::from_code(&form.unit),
            AdhocBasis::from_code(&form.basis),
        ) else {
            return Err(ApiError::Internal("an ad-hoc form the form let through".into()));
        };
        let lines = repricer::adhoc(conn, &ids, mode, form.value, unit, basis, &form.markets)?;
        if form.dry_run {
            return Ok(json!({"results": lines.iter().map(views::adhoc_row).collect::<Vec<_>>()}));
        }
        if lines.is_empty() {
            return Ok(json!({
                "messages": [message("warning", "None of the selected items is in your collection.")],
                "count": 0,
            }));
        }
        let count = repricer::apply_adhoc(conn, &lines)?;
        let mut messages = vec![message(
            "success",
            format!("Repriced {}. The next sync pushes the prices.", plural(count, "item")),
        )];
        let skipped = lines.iter().filter(|l| l.outcomes.is_empty()).count() as i64;
        if skipped > 0 {
            messages.push(message("warning", format!("Skipped {} without a price to set.", plural(skipped, "item"))));
        }
        Ok(json!({"messages": messages, "count": count}))
    })
    .await?;
    Ok(Json(out))
}
