//! The sales report (`ledger/api/reports.py`): the orders paid in a range of Rome days, canceled and merged ones
//! left out, with their net, fee and postage shared over their lines by value, and the profit those lines made.
//!
//! Amounts are exact decimals in cents (as Django's `Decimal`); a product that no decimal can hold saturates
//! instead of failing, so that absurd quantities never make a report fail.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::{json, Value};

use crate::collection::query::{decimal, param, rome_midnight};
use crate::orders::shipments::local_date;
use crate::Result;

pub const TOP_SETS: usize = 50;
pub const CSV_COLUMNS: [&str; 8] = [
    "name",
    "code",
    "game",
    "units",
    "net_sales",
    "profit",
    "margin_pct",
    "days_to_sell",
];
const MARKETS: [&str; 2] = ["cm", "ct"];

// ---- saturating decimal arithmetic ----

// Absurd values beyond `Decimal::MAX` saturate instead of panicking: a report never fails on them.
fn saturated(negative: bool) -> Decimal {
    if negative {
        Decimal::MIN
    } else {
        Decimal::MAX
    }
}

fn add(a: Decimal, b: Decimal) -> Decimal {
    a.checked_add(b)
        .unwrap_or_else(|| saturated(b.is_sign_negative()))
}

fn sub(a: Decimal, b: Decimal) -> Decimal {
    a.checked_sub(b)
        .unwrap_or_else(|| saturated(b.is_sign_positive()))
}

fn mul(a: Decimal, b: Decimal) -> Decimal {
    a.checked_mul(b)
        .unwrap_or_else(|| saturated(a.is_sign_negative() != b.is_sign_negative()))
}

fn div(a: Decimal, b: Decimal) -> Decimal {
    a.checked_div(b).unwrap_or(Decimal::ZERO)
}

fn total<I: IntoIterator<Item = Decimal>>(values: I) -> Decimal {
    values.into_iter().fold(Decimal::ZERO, add)
}

/// Cents as `12.34` (half-even like Python's `format(Decimal, ".2f")`).
pub fn money(cents: Decimal) -> String {
    let whole = cents
        .round_dp_with_strategy(0, RoundingStrategy::MidpointNearestEven)
        .to_i128()
        .unwrap_or(0);
    let sign = if whole < 0 { "-" } else { "" };
    let abs = whole.unsigned_abs();
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

fn money_json(cents: Option<Decimal>) -> Value {
    cents.map_or(Value::Null, |c| Value::String(money(c)))
}

/// `part / whole` as a percentage with one decimal; None when `whole` is zero.
pub fn pct(part: Decimal, whole: Decimal) -> Option<String> {
    if whole.is_zero() {
        return None;
    }
    let value = mul(div(part, whole), Decimal::ONE_HUNDRED)
        .round_dp_with_strategy(1, RoundingStrategy::MidpointNearestEven);
    Some(format!("{value:.1}"))
}

fn pct_json(part: Decimal, whole: Decimal) -> Value {
    pct(part, whole).map_or(Value::Null, Value::String)
}

// ---- the orders of a range ----

/// A line of a counted order: its share of the order's net and what its copies cost.
#[derive(Debug, Clone)]
pub struct Line {
    pub quantity: i64,
    /// The line's share of the order's net, in cents.
    pub net: Decimal,
    pub cost_cents: Option<i64>,
    /// Lower-case expansion code of the printing.
    pub expansion: String,
    pub listed_at: Option<DateTime<Utc>>,
    /// Price x quantity in cents; None when the line has no price.
    pub gross: Option<Decimal>,
    /// The line's printing is a sealed product.
    pub sealed: bool,
}

impl Line {
    /// What the line's copies cost, in cents: 0 for an item without a cost.
    pub fn goods(&self) -> Decimal {
        mul(
            Decimal::from(self.cost_cents.unwrap_or(0)),
            Decimal::from(self.quantity),
        )
    }

    pub fn profit(&self) -> Decimal {
        sub(self.net, self.goods())
    }
}

/// An order as counted in a report: its share of net, fee and postage (cents) and its counted lines.
#[derive(Debug, Clone)]
pub struct Counted {
    pub order_id: i64,
    pub market: String,
    /// Upper-case country code, "" when unknown.
    pub country: String,
    pub net: Decimal,
    pub fee: Decimal,
    pub postage: Decimal,
    /// The share of the order's value in its counted lines.
    pub share: Decimal,
    /// The order's total (cents) x `share`; None when the order has no total.
    pub revenue: Option<Decimal>,
    pub lines: Vec<Line>,
    pub paid_at: DateTime<Utc>,
    /// The Rome day of the payment.
    pub day: NaiveDate,
}

/// `(gross profit, net of the lines)`: `(None, 0)` without lines.
pub fn profit<'a>(lines: impl IntoIterator<Item = &'a Line>) -> (Option<Decimal>, Decimal) {
    let mut count = 0;
    let (mut gross, mut net) = (Decimal::ZERO, Decimal::ZERO);
    for l in lines {
        count += 1;
        gross = add(gross, l.profit());
        net = add(net, l.net);
    }
    ((count > 0).then_some(gross), net)
}

