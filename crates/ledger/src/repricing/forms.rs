//! The forms of the repricing API: `RuleForm` and `AdhocForm` of CardLedger, with Django's messages.
//!
//! A field a client leaves out keeps its value (on create: the default of the model); the validation reads the
//! merged body, so a rule is validated as a whole whatever the client sent.

use std::collections::HashMap;
use std::str::FromStr;

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde_json::{json, Map, Value};

use super::engine::CONDITION_OPS;
use super::store::StoredRule;
use crate::collection::items::{checkbox, fail, field, keep, stringify, FieldErrors, REQUIRED};
use crate::domain::{Market, RuleKind, RuleMarkets, RuleReference};
use crate::money;

const ROUND_TO: [&str; 5] = ["0.01", "0.05", "0.10", "0.50", "1.00"];

/// The rule a valid `RuleForm` describes.
#[derive(Debug, Clone)]
pub struct RuleValues {
    pub name: String,
    pub kind: RuleKind,
    pub markets: RuleMarkets,
    pub conditions: Vec<Value>,
    pub reference: RuleReference,
    /// Hundredths of a percent.
    pub adjust_pct: i64,
    /// Cents.
    pub adjust_abs: i64,
    /// `""` (the seller's step) or one of the steps.
    pub round_to: String,
    pub interval_days: Option<i64>,
    pub enabled: bool,
    pub draft: bool,
}

#[derive(Debug, Clone)]
pub struct RuleForm {
    pub values: RuleValues,
    /// 1-based position asked for.
    pub position: Option<i64>,
}

fn choice_error(value: &str) -> String {
    format!("Select a valid choice. {value} is not one of the available choices.")
}

/// A required choice of a closed set.
fn required_choice<T>(body: &Value, key: &str, from: fn(&str) -> Option<T>) -> Result<T, String> {
    let s = field(body, key).map(stringify).unwrap_or_default();
    if s.is_empty() {
        return Err(REQUIRED.into());
    }
    from(&s).ok_or_else(|| choice_error(&s))
}

fn plural(n: u32, one: &str, many: &str) -> String {
    if n == 1 { one } else { many }.to_owned()
}

/// A decimal field (`DecimalField(max_digits, decimal_places, min_value, max_value)`); None when blank.
fn decimal(
    body: &Value,
    key: &str,
    max_digits: u32,
    places: u32,
    min: i64,
    max: i64,
) -> Result<Option<Decimal>, Vec<String>> {
    let Some(v) = field(body, key) else {
        return Ok(None);
    };
    let s = stringify(v);
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let n = Decimal::from_str(s)
        .or_else(|_| Decimal::from_scientific(s))
        .map_err(|_| vec!["Enter a number.".to_owned()])?;
    let mut errors = Vec::new();
    if n > Decimal::from(max) {
        errors.push(format!("Ensure this value is less than or equal to {max}."));
    }
    if n < Decimal::from(min) {
        errors.push(format!(
            "Ensure this value is greater than or equal to {min}."
        ));
    }
    let len = n.mantissa().unsigned_abs().to_string().len() as u32;
    let decimals = n.scale();
    let digits = if decimals > 0 { len.max(decimals) } else { len };
    let whole = digits - decimals;
    if digits > max_digits {
        errors.push(format!(
            "Ensure that there are no more than {max_digits} {} in total.",
            plural(max_digits, "digit", "digits")
        ));
    } else if decimals > places {
        errors.push(format!(
            "Ensure that there are no more than {places} {}.",
            plural(places, "decimal place", "decimal places")
        ));
    } else if whole > max_digits - places {
        let n = max_digits - places;
        errors.push(format!(
            "Ensure that there are no more than {n} {} before the decimal point.",
            plural(n, "digit", "digits")
        ));
    }
    if errors.is_empty() {
        Ok(Some(n))
    } else {
        Err(errors)
    }
}

/// A decimal with two places as hundredths.
fn hundredths(d: Decimal) -> i64 {
    (d * Decimal::from(100)).round().to_i64().unwrap_or(0)
}

