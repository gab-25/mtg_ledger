//! Reading the orders: the Orders page (tabs, filters, stages, deadlines), one order, the pick list and the
//! counters of the sidebar (`ledger/api/orders.py`, `OrderQuerySet.with_stage`).

use std::collections::HashMap;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

use super::shipments::{due, due_by, today};
use crate::collection::query::{
    add_range, day, enum_values, like_contains, marks, param, range, rome_midnight, text, Where,
};
use crate::domain::{Market, OrderState};
use crate::money;
use crate::Result;

/// Rows of the Orders page.
const ROW_LIMIT: usize = 200;

/// The tabs of the Orders page: key and label.
pub const TABS: [(&str, &str); 4] = [
    ("to_pack", "To pack"),
    ("packed", "Packed"),
    ("shipped", "Shipped"),
    ("issues", "Issues"),
];
/// Tab keys of the old Shipments page, still accepted.
const OLD_TABS: [(&str, &str); 3] = [
    ("to_ship", "to_pack"),
    ("ct_zero", "to_pack"),
    ("completed", "shipped"),
];
const STAGES: [&str; 5] = ["to_pack", "picking", "packed", "shipped", "issue"];

pub(crate) fn codes(states: &[OrderState]) -> String {
    let list: Vec<String> = states.iter().map(|s| format!("'{}'", s.code())).collect();
    format!("({})", list.join(","))
}

/// The orders with their stage (the first that applies of: issue (a note by the seller, a problem state on the
/// market, canceled after payment), shipped (`DONE_STATES`: also merged into a CT Zero order, and canceled before
/// payment: nothing to ship), packed, picking (some line picked), to_pack), the copies and the copies picked.
fn base_sql() -> String {
    format!(
        "SELECT o.*, \
         CASE WHEN o.issue_note <> '' OR o.state IN ('request_for_cancel','lost') \
                   OR (o.state = 'canceled' AND o.paid_at IS NOT NULL) THEN 'issue' \
              WHEN o.state IN {done} THEN 'shipped' \
              WHEN o.packed_at IS NOT NULL THEN 'packed' \
              WHEN EXISTS(SELECT 1 FROM order_item p WHERE p.order_id = o.id AND p.picked = 1) THEN 'picking' \
              ELSE 'to_pack' END AS stage, \
         COALESCE((SELECT SUM(i.quantity) FROM order_item i WHERE i.order_id = o.id), 0) AS items_count, \
         COALESCE((SELECT SUM(i.quantity) FROM order_item i WHERE i.order_id = o.id AND i.picked = 1), 0) \
           AS picked_count \
         FROM \"order\" o",
        done = codes(OrderState::DONE_STATES)
    )
}

fn tab_filter(tab: &str) -> String {
    match tab {
        "packed" => "t.stage = 'packed'".into(),
        "shipped" => format!(
            "t.stage = 'shipped' AND t.state IN {}",
            codes(OrderState::SHIPPED_STATES)
        ),
        "issues" => "t.stage = 'issue'".into(),
        _ => "t.stage IN ('to_pack','picking')".into(),
    }
}

/// The label of a state; one the app does not know reads as its code ("on_hold" is "On hold").
fn state_label(state: &str) -> String {
    match OrderState::from_code(state) {
        Some(s) => s.label().to_owned(),
        None => {
            let spaced = state.replace('_', " ");
            let mut chars = spaced.chars();
            match chars.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
                }
                None => String::new(),
            }
        }
    }
}

fn tone(state: &str) -> &'static str {
    match OrderState::from_code(state) {
        Some(OrderState::Paid) => "pending",
        Some(OrderState::HubPending) => "gold",
        Some(OrderState::Sent | OrderState::Arrived) => "live",
        Some(OrderState::RequestForCancel | OrderState::Canceled | OrderState::Lost) => "danger",
        _ => "neutral",
    }
}

/// `presentation.order_badge`.
pub fn order_badge(state: &str) -> Value {
    json!({"label": state_label(state), "tone": tone(state)})
}

