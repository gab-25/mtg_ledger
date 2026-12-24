//! The listings: the sale page's list and stats, an item's listings and their form, bulk pause/resume/delete,
//! listing copies on the markets (from the collection) and clearing market prices.
//!
//! Rules of `ledger/api/sale.py`, `services.remove_listing`, `market_prices.clear` and `repricer.list_new_copies`
//! of CardLedger. A listing created here is priced by the repricing rules' quote, or has none (the sync then
//! prices it from the market).

use std::collections::HashMap;

use chrono::{Datelike, TimeZone, Utc};
use chrono_tz::Europe::Rome;
use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;
use serde_json::{json, Value};

use crate::collection::items::{
    fail, field, integer, keep, stringify, FieldErrors, ItemError, REQUIRED,
};
use crate::collection::query::{
    add_range, day, enum_values, like_contains, marks, param, range, rome_midnight, round_div,
    text, Where,
};
use crate::collection::timestamp;
use crate::domain::{Condition, Language, ListingStatus, Market};
use crate::money;
use crate::Result;

/// Statuses of a listing that is not sold nor removed yet and is priced by the rules: to publish, published, paused.
const PRICED: &str = "('to_publish','published','paused')";

// ---- markets ----

/// A market code, CardTrader when absent or blank; an unknown one is a field error of `market`.
pub fn parse_market(value: Option<&Value>) -> std::result::Result<Market, FieldErrors> {
    let raw = match value {
        None | Some(Value::Null) => String::new(),
        Some(v) => stringify(v),
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(Market::CardTrader);
    }
    Market::from_code(raw).ok_or_else(|| {
        let mut errors = FieldErrors::new();
        fail(&mut errors, "market", format!("Unknown market '{raw}'."));
        errors
    })
}

/// The markets of a multiple choice field (`list_on`, `markets`): absent, null, blank or empty is none; each one
/// must be a market; repeated ones count once.
pub fn markets_field(body: &Value, key: &str, errors: &mut FieldErrors) -> Vec<Market> {
    let mut out = Vec::new();
    match body.get(key) {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s.is_empty() => {}
        Some(Value::Array(a)) => {
            for v in a {
                let code = stringify(v);
                match Market::from_code(&code) {
                    Some(m) => {
                        if !out.contains(&m) {
                            out.push(m);
                        }
                    }
                    None => fail(
                        errors,
                        key,
                        format!(
                            "Select a valid choice. {code} is not one of the available choices."
                        ),
                    ),
                }
            }
        }
        Some(_) => fail(errors, key, "Enter a list of values."),
    }
    out
}

// ---- removing, listing copies ----

/// Deletes a listing; one still on its market (it has a market id and is not sold) is only flagged
/// `pending_delete`: the next sync deletes it there, then here.
pub fn remove_listing(conn: &Connection, id: i64) -> Result<()> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT market_listing_id, status FROM listing WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        Some((market_id, status)) if !market_id.is_empty() && status != "sold" => {
            conn.execute(
                "UPDATE listing SET pending_delete = 1, updated_at = ?2 WHERE id = ?1",
                params![id, timestamp()],
            )?;
        }
        Some(_) => {
            conn.execute("DELETE FROM listing WHERE id = ?1", [id])?;
        }
        None => {}
    }
    Ok(())
}

/// Forgets the market prices read for the listings of an item (its copy changed: they described the old one).
pub fn clear_market_prices(conn: &Connection, item_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE listing SET market_price_cents = NULL, market_offers = NULL, market_price_at = NULL \
         WHERE item_id = ?1",
        [item_id],
    )?;
    Ok(())
}

pub use crate::repricing::repricer::{quote, Quoted};

