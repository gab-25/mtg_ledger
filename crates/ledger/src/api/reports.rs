//! `/api/reports/` and `/api/reports/sets.csv`: sales, profit, fees and postage of a date range (`ledger/api/reports.py`).

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Datelike, Duration, NaiveDate};
use serde_json::Value;

use super::collection::blocking;
use super::{ApiError, AppState};
use crate::orders::shipments::today;
use crate::reports::{self, CSV_COLUMNS};

const DEFAULT_DAYS: i64 = 30;

fn invalid(field: &str, message: String) -> ApiError {
    ApiError::Invalid(HashMap::from([(field.to_owned(), vec![message])]))
}

fn date_of(
    params: &HashMap<String, String>,
    name: &str,
    default: NaiveDate,
) -> Result<NaiveDate, ApiError> {
    let raw = params.get(name).map(|v| v.trim()).unwrap_or("");
    if raw.is_empty() {
        return Ok(default);
    }
    NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .ok()
        .filter(|d| (1..=9999).contains(&d.year()) && raw.len() == 10)
        .ok_or_else(|| invalid(name, "A date as YYYY-MM-DD.".into()))
}

/// `(from, to, market)` of the query, validated: Magic is the only game (`game=mtg` or none).
struct Filters {
    start: NaiveDate,
    to: NaiveDate,
    market: Option<String>,
}

fn parse_filters(params: &HashMap<String, String>) -> Result<Filters, ApiError> {
    let to = date_of(params, "to", today())?;
    let default_start = to
        .checked_sub_signed(Duration::days(DEFAULT_DAYS - 1))
        .unwrap_or(NaiveDate::MIN);
    let start = date_of(params, "from", default_start)?;
    if start > to {
        return Err(invalid("from", "The first day is after the last.".into()));
    }
    let game = params.get("game").map(|g| g.trim()).unwrap_or("");
    if !game.is_empty() && game != "mtg" {
        return Err(invalid("game", format!("Unknown game '{game}'.")));
    }
    let market = params.get("market").map(|m| m.trim()).unwrap_or("");
    if !market.is_empty() && market != "cm" && market != "ct" {
        return Err(invalid("market", "cm, ct or empty.".into()));
    }
    Ok(Filters {
        start,
        to,
        market: (!market.is_empty()).then(|| market.to_owned()),
    })
}

/// `GET /api/reports/`.
pub async fn report(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let f = parse_filters(&params)?;
    let body = blocking(&state, move |conn| {
        Ok(reports::report(
            conn,
            f.start,
            f.to,
            f.market.as_deref(),
            &params,
        )?)
    })
    .await?;
    Ok(Json(body))
}

/// `GET /api/reports/sets.csv`.
pub async fn sets_csv(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let f = parse_filters(&params)?;
    let (start, to) = (f.start, f.to);
    let rows = blocking(&state, move |conn| {
        Ok(reports::sets_csv_rows(
            conn,
            start,
            to,
            f.market.as_deref(),
        )?)
    })
    .await?;
    let mut w = ::csv::WriterBuilder::new()
        .terminator(::csv::Terminator::CRLF)
        .from_writer(Vec::new());
    let internal = |e: &dyn std::fmt::Display| ApiError::Internal(e.to_string());
    w.write_record(CSV_COLUMNS).map_err(|e| internal(&e))?;
    for row in rows {
        w.write_record(row).map_err(|e| internal(&e))?;
    }
    let body = w.into_inner().map_err(|e| internal(&e))?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"cardledger-sets-{start}-{to}.csv\""),
            ),
        ],
        body,
    )
        .into_response())
}