/// An order row as the page reads it.
struct OrderRow {
    id: i64,
    market: String,
    market_order_id: String,
    code: String,
    state: String,
    via_cardtrader_zero: bool,
    buyer_username: String,
    buyer_name: String,
    buyer_email: String,
    buyer_phone: String,
    ship_name: String,
    ship_street: String,
    ship_zip: String,
    ship_city: String,
    ship_province: String,
    ship_country: String,
    ship_country_code: String,
    ship_note: String,
    shipping_method: String,
    tracked: bool,
    tracking_code: String,
    max_shipping_days: Option<i64>,
    packing_number: Option<i64>,
    size: i64,
    items_total: Option<i64>,
    shipping_cost: Option<i64>,
    market_fee: Option<i64>,
    total: Option<i64>,
    net: Option<i64>,
    currency: String,
    paid_at: Option<String>,
    sent_at: Option<String>,
    packed_at: Option<String>,
    issue_note: String,
    stage: String,
    items_count: i64,
    picked_count: i64,
}

fn load(r: &Row) -> rusqlite::Result<OrderRow> {
    Ok(OrderRow {
        id: r.get("id")?,
        market: r.get("market")?,
        market_order_id: r.get("market_order_id")?,
        code: r.get("code")?,
        state: r.get("state")?,
        via_cardtrader_zero: r.get("via_cardtrader_zero")?,
        buyer_username: r.get("buyer_username")?,
        buyer_name: r.get("buyer_name")?,
        buyer_email: r.get("buyer_email")?,
        buyer_phone: r.get("buyer_phone")?,
        ship_name: r.get("ship_name")?,
        ship_street: r.get("ship_street")?,
        ship_zip: r.get("ship_zip")?,
        ship_city: r.get("ship_city")?,
        ship_province: r.get("ship_province")?,
        ship_country: r.get("ship_country")?,
        ship_country_code: r.get("ship_country_code")?,
        ship_note: r.get("ship_note")?,
        shipping_method: r.get("shipping_method")?,
        tracked: r.get("tracked")?,
        tracking_code: r.get("tracking_code")?,
        max_shipping_days: r.get("max_shipping_days")?,
        packing_number: r.get("packing_number")?,
        size: r.get("size")?,
        items_total: r.get("items_total_cents")?,
        shipping_cost: r.get("shipping_cost_cents")?,
        market_fee: r.get("market_fee_cents")?,
        total: r.get("total_cents")?,
        net: r.get("net_cents")?,
        currency: r.get("currency")?,
        paid_at: r.get("paid_at")?,
        sent_at: r.get("sent_at")?,
        packed_at: r.get("packed_at")?,
        issue_note: r.get("issue_note")?,
        stage: r.get("stage")?,
        items_count: r.get("items_count")?,
        picked_count: r.get("picked_count")?,
    })
}

fn is_open(state: &str) -> bool {
    OrderState::from_code(state).is_some_and(OrderState::is_open)
}

/// The shipping deadline of an order still to be shipped.
fn deadline(state: &str, paid_at: Option<&str>, max_days: Option<i64>) -> Option<NaiveDate> {
    if is_open(state) {
        due_by(paid_at, max_days)
    } else {
        None
    }
}

fn row_json(o: &OrderRow, today: NaiveDate) -> Value {
    let deadline = deadline(&o.state, o.paid_at.as_deref(), o.max_shipping_days);
    json!({
        "id": o.id,
        "code": o.code,
        "market": o.market,
        "market_order_id": o.market_order_id,
        "packing_number": o.packing_number,
        "can_ship": o.state == "paid",
        "buyer_username": o.buyer_username,
        "buyer_name": o.buyer_name,
        "via_cardtrader_zero": o.via_cardtrader_zero,
        "ship_city": o.ship_city,
        "ship_country_code": o.ship_country_code,
        "shipping_method": o.shipping_method,
        "tracked": o.tracked,
        "size": o.size,
        "sent_at": o.sent_at,
        "paid_at": o.paid_at,
        "total": money::to_api(o.total),
        "items_total": money::to_api(o.items_total),
        "shipping_cost": money::to_api(o.shipping_cost),
        "market_fee": money::to_api(o.market_fee),
        "net": money::to_api(o.net),
        "currency": o.currency,
        "badge": order_badge(&o.state),
        "stage": o.stage,
        "due": due(deadline, today),
        "due_by": deadline.map(|d| d.format("%Y-%m-%d").to_string()),
        "picked_count": o.picked_count,
        "items_count": o.items_count,
        "packed_at": o.packed_at,
        "issue_note": o.issue_note,
    })
}

// ---- the queue of orders to pack ----