/// Creates or reopens the listing of an item on a market (to publish) at `price` (None: unpriced) for `quantity`
/// copies, or adds `quantity` to an active one (back to "to publish" unless paused; its price stays). Returns the
/// listing id and its old price (`None`: new, or not active).
pub fn put_on_sale(
    conn: &Connection,
    item_id: i64,
    item_quantity: i64,
    market: Market,
    price: Option<i64>,
    quantity: i64,
) -> Result<(i64, Option<i64>)> {
    let now = timestamp();
    let existing: Option<(i64, String, i64, Option<i64>, bool)> = conn
        .query_row(
            "SELECT id, status, quantity, price_cents, pending_delete FROM listing WHERE item_id = ?1 AND market = ?2",
            params![item_id, market.code()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((id, status, have, old_price, removed)) = existing else {
        conn.execute(
            "INSERT INTO listing(item_id, market, quantity, price_cents, status, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 'to_publish', ?5)",
            params![item_id, market.code(), quantity, price, now],
        )?;
        return Ok((conn.last_insert_rowid(), None));
    };
    let old = (status != "sold" && !removed)
        .then_some(old_price)
        .flatten();
    let (price, quantity) = if status == "sold" {
        // sold out on the market: a new listing there
        conn.execute(
            "UPDATE listing SET market_listing_id = '', sold_at = NULL, listed_at = NULL, last_step_at = NULL \
             WHERE id = ?1",
            [id],
        )?;
        (price, quantity)
    } else if removed {
        // removed but still on the market: updated there instead (its price stays if none)
        (price.or(old_price), quantity)
    } else {
        let quantity = (have + quantity).min(item_quantity);
        if status == "paused" {
            conn.execute(
                "UPDATE listing SET quantity = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, quantity, now],
            )?;
            return Ok((id, old));
        }
        (old_price, quantity)
    };
    conn.execute(
        "UPDATE listing SET price_cents = ?2, quantity = ?3, status = 'to_publish', pending_delete = 0, \
         error_message = '', updated_at = ?4 WHERE id = ?1",
        params![id, price, quantity, now],
    )?;
    Ok((id, old))
}

/// Lists the copies just added to an item on `markets` at the quoted price, or unpriced when no rule sets one.
/// Returns the markets listed at a price ("Cardmarket at €4.50") and the names of those listed without one.
pub fn list_new_copies(
    conn: &Connection,
    item_id: i64,
    markets: &[Market],
    copies: i64,
) -> Result<(Vec<String>, Vec<String>)> {
    let (item_quantity, printing, condition, language, foil, cost): (
        i64,
        String,
        String,
        String,
        bool,
        Option<i64>,
    ) = conn.query_row(
        "SELECT quantity, printing_id, condition, language, foil, cost_cents FROM collection_item WHERE id = ?1",
        [item_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    )?;
    let (mut listed, mut waiting) = (Vec::new(), Vec::new());
    for q in quote(conn, &printing, &condition, &language, foil, cost, markets)? {
        put_on_sale(conn, item_id, item_quantity, q.market, q.price, copies)?;
        match q.price {
            None => waiting.push(q.market.label().to_owned()),
            Some(cents) => listed.push(format!(
                "{} at €{}",
                q.market.label(),
                money::to_api(Some(cents)).unwrap_or_default()
            )),
        }
    }
    Ok((listed, waiting))
}

/// Puts items with copies in stock on `markets` as listings to publish, at the quoted price or unpriced; a market
/// where the item already has an active listing is left alone. Returns (items listed, of them with an unpriced one).
pub fn list_items(conn: &Connection, item_ids: &[i64], markets: &[Market]) -> Result<(i64, i64)> {
    let (mut listed, mut waiting) = (0, 0);
    let rules = crate::repricing::repricer::engine_rules(conn)?;
    let settings = crate::repricing::repricer::settings_of(conn)?;
    for &item_id in item_ids {
        let (quantity, printing, condition, language, foil, cost): (
            i64,
            String,
            String,
            String,
            bool,
            Option<i64>,
        ) = conn.query_row(
            "SELECT quantity, printing_id, condition, language, foil, cost_cents FROM collection_item \
             WHERE id = ?1",
            [item_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )?;
        if quantity < 1 {
            continue;
        }
        let mut free = Vec::new();
        for &m in markets {
            let active: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM listing WHERE item_id = ?1 AND market = ?2 AND status != 'sold' \
                 AND pending_delete = 0)",
                params![item_id, m.code()],
                |r| r.get(0),
            )?;
            if !active {
                free.push(m);
            }
        }
        if free.is_empty() {
            continue;
        }
        let quotes = crate::repricing::repricer::quote_with(
            conn, &rules, &settings, &printing, &condition, &language, foil, cost, &free,
        )?;
        for q in &quotes {
            put_on_sale(conn, item_id, quantity, q.market, q.price, quantity)?;
        }
        listed += 1;
        waiting += i64::from(quotes.iter().any(|q| q.price.is_none()));
    }
    Ok((listed, waiting))
}

// ---- the list ----

/// Every visible listing (not removed) with its item, printing and gap from the market price.
fn listings_sql() -> String {
    let gap = round_div(
        "(l.price_cents - l.market_price_cents) * 1000",
        "l.market_price_cents",
    );
    format!(
        "SELECT l.id AS id, l.item_id AS item_id, l.market AS market, l.quantity AS quantity, \
           l.price_cents AS price, l.market_price_cents AS market_price, l.market_offers AS market_offers, \
           l.market_price_at AS market_price_at, l.market_issue AS market_issue, \
           l.market_issue_candidates AS market_issue_candidates, l.market_issue_at AS market_issue_at, \
           l.status AS status, l.error_message AS error_message, l.listed_at AS listed_at, l.sold_at AS sold_at, \
           p.name AS name, p.expansion_code AS set_code, ci.condition AS condition, ci.language AS language, \
           ci.foil AS foil, \
           CASE WHEN l.price_cents IS NOT NULL AND l.market_price_cents > 0 THEN {gap} END AS vs_market \
         FROM listing l JOIN collection_item ci ON ci.id = l.item_id JOIN printing p ON p.id = ci.printing_id \
         WHERE l.pending_delete = 0"
    )
}

fn filters(params: &HashMap<String, String>) -> Where {
    let mut w = Where::default();
    let q = param(params, "q");
    if !q.is_empty() {
        w.add(
            "t.name LIKE ? ESCAPE '\\' OR lower(t.set_code) = lower(?)",
            [text(&like_contains(q)), text(q)],
        );
    }
    let sets = enum_values(params, "set", |_| true);
    if !sets.is_empty() {
        w.add(
            format!("lower(t.set_code) IN ({})", marks(sets.len())),
            sets.iter().map(|s| text(&s.to_lowercase())),
        );
    }
    let enum_filter = |w: &mut Where, name: &str, column: &str, allowed: &dyn Fn(&str) -> bool| {
        let values = enum_values(params, name, allowed);
        if !values.is_empty() {
            w.add(
                format!("t.{column} IN ({})", marks(values.len())),
                values.iter().map(|v| text(v)),
            );
        }
    };
    enum_filter(&mut w, "cond", "condition", &|v| {
        Condition::from_code(v).is_some()
    });
    enum_filter(&mut w, "lang", "language", &|v| {
        Language::from_code(v).is_some()
    });
    enum_filter(&mut w, "market", "market", &|v| {
        Market::from_code(v).is_some()
    });
    enum_filter(&mut w, "status", "status", &|v| {
        ListingStatus::from_code(v).is_some()
    });
    let foil = enum_values(params, "foil", |v| v == "1" || v == "0");
    if !foil.is_empty() {
        w.add(
            format!("t.foil IN ({})", marks(foil.len())),
            foil.iter().map(|v| Sql::Integer(v.parse().unwrap())),
        );
    }
    add_range(&mut w, "t.quantity", range(params, "qty", 1));
    add_range(&mut w, "t.price", range(params, "price", 100));
    add_range(&mut w, "t.market_price", range(params, "market_price", 100));
    add_range(&mut w, "t.vs_market", range(params, "vs_market", 10));
    if let Some(from) = day(params, "listed_from").and_then(|d| rome_midnight(d, 0)) {
        w.add("datetime(t.listed_at) >= ?", [Sql::Text(from)]);
    }
    if let Some(to) = day(params, "listed_to").and_then(|d| rome_midnight(d, 1)) {
        w.add("datetime(t.listed_at) < ?", [Sql::Text(to)]);
    }
    w
}

/// SQL order of the validated `ordering`; by name, then market when absent or unknown.
fn order_sql(params: &HashMap<String, String>) -> String {
    let ordering = param(params, "ordering");
    let (descending, name) = match ordering.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, ordering),
    };
    let expr = match name {
        "name" => "t.name COLLATE NOCASE",
        "market" => "t.market",
        "qty" => "t.quantity",
        "price" => "t.price",
        "market_price" => "t.market_price",
        "vs_market" => "t.vs_market",
        "listed" => "t.listed_at",
        "status" => "t.status",
        _ => return "t.name COLLATE NOCASE, t.market, t.id".to_owned(),
    };
    format!(
        "{expr} {} NULLS LAST, t.id",
        if descending { "DESC" } else { "ASC" }
    )
}

