//! The database side of repricing: loads the rules and the facts of the listings for the engine
//! ([`super::engine`]), and previews, applies and records its results (runs, quotes, ad-hoc reprices).
//!
//! Port of `ledger/repricer.py` of CardLedger, without the HTTP layer. A changed price on a published listing
//! sends it back to "to publish": the next sync pushes it. Every run (manual, sync, ad-hoc) writes its
//! `repricing_run` and `repricing_change` rows in the same transaction as the price updates and the last
//! [`KEEP_RUNS`] runs are kept.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

use super::engine::{
    evaluate, insert_rule, rule_matches, Facts, Outcome, Ratio, Refs, Rule, DEFAULT_STEP_CENTS,
};
use crate::collection::timestamp;
use crate::domain::{Market, RuleKind, RuleMarkets, RuleReference, RunTrigger};
use crate::money;
use crate::{Error, Result};

/// Runs kept (the newest).
pub const KEEP_RUNS: usize = 50;
/// Statuses of the listings the rules reprice: not error, sold nor removed.
const REPRICED: &str = "('to_publish','published','paused')";
/// The game slug of the catalog's printings (the app is Magic only).
const GAME: &str = "mtg";

fn market_of(code: &str) -> Result<Market> {
    Market::from_code(code).ok_or_else(|| Error::Source(format!("Unknown market '{code}'.")))
}

/// `SAVEPOINT` around `f`: all or nothing, inside the caller's transaction or alone.
fn atomic<T>(conn: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    conn.execute_batch("SAVEPOINT repricer")?;
    match f() {
        Ok(v) => {
            conn.execute_batch("RELEASE repricer")?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK TO repricer; RELEASE repricer");
            Err(e)
        }
    }
}

// ---- rules and settings ----

fn bad_value(column: &str, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        format!("invalid {column} {value:?}").into(),
    )
}

fn engine_rule(row: &rusqlite::Row) -> rusqlite::Result<Rule> {
    let kind: String = row.get("kind")?;
    let markets: String = row.get("markets")?;
    let reference: String = row.get("reference")?;
    let conditions: String = row.get("conditions")?;
    let round_to: String = row.get("round_to")?;
    let enabled: bool = row.get("enabled")?;
    let draft: bool = row.get("draft")?;
    Ok(Rule {
        id: row.get("id")?,
        name: row.get("name")?,
        kind: RuleKind::from_code(&kind).ok_or_else(|| bad_value("kind", &kind))?,
        markets: RuleMarkets::from_code(&markets).ok_or_else(|| bad_value("markets", &markets))?,
        conditions: match serde_json::from_str(&conditions) {
            Ok(Value::Array(a)) => a,
            _ => return Err(bad_value("conditions", &conditions)),
        },
        reference: RuleReference::from_code(&reference)
            .ok_or_else(|| bad_value("reference", &reference))?,
        adjust_pct_hundredths: row.get("adjust_pct_hundredths")?,
        adjust_abs_cents: row.get("adjust_abs_cents")?,
        round_to: if round_to.is_empty() {
            None
        } else {
            Some(money::parse(&round_to).map_err(|_| bad_value("round_to", &round_to))?)
        },
        interval_days: row.get("interval_days")?,
        active: enabled && !draft,
    })
}

/// All the rules as engine rules, by position (inactive ones included: `evaluate` skips them).
pub fn engine_rules(conn: &Connection) -> Result<Vec<Rule>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, kind, markets, conditions, reference, adjust_pct_hundredths, adjust_abs_cents, \
         round_to, interval_days, enabled, draft FROM repricing_rule ORDER BY position, id",
    )?;
    let rows = stmt
        .query_map([], engine_rule)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// The seller's settings the engine takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// The seller's rounding step in cents (default 0.05).
    pub step_cents: i64,
    pub hold_below_cost: bool,
}

pub fn settings_of(conn: &Connection) -> Result<Settings> {
    let (step, hold): (String, bool) = conn.query_row(
        "SELECT price_rounding, hold_below_cost FROM settings WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Settings {
        step_cents: money::parse(&step)
            .ok()
            .filter(|s| *s > 0)
            .unwrap_or(DEFAULT_STEP_CENTS),
        hold_below_cost: hold,
    })
}

