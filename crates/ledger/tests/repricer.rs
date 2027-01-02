//! The database side of repricing (`repricing::repricer`), plus the sync's reprice with rules.

mod common;

use chrono::{Duration, SecondsFormat, Utc};
use common::http::harness;
use ledger::domain::{RuleKind, RunTrigger};
use ledger::repricing::engine::Rule;
use ledger::repricing::repricer::{self, AdhocBasis, AdhocMode, AdhocUnit, KEEP_RUNS};
use ledger::sale::listings;
use ledger::sync::prices;
use ledger::sync::types::PriceRow;
use ledger::Db;
use rusqlite::{params, Connection};
use serde_json::json;

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";
const SOLITUDE: &str = "mtg:mh2:32";
const RAGAVAN: &str = "mtg:mh2:138";
const ONE_RING: &str = "mtg:ltr:246";
const BOX: &str = "mtg:sealed:dmu-draft-booster-box";

fn setup() -> Db {
    let db = Db::open_in_memory().unwrap();
    common::seed(&db);
    db.with(|c| {
        c.execute(
            "UPDATE printing SET rarity = 'Mythic' WHERE id = ?1",
            [SHEOLDRED],
        )?;
        Ok(())
    })
    .unwrap();
    db
}

fn market_price_of(printing: &str) -> Option<i64> {
    match printing {
        SHEOLDRED => Some(1000),
        COUNTERSPELL => Some(333),
        SOLITUDE => Some(2000),
        BOX => Some(10000),
        _ => None,
    }
}

fn item(c: &Connection, printing: &str, quantity: i64, cost: Option<i64>) -> i64 {
    c.execute(
        "INSERT INTO collection_item(printing_id, quantity, cost_cents, foil, created_at, updated_at) \
         VALUES (?1, ?2, ?3, 0, '2026-01-01', '2026-01-01')",
        params![printing, quantity, cost],
    )
    .unwrap();
    c.last_insert_rowid()
}

struct L<'a> {
    market: &'a str,
    price: Option<&'a str>,
    status: &'a str,
    quantity: i64,
    listed_days_ago: Option<i64>,
    market_price: Option<Option<i64>>,
}

fn l<'a>(market: &'a str, price: Option<&'a str>, status: &'a str) -> L<'a> {
    L {
        market,
        price,
        status,
        quantity: 1,
        listed_days_ago: None,
        market_price: None,
    }
}

fn ago_days(days: i64) -> String {
    (Utc::now() - Duration::days(days)).to_rfc3339_opts(SecondsFormat::Micros, false)
}

fn cents(price: &str) -> i64 {
    ledger::money::parse(price).unwrap()
}

/// A listing of `item`; its market price defaults to the printing's.
fn listing(c: &Connection, item: i64, spec: L) -> i64 {
    let printing: String = c
        .query_row(
            "SELECT printing_id FROM collection_item WHERE id = ?1",
            [item],
            |r| r.get(0),
        )
        .unwrap();
    let market_price = spec
        .market_price
        .unwrap_or_else(|| market_price_of(&printing));
    c.execute(
        "INSERT INTO listing(item_id, market, status, quantity, price_cents, market_price_cents, listed_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '2026-01-01')",
        params![
            item,
            spec.market,
            spec.status,
            spec.quantity,
            spec.price.map(cents),
            market_price,
            spec.listed_days_ago.map(ago_days)
        ],
    )
    .unwrap();
    c.last_insert_rowid()
}

struct R<'a> {
    name: &'a str,
    kind: &'a str,
    reference: &'a str,
    pct: i64,
    abs: i64,
    round_to: &'a str,
    interval: Option<i64>,
    enabled: bool,
    draft: bool,
    conditions: serde_json::Value,
}

fn r(name: &str) -> R<'_> {
    R {
        name,
        kind: "price",
        reference: "market",
        pct: -1000,
        abs: 0,
        round_to: "",
        interval: None,
        enabled: true,
        draft: false,
        conditions: json!([]),
    }
}

fn add_rule(c: &Connection, rule: R) -> i64 {
    let position: i64 = c
        .query_row("SELECT COUNT(*) + 1 FROM repricing_rule", [], |r| r.get(0))
        .unwrap();
    c.execute(
        "INSERT INTO repricing_rule(name, position, kind, conditions, reference, adjust_pct_hundredths, \
         adjust_abs_cents, round_to, interval_days, enabled, draft, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, '2026-01-01', '2026-01-01')",
        params![
            rule.name,
            position,
            rule.kind,
            rule.conditions.to_string(),
            rule.reference,
            rule.pct,
            rule.abs,
            rule.round_to,
            rule.interval,
            rule.enabled,
            rule.draft
        ],
    )
    .unwrap();
    c.last_insert_rowid()
}

fn price(c: &Connection, id: i64) -> Option<i64> {
    c.query_row("SELECT price_cents FROM listing WHERE id = ?1", [id], |r| {
        r.get(0)
    })
    .unwrap()
}

fn status(c: &Connection, id: i64) -> String {
    c.query_row("SELECT status FROM listing WHERE id = ?1", [id], |r| {
        r.get(0)
    })
    .unwrap()
}

fn runs(c: &Connection) -> i64 {
    c.query_row("SELECT COUNT(*) FROM repricing_run", [], |r| r.get(0))
        .unwrap()
}

/// The PreviewAndRunTest fixture.
struct World {
    published: i64,
    waiting: i64,
    paused: i64,
    error: i64,
    sold: i64,
    sheoldred: i64,
    rule: i64,
}

