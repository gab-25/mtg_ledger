//! The stored repricing rules: reading, creating, changing, deleting and ordering them (the persistence of
//! the rules API). Positions are always 1..n.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use super::engine::Rule;
use super::forms::{RuleForm, RuleValues};
use super::repricer::RuleStats;
use crate::collection::timestamp;
use crate::domain::{RuleKind, RuleMarkets, RuleReference};
use crate::money;
use crate::Result;

#[derive(Debug, Clone)]
pub struct StoredRule {
    pub id: i64,
    pub position: i64,
    pub created_at: String,
    pub updated_at: String,
    pub values: RuleValues,
}

const COLUMNS: &str =
    "id, name, position, kind, markets, conditions, reference, adjust_pct_hundredths, \
     adjust_abs_cents, round_to, interval_days, enabled, draft, created_at, updated_at";

fn bad(column: &str, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        format!("invalid {column} {value:?}").into(),
    )
}

fn stored(r: &rusqlite::Row) -> rusqlite::Result<StoredRule> {
    let kind: String = r.get("kind")?;
    let markets: String = r.get("markets")?;
    let reference: String = r.get("reference")?;
    let conditions: String = r.get("conditions")?;
    Ok(StoredRule {
        id: r.get("id")?,
        position: r.get("position")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        values: RuleValues {
            name: r.get("name")?,
            kind: RuleKind::from_code(&kind).ok_or_else(|| bad("kind", &kind))?,
            markets: RuleMarkets::from_code(&markets).ok_or_else(|| bad("markets", &markets))?,
            conditions: match serde_json::from_str(&conditions) {
                Ok(Value::Array(a)) => a,
                _ => return Err(bad("conditions", &conditions)),
            },
            reference: RuleReference::from_code(&reference)
                .ok_or_else(|| bad("reference", &reference))?,
            adjust_pct: r.get("adjust_pct_hundredths")?,
            adjust_abs: r.get("adjust_abs_cents")?,
            round_to: r.get("round_to")?,
            interval_days: r.get("interval_days")?,
            enabled: r.get("enabled")?,
            draft: r.get("draft")?,
        },
    })
}

/// Every rule by position.
pub fn list(conn: &Connection) -> Result<Vec<StoredRule>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM repricing_rule ORDER BY position, id"
    ))?;
    let rows = stmt
        .query_map([], stored)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<StoredRule>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM repricing_rule WHERE id = ?1"),
            [id],
            stored,
        )
        .optional()?)
}

impl StoredRule {
    /// The JSON of the rules API, with its stats.
    pub fn to_json(&self, stats: Option<&RuleStats>) -> Value {
        let v = &self.values;
        json!({
            "id": self.id, "name": v.name, "position": self.position, "kind": v.kind.code(),
            "markets": v.markets.code(), "conditions": v.conditions, "reference": v.reference.code(),
            "adjust_pct": money::to_api(Some(v.adjust_pct)), "adjust_abs": money::to_api(Some(v.adjust_abs)),
            "round_to": v.round_to, "interval_days": v.interval_days, "enabled": v.enabled, "draft": v.draft,
            "created_at": self.created_at, "updated_at": self.updated_at,
            "stats": stats.map(|s| json!({"matched": s.matched, "last_moved": s.last_moved, "last_blocked": s.last_blocked})),
        })
    }
}

impl RuleValues {
    /// The values as an engine rule that applies (enabled, not draft) under `id`.
    pub fn engine_rule(&self, id: i64) -> Rule {
        let mut rule = Rule::new(id, &self.name, self.kind);
        rule.markets = self.markets;
        rule.conditions = self.conditions.clone();
        rule.reference = self.reference;
        rule.adjust_pct_hundredths = self.adjust_pct;
        rule.adjust_abs_cents = self.adjust_abs;
        rule.round_to = if self.round_to.is_empty() {
            None
        } else {
            money::parse(&self.round_to).ok()
        };
        rule.interval_days = self.interval_days;
        rule.active = true;
        rule
    }
}

fn atomic<T>(conn: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    conn.execute_batch("SAVEPOINT rules")?;
    match f() {
        Ok(v) => {
            conn.execute_batch("RELEASE rules")?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK TO rules; RELEASE rules");
            Err(e)
        }
    }
}

