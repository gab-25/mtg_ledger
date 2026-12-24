//! Shipments and the dates around them: the carrier of a shipping method, the shipping deadline and the expected
//! delivery (`shipping.py`), and the shipment recorded once an order is shipped (`services.record_shipment`).

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc, Weekday};
use chrono_tz::Europe::Rome;
use rusqlite::{params, Connection, OptionalExtension};

use crate::collection::timestamp;
use crate::domain::OrderState;
use crate::Result;

/// Working days to ship when the order does not say.
pub const DEFAULT_SHIPPING_DAYS: i64 = 2;
/// Calendar days to deliver a tracked parcel when the order does not say.
pub const TRACKED_DAYS: i64 = 5;
pub const UNTRACKED_DAYS: i64 = 10;

/// Lower-case words (whole words) of a shipping method and their carrier (first match wins).
const CARRIERS: &[(&str, &str)] = &[
    ("dhl", "DHL"),
    ("ups", "UPS"),
    ("fedex", "FedEx"),
    ("gls", "GLS"),
    ("dpd", "DPD"),
    ("tnt", "TNT"),
    ("brt", "BRT"),
    ("sda", "SDA"),
    ("hermes", "Hermes"),
    ("evri", "Evri"),
    ("postnl", "PostNL"),
    ("royal mail", "Royal Mail"),
    ("colissimo", "La Poste"),
    ("la poste", "La Poste"),
    ("lettre", "La Poste"),
    ("deutsche post", "Deutsche Post"),
    ("warenpost", "Deutsche Post"),
    ("einschreiben", "Deutsche Post"),
    ("correos", "Correos"),
    ("poste italiane", "Poste Italiane"),
    ("raccomandata", "Poste Italiane"),
    ("posta1", "Poste Italiane"),
    ("bpost", "bpost"),
    ("inpost", "InPost"),
];

/// The date (Europe/Rome) of a stored timestamp, None when blank or unreadable.
pub fn local_date(moment: Option<&str>) -> Option<NaiveDate> {
    let moment = moment.filter(|m| !m.is_empty())?;
    let parsed = DateTime::parse_from_rfc3339(moment).ok()?;
    Some(parsed.with_timezone(&Rome).date_naive())
}

/// `day` plus `n` working days (Monday to Friday).
pub fn add_working_days(mut day: NaiveDate, mut n: i64) -> NaiveDate {
    while n > 0 {
        day += Duration::days(1);
        if !matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
            n -= 1;
        }
    }
    day
}

/// The date an order must be shipped by, None without `paid_at`.
pub fn due_by(paid_at: Option<&str>, max_shipping_days: Option<i64>) -> Option<NaiveDate> {
    let paid = local_date(paid_at)?;
    Some(add_working_days(
        paid,
        max_shipping_days.unwrap_or(DEFAULT_SHIPPING_DAYS),
    ))
}

/// `overdue` (past the deadline), `today`, `ok`; None without a deadline.
pub fn due(deadline: Option<NaiveDate>, today: NaiveDate) -> Option<&'static str> {
    let deadline = deadline?;
    Some(if today > deadline {
        "overdue"
    } else if today == deadline {
        "today"
    } else {
        "ok"
    })
}

/// The date a parcel shipped at `shipped_at` should be delivered by, None without it.
pub fn expected_by(
    shipped_at: Option<&str>,
    max_shipping_days: Option<i64>,
    tracked: bool,
) -> Option<NaiveDate> {
    let shipped = local_date(shipped_at)?;
    let days = max_shipping_days.unwrap_or(if tracked {
        TRACKED_DAYS
    } else {
        UNTRACKED_DAYS
    });
    Some(shipped + Duration::days(days))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `word` occurs in `text` bounded by non-word characters (regex `\bword\b`).
fn contains_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + word.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// The carrier a shipping method names ("" when not obvious).
pub fn carrier_for(shipping_method: &str) -> &'static str {
    let method = shipping_method.to_lowercase();
    CARRIERS
        .iter()
        .find(|(word, _)| contains_word(&method, word))
        .map_or("", |(_, carrier)| carrier)
}