/// A two-place decimal field as hundredths (0 when blank); None with its messages recorded.
fn money_field(
    errors: &mut FieldErrors,
    body: &Value,
    key: &str,
    max_digits: u32,
    min: i64,
    max: i64,
) -> Option<i64> {
    match decimal(body, key, max_digits, 2, min, max) {
        Ok(d) => Some(d.map_or(0, hundredths)),
        Err(messages) => {
            for m in messages {
                fail(errors, key, m);
            }
            None
        }
    }
}

/// A whole number between `min` and `max`; None when blank.
fn bounded_integer(body: &Value, key: &str, min: i64, max: i64) -> Result<Option<i64>, String> {
    let Some(v) = field(body, key) else {
        return Ok(None);
    };
    let s = stringify(v);
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let s = match s.split_once('.') {
        Some((int, frac)) if frac.bytes().all(|b| b == b'0') => int,
        _ => s,
    };
    let n: i64 = s.parse().map_err(|_| "Enter a whole number.".to_string())?;
    if n < min {
        return Err(format!(
            "Ensure this value is greater than or equal to {min}."
        ));
    }
    if n > max {
        return Err(format!("Ensure this value is less than or equal to {max}."));
    }
    Ok(Some(n))
}

fn condition_error(index: usize, text: &str) -> String {
    format!("Condition {index}: {text}")
}

/// A condition amount as Python's `Decimal(str(v))`, finite and not negative.
fn amount(v: &Value) -> Option<Decimal> {
    let s = match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Bool(_) | Value::Null | Value::Array(_) | Value::Object(_) => return None,
        other => other.to_string(),
    };
    let n = Decimal::from_str(&s)
        .or_else(|_| Decimal::from_scientific(&s))
        .ok()?;
    (!n.is_sign_negative() || n.is_zero()).then_some(n)
}

