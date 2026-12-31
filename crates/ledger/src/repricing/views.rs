//! What the repricing API shows: the preview of the rules, the runs and their changes, the ad-hoc prices. Table
//! columns sort and filter as `ledger/api/columns.py` of CardLedger does (a value that does not parse is
//! ignored, never an error).

use std::cmp::Ordering;
use std::collections::HashMap;

use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};

use super::repricer::{AdhocLine, Proposal};
use crate::collection::query::{
    add_range, day, enum_values, param, range, rome_midnight, text, Where,
};
use crate::domain::{Condition, Language, Market};
use crate::money;
use crate::search::{page_of, PAGE_SIZE};
use crate::Result;

fn cents(v: Option<i64>) -> Value {
    money::to_api(v).map_or(Value::Null, Value::String)
}

/// Money of any size (cents as `i128`) as `12.34`.
fn money_wide(c: i128) -> String {
    let sign = if c < 0 { "-" } else { "" };
    let abs = c.unsigned_abs();
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

// ---- the changes of a preview or a run ----

/// One price change, proposed (preview) or stored (a run's).
#[derive(Debug, Clone)]
pub struct ChangeRow {
    /// The base order: the proposal's place, or the stored id.
    pub id: i64,
    pub listing_id: Option<i64>,
    pub item_id: Option<i64>,
    pub name: String,
    pub set_code: String,
    pub condition: String,
    pub language: String,
    pub foil: bool,
    pub market: Market,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub rule: Option<String>,
    pub floor_rule: Option<String>,
    pub blocked: bool,
}

impl ChangeRow {
    pub fn to_json(&self) -> Value {
        json!({
            "listing_id": self.listing_id, "item_id": self.item_id, "name": self.name, "set_code": self.set_code,
            "condition": self.condition, "language": self.language, "foil": self.foil,
            "market": self.market.code(), "from": cents(self.from), "to": cents(self.to),
            "rule": self.rule, "floor_rule": self.floor_rule, "blocked_by_floor": self.blocked,
        })
    }

    fn of_proposal(index: usize, p: &Proposal) -> Option<ChangeRow> {
        Some(ChangeRow {
            id: index as i64,
            listing_id: Some(p.listing_id),
            item_id: Some(p.item_id),
            name: p.name.clone(),
            set_code: p.set_code.to_uppercase(),
            condition: p.condition.clone(),
            language: p.language.clone(),
            foil: p.foil,
            market: p.market,
            from: p.old,
            to: Some(p.new_price()?),
            rule: p.outcome.rule.as_ref().map(|r| r.name.clone()),
            floor_rule: p.outcome.floor_rule.as_ref().map(|r| r.name.clone()),
            blocked: p.outcome.blocked_by_floor,
        })
    }
}

/// The changes the proposals make, in the rules' order.
pub fn moved(proposals: &[Proposal]) -> Vec<ChangeRow> {
    proposals
        .iter()
        .enumerate()
        .filter_map(|(i, p)| ChangeRow::of_proposal(i, p))
        .collect()
}

pub fn totals(proposals: &[Proposal]) -> Value {
    let moved: Vec<&Proposal> = proposals
        .iter()
        .filter(|p| p.new_price().is_some())
        .collect();
    let repriced: Vec<(i64, i64, i64)> = moved
        .iter()
        .filter_map(|p| Some((p.old?, p.new_price()?, p.quantity)))
        .collect();
    let delta: i128 = repriced
        .iter()
        .map(|&(o, n, q)| (n as i128 - o as i128) * q as i128)
        .sum();
    let by_market: serde_json::Map<String, Value> = Market::ALL
        .iter()
        .map(|m| {
            (
                m.code().to_owned(),
                json!(moved.iter().filter(|p| p.market == *m).count()),
            )
        })
        .collect();
    json!({
        "changes": moved.len(),
        "raised": repriced.iter().filter(|(o, n, _)| n > o).count(),
        "lowered": repriced.iter().filter(|(o, n, _)| n < o).count(),
        "value_delta": money_wide(delta),
        "blocked": proposals.iter().filter(|p| p.outcome.blocked_by_floor).count(),
        "by_market": by_market,
    })
}

/// The `n` biggest moves of listings that had a price.
pub fn biggest(proposals: &[Proposal], n: usize) -> Vec<Value> {
    let mut moved: Vec<(&Proposal, i64, i64)> = proposals
        .iter()
        .filter_map(|p| Some((p, p.old?, p.new_price()?)))
        .collect();
    moved.sort_by_key(|&(_, o, nw)| std::cmp::Reverse((nw as i128 - o as i128).abs()));
    moved
        .into_iter()
        .take(n)
        .map(|(p, o, nw)| {
            json!({
                "listing_id": p.listing_id, "name": p.name, "set_code": p.set_code.to_uppercase(),
                "condition": p.condition, "foil": p.foil, "market": p.market.code(),
                "from": cents(Some(o)), "to": cents(Some(nw)),
            })
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Enum,
    Number,
}

struct Column {
    name: &'static str,
    kind: Kind,
    sort: bool,
}

const fn col(name: &'static str, kind: Kind, sort: bool) -> Column {
    Column { name, kind, sort }
}

const CHANGE_COLUMNS: [Column; 11] = [
    col("name", Kind::Text, true),
    col("q", Kind::Text, false),
    col("set", Kind::Enum, false),
    col("cond", Kind::Enum, false),
    col("lang", Kind::Enum, false),
    col("foil", Kind::Enum, false),
    col("market", Kind::Enum, true),
    col("old", Kind::Number, true),
    col("new", Kind::Number, true),
    col("rule", Kind::Text, true),
    col("blocked", Kind::Enum, false),
];

enum Key {
    None,
    Text(String),
    Cents(i64),
}

fn flag(b: bool) -> Key {
    Key::Text(if b { "1" } else { "0" }.into())
}

fn key(row: &ChangeRow, column: &str) -> Key {
    let text = |s: &str| Key::Text(s.to_owned());
    match column {
        "name" => text(&row.name),
        "set" => text(&row.set_code),
        "cond" => text(&row.condition),
        "lang" => text(&row.language),
        "foil" => flag(row.foil),
        "market" => text(row.market.code()),
        "old" => row.from.map_or(Key::None, Key::Cents),
        "new" => row.to.map_or(Key::None, Key::Cents),
        "rule" => match row.rule.as_deref() {
            Some(r) if !r.is_empty() => text(r),
            _ => Key::None,
        },
        "blocked" => flag(row.blocked),
        _ => Key::None,
    }
}

fn allowed(column: &str, value: &str) -> bool {
    match column {
        "cond" => Condition::from_code(value).is_some(),
        "lang" => Language::from_code(value).is_some(),
        "market" => Market::from_code(value).is_some(),
        "foil" => matches!(value, "1" | "0"),
        "blocked" => value == "1",
        _ => true,
    }
}

fn matches_filters(row: &ChangeRow, params: &HashMap<String, String>) -> bool {
    for column in &CHANGE_COLUMNS {
        match column.kind {
            Kind::Enum => {
                let values = enum_values(params, column.name, |v| allowed(column.name, v));
                if values.is_empty() {
                    continue;
                }
                let Key::Text(v) = key(row, column.name) else {
                    return false;
                };
                let fold = column.name == "set";
                if !values.iter().any(|a| {
                    if fold {
                        a.to_lowercase() == v.to_lowercase()
                    } else {
                        *a == v
                    }
                }) {
                    return false;
                }
            }
            Kind::Text => {
                let term = param(params, column.name).to_lowercase();
                if term.is_empty() {
                    continue;
                }
                if column.name == "q" {
                    if !(row.name.to_lowercase().contains(&term)
                        || row.set_code.to_lowercase().contains(&term))
                    {
                        return false;
                    }
                } else {
                    match key(row, column.name) {
                        Key::Text(v) if v.to_lowercase().contains(&term) => {}
                        _ => return false,
                    }
                }
            }
            Kind::Number => {
                let (low, high) = range(params, column.name, 100);
                for (bound, up) in [(low, false), (high, true)] {
                    let Some(bound) = bound else { continue };
                    match key(row, column.name) {
                        Key::Cents(c) if (if up { c <= bound } else { c >= bound }) => {}
                        _ => return false,
                    }
                }
            }
        }
    }
    true
}

/// The validated `ordering` of a column the table sorts by: (column, descending).
fn ordering<'a>(
    params: &'a HashMap<String, String>,
    columns: &[(&'a str, bool)],
) -> Option<(&'a str, bool)> {
    let value = param(params, "ordering");
    let (descending, name) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    columns
        .iter()
        .find(|(c, sortable)| *c == name && *sortable)
        .map(|(c, _)| (*c, descending))
}

fn compare(a: &Key, b: &Key) -> Ordering {
    match (a, b) {
        (Key::Text(a), Key::Text(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
        (Key::Cents(a), Key::Cents(b)) => a.cmp(b),
        _ => Ordering::Equal,
    }
}

/// Filters and orders the changes: `by_default` is the order without `?ordering` (and the tie-break of the
/// base order is the row id).
pub fn arrange(
    mut rows: Vec<ChangeRow>,
    params: &HashMap<String, String>,
    by_default: bool,
) -> Vec<ChangeRow> {
    rows.retain(|r| matches_filters(r, params));
    rows.sort_by_key(|r| r.id);
    let sortable: Vec<(&str, bool)> = CHANGE_COLUMNS.iter().map(|c| (c.name, c.sort)).collect();
    match ordering(params, &sortable) {
        None => {
            if by_default {
                rows.sort_by(|a, b| {
                    a.name
                        .to_lowercase()
                        .cmp(&b.name.to_lowercase())
                        .then(a.market.code().cmp(b.market.code()))
                });
            }
            rows
        }
        Some((column, descending)) => {
            let (mut present, missing): (Vec<_>, Vec<_>) = rows
                .into_iter()
                .partition(|r| !matches!(key(r, column), Key::None));
            present.sort_by(|a, b| {
                let o = compare(&key(a, column), &key(b, column));
                if descending {
                    o.reverse()
                } else {
                    o
                }
            });
            present.extend(missing);
            present
        }
    }
}

/// One page of `rows` as `{results, count, page, num_pages}` fields.
pub fn paged(rows: &[ChangeRow], page: Option<&str>) -> Value {
    let (number, num_pages) = page_of(page, rows.len(), PAGE_SIZE);
    let start = (number - 1) * PAGE_SIZE;
    let results: Vec<Value> = rows
        .iter()
        .skip(start)
        .take(PAGE_SIZE)
        .map(ChangeRow::to_json)
        .collect();
    json!({"results": results, "count": rows.len(), "page": number, "num_pages": num_pages})
}

// ---- runs ----

fn run_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>("id")?, "started_at": r.get::<_, String>("started_at")?,
        "finished_at": r.get::<_, Option<String>>("finished_at")?, "trigger": r.get::<_, String>("trigger")?,
        "dry_run": r.get::<_, bool>("dry_run")?, "changes": r.get::<_, i64>("changes")?,
        "raised": r.get::<_, i64>("raised")?, "lowered": r.get::<_, i64>("lowered")?,
        "value_delta": cents(Some(r.get("value_delta_cents")?)), "blocked": r.get::<_, i64>("blocked")?,
    }))
}

const RUN_COLUMNS: &str = "id, started_at, finished_at, trigger, dry_run, changes, raised, lowered, value_delta_cents, blocked";

/// The runs, newest first unless `?ordering`, filtered by the history's column params.
pub fn runs(conn: &Connection, params: &HashMap<String, String>) -> Result<Vec<Value>> {
    let mut w = Where::default();
    let triggers = enum_values(params, "trigger", |v| {
        crate::domain::RunTrigger::from_code(v).is_some()
    });
    if !triggers.is_empty() {
        w.add(
            format!(
                "trigger IN ({})",
                crate::collection::query::marks(triggers.len())
            ),
            triggers.iter().map(|t| text(t)),
        );
    }
    for (name, column, scale) in [
        ("changes", "changes", 1),
        ("raised", "raised", 1),
        ("lowered", "lowered", 1),
        ("delta", "value_delta_cents", 100),
        ("blocked", "blocked", 1),
    ] {
        add_range(&mut w, column, range(params, name, scale));
    }
    if let Some(from) = day(params, "started_from").and_then(|d| rome_midnight(d, 0)) {
        w.add("datetime(started_at) >= ?", [Sql::Text(from)]);
    }
    if let Some(to) = day(params, "started_to").and_then(|d| rome_midnight(d, 1)) {
        w.add("datetime(started_at) < ?", [Sql::Text(to)]);
    }
    let sortable = [
        ("started", "datetime(started_at)"),
        ("changes", "changes"),
        ("raised", "raised"),
        ("lowered", "lowered"),
        ("delta", "value_delta_cents"),
        ("blocked", "blocked"),
    ];
    let names: Vec<(&str, bool)> = sortable.iter().map(|(n, _)| (*n, true)).collect();
    let order = match ordering(params, &names) {
        Some((name, descending)) => {
            let expr = sortable.iter().find(|(n, _)| *n == name).unwrap().1;
            format!(
                "{expr} {} NULLS LAST, id DESC",
                if descending { "DESC" } else { "ASC" }
            )
        }
        None => "datetime(started_at) DESC, id DESC".to_owned(),
    };
    let sql = format!(
        "SELECT {RUN_COLUMNS} FROM repricing_run{} ORDER BY {order}",
        w.sql(None)
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(w.params.iter()), run_json)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// One run's fields and its stored changes; `None` when there is no such run.
pub fn run_with_changes(conn: &Connection, id: i64) -> Result<Option<(Value, Vec<ChangeRow>)>> {
    use rusqlite::OptionalExtension;
    let run = conn
        .query_row(
            &format!("SELECT {RUN_COLUMNS} FROM repricing_run WHERE id = ?1"),
            [id],
            run_json,
        )
        .optional()?;
    let Some(run) = run else { return Ok(None) };
    let mut stmt = conn.prepare(
        "SELECT c.id, c.listing_id, c.item_pk, c.name, c.set_code, c.condition, c.language, c.foil, c.market, \
         c.old_price_cents, c.new_price_cents, COALESCE(r.name, c.rule_name), COALESCE(f.name, c.floor_rule_name), \
         c.blocked_by_floor FROM repricing_change c LEFT JOIN repricing_rule r ON r.id = c.rule_id \
         LEFT JOIN repricing_rule f ON f.id = c.floor_rule_id WHERE c.run_id = ?1",
    )?;
    let rows = stmt
        .query_map([id], |r| {
            let market: String = r.get(8)?;
            let some = |s: Option<String>| s.filter(|s| !s.is_empty());
            Ok(ChangeRow {
                id: r.get(0)?,
                listing_id: r.get(1)?,
                item_id: r.get(2)?,
                name: r.get(3)?,
                set_code: r.get(4)?,
                condition: r.get(5)?,
                language: r.get(6)?,
                foil: r.get(7)?,
                market: Market::from_code(&market).unwrap_or(Market::CardTrader),
                from: r.get(9)?,
                to: r.get(10)?,
                rule: some(r.get(11)?),
                floor_rule: some(r.get(12)?),
                blocked: r.get(13)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(Some((run, rows)))
}

// ---- ad-hoc ----

pub fn adhoc_row(line: &AdhocLine) -> Value {
    let by_market = |prices: &[(Market, Option<i64>)]| -> Value {
        Value::Object(
            prices
                .iter()
                .map(|(m, p)| (m.code().to_owned(), cents(*p)))
                .collect(),
        )
    };
    json!({
        "item_id": line.item_id, "name": line.name, "now": by_market(&line.now), "new": by_market(&line.new),
        "note": line.note,
    })
}