/// A shipment row: id, carrier, tracking code, shipped, expected, delivered and returned.
type ShipmentRow = (
    i64,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Creates or updates the shipment of an order once it is shipped (sent, arrived or done on its market); nothing
/// before. Created with `shipped_at` (the order's `sent_at`, else now), the order's tracking code, the carrier its
/// shipping method names and `expected_by`; later calls fill only what is still blank (the seller's edits stay) and
/// set `delivered_at` the first time the order is seen arrived/done. Returns the shipment id, None when not shipped.
pub fn record_shipment(conn: &Connection, order_id: i64) -> Result<Option<i64>> {
    let (state, sent_at, tracking_code, method, max_days, tracked): (
        String,
        Option<String>,
        String,
        String,
        Option<i64>,
        bool,
    ) = conn.query_row(
        "SELECT state, sent_at, tracking_code, shipping_method, max_shipping_days, tracked \
         FROM \"order\" WHERE id = ?1",
        [order_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )?;
    let state = OrderState::from_code(&state);
    if !state.is_some_and(OrderState::is_shipped) {
        return Ok(None);
    }
    let delivered = state.is_some_and(OrderState::is_delivered);
    let now = timestamp();
    let existing: Option<ShipmentRow> = conn
        .query_row(
            "SELECT id, carrier, tracking_code, shipped_at, expected_by, delivered_at, returned_at \
             FROM shipment WHERE order_id = ?1",
            [order_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()?;
    let (
        id,
        mut carrier,
        mut tracking,
        mut shipped_at,
        mut expected,
        mut delivered_at,
        returned_at,
    ) = existing.unwrap_or((0, String::new(), String::new(), None, None, None, None));
    if shipped_at.is_none() {
        shipped_at = Some(
            sent_at
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| now.clone()),
        );
    }
    if !tracking_code.is_empty() && tracking.is_empty() {
        tracking = tracking_code;
    }
    if carrier.is_empty() {
        carrier = carrier_for(&method).to_owned();
    }
    if expected.is_none() {
        expected = expected_by(
            shipped_at.as_deref(),
            max_days,
            tracked || !tracking.is_empty(),
        )
        .map(|d| d.format("%Y-%m-%d").to_string());
    }
    if delivered && delivered_at.is_none() && returned_at.is_none() {
        delivered_at = Some(now);
    }
    if id == 0 {
        conn.execute(
            "INSERT INTO shipment(order_id, carrier, tracking_code, shipped_at, expected_by, delivered_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![order_id, carrier, tracking, shipped_at, expected, delivered_at],
        )?;
        Ok(Some(conn.last_insert_rowid()))
    } else {
        conn.execute(
            "UPDATE shipment SET carrier = ?2, tracking_code = ?3, shipped_at = ?4, expected_by = ?5, \
             delivered_at = ?6 WHERE id = ?1",
            params![id, carrier, tracking, shipped_at, expected, delivered_at],
        )?;
        Ok(Some(id))
    }
}

/// Today in Rome, for the deadline labels.
pub fn today() -> NaiveDate {
    Utc::now().with_timezone(&Rome).date_naive()
}

// ---- reading the shipments (`ledger/api/shipments.py`, `ShipmentQuerySet.with_status`) ----

use std::collections::HashMap;

use chrono::NaiveDate as Day;
use rusqlite::types::Value as Sql;
use rust_decimal::Decimal;
use serde_json::{json, Value};

use super::query::codes;
use crate::collection::query::{
    add_range, day, enum_values, like_contains, marks, param, range, rome_midnight, text, Where,
};
use crate::domain::Market;
use crate::money;
use crate::search::{page_of, PAGE_SIZE};

pub const SHIPMENT_TABS: [(&str, &str); 4] = [
    ("in_transit", "In transit"),
    ("delivered", "Delivered"),
    ("problems", "Problems"),
    ("returned", "Returned"),
];
const STATUSES: [&str; 5] = ["in_transit", "delivered", "late", "no_tracking", "returned"];
const MARKETS: [&str; 2] = ["cm", "ct"];

fn day_sql(d: Day) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// The shipments with their order and their `status` as of `today`: returned (marked by the seller), delivered
/// (`delivered_at`, or arrived/done on the market), no_tracking (untracked method and no code), late (past
/// `expected_by`), in_transit; and `problem`: late, or no_tracking past `expected_by`.
fn base_sql(today: Day) -> String {
    let today = day_sql(today);
    format!(
        "SELECT u.*, CASE WHEN u.status = 'late' OR (u.status = 'no_tracking' AND u.expected_by < '{today}') \
                    THEN 1 ELSE 0 END AS problem \
         FROM (SELECT s.id AS id, s.order_id AS order_id, s.carrier AS carrier, s.tracking_code AS tracking_code, \
           s.shipped_at AS shipped_at, s.expected_by AS expected_by, s.delivered_at AS delivered_at, \
           s.returned_at AS returned_at, s.postage_cost_cents AS postage_cost_cents, s.note AS note, \
           o.code AS code, o.market AS market, o.buyer_username AS buyer_username, o.buyer_name AS buyer_name, \
           o.buyer_email AS buyer_email, o.ship_city AS ship_city, o.ship_country_code AS ship_country_code, \
           o.shipping_method AS shipping_method, o.total_cents AS total_cents, o.tracked AS order_tracked, \
           CASE WHEN s.returned_at IS NOT NULL THEN 'returned' \
                WHEN s.delivered_at IS NOT NULL OR o.state IN {delivered} THEN 'delivered' \
                WHEN o.tracked = 0 AND s.tracking_code = '' THEN 'no_tracking' \
                WHEN s.expected_by < '{today}' THEN 'late' \
                ELSE 'in_transit' END AS status \
           FROM shipment s JOIN \"order\" o ON o.id = s.order_id) u",
        delivered = codes(OrderState::DELIVERED_STATES)
    )
}

/// The sidebar's `shipment_problems`.
pub fn problem_count(conn: &Connection, today: Day) -> Result<i64> {
    Ok(conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM ({}) t WHERE t.problem = 1",
            base_sql(today)
        ),
        [],
        |r| r.get(0),
    )?)
}

fn tab_filter(tab: &str) -> &'static str {
    match tab {
        "delivered" => "t.status = 'delivered'",
        "problems" => "t.problem = 1",
        "returned" => "t.status = 'returned'",
        _ => "t.status IN ('in_transit','late','no_tracking')",
    }
}

