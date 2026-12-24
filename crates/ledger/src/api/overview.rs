//! `/api/overview/`: the dashboard of Magic (`ledger/api/overview.py`): revenue, profit, sell-through, value on
//! sale by set and what needs attention.
//!
//! Orders count as in the reports (`reports::counted_orders`): for the share of their value in the lines linked to
//! the game, canceled and merged ones left out. Revenue is the orders' total x that share. Periods: `7d`/`30d`
//! (rolling, the previous one right before) and `qtd`/`ytd` (from the start of the quarter / year in Rome, the
//! previous one the same span from the start of the previous quarter / year).

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Query, State};
use axum::Json;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rusqlite::{params_from_iter, Connection};
use rust_decimal::prelude::FromPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::{json, Value};

use super::collection::blocking;
use super::{ApiError, AppState};
use crate::collection::locations;
use crate::collection::query::{items_sql, on_sale_sql, rome_midnight, ACTIVE, STALE_DAYS};
use crate::domain::OrderState;
use crate::orders::query::to_pack_rows;
use crate::orders::shipments::{due, due_by, local_date};
use crate::reports::{counted_orders, money, pct, profit, Counted};
use crate::Result;

const WEEKS: i64 = 12;
const STOCK_SETS: usize = 5;
const PERIODS: [&str; 4] = ["7d", "30d", "qtd", "ytd"];
/// A location this full (used / capacity, %) is almost full.
const FULL_PCT: i128 = 95;

fn invalid(field: &str, message: String) -> ApiError {
    ApiError::Invalid(HashMap::from([(field.to_owned(), vec![message])]))
}

struct Filters {
    market: Option<String>,
    period: String,
}

fn parse_filters(params: &HashMap<String, String>) -> std::result::Result<Filters, ApiError> {
    let get = |k: &str| params.get(k).map_or("", |v| v.trim());
    let game = get("game");
    if !game.is_empty() && game != "mtg" {
        return Err(invalid("game", format!("Unknown game '{game}'.")));
    }
    let market = get("market");
    if !market.is_empty() && market != "cm" && market != "ct" {
        return Err(invalid("market", "cm, ct or empty.".into()));
    }
    let period = if get("period").is_empty() {
        "30d"
    } else {
        get("period")
    };
    if !PERIODS.contains(&period) {
        return Err(invalid("period", format!("One of {}.", PERIODS.join(", "))));
    }
    Ok(Filters {
        market: (!market.is_empty()).then(|| market.to_owned()),
        period: period.to_owned(),
    })
}

type Bounds = (NaiveDateTime, NaiveDateTime);

fn stamp(moment: NaiveDateTime) -> String {
    moment.format("%Y-%m-%d %H:%M:%S").to_string()
}