fn world(c: &Connection) -> World {
    let sheoldred = item(c, SHEOLDRED, 2, None);
    let published = listing(
        c,
        sheoldred,
        L {
            quantity: 2,
            ..l("ct", Some("12.00"), "published")
        },
    );
    let waiting = listing(
        c,
        item(c, SHEOLDRED, 1, None),
        l("ct", Some("12.00"), "to_publish"),
    );
    let counterspell = item(c, COUNTERSPELL, 1, None);
    let paused = listing(c, counterspell, l("ct", Some("1.00"), "paused"));
    let error = listing(
        c,
        item(c, SOLITUDE, 1, None),
        l("ct", Some("5.00"), "error"),
    );
    let sold = listing(c, item(c, SOLITUDE, 1, None), l("ct", Some("5.00"), "sold"));
    let rule = add_rule(c, r("Market -10"));
    World {
        published,
        waiting,
        paused,
        error,
        sold,
        sheoldred,
        rule,
    }
}

// ---- preview and run ----

#[test]
fn preview_proposes_without_saving() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        let p = repricer::propose(c, None)?;
        let moved: Vec<_> = p.iter().filter(|p| p.new_price().is_some()).collect();
        assert_eq!(moved.len(), 3);
        let by = |id: i64| p.iter().find(|p| p.listing_id == id).unwrap();
        assert_eq!(by(w.published).new_price(), Some(900));
        assert_eq!(by(w.paused).new_price(), Some(300));
        assert_eq!(
            by(w.paused).outcome.rule.as_ref().unwrap().name,
            "Market -10"
        );
        // error and sold listings are not repriced
        assert!(!p
            .iter()
            .any(|p| p.listing_id == w.error || p.listing_id == w.sold));
        assert_eq!(price(c, w.published), Some(1200));
        assert_eq!(runs(c), 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn preview_blocked_by_floor() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        add_rule(
            c,
            R {
                kind: "floor",
                pct: -3000,
                abs: 50,
                ..r("floor")
            },
        );
        let p = repricer::propose(c, None)?;
        let cm = p.iter().find(|p| p.listing_id == w.published).unwrap();
        assert_eq!(
            (
                cm.new_price(),
                cm.outcome.floor_rule.clone(),
                cm.outcome.blocked_by_floor
            ),
            (Some(900), None, false)
        );
        c.execute(
            "UPDATE repricing_rule SET adjust_pct_hundredths = -5000 WHERE id = ?1",
            [w.rule],
        )?;
        let p = repricer::propose(c, None)?;
        let cm = p.iter().find(|p| p.listing_id == w.published).unwrap();
        assert_eq!(cm.new_price(), Some(750));
        assert_eq!(cm.outcome.floor_rule.as_ref().unwrap().name, "floor");
        assert!(cm.outcome.blocked_by_floor);
        assert_eq!(p.iter().filter(|p| p.outcome.blocked_by_floor).count(), 3);
        Ok(())
    })
    .unwrap();
}

#[test]
fn run_applies() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        c.execute("UPDATE listing SET market_listing_id = '77' WHERE id = ?1", [w.published])?;
        let run = repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(
            (run.changes, run.raised, run.lowered, run.value_delta_cents, run.blocked),
            (3, 1, 2, -700, 0)
        );
        assert_eq!((price(c, w.published), status(c, w.published)), (Some(900), "to_publish".into()));
        assert_eq!((price(c, w.waiting), status(c, w.waiting)), (Some(900), "to_publish".into()));
        assert_eq!((price(c, w.paused), status(c, w.paused)), (Some(300), "paused".into()));
        assert_eq!((price(c, w.error), price(c, w.sold)), (Some(500), Some(500)));
        let id = run.id.unwrap();
        let row: (String, i64, i64, i64, Option<String>) = c.query_row(
            "SELECT trigger, changes, value_delta_cents, dry_run, finished_at FROM repricing_run WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        assert_eq!((row.0.as_str(), row.1, row.2, row.3), ("manual", 3, -700, 0));
        assert!(row.4.is_some());
        let change: (Option<i64>, i64, Option<i64>, String, String, String, String) = c.query_row(
            "SELECT old_price_cents, new_price_cents, rule_id, market, rule_name, name, set_code \
             FROM repricing_change WHERE run_id = ?1 AND listing_id = ?2",
            params![id, w.published],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )?;
        assert_eq!(
            change,
            (
                Some(1200),
                900,
                Some(w.rule),
                "ct".into(),
                "Market -10".into(),
                "Sheoldred, the Apocalypse".into(),
                "DMU".into()
            )
        );
        let again = repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(again.changes, 0);
        assert!(again.id.is_some(), "a manual run is kept even when quiet");
        Ok(())
    })
    .unwrap();
}

#[test]
fn hold_below_cost_and_seller_rounding() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        c.execute(
            "UPDATE settings SET hold_below_cost = 1, price_rounding = '0.50' WHERE id = 1",
            [],
        )?;
        c.execute(
            "UPDATE collection_item SET cost_cents = 980 WHERE id = ?1",
            [w.sheoldred],
        )?;
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, w.published), Some(1000)); // 9.00 held at cost 9.80, up to 0.50
        assert_eq!(price(c, w.paused), Some(300));
        Ok(())
    })
    .unwrap();
}

#[test]
fn keeps_the_last_50_runs() {
    let db = setup();
    db.with(|c| {
        world(c);
        for i in 0..51 {
            c.execute(
                "INSERT INTO repricing_run(started_at, trigger) VALUES (?1, 'manual')",
                [format!("2026-01-01T00:00:{i:02}.000000+00:00")],
            )?;
        }
        let newest = repricer::run(c, RunTrigger::Manual)?.id.unwrap();
        assert_eq!(KEEP_RUNS, 50);
        assert_eq!(runs(c), 50);
        let kept: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM repricing_run WHERE id = ?1)",
            [newest],
            |r| r.get(0),
        )?;
        assert!(kept);
        Ok(())
    })
    .unwrap();
}