/// `[from, to)` in UTC (as SQLite's `datetime()` writes it) of the Rome days `start..=to`.
pub fn day_range(start: NaiveDate, to: NaiveDate) -> (String, String) {
    (
        rome_midnight(start, 0).unwrap_or_else(|| "0001-01-01 00:00:00".into()),
        rome_midnight(to, 1).unwrap_or_else(|| "9999-12-31 23:59:59".into()),
    )
}

struct RawOrder {
    id: i64,
    market: String,
    country: String,
    total: Option<i64>,
    net: Option<i64>,
    fee: Option<i64>,
    postage: Option<i64>,
    paid_at: DateTime<Utc>,
}

/// `(cost, expansion code, listed_at, sealed)` of a line's item.
type RawItem = (Option<i64>, String, Option<DateTime<Utc>>, bool);

struct RawLine {
    quantity: i64,
    price: Option<i64>,
    /// The line's item; None when the listing is gone.
    item: Option<RawItem>,
}

fn instant(moment: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(moment)
        .ok()
        .map(|m| m.with_timezone(&Utc))
}

/// The orders of the filter (an SQL condition on `o`, with its arguments), counted for Magic: an order counts
/// when one of its lines has a listing, for the share of its value in those lines (evenly when no line has a
/// price). Lines without a listing belong to no game.
///
/// `filter` is an internal SQL fragment (never user text): it may reference only the alias `o` (the order).
pub(crate) fn counted_with(
    conn: &Connection,
    filter: &str,
    args: Vec<Sql>,
) -> Result<Vec<Counted>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT o.id, o.market, o.ship_country_code, o.total_cents, o.net_cents, o.market_fee_cents, \
                s.postage_cost_cents, o.paid_at \
         FROM \"order\" o LEFT JOIN shipment s ON s.order_id = o.id \
         WHERE {filter} ORDER BY o.paid_at, o.id"
    ))?;
    let raw = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut orders = Vec::new();
    for (id, market, country, total, net, fee, postage, paid) in raw {
        let Some(paid) = paid else { continue };
        let paid_at = instant(&paid).ok_or_else(|| {
            crate::Error::Source(format!("order {id}: unreadable paid_at '{paid}'"))
        })?;
        orders.push(RawOrder {
            id,
            market,
            country,
            total,
            net,
            fee,
            postage,
            paid_at,
        });
    }

    let mut stmt = conn.prepare(&format!(
        "SELECT oi.order_id, oi.quantity, oi.price_cents, l.id, ci.cost_cents, p.expansion_code, l.listed_at, p.kind \
         FROM order_item oi JOIN \"order\" o ON o.id = oi.order_id \
         LEFT JOIN listing l ON l.id = oi.listing_id \
         LEFT JOIN collection_item ci ON ci.id = l.item_id \
         LEFT JOIN printing p ON p.id = ci.printing_id \
         WHERE {filter} ORDER BY oi.id"
    ))?;
    let mut lines: HashMap<i64, Vec<RawLine>> = HashMap::new();
    let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
        let listed: Option<i64> = r.get(3)?;
        let item = match listed {
            Some(_) => Some((
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                r.get::<_, Option<String>>(6)?.and_then(|m| instant(&m)),
                r.get::<_, Option<String>>(7)?.as_deref() == Some("sealed"),
            )),
            None => None,
        };
        Ok((
            r.get::<_, i64>(0)?,
            RawLine {
                quantity: r.get(1)?,
                price: r.get(2)?,
                item,
            },
        ))
    })?;
    for row in rows {
        let (order, line) = row?;
        lines.entry(order).or_default().push(line);
    }

    let mut out = Vec::new();
    for o in orders {
        let items = lines.remove(&o.id).unwrap_or_default();
        let values: Vec<Decimal> = items
            .iter()
            .map(|i| {
                mul(
                    Decimal::from(i.price.unwrap_or(0)),
                    Decimal::from(i.quantity),
                )
            })
            .collect();
        let whole = total(values.iter().copied());
        let share_of = |i: usize| {
            if whole.is_zero() {
                div(Decimal::ONE, Decimal::from(items.len() as i64))
            } else {
                div(values[i], whole)
            }
        };
        let net = match (o.net, o.total) {
            (Some(n), _) => Decimal::from(n),
            (None, Some(t)) => Decimal::from(t.saturating_sub(o.fee.unwrap_or(0))),
            _ => Decimal::ZERO,
        };
        let keep: Vec<usize> = (0..items.len())
            .filter(|&i| items[i].item.is_some())
            .collect();
        if keep.is_empty() {
            continue;
        }
        let share = total(keep.iter().map(|&i| share_of(i)));
        out.push(Counted {
            order_id: o.id,
            market: o.market,
            country: o.country.to_uppercase(),
            net: mul(net, share),
            fee: mul(Decimal::from(o.fee.unwrap_or(0)), share),
            postage: mul(Decimal::from(o.postage.unwrap_or(0)), share),
            share,
            revenue: o.total.map(|t| mul(Decimal::from(t), share)),
            lines: keep
                .iter()
                .map(|&i| {
                    let (cost, expansion, listed, sealed) = items[i].item.clone().unwrap();
                    Line {
                        quantity: items[i].quantity,
                        net: mul(net, share_of(i)),
                        cost_cents: cost,
                        expansion,
                        listed_at: listed,
                        gross: items[i].price.map(|_| values[i]),
                        sealed,
                    }
                })
                .collect(),
            paid_at: o.paid_at,
            day: local_date(Some(&o.paid_at.to_rfc3339())).unwrap_or_default(),
        });
    }
    Ok(out)
}

