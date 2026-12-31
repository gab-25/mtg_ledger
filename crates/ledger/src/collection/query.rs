//! Reading the collection: the list with its filters, views and stats (`GET /api/collection/`) and one item's row.
//!
//! Derived values (market price, listing price, gap from the market, margin, rank) are computed in SQL from the
//! `listing` table; money stays in cents until it is written out, percentages are rounded half away from zero in
//! integer arithmetic so that filters and sorting see what the table shows.

use std::collections::HashMap;
use std::str::FromStr;

use chrono::{Datelike, Days, Duration, NaiveDate, TimeZone, Utc};
use chrono_tz::Europe::Rome;
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde_json::{json, Map, Value};

use crate::api::catalog::printing_rows;
use crate::domain::{Condition, Language};
use crate::money;
use crate::search::{page_of, PAGE_SIZE};
use crate::Result;

/// Days after which a copy still in stock counts as stale.
pub const STALE_DAYS: i64 = 90;
/// Market price (cents) under which an item is bulk.
pub const BULK_UNDER_CENTS: i64 = 50;
pub const VIEWS: [&str; 5] = ["all", "below_market", "not_listed", "stale", "bulk"];
const VIEW_ALIASES: [(&str, &str); 1] = [("below_trend", "below_market")];

/// Listings that are active: to publish, published or paused, not removed.
pub(crate) const ACTIVE: &str =
    "l.status IN ('to_publish','published','paused') AND l.pending_delete = 0";
/// Listings that are not sold nor removed (an error one counts).
const NOT_SOLD: &str = "l.status != 'sold' AND l.pending_delete = 0";

/// `n` / `d` rounded half away from zero, `n` and `d` being SQL expressions with `d` > 0.
pub(crate) fn round_div(n: &str, d: &str) -> String {
    format!(
        "(CASE WHEN ({n}) >= 0 THEN (2 * ({n}) + ({d})) / (2 * ({d})) \
         ELSE -((2 * -({n}) + ({d})) / (2 * ({d}))) END)"
    )
}

/// Every item with its printing and the values derived from its listings.
pub(crate) fn items_sql() -> String {
    let stale_before = (Utc::now() - Duration::days(STALE_DAYS))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    let gap = round_div(
        "(l.price_cents - l.market_price_cents) * 1000",
        "l.market_price_cents",
    );
    let margin = round_div("(b.listing_price - b.cost_cents) * 100", "b.cost_cents");
    format!(
        "SELECT b.*, \
           CASE WHEN b.cost_cents > 0 AND b.listing_price IS NOT NULL THEN {margin} END AS margin, \
           CASE WHEN b.has_listing = 0 THEN 0 \
                WHEN EXISTS(SELECT 1 FROM listing l WHERE l.item_id = b.id AND {NOT_SOLD} \
                            AND l.status = 'to_publish') THEN 1 \
                WHEN b.has_below = 1 THEN 2 ELSE 3 END AS listing_rank \
         FROM (SELECT ci.id AS id, ci.printing_id AS printing_id, ci.condition AS condition, \
           ci.language AS language, ci.foil AS foil, ci.quantity AS quantity, ci.cost_cents AS cost_cents, \
           ci.location AS location, ci.created_at AS created_at, pl.code AS lot_code, p.name AS name, \
           p.expansion_code AS set_code, p.kind AS kind, p.category AS category, \
           (SELECT MIN(l.market_price_cents) FROM listing l WHERE l.item_id = ci.id \
              AND l.market_price_cents IS NOT NULL AND {ACTIVE}) AS market_price, \
           EXISTS(SELECT 1 FROM listing l WHERE l.item_id = ci.id AND {NOT_SOLD}) AS has_listing, \
           EXISTS(SELECT 1 FROM listing l WHERE l.item_id = ci.id AND {ACTIVE} \
              AND l.market_price_cents > l.price_cents) AS has_below, \
           (SELECT MIN(l.price_cents) FROM listing l WHERE l.item_id = ci.id AND {NOT_SOLD}) AS listing_price, \
           (SELECT MIN({gap}) FROM listing l WHERE l.item_id = ci.id AND {ACTIVE} \
              AND l.price_cents IS NOT NULL AND l.market_price_cents > 0) AS vs_market, \
           (datetime(ci.created_at) < '{stale_before}' AND ci.quantity > 0) AS stale \
         FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
         LEFT JOIN purchase_lot pl ON pl.id = ci.lot_id) b"
    )
}