/// Saves positions 1..n for the rules in this order.
fn renumber(conn: &Connection, ordered: &[i64]) -> Result<()> {
    let mut stmt =
        conn.prepare("UPDATE repricing_rule SET position = ?2 WHERE id = ?1 AND position != ?2")?;
    for (i, id) in ordered.iter().enumerate() {
        stmt.execute(params![id, i as i64 + 1])?;
    }
    Ok(())
}

/// Moves the rule to the 1-based `position` among the rules (`None`: keeps its place), renumbering all.
fn place(conn: &Connection, id: i64, position: Option<i64>) -> Result<()> {
    let mut others: Vec<(i64, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT id, position FROM repricing_rule WHERE id != ?1 ORDER BY position, id",
        )?;
        let rows = stmt
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows
    };
    let mut ids: Vec<i64> = others.iter().map(|(i, _)| *i).collect();
    match position {
        None => {
            let own: i64 = conn.query_row(
                "SELECT position FROM repricing_rule WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?;
            others.push((id, own));
            others.sort_by_key(|&(i, p)| (p, i));
            ids = others.into_iter().map(|(i, _)| i).collect();
        }
        Some(p) => {
            let index = (p.max(1) as usize - 1).min(ids.len());
            ids.insert(index, id);
        }
    }
    renumber(conn, &ids)
}

/// Creates the rule (at the end, or at its position); returns its id.
pub fn create(conn: &Connection, form: &RuleForm) -> Result<i64> {
    atomic(conn, || {
        let last: i64 = conn.query_row(
            "SELECT COALESCE(MAX(position), 0) FROM repricing_rule",
            [],
            |r| r.get(0),
        )?;
        let v = &form.values;
        let now = timestamp();
        conn.execute(
            "INSERT INTO repricing_rule(name, position, kind, markets, conditions, reference, adjust_pct_hundredths, \
             adjust_abs_cents, round_to, interval_days, enabled, draft, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
            params![
                v.name, last + 1, v.kind.code(), v.markets.code(), Value::Array(v.conditions.clone()).to_string(),
                v.reference.code(), v.adjust_pct, v.adjust_abs, v.round_to, v.interval_days, v.enabled, v.draft, now
            ],
        )?;
        let id = conn.last_insert_rowid();
        if form.position.is_some() {
            place(conn, id, form.position)?;
        }
        Ok(id)
    })
}

/// Saves the form over the rule `id`; moves it when a position was given.
pub fn update(conn: &Connection, id: i64, form: &RuleForm) -> Result<()> {
    atomic(conn, || {
        let v = &form.values;
        conn.execute(
            "UPDATE repricing_rule SET name = ?2, kind = ?3, markets = ?4, conditions = ?5, reference = ?6, \
             adjust_pct_hundredths = ?7, adjust_abs_cents = ?8, round_to = ?9, interval_days = ?10, enabled = ?11, \
             draft = ?12, updated_at = ?13 WHERE id = ?1",
            params![
                id, v.name, v.kind.code(), v.markets.code(), Value::Array(v.conditions.clone()).to_string(),
                v.reference.code(), v.adjust_pct, v.adjust_abs, v.round_to, v.interval_days, v.enabled, v.draft,
                timestamp()
            ],
        )?;
        if form.position.is_some() {
            place(conn, id, form.position)?;
        }
        Ok(())
    })
}

/// Deletes the rule and renumbers the rest; its name, `None` when there is no such rule.
pub fn delete(conn: &Connection, id: i64) -> Result<Option<String>> {
    atomic(conn, || {
        let Some(rule) = get(conn, id)? else {
            return Ok(None);
        };
        conn.execute("DELETE FROM repricing_rule WHERE id = ?1", [id])?;
        let ids: Vec<i64> = list(conn)?.into_iter().map(|r| r.id).collect();
        renumber(conn, &ids)?;
        Ok(Some(rule.values.name))
    })
}

/// The rules in the order of `ids` (the ones left out follow, in their order). `Err`: an id that is no rule or is
/// repeated.
pub fn reorder(conn: &Connection, ids: &[i64]) -> Result<std::result::Result<(), ()>> {
    atomic(conn, || {
        let all: Vec<i64> = list(conn)?.into_iter().map(|r| r.id).collect();
        let mut seen = std::collections::HashSet::new();
        if ids.iter().any(|i| !all.contains(i) || !seen.insert(*i)) {
            return Ok(Err(()));
        }
        let mut ordered = ids.to_vec();
        ordered.extend(all.iter().filter(|i| !ids.contains(i)));
        renumber(conn, &ordered)?;
        Ok(Ok(()))
    })
}