fn run_engine(
    facts: &Facts,
    rules: &[Rule],
    settings: &Settings,
    candidate: Option<Ratio>,
    fallback: Option<i64>,
) -> Outcome {
    evaluate(
        facts,
        rules,
        settings.step_cents,
        settings.hold_below_cost,
        candidate,
        fallback,
    )
}

// ---- facts ----

/// A stored timestamp (RFC 3339, `YYYY-MM-DD HH:MM:SS` or a bare date) as UTC.
fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc));
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(t.and_utc());
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|t| t.and_utc())
}

/// Whole days since `since` (never negative), `None` when there is none.
fn days(since: Option<&str>, now: DateTime<Utc>) -> Option<i64> {
    since
        .and_then(parse_time)
        .map(|t| (now - t).num_days().max(0))
}

/// What the rules read of a collection item and its printing.
#[derive(Debug, Clone)]
pub struct ItemInfo {
    pub id: i64,
    pub name: String,
    pub set_code: String,
    pub rarity: String,
    pub is_product: bool,
    pub condition: String,
    pub language: String,
    pub foil: bool,
    pub cost: Option<i64>,
    pub quantity: i64,
}

const ITEM_COLUMNS: &str =
    "ci.id, p.name, p.expansion_code, p.rarity, p.kind = 'sealed', ci.condition, \
     ci.language, ci.foil, ci.cost_cents, ci.quantity";

fn item_info(r: &rusqlite::Row, at: usize) -> rusqlite::Result<ItemInfo> {
    Ok(ItemInfo {
        id: r.get(at)?,
        name: r.get(at + 1)?,
        set_code: r.get(at + 2)?,
        rarity: r.get(at + 3)?,
        is_product: r.get(at + 4)?,
        condition: r.get(at + 5)?,
        language: r.get(at + 6)?,
        foil: r.get(at + 7)?,
        cost: r.get(at + 8)?,
        quantity: r.get(at + 9)?,
    })
}

/// One listing as the rules see it.
#[derive(Debug, Clone)]
pub struct ListingState {
    pub id: i64,
    pub market: Market,
    pub price: Option<i64>,
    pub market_price: Option<i64>,
    pub quantity: i64,
    pub status: String,
    pub listed_at: Option<String>,
    pub last_step_at: Option<String>,
}

const LISTING_COLUMNS: &str =
    "l.id, l.market, l.price_cents, l.market_price_cents, l.quantity, l.status, \
     l.listed_at, l.last_step_at";

fn listing_state(r: &rusqlite::Row, at: usize) -> rusqlite::Result<ListingState> {
    let market: String = r.get(at + 1)?;
    Ok(ListingState {
        id: r.get(at)?,
        market: Market::from_code(&market).ok_or_else(|| bad_value("market", &market))?,
        price: r.get(at + 2)?,
        market_price: r.get(at + 3)?,
        quantity: r.get(at + 4)?,
        status: r.get(at + 5)?,
        listed_at: r.get(at + 6)?,
        last_step_at: r.get(at + 7)?,
    })
}

/// Loads the facts of listings (or of listings to create). The market reference is the listing's own market
/// price (none for a listing to create or one not read yet: the rules that need it skip it).
pub struct FactsLoader {
    now: DateTime<Utc>,
    /// item id -> (market, price) of its active listings (not sold, not removed).
    active: HashMap<i64, Vec<(Market, Option<i64>)>>,
}