#[derive(Default)]
pub(crate) struct Where {
    pub(crate) clauses: Vec<String>,
    pub(crate) params: Vec<Sql>,
}

impl Where {
    pub(crate) fn add(&mut self, clause: impl Into<String>, params: impl IntoIterator<Item = Sql>) {
        self.clauses.push(clause.into());
        self.params.extend(params);
    }

    pub(crate) fn sql(&self, extra: Option<&str>) -> String {
        let all: Vec<String> = self
            .clauses
            .iter()
            .map(String::as_str)
            .chain(extra)
            .map(|c| format!("({c})"))
            .collect();
        if all.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", all.join(" AND "))
        }
    }
}

pub(crate) fn text(s: &str) -> Sql {
    Sql::Text(s.to_owned())
}

pub(crate) fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

// ---- parameters (an unreadable value is ignored, never an error) ----

pub(crate) fn param<'a>(params: &'a HashMap<String, String>, name: &str) -> &'a str {
    params.get(name).map(|v| v.trim()).unwrap_or("")
}

/// The comma-separated values of an enum parameter, kept when `allowed` accepts them.
pub(crate) fn enum_values(
    params: &HashMap<String, String>,
    name: &str,
    allowed: impl Fn(&str) -> bool,
) -> Vec<String> {
    param(params, name)
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty() && allowed(v))
        .map(str::to_owned)
        .collect()
}

/// A finite decimal that the database can hold (as Django's `_decimal`: 1e-15 <= |x| < 1e16, or zero).
pub(crate) fn decimal(value: &str) -> Option<Decimal> {
    let value = value.trim();
    let n = Decimal::from_str(value)
        .or_else(|_| Decimal::from_scientific(value))
        .ok()?;
    let abs = n.abs();
    let fits = n.is_zero()
        || (abs < Decimal::from(10_000_000_000_000_000i64) && abs >= Decimal::new(1, 15));
    fits.then_some(n)
}

/// The inclusive bounds of `<base>_min`/`<base>_max` over values stored in 1/`scale` units, as integers.
pub(crate) fn range(
    params: &HashMap<String, String>,
    base: &str,
    scale: i64,
) -> (Option<i64>, Option<i64>) {
    let bound = |suffix: &str, up: bool| {
        let n = decimal(param(params, &format!("{base}_{suffix}")))? * Decimal::from(scale);
        if up { n.ceil() } else { n.floor() }.to_i64()
    };
    (bound("min", true), bound("max", false))
}

pub(crate) fn add_range(w: &mut Where, column: &str, bounds: (Option<i64>, Option<i64>)) {
    if let Some(low) = bounds.0 {
        w.add(format!("{column} >= ?"), [Sql::Integer(low)]);
    }
    if let Some(high) = bounds.1 {
        w.add(format!("{column} <= ?"), [Sql::Integer(high)]);
    }
}

/// Midnight in Rome of `day` (+ `plus` days) in UTC, as SQLite's `datetime()` writes it; None when out of range.
pub(crate) fn rome_midnight(day: NaiveDate, plus: u64) -> Option<String> {
    let local = day
        .checked_add_days(Days::new(plus))?
        .and_hms_opt(0, 0, 0)?;
    let utc = Rome
        .from_local_datetime(&local)
        .earliest()?
        .with_timezone(&Utc);
    (1..=9999)
        .contains(&utc.year())
        .then(|| utc.format("%Y-%m-%d %H:%M:%S").to_string())
}

pub(crate) fn day(params: &HashMap<String, String>, name: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(param(params, name), "%Y-%m-%d").ok()
}