/// The orders paid in `[from, to)` (UTC as `day_range` writes it), canceled and merged ones left out; `market`
/// restricts them to one market.
pub fn counted_orders(
    conn: &Connection,
    from: &str,
    to: &str,
    market: Option<&str>,
) -> Result<Vec<Counted>> {
    let mut filter =
        "o.state NOT IN ('canceled','closed') AND datetime(o.paid_at) >= ? AND datetime(o.paid_at) < ?"
            .to_owned();
    let mut args = vec![Sql::Text(from.to_owned()), Sql::Text(to.to_owned())];
    if let Some(m) = market.filter(|m| !m.is_empty()) {
        filter.push_str(" AND o.market = ?");
        args.push(Sql::Text(m.to_owned()));
    }
    counted_with(conn, &filter, args)
}

// ---- the sets table ----

#[derive(Debug, Clone)]
pub struct SetRow {
    pub name: String,
    pub code: String,
    pub units: i128,
    pub net: Decimal,
    pub profit: Option<Decimal>,
    pub margin_pct: Option<String>,
    pub days_to_sell: Option<f64>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Text(String),
    Num(Decimal),
}

/// Cents as euros: the table filters take the amounts the page shows.
fn euros(cents: Decimal) -> Decimal {
    cents / Decimal::ONE_HUNDRED
}

type ColumnKey = fn(&SetRow) -> Option<Key>;

const SET_COLUMNS: [(&str, bool, ColumnKey); 6] = [
    ("set", false, |r| Some(Key::Text(r.name.clone()))),
    ("units", true, |r| {
        Some(Key::Num(Decimal::from_i128_with_scale(
            r.units.min(Decimal::MAX.to_i128().unwrap()),
            0,
        )))
    }),
    ("sales", true, |r| Some(Key::Num(euros(r.net)))),
    ("profit", true, |r| r.profit.map(|p| Key::Num(euros(p)))),
    ("margin", true, |r| {
        r.margin_pct
            .as_deref()
            .and_then(|m| m.parse().ok())
            .map(Key::Num)
    }),
    ("days", true, |r| {
        r.days_to_sell.and_then(Decimal::from_f64).map(Key::Num)
    }),
];