fn instant(moment: Option<&str>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(moment?)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// What the queue sorts: id, state, paid at, max shipping days.
type QueueRow = (i64, String, Option<String>, Option<i64>);

/// To-pack order: overdue first, then by payment (oldest first, unpaid last).
fn queue_key(today: NaiveDate) -> impl Fn(&QueueRow) -> (bool, DateTime<Utc>, i64) {
    move |(id, state, paid_at, max_days)| {
        let overdue = due(deadline(state, paid_at.as_deref(), *max_days), today) == Some("overdue");
        (
            !overdue,
            instant(paid_at.as_deref()).unwrap_or(DateTime::<Utc>::MAX_UTC),
            *id,
        )
    }
}

/// The ids of the orders to pack or being picked (every market), in to-pack order.
pub fn to_pack_queue(conn: &Connection, today: NaiveDate) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT t.id, t.state, t.paid_at, t.max_shipping_days FROM ({}) t WHERE {}",
        base_sql(),
        tab_filter("to_pack")
    ))?;
    let mut rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    rows.sort_by_key(queue_key(today));
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// The order to pack after `id`: the one following it in the queue (the first when it is last or not queued);
/// None when no other order is queued.
pub fn next_after(queue: &[i64], id: i64) -> Option<i64> {
    let others: Vec<i64> = queue.iter().copied().filter(|i| *i != id).collect();
    if others.is_empty() {
        return None;
    }
    let position = queue.iter().position(|i| *i == id).unwrap_or(0);
    Some(*others.get(position).unwrap_or(&others[0]))
}

/// Orders to pack or being picked, every market (the sidebar's `orders_to_pack`).
pub fn to_pack_count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM ({}) t WHERE {}",
            base_sql(),
            tab_filter("to_pack")
        ),
        [],
        |r| r.get(0),
    )?)
}

/// `(paid_at, max_shipping_days, state)` of an order.
pub type PackRow = (Option<String>, Option<i64>, String);

/// `(paid_at, max_shipping_days, state)` of the orders to pack or being picked (of one market when given).
pub fn to_pack_rows(conn: &Connection, market: Option<&str>) -> Result<Vec<PackRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT t.paid_at, t.max_shipping_days, t.state FROM ({}) t WHERE {}{}",
        base_sql(),
        tab_filter("to_pack"),
        if market.is_some() {
            " AND t.market = ?1"
        } else {
            ""
        }
    ))?;
    let map = |r: &Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
    let rows = match market {
        Some(m) => stmt
            .query_map([m], map)?
            .collect::<std::result::Result<_, _>>()?,
        None => stmt
            .query_map([], map)?
            .collect::<std::result::Result<_, _>>()?,
    };
    Ok(rows)
}

/// Late shipments and untracked ones past their expected date (the sidebar's `shipment_problems`): the same
/// predicate as the Shipments page's `problems` tab.
pub fn problem_count(conn: &Connection) -> Result<i64> {
    super::shipments::problem_count(conn, today())
}

// ---- the list ----

fn filters(params: &HashMap<String, String>) -> Where {
    let mut w = Where::default();
    let like = |name: &str| format!("t.{name} LIKE ? ESCAPE '\\'");
    let code = param(params, "code");
    if !code.is_empty() {
        w.add(like("code"), [text(&like_contains(code))]);
    }
    let markets = enum_values(params, "market", |v| Market::from_code(v).is_some());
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
    let countries = enum_values(params, "country", |_| true);
    if !countries.is_empty() {
        w.add(
            format!("lower(t.ship_country_code) IN ({})", marks(countries.len())),
            countries.iter().map(|v| text(&v.to_lowercase())),
        );
    }
    add_range(&mut w, "t.items_count", range(params, "items", 1));
    add_range(&mut w, "t.total_cents", range(params, "value", 100));
    let shipping = param(params, "shipping");
    if !shipping.is_empty() {
        w.add(like("shipping_method"), [text(&like_contains(shipping))]);
    }
    let stages = enum_values(params, "stage", |v| STAGES.contains(&v));
    if !stages.is_empty() {
        w.add(
            format!("t.stage IN ({})", marks(stages.len())),
            stages.iter().map(|v| text(v)),
        );
    }
    if let Some(from) = day(params, "paid_from").and_then(|d| rome_midnight(d, 0)) {
        w.add("datetime(t.paid_at) >= ?", [Sql::Text(from)]);
    }
    if let Some(to) = day(params, "paid_to").and_then(|d| rome_midnight(d, 1)) {
        w.add("datetime(t.paid_at) < ?", [Sql::Text(to)]);
    }
    w
}