pub(crate) fn like_contains(term: &str) -> String {
    let escaped = term
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// The column filters, `kind` and `category`.
fn filters(params: &HashMap<String, String>) -> Where {
    let mut w = Where::default();
    let kind = param(params, "kind");
    if crate::search::KINDS.contains(&kind) {
        w.add("t.kind = ?", [text(kind)]);
    }
    let category = param(params, "category");
    if !category.is_empty() {
        w.add("t.category = ?", [text(category)]);
    }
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
    let conditions = enum_values(params, "cond", |v| Condition::from_code(v).is_some());
    if !conditions.is_empty() {
        w.add(
            format!("t.condition IN ({})", marks(conditions.len())),
            conditions.iter().map(|v| text(v)),
        );
    }
    let languages = enum_values(params, "lang", |v| Language::from_code(v).is_some());
    if !languages.is_empty() {
        w.add(
            format!("t.language IN ({})", marks(languages.len())),
            languages.iter().map(|v| text(v)),
        );
    }
    let foil = enum_values(params, "foil", |v| v == "1" || v == "0");
    if !foil.is_empty() {
        w.add(
            format!("t.foil IN ({})", marks(foil.len())),
            foil.iter().map(|v| Sql::Integer(v.parse().unwrap())),
        );
    }
    let locations = enum_values(params, "location", |_| true);
    if !locations.is_empty() {
        w.add(
            format!("t.location IN ({})", marks(locations.len())),
            locations.iter().map(|v| text(v)),
        );
    }
    let lots = enum_values(params, "lot", |_| true);
    if !lots.is_empty() {
        w.add(
            format!("lower(t.lot_code) IN ({})", marks(lots.len())),
            lots.iter().map(|v| text(&v.to_lowercase())),
        );
    }
    add_range(&mut w, "t.quantity", range(params, "qty", 1));
    add_range(&mut w, "t.cost_cents", range(params, "cost", 100));
    add_range(&mut w, "t.market_price", range(params, "market", 100));
    add_range(&mut w, "t.listing_price", range(params, "price", 100));
    add_range(&mut w, "t.vs_market", range(params, "vs_market", 10));
    add_range(&mut w, "t.margin", range(params, "margin", 1));
    if let Some(from) = day(params, "added_from").and_then(|d| rome_midnight(d, 0)) {
        w.add("datetime(t.created_at) >= ?", [Sql::Text(from)]);
    }
    if let Some(to) = day(params, "added_to").and_then(|d| rome_midnight(d, 1)) {
        w.add("datetime(t.created_at) < ?", [Sql::Text(to)]);
    }
    w
}

/// The parameters that filter a column, whether or not their value is readable.
const COLUMN_PARAMS: [&str; 21] = [
    "q",
    "set",
    "cond",
    "lang",
    "foil",
    "location",
    "lot",
    "qty_min",
    "qty_max",
    "cost_min",
    "cost_max",
    "market_min",
    "market_max",
    "price_min",
    "price_max",
    "vs_market_min",
    "vs_market_max",
    "margin_min",
    "margin_max",
    "added_from",
    "added_to",
];

/// SQL order of the validated `ordering` (`-` before the name for descending); the default when absent or unknown.
fn order_sql(params: &HashMap<String, String>) -> String {
    let ordering = param(params, "ordering");
    let (descending, name) = match ordering.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, ordering),
    };
    let expr = match name {
        "name" => "t.name COLLATE NOCASE",
        "cond" => {
            return order_by(&cond_grade(), descending);
        }
        "lang" => "t.language",
        "location" => "NULLIF(t.location, '') COLLATE NOCASE",
        "lot" => "t.lot_code",
        "qty" => "t.quantity",
        "cost" => "t.cost_cents",
        "market" => "t.market_price",
        "price" => "t.listing_price",
        "vs_market" => "t.vs_market",
        "margin" => "t.margin",
        "listing" => "t.listing_rank",
        "added" => "t.created_at",
        _ => return "t.name COLLATE NOCASE, t.set_code, t.id".to_owned(),
    };
    order_by(expr, descending)
}

fn order_by(expr: &str, descending: bool) -> String {
    format!(
        "{expr} {} NULLS LAST, t.id",
        if descending { "DESC" } else { "ASC" }
    )
}

fn cond_grade() -> String {
    let whens: Vec<String> = Condition::ALL
        .iter()
        .map(|c| format!("WHEN '{}' THEN {}", c.code(), c.grade()))
        .collect();
    format!("(CASE t.condition {} END)", whens.join(" "))
}