/// Every set of the counted orders by net sales; `params` filter and order the table by column.
pub fn sets(
    conn: &Connection,
    counted: &[Counted],
    params: &HashMap<String, String>,
) -> Result<Vec<SetRow>> {
    let mut groups: BTreeMap<String, Vec<(&Counted, &Line)>> = BTreeMap::new();
    for c in counted {
        for l in &c.lines {
            groups
                .entry(l.expansion.to_uppercase())
                .or_default()
                .push((c, l));
        }
    }
    let mut names = HashMap::new();
    let mut stmt = conn.prepare("SELECT upper(code), name FROM expansion")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (code, name) = row?;
        names.insert(code, name);
    }
    let mut rows = Vec::new();
    for (code, pairs) in groups {
        let lines = pairs.iter().map(|(_, l)| *l);
        let (gross, lines_net) = profit(lines.clone());
        let days: Vec<f64> = pairs
            .iter()
            .filter_map(|(c, l)| {
                l.listed_at
                    .map(|at| (c.paid_at - at).num_milliseconds() as f64 / 86_400_000.0)
            })
            .collect();
        rows.push(SetRow {
            name: names
                .get(&code)
                .cloned()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    if code.is_empty() {
                        "—".into()
                    } else {
                        code.clone()
                    }
                }),
            code,
            units: lines.clone().map(|l| l.quantity as i128).sum(),
            net: total(lines.map(|l| l.net)),
            profit: gross,
            margin_pct: gross.and_then(|g| pct(g, lines_net)),
            days_to_sell: (!days.is_empty()).then(|| {
                let avg = (days.iter().sum::<f64>() / days.len() as f64).max(0.0);
                (avg * 10.0).round_ties_even() / 10.0
            }),
        });
    }
    Ok(apply_columns(rows, params))
}

/// The column filters (`set` text; `<col>_min`/`<col>_max` numbers) and `ordering` of the table.
fn apply_columns(mut rows: Vec<SetRow>, params: &HashMap<String, String>) -> Vec<SetRow> {
    rows.sort_by(|a, b| b.net.cmp(&a.net).then_with(|| a.name.cmp(&b.name)));
    let text = param(params, "set").to_lowercase();
    if !text.is_empty() {
        rows.retain(|r| {
            r.name.to_lowercase().contains(&text) || r.code.to_lowercase().contains(&text)
        });
    }
    for (name, numeric, key) in SET_COLUMNS {
        if !numeric {
            continue;
        }
        let low = decimal(param(params, &format!("{name}_min")));
        let high = decimal(param(params, &format!("{name}_max")));
        if let Some(low) = low {
            rows.retain(|r| matches!(key(r), Some(Key::Num(v)) if v >= low));
        }
        if let Some(high) = high {
            rows.retain(|r| matches!(key(r), Some(Key::Num(v)) if v <= high));
        }
    }
    let ordering = param(params, "ordering");
    let (descending, column) = match ordering.strip_prefix('-') {
        Some(c) => (true, c),
        None => (false, ordering),
    };
    if let Some((_, _, key)) = SET_COLUMNS.iter().find(|(n, ..)| *n == column) {
        let (mut present, missing): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|r| key(r).is_some());
        let keyed = |r: &SetRow| match key(r) {
            Some(Key::Text(t)) => Key::Text(t.to_lowercase()),
            other => other.unwrap(),
        };
        present.sort_by(|a, b| {
            let o = keyed(a).cmp(&keyed(b));
            if descending {
                o.reverse()
            } else {
                o
            }
        });
        present.extend(missing);
        return present;
    }
    rows
}

impl SetRow {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name, "code": self.code, "game": "mtg",
            "units": self.units.min(i64::MAX as i128) as i64,
            "net_sales": money(self.net), "profit": money_json(self.profit),
            "margin_pct": self.margin_pct, "days_to_sell": self.days_to_sell,
        })
    }
}

// ---- the report ----

fn weeks(counted: &[Counted], start: NaiveDate, to: NaiveDate) -> Vec<Value> {
    let monday = |d: NaiveDate| {
        d.checked_sub_signed(Duration::days(d.weekday().num_days_from_monday() as i64))
            .unwrap_or(d)
    };
    let mut buckets: BTreeMap<NaiveDate, Vec<&Counted>> = BTreeMap::new();
    let mut week = monday(start);
    while week <= to {
        buckets.insert(week, Vec::new());
        match week.checked_add_signed(Duration::weeks(1)) {
            Some(next) => week = next,
            None => break,
        }
    }
    for c in counted {
        buckets.entry(monday(c.day)).or_default().push(c);
    }
    buckets
        .into_iter()
        .map(|(week, cs)| {
            let (gross, _) = profit(cs.iter().flat_map(|c| c.lines.iter()));
            json!({"week_start": week.to_string(),
                   "net_sales": money(total(cs.iter().map(|c| c.net))),
                   "profit": money_json(gross)})
        })
        .collect()
}