/// A SUM of cents that may overflow i64: summed as REAL, saturating.
fn cents(v: Option<f64>) -> i64 {
    v.map_or(0, |f| f.round() as i64)
}

/// The sale stats of the listings of a market (every market when None).
fn stats(conn: &Connection, market: Option<Market>) -> Result<Value> {
    let month_start = {
        let now = Utc::now().with_timezone(&Rome);
        Rome.with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
            .earliest()
            .map_or_else(|| now.with_timezone(&Utc), |d| d.with_timezone(&Utc))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    };
    let sql = format!(
        "SELECT COALESCE(SUM(t.status != 'sold'), 0), \
           SUM(CASE WHEN t.status != 'sold' AND t.price IS NOT NULL THEN CAST(t.price AS REAL) * t.quantity END), \
           COALESCE(SUM(t.status = 'sold' AND t.sold_at IS NOT NULL AND datetime(t.sold_at) >= ?1), 0), \
           COALESCE(SUM(t.status = 'to_publish'), 0), COALESCE(SUM(t.status = 'paused'), 0), \
           COALESCE(SUM(t.status = 'error'), 0), \
           COALESCE(SUM(t.status IN {PRICED} AND t.market_price > t.price), 0) \
         FROM ({}) t WHERE (?2 IS NULL OR t.market = ?2)",
        listings_sql()
    );
    let m = market.map(|m| m.code());
    let (active, value, sold_month, to_publish, paused, error, below): (
        i64,
        Option<f64>,
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = conn.query_row(&sql, params![month_start, m], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
        ))
    })?;
    Ok(json!({
        "active": active,
        "value": money::to_api(Some(cents(value))),
        "sold_month": sold_month,
        "to_publish": to_publish,
        "paused": paused,
        "error": error,
        "below_market": below,
    }))
}