#[test]
fn drafts_and_disabled_rules_do_nothing() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        // the fallback only prices unpriced listings: all of these have a price
        c.execute(
            "UPDATE repricing_rule SET draft = 1 WHERE id = ?1",
            [w.rule],
        )?;
        assert_eq!(repricer::run(c, RunTrigger::Manual)?.changes, 0);
        c.execute(
            "UPDATE repricing_rule SET draft = 0, enabled = 0 WHERE id = ?1",
            [w.rule],
        )?;
        assert_eq!(repricer::run(c, RunTrigger::Manual)?.changes, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn each_listing_reads_its_own_market_price() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        let foil = item(c, SHEOLDRED, 1, None);
        c.execute("UPDATE collection_item SET foil = 1 WHERE id = ?1", [foil])?;
        let fl = listing(
            c,
            foil,
            L {
                market_price: Some(Some(3000)),
                ..l("ct", Some("10.00"), "to_publish")
            },
        );
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, w.waiting), Some(900));
        assert_eq!(price(c, fl), Some(2700)); // its own market price 30 - 10%
        Ok(())
    })
    .unwrap();
}

#[test]
fn no_rule_prices_unpriced_listing_at_market() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        c.execute("DELETE FROM repricing_rule", [])?;
        let unpriced = listing(
            c,
            item(c, BOX, 3, None),
            L {
                quantity: 3,
                ..l("ct", None, "to_publish")
            },
        );
        let waiting = listing(c, item(c, ONE_RING, 1, None), l("ct", None, "to_publish"));
        let run = repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(
            (run.changes, run.raised, run.lowered, run.value_delta_cents),
            (1, 0, 0, 0)
        );
        assert_eq!(price(c, unpriced), Some(10000));
        assert_eq!(price(c, waiting), None);
        assert_eq!(price(c, w.published), Some(1200)); // priced: kept without a rule
        let old: Option<i64> = c.query_row(
            "SELECT old_price_cents FROM repricing_change WHERE run_id = ?1",
            [run.id.unwrap()],
            |r| r.get(0),
        )?;
        assert_eq!(old, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn over_time_steps() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        c.execute("DELETE FROM repricing_rule", [])?;
        add_rule(
            c,
            R {
                kind: "over_time",
                reference: "current",
                interval: Some(7),
                ..r("drop")
            },
        );
        c.execute(
            "UPDATE listing SET listed_at = ?2 WHERE id = ?1",
            params![w.published, ago_days(8)],
        )?;
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, w.published), Some(1080));
        let step: Option<String> = c.query_row(
            "SELECT last_step_at FROM listing WHERE id = ?1",
            [w.published],
            |r| r.get(0),
        )?;
        assert!(step.is_some());
        assert_eq!(price(c, w.waiting), Some(1200)); // never published: no step
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, w.published), Some(1080)); // next step in 7 days
        c.execute(
            "UPDATE listing SET last_step_at = ?2 WHERE id = ?1",
            params![w.published, ago_days(7)],
        )?;
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, w.published), Some(970)); // 9.72
        Ok(())
    })
    .unwrap();
}

#[test]
fn conditions_on_listing_facts() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        let moved = |c: &Connection| -> Vec<(i64, i64)> {
            let mut v: Vec<_> = repricer::propose(c, None)
                .unwrap()
                .iter()
                .filter_map(|p| p.new_price().map(|n| (p.listing_id, n)))
                .collect();
            v.sort();
            v
        };
        let set = |c: &Connection, cond: serde_json::Value| {
            c.execute(
                "UPDATE repricing_rule SET conditions = ?2 WHERE id = ?1",
                params![w.rule, cond.to_string()],
            )
            .unwrap();
        };
        set(
            c,
            json!([
                {"field": "rarity", "op": "in", "value": ["mythic"]},
                {"field": "set", "op": "in", "value": ["dmu"]},
                {"field": "cost_known", "op": "eq", "value": false}
            ]),
        );
        assert_eq!(moved(c), vec![(w.published, 900), (w.waiting, 900)]);
        set(
            c,
            json!([{"field": "cost_known", "op": "eq", "value": true}]),
        );
        assert_eq!(moved(c), vec![]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn run_skips_market_rule_on_listing_without_market_price() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        let ring = listing(c, item(c, ONE_RING, 1, None), l("ct", Some("50.00"), "published"));
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, ring), Some(5000)); // no market price: untouched, not 0, not gone
        assert_eq!(status(c, ring), "published");
        assert_eq!(price(c, w.published), Some(900));
        c.execute("DELETE FROM repricing_rule", [])?;
        add_rule(
            c,
            R {
                reference: "cost",
                pct: 2000,
                ..r("cost +20")
            },
        );
        c.execute(
            "UPDATE collection_item SET cost_cents = 4000 WHERE id = (SELECT item_id FROM listing WHERE id = ?1)",
            [ring],
        )?;
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, ring), Some(4800));
        Ok(())
    })
    .unwrap();
}

#[test]
fn sealed_conditions_and_set_code() {
    let db = setup();
    db.with(|c| {
        let w = world(c);
        let bx = listing(
            c,
            item(c, BOX, 1, None),
            l("ct", Some("50.00"), "published"),
        );
        c.execute(
            "UPDATE repricing_rule SET conditions = ?2 WHERE id = ?1",
            params![
                w.rule,
                json!([{"field": "is_product", "op": "eq", "value": true}]).to_string()
            ],
        )?;
        let p = repricer::propose(c, None)?;
        let rows: Vec<_> = p
            .iter()
            .filter(|p| p.new_price().is_some())
            .map(|p| (p.listing_id, p.set_code.to_uppercase(), p.new_price()))
            .collect();
        assert_eq!(rows, vec![(bx, "DMU".to_string(), Some(9000))]);
        Ok(())
    })
    .unwrap();
}