fn view_clause(view: &str) -> Option<&'static str> {
    match view {
        "below_market" => Some("t.has_below = 1"),
        "not_listed" => Some("t.has_listing = 0"),
        "stale" => Some("t.stale = 1"),
        "bulk" => Some("t.market_price < 50"),
        _ => None,
    }
}

// ---- rows ----

struct Item {
    id: i64,
    printing_id: String,
    condition: String,
    language: String,
    foil: bool,
    quantity: i64,
    cost: Option<i64>,
    location: String,
    created_at: String,
    lot: Option<String>,
    market_price: Option<i64>,
    listing_price: Option<i64>,
    vs_market: Option<i64>,
    margin: Option<i64>,
}

struct ListingRow {
    market: String,
    status: String,
    price: Option<i64>,
    market_price: Option<i64>,
    offers: Option<i64>,
    price_at: Option<String>,
    pending_delete: bool,
}

fn read_item(r: &rusqlite::Row) -> rusqlite::Result<Item> {
    Ok(Item {
        id: r.get("id")?,
        printing_id: r.get("printing_id")?,
        condition: r.get("condition")?,
        language: r.get("language")?,
        foil: r.get::<_, i64>("foil")? != 0,
        quantity: r.get("quantity")?,
        cost: r.get("cost_cents")?,
        location: r.get("location")?,
        created_at: r.get("created_at")?,
        lot: r.get("lot_code")?,
        market_price: r.get("market_price")?,
        listing_price: r.get("listing_price")?,
        vs_market: r.get("vs_market")?,
        margin: r.get("margin")?,
    })
}

/// The listings of `ids`, by item, in market order.
fn listings_of(conn: &Connection, ids: &[i64]) -> Result<HashMap<i64, Vec<ListingRow>>> {
    let mut by_item: HashMap<i64, Vec<ListingRow>> = HashMap::new();
    if ids.is_empty() {
        return Ok(by_item);
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT item_id, market, status, price_cents, market_price_cents, market_offers, market_price_at, \
         pending_delete FROM listing WHERE item_id IN ({}) ORDER BY item_id, market",
        marks(ids.len())
    ))?;
    let rows = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            ListingRow {
                market: r.get(1)?,
                status: r.get(2)?,
                price: r.get(3)?,
                market_price: r.get(4)?,
                offers: r.get(5)?,
                price_at: r.get(6)?,
                pending_delete: r.get::<_, i64>(7)? != 0,
            },
        ))
    })?;
    for row in rows {
        let (item, listing) = row?;
        by_item.entry(item).or_default().push(listing);
    }
    Ok(by_item)
}

/// The badge of an item from its listings: in collection without an active listing, sync pending when one waits
/// to be published, else for sale.
fn badge(listings: &[ListingRow]) -> Value {
    let active: Vec<&ListingRow> = listings
        .iter()
        .filter(|l| l.status != "sold" && !l.pending_delete)
        .collect();
    if active.is_empty() {
        json!({"label": "In collection", "tone": "neutral"})
    } else if active.iter().any(|l| l.status == "to_publish") {
        json!({"label": "Sync pending", "tone": "pending"})
    } else {
        json!({"label": "For sale", "tone": "gold"})
    }
}