/// SQL order of the validated `ordering` (null values last both ways, then the id); None when absent or unknown.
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
        "items" => "t.items_count",
        "value" => "t.total_cents",
        "paid" => "datetime(t.paid_at)",
        _ => return None,
    };
    Some(format!(
        "{expr} {} NULLS LAST, t.id",
        if descending { "DESC" } else { "ASC" }
    ))
}

fn count(conn: &Connection, sql: &str, args: Vec<Sql>) -> Result<i64> {
    Ok(conn.query_row(sql, rusqlite::params_from_iter(args.iter()), |r| r.get(0))?)
}

fn stats(conn: &Connection, market: Option<&str>, today: NaiveDate) -> Result<Value> {
    let mut plain = Where::default();
    if let Some(m) = market {
        plain.add("market = ?", [text(m)]);
    }
    let on = |extra: &str, extra_args: Vec<Sql>| {
        let mut w = Where {
            clauses: plain.clauses.clone(),
            params: plain.params.clone(),
        };
        w.add(extra, extra_args);
        w
    };
    let to_ship = on("state = 'paid'", vec![]);
    let to_ship_count = count(
        conn,
        &format!("SELECT COUNT(*) FROM \"order\"{}", to_ship.sql(None)),
        to_ship.params.clone(),
    )?;
    let items_to_ship = count(
        conn,
        &format!(
            "SELECT COALESCE(SUM(size), 0) FROM \"order\"{}",
            to_ship.sql(None)
        ),
        to_ship.params.clone(),
    )?;
    let first = today.with_day(1).unwrap_or(today);
    let month_start = rome_midnight(first, 0).unwrap_or_default();
    let day_start = rome_midnight(today, 0).unwrap_or_default();
    let day_end = rome_midnight(today, 1).unwrap_or_default();
    let shipped_month = on("datetime(sent_at) >= ?", vec![text(&month_start)]);
    let shipped_today = on(
        "datetime(sent_at) >= ? AND datetime(sent_at) < ?",
        vec![text(&day_start), text(&day_end)],
    );
    let revenue = on(
        "datetime(paid_at) >= ? AND state NOT IN ('canceled','closed')",
        vec![text(&month_start)],
    );
    let n = |w: &Where| {
        count(
            conn,
            &format!("SELECT COUNT(*) FROM \"order\"{}", w.sql(None)),
            w.params.clone(),
        )
    };
    let revenue_cents = count(
        conn,
        &format!(
            "SELECT COALESCE(SUM(total_cents), 0) FROM \"order\"{}",
            revenue.sql(None)
        ),
        revenue.params.clone(),
    )?;
    Ok(json!({
        "to_ship": to_ship_count,
        "items_to_ship": items_to_ship,
        "shipped_month": n(&shipped_month)?,
        "shipped_today": n(&shipped_today)?,
        "revenue_month": money::to_api(Some(revenue_cents)),
    }))
}

fn orders_synced_at(conn: &Connection, market: Option<&str>) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT MAX(orders_synced_at) FROM market_connection \
             WHERE orders_synced_at IS NOT NULL AND (?1 IS NULL OR market = ?1)",
            [market],
            |r| r.get(0),
        )
        .optional()?
        .flatten())
}