// ---- stats ----

#[test]
fn stats_after_a_run() {
    let db = setup();
    db.with(|c| {
        c.execute("DELETE FROM repricing_rule", [])?;
        let cheap = add_rule(
            c,
            R {
                pct: -5000,
                ..r("cheap")
            },
        );
        let floor = add_rule(
            c,
            R {
                kind: "floor",
                pct: -2000,
                ..r("floor")
            },
        );
        listing(
            c,
            item(c, SHEOLDRED, 1, None),
            l("ct", Some("12.00"), "published"),
        );
        listing(
            c,
            item(c, SOLITUDE, 1, None),
            L {
                market_price: Some(None),
                ..l("ct", Some("10.00"), "published")
            },
        );
        // before any run: matched only
        let stats = repricer::rule_stats(c)?;
        assert_eq!(
            (
                stats[&cheap].matched,
                stats[&cheap].last_moved,
                stats[&cheap].last_blocked
            ),
            (2, None, None)
        );
        repricer::run(c, RunTrigger::Manual)?;
        let stats = repricer::rule_stats(c)?;
        assert_eq!(
            (
                stats[&cheap].matched,
                stats[&cheap].last_moved,
                stats[&cheap].last_blocked
            ),
            (2, Some(1), Some(0))
        );
        assert_eq!(
            (
                stats[&floor].matched,
                stats[&floor].last_moved,
                stats[&floor].last_blocked
            ),
            (2, Some(1), Some(1))
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn stats_skip_quiet_runs() {
    let db = setup();
    db.with(|c| {
        c.execute("DELETE FROM repricing_rule", [])?;
        let cheap = add_rule(
            c,
            R {
                pct: -5000,
                ..r("cheap")
            },
        );
        listing(
            c,
            item(c, SHEOLDRED, 1, None),
            l("ct", Some("12.00"), "published"),
        );
        repricer::run(c, RunTrigger::Manual)?;
        let quiet = repricer::run(c, RunTrigger::Sync)?; // nothing moves: not kept
        assert_eq!((quiet.changes, quiet.id), (0, None));
        // nothing moves: kept, but the stats read the run that moved
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(runs(c), 2);
        assert_eq!(repricer::rule_stats(c)?[&cheap].last_moved, Some(1));
        Ok(())
    })
    .unwrap();
}

#[test]
fn rule_preview_counts() {
    let db = setup();
    db.with(|c| {
        // 9.00: down
        listing(
            c,
            item(c, SHEOLDRED, 1, None),
            l("ct", Some("12.00"), "published"),
        );
        // 3.00: up
        listing(
            c,
            item(c, COUNTERSPELL, 1, None),
            l("ct", Some("1.00"), "published"),
        );
        // no move
        listing(
            c,
            item(c, SOLITUDE, 1, None),
            l("ct", Some("18.00"), "published"),
        );
        // no market price
        listing(
            c,
            item(c, RAGAVAN, 1, None),
            l("ct", Some("5.00"), "published"),
        );
        // a first price: 90.00
        listing(c, item(c, BOX, 1, None), l("ct", None, "to_publish"));
        let mut rule = Rule::new(-1, "", RuleKind::Price);
        rule.adjust_pct_hundredths = -1000;
        let p = repricer::preview_rule(c, rule, None, None)?;
        assert_eq!((p.matched, p.moves, p.up, p.down), (5, 3, 1, 1));
        assert_eq!(
            c.query_row::<i64, _, _>("SELECT COUNT(*) FROM repricing_rule", [], |r| r.get(0))?,
            0
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn rule_preview_at_its_position() {
    let db = setup();
    db.with(|c| {
        listing(
            c,
            item(c, SHEOLDRED, 1, None),
            l("ct", Some("12.00"), "published"),
        );
        // 12.00: no move
        let first = add_rule(
            c,
            R {
                pct: 2000,
                ..r("first")
            },
        );
        let mk = |id| {
            let mut rule = Rule::new(id, "new", RuleKind::Price);
            rule.adjust_pct_hundredths = -1000;
            rule
        };
        // last: the first rule wins
        assert_eq!(repricer::preview_rule(c, mk(-1), None, None)?.moves, 0);
        assert_eq!(repricer::preview_rule(c, mk(-1), Some(1), None)?.moves, 1);
        // replacing the saved rule
        assert_eq!(
            repricer::preview_rule(c, mk(first), None, Some(first))?.moves,
            1
        );
        Ok(())
    })
    .unwrap();
}

// ---- quote ----

#[test]
fn quote_without_price_rule_has_no_price() {
    let db = setup();
    db.with(|c| {
        add_rule(c, r("market")); // a listing to create has no market price
        for printing in [SHEOLDRED, RAGAVAN, BOX] {
            let q = repricer::quote(c, printing, "NM", "EN", false, None)?;
            assert_eq!(q.price, None);
            assert_eq!((q.rule, q.floor_rule), (None, None));
            assert_eq!(
                q.note,
                "No rule sets a price: it will be priced at the next sync from the market."
            );
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn quote_with_rules() {
    let db = setup();
    db.with(|c| {
        let up = add_rule(
            c,
            R {
                reference: "cost",
                pct: 1000,
                ..r("first")
            },
        );
        add_rule(
            c,
            R {
                reference: "cost",
                pct: -1000,
                ..r("second")
            },
        );
        add_rule(
            c,
            R {
                kind: "floor",
                reference: "cost",
                pct: 0,
                abs: 50,
                ..r("floor")
            },
        );
        let q = repricer::quote(c, SHEOLDRED, "NM", "EN", false, Some(950))?;
        assert_eq!(
            (
                q.price,
                q.rule.as_deref(),
                q.floor_rule.as_deref(),
                q.note.as_str()
            ),
            (Some(1045), Some("first"), None, "")
        );
        c.execute("UPDATE repricing_rule SET enabled = 0 WHERE id = ?1", [up])?;
        let q = repricer::quote(c, SHEOLDRED, "NM", "EN", false, Some(950))?;
        assert_eq!(
            (
                q.price,
                q.rule.as_deref(),
                q.floor_rule.as_deref(),
                q.note.as_str()
            ),
            (
                Some(1000),
                Some("second"),
                Some("floor"),
                "Raised to the floor of floor."
            )
        );
        let none = repricer::quote(c, SHEOLDRED, "NM", "EN", false, None)?;
        assert_eq!(none.price, None); // no cost: the cost rules cannot price it
        Ok(())
    })
    .unwrap();
}

#[test]
fn quote_of_a_sealed_product_is_not_foil() {
    let db = setup();
    db.with(|c| {
        add_rule(
            c,
            R {
                reference: "cost",
                pct: 0,
                conditions: json!([{"field": "foil", "op": "eq", "value": false}]),
                ..r("non-foil")
            },
        );
        let q = repricer::quote(c, BOX, "NM", "EN", true, Some(10000))?;
        assert_eq!(
            (q.price, q.rule.as_deref()),
            (Some(10000), Some("non-foil"))
        );
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn quote_endpoint_uses_the_rules() {
    let h = harness().await;
    h.db.with(|c| {
        add_rule(
            c,
            R {
                reference: "cost",
                pct: 1000,
                ..r("up")
            },
        );
        Ok(())
    })
    .unwrap();
    let (status, body) = h
        .get_raw("/api/repricing/quote/?printing=mtg:dmu:107&cost=9.50", true)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["quote"],
        json!({"price": "10.45", "rule": "up", "floor_rule": null, "note": ""})
    );
}

// ---- listing new copies ----

#[test]
fn put_on_sale_without_price_keeps_the_price() {
    let db = setup();
    db.with(|c| {
        let it = item(c, SHEOLDRED, 3, None);
        let removed = listing(c, it, l("ct", Some("5.00"), "published"));
        c.execute(
            "UPDATE listing SET pending_delete = 1, market_listing_id = '77' WHERE id = ?1",
            [removed],
        )?;
        listings::put_on_sale(c, it, 3, None, 1)?;
        let row: (Option<i64>, String, bool, String) = c.query_row(
            "SELECT price_cents, status, pending_delete, market_listing_id FROM listing WHERE id = ?1",
            [removed],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        assert_eq!(row, (Some(500), "to_publish".into(), false, "77".into()));
        let other = item(c, SHEOLDRED, 3, None);
        let paused = listing(c, other, l("ct", Some("5.00"), "paused"));
        listings::put_on_sale(c, other, 3, None, 1)?;
        let row: (Option<i64>, String, i64) = c.query_row(
            "SELECT price_cents, status, quantity FROM listing WHERE id = ?1",
            [paused],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(row, (Some(500), "paused".into(), 2));
        Ok(())
    })
    .unwrap();
}

#[test]
fn list_new_copies_and_list_items_use_the_quote() {
    let db = setup();
    db.with(|c| {
        add_rule(
            c,
            R {
                reference: "cost",
                pct: 1000,
                ..r("up")
            },
        );
        add_rule(
            c,
            R {
                reference: "cost",
                pct: 0,
                ..r("at cost")
            },
        );
        let it = item(c, SHEOLDRED, 3, Some(450));
        assert_eq!(listings::list_new_copies(c, it, 3)?, Some(495));
        let rows: Vec<(String, Option<i64>, i64, String)> = {
            let mut s = c.prepare(
                "SELECT market, price_cents, quantity, status FROM listing \
                 WHERE item_id = ?1 ORDER BY market",
            )?;
            let v = s
                .query_map([it], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<std::result::Result<_, _>>()?;
            v
        };
        assert_eq!(rows, vec![("ct".into(), Some(495), 3, "to_publish".into())]);
        // no cost: nothing prices it
        let bare = item(c, RAGAVAN, 1, None);
        assert_eq!(listings::list_items(c, &[bare])?, (1, 1));
        let bare_listing: i64 =
            c.query_row("SELECT id FROM listing WHERE item_id = ?1", [bare], |r| {
                r.get(0)
            })?;
        assert_eq!(price(c, bare_listing), None);
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn add_with_list_uses_the_rules_in_the_message() {
    let h = harness().await;
    h.db.with(|c| {
        add_rule(
            c,
            R {
                reference: "cost",
                pct: 1000,
                ..r("up")
            },
        );
        add_rule(
            c,
            R {
                reference: "cost",
                pct: 0,
                ..r("at cost")
            },
        );
        Ok(())
    })
    .unwrap();
    let (status, body) = h
        .add(
            SHEOLDRED,
            json!({"quantity": 3, "cost": "4.50", "list": true}),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(
        body["messages"][0]["text"],
        "Added 3× Sheoldred, the Apocalypse. Listed on CardTrader at €4.95."
    );
}

// ---- ad-hoc ----

fn adhoc_world(c: &Connection) -> (i64, i64, i64, i64) {
    let sheoldred = item(c, SHEOLDRED, 2, None);
    let listed = listing(c, sheoldred, l("ct", Some("12.00"), "published")); // market price 10.00
    let counterspell = item(c, COUNTERSPELL, 3, None);
    let ragavan = item(c, RAGAVAN, 1, None);
    (sheoldred, listed, counterspell, ragavan)
}

fn adhoc_new(
    c: &Connection,
    id: i64,
    mode: AdhocMode,
    value: i64,
    unit: AdhocUnit,
    basis: AdhocBasis,
) -> Option<i64> {
    let lines = repricer::adhoc(c, &[id], mode, value, unit, basis).unwrap();
    lines[0].new
}

#[test]
fn adhoc_market_pct_notes_and_dry_run() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, cm, counterspell, ragavan) = adhoc_world(c);
        let lines = repricer::adhoc(
            c,
            &[sheoldred, counterspell, ragavan],
            AdhocMode::MarketPct,
            -1000,
            AdhocUnit::Pct,
            AdhocBasis::Market,
        )?;
        let by = |id: i64| lines.iter().find(|l| l.item_id == id).unwrap();
        let s = by(sheoldred);
        assert_eq!((s.now, s.new, s.note.as_str()), (Some(1200), Some(900), ""));
        assert_eq!(by(counterspell).new, None);
        assert_eq!(by(ragavan).note, "No market price.");
        assert_eq!(price(c, cm), Some(1200));
        assert_eq!(runs(c), 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn adhoc_modes() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, _listed, counterspell, ragavan) = adhoc_world(c);
        c.execute(
            "UPDATE collection_item SET cost_cents = 800 WHERE id = ?1",
            [sheoldred],
        )?;
        assert_eq!(
            adhoc_new(
                c,
                sheoldred,
                AdhocMode::Set,
                777,
                AdhocUnit::Eur,
                AdhocBasis::Market
            ),
            Some(775)
        );
        assert_eq!(
            adhoc_new(
                c,
                sheoldred,
                AdhocMode::Change,
                -100,
                AdhocUnit::Eur,
                AdhocBasis::Current
            ),
            Some(1100)
        );
        assert_eq!(
            adhoc_new(
                c,
                sheoldred,
                AdhocMode::Change,
                1000,
                AdhocUnit::Pct,
                AdhocBasis::Cost
            ),
            Some(880)
        );
        assert_eq!(
            adhoc_new(
                c,
                sheoldred,
                AdhocMode::MarketPct,
                0,
                AdhocUnit::Pct,
                AdhocBasis::Market
            ),
            Some(1000)
        );
        let l = repricer::adhoc(
            c,
            &[counterspell],
            AdhocMode::Change,
            100,
            AdhocUnit::Eur,
            AdhocBasis::Current,
        )?;
        assert_eq!(l[0].note, "No current price.");
        let l = repricer::adhoc(
            c,
            &[ragavan],
            AdhocMode::Change,
            100,
            AdhocUnit::Eur,
            AdhocBasis::Cost,
        )?;
        assert_eq!(l[0].note, "No cost.");
        Ok(())
    })
    .unwrap();
}

#[test]
fn adhoc_rounds_toward_the_change() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, ..) = adhoc_world(c); // current 12.00, market 10.00, step 0.05
        let new = |mode, value, unit, basis| adhoc_new(c, sheoldred, mode, value, unit, basis);
        // 11.88 is nearer 11.90, above what was asked: a decrease rounds down
        assert_eq!(
            new(AdhocMode::Change, -100, AdhocUnit::Pct, AdhocBasis::Current),
            Some(1185)
        );
        // 12.12 is nearer 12.10, below what was asked: an increase rounds up
        assert_eq!(
            new(AdhocMode::Change, 100, AdhocUnit::Pct, AdhocBasis::Current),
            Some(1215)
        );
        assert_eq!(
            new(AdhocMode::Change, -1, AdhocUnit::Eur, AdhocBasis::Current),
            Some(1195)
        );
        assert_eq!(
            new(
                AdhocMode::MarketPct,
                -10,
                AdhocUnit::Pct,
                AdhocBasis::Market
            ),
            Some(995)
        );
        assert_eq!(
            new(AdhocMode::MarketPct, 10, AdhocUnit::Pct, AdhocBasis::Market),
            Some(1005)
        );
        // a cheap card still moves by a step
        let counterspell = item(c, COUNTERSPELL, 1, None);
        listing(c, counterspell, l("ct", Some("0.10"), "published"));
        let cheap = |value| {
            adhoc_new(
                c,
                counterspell,
                AdhocMode::Change,
                value,
                AdhocUnit::Pct,
                AdhocBasis::Current,
            )
        };
        assert_eq!(cheap(-200), Some(5));
        assert_eq!(cheap(200), Some(15));
        Ok(())
    })
    .unwrap();
}

#[test]
fn adhoc_notes_a_price_that_stays() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, ..) = adhoc_world(c); // current 12.00, market 10.00, step 0.05
        let note = |mode, value, basis| {
            let lines =
                repricer::adhoc(c, &[sheoldred], mode, value, AdhocUnit::Pct, basis).unwrap();
            (lines[0].new, lines[0].note.clone())
        };
        // market +20.1% = 12.01, rounded up to 12.05: moves
        assert_eq!(
            note(AdhocMode::MarketPct, 2010, AdhocBasis::Market).0,
            Some(1205)
        );
        // market +19.9% = 11.99, rounded up to the current 12.00
        assert_eq!(
            note(AdhocMode::MarketPct, 1990, AdhocBasis::Market),
            (
                Some(1200),
                "Rounded to the €0.05 step, the price stays the same.".to_owned()
            )
        );
        assert_eq!(
            note(AdhocMode::MarketPct, 2000, AdhocBasis::Market),
            (Some(1200), "Already at this price.".to_owned())
        );
        assert_eq!(
            note(AdhocMode::Change, 0, AdhocBasis::Current),
            (Some(1200), "Already at this price.".to_owned())
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn adhoc_floors_and_cost() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, _listed, counterspell, _) = adhoc_world(c);
        c.execute("UPDATE settings SET hold_below_cost = 1 WHERE id = 1", [])?;
        c.execute(
            "UPDATE collection_item SET cost_cents = 400 WHERE id = ?1",
            [counterspell],
        )?;
        add_rule(
            c,
            R {
                kind: "floor",
                pct: -2000,
                ..r("floor")
            },
        );
        let lines = repricer::adhoc(
            c,
            &[sheoldred, counterspell],
            AdhocMode::Set,
            100,
            AdhocUnit::Eur,
            AdhocBasis::Market,
        )?;
        let s = lines.iter().find(|l| l.item_id == sheoldred).unwrap();
        assert_eq!(s.new, Some(800));
        assert!(
            s.note.contains("Raised to the floor of floor"),
            "{}",
            s.note
        );
        let k = lines.iter().find(|l| l.item_id == counterspell).unwrap();
        assert_eq!(k.new, Some(400));
        assert!(k.note.contains("Held at cost"), "{}", k.note);
        Ok(())
    })
    .unwrap();
}

#[test]
fn adhoc_apply_creates_listings_and_records_an_adhoc_run() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, listed, counterspell, ragavan) = adhoc_world(c);
        c.execute("DELETE FROM listing WHERE id = ?1", [listed])?;
        c.execute("UPDATE collection_item SET cost_cents = 1000 WHERE id = ?1", [sheoldred])?;
        c.execute("UPDATE collection_item SET cost_cents = 333 WHERE id = ?1", [counterspell])?;
        let lines = repricer::adhoc(
            c,
            &[sheoldred, counterspell, ragavan],
            AdhocMode::Change,
            -1000,
            AdhocUnit::Pct,
            AdhocBasis::Cost,
        )?;
        assert_eq!(repricer::apply_adhoc(c, &lines)?, 2);
        let (p, q, st): (Option<i64>, i64, String) = c.query_row(
            "SELECT price_cents, quantity, status FROM listing WHERE item_id = ?1 AND market = 'ct'",
            [sheoldred],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!((p, q, st.as_str()), (Some(900), 2, "to_publish"));
        let q: i64 = c.query_row(
            "SELECT quantity FROM listing WHERE item_id = ?1 AND market = 'ct'",
            [counterspell],
            |r| r.get(0),
        )?;
        assert_eq!(q, 3);
        let (trigger, changes): (String, i64) =
            c.query_row("SELECT trigger, changes FROM repricing_run", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        assert_eq!((trigger.as_str(), changes), ("adhoc", 2));
        let olds: i64 = c.query_row(
            "SELECT COUNT(*) FROM repricing_change WHERE old_price_cents IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(olds, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn adhoc_apply_updates_a_published_listing_and_prices_an_unpriced_one() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, listed, ..) = adhoc_world(c);
        let lines = repricer::adhoc(
            c,
            &[sheoldred],
            AdhocMode::MarketPct,
            -1000,
            AdhocUnit::Pct,
            AdhocBasis::Market,
        )?;
        repricer::apply_adhoc(c, &lines)?;
        assert_eq!((price(c, listed), status(c, listed)), (Some(900), "to_publish".into()));
        c.execute("DELETE FROM repricing_run", [])?;
        c.execute(
            "UPDATE listing SET price_cents = NULL, status = 'to_publish' WHERE id = ?1",
            [listed],
        )?;
        let lines = repricer::adhoc(
            c,
            &[sheoldred],
            AdhocMode::MarketPct,
            -1000,
            AdhocUnit::Pct,
            AdhocBasis::Market,
        )?;
        assert_eq!(repricer::apply_adhoc(c, &lines)?, 1);
        assert_eq!(price(c, listed), Some(900));
        let (delta, old): (i64, Option<i64>) = c.query_row(
            "SELECT r.value_delta_cents, c.old_price_cents FROM repricing_run r JOIN repricing_change c ON c.run_id = r.id",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!((delta, old), (0, None));
        Ok(())
    })
    .unwrap();
}

// ---- the sync ----

fn rows(listing_id: i64, price: Option<&str>) -> PriceRow {
    PriceRow {
        listing_id,
        price: price.map(str::to_owned),
        offers: Some(3),
        ct_blueprint_id: None,
    }
}

#[test]
fn sync_reprice_uses_the_rules_and_records_a_sync_run() {
    let db = setup();
    db.with(|c| {
        let it = item(c, SHEOLDRED, 1, None);
        let published = listing(c, it, l("ct", Some("12.00"), "published"));
        add_rule(c, r("Market -10"));
        let r = prices::record(c, &[rows(published, Some("10.00"))], &[])?;
        assert_eq!(r.repriced, 1);
        assert_eq!(
            (price(c, published), status(c, published)),
            (Some(900), "to_publish".into())
        );
        let (trigger, changes, id): (String, i64, i64) =
            c.query_row("SELECT trigger, changes, id FROM repricing_run", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        assert_eq!((trigger.as_str(), changes), ("sync", 1));
        let m: String = c.query_row(
            "SELECT market FROM repricing_change WHERE run_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        assert_eq!(m, "ct");
        // a second post moves nothing: no run kept
        let r = prices::record(c, &[rows(published, Some("10.00"))], &[])?;
        assert_eq!(r.repriced, 0);
        assert_eq!(runs(c), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn sync_without_rules_behaves_as_before() {
    let db = setup();
    db.with(|c| {
        let it = item(c, SHEOLDRED, 1, None);
        let unpriced = listing(
            c,
            it,
            L {
                market_price: Some(None),
                ..l("ct", None, "to_publish")
            },
        );
        let r = prices::record(c, &[rows(unpriced, Some("10.03"))], &[])?;
        assert_eq!(r.repriced, 1);
        assert_eq!(price(c, unpriced), Some(1005)); // market price rounded to the 0.05 step
                                                    // a priced listing keeps its price
        let kept = listing(
            c,
            item(c, SOLITUDE, 1, None),
            l("ct", Some("7.77"), "published"),
        );
        prices::record(c, &[rows(kept, Some("20.00"))], &[])?;
        assert_eq!(
            (price(c, kept), status(c, kept)),
            (Some(777), "published".into())
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn over_time_steps_once_per_interval_across_runs() {
    let db = setup();
    db.with(|c| {
        let it = item(c, SHEOLDRED, 1, None);
        let id = listing(
            c,
            it,
            L {
                listed_days_ago: Some(30),
                ..l("ct", Some("10.00"), "published")
            },
        );
        add_rule(
            c,
            R {
                kind: "over_time",
                reference: "current",
                interval: Some(7),
                pct: -1000,
                ..r("drop")
            },
        );
        // the floor: market 10.00 - 20% = 8.00
        add_rule(
            c,
            R {
                kind: "floor",
                reference: "market",
                pct: -2000,
                ..r("floor")
            },
        );
        // the sync's runs: one step now, none on the following runs of the same interval
        prices::record(c, &[rows(id, Some("10.00"))], &[])?;
        assert_eq!(price(c, id), Some(900));
        prices::record(c, &[rows(id, Some("10.00"))], &[])?;
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, id), Some(900));
        // next interval: another step, down to the floor and no further
        c.execute(
            "UPDATE listing SET last_step_at = ?2 WHERE id = ?1",
            params![id, ago_days(7)],
        )?;
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, id), Some(810));
        c.execute(
            "UPDATE listing SET last_step_at = ?2 WHERE id = ?1",
            params![id, ago_days(7)],
        )?;
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, id), Some(800)); // 7.29 held at the floor 8.00
        c.execute(
            "UPDATE listing SET last_step_at = ?2 WHERE id = ?1",
            params![id, ago_days(7)],
        )?;
        repricer::run(c, RunTrigger::Manual)?;
        assert_eq!(price(c, id), Some(800));
        Ok(())
    })
    .unwrap();
}

#[test]
fn engine_rules_reads_the_stored_rules() {
    let db = setup();
    db.with(|c| {
        add_rule(
            c,
            R {
                round_to: "0.50",
                interval: Some(3),
                draft: true,
                ..r("a")
            },
        );
        let rules = repricer::engine_rules(c)?;
        assert_eq!(rules.len(), 1);
        assert_eq!(
            (rules[0].round_to, rules[0].interval_days, rules[0].active),
            (Some(50), Some(3), false)
        );
        let s = repricer::settings_of(c)?;
        assert_eq!((s.step_cents, s.hold_below_cost), (5, false));
        Ok(())
    })
    .unwrap();
}

#[test]
fn adhoc_pct_rounds_once_at_the_step() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, ..) = adhoc_world(c);
        c.execute(
            "UPDATE settings SET price_rounding = '1.00' WHERE id = 1",
            [],
        )?;
        // market 10.00 - 45.04% = 5.496: one rounding at the 1.00 step gives 5.00, not 5.50 -> 6.00
        let lines = repricer::adhoc(
            c,
            &[sheoldred],
            AdhocMode::MarketPct,
            -4504,
            AdhocUnit::Pct,
            AdhocBasis::Market,
        )?;
        assert_eq!(lines[0].new, Some(500));
        c.execute(
            "UPDATE settings SET price_rounding = '0.10' WHERE id = 1",
            [],
        )?;
        let counterspell = item(c, COUNTERSPELL, 1, None);
        listing(c, counterspell, l("ct", Some("3.00"), "published")); // market 3.33
        let lines = repricer::adhoc(
            c,
            &[counterspell],
            AdhocMode::MarketPct,
            -8660,
            AdhocUnit::Pct,
            AdhocBasis::Market,
        )?;
        assert_eq!(lines[0].new, Some(40));
        Ok(())
    })
    .unwrap();
}

#[test]
fn adhoc_sub_cent_candidate_is_compared_to_the_floor_exactly() {
    let db = setup();
    db.with(|c| {
        let (sheoldred, ..) = adhoc_world(c);
        // a floor of 1.00 (cost based) and a candidate of 0.996 (market 10.00 - 90.04%)
        add_rule(
            c,
            R {
                kind: "floor",
                reference: "cost",
                pct: 0,
                ..r("floor")
            },
        );
        c.execute(
            "UPDATE collection_item SET cost_cents = 100 WHERE id = ?1",
            [sheoldred],
        )?;
        c.execute(
            "UPDATE settings SET price_rounding = '0.01' WHERE id = 1",
            [],
        )?;
        let lines = repricer::adhoc(
            c,
            &[sheoldred],
            AdhocMode::MarketPct,
            -9004,
            AdhocUnit::Pct,
            AdhocBasis::Market,
        )?;
        let outcome = lines[0].outcome.as_ref().unwrap();
        assert!(outcome.blocked_by_floor);
        assert_eq!(outcome.floor_rule.as_ref().unwrap().name, "floor");
        assert_eq!(outcome.price, Some(100));
        Ok(())
    })
    .unwrap();
}