fn rome_start(day: NaiveDate) -> NaiveDateTime {
    rome_midnight(day, 0)
        .and_then(|s| NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S").ok())
        .unwrap_or_default()
}

/// `(current, previous)` bounds of a period, as UTC moments.
fn period_bounds(period: &str, now: NaiveDateTime) -> (Bounds, Bounds) {
    if let Some(days) = period.strip_suffix('d').and_then(|n| n.parse::<i64>().ok()) {
        let span = Duration::days(days);
        return ((now - span, now), (now - span - span, now - span));
    }
    let day = Utc
        .from_utc_datetime(&now)
        .with_timezone(&chrono_tz::Europe::Rome)
        .date_naive();
    let (first, prev_first) = if period == "qtd" {
        let month = 3 * ((day.month() - 1) / 3) + 1;
        let first = NaiveDate::from_ymd_opt(day.year(), month, 1).unwrap_or(day);
        let prev = if month == 1 {
            NaiveDate::from_ymd_opt(day.year() - 1, 10, 1)
        } else {
            NaiveDate::from_ymd_opt(day.year(), month - 3, 1)
        };
        (first, prev.unwrap_or(first))
    } else {
        let first = NaiveDate::from_ymd_opt(day.year(), 1, 1).unwrap_or(day);
        (
            first,
            NaiveDate::from_ymd_opt(day.year() - 1, 1, 1).unwrap_or(first),
        )
    };
    let (start, prev_start) = (rome_start(first), rome_start(prev_first));
    ((start, now), (prev_start, prev_start + (now - start)))
}

fn dec(v: i128) -> Decimal {
    Decimal::from_i128(v).unwrap_or(Decimal::MAX)
}

fn plural(n: i128, word: &str, many: Option<&str>) -> String {
    if n == 1 {
        format!("{n} {word}")
    } else {
        format!(
            "{n} {}",
            many.map_or_else(|| format!("{word}s"), str::to_owned)
        )
    }
}

/// What a window of orders amounts to.
struct Window {
    orders: Vec<Counted>,
}

impl Window {
    fn load(conn: &Connection, bounds: Bounds, market: Option<&str>) -> Result<Window> {
        let orders = counted_orders(conn, &stamp(bounds.0), &stamp(bounds.1), market)?;
        Ok(Window { orders })
    }

    /// The orders that count: those with a share of the game's lines.
    fn counted(&self) -> impl Iterator<Item = &Counted> {
        self.orders.iter().filter(|o| !o.share.is_zero())
    }

    fn revenue(&self) -> Option<Decimal> {
        let totals: Vec<Decimal> = self.counted().filter_map(|o| o.revenue).collect();
        (!totals.is_empty()).then(|| {
            totals.into_iter().fold(Decimal::ZERO, |a, b| {
                a.checked_add(b).unwrap_or(Decimal::MAX)
            })
        })
    }

    /// Copies sold (every line linked to an item).
    fn sold(&self) -> i128 {
        self.orders
            .iter()
            .flat_map(|o| &o.lines)
            .map(|l| i128::from(l.quantity))
            .sum()
    }
}

fn money_opt(v: Option<Decimal>) -> Value {
    v.map_or(Value::Null, |v| Value::String(money(v)))
}

fn revenue_weeks(conn: &Connection, market: Option<&str>, today: NaiveDate) -> Result<Vec<Value>> {
    let first =
        today - Duration::days(i64::from(today.weekday().num_days_from_monday()) + 7 * (WEEKS - 1));
    let mut weeks: BTreeMap<NaiveDate, [Decimal; 3]> = (0..WEEKS)
        .map(|i| (first + Duration::weeks(i), [Decimal::ZERO; 3]))
        .collect();
    let from = stamp(rome_start(first));
    let to = stamp(Utc::now().naive_utc() + Duration::days(1));
    let add = |a: &mut Decimal, b: Decimal| *a = a.checked_add(b).unwrap_or(Decimal::MAX);
    for o in counted_orders(conn, &from, &to, market)? {
        let monday = o.day - Duration::days(i64::from(o.day.weekday().num_days_from_monday()));
        let Some(week) = weeks.get_mut(&monday) else {
            continue;
        };
        if !o.share.is_zero() {
            if let Some(r) = o.revenue {
                add(&mut week[0], r);
            }
        }
        for l in &o.lines {
            if let Some(g) = l.gross {
                add(&mut week[if l.sealed { 2 } else { 1 }], g);
            }
        }
    }
    Ok(weeks
        .into_iter()
        .map(|(w, [total, singles, sealed])| {
            json!({"week_start": w.to_string(), "total": money(total),
                   "singles": money(singles), "sealed": money(sealed)})
        })
        .collect())
}

fn sum_of(conn: &Connection, sql: &str, args: &[String]) -> Result<i128> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params_from_iter(args.iter()), |r| r.get::<_, i64>(0))?;
    let mut total = 0i128;
    for r in rows {
        total += i128::from(r?);
    }
    Ok(total)
}

fn sell_through(
    conn: &Connection,
    current: (&Window, Bounds),
    prev: &Window,
) -> Result<(Option<String>, Option<String>)> {
    let stock = sum_of(conn, "SELECT quantity FROM collection_item", &[])?;
    let added = sum_of(
        conn,
        "SELECT quantity FROM collection_item WHERE datetime(created_at) >= ?1 AND datetime(created_at) < ?2",
        &[stamp(current.1 .0), stamp(current.1 .1)],
    )?;
    let (sold, sold_prev) = (current.0.sold(), prev.sold());
    let rate = |sold: i128, base: i128| (base > 0).then(|| pct(dec(sold), dec(base))).flatten();
    Ok((
        rate(sold, stock + sold),
        rate(sold_prev, (stock + sold - added).max(0) + sold_prev),
    ))
}