impl FactsLoader {
    pub fn load(conn: &Connection) -> Result<Self> {
        let mut active: HashMap<i64, Vec<(Market, Option<i64>)>> = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT item_id, market, price_cents FROM listing WHERE status != 'sold' AND pending_delete = 0",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
            ))
        })?;
        for row in rows {
            let (item, market, price) = row?;
            active
                .entry(item)
                .or_default()
                .push((market_of(&market)?, price));
        }
        Ok(FactsLoader {
            now: Utc::now(),
            active,
        })
    }

    /// Facts of `item`'s listing on `market` (`listing`: `None` for one to create; pass only an active one).
    pub fn facts(&self, item: &ItemInfo, market: Market, listing: Option<&ListingState>) -> Facts {
        let others: Vec<&(Market, Option<i64>)> = self
            .active
            .get(&item.id)
            .map(|v| v.iter().filter(|(m, _)| *m != market).collect())
            .unwrap_or_default();
        Facts {
            market,
            game: GAME.into(),
            rarity: item.rarity.clone(),
            condition: item.condition.clone(),
            language: item.language.clone(),
            foil: item.foil,
            is_product: item.is_product,
            set_code: item.set_code.clone(),
            refs: Refs {
                market: listing.and_then(|l| l.market_price),
                cost: item.cost,
                other_market: others.iter().filter_map(|(_, p)| *p).min(),
                current: listing.and_then(|l| l.price),
            },
            listed_days: listing.and_then(|l| days(l.listed_at.as_deref(), self.now)),
            last_step_days: listing.and_then(|l| days(l.last_step_at.as_deref(), self.now)),
            both_markets: listing.is_some() && !others.is_empty(),
        }
    }
}

/// Facts of `item`'s listing on `market` (see [`FactsLoader::facts`]).
pub fn facts_for(
    conn: &Connection,
    item: &ItemInfo,
    market: Market,
    listing: Option<&ListingState>,
) -> Result<Facts> {
    Ok(FactsLoader::load(conn)?.facts(item, market, listing))
}

