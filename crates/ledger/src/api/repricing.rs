//! `/api/repricing/`: for now only the quote of a new listing; the rules arrive with plan 5.

use std::collections::HashMap;
use std::str::FromStr;

use axum::extract::{Query, State};
use axum::Json;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde_json::{json, Value};

use super::collection::blocking;
use super::{ApiError, AppState};
use crate::collection::items::{fail, FieldErrors};
use crate::domain::{Condition, Language, Market};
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
                .round_dp_with_strategy(0, rust_decimal::RoundingStrategy::MidpointAwayFromZero)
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