fn stock_by_set(conn: &Connection, market: Option<&str>) -> Result<Vec<Value>> {
    let sql = format!(
        "SELECT p.expansion_code, e.name, o.copies, o.price FROM ({}) o \
         JOIN collection_item ci ON ci.id = o.item_id JOIN printing p ON p.id = ci.printing_id \
         LEFT JOIN expansion e ON e.code = p.expansion_code",
        on_sale_sql(market.is_some())
    );
    let mut stmt = conn.prepare(&sql)?;
    let args: Vec<&str> = market.into_iter().collect();
    let rows = stmt.query_map(params_from_iter(args), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut sets: HashMap<String, (Option<String>, i128)> = HashMap::new();
    for r in rows {
        let (code, name, copies, price) = r?;
        let entry = sets.entry(code).or_default();
        entry.0 = name;
        entry.1 += i128::from(copies) * i128::from(price);
    }
    let mut top: Vec<_> = sets.into_iter().collect();
    top.sort_by(|a, b| b.1 .1.cmp(&a.1 .1).then_with(|| a.0.cmp(&b.0)));
    Ok(top
        .into_iter()
        .take(STOCK_SETS)
        .map(|(code, (name, value))| {
            let upper = code.to_uppercase();
            json!({"code": upper, "name": name.filter(|n| !n.is_empty()).unwrap_or_else(|| upper.clone()),
                   "value": money(dec(value))})
        })
        .collect())
}

fn order_alert(conn: &Connection, market: Option<&str>, today: NaiveDate) -> Result<Option<Value>> {
    let rows = to_pack_rows(conn, market)?;
    if rows.is_empty() {
        return Ok(None);
    }
    let (mut overdue, mut due_today) = (0, 0);
    for (paid, days, state) in &rows {
        if !OrderState::from_code(state).is_some_and(OrderState::is_open) {
            continue;
        }
        match due(due_by(paid.as_deref(), *days), today) {
            Some("overdue") => overdue += 1,
            Some("today") => due_today += 1,
            _ => {}
        }
    }
    let oldest = rows
        .iter()
        .filter_map(|(paid, ..)| local_date(paid.as_deref()))
        .min();
    let mut parts = Vec::new();
    if overdue > 0 {
        parts.push(format!("{overdue} overdue"));
    }
    parts.push(format!("{due_today} due today"));
    if let Some(day) = oldest {
        parts.push(format!(
            "oldest {}",
            plural(i128::from((today - day).num_days()), "day", None)
        ));
    }
    Ok(Some(json!({
        "kind": "orders_to_pack",
        "title": format!("{} to pack", plural(rows.len() as i128, "order", None)),
        "sub": parts.join(" · "),
        "href": "/mtg/orders?tab=to_pack",
        "tone": if overdue > 0 { "danger" } else { "warn" },
    })))
}

fn collection_alerts(conn: &Connection) -> Result<Vec<Value>> {
    let mut alerts = Vec::new();

    let mut stmt = conn.prepare(&format!(
        "SELECT l.market_price_cents, l.price_cents, l.quantity FROM listing l \
         WHERE {ACTIVE} AND l.market_price_cents > l.price_cents"
    ))?;
    let below: Vec<(i64, i64, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    if !below.is_empty() {
        let gaps = below
            .iter()
            .map(|(m, p, _)| {
                (Decimal::from(m - p) * Decimal::ONE_HUNDRED).checked_div(Decimal::from(*m))
            })
            .map(|g| g.unwrap_or_default())
            .fold(Decimal::ZERO, |a, b| a + b);
        let avg = (gaps / Decimal::from(below.len() as i64))
            .round_dp_with_strategy(1, RoundingStrategy::MidpointNearestEven);
        let euro: i128 = below
            .iter()
            .map(|(m, p, q)| i128::from(m - p) * i128::from(*q))
            .sum();
        alerts.push(json!({
            "kind": "below_market",
            "title": format!("{} below market", plural(below.len() as i128, "listing", None)),
            "sub": format!("avg −{avg:.1}% · €{} under market", money(dec(euro))),
            "href": "/mtg/sale?below_market=1", "tone": "warn",
        }));
    }

    let mut stmt = conn.prepare(&format!(
        "SELECT t.quantity, t.lot_code FROM ({}) t WHERE t.has_listing = 0 AND t.quantity > 0",
        items_sql()
    ))?;
    let unlisted: Vec<(i64, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let copies: i128 = unlisted.iter().map(|(q, _)| i128::from(*q)).sum();
    if copies > 0 {
        let mut sub = plural(unlisted.len() as i128, "item", None);
        let mut lots: BTreeMap<&str, i128> = BTreeMap::new();
        for (q, code) in &unlisted {
            if let Some(code) = code {
                *lots.entry(code).or_default() += i128::from(*q);
            }
        }
        if let Some((code, n)) = lots
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        {
            sub += &format!(" · {n} from {code}");
        }
        alerts.push(json!({
            "kind": "not_listed", "title": format!("{} not listed", plural(copies, "copy", Some("copies"))),
            "sub": sub, "href": "/mtg/inventory?view=not_listed", "tone": "info",
        }));
    }

    let mut stmt = conn.prepare(&format!(
        "SELECT t.quantity FROM ({}) t WHERE t.stale = 1",
        items_sql()
    ))?;
    let stale: Vec<i64> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    if !stale.is_empty() {
        let copies: i128 = stale.iter().map(|q| i128::from(*q)).sum();
        alerts.push(json!({
            "kind": "stale",
            "title": format!("{} unsold for {STALE_DAYS}+ days", plural(stale.len() as i128, "item", None)),
            "sub": plural(copies, "copy", Some("copies")),
            "href": "/mtg/inventory?view=stale", "tone": "info",
        }));
    }
    Ok(alerts)
}

fn location_alert(conn: &Connection) -> Result<Option<Value>> {
    let full: Vec<(String, i64, i64)> = locations::rows(conn, "")?
        .iter()
        .filter_map(|r| {
            let (capacity, used) = (r["capacity"].as_i64()?, r["used"].as_i64()?);
            (capacity > 0 && i128::from(used) * 100 >= FULL_PCT * i128::from(capacity)).then(|| {
                (
                    r["code"].as_str().unwrap_or_default().to_owned(),
                    used,
                    capacity,
                )
            })
        })
        .collect();
    let Some((first, ..)) = full.first() else {
        return Ok(None);
    };
    let href = if full.len() == 1 {
        format!("/mtg/inventory?location={first}")
    } else {
        "/mtg/locations".to_owned()
    };
    Ok(Some(json!({
        "kind": "locations_full",
        "title": format!("{} almost full", plural(full.len() as i128, "location", None)),
        "sub": full.iter().take(5).map(|(c, u, k)| format!("{c} {u}/{k}")).collect::<Vec<_>>().join(" · "),
        "href": href, "tone": "warn",
    })))
}

fn build(conn: &Connection, f: &Filters) -> Result<Value> {
    let now = Utc::now();
    let market = f.market.as_deref();
    let (current, prev) = period_bounds(&f.period, now.naive_utc());
    let window = Window::load(conn, current, market)?;
    let before = Window::load(conn, prev, market)?;

    let total = window.revenue();
    let orders = window.counted().count();
    let basket = total
        .filter(|_| orders > 0)
        .map(|t| t / Decimal::from(orders as i64));
    let lines: Vec<_> = window.counted().flat_map(|o| &o.lines).collect();
    let (gross, net) = profit(lines.iter().copied());
    let (st, st_prev) = sell_through(conn, (&window, current), &before)?;
    let revenue = money_opt(total);
    let revenue_prev = money_opt(before.revenue());
    let basket = money_opt(basket);
    let gross_json = money_opt(gross);
    let today = now.with_timezone(&chrono_tz::Europe::Rome).date_naive();

    let mut alerts: Vec<Value> = Vec::new();
    alerts.extend(order_alert(conn, market, today)?);
    alerts.extend(collection_alerts(conn)?);
    alerts.extend(location_alert(conn)?);

    Ok(json!({
        "period": f.period,
        "revenue": revenue,
        "revenue_prev": revenue_prev,
        "orders": orders,
        "avg_basket": basket,
        "net_sales": if lines.is_empty() { Value::Null } else { Value::String(money(net)) },
        "gross_profit": gross_json,
        "gross_margin_pct": gross.and_then(|g| pct(g, net)),
        "revenue_weeks": revenue_weeks(conn, market, today)?,
        "revenue_30d": revenue,
        "revenue_prev_30d": revenue_prev,
        "orders_30d": orders,
        "avg_basket_30d": basket,
        "gross_profit_30d": gross_json,
        "sell_through": st,
        "sell_through_prev": st_prev,
        "stock_by_set": stock_by_set(conn, market)?,
        "alerts": alerts,
    }))
}

/// `GET /api/overview/`.
pub async fn overview(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> std::result::Result<Json<Value>, ApiError> {
    let filters = parse_filters(&params)?;
    let body = blocking(&state, move |conn| Ok(build(conn, &filters)?)).await?;
    Ok(Json(body))
}