/// The listings the rules reprice (to publish, published, paused; not removed) of `market` (`None`: every
/// market), by printing name, set, market and id.
fn repriced_listings(
    conn: &Connection,
    market: Option<Market>,
) -> Result<Vec<(ItemInfo, ListingState)>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {ITEM_COLUMNS}, {LISTING_COLUMNS} FROM listing l \
         JOIN collection_item ci ON ci.id = l.item_id JOIN printing p ON p.id = ci.printing_id \
         WHERE l.status IN {REPRICED} AND l.pending_delete = 0 AND (?1 IS NULL OR l.market = ?1) \
         ORDER BY p.name, p.expansion_code, l.market, l.id"
    ))?;
    let rows = stmt
        .query_map([market.map(|m| m.code())], |r| {
            Ok((item_info(r, 0)?, listing_state(r, 10)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ---- proposals ----

/// The engine's outcome on one repriced listing.
#[derive(Debug, Clone)]
pub struct Proposal {
    pub listing_id: i64,
    pub item_id: i64,
    pub market: Market,
    pub quantity: i64,
    pub status: String,
    /// The current price.
    pub old: Option<i64>,
    pub facts: Facts,
    pub outcome: Outcome,
    pub name: String,
    pub set_code: String,
    pub condition: String,
    pub language: String,
    pub foil: bool,
}

impl Proposal {
    /// The new price, `None` when it does not move.
    pub fn new_price(&self) -> Option<i64> {
        self.outcome.moved(self.old)
    }
}

/// The engine's outcome on every repriced listing (`rules`: engine rules, `None`: the stored ones). A listing
/// without a price that no rule prices gets its market price.
pub fn propose(
    conn: &Connection,
    rules: Option<&[Rule]>,
    market: Option<Market>,
) -> Result<Vec<Proposal>> {
    let stored;
    let rules = match rules {
        Some(r) => r,
        None => {
            stored = engine_rules(conn)?;
            &stored
        }
    };
    let settings = settings_of(conn)?;
    let loader = FactsLoader::load(conn)?;
    Ok(repriced_listings(conn, market)?
        .into_iter()
        .map(|(item, listing)| {
            let facts = loader.facts(&item, listing.market, Some(&listing));
            let outcome = run_engine(&facts, rules, &settings, None, facts.refs.market);
            Proposal {
                listing_id: listing.id,
                item_id: item.id,
                market: listing.market,
                quantity: listing.quantity,
                status: listing.status,
                old: listing.price,
                facts,
                outcome,
                name: item.name,
                set_code: item.set_code,
                condition: item.condition,
                language: item.language,
                foil: item.foil,
            }
        })
        .collect())
}

// ---- runs ----

/// What a run changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    /// `None`: a sync that changed nothing is not kept.
    pub id: Option<i64>,
    pub changes: i64,
    pub raised: i64,
    pub lowered: i64,
    pub value_delta_cents: i64,
    pub blocked: i64,
}

struct Change {
    listing_id: i64,
    market: Market,
    old: Option<i64>,
    new: i64,
    outcome: Option<Outcome>,
    item: ChangeItem,
}

/// The item fields a change keeps (a run stays readable after the item is gone).
struct ChangeItem {
    id: i64,
    name: String,
    set_code: String,
    condition: String,
    language: String,
    foil: bool,
}

impl From<&ItemInfo> for ChangeItem {
    fn from(i: &ItemInfo) -> Self {
        ChangeItem {
            id: i.id,
            name: i.name.clone(),
            set_code: i.set_code.clone(),
            condition: i.condition.clone(),
            language: i.language.clone(),
            foil: i.foil,
        }
    }
}

fn clamp(delta: i128) -> i64 {
    delta.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

fn trim_runs(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM repricing_run WHERE id IN \
         (SELECT id FROM repricing_run ORDER BY started_at DESC, id DESC LIMIT -1 OFFSET ?1)",
        [KEEP_RUNS as i64],
    )?;
    Ok(())
}

/// Stores the run and its changes; the run's counts come from `changes`.
fn record_run(
    conn: &Connection,
    trigger: RunTrigger,
    changes: &[Change],
    delta: i128,
    blocked: i64,
) -> Result<RunSummary> {
    let raised = changes
        .iter()
        .filter(|c| c.old.is_some_and(|o| c.new > o))
        .count() as i64;
    let lowered = changes
        .iter()
        .filter(|c| c.old.is_some_and(|o| c.new < o))
        .count() as i64;
    let now = timestamp();
    conn.execute(
        "INSERT INTO repricing_run(started_at, finished_at, trigger, changes, raised, lowered, \
         value_delta_cents, blocked) VALUES (?1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            now,
            trigger.code(),
            changes.len() as i64,
            raised,
            lowered,
            clamp(delta),
            blocked
        ],
    )?;
    let run_id = conn.last_insert_rowid();
    let mut stmt = conn.prepare(
        "INSERT INTO repricing_change(run_id, listing_id, market, old_price_cents, new_price_cents, rule_id, \
         floor_rule_id, blocked_by_floor, item_pk, name, set_code, condition, language, foil, rule_name, \
         floor_rule_name) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
    )?;
    for c in changes {
        let rule = c.outcome.as_ref().and_then(|o| o.rule.as_ref());
        let floor = c.outcome.as_ref().and_then(|o| o.floor_rule.as_ref());
        stmt.execute(params![
            run_id,
            c.listing_id,
            c.market.code(),
            c.old,
            c.new,
            rule.map(|r| r.id),
            floor.map(|r| r.id),
            c.outcome.as_ref().is_some_and(|o| o.blocked_by_floor),
            c.item.id,
            c.item.name,
            c.item.set_code.to_uppercase(),
            c.item.condition,
            c.item.language,
            c.item.foil,
            rule.map_or("", |r| r.name.as_str()),
            floor.map_or("", |r| r.name.as_str()),
        ])?;
    }
    trim_runs(conn)?;
    Ok(RunSummary {
        id: Some(run_id),
        changes: changes.len() as i64,
        raised,
        lowered,
        value_delta_cents: clamp(delta),
        blocked,
    })
}

/// Gives a listing a new price; a published one goes back to "to publish" (the next sync pushes it), an
/// over-time step stamps `last_step_at`.
fn set_price(
    conn: &Connection,
    id: i64,
    price: i64,
    stepped: bool,
    reopen_error: bool,
) -> Result<()> {
    let now = timestamp();
    conn.execute(
        "UPDATE listing SET price_cents = ?2, \
         status = CASE WHEN status = 'published' OR (?4 AND status = 'error') THEN 'to_publish' ELSE status END, \
         last_step_at = CASE WHEN ?3 THEN ?5 ELSE last_step_at END, updated_at = ?5 WHERE id = ?1",
        params![id, price, stepped, reopen_error, now],
    )?;
    Ok(())
}

/// Applies the rules to the repriced listings of `market` (`None`: every market) and records the run. A sync
/// that changed nothing is not kept (it would push the other runs out): `id` is `None`.
pub fn run(conn: &Connection, trigger: RunTrigger, market: Option<Market>) -> Result<RunSummary> {
    atomic(conn, || {
        let proposals = propose(conn, None, market)?;
        let blocked = proposals
            .iter()
            .filter(|p| p.outcome.blocked_by_floor)
            .count() as i64;
        let mut changes = Vec::new();
        let mut delta: i128 = 0;
        for p in &proposals {
            let Some(new) = p.new_price() else { continue };
            if let Some(old) = p.old {
                // a first price is no change of value
                delta += (new as i128 - old as i128) * p.quantity as i128;
            }
            set_price(conn, p.listing_id, new, p.outcome.stepped, false)?;
            changes.push(Change {
                listing_id: p.listing_id,
                market: p.market,
                old: p.old,
                new,
                outcome: Some(p.outcome.clone()),
                item: ChangeItem {
                    id: p.item_id,
                    name: p.name.clone(),
                    set_code: p.set_code.clone(),
                    condition: p.condition.clone(),
                    language: p.language.clone(),
                    foil: p.foil,
                },
            });
        }
        if trigger == RunTrigger::Sync && changes.is_empty() {
            return Ok(RunSummary {
                id: None,
                changes: 0,
                raised: 0,
                lowered: 0,
                value_delta_cents: 0,
                blocked,
            });
        }
        record_run(conn, trigger, &changes, delta, blocked)
    })
}

fn item_of(conn: &Connection, id: i64) -> Result<ItemInfo> {
    Ok(conn.query_row(
        &format!(
            "SELECT {ITEM_COLUMNS} FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
             WHERE ci.id = ?1"
        ),
        [id],
        |r| item_info(r, 0),
    )?)
}

// ---- rules ----

/// What a rule did lately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleStats {
    /// The repriced listings it applies to now (markets and conditions).
    pub matched: i64,
    /// The changes the latest run (manual or sync, not ad-hoc) that changed a price owes to it (as its price
    /// rule or its floor); `None` before any run.
    pub last_moved: Option<i64>,
    /// The changes that run's floor held up for it; `None` before any run.
    pub last_blocked: Option<i64>,
}

/// `{rule id: stats}` of every rule. The run read is the latest that changed a price (the latest when none
/// did).
pub fn rule_stats(conn: &Connection) -> Result<HashMap<i64, RuleStats>> {
    let rules = engine_rules(conn)?;
    let loader = FactsLoader::load(conn)?;
    let facts: Vec<Facts> = repriced_listings(conn, None)?
        .iter()
        .map(|(item, l)| loader.facts(item, l.market, Some(l)))
        .collect();
    let last: Option<i64> = {
        use rusqlite::OptionalExtension;
        let changed: Option<i64> = conn
            .query_row(
                "SELECT id FROM repricing_run WHERE trigger != 'adhoc' AND changes > 0 \
                 ORDER BY started_at DESC, id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match changed {
            Some(id) => Some(id),
            None => conn
                .query_row(
                    "SELECT id FROM repricing_run WHERE trigger != 'adhoc' \
                     ORDER BY started_at DESC, id DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?,
        }
    };
    let changes: Vec<(Option<i64>, Option<i64>, bool)> = match last {
        Some(id) => {
            let mut stmt = conn.prepare(
                "SELECT rule_id, floor_rule_id, blocked_by_floor FROM repricing_change WHERE run_id = ?1",
            )?;
            let rows = stmt
                .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        }
        None => Vec::new(),
    };
    Ok(rules
        .iter()
        .map(|rule| {
            let id = Some(rule.id);
            (
                rule.id,
                RuleStats {
                    matched: facts.iter().filter(|f| rule_matches(rule, f)).count() as i64,
                    last_moved: last.map(|_| {
                        changes
                            .iter()
                            .filter(|(r, fl, _)| *r == id || *fl == id)
                            .count() as i64
                    }),
                    last_blocked: last.map(|_| {
                        changes.iter().filter(|(_, fl, b)| *b && *fl == id).count() as i64
                    }),
                },
            )
        })
        .collect())
}

/// Preview of an unsaved rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulePreview {
    pub matched: i64,
    pub moves: i64,
    pub up: i64,
    pub down: i64,
}

/// `{matched, moves, up, down}` of an unsaved `rule` (active, with an id no stored rule has; when replacing a
/// saved rule give it that id) put at 1-based `position` (`None`: last), replacing the rule `replace_id`:
/// matched = listings it applies to, moves = listings whose price would change because of it (up/down: of
/// those that had a price).
pub fn preview_rule(
    conn: &Connection,
    rule: Rule,
    position: Option<usize>,
    replace_id: Option<i64>,
) -> Result<RulePreview> {
    let rules = insert_rule(&engine_rules(conn)?, rule.clone(), position, replace_id);
    let mut out = RulePreview {
        matched: 0,
        moves: 0,
        up: 0,
        down: 0,
    };
    for p in propose(conn, Some(&rules), None)? {
        if rule_matches(&rule, &p.facts) {
            out.matched += 1;
        }
        let Some(new) = p.new_price() else { continue };
        let owed = |r: &Option<super::engine::RuleRef>| r.as_ref().is_some_and(|r| r.id == rule.id);
        if !(owed(&p.outcome.rule) || owed(&p.outcome.floor_rule)) {
            continue;
        }
        out.moves += 1;
        match p.old {
            None => {}
            Some(old) if new > old => out.up += 1,
            Some(_) => out.down += 1,
        }
    }
    Ok(out)
}

// ---- quote ----

/// What the rules quote for a new listing on a market.
#[derive(Debug, PartialEq)]
pub struct Quoted {
    pub market: Market,
    /// Cents; `None`: no rule sets one, the sync prices the listing from the market.
    pub price: Option<i64>,
    pub rule: Option<String>,
    pub floor_rule: Option<String>,
    pub note: String,
}

impl Quoted {
    pub fn to_json(&self) -> Value {
        json!({
            "market": self.market.code(),
            "price": money::to_api(self.price),
            "rule": self.rule,
            "floor_rule": self.floor_rule,
            "note": self.note,
        })
    }
}

fn note(outcome: &Outcome) -> String {
    let mut notes = Vec::new();
    if let Some(f) = &outcome.floor_rule {
        notes.push(format!("Raised to the floor of {}.", f.name));
    }
    if outcome.held_at_cost {
        notes.push("Held at cost.".to_owned());
    }
    notes.join(" ")
}

/// What the rules would set for a new listing of `printing_id` with these copies, per market. A listing to
/// create has no market price yet: without a matching price rule there is no price (the listing is priced at
/// the next sync from the market). A sealed product is never foil.
pub fn quote(
    conn: &Connection,
    printing_id: &str,
    condition: &str,
    language: &str,
    foil: bool,
    cost_cents: Option<i64>,
    markets: &[Market],
) -> Result<Vec<Quoted>> {
    quote_with(
        conn,
        &engine_rules(conn)?,
        &settings_of(conn)?,
        printing_id,
        condition,
        language,
        foil,
        cost_cents,
        markets,
    )
}

/// [`quote`] with the rules and settings already loaded.
#[allow(clippy::too_many_arguments)]
pub fn quote_with(
    conn: &Connection,
    rules: &[Rule],
    settings: &Settings,
    printing_id: &str,
    condition: &str,
    language: &str,
    foil: bool,
    cost_cents: Option<i64>,
    markets: &[Market],
) -> Result<Vec<Quoted>> {
    let (rarity, is_product, set_code): (String, bool, String) = conn.query_row(
        "SELECT rarity, kind = 'sealed', expansion_code FROM printing WHERE id = ?1",
        [printing_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let foil = foil && !is_product;
    Ok(markets
        .iter()
        .map(|&market| {
            let facts = Facts {
                market,
                game: GAME.into(),
                rarity: rarity.clone(),
                condition: condition.to_owned(),
                language: language.to_owned(),
                foil,
                is_product,
                set_code: set_code.clone(),
                refs: Refs {
                    market: None,
                    cost: cost_cents,
                    other_market: None,
                    current: None,
                },
                listed_days: None,
                last_step_days: None,
                both_markets: false,
            };
            let outcome = run_engine(&facts, rules, settings, None, None);
            match outcome.price {
                None => Quoted {
                    market,
                    price: None,
                    rule: None,
                    floor_rule: None,
                    note:
                        "No rule sets a price: it will be priced at the next sync from the market."
                            .into(),
                },
                Some(price) => Quoted {
                    market,
                    price: Some(price),
                    rule: outcome.rule.as_ref().map(|r| r.name.clone()),
                    floor_rule: outcome.floor_rule.as_ref().map(|r| r.name.clone()),
                    note: note(&outcome),
                },
            }
        })
        .collect())
}

// ---- ad-hoc ----

/// How an ad-hoc reprice computes the price.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdhocMode {
    /// basis x (1 + value/100); `value` in hundredths of a percent.
    MarketPct,
    /// basis changed by `value` (hundredths of a percent with [`AdhocUnit::Pct`], else cents).
    Change,
    /// `value` cents.
    Set,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdhocUnit {
    Pct,
    Eur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdhocBasis {
    Market,
    Current,
    Cost,
}

impl AdhocMode {
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "market_pct" => Some(Self::MarketPct),
            "change" => Some(Self::Change),
            "set" => Some(Self::Set),
            _ => None,
        }
    }
}

impl AdhocUnit {
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "pct" => Some(Self::Pct),
            "eur" => Some(Self::Eur),
            _ => None,
        }
    }
}