fn by_market(counted: &[Counted], whole: Decimal) -> Vec<Value> {
    MARKETS
        .iter()
        .map(|market| {
            let cs: Vec<&Counted> = counted.iter().filter(|c| c.market == *market).collect();
            let net = total(cs.iter().map(|c| c.net));
            let (gross, lines_net) = profit(cs.iter().flat_map(|c| c.lines.iter()));
            json!({"market": market, "share_pct": pct_json(net, whole), "net_sales": money(net),
                   "orders": cs.len(), "fees": money(total(cs.iter().map(|c| c.fee))),
                   "margin_pct": gross.map_or(Value::Null, |g| pct_json(g, lines_net))})
        })
        .collect()
}

fn by_country(counted: &[Counted]) -> Vec<Value> {
    let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
    for c in counted {
        *counts.entry(c.country.as_str()).or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    counts
        .into_iter()
        .map(|(code, n)| {
            json!({"code": code, "orders": n,
                   "share_pct": pct_json(Decimal::from(n), Decimal::from(counted.len() as i64))})
        })
        .collect()
}

/// The report of the Rome days `start..=to` (see the module docs of `reports.py` for what is counted).
pub fn report(
    conn: &Connection,
    start: NaiveDate,
    to: NaiveDate,
    market: Option<&str>,
    params: &HashMap<String, String>,
) -> Result<Value> {
    let (from_utc, to_utc) = day_range(start, to);
    let counted = counted_orders(conn, &from_utc, &to_utc, market)?;
    let days = (to - start).num_days() + 1;
    let prev_to = start.pred_opt().unwrap_or(start);
    let prev_from = prev_to
        .checked_sub_signed(Duration::days(days - 1))
        .unwrap_or(NaiveDate::MIN);
    let (prev_start_utc, prev_end_utc) = day_range(prev_from, prev_to);
    let prev = counted_orders(conn, &prev_start_utc, &prev_end_utc, market)?;

    let net = total(counted.iter().map(|c| c.net));
    let lines: Vec<&Line> = counted.iter().flat_map(|c| c.lines.iter()).collect();
    let (gross, _) = profit(lines.iter().copied());
    let postage = total(counted.iter().map(|c| c.postage));
    let goods = total(lines.iter().map(|l| l.goods()));
    let costed = total(
        lines
            .iter()
            .filter(|l| l.cost_cents.is_some())
            .map(|l| l.net),
    );
    let mut table = sets(conn, &counted, params)?;
    table.truncate(TOP_SETS);
    Ok(json!({
        "range": {"from": start.to_string(), "to": to.to_string(),
                  "prev_from": prev_from.to_string(), "prev_to": prev_to.to_string()},
        "kpis": {
            "net_sales": money(net),
            "net_sales_prev": money(total(prev.iter().map(|c| c.net))),
            "gross_profit": money_json(gross),
            "profit_coverage_pct": gross.map_or(Value::Null, |_| pct_json(costed, net)),
            "orders": counted.len(),
            "avg_basket": if counted.is_empty() { Value::Null }
                else { Value::String(money(div(net, Decimal::from(counted.len() as i64)))) },
            "fees": money(total(counted.iter().map(|c| c.fee))),
            "postage": money(postage),
            "cost_of_goods": money(goods),
            "net_profit": money(sub(sub(net, postage), goods)),
        },
        "weeks": weeks(&counted, start, to),
        "by_market": by_market(&counted, net),
        "by_set": table.iter().map(SetRow::to_json).collect::<Vec<_>>(),
        "by_country": by_country(&counted),
    }))
}

/// Every set of the range as CSV rows (`CSV_COLUMNS`), unfiltered.
pub fn sets_csv_rows(
    conn: &Connection,
    start: NaiveDate,
    to: NaiveDate,
    market: Option<&str>,
) -> Result<Vec<Vec<String>>> {
    let (from_utc, to_utc) = day_range(start, to);
    let counted = counted_orders(conn, &from_utc, &to_utc, market)?;
    let rows = sets(conn, &counted, &HashMap::new())?;
    Ok(rows
        .iter()
        .map(|r| {
            vec![
                r.name.clone(),
                r.code.clone(),
                "mtg".into(),
                r.units.to_string(),
                money(r.net),
                r.profit.map(money).unwrap_or_default(),
                r.margin_pct.clone().unwrap_or_default(),
                r.days_to_sell.map(|d| format!("{d:?}")).unwrap_or_default(),
            ]
        })
        .collect())
}