/// `GET /api/orders/`.
pub fn list(conn: &Connection, params: &HashMap<String, String>) -> Result<Value> {
    let mut tab = param(params, "tab");
    if let Some((_, key)) = OLD_TABS.iter().find(|(old, _)| *old == tab) {
        tab = key;
    }
    if !TABS.iter().any(|(key, _)| *key == tab) {
        tab = "to_pack";
    }
    let market = Some(param(params, "market")).filter(|m| Market::from_code(m).is_some());
    let today = today();
    let w = filters(params);
    let mut tabs = Vec::new();
    for (key, label) in TABS {
        let sql = format!(
            "SELECT COUNT(*) FROM ({}) t{}",
            base_sql(),
            w.sql(Some(&tab_filter(key)))
        );
        tabs.push(
            json!({"key": key, "label": label, "count": count(conn, &sql, w.params.clone())?}),
        );
    }
    let explicit = order_sql(params);
    let order = explicit.clone().unwrap_or_else(|| match tab {
        "shipped" => "t.sent_at DESC NULLS LAST, t.id DESC".into(),
        _ => "t.paid_at DESC, t.id DESC".into(),
    });
    let sql = format!(
        "SELECT * FROM ({}) t{} ORDER BY {order}",
        base_sql(),
        w.sql(Some(&tab_filter(tab)))
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut shown = stmt
        .query_map(rusqlite::params_from_iter(w.params.iter()), load)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if explicit.is_none() && tab == "to_pack" {
        let key = queue_key(today);
        shown.sort_by_key(|o| {
            key(&(
                o.id,
                o.state.clone(),
                o.paid_at.clone(),
                o.max_shipping_days,
            ))
        });
    }
    let results: Vec<Value> = shown
        .iter()
        .take(ROW_LIMIT)
        .map(|o| row_json(o, today))
        .collect();
    Ok(json!({
        "tab": tab,
        "market": market.unwrap_or(""),
        "stats": stats(conn, market, today)?,
        "tabs": tabs,
        "orders_synced_at": orders_synced_at(conn, market)?,
        "results": results,
    }))
}

// ---- one order ----

fn load_order(conn: &Connection, id: i64) -> Result<Option<OrderRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT * FROM ({}) t WHERE t.id = ?1", base_sql()),
            [id],
            load,
        )
        .optional()?)
}

/// What the actions read of an order: code, state, when packed, copies picked, copies.
pub struct Summary {
    pub code: String,
    pub state: String,
    pub packed_at: Option<String>,
    pub picked_count: i64,
    pub items_count: i64,
    pub stage: String,
}

pub fn summary(conn: &Connection, id: i64) -> Result<Option<Summary>> {
    Ok(load_order(conn, id)?.map(|o| Summary {
        code: o.code,
        state: o.state,
        packed_at: o.packed_at,
        picked_count: o.picked_count,
        items_count: o.items_count,
        stage: o.stage,
    }))
}

/// A line of an order with the collection item it sold (when known).
struct Line {
    id: i64,
    name: String,
    expansion: String,
    foil: bool,
    condition: String,
    language: String,
    quantity: i64,
    price: Option<i64>,
    item_id: Option<i64>,
    location: String,
    picked: bool,
}