impl AdhocBasis {
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "market" => Some(Self::Market),
            "current" => Some(Self::Current),
            "cost" => Some(Self::Cost),
            _ => None,
        }
    }
}

/// The prices an ad-hoc reprice gives one item.
#[derive(Debug, Clone)]
pub struct AdhocLine {
    pub item_id: i64,
    pub name: String,
    pub quantity: i64,
    /// The active listing price per market (`Market::ALL` order).
    pub now: Vec<(Market, Option<i64>)>,
    /// `now` with the new prices of the chosen markets.
    pub new: Vec<(Market, Option<i64>)>,
    pub note: String,
    /// The engine's outcome per chosen market that got a price.
    pub outcomes: Vec<(Market, Outcome)>,
}

/// The candidate price (exact, unrounded: the engine rounds once, at the step) of one market's listing, or the
/// note why there is none.
fn adhoc_base(
    mode: AdhocMode,
    value: i64,
    unit: AdhocUnit,
    basis: AdhocBasis,
    facts: &Facts,
) -> std::result::Result<Ratio, String> {
    if mode == AdhocMode::Set {
        return Ok(Ratio::cents(value.max(0)));
    }
    let base = match basis {
        AdhocBasis::Market => facts.refs.market,
        AdhocBasis::Current => facts.refs.current,
        AdhocBasis::Cost => facts.refs.cost,
    };
    let Some(base) = base else {
        return Err(match basis {
            AdhocBasis::Market => "No market price.".to_owned(),
            AdhocBasis::Current => format!("No current price on {}.", facts.market.label()),
            AdhocBasis::Cost => "No cost.".to_owned(),
        });
    };
    if mode == AdhocMode::MarketPct || unit == AdhocUnit::Pct {
        return Ok(Ratio::new(
            base as i128 * (10_000 + value as i128).max(0),
            10_000,
        ));
    }
    Ok(Ratio::cents(
        (base as i128 + value as i128).clamp(0, i64::MAX as i128) as i64,
    ))
}