/// The column filters (the market one is applied by the caller to the whole page, KPIs included).
fn filters(params: &HashMap<String, String>) -> Where {
    let mut w = Where::default();
    let like = |name: &str| format!("t.{name} LIKE ? ESCAPE '\\'");
    let code = param(params, "code");
    if !code.is_empty() {
        w.add(like("code"), [text(&like_contains(code))]);
    }
    let markets = enum_values(params, "market", |v| MARKETS.contains(&v));
    if !markets.is_empty() {
        w.add(
            format!("t.market IN ({})", marks(markets.len())),
            markets.iter().map(|v| text(v)),
        );
    }
    let buyer = param(params, "buyer");
    if !buyer.is_empty() {
        let pattern = text(&like_contains(buyer));
        w.add(
            format!("{} OR {}", like("buyer_username"), like("buyer_name")),
            [pattern.clone(), pattern],
        );
    }
    let carrier = param(params, "carrier");
    if !carrier.is_empty() {
        let pattern = text(&like_contains(carrier));
        w.add(
            format!("{} OR {}", like("carrier"), like("tracking_code")),
            [pattern.clone(), pattern],
        );
    }
    if let Some(from) = day(params, "shipped_from").and_then(|d| rome_midnight(d, 0)) {
        w.add("datetime(t.shipped_at) >= ?", [Sql::Text(from)]);
    }
    if let Some(to) = day(params, "shipped_to").and_then(|d| rome_midnight(d, 1)) {
        w.add("datetime(t.shipped_at) < ?", [Sql::Text(to)]);
    }
    add_range(&mut w, "t.total_cents", range(params, "value", 100));
    if let Some(from) = day(params, "expected_from") {
        w.add("t.expected_by >= ?", [Sql::Text(day_sql(from))]);
    }
    if let Some(to) = day(params, "expected_to") {
        w.add("t.expected_by <= ?", [Sql::Text(day_sql(to))]);
    }
    let statuses = enum_values(params, "status", |v| STATUSES.contains(&v));
    if !statuses.is_empty() {
        w.add(
            format!("t.status IN ({})", marks(statuses.len())),
            statuses.iter().map(|v| text(v)),
        );
    }
    w
}

/// SQL order of the validated `ordering`; None when absent or not sortable. Null values last both ways, then the
/// newest id.
fn order_sql(params: &HashMap<String, String>) -> Option<String> {
    let ordering = param(params, "ordering");
    let (descending, name) = match ordering.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, ordering),
    };
    let expr = match name {
        "code" => "t.code",
        "market" => "t.market",
        "buyer" => "t.buyer_username",
        "shipped" => "datetime(t.shipped_at)",
        "value" => "t.total_cents",
        "expected" => "t.expected_by",
        _ => return None,
    };
    Some(format!(
        "{expr} {} NULLS LAST, t.id DESC",
        if descending { "DESC" } else { "ASC" }
    ))
}

fn one(conn: &Connection, sql: &str, args: &[Sql]) -> Result<i64> {
    Ok(conn
        .query_row(sql, rusqlite::params_from_iter(args.iter()), |r| {
            r.get::<_, Option<i64>>(0)
        })?
        .unwrap_or(0))
}