fn build_rows(conn: &Connection, items: Vec<Item>) -> Result<Vec<Value>> {
    let ids: Vec<i64> = items.iter().map(|i| i.id).collect();
    let mut listings = listings_of(conn, &ids)?;
    let mut printing_ids: Vec<String> = items.iter().map(|i| i.printing_id.clone()).collect();
    printing_ids.sort();
    printing_ids.dedup();
    let printings: HashMap<String, Value> = printing_rows(conn, &printing_ids)?
        .into_iter()
        .map(|p| (p["id"].as_str().unwrap_or_default().to_owned(), p))
        .collect();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let listings = listings.remove(&item.id).unwrap_or_default();
        let mut row: Map<String, Value> = match printings.get(&item.printing_id) {
            Some(Value::Object(p)) => p.clone(),
            _ => Map::new(),
        };
        for key in [
            "id",
            "year",
            "owned_qty",
            "sold_30d",
            "owned_locations",
            "price_eur",
            "price_eur_foil",
        ] {
            row.remove(key);
        }
        let set_code = row
            .get("expansion_code")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_uppercase();
        let condition_label = Condition::from_code(&item.condition).map_or("", |c| c.label());
        let active_listings: Vec<Value> = listings
            .iter()
            .filter(|l| l.status != "sold" && !l.pending_delete)
            .map(|l| json!({"market": l.market, "status": l.status, "price": money::to_api(l.price)}))
            .collect();
        let market: Vec<Value> = listings
            .iter()
            .filter(|l| {
                l.price_at.is_some()
                    && ["to_publish", "published", "paused"].contains(&l.status.as_str())
                    && !l.pending_delete
            })
            .map(|l| {
                json!({"market": l.market, "price": money::to_api(l.market_price),
                       "offers": l.offers, "at": l.price_at})
            })
            .collect();
        row.insert("id".into(), json!(item.id));
        row.insert("printing".into(), json!(item.printing_id));
        row.insert("set_code".into(), json!(set_code));
        row.insert("foil".into(), json!(item.foil));
        row.insert("condition".into(), json!(item.condition));
        row.insert("condition_label".into(), json!(condition_label));
        row.insert("language".into(), json!(item.language));
        row.insert("quantity".into(), json!(item.quantity));
        row.insert(
            "market_price".into(),
            json!(money::to_api(item.market_price)),
        );
        row.insert("badge".into(), badge(&listings));
        row.insert("market".into(), json!(market));
        row.insert("cost".into(), json!(money::to_api(item.cost)));
        row.insert("location".into(), json!(item.location));
        row.insert(
            "listing_price".into(),
            json!(money::to_api(item.listing_price)),
        );
        row.insert(
            "vs_market".into(),
            json!(item
                .vs_market
                .map(|t| money::percent(Decimal::new(t, 1), 1))),
        );
        row.insert(
            "margin".into(),
            json!(item.margin.map(|m| money::percent(Decimal::from(m), 0))),
        );
        row.insert("listings".into(), json!(active_listings));
        row.insert("added_at".into(), json!(item.created_at));
        row.insert("lot".into(), json!(item.lot));
        out.push(Value::Object(row));
    }
    Ok(out)
}

/// The row of one item (the shape of a row of the list), None when there is no such item.
pub fn row(conn: &Connection, item_id: i64) -> Result<Option<Value>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT t.* FROM ({}) t WHERE t.id = ?",
        items_sql()
    ))?;
    let items: Vec<Item> = stmt
        .query_map([item_id], read_item)?
        .collect::<std::result::Result<_, _>>()?;
    Ok(build_rows(conn, items)?.into_iter().next())
}

// ---- the list ----

/// A SUM that may overflow i64 (SQLite then yields a REAL): read as f64 and saturate.
fn saturating(v: Option<f64>) -> i64 {
    v.map_or(0, |f| f.round() as i64)
}

fn money_total(conn: &Connection, sql: &str) -> Result<i64> {
    Ok(saturating(
        conn.query_row(sql, [], |r| r.get::<_, Option<f64>>(0))?,
    ))
}

/// Per item with an active listing priced: `item_id`, its copies on sale (the largest active listing quantity) and
/// the lowest active listing price (cents). With `by_market`, only the listings of the market bound to `?1`.
pub(crate) fn on_sale_sql(by_market: bool) -> String {
    format!(
        "SELECT l.item_id AS item_id, MAX(l.quantity) AS copies, MIN(l.price_cents) AS price \
         FROM listing l WHERE {ACTIVE}{} GROUP BY l.item_id HAVING MIN(l.price_cents) IS NOT NULL",
        if by_market { " AND l.market = ?1" } else { "" }
    )
}