/// The prices an ad-hoc reprice gives `item_ids` on `markets`, floors, the cost and the market minimum applied.
/// Nothing is saved. Items that do not exist are left out; lines are by printing name then id.
pub fn adhoc(
    conn: &Connection,
    item_ids: &[i64],
    mode: AdhocMode,
    value: i64,
    unit: AdhocUnit,
    basis: AdhocBasis,
    markets: &[Market],
) -> Result<Vec<AdhocLine>> {
    let loader = FactsLoader::load(conn)?;
    let rules = engine_rules(conn)?;
    let settings = settings_of(conn)?;
    let mut items = Vec::new();
    for &id in item_ids {
        match item_of(conn, id) {
            Ok(i) => items.push(i),
            Err(Error::Db(rusqlite::Error::QueryReturnedNoRows)) => {}
            Err(e) => return Err(e),
        }
    }
    items.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
    items.dedup_by_key(|i| i.id);
    let mut lines = Vec::new();
    for item in items {
        let mut stmt = conn.prepare(&format!(
            "SELECT {LISTING_COLUMNS} FROM listing l WHERE l.item_id = ?1 AND l.status != 'sold' \
             AND l.pending_delete = 0"
        ))?;
        let active = stmt
            .query_map([item.id], |r| listing_state(r, 0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let now: Vec<(Market, Option<i64>)> = Market::ALL
            .iter()
            .map(|&m| {
                (
                    m,
                    active.iter().find(|l| l.market == m).and_then(|l| l.price),
                )
            })
            .collect();
        let mut new = now.clone();
        let (mut notes, mut outcomes) = (Vec::<String>::new(), Vec::new());
        for &market in markets {
            let listing = active.iter().find(|l| l.market == market);
            if listing.is_none() && item.quantity < 1 {
                notes.push(format!("No copies to list on {}.", market.label()));
                continue;
            }
            let facts = loader.facts(&item, market, listing);
            let candidate = match adhoc_base(mode, value, unit, basis, &facts) {
                Ok(c) => c,
                Err(n) => {
                    notes.push(n);
                    continue;
                }
            };
            let outcome = run_engine(&facts, &rules, &settings, Some(candidate), None);
            if let Some(slot) = new.iter_mut().find(|(m, _)| *m == market) {
                slot.1 = outcome.price;
            }
            if let Some(f) = &outcome.floor_rule {
                notes.push(format!(
                    "{}: raised to the floor of {}.",
                    market.label(),
                    f.name
                ));
            } else if outcome.held_at_cost {
                notes.push(format!("{}: held at cost.", market.label()));
            }
            outcomes.push((market, outcome));
        }
        let mut seen = Vec::new();
        notes.retain(|n| {
            let fresh = !seen.contains(n);
            seen.push(n.clone());
            fresh
        });
        lines.push(AdhocLine {
            item_id: item.id,
            name: item.name,
            quantity: item.quantity,
            now,
            new,
            note: notes.join(" "),
            outcomes,
        });
    }
    Ok(lines)
}

/// Creates or updates the listings of the ad-hoc lines (to publish), recorded as an ad-hoc run. Returns the
/// number of items changed.
pub fn apply_adhoc(conn: &Connection, lines: &[AdhocLine]) -> Result<i64> {
    use crate::sale::listings::put_on_sale;
    atomic(conn, || {
        let (mut changes, mut delta, mut count) = (Vec::new(), 0i128, 0);
        for line in lines {
            let item = item_of(conn, line.item_id)?;
            let mut changed = false;
            for (market, outcome) in &line.outcomes {
                let Some(price) = outcome.price else { continue };
                let existing: Option<(i64, Option<i64>, i64)> = {
                    use rusqlite::OptionalExtension;
                    conn.query_row(
                        "SELECT id, price_cents, quantity FROM listing WHERE item_id = ?1 AND market = ?2 \
                         AND status != 'sold' AND pending_delete = 0",
                        params![item.id, market.code()],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?
                };
                let (listing_id, old) = match existing {
                    Some((id, old, quantity)) => {
                        if old == Some(price) {
                            continue;
                        }
                        set_price(conn, id, price, false, true)?;
                        if let Some(old) = old {
                            // a first price is no change of value
                            delta += (price as i128 - old as i128) * quantity as i128;
                        }
                        (id, old)
                    }
                    None => put_on_sale(
                        conn,
                        item.id,
                        item.quantity,
                        *market,
                        Some(price),
                        item.quantity,
                    )?,
                };
                changes.push(Change {
                    listing_id,
                    market: *market,
                    old,
                    new: price,
                    outcome: Some(outcome.clone()),
                    item: (&item).into(),
                });
                changed = true;
            }
            count += i64::from(changed);
        }
        let blocked = changes
            .iter()
            .filter(|c| c.outcome.as_ref().is_some_and(|o| o.blocked_by_floor))
            .count() as i64;
        record_run(conn, RunTrigger::Adhoc, &changes, delta, blocked)?;
        Ok(count)
    })
}