/// Python's `f"{value:.1f}"` / `.2f` of a decimal (half to even).
fn fixed(value: Decimal, places: u32) -> String {
    format!("{:.*}", places as usize, value.round_dp(places))
}

fn kpis(conn: &Connection, market: Option<&str>, today: Day) -> Result<Value> {
    let month_ago = (Utc::now() - Duration::days(30))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    let mut w = Where::default();
    if let Some(m) = market {
        w.add("t.market = ?", [text(m)]);
    }
    let base = base_sql(today);
    let on = |extra: &str| format!("SELECT {{}} FROM ({base}) t{}", w.sql(Some(extra)));
    let arg = |n: usize| -> Vec<Sql> {
        let mut args = w.params.clone();
        args.extend((0..n).map(|_| text(&month_ago)));
        args
    };
    let in_transit = one(
        conn,
        &on(tab_filter("in_transit")).replace("{}", "COUNT(*)"),
        &arg(0),
    )?;
    // delivered in the last 30 days, and of those the ones delivered by `expected_by` (a day in Rome)
    let delivered_sql = on("t.status = 'delivered' AND datetime(t.delivered_at) >= ?")
        .replace("{}", "t.delivered_at, t.expected_by");
    let mut stmt = conn.prepare(&delivered_sql)?;
    let delivered: Vec<(String, Option<String>)> = stmt
        .query_map(rusqlite::params_from_iter(arg(1).iter()), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<std::result::Result<_, _>>()?;
    let delivered_30d = delivered.len() as i64;
    let on_time = delivered
        .iter()
        .filter(|(at, expected)| {
            let expected = expected
                .as_deref()
                .and_then(|e| Day::parse_from_str(e, "%Y-%m-%d").ok());
            matches!((local_date(Some(at)), expected), (Some(d), Some(e)) if d <= e)
        })
        .count() as i64;
    let (problems, at_risk): (i64, Option<i64>) = conn.query_row(
        &on("t.problem = 1").replace("{}", "COUNT(*), SUM(t.total_cents)"),
        rusqlite::params_from_iter(arg(0).iter()),
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (postage_n, postage_total): (i64, Option<i64>) = conn.query_row(
        &on("datetime(t.shipped_at) >= ? AND t.postage_cost_cents IS NOT NULL")
            .replace("{}", "COUNT(*), SUM(t.postage_cost_cents)"),
        rusqlite::params_from_iter(arg(1).iter()),
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let by_market: HashMap<String, i64> = {
        let sql = format!(
            "SELECT t.market, COUNT(*) FROM ({base}) t WHERE {} GROUP BY t.market",
            tab_filter("in_transit")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        rows
    };
    let by_market: serde_json::Map<String, Value> = MARKETS
        .iter()
        .map(|m| {
            (
                (*m).to_owned(),
                json!(by_market.get(*m).copied().unwrap_or(0)),
            )
        })
        .collect();
    let on_time_pct = (delivered_30d > 0).then(|| {
        fixed(
            Decimal::from(on_time * 100) / Decimal::from(delivered_30d),
            1,
        )
    });
    let per_order = postage_total.filter(|_| postage_n > 0).map(|total| {
        fixed(
            Decimal::from(total) / Decimal::from(postage_n) / Decimal::from(100),
            2,
        )
    });
    Ok(json!({
        "in_transit": in_transit,
        "in_transit_by_market": by_market,
        "delivered_30d": delivered_30d,
        "on_time_pct": on_time_pct,
        "problems": problems,
        "value_at_risk": if problems > 0 { money::to_api(at_risk) } else { None },
        "postage_30d": money::to_api(postage_total),
        "postage_per_order": per_order,
    }))
}

fn row_json(r: &rusqlite::Row, today: Day) -> rusqlite::Result<Value> {
    let shipped_at: Option<String> = r.get("shipped_at")?;
    let tracking: String = r.get("tracking_code")?;
    let order_tracked: bool = r.get("order_tracked")?;
    let shipped_on = local_date(shipped_at.as_deref());
    Ok(json!({
        "id": r.get::<_, i64>("id")?,
        "order_id": r.get::<_, i64>("order_id")?,
        "order_code": r.get::<_, String>("code")?,
        "market": r.get::<_, String>("market")?,
        "buyer_username": r.get::<_, String>("buyer_username")?,
        "buyer_name": r.get::<_, String>("buyer_name")?,
        "buyer_email": r.get::<_, String>("buyer_email")?,
        "ship_city": r.get::<_, String>("ship_city")?,
        "ship_country_code": r.get::<_, String>("ship_country_code")?,
        "carrier": r.get::<_, String>("carrier")?,
        "shipping_method": r.get::<_, String>("shipping_method")?,
        "tracked": order_tracked || !tracking.is_empty(),
        "tracking_code": tracking,
        "shipped_at": shipped_at,
        "expected_by": r.get::<_, Option<String>>("expected_by")?,
        "delivered_at": r.get::<_, Option<String>>("delivered_at")?,
        "returned_at": r.get::<_, Option<String>>("returned_at")?,
        "postage_cost": money::to_api(r.get("postage_cost_cents")?),
        "note": r.get::<_, String>("note")?,
        "total": money::to_api(r.get("total_cents")?),
        "status": r.get::<_, String>("status")?,
        "days_since_shipped": shipped_on.map(|d| (today - d).num_days()),
    }))
}

/// `GET /api/shipments/`.
pub fn list(conn: &Connection, params: &HashMap<String, String>) -> Result<Value> {
    let tab = param(params, "tab");
    let tab = SHIPMENT_TABS
        .iter()
        .map(|(key, _)| *key)
        .find(|key| *key == tab)
        .unwrap_or("in_transit");
    let market = Some(param(params, "market")).filter(|m| Market::from_code(m).is_some());
    let today = today();
    let w = filters(params);
    let base = base_sql(today);
    let count = |extra: &str| -> Result<i64> {
        one(
            conn,
            &format!("SELECT COUNT(*) FROM ({base}) t{}", w.sql(Some(extra))),
            &w.params,
        )
    };
    let mut tabs = Vec::new();
    for (key, label) in SHIPMENT_TABS {
        tabs.push(json!({"key": key, "label": label, "count": count(tab_filter(key))?}));
    }
    let total = count(tab_filter(tab))? as usize;
    let (page, num_pages) = page_of(params.get("page").map(String::as_str), total, PAGE_SIZE);
    let order = order_sql(params)
        .unwrap_or_else(|| "datetime(t.shipped_at) DESC NULLS LAST, t.id DESC".into());
    let sql = format!(
        "SELECT t.* FROM ({base}) t{} ORDER BY {order} LIMIT {PAGE_SIZE} OFFSET {}",
        w.sql(Some(tab_filter(tab))),
        (page - 1) * PAGE_SIZE
    );
    let mut stmt = conn.prepare(&sql)?;
    let results = stmt
        .query_map(rusqlite::params_from_iter(w.params.iter()), |r| {
            row_json(r, today)
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(json!({
        "tab": tab,
        "market": market.unwrap_or(""),
        "tabs": tabs,
        "kpis": kpis(conn, market, today)?,
        "results": results,
        "count": total,
        "page": page,
        "num_pages": num_pages,
    }))
}

/// The edits of `PATCH /api/shipments/{id}/`: a key left out keeps its value.
pub struct Changes {
    pub carrier: Option<String>,
    pub tracking_code: Option<String>,
    pub postage_cost_cents: Option<Option<i64>>,
    pub note: Option<String>,
    pub delivered: Option<bool>,
    pub returned: Option<bool>,
}

/// Applies `changes` to a shipment (`ShipmentForm.save`); returns the order's code, None when there is no shipment.
pub fn update(conn: &Connection, id: i64, changes: &Changes) -> Result<Option<String>> {
    let found: Option<(String, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT o.code, s.delivered_at, s.returned_at FROM shipment s JOIN \"order\" o ON o.id = s.order_id \
             WHERE s.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((code, mut delivered_at, mut returned_at)) = found else {
        return Ok(None);
    };
    let now = timestamp();
    match changes.delivered {
        Some(true) => {
            delivered_at = delivered_at.or_else(|| Some(now.clone()));
            returned_at = None;
        }
        Some(false) => delivered_at = None,
        None => {}
    }
    match changes.returned {
        Some(true) => returned_at = returned_at.or(Some(now)),
        Some(false) => returned_at = None,
        None => {}
    }
    conn.execute(
        "UPDATE shipment SET carrier = COALESCE(?2, carrier), tracking_code = COALESCE(?3, tracking_code), \
         note = COALESCE(?4, note), delivered_at = ?5, returned_at = ?6 WHERE id = ?1",
        params![
            id,
            changes.carrier,
            changes.tracking_code,
            changes.note,
            delivered_at,
            returned_at
        ],
    )?;
    if let Some(cost) = changes.postage_cost_cents {
        conn.execute(
            "UPDATE shipment SET postage_cost_cents = ?2 WHERE id = ?1",
            params![id, cost],
        )?;
    }
    Ok(Some(code))
}