fn stats(conn: &Connection, items: &str) -> Result<Value> {
    let (total, cost_value, below, not_listed, stale, unique): (Option<i64>, Option<f64>, i64, i64, i64, i64) = conn
        .query_row(
            &format!(
                "SELECT SUM(t.quantity), SUM(t.cost_cents * t.quantity), COALESCE(SUM(t.has_below = 1), 0), \
                 COALESCE(SUM(t.has_listing = 0), 0), COALESCE(SUM(t.stale = 1), 0), \
                 COUNT(DISTINCT t.printing_id) FROM ({items}) t"
            ),
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )?;
    // the copies listed: each item once, its largest listing not sold nor removed (the markets share its copies)
    let for_sale = money_total(
        conn,
        &format!(
            "SELECT SUM(copies) FROM (SELECT MAX(l.quantity) AS copies FROM listing l WHERE {NOT_SOLD} \
             GROUP BY l.item_id)"
        ),
    )?;
    // per item: its copies on sale (the largest active listing quantity) x the lowest active listing price
    let on_sale = money_total(
        conn,
        &format!("SELECT SUM(copies * price) FROM ({})", on_sale_sql(false)),
    )?;
    Ok(json!({
        "total": total,
        "unique": unique,
        "for_sale": for_sale,
        "cost_value": money::to_api(cost_value.map(|v| v.round() as i64)),
        "below_market": below,
        "not_listed": not_listed,
        "stale": stale,
        "value_on_sale": money::to_api(Some(on_sale)),
    }))
}

fn distinct(conn: &Connection, sql: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// The collection as `GET /api/collection/` answers: a page of rows with the stats of the whole collection, the
/// count of every view under the other filters, the view applied and the values of the filters.
pub fn list(conn: &Connection, params: &HashMap<String, String>) -> Result<Value> {
    let items = items_sql();
    let stats = stats(conn, &items)?;

    let view = param(params, "view");
    let view = VIEW_ALIASES
        .iter()
        .find(|(old, _)| *old == view)
        .map_or(view, |(_, new)| new);
    let view = if VIEWS.contains(&view) { view } else { "all" };
    let w = filters(params);

    // the views' counts honour the other filters, not ?view itself
    let counts = conn.query_row(
        &format!(
            "SELECT COUNT(*), COALESCE(SUM(t.has_below = 1), 0), COALESCE(SUM(t.has_listing = 0), 0), \
             COALESCE(SUM(t.stale = 1), 0), COALESCE(SUM(t.market_price < 50), 0) FROM ({items}) t{}",
            w.sql(None)
        ),
        rusqlite::params_from_iter(w.params.iter()),
        |r| Ok([r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]),
    )?;
    let view_counts: Map<String, Value> = VIEWS
        .iter()
        .zip(counts)
        .map(|(v, n)| (v.to_string(), json!(n)))
        .collect();
    let count = counts[VIEWS.iter().position(|v| *v == view).unwrap()] as usize;

    let (page, num_pages) = page_of(params.get("page").map(String::as_str), count, PAGE_SIZE);
    let mut stmt = conn.prepare(&format!(
        "SELECT t.* FROM ({items}) t{} ORDER BY {} LIMIT {PAGE_SIZE} OFFSET {}",
        w.sql(view_clause(view)),
        order_sql(params),
        (page - 1) * PAGE_SIZE
    ))?;
    let page_items: Vec<Item> = stmt
        .query_map(rusqlite::params_from_iter(w.params.iter()), read_item)?
        .collect::<std::result::Result<_, _>>()?;
    let results = build_rows(conn, page_items)?;

    let categories = distinct(
        conn,
        "SELECT DISTINCT p.category FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
         WHERE p.category != '' ORDER BY p.category",
    )?;
    let sets: Vec<String> = distinct(
        conn,
        "SELECT DISTINCT p.expansion_code FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
         ORDER BY p.expansion_code",
    )?
    .into_iter()
    .map(|c| c.to_uppercase())
    .collect();

    let kind = param(params, "kind");
    let filtered = crate::search::KINDS.contains(&kind)
        || !param(params, "category").is_empty()
        || view != "all"
        || COLUMN_PARAMS.iter().any(|p| !param(params, p).is_empty());
    Ok(json!({
        "results": results,
        "count": count,
        "page": page,
        "num_pages": num_pages,
        "stats": stats,
        "views": view_counts,
        "view": view,
        "sets": sets,
        "categories": categories,
        "filtered": filtered,
    }))
}