/// The conditions of a rule, normalized: `[{field, op, value}]` with `value` a list of strings (in), a boolean
/// (eq), an amount as a string (gte/lte) or `[min, max]` (between).
pub fn clean_conditions(value: &Value) -> Result<Vec<Value>, String> {
    let list = match value {
        Value::Null => return Ok(Vec::new()),
        Value::String(s) if s.is_empty() => return Ok(Vec::new()),
        Value::Array(a) => a,
        _ => return Err("A list of {field, op, value}.".into()),
    };
    let mut cleaned = Vec::new();
    for (i, cond) in list.iter().enumerate() {
        let index = i + 1;
        let obj = match cond {
            Value::Object(o)
                if o.keys()
                    .all(|k| matches!(k.as_str(), "field" | "op" | "value")) =>
            {
                o
            }
            _ => {
                return Err(condition_error(
                    index,
                    "an object with field, op and value.",
                ))
            }
        };
        let name = obj.get("field").map(stringify).unwrap_or_default();
        let Some((_, ops)) = obj
            .get("field")
            .filter(|v| v.is_string())
            .and_then(|_| CONDITION_OPS.iter().find(|(f, _)| *f == name))
        else {
            let shown = obj.get("field").map_or("None".to_owned(), stringify);
            return Err(condition_error(index, &format!("unknown field '{shown}'.")));
        };
        let op = obj.get("op").and_then(Value::as_str).unwrap_or("");
        if !ops.contains(&op) {
            return Err(condition_error(
                index,
                &format!("{name} takes {}.", ops.join(", ")),
            ));
        }
        let raw = obj.get("value").cloned().unwrap_or(Value::Null);
        let value = match op {
            "in" => {
                let items = raw.as_array().filter(|a| {
                    !a.is_empty()
                        && a.iter()
                            .all(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
                });
                let Some(items) = items else {
                    return Err(condition_error(index, "a non-empty list of values."));
                };
                json!(items
                    .iter()
                    .map(|v| v.as_str().unwrap().trim())
                    .collect::<Vec<_>>())
            }
            "eq" => {
                if !raw.is_boolean() {
                    return Err(condition_error(index, "true or false."));
                }
                raw
            }
            _ => {
                let values: Vec<Value> = if op == "between" {
                    match raw.as_array().filter(|a| a.len() == 2) {
                        Some(a) => a.clone(),
                        None => return Err(condition_error(index, "[min, max].")),
                    }
                } else {
                    vec![raw]
                };
                let mut amounts = Vec::new();
                for v in &values {
                    match amount(v) {
                        Some(a) => amounts.push(a),
                        None => {
                            let shown = if v.is_null() {
                                "None".to_owned()
                            } else {
                                stringify(v)
                            };
                            return Err(condition_error(
                                index,
                                &format!("'{shown}' is not a number."),
                            ));
                        }
                    }
                }
                if op == "between" {
                    if amounts[0] > amounts[1] {
                        return Err(condition_error(index, "min is over max."));
                    }
                    json!(amounts.iter().map(Decimal::to_string).collect::<Vec<_>>())
                } else {
                    json!(amounts[0].to_string())
                }
            }
        };
        cleaned.push(json!({"field": name, "op": op, "value": value}));
    }
    Ok(cleaned)
}

/// The body with every field a client left out filled from `instance` (or the model's defaults).
fn merged(body: &Value, instance: Option<&StoredRule>) -> Value {
    let mut out: Map<String, Value> = body.as_object().cloned().unwrap_or_default();
    let current = match instance {
        Some(r) => json!({
            "name": r.values.name, "kind": r.values.kind.code(), "markets": r.values.markets.code(),
            "conditions": r.values.conditions, "reference": r.values.reference.code(),
            "adjust_pct": money::to_api(Some(r.values.adjust_pct)), "adjust_abs": money::to_api(Some(r.values.adjust_abs)),
            "round_to": r.values.round_to, "interval_days": r.values.interval_days.map_or(json!(""), |n| json!(n)),
            "enabled": r.values.enabled, "draft": r.values.draft,
        }),
        None => json!({
            "name": "", "kind": "price", "markets": "all", "conditions": [], "reference": "market",
            "adjust_pct": "0.00", "adjust_abs": "0.00", "round_to": "", "interval_days": "",
            "enabled": true, "draft": false,
        }),
    };
    for (k, v) in current.as_object().unwrap() {
        out.entry(k.clone()).or_insert_with(|| v.clone());
    }
    Value::Object(out)
}

/// Validates a rule body: `instance` is the saved rule it changes (`None`: a new one).
pub fn rule_form(body: &Value, instance: Option<&StoredRule>) -> Result<RuleForm, FieldErrors> {
    let body = &merged(body, instance);
    let mut errors = FieldErrors::new();

    let name = {
        let s = field(body, "name").map(stringify).unwrap_or_default();
        let s = s.trim().to_owned();
        let n = s.chars().count();
        if s.is_empty() {
            fail(&mut errors, "name", REQUIRED);
        } else if n > 100 {
            fail(
                &mut errors,
                "name",
                format!("Ensure this value has at most 100 characters (it has {n})."),
            );
        }
        s
    };
    let kind = keep(
        &mut errors,
        "kind",
        required_choice(body, "kind", RuleKind::from_code),
    );
    let markets = keep(
        &mut errors,
        "markets",
        required_choice(body, "markets", RuleMarkets::from_code),
    );
    let reference = keep(
        &mut errors,
        "reference",
        required_choice(body, "reference", RuleReference::from_code),
    );
    let round_to = keep(
        &mut errors,
        "round_to",
        match field(body, "round_to").map(stringify) {
            None => Ok(String::new()),
            Some(s) if s.is_empty() || ROUND_TO.contains(&s.as_str()) => Ok(s),
            Some(s) => Err(choice_error(&s)),
        },
    );
    let conditions = keep(&mut errors, "conditions", {
        match body.get("conditions") {
            Some(Value::String(s)) if !s.is_empty() => match serde_json::from_str::<Value>(s) {
                Ok(v) => clean_conditions(&v),
                Err(_) => Err("Enter a valid JSON.".into()),
            },
            Some(v) => clean_conditions(v),
            None => Ok(Vec::new()),
        }
    });
    let adjust_pct = money_field(&mut errors, body, "adjust_pct", 7, -99, 1000);
    let adjust_abs = money_field(&mut errors, body, "adjust_abs", 8, -100_000, 100_000);
    let interval = keep(
        &mut errors,
        "interval_days",
        bounded_integer(body, "interval_days", 1, 365),
    );
    let position = keep(
        &mut errors,
        "position",
        bounded_integer(body, "position", 1, i64::MAX),
    );

    let (mut reference, mut interval) = (reference, interval.flatten());
    if kind == Some(RuleKind::OverTime) {
        reference = Some(RuleReference::Current);
        if interval.is_none() {
            fail(
                &mut errors,
                "interval_days",
                "An over-time rule needs its interval in days.",
            );
        }
    } else {
        interval = None;
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(RuleForm {
        values: RuleValues {
            name,
            kind: kind.unwrap(),
            markets: markets.unwrap(),
            conditions: conditions.unwrap(),
            reference: reference.unwrap(),
            adjust_pct: adjust_pct.unwrap(),
            adjust_abs: adjust_abs.unwrap(),
            round_to: round_to.unwrap(),
            interval_days: interval,
            enabled: checkbox(body, "enabled"),
            draft: checkbox(body, "draft"),
        },
        position: position.flatten(),
    })
}

// ---- ad-hoc ----

/// A valid `AdhocForm`, the value in hundredths (hundredths of a percent, or cents).
#[derive(Debug, Clone)]
pub struct AdhocForm {
    pub mode: String,
    pub value: i64,
    pub unit: String,
    pub basis: String,
    pub markets: Vec<Market>,
    pub dry_run: bool,
}

pub fn adhoc_form(body: &Value) -> Result<AdhocForm, FieldErrors> {
    let mut errors = FieldErrors::new();
    let choice = |key: &str, allowed: &[&str], required: bool| -> Result<String, String> {
        let s = field(body, key).map(stringify).unwrap_or_default();
        if s.is_empty() {
            return if required {
                Err(REQUIRED.into())
            } else {
                Ok(String::new())
            };
        }
        if allowed.contains(&s.as_str()) {
            Ok(s)
        } else {
            Err(choice_error(&s))
        }
    };
    let mode = choice("mode", &["market_pct", "change", "set"], true);
    let unit = choice("unit", &["pct", "eur"], false);
    let basis = choice("basis", &["market", "current", "cost"], false);
    let value = match field(body, "value") {
        None => Err(vec![REQUIRED.to_owned()]),
        Some(_) => decimal(body, "value", 10, 2, -100_000, 100_000)
            .and_then(|d| d.ok_or_else(|| vec![REQUIRED.to_owned()])),
    };
    let markets: Result<Vec<Market>, String> = match body.get("markets") {
        None | Some(Value::Null) => Err(REQUIRED.into()),
        Some(Value::Array(a)) if a.is_empty() => Err(REQUIRED.into()),
        Some(Value::Array(a)) => {
            let mut out = Vec::new();
            let mut result = Ok(());
            for v in a {
                let s = stringify(v);
                match Market::from_code(&s) {
                    Some(m) => {
                        if !out.contains(&m) {
                            out.push(m);
                        }
                    }
                    None => {
                        result = Err(choice_error(&s));
                        break;
                    }
                }
            }
            result.map(|()| out)
        }
        Some(_) => Err("Enter a list of values.".into()),
    };
    let dry_run = checkbox(body, "dry_run");

    let mode = keep(&mut errors, "mode", mode);
    let unit = keep(&mut errors, "unit", unit);
    let basis = keep(&mut errors, "basis", basis);
    let markets = keep(&mut errors, "markets", markets);
    let value = match value {
        Ok(v) => Some(v),
        Err(messages) => {
            for m in messages {
                fail(&mut errors, "value", m);
            }
            None
        }
    };
    if let (Some(mode), Some(value)) = (&mode, value) {
        if mode == "set" && value <= Decimal::ZERO {
            fail(&mut errors, "value", "The price must be over 0.");
        } else if mode == "market_pct" && value <= Decimal::from(-100) {
            fail(&mut errors, "value", "Over -100%.");
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let default =
        |s: Option<String>, d: &str| s.filter(|s| !s.is_empty()).unwrap_or_else(|| d.to_owned());
    Ok(AdhocForm {
        mode: mode.unwrap(),
        value: hundredths(value.unwrap()),
        unit: default(unit, "pct"),
        basis: default(basis, "market"),
        markets: markets.unwrap(),
        dry_run,
    })
}

/// A `{field: [messages]}` map with one entry.
pub fn invalid(field: &str, message: &str) -> FieldErrors {
    HashMap::from([(field.to_owned(), vec![message.to_owned()])])
}
