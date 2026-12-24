mod common;

use ledger::domain::Market;
use ledger::sync::conflicts::{resolve, Resolved};
use ledger::sync::plan::{plan, status};
use ledger::sync::report::apply;
use ledger::sync::types::{PlanAction, Report, ReportResponse};
use ledger::Db;
use rusqlite::{params, Connection};
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";
const FABLE: &str = "mtg:neo:141";
const SOLITUDE: &str = "mtg:mh2:32";
const THOUGHTSEIZE: &str = "mtg:2xm:107";
const WRENN: &str = "mtg:2xm:179";
const RING: &str = "mtg:ltr:246";
const BOWMASTERS: &str = "mtg:ltr:154";
const RAGAVAN: &str = "mtg:mh2:138";

fn setup() -> Db {
    let db = Db::open_in_memory().unwrap();
    common::seed(&db);
    db
}

fn item(c: &Connection, printing: &str) -> i64 {
    item_with(c, printing, "NM", "EN", false)
}

fn item_with(c: &Connection, printing: &str, condition: &str, language: &str, foil: bool) -> i64 {
    c.execute(
        "INSERT INTO collection_item(printing_id, condition, language, foil, quantity, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, 1, '2026-01-01', '2026-01-01')",
        params![printing, condition, language, foil],
    )
    .unwrap();
    c.last_insert_rowid()
}

struct L {
    market: &'static str,
    status: &'static str,
    price: Option<i64>,
    market_id: &'static str,
    quantity: i64,
    pending_delete: bool,
}

fn listing() -> L {
    L {
        market: "ct",
        status: "to_publish",
        price: Some(500),
        market_id: "",
        quantity: 1,
        pending_delete: false,
    }
}

impl L {
    fn on(self, c: &Connection, item: i64) -> i64 {
        c.execute(
            "INSERT INTO listing(item_id, market, status, price_cents, market_listing_id, quantity, pending_delete, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '2026-01-01')",
            params![item, self.market, self.status, self.price, self.market_id, self.quantity, self.pending_delete],
        )
        .unwrap();
        c.last_insert_rowid()
    }
}

/// A report of `market` with the given extra fields (the run id and times are filled in).
fn report(market: &str, extra: Value) -> Report {
    let mut v = json!({
        "run_id": "run", "market": market,
        "started_at": "2026-01-01T00:00:00Z", "finished_at": "2026-01-01T00:01:00Z", "results": [],
    });
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    serde_json::from_value(v).unwrap()
}

fn run(c: &Connection, market: &str, extra: Value) -> ReportResponse {
    apply(c, &report(market, extra)).unwrap()
}

fn text(c: &Connection, sql: &str, id: i64) -> String {
    c.query_row(sql, [id], |r| r.get(0)).unwrap()
}