fn lines(conn: &Connection, order_id: i64) -> Result<Vec<Line>> {
    let mut stmt = conn.prepare(
        "SELECT i.id, i.name, i.expansion, i.foil, i.condition, i.language, i.quantity, i.price_cents, \
                ci.id, COALESCE(ci.location, ''), i.picked \
         FROM order_item i LEFT JOIN listing l ON l.id = i.listing_id \
         LEFT JOIN collection_item ci ON ci.id = l.item_id \
         WHERE i.order_id = ?1 ORDER BY i.name, i.id",
    )?;
    let rows = stmt
        .query_map([order_id], |r| {
            Ok(Line {
                id: r.get(0)?,
                name: r.get(1)?,
                expansion: r.get(2)?,
                foil: r.get(3)?,
                condition: r.get(4)?,
                language: r.get(5)?,
                quantity: r.get(6)?,
                price: r.get(7)?,
                item_id: r.get(8)?,
                location: r.get(9)?,
                picked: r.get(10)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn line_json(l: &Line) -> Value {
    json!({
        "id": l.id, "name": l.name, "expansion": l.expansion, "foil": l.foil,
        "condition": l.condition, "language": l.language, "quantity": l.quantity,
        "price": money::to_api(l.price), "item_pk": l.item_id, "location": l.location,
        "picked": l.picked,
    })
}

fn detail_json(
    conn: &Connection,
    o: &OrderRow,
    today: NaiveDate,
    next_id: Option<i64>,
) -> Result<Value> {
    let mut items = lines(conn, o.id)?;
    items.sort_by(|a, b| {
        (a.location.is_empty(), &a.location, &a.name).cmp(&(
            b.location.is_empty(),
            &b.location,
            &b.name,
        ))
    });
    let city: Vec<&str> = [&o.ship_zip, &o.ship_city, &o.ship_province]
        .into_iter()
        .map(String::as_str)
        .filter(|p| !p.is_empty())
        .collect();
    let city = city.join(" ");
    let address: Vec<&str> = [o.ship_name.as_str(), &o.ship_street, &city, &o.ship_country]
        .into_iter()
        .filter(|l| !l.is_empty())
        .collect();
    let mut body = row_json(o, today);
    let extra = json!({
        "state": o.state,
        "state_label": state_label(&o.state),
        "address_lines": address,
        "ship_note": o.ship_note,
        "buyer_email": o.buyer_email,
        "buyer_phone": o.buyer_phone,
        "max_shipping_days": o.max_shipping_days,
        "tracking_code": o.tracking_code,
        "items": items.iter().map(line_json).collect::<Vec<_>>(),
        "next_id": next_id,
    });
    body.as_object_mut()
        .expect("a row is an object")
        .extend(extra.as_object().expect("an object").clone());
    Ok(body)
}

/// `GET /api/orders/{id}/`; None when there is no such order.
pub fn detail(conn: &Connection, id: i64) -> Result<Option<Value>> {
    let Some(order) = load_order(conn, id)? else {
        return Ok(None);
    };
    let today = today();
    let next = next_after(&to_pack_queue(conn, today)?, id);
    Ok(Some(detail_json(conn, &order, today, next)?))
}

/// Marks a line of an order picked or not; the order's picked and total copies and stage afterwards. None when the
/// order has no such line.
pub fn set_picked(
    conn: &Connection,
    order_id: i64,
    line_id: i64,
    picked: bool,
) -> Result<Option<Value>> {
    let changed = conn.execute(
        "UPDATE order_item SET picked = ?3 WHERE order_id = ?1 AND id = ?2",
        params![order_id, line_id, picked],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    Ok(load_order(conn, order_id)?.map(
        |o| json!({"picked_count": o.picked_count, "items_count": o.items_count, "stage": o.stage}),
    ))
}

// ---- pick list and slips ----

/// The orders among `ids` that exist, in that order, without repeats.
pub fn existing(conn: &Connection, ids: &[i64]) -> Result<Vec<i64>> {
    let mut found = Vec::new();
    for id in ids {
        let there: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM \"order\" WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if there {
            found.push(*id);
        }
    }
    Ok(found)
}

/// `GET /api/orders/pick-list/`: the lines of the orders merged by collection item (by name, expansion, condition,
/// language and foil when a line has none), sorted by location (none last) then name.
pub fn pick_list(conn: &Connection, ids: &[i64]) -> Result<Value> {
    let mut orders = Vec::new();
    let mut merged: Vec<Value> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for id in existing(conn, ids)? {
        let Some(order) = load_order(conn, id)? else {
            continue;
        };
        orders.push(json!({"id": order.id, "code": order.code, "market": order.market}));
        for l in lines(conn, id)? {
            let key = match l.item_id {
                Some(item) => format!("item:{item}"),
                None => format!(
                    "line:{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
                    l.name, l.expansion, l.condition, l.language, l.foil
                ),
            };
            let at = *index.entry(key).or_insert_with(|| {
                merged.push(json!({
                    "location": l.location, "name": l.name, "expansion": l.expansion,
                    "condition": l.condition, "language": l.language, "foil": l.foil,
                    "quantity": 0, "orders": [], "picked": true,
                }));
                merged.len() - 1
            });
            let line = &mut merged[at];
            line["quantity"] = json!(line["quantity"].as_i64().unwrap_or(0) + l.quantity);
            let codes = line["orders"].as_array_mut().expect("a list");
            if !codes.iter().any(|c| c == &json!(order.code)) {
                codes.push(json!(order.code));
            }
            line["picked"] = json!(line["picked"].as_bool().unwrap_or(true) && l.picked);
        }
    }
    let key = |l: &Value| {
        let location = l["location"].as_str().unwrap_or("").to_owned();
        (
            location.is_empty(),
            location,
            l["name"].as_str().unwrap_or("").to_owned(),
        )
    };
    merged.sort_by_key(key);
    Ok(json!({"orders": orders, "lines": merged}))
}

/// `GET /api/orders/slips/`: the orders among `ids` as the detail answers them, with the sender.
pub fn slips(conn: &Connection, ids: &[i64], shop_name: &str) -> Result<Value> {
    let today = today();
    let queue = to_pack_queue(conn, today)?;
    let mut orders = Vec::new();
    for id in existing(conn, ids)? {
        if let Some(order) = load_order(conn, id)? {
            orders.push(detail_json(conn, &order, today, next_after(&queue, id))?);
        }
    }
    Ok(json!({"business": {"shop_name": shop_name}, "orders": orders}))
}