fn issue(candidates: &str, text: &str, at: Option<String>) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    let candidates: Value = serde_json::from_str(candidates).unwrap_or_else(|_| json!([]));
    json!({"text": text, "candidates": candidates, "at": at})
}

fn badge(status: &str) -> Value {
    let tone = match status {
        "published" => "live",
        "to_publish" => "pending",
        "error" => "danger",
        _ => "neutral",
    };
    let label = ListingStatus::from_code(status).map_or("", |s| s.label());
    json!({"label": label, "tone": tone})
}

/// `GET /api/listings/`: the listings with the stats of every market and of each, filtered and ordered by the query.
pub fn list(conn: &Connection, params: &HashMap<String, String>) -> Result<Value> {
    let below_market = param(params, "below_market") == "1";
    let mut w = filters(params);
    if below_market {
        w.add(
            format!("t.status IN {PRICED} AND t.market_price > t.price"),
            [],
        );
    }
    let sql = format!(
        "SELECT t.* FROM ({}) t{} ORDER BY {}",
        listings_sql(),
        w.sql(None),
        order_sql(params)
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(w.params.iter()), |r| {
            let status: String = r.get("status")?;
            let price: Option<i64> = r.get("price")?;
            let market_price: Option<i64> = r.get("market_price")?;
            let vs_market: Option<i64> = r.get("vs_market")?;
            let issue_text: String = r.get("market_issue")?;
            let candidates: String = r.get("market_issue_candidates")?;
            Ok(json!({
                "id": r.get::<_, i64>("id")?,
                "item_id": r.get::<_, i64>("item_id")?,
                "name": r.get::<_, String>("name")?,
                "set_code": r.get::<_, String>("set_code")?.to_uppercase(),
                "condition": r.get::<_, String>("condition")?,
                "language": r.get::<_, String>("language")?,
                "foil": r.get::<_, i64>("foil")? != 0,
                "market": r.get::<_, String>("market")?,
                "quantity": r.get::<_, i64>("quantity")?,
                "price": money::to_api(price),
                "status": status,
                "error_message": r.get::<_, String>("error_message")?,
                "listed_at": r.get::<_, Option<String>>("listed_at")?,
                "badge": badge(&status),
                "market_price": money::to_api(market_price),
                "market_offers": r.get::<_, Option<i64>>("market_offers")?,
                "market_price_at": r.get::<_, Option<String>>("market_price_at")?,
                "market_issue": issue(&candidates, &issue_text, r.get("market_issue_at")?),
                "vs_market": vs_market.map(|t| money::percent(Decimal::new(t, 1), 1)),
            }))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let status = param(params, "status");
    let status = if ListingStatus::from_code(status).is_some() {
        status
    } else {
        ""
    };
    let market = param(params, "market");
    let market = if Market::from_code(market).is_some() {
        market
    } else {
        ""
    };
    let mut by_market = serde_json::Map::new();
    for m in Market::ALL {
        by_market.insert(m.code().into(), stats(conn, Some(*m))?);
    }
    Ok(json!({
        "stats": stats(conn, None)?,
        "by_market": by_market,
        "status": status,
        "below_market": below_market,
        "market": market,
        "results": rows,
    }))
}

// ---- one item's listings ----

/// The product of a printing on a market: its id (the catalog's, else the one the sync learned), where it comes
/// from and the link that opens it.
fn market_link(market: &str, catalog: Option<i64>, learned: Option<i64>) -> Value {
    let (id, source) = match (catalog, learned) {
        (Some(id), _) => (Some(id), Some("catalog")),
        (None, Some(id)) => (Some(id), Some("learned")),
        _ => (None, None),
    };
    let url = id.map(|id| {
        if market == "ct" {
            format!("https://www.cardtrader.com/en/cards/{id}")
        } else {
            format!("https://www.cardmarket.com/en/Magic/Products?idProduct={id}")
        }
    });
    json!({"product_id": id, "source": source, "url": url})
}

/// `GET /api/listings/{item_id}/`; None when there is no such item.
pub fn detail(conn: &Connection, item_id: i64) -> Result<Option<Value>> {
    type Item = (
        String,
        String,
        String,
        String,
        bool,
        i64,
        Option<i64>,
        Option<i64>,
    );
    let item: Option<Item> = conn
        .query_row(
            "SELECT p.name, p.expansion_code, ci.condition, ci.language, ci.foil, ci.quantity, \
             p.cm_product_id, p.ct_blueprint_id FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
             WHERE ci.id = ?1",
            [item_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .optional()?;
    let Some((name, set_code, condition, language, foil, quantity, cm_catalog, ct_catalog)) = item
    else {
        return Ok(None);
    };
    let (cm_learned, ct_learned): (Option<i64>, Option<i64>) = conn
        .query_row(
            "SELECT ml.cm_product_id, ml.ct_blueprint_id FROM market_link ml \
             JOIN collection_item ci ON ci.printing_id = ml.printing_id WHERE ci.id = ?1",
            [item_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or((None, None));
    let mut stmt = conn.prepare(
        "SELECT market, quantity, price_cents, status, error_message, listed_at, market_listing_id, \
         market_price_cents, market_offers, market_price_at, market_issue, market_issue_candidates, market_issue_at \
         FROM listing WHERE item_id = ?1 AND pending_delete = 0 ORDER BY market",
    )?;
    let mut ct = None;
    let rows = stmt
        .query_map([item_id], |r| {
            let market: String = r.get(0)?;
            let (qty, price, status): (i64, Option<i64>, String) =
                (r.get(1)?, r.get(2)?, r.get(3)?);
            if market == "ct" {
                ct = Some((qty, price, status.clone()));
            }
            let (catalog, learned) = if market == "ct" {
                (ct_catalog, ct_learned)
            } else {
                (cm_catalog, cm_learned)
            };
            let issue_text: String = r.get(10)?;
            let candidates: String = r.get(11)?;
            Ok(json!({
                "market_link": market_link(&market, catalog, learned),
                "market": market,
                "quantity": qty,
                "price": money::to_api(price),
                "status": status,
                "error_message": r.get::<_, String>(4)?,
                "listed_at": r.get::<_, Option<String>>(5)?,
                "market_listing_id": r.get::<_, String>(6)?,
                "market_price": money::to_api(r.get(7)?),
                "market_offers": r.get::<_, Option<i64>>(8)?,
                "market_price_at": r.get::<_, Option<String>>(9)?,
                "market_issue": issue(&candidates, &issue_text, r.get(12)?),
            }))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    // the CardTrader listing, or a new one's defaults
    let listing = match ct {
        Some((qty, price, status)) => {
            json!({"exists": true, "quantity": qty, "price": money::to_api(price), "status": status})
        }
        None => json!({"exists": false, "quantity": 1, "price": null, "status": "to_publish"}),
    };
    Ok(Some(json!({
        "game": "mtg",
        "item": {
            "id": item_id, "name": name, "set_code": set_code.to_uppercase(), "condition": condition,
            "language": language, "foil": foil, "quantity": quantity,
        },
        "listing": listing,
        "listings": rows,
    })))
}

/// `PUT /api/listings/{item_id}/`: creates or changes the listing of an item on a market. Returns the item's name.
pub fn save(
    conn: &mut Connection,
    item_id: i64,
    body: &Value,
) -> std::result::Result<String, ItemError> {
    let tx = conn.transaction()?;
    let item: Option<(String, i64)> = tx
        .query_row(
            "SELECT p.name, ci.quantity FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
             WHERE ci.id = ?1",
            [item_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((name, owned)) = item else {
        return Err(ItemError::NotFound);
    };
    let market = parse_market(body.get("market")).map_err(ItemError::Invalid)?;
    // (id, status, quantity, price, market id, removed)
    type Existing = (i64, String, i64, Option<i64>, String, bool);
    let existing: Option<Existing> = tx
        .query_row(
            "SELECT id, status, quantity, price_cents, market_listing_id, pending_delete FROM listing \
             WHERE item_id = ?1 AND market = ?2",
            params![item_id, market.code()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;

    // the form: quantity, price and status
    let mut errors = FieldErrors::new();
    let mut quantity = keep(&mut errors, "quantity", integer(body, "quantity", 0)).flatten();
    if quantity.is_none() && !errors.contains_key("quantity") {
        fail(&mut errors, "quantity", REQUIRED);
    }
    if let Some(q) = quantity {
        if q > owned {
            let copies = if owned == 1 { "copy" } else { "copies" };
            fail(
                &mut errors,
                "quantity",
                format!("You only own {owned} {copies}."),
            );
            quantity = None;
        } else if q < 1 {
            fail(&mut errors, "quantity", "List at least one copy.");
            quantity = None;
        }
    }
    let price = match field(body, "price").map(stringify) {
        Some(s) if !s.trim().is_empty() => keep(&mut errors, "price", money::parse(&s)).map(Some),
        _ => Some(None),
    };
    if let (Some(None), Some((_, _, _, _, market_id, _))) = (&price, &existing) {
        if !market_id.is_empty() {
            fail(
                &mut errors,
                "price",
                "A listing on its market needs a price.",
            );
        }
    }
    let status = match field(body, "status").map(stringify) {
        Some(s) if !s.is_empty() => keep(
            &mut errors,
            "status",
            ListingStatus::from_code(&s).ok_or_else(|| {
                format!("Select a valid choice. {s} is not one of the available choices.")
            }),
        ),
        _ => {
            fail(&mut errors, "status", REQUIRED);
            None
        }
    };
    let (Some(quantity), Some(price), Some(status)) = (quantity, price, status) else {
        return Err(ItemError::Invalid(errors));
    };
    if !errors.is_empty() {
        return Err(ItemError::Invalid(errors));
    }

    // what the listing was: the stored one, or a new one's defaults
    let (old_status, old_quantity, old_price, removed) = match &existing {
        Some((_, s, q, p, _, removed)) => (s.as_str(), *q, *p, *removed),
        None => ("to_publish", 1, None, false),
    };
    let mut changed = Vec::new();
    if quantity != old_quantity {
        changed.push("quantity");
    }
    if price != old_price {
        changed.push("price");
    }
    if status.code() != old_status {
        changed.push("status");
    }
    let sold_now = status == ListingStatus::Sold && old_status != "sold";
    let mut new_status = status;
    if !sold_now
        && existing.is_some()
        && status == ListingStatus::Published
        && ((!changed.contains(&"status") && !changed.is_empty()) || removed)
    {
        // edited locally (or put back after a removal): the market needs the new values
        new_status = ListingStatus::ToPublish;
    }
    let now = timestamp();
    let sold_at = sold_now.then(|| now.clone());
    match existing {
        Some((id, ..)) => {
            tx.execute(
                "UPDATE listing SET quantity = ?2, price_cents = ?3, status = ?4, pending_delete = 0, \
                 sold_at = COALESCE(?5, sold_at), \
                 error_message = CASE WHEN ?4 = 'error' THEN error_message ELSE '' END, updated_at = ?6 \
                 WHERE id = ?1",
                params![id, quantity, price, new_status.code(), sold_at, now],
            )?;
        }
        None => {
            tx.execute(
                "INSERT INTO listing(item_id, market, quantity, price_cents, status, sold_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![item_id, market.code(), quantity, price, new_status.code(), sold_at, now],
            )?;
        }
    }
    tx.commit()?;
    Ok(name)
}

/// `DELETE /api/listings/{item_id}/?market=`: removes the listing of an item on a market. False: there is none
/// (or no such item).
pub fn delete(conn: &mut Connection, item_id: i64, market: Market) -> Result<bool> {
    let tx = conn.transaction()?;
    let id: Option<i64> = tx
        .query_row(
            "SELECT id FROM listing WHERE item_id = ?1 AND market = ?2 AND pending_delete = 0",
            params![item_id, market.code()],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = id {
        remove_listing(&tx, id)?;
    }
    tx.commit()?;
    Ok(id.is_some())
}

// ---- bulk ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BulkAction {
    Pause,
    Resume,
    Delete,
}

#[derive(Debug)]
pub struct BulkForm {
    pub ids: Vec<i64>,
    pub market: Option<Market>,
    pub action: BulkAction,
}

impl BulkForm {
    pub fn from_json(body: &Value) -> std::result::Result<BulkForm, FieldErrors> {
        let mut errors = FieldErrors::new();
        let ids: Option<Vec<i64>> = body
            .get("ids")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
            .and_then(|a| a.iter().map(Value::as_i64).collect());
        let Some(ids) = ids else {
            fail(&mut errors, "ids", "A non-empty list of item ids.");
            return Err(errors);
        };
        let action = match body.get("action").and_then(Value::as_str) {
            Some("pause") => BulkAction::Pause,
            Some("resume") => BulkAction::Resume,
            Some("delete") => BulkAction::Delete,
            _ => {
                fail(&mut errors, "action", "One of pause, resume, delete.");
                return Err(errors);
            }
        };
        let market = match body.get("market") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(v) => Some(parse_market(Some(v))?),
        };
        Ok(BulkForm {
            ids,
            market,
            action,
        })
    }
}

/// Pauses, resumes or removes the listings of the items among `ids` (on one market, or every market); how many.
pub fn bulk(conn: &mut Connection, form: &BulkForm) -> Result<i64> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS listing_bulk_ids(id INTEGER PRIMARY KEY); DELETE FROM listing_bulk_ids;",
    )?;
    {
        let mut ins = tx.prepare("INSERT OR IGNORE INTO listing_bulk_ids(id) VALUES (?1)")?;
        for id in &form.ids {
            ins.execute([id])?;
        }
    }
    let market = form.market.map(|m| m.code());
    let scope = "item_id IN (SELECT id FROM listing_bulk_ids) AND pending_delete = 0 \
                 AND (?1 IS NULL OR market = ?1)";
    let now = timestamp();
    let n = match form.action {
        BulkAction::Pause => tx.execute(
            &format!(
                "UPDATE listing SET status = 'paused', error_message = '', updated_at = ?2 WHERE {scope} \
                 AND status IN ('published','to_publish','error')"
            ),
            params![market, now],
        )?,
        BulkAction::Resume => tx.execute(
            &format!(
                "UPDATE listing SET status = 'to_publish', updated_at = ?2 WHERE {scope} AND status = 'paused'"
            ),
            params![market, now],
        )?,
        BulkAction::Delete => {
            let ids: Vec<i64> = tx
                .prepare(&format!("SELECT id FROM listing WHERE {scope}"))?
                .query_map([market], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?;
            for id in &ids {
                remove_listing(&tx, *id)?;
            }
            ids.len()
        }
    };
    tx.execute("DELETE FROM listing_bulk_ids", [])?;
    tx.commit()?;
    Ok(n as i64)
}