fn link(c: &Connection, printing: &str) -> Option<(Option<i64>, Option<i64>)> {
    c.query_row(
        "SELECT cm_product_id, ct_blueprint_id FROM market_link WHERE printing_id = ?1",
        [printing],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .ok()
}

fn set_link(c: &Connection, printing: &str, cm: Option<i64>, ct: Option<i64>) {
    c.execute(
        "INSERT OR REPLACE INTO market_link(printing_id, cm_product_id, ct_blueprint_id) VALUES (?1, ?2, ?3)",
        params![printing, cm, ct],
    )
    .unwrap();
}

fn set_catalog(c: &Connection, printing: &str, cm: Option<i64>, ct: Option<i64>) {
    c.execute(
        "UPDATE printing SET cm_product_id = ?2, ct_blueprint_id = ?3 WHERE id = ?1",
        params![printing, cm, ct],
    )
    .unwrap();
}

fn warnings(c: &Connection) -> Vec<String> {
    let mut s = c
        .prepare("SELECT message FROM sync_log WHERE level = 'warn' ORDER BY id")
        .unwrap();
    s.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn logs(c: &Connection) -> Vec<(String, String)> {
    let mut s = c
        .prepare("SELECT level, message FROM sync_log ORDER BY id")
        .unwrap();
    s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn listing_row(c: &Connection, id: i64) -> (String, String, String) {
    c.query_row(
        "SELECT status, market_listing_id, error_message FROM listing WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

fn exists(c: &Connection, id: i64) -> bool {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM listing WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )
    .unwrap()
}

// ---- plan ----

#[test]
fn plan_lists_changes_per_market() {
    let db = setup();
    db.with(|c| {
        let counter = item_with(c, COUNTERSPELL, "NM", "IT", false);
        let l = L {
            price: Some(80),
            ..listing()
        }
        .on(c, counter);
        L {
            market: "cm",
            status: "published",
            ..listing()
        }
        .on(c, item(c, SHEOLDRED));
        let ct = plan(c, Market::CardTrader)?;
        assert_eq!(ct.changes.len(), 1);
        let change = &ct.changes[0];
        assert_eq!(
            (
                change.listing_id,
                change.action,
                change.market_listing_id.as_str(),
                change.price.as_str(),
                change.quantity
            ),
            (l, PlanAction::Create, "", "0.80", 1)
        );
        assert!(plan(c, Market::Cardmarket)?.changes.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn plan_item_fields() {
    let db = setup();
    db.with(|c| {
        let counter = item_with(c, COUNTERSPELL, "NM", "IT", false);
        L::on(listing(), c, counter);
        set_catalog(c, COUNTERSPELL, Some(1201), None);
        let v = serde_json::to_value(plan(c, Market::CardTrader)?).unwrap();
        let item = &v["changes"][0]["item"];
        let mut keys: Vec<_> = item.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        let mut want = vec![
            "id", "printing_id", "name", "set_code", "set_name", "cm_expansion_name", "collector_number", "variant",
            "rarity", "kind", "game", "cm_product_id", "ct_blueprint_id", "condition", "language", "foil",
        ];
        want.sort();
        assert_eq!(keys, want);
        assert_eq!(
            *item,
            json!({
                "id": counter, "printing_id": COUNTERSPELL, "name": "Counterspell", "set_code": "dmr",
                "set_name": "Dominaria Remastered", "cm_expansion_name": null, "collector_number": "45",
                "variant": "", "rarity": "", "kind": "card", "game": "mtg", "cm_product_id": 1201,
                "ct_blueprint_id": null, "condition": "NM", "language": "IT", "foil": false
            })
        );
        assert_eq!(v["market"], "ct");
        assert_eq!(v["changes"][0]["action"], "create");
        assert_eq!(v["fees_wanted"], json!([]));
        Ok(())
    })
    .unwrap();
}

#[test]
fn plan_item_learned_ids_and_expansion_name() {
    let db = setup();
    db.with(|c| {
        L::on(listing(), c, item(c, COUNTERSPELL));
        c.execute(
            "INSERT INTO expansion_market_link(expansion_code, cm_expansion_name) VALUES ('dmr', 'Dominaria Remastered')",
            [],
        )?;
        let ids = |c: &Connection| {
            let p = plan(c, Market::CardTrader).unwrap();
            let i = &p.changes[0].item;
            (i.cm_product_id, i.ct_blueprint_id, i.cm_expansion_name.clone())
        };
        assert_eq!(ids(c), (None, None, Some("Dominaria Remastered".into())));
        set_link(c, COUNTERSPELL, Some(1201), None);
        assert_eq!(ids(c).0, Some(1201));
        set_catalog(c, COUNTERSPELL, Some(42), Some(7));
        assert_eq!(ids(c), (Some(42), Some(7), Some("Dominaria Remastered".into())));
        Ok(())
    })
    .unwrap();
}

#[test]
fn unlinked_printing_has_null_ids() {
    let db = setup();
    db.with(|c| {
        L {
            market: "cm",
            ..listing()
        }
        .on(c, item(c, RING));
        let p = plan(c, Market::Cardmarket)?;
        assert_eq!(p.changes.len(), 1);
        let i = &p.changes[0].item;
        assert_eq!(
            (i.printing_id.as_str(), i.cm_product_id, i.ct_blueprint_id),
            (RING, None, None)
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn actions() {
    let db = setup();
    db.with(|c| {
        let cm = || L {
            market: "cm",
            ..listing()
        };
        let create = cm().on(c, item(c, THOUGHTSEIZE));
        let update = L {
            market_id: "A1",
            ..cm()
        }
        .on(c, item(c, WRENN));
        let paused = L {
            market_id: "A2",
            status: "paused",
            ..cm()
        }
        .on(c, item(c, BOWMASTERS));
        let removed = L {
            market_id: "A3",
            status: "published",
            pending_delete: true,
            ..cm()
        }
        .on(c, item(c, RING));
        L {
            market_id: "A4",
            status: "published",
            ..cm()
        }
        .on(c, item(c, RAGAVAN)); // nothing to do
        L {
            status: "paused",
            ..cm()
        }
        .on(c, item(c, SOLITUDE)); // paused, not on the market: nothing
        let none_left = L {
            market_id: "A5",
            quantity: 0,
            ..cm()
        }
        .on(c, item(c, FABLE));
        let actions: Vec<_> = plan(c, Market::Cardmarket)?
            .changes
            .iter()
            .map(|ch| (ch.listing_id, ch.action))
            .collect();
        assert_eq!(
            actions,
            [
                (create, PlanAction::Create),
                (update, PlanAction::Update),
                (paused, PlanAction::Delete),
                (removed, PlanAction::Delete),
                (none_left, PlanAction::Delete)
            ]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn plan_names_the_games_to_read() {
    let db = setup();
    db.with(|c| {
        assert_eq!(plan(c, Market::CardTrader)?.games, Some(vec![]));
        // a listing with nothing to push still makes the agent read the market's stock
        L {
            status: "sold",
            quantity: 0,
            ..listing()
        }
        .on(c, item(c, RAGAVAN));
        let p = plan(c, Market::CardTrader)?;
        assert!(p.changes.is_empty());
        assert_eq!(p.games, Some(vec!["mtg".to_owned()]));
        assert_eq!(plan(c, Market::Cardmarket)?.games, Some(vec![]));
        Ok(())
    })
    .unwrap();
}

#[test]
fn plan_leaves_out_unpriced() {
    let db = setup();
    db.with(|c| {
        let unpriced = L {
            price: None,
            ..listing()
        }
        .on(c, item(c, SHEOLDRED));
        let priced = L::on(listing(), c, item(c, COUNTERSPELL));
        let p = plan(c, Market::CardTrader)?;
        assert_eq!(p.unpriced, Some(vec![unpriced]));
        let planned: Vec<_> = p.changes.iter().map(|ch| ch.listing_id).collect();
        assert_eq!(planned, [priced]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn status_counts_unpriced_apart() {
    let db = setup();
    db.with(|c| {
        L {
            price: None,
            ..listing()
        }
        .on(c, item(c, SHEOLDRED));
        let s = status(c)?;
        assert_eq!(s["pending"], json!({"cm": 0, "ct": 0}));
        assert_eq!(s["unpriced"], json!({"cm": 0, "ct": 1}));
        L {
            market: "cm",
            ..listing()
        }
        .on(c, item(c, COUNTERSPELL));
        L {
            market: "cm",
            status: "published",
            ..listing()
        }
        .on(c, item(c, WRENN));
        let s = status(c)?;
        assert_eq!(s["pending"], json!({"cm": 1, "ct": 0}));
        assert_eq!(s["markets"][0]["code"], "cm");
        Ok(())
    })
    .unwrap();
}

// ---- results ----

#[test]
fn results_are_applied() {
    let db = setup();
    db.with(|c| {
        let counter = L::on(listing(), c, item(c, COUNTERSPELL));
        let fable = L::on(listing(), c, item(c, FABLE));
        let removed = L {
            market: "cm",
            market_id: "A3",
            status: "published",
            pending_delete: true,
            ..listing()
        }
        .on(c, item(c, RING));
        let r = run(
            c,
            "ct",
            json!({"results": [
                {"listing_id": counter, "ok": true, "market_listing_id": "555"},
                {"listing_id": fable, "ok": false, "error": "blueprint not found"},
                {"listing_id": removed, "ok": true},  // a Cardmarket listing in a CardTrader run: ignored
                {"listing_id": 9999, "ok": true, "market_listing_id": "999"},
            ]}),
        );
        assert_eq!(
            (r.applied, r.conflicts, r.orders_new, r.unmatched.len()),
            (2, 0, 0, 0)
        );
        assert_eq!(
            listing_row(c, counter),
            ("published".into(), "555".into(), String::new())
        );
        let listed: Option<String> = c.query_row(
            "SELECT listed_at FROM listing WHERE id = ?1",
            [counter],
            |r| r.get(0),
        )?;
        assert!(listed.is_some());
        assert_eq!(
            listing_row(c, fable),
            ("error".into(), String::new(), "blueprint not found".into())
        );
        assert!(exists(c, removed));
        assert!(warnings(c)
            .iter()
            .any(|m| m.contains("Fable of the Mirror-Breaker not synced")));
        Ok(())
    })
    .unwrap();
}

#[test]
fn lookup_failure_keeps_an_issue_until_published() {
    let db = setup();
    db.with(|c| {
        let fable = L::on(listing(), c, item(c, FABLE));
        let candidates = json!([{"name": "Fable of the Mirror-Breaker - Showcase", "expansion": "Kamigawa: Neon Dynasty",
                                 "number": "357", "id": 4242}]);
        run(c, "ct", json!({"results": [{"listing_id": fable, "ok": false,
            "error": "no certain CardTrader blueprint (none found)", "candidates": candidates}]}));
        let issue = |c: &Connection| -> (String, Value, String) {
            c.query_row(
                "SELECT market_issue, market_issue_candidates, status FROM listing WHERE id = ?1",
                [fable],
                |r| Ok((r.get(0)?, serde_json::from_str(&r.get::<_, String>(1)?).unwrap(), r.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(
            issue(c),
            ("no certain CardTrader blueprint (none found)".into(), candidates, "error".into())
        );
        run(c, "ct", json!({"results": [{"listing_id": fable, "ok": true, "market_listing_id": "777"}]}));
        assert_eq!(issue(c), (String::new(), json!([]), "published".into()));
        Ok(())
    })
    .unwrap();
}

#[test]
fn failure_without_candidates_is_no_issue() {
    let db = setup();
    db.with(|c| {
        let fable = L::on(listing(), c, item(c, FABLE));
        run(
            c,
            "ct",
            json!({"results": [{"listing_id": fable, "ok": false, "error": "import refused"}]}),
        );
        let issue: String = text(c, "SELECT market_issue FROM listing WHERE id = ?1", fable);
        assert_eq!(issue, "");
        assert_eq!(listing_row(c, fable).0, "error");
        Ok(())
    })
    .unwrap();
}

#[test]
fn delete_results() {
    let db = setup();
    db.with(|c| {
        let cm = || L { market: "cm", ..listing() };
        let removed = L { market_id: "A3", status: "published", pending_delete: true, ..cm() }.on(c, item(c, RING));
        let paused = L { market_id: "A2", status: "paused", ..cm() }.on(c, item(c, BOWMASTERS));
        run(c, "cm", json!({"results": [{"listing_id": removed, "ok": true}, {"listing_id": paused, "ok": true}]}));
        assert!(!exists(c, removed));
        assert_eq!(listing_row(c, paused), ("paused".into(), String::new(), String::new()));
        let (st, at): (String, Option<String>) = c.query_row(
            "SELECT status, last_sync FROM market_connection WHERE market = 'cm'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(st, "ok");
        assert!(at.is_some());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_failed_delete_keeps_the_listing_status() {
    let db = setup();
    db.with(|c| {
        let paused = L {
            market: "cm",
            market_id: "A2",
            status: "paused",
            ..listing()
        }
        .on(c, item(c, BOWMASTERS));
        run(
            c,
            "cm",
            json!({"results": [{"listing_id": paused, "ok": false, "error": "refused"}]}),
        );
        assert_eq!(
            listing_row(c, paused),
            ("paused".into(), "A2".into(), "refused".into())
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_result_for_a_listing_not_to_push_only_learns_its_id() {
    let db = setup();
    db.with(|c| {
        let l = L {
            status: "published",
            ..listing()
        }
        .on(c, item(c, FABLE));
        let r = run(
            c,
            "ct",
            json!({"results": [{"listing_id": l, "ok": true, "market_listing_id": "12"}]}),
        );
        assert_eq!(r.applied, 1);
        assert_eq!(
            listing_row(c, l),
            ("published".into(), "12".into(), String::new())
        );
        let r = run(
            c,
            "ct",
            json!({"results": [{"listing_id": l, "ok": true, "market_listing_id": "13"}]}),
        );
        assert_eq!(r.applied, 0);
        assert_eq!(listing_row(c, l).1, "12");
        Ok(())
    })
    .unwrap();
}

// ---- stock ----

#[test]
fn stock_conflicts_and_unmatched() {
    let db = setup();
    db.with(|c| {
        let cm = || L { market: "cm", status: "published", ..listing() };
        let known = L { market_id: "A1", price: Some(2990), ..cm() }.on(c, item(c, WRENN));
        let gone = L { market_id: "A2", ..cm() }.on(c, item(c, THOUGHTSEIZE));
        let r = run(c, "cm", json!({"stock": [
            {"market_listing_id": "A1", "name": "Wrenn and Six", "quantity": 1, "price": "27.00"},
            {"market_listing_id": "Z9", "name": "Mystery", "set_code": "XXX", "condition": "NM", "language": "EN",
             "foil": false, "quantity": 3, "price": "1.00"},
        ]}));
        assert_eq!(r.conflicts, 2);
        assert_eq!(r.unmatched.len(), 1);
        let row = &r.unmatched[0];
        assert_eq!(
            (row["market_listing_id"].as_str(), row["name"].as_str(), row["quantity"].as_i64(), row["price"].as_str()),
            (Some("Z9"), Some("Mystery"), Some(3), Some("1.00"))
        );
        assert_eq!(row["item_id"], Value::Null);
        let mut s = c.prepare(
            "SELECT item_id, field, local_value, remote_value, remote_amount, id FROM sync_conflict \
             WHERE market = 'cm' AND resolution = 'open' ORDER BY id",
        )?;
        let rows: Vec<(i64, String, String, String, Option<i64>, i64)> = s
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
            .map(Result::unwrap)
            .collect();
        let known_item: i64 = c.query_row("SELECT item_id FROM listing WHERE id = ?1", [known], |r| r.get(0))?;
        let gone_item: i64 = c.query_row("SELECT item_id FROM listing WHERE id = ?1", [gone], |r| r.get(0))?;
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].0, rows[0].1.as_str(), rows[0].2.as_str(), rows[0].3.as_str(), rows[0].4),
            (known_item, "price", "€29.90", "€27.00", Some(2700))
        );
        assert_eq!(
            (rows[1].0, rows[1].1.as_str(), rows[1].3.as_str(), rows[1].4),
            (gone_item, "status", "Not on Cardmarket", None)
        );
        let price_conflict = rows[0].5;
        // a second run refreshes the open conflicts instead of duplicating them
        run(c, "cm", json!({"stock": [{"market_listing_id": "A1", "quantity": 1, "price": "27.50"}]}));
        let n: i64 = c.query_row("SELECT COUNT(*) FROM sync_conflict WHERE resolution = 'open'", [], |r| r.get(0))?;
        assert_eq!(n, 2);
        let remote: String = text(c, "SELECT remote_value FROM sync_conflict WHERE id = ?1", price_conflict);
        assert_eq!(remote, "€27.50");
        Ok(())
    })
    .unwrap();
    // keep remote applies the cents to the Cardmarket listing
    db.with(|c| {
        let id: i64 = c.query_row(
            "SELECT id FROM sync_conflict WHERE field = 'price'",
            [],
            |r| r.get(0),
        )?;
        assert!(matches!(resolve(c, id, "remote")?, Resolved::Done(..)));
        let price: i64 = c.query_row(
            "SELECT price_cents FROM listing WHERE market_listing_id = 'A1'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(price, 2750);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_matching_stock_leaves_no_conflict_and_a_quantity_difference_is_one() {
    let db = setup();
    db.with(|c| {
        L { market: "cm", status: "published", market_id: "A1", quantity: 2, ..listing() }.on(c, item(c, WRENN));
        let r = run(c, "cm", json!({"stock": [{"market_listing_id": "A1", "quantity": 2, "price": "5"}]}));
        assert_eq!(r.conflicts, 0);
        let r = run(c, "cm", json!({"stock": [{"market_listing_id": "A1", "quantity": 1, "price": "5.00"}]}));
        assert_eq!(r.conflicts, 1);
        let (local, remote, amount): (String, String, i64) = c.query_row(
            "SELECT local_value, remote_value, remote_amount FROM sync_conflict WHERE field = 'quantity'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!((local.as_str(), remote.as_str(), amount), ("2 for sale", "1 for sale", 1));
        // matching again closes it
        run(c, "cm", json!({"stock": [{"market_listing_id": "A1", "quantity": 2, "price": "5.00"}]}));
        let n: i64 = c.query_row("SELECT COUNT(*) FROM sync_conflict", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_bad_stock_row_is_skipped_with_a_warning_and_the_results_are_kept() {
    let db = setup();
    db.with(|c| {
        let l = L::on(listing(), c, item(c, FABLE));
        let known = L { market: "ct", status: "published", market_id: "K1", price: Some(500), ..listing() }
            .on(c, item(c, WRENN));
        let r = run(
            c,
            "ct",
            json!({"results": [{"listing_id": l, "ok": true, "market_listing_id": "1"}],
            "stock": [
                {"market_listing_id": "1", "name": "Fable of the Mirror-Breaker", "price": "1.234"},
                {"market_listing_id": "2", "name": "Ragavan", "quantity": -1, "price": "1.00"},
                {"market_listing_id": "K1", "name": "Wrenn and Six", "quantity": 1, "price": "7.00"},
            ]}),
        );
        assert_eq!(listing_row(c, l).0, "published");
        assert_eq!(listing_row(c, l).1, "1");
        assert_eq!(r.applied, 1);
        assert_eq!(r.conflicts, 1); // only K1 differs (price); the skipped row of listing 1 is still on the market
        assert!(r.unmatched.is_empty());
        let _ = known;
        let w = warnings(c);
        assert_eq!(w.len(), 3, "{w:?}");
        assert!(w[0].contains("Fable of the Mirror-Breaker") && w[0].contains("invalid price"), "{w:?}");
        assert!(w[1].contains("Ragavan") && w[1].contains("negative quantity"), "{w:?}");
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_skipped_row_of_a_known_listing_raises_no_conflict() {
    let db = setup();
    db.with(|c| {
        let l = L { market: "cm", status: "published", market_id: "A1", price: Some(500), ..listing() }
            .on(c, item(c, WRENN));
        let r = run(
            c,
            "cm",
            json!({"stock": [{"market_listing_id": "A1", "name": "Wrenn and Six", "quantity": 5, "price": "9.999"}]}),
        );
        assert_eq!(r.conflicts, 0);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM sync_conflict", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        assert_eq!(listing_row(c, l).0, "published");
        assert_eq!(warnings(c).len(), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_report_with_an_error_still_applies_the_confirmed_results() {
    let db = setup();
    db.with(|c| {
        let l = L::on(listing(), c, item(c, FABLE));
        let other = L::on(listing(), c, item(c, WRENN));
        let r = run(
            c,
            "ct",
            json!({"error": "stopped: needs the user",
            "results": [{"listing_id": l, "ok": true, "market_listing_id": "R1"}]}),
        );
        assert_eq!(r.applied, 1);
        assert_eq!(listing_row(c, l).0, "published");
        assert_eq!(listing_row(c, l).1, "R1");
        assert_eq!(listing_row(c, other).0, "to_publish");
        let st: String = c.query_row(
            "SELECT status FROM market_connection WHERE market = 'ct'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(st, "error");
        Ok(())
    })
    .unwrap();
}

#[test]
fn unmatched_stock_suggests_item_by_market_link() {
    let db = setup();
    db.with(|c| {
        let sheoldred = item_with(c, SHEOLDRED, "LP", "IT", false);
        let counter = item(c, COUNTERSPELL);
        set_link(c, SHEOLDRED, Some(1301), None);
        set_link(c, COUNTERSPELL, None, Some(1201));
        let r = run(c, "cm", json!({"stock": [
            {"market_listing_id": "Z9", "cm_product_id": 1301, "condition": "LP", "language": "IT", "quantity": 1, "price": "70.00"},
            {"market_listing_id": "Z8", "ct_blueprint_id": 1201, "quantity": 1, "price": "1.00"},
            {"market_listing_id": "Z7", "cm_product_id": 123, "quantity": 1, "price": "1.00"},
        ]}));
        let got: Vec<(String, Option<i64>)> = r
            .unmatched
            .iter()
            .map(|u| (u["market_listing_id"].as_str().unwrap().to_owned(), u["item_id"].as_i64()))
            .collect();
        assert_eq!(
            got,
            [("Z9".to_owned(), Some(sheoldred)), ("Z8".to_owned(), Some(counter)), ("Z7".to_owned(), None)]
        );
        Ok(())
    })
    .unwrap();
}

fn unmatched(c: &Connection, market: &str, rows: &[Value]) -> Vec<Option<i64>> {
    let stock: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(n, r)| {
            let mut v =
                json!({"market_listing_id": format!("Z{n}"), "quantity": 1, "price": "1.00"});
            for (k, x) in r.as_object().unwrap() {
                v[k] = x.clone();
            }
            v
        })
        .collect();
    run(c, market, json!({"stock": stock}))
        .unmatched
        .iter()
        .map(|u| u["item_id"].as_i64())
        .collect()
}

#[test]
fn suggestion_by_catalog_id() {
    let db = setup();
    db.with(|c| {
        let sheoldred = item(c, SHEOLDRED);
        set_catalog(c, SHEOLDRED, Some(42), Some(7));
        assert_eq!(
            unmatched(c, "ct", &[json!({"ct_blueprint_id": 7})]),
            [Some(sheoldred)]
        );
        assert_eq!(
            unmatched(c, "cm", &[json!({"cm_product_id": 42})]),
            [Some(sheoldred)]
        );
        // the learned product of a printing the catalog has an id for is not used
        set_link(c, SHEOLDRED, Some(1301), None);
        assert_eq!(
            unmatched(c, "cm", &[json!({"cm_product_id": 1301})]),
            [None]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_shared_blueprint_picks_by_foil() {
    // MTG: a foil-only printing (101★) shares its base printing's (101) blueprint
    let db = setup();
    db.with(|c| {
        common::expansion(c, "tst", "Test", None);
        let base = common::printing(c, "tst", "101", "Shared", "card", "");
        let star = common::printing(c, "tst", "101★", "Shared", "card", "");
        c.execute(
            "UPDATE printing SET finishes = '[\"foil\"]' WHERE id = ?1",
            [&star],
        )?;
        for p in [&base, &star] {
            set_catalog(c, p, None, Some(9001));
        }
        let base_foil = item_with(c, &base, "NM", "EN", true);
        let base_plain = item(c, &base);
        let star_foil = item_with(c, &star, "NM", "EN", true);
        let got = unmatched(
            c,
            "ct",
            &[
                json!({"ct_blueprint_id": 9001, "foil": true}),
                json!({"ct_blueprint_id": 9001, "foil": false}),
            ],
        );
        assert_eq!(got, [Some(star_foil), Some(base_plain)]);
        c.execute("DELETE FROM collection_item WHERE id = ?1", [star_foil])?;
        assert_eq!(
            unmatched(c, "ct", &[json!({"ct_blueprint_id": 9001, "foil": true})]),
            [Some(base_foil)]
        );
        Ok(())
    })
    .unwrap();
}

// ---- learning ----

#[test]
fn cardmarket_result_learns_product_and_expansion_name() {
    let db = setup();
    db.with(|c| {
        let ring = L { market: "cm", ..listing() }.on(c, item(c, RING));
        let r = run(c, "cm", json!({"results": [{"listing_id": ring, "ok": true, "market_listing_id": "A1",
            "cm_product_id": 777, "cm_expansion_name": "  Tales of Middle-earth "}]}));
        assert_eq!(r.applied, 1);
        assert_eq!(link(c, RING), Some((Some(777), None)));
        let (cm_at, ct_at): (Option<String>, Option<String>) = c.query_row(
            "SELECT cm_learned_at, ct_learned_at FROM market_link WHERE printing_id = ?1",
            [RING],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert!(cm_at.is_some() && ct_at.is_none());
        let (name, at): (String, Option<String>) = c.query_row(
            "SELECT cm_expansion_name, learned_at FROM expansion_market_link WHERE expansion_code = 'ltr'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(name, "Tales of Middle-earth");
        assert!(at.is_some());
        Ok(())
    })
    .unwrap();
}

#[test]
fn learned_values_are_never_overwritten() {
    let db = setup();
    db.with(|c| {
        c.execute(
            "INSERT INTO expansion_market_link(expansion_code, cm_expansion_name) VALUES ('dmu', 'Dominaria United')",
            [],
        )?;
        set_link(c, SHEOLDRED, Some(1301), None);
        let l = L { market: "cm", ..listing() }.on(c, item(c, SHEOLDRED));
        run(c, "cm", json!({"results": [{"listing_id": l, "ok": true, "market_listing_id": "A1",
            "cm_product_id": 999, "cm_expansion_name": "Other"}]}));
        assert_eq!(link(c, SHEOLDRED), Some((Some(1301), None)));
        let w = warnings(c);
        assert_eq!(w.iter().filter(|m| m.contains("differs from the learned")).count(), 2);
        assert!(w.contains(&"Cardmarket: product 999 reported for Sheoldred, the Apocalypse (DMU #107) differs from the learned 1301: kept the learned one".to_owned()));
        assert!(w.contains(&"Cardmarket: expansion name “Other” reported for DMU · Dominaria United differs from the learned “Dominaria United”: kept the learned one".to_owned()));
        // the same values again: nothing, no warning
        run(c, "cm", json!({"results": [{"listing_id": l, "ok": true, "cm_product_id": 1301,
            "cm_expansion_name": "Dominaria United"}]}));
        let n = warnings(c).iter().filter(|m| m.contains("differs from the learned")).count();
        assert_eq!(n, 2);
        Ok(())
    })
    .unwrap();
}

#[test]
fn cardtrader_blueprint_of_another_printing_is_not_moved() {
    let db = setup();
    db.with(|c| {
        set_link(c, SOLITUDE, None, Some(3003));
        let fable = L::on(listing(), c, item(c, FABLE));
        run(c, "ct", json!({"results": [{"listing_id": fable, "ok": true, "market_listing_id": "556", "ct_blueprint_id": 3003}]}));
        assert_eq!(link(c, FABLE).and_then(|l| l.1), None);
        assert_eq!(link(c, SOLITUDE), Some((None, Some(3003))));
        assert!(warnings(c).contains(&"CardTrader: blueprint 3003 reported for Fable of the Mirror-Breaker (NEO #141) is already learned for another printing: not learned".to_owned()));
        // a learned blueprint is kept too
        let counter = L::on(listing(), c, item(c, COUNTERSPELL));
        set_link(c, COUNTERSPELL, None, Some(1201));
        run(c, "ct", json!({"results": [{"listing_id": counter, "ok": true, "market_listing_id": "555", "ct_blueprint_id": 1202}]}));
        assert_eq!(link(c, COUNTERSPELL), Some((None, Some(1201))));
        assert!(warnings(c).contains(&"CardTrader: blueprint 1202 reported for Counterspell (DMR #45) differs from the learned 1201: kept the learned one".to_owned()));
        Ok(())
    })
    .unwrap();
}

#[test]
fn two_printings_may_share_a_cardmarket_product() {
    let db = setup();
    db.with(|c| {
        let cm = || L {
            market: "cm",
            ..listing()
        };
        let ring = cm().on(c, item(c, RING));
        let bow = cm().on(c, item(c, BOWMASTERS));
        run(
            c,
            "cm",
            json!({"results": [
            {"listing_id": ring, "ok": true, "cm_product_id": 777},
            {"listing_id": bow, "ok": true, "cm_product_id": 777}]}),
        );
        assert_eq!(
            (link(c, RING), link(c, BOWMASTERS)),
            (Some((Some(777), None)), Some((Some(777), None)))
        );
        assert!(warnings(c).is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn markets_learn_only_their_own_ids() {
    let db = setup();
    db.with(|c| {
        let ts = L { market: "cm", ..listing() }.on(c, item(c, THOUGHTSEIZE));
        run(c, "cm", json!({"results": [{"listing_id": ts, "ok": true, "market_listing_id": "A1", "ct_blueprint_id": 5005}]}));
        assert_eq!(link(c, THOUGHTSEIZE), None);
        let counter = L::on(listing(), c, item(c, COUNTERSPELL));
        run(c, "ct", json!({"results": [{"listing_id": counter, "ok": true, "market_listing_id": "555",
            "cm_product_id": 777, "cm_expansion_name": "Dominaria Remastered"}]}));
        assert_eq!(link(c, COUNTERSPELL), None);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM expansion_market_link", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn stock_rows_of_known_listings_teach_ids() {
    let db = setup();
    db.with(|c| {
        L { market_id: "88", status: "published", ..listing() }.on(c, item(c, RAGAVAN));
        L { market_id: "556", status: "published", ..listing() }.on(c, item(c, FABLE));
        run(c, "ct", json!({"stock": [
            {"market_listing_id": "88", "ct_blueprint_id": 1001, "cm_product_id": 5, "quantity": 1, "price": "5.00"},
            {"market_listing_id": "556", "quantity": 1, "price": "5.00"},
            {"market_listing_id": "999", "ct_blueprint_id": 4004, "name": "Unknown", "quantity": 1, "price": "1.00"},
        ]}));
        assert_eq!(link(c, RAGAVAN), Some((None, Some(1001)))); // a CardTrader run teaches no Cardmarket id
        assert_eq!(link(c, FABLE), None);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM market_link WHERE ct_blueprint_id = 4004", [], |r| r.get(0))?;
        assert_eq!(n, 0); // unmatched rows teach nothing
        L { market: "cm", status: "published", market_id: "A3", ..listing() }.on(c, item(c, RING));
        run(c, "cm", json!({"stock": [
            {"market_listing_id": "A3", "cm_product_id": 777, "ct_blueprint_id": 9, "quantity": 1, "price": "5.00"},
            {"market_listing_id": "Z9", "cm_product_id": 888, "quantity": 1, "price": "1.00"},
        ]}));
        assert_eq!(link(c, RING), Some((Some(777), None)));
        let n: i64 = c.query_row("SELECT COUNT(*) FROM market_link WHERE cm_product_id = 888", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM expansion_market_link", [], |r| r.get(0))?;
        assert_eq!(n, 0); // stock rows teach no expansion names
        Ok(())
    })
    .unwrap();
}

#[test]
fn nothing_is_learned_where_the_catalog_has_an_id() {
    let db = setup();
    db.with(|c| {
        set_catalog(c, COUNTERSPELL, Some(42), Some(7));
        let ct = L::on(listing(), c, item(c, COUNTERSPELL));
        run(c, "ct", json!({"results": [{"listing_id": ct, "ok": true, "market_listing_id": "555", "ct_blueprint_id": 7}]}));
        assert_eq!(link(c, COUNTERSPELL), None);
        assert!(warnings(c).is_empty());
        run(c, "ct", json!({"results": [{"listing_id": ct, "ok": true, "ct_blueprint_id": 8}]}));
        assert!(warnings(c).contains(&"CardTrader: blueprint 8 reported for Counterspell (DMR #45) differs from the catalog's 7: kept the catalog's".to_owned()));
        Ok(())
    })
    .unwrap();
}

#[test]
fn no_certain_cardmarket_product_is_reported() {
    let db = setup();
    db.with(|c| {
        let ring = L { market: "cm", ..listing() }.on(c, item(c, RING));
        run(c, "cm", json!({"results": [{"listing_id": ring, "ok": false, "error": "no certain Cardmarket product"}]}));
        assert_eq!(listing_row(c, ring), ("error".into(), String::new(), "no certain Cardmarket product".into()));
        assert!(warnings(c).contains(&"Cardmarket: The One Ring not synced (no certain Cardmarket product)".to_owned()));
        assert_eq!(link(c, RING), None);
        Ok(())
    })
    .unwrap();
}

// ---- connection, log, orders ----

#[test]
fn error_report_marks_the_market() {
    let db = setup();
    db.with(|c| {
        run(
            c,
            "ct",
            json!({"error": "CardTrader said 401", "handle": "gabshop"}),
        );
        let row = |c: &Connection| -> (String, String, String) {
            c.query_row(
                "SELECT status, handle, last_error FROM market_connection WHERE market = 'ct'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(
            row(c),
            (
                "error".into(),
                "gabshop".into(),
                "CardTrader said 401".into()
            )
        );
        run(c, "ct", json!({}));
        assert_eq!(row(c), ("ok".into(), "gabshop".into(), String::new())); // no handle read: the stored one stays
        Ok(())
    })
    .unwrap();
}

#[test]
fn report_with_error_marks_connection_error_and_publishes_nothing() {
    let db = setup();
    db.with(|c| {
        let fable = L::on(listing(), c, item(c, FABLE));
        let r = run(c, "cm", json!({"error": "Cardmarket asks to log in"}));
        assert_eq!((r.applied, r.conflicts, r.orders_new), (0, 0, 0));
        let st: (String, String) = c.query_row(
            "SELECT status, last_error FROM market_connection WHERE market = 'cm'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(st, ("error".into(), "Cardmarket asks to log in".into()));
        // nothing is marked published, on either market
        assert_eq!(listing_row(c, fable).0, "to_publish");
        let published: i64 = c.query_row(
            "SELECT COUNT(*) FROM listing WHERE status = 'published'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(published, 0);
        assert_eq!(
            logs(c),
            [(
                "error".to_owned(),
                "Cardmarket: sync failed (Cardmarket asks to log in)".to_owned()
            )]
        );
        // the other market is untouched
        let ct: String = c.query_row(
            "SELECT status FROM market_connection WHERE market = 'ct'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(ct, "never");
        // pressing Sync again after the login works
        run(c, "cm", json!({}));
        let st: String = c.query_row(
            "SELECT status FROM market_connection WHERE market = 'cm'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(st, "ok");
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_summary_is_logged_with_its_level() {
    let db = setup();
    db.with(|c| {
        run(c, "ct", json!({}));
        assert_eq!(
            logs(c),
            [("ok".to_owned(), "CardTrader: sync, 0 changes applied, 0 new orders, 0 conflicts, 0 unmatched listings".to_owned())]
        );
        let fable = L::on(listing(), c, item(c, FABLE));
        run(c, "ct", json!({"results": [{"listing_id": fable, "ok": false, "error": "nope"}]}));
        let l = logs(c);
        assert_eq!(l[1], ("warn".to_owned(), "CardTrader: Fable of the Mirror-Breaker not synced (nope)".to_owned()));
        assert_eq!(l[2].0, "warn");
        Ok(())
    })
    .unwrap();
}

#[test]
fn orders_are_not_saved_until_plan_4() {
    let db = setup();
    db.with(|c| {
        let r = run(c, "cm", json!({
            "orders": [{
                "market_order_id": "1001", "state": "paid", "buyer_username": "bob", "buyer_name": "Bob Rossi",
                "ship_name": "Bob Rossi", "ship_street": "", "ship_zip": "", "ship_city": "Roma", "ship_province": "",
                "ship_country": "", "ship_country_code": "IT", "ship_note": "", "shipping_method": "Letter",
                "tracked": false, "tracking_code": "", "paid_at": "2026-01-01T00:00:00Z", "sent_at": null,
                "items_total": "10.00", "shipping_cost": "1.50", "market_fee": "0.50", "total": 11.5, "net": null,
                "currency": "EUR",
                "items": [{"market_item_id": "L1", "name": "Sheoldred, the Apocalypse", "expansion": "DMU",
                           "condition": "LP", "language": "IT", "foil": false, "quantity": 1, "price": "10.00"}]
            }],
            "fees": [{"market_order_id": "1001", "market_fee": "0.23"}],
        }));
        assert_eq!(r.orders_new, 0);
        let tables: i64 = c.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name LIKE '%order%'", [], |r| r.get(0))?;
        assert_eq!(tables, 0); // nothing to save them in yet
        assert!(plan(c, Market::Cardmarket)?.fees_wanted.unwrap().is_empty());
        let synced: Option<String> =
            c.query_row("SELECT orders_synced_at FROM market_connection WHERE market = 'cm'", [], |r| r.get(0))?;
        assert!(synced.is_none());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_negative_fee_is_skipped_with_a_warning() {
    let db = setup();
    db.with(|c| {
        let l = L {
            market: "cm",
            ..listing()
        }
        .on(c, item(c, FABLE));
        run(
            c,
            "cm",
            json!({"results": [{"listing_id": l, "ok": true, "market_listing_id": "9"}],
            "fees": [{"market_order_id": "1", "market_fee": "-0.01"}]}),
        );
        assert_eq!(listing_row(c, l).0, "published");
        let w = warnings(c);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("order 1"), "{w:?}");
        Ok(())
    })
    .unwrap();
}

#[test]
fn invalid_reports_do_not_deserialize() {
    assert!(serde_json::from_value::<Report>(
        json!({"market": "xx", "run_id": "r", "started_at": "", "finished_at": "", "results": []})
    )
    .is_err());
    assert!(serde_json::from_value::<Report>(json!({"market": "cm"})).is_err());
}
