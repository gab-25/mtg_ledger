mod common;

use chrono::{Duration, Utc};
use ledger::domain::Market;
use ledger::sync::prices::{self, PRICES_CAP};
use ledger::sync::types::{Candidate, PriceIssue, PriceRow};
use ledger::Db;
use rusqlite::{params, Connection};
use serde_json::json;

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";
const SOLITUDE: &str = "mtg:mh2:32";
const FABLE: &str = "mtg:neo:141";

/// The demo listings were all read just now in CardLedger's tests: here a test makes the listings it needs.
fn setup() -> Db {
    let db = Db::open_in_memory().unwrap();
    common::seed(&db);
    db
}

fn ago(hours: i64) -> String {
    (Utc::now() - Duration::hours(hours)).to_rfc3339_opts(chrono::SecondsFormat::Micros, false)
}

fn item(c: &Connection, printing: &str) -> i64 {
    c.execute(
        "INSERT INTO collection_item(printing_id, created_at, updated_at) VALUES (?1, '2026-01-01', '2026-01-01')",
        [printing],
    )
    .unwrap();
    c.last_insert_rowid()
}

struct Make<'a> {
    market: &'a str,
    status: &'a str,
    read_ago: Option<i64>,
    price: Option<i64>,
    pending_delete: bool,
}

fn make() -> Make<'static> {
    Make {
        market: "ct",
        status: "published",
        read_ago: None,
        price: Some(500),
        pending_delete: false,
    }
}

impl Make<'_> {
    fn on(self, c: &Connection, item: i64) -> i64 {
        c.execute(
            "INSERT INTO listing(item_id, market, status, quantity, price_cents, market_price_at, pending_delete, updated_at)
             VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, '2026-01-01')",
            params![
                item,
                self.market,
                self.status,
                self.price,
                self.read_ago.map(ago),
                self.pending_delete
            ],
        )
        .unwrap();
        c.last_insert_rowid()
    }
}

fn row(listing_id: i64, price: Option<&str>, offers: i64) -> PriceRow {
    PriceRow {
        listing_id,
        price: price.map(str::to_owned),
        offers: Some(offers),
        cm_product_id: None,
        ct_blueprint_id: None,
    }
}

fn ids(n: &ledger::sync::types::PricesNeeded) -> Vec<i64> {
    n.items.iter().map(|i| i.listing_id).collect()
}

type Prices = (Option<i64>, Option<i64>, Option<String>, Option<i64>);

fn prices_of(c: &Connection, id: i64) -> Prices {
    c.query_row(
        "SELECT market_price_cents, market_offers, market_price_at, price_cents FROM listing WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .unwrap()
}

fn log_messages(c: &Connection) -> Vec<(String, String)> {
    let mut stmt = c
        .prepare("SELECT level, message FROM sync_log ORDER BY id")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

// ---- needed ----

const PRINTINGS: [&str; 8] = [
    SHEOLDRED,
    COUNTERSPELL,
    SOLITUDE,
    FABLE,
    "mtg:mh2:138",
    "mtg:mh2:259",
    "mtg:mh2:157",
    "mtg:neo:356",
];

fn items(c: &Connection) -> Vec<i64> {
    PRINTINGS.iter().map(|p| item(c, p)).collect()
}

#[test]
fn needed_lists_never_read_then_stale() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let stale = Make {
            read_ago: Some(25),
            ..make()
        }
        .on(c, it[0]);
        let never = make().on(c, it[1]);
        Make {
            read_ago: Some(1),
            ..make()
        }
        .on(c, it[2]); // fresh
        let paused = Make {
            status: "paused",
            read_ago: Some(30),
            ..make()
        }
        .on(c, it[3]);
        Make {
            status: "error",
            ..make()
        }
        .on(c, it[4]);
        Make {
            status: "sold",
            ..make()
        }
        .on(c, it[5]);
        Make {
            pending_delete: true,
            ..make()
        }
        .on(c, it[6]);
        Make {
            market: "cm",
            ..make()
        }
        .on(c, it[7]);
        let needed = prices::needed(c, Market::CardTrader)?;
        assert_eq!(needed.market, ledger::sync::types::MarketCode::Ct);
        assert_eq!(ids(&needed), [never, paused, stale]);
        let first = &needed.items[0];
        assert_eq!(
            (
                first.condition.as_str(),
                first.language.as_str(),
                first.foil
            ),
            ("NM", "EN", false)
        );
        assert_eq!(first.item.id, it[1]);
        assert_eq!(first.item.printing_id, COUNTERSPELL);
        assert_eq!(first.item.name, "Counterspell");
        assert_eq!(first.item.set_code, "dmr");

        Ok(())
    })
    .unwrap();
}

#[test]
fn needed_is_capped() {
    let db = setup();
    db.with(|c| {
        let tx = c.transaction()?;
        for _ in 0..PRICES_CAP + 3 {
            let i = item(&tx, SHEOLDRED);
            make().on(&tx, i);
        }
        tx.commit()?;
        assert_eq!(
            prices::needed(c, Market::CardTrader)?.items.len() as i64,
            PRICES_CAP
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn needed_all_takes_every_active_listing_fresh_or_not() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let on_cm = |read_ago, status, pending_delete, i| {
            Make {
                market: "cm",
                status,
                read_ago,
                pending_delete,
                ..make()
            }
            .on(c, i)
        };
        let never = on_cm(None, "to_publish", false, it[0]);
        let fresh = on_cm(Some(1), "published", false, it[1]);
        let paused = on_cm(Some(30), "paused", false, it[2]);
        on_cm(None, "sold", false, it[3]);
        on_cm(None, "published", true, it[4]);
        make().on(c, it[5]); // CardTrader
        let all = prices::needed_all(c, Market::Cardmarket)?;
        assert_eq!(all.market, ledger::sync::types::MarketCode::Cm);
        let mut got = ids(&all);
        got.sort();
        assert_eq!(got, [never, fresh, paused]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn needed_all_is_not_capped() {
    let db = setup();
    db.with(|c| {
        let tx = c.transaction()?;
        for _ in 0..PRICES_CAP + 100 {
            let i = item(&tx, SHEOLDRED);
            Make {
                market: "cm",
                read_ago: Some(1),
                ..make()
            }
            .on(&tx, i);
        }
        tx.commit()?;
        assert_eq!(
            prices::needed_all(c, Market::Cardmarket)?.items.len() as i64,
            PRICES_CAP + 100
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn needed_serializes_as_the_extension_json() {
    let db = setup();
    db.with(|c| {
        let i = item(c, COUNTERSPELL);
        let id = make().on(c, i);
        let v = serde_json::to_value(prices::needed(c, Market::CardTrader)?).unwrap();
        assert_eq!(v["market"], "ct");
        assert_eq!(v["items"][0]["listing_id"], id);
        assert_eq!(v["items"][0]["item"]["cm_expansion_name"], json!(null));
        assert_eq!(v["items"][0]["item"]["collector_number"], "45");
        Ok(())
    })
    .unwrap();
}

// ---- market ids ----

fn set_catalog(c: &Connection, printing: &str, cm: Option<i64>, ct: Option<i64>) {
    c.execute(
        "UPDATE printing SET cm_product_id = ?2, ct_blueprint_id = ?3 WHERE id = ?1",
        params![printing, cm, ct],
    )
    .unwrap();
}

fn link(c: &Connection, printing: &str, cm: Option<i64>, ct: Option<i64>) {
    c.execute(
        "INSERT OR REPLACE INTO market_link(printing_id, cm_product_id, ct_blueprint_id) VALUES (?1, ?2, ?3)",
        params![printing, cm, ct],
    )
    .unwrap();
}

fn item_ids(c: &Connection) -> (Option<i64>, Option<i64>) {
    let n = prices::needed(c, Market::CardTrader).unwrap();
    let i = &n.items[0].item;
    (i.cm_product_id, i.ct_blueprint_id)
}

#[test]
fn catalog_ids_win_over_learned_ones() {
    let db = setup();
    db.with(|c| {
        let i = item(c, COUNTERSPELL);
        make().on(c, i);
        link(c, COUNTERSPELL, Some(1201), Some(77));
        assert_eq!(item_ids(c), (Some(1201), Some(77)));
        set_catalog(c, COUNTERSPELL, Some(42), Some(7));
        assert_eq!(item_ids(c), (Some(42), Some(7)));
        // the catalog dropped its Cardmarket id: the learned one is back
        set_catalog(c, COUNTERSPELL, None, Some(7));
        assert_eq!(item_ids(c), (Some(1201), Some(7)));
        Ok(())
    })
    .unwrap();
}

#[test]
fn catalog_ids_without_a_link() {
    let db = setup();
    db.with(|c| {
        let i = item(c, COUNTERSPELL);
        make().on(c, i);
        assert_eq!(item_ids(c), (None, None));
        set_catalog(c, COUNTERSPELL, Some(42), Some(7));
        assert_eq!(item_ids(c), (Some(42), Some(7)));
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_learned_expansion_name_is_in_the_item() {
    let db = setup();
    db.with(|c| {
        let i = item(c, COUNTERSPELL);
        make().on(c, i);
        c.execute(
            "INSERT INTO expansion_market_link(expansion_code, cm_expansion_name) VALUES ('dmr', 'Dominaria Remastered CM')",
            [],
        )?;
        let n = prices::needed(c, Market::CardTrader)?;
        assert_eq!(n.items[0].item.cm_expansion_name.as_deref(), Some("Dominaria Remastered CM"));
        c.execute("UPDATE expansion_market_link SET cm_expansion_name = ''", [])?;
        let n = prices::needed(c, Market::CardTrader)?;
        assert_eq!(n.items[0].item.cm_expansion_name, None);
        Ok(())
    })
    .unwrap();
}

// ---- record ----

#[test]
fn record_stores_and_prices_a_waiting_listing() {
    let db = setup();
    db.with(|c| {
        let i = item(c, SHEOLDRED);
        let l = Make {
            status: "to_publish",
            price: None,
            ..make()
        }
        .on(c, i);
        let r = prices::record(c, Market::CardTrader, &[row(l, Some("3.10"), 4)], &[])?;
        assert_eq!((r.saved, r.skipped, r.repriced, r.unresolved), (1, 0, 1, 0));
        let (mp, offers, at, price) = prices_of(c, l);
        assert_eq!((mp, offers, price), (Some(310), Some(4), Some(310))); // no rule: the market price
        assert!(at.is_some());
        assert!(!ids(&prices::needed(c, Market::CardTrader)?).contains(&l));
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_row_without_offers_stores_null_offers() {
    let db = setup();
    db.with(|c| {
        let i = item(c, SHEOLDRED);
        let l = Make {
            market: "cm",
            ..make()
        }
        .on(c, i);
        let no_count = PriceRow {
            offers: None,
            ..row(l, Some("2.40"), 0)
        };
        let r = prices::record(c, Market::Cardmarket, &[no_count], &[])?;
        assert_eq!(r.saved, 1);
        let (mp, offers, at, _) = prices_of(c, l);
        assert_eq!((mp, offers), (Some(240), None));
        assert!(at.is_some());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_quiet_post_reprices_nothing() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let priced = make().on(c, it[0]); // priced, no rule: kept
        let r = prices::record(c, Market::CardTrader, &[row(priced, Some("4.00"), 2)], &[])?;
        assert_eq!((r.saved, r.skipped, r.repriced, r.unresolved), (1, 0, 0, 0));
        assert_eq!(prices_of(c, priced).3, Some(500));
        let waiting = Make {
            status: "to_publish",
            price: None,
            ..make()
        }
        .on(c, it[1]); // gets the market price
        let r = prices::record(c, Market::CardTrader, &[row(waiting, Some("4.00"), 2)], &[])?;
        assert_eq!(r.repriced, 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_null_price_keeps_waiting() {
    let db = setup();
    db.with(|c| {
        let i = item(c, SHEOLDRED);
        let l = Make {
            status: "to_publish",
            price: None,
            ..make()
        }
        .on(c, i);
        let r = prices::record(c, Market::CardTrader, &[row(l, None, 0)], &[])?;
        assert_eq!((r.saved, r.skipped, r.repriced, r.unresolved), (1, 0, 0, 0));
        let (mp, _, at, price) = prices_of(c, l);
        assert_eq!((mp, price), (None, None));
        let at = at.expect("read just now");
        assert!(!ids(&prices::needed(c, Market::CardTrader)?).contains(&l));
        let later = chrono::DateTime::parse_from_rfc3339(&at).unwrap().to_utc()
            + Duration::hours(24)
            + Duration::minutes(1);
        assert!(ids(&prices::needed_at(c, Market::CardTrader, later)?).contains(&l));
        Ok(())
    })
    .unwrap();
}

#[test]
fn rows_of_another_market_or_a_gone_listing_are_skipped() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let mine = make().on(c, it[0]);
        let cm = Make {
            market: "cm",
            ..make()
        }
        .on(c, it[1]);
        let r = prices::record(
            c,
            Market::CardTrader,
            &[
                row(mine, Some("2.00"), 1),
                row(cm, Some("2.00"), 1),
                row(9999, Some("2.00"), 1),
            ],
            &[],
        )?;
        assert_eq!((r.saved, r.skipped), (1, 2));
        assert_eq!(prices_of(c, cm).0, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn record_learns_market_ids() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let ct = make().on(c, it[1]);
        let cm = Make {
            market: "cm",
            ..make()
        }
        .on(c, it[2]);
        let mut a = row(ct, Some("2.00"), 1);
        a.ct_blueprint_id = Some(777);
        a.cm_product_id = Some(888);
        prices::record(c, Market::CardTrader, &[a], &[])?;
        let mut b = row(cm, Some("2.00"), 1);
        b.cm_product_id = Some(999);
        prices::record(c, Market::Cardmarket, &[b], &[])?;
        let get = |p: &str| -> (Option<i64>, Option<i64>) {
            c.query_row(
                "SELECT cm_product_id, ct_blueprint_id FROM market_link WHERE printing_id = ?1",
                [p],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(get(COUNTERSPELL), (None, Some(777))); // a CardTrader run learns no Cardmarket id
        assert_eq!(get(SOLITUDE), (Some(999), None));
        Ok(())
    })
    .unwrap();
}

#[test]
fn nothing_is_learned_where_the_catalog_has_an_id_and_a_different_one_is_warned_about() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let ct = make().on(c, it[1]);
        let cm = Make { market: "cm", ..make() }.on(c, it[1]);
        set_catalog(c, COUNTERSPELL, Some(42), Some(7));
        let mut a = row(ct, Some("2.00"), 1);
        a.ct_blueprint_id = Some(7);
        prices::record(c, Market::CardTrader, &[a], &[])?;
        let mut b = row(cm, Some("2.00"), 1);
        b.cm_product_id = Some(42);
        prices::record(c, Market::Cardmarket, &[b], &[])?;
        let links: i64 = c.query_row("SELECT COUNT(*) FROM market_link", [], |r| r.get(0))?;
        assert_eq!(links, 0);
        assert!(log_messages(c).is_empty());
        let mut d = row(ct, Some("2.00"), 1);
        d.ct_blueprint_id = Some(8);
        prices::record(c, Market::CardTrader, &[d], &[])?;
        assert_eq!(
            log_messages(c),
            [(
                "warn".to_owned(),
                "CardTrader: blueprint 8 reported for Counterspell (DMR #45) differs from the catalog's 7: kept the catalog's"
                    .to_owned()
            )]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_learned_id_is_not_overwritten_nor_taken_from_another_printing() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let sol = make().on(c, it[2]);
        let fable = make().on(c, it[3]);
        link(c, SOLITUDE, None, Some(3003));
        let mut a = row(sol, Some("2.00"), 1);
        a.ct_blueprint_id = Some(3004);
        prices::record(c, Market::CardTrader, &[a], &[])?;
        let mut b = row(fable, Some("2.00"), 1);
        b.ct_blueprint_id = Some(3003);
        prices::record(c, Market::CardTrader, &[b], &[])?;
        let msgs: Vec<String> = log_messages(c).into_iter().map(|m| m.1).collect();
        assert_eq!(
            msgs,
            [
                "CardTrader: blueprint 3004 reported for Solitude (MH2 #32) differs from the learned 3003: kept the learned one",
                "CardTrader: blueprint 3003 reported for Fable of the Mirror-Breaker (NEO #141) is already learned for another printing: not learned",
            ]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_blueprint_the_catalog_gives_another_printing_is_learned() {
    // only learned links count as taken: the catalog's ids may be shared
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let fable = make().on(c, it[3]);
        set_catalog(c, SOLITUDE, None, Some(3003));
        let mut a = row(fable, Some("2.00"), 1);
        a.ct_blueprint_id = Some(3003);
        prices::record(c, Market::CardTrader, &[a], &[])?;
        let got: Option<i64> = c.query_row(
            "SELECT ct_blueprint_id FROM market_link WHERE printing_id = ?1",
            [FABLE],
            |r| r.get(0),
        )?;
        assert_eq!(got, Some(3003));
        assert!(log_messages(c).is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn invalid_rows_store_nothing() {
    let db = setup();
    db.with(|c| {
        let i = item(c, SHEOLDRED);
        let l = make().on(c, i);
        for bad in [
            row(l, Some("-1"), 1),
            row(l, Some("1.234"), 1),
            row(l, Some("abc"), 1),
            row(l, Some("1.00"), -1),
        ] {
            assert!(
                prices::record(c, Market::CardTrader, &[row(l, Some("2.00"), 1), bad], &[])
                    .is_err()
            );
        }
        assert_eq!(prices_of(c, l).0, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn prices_arrive_as_decimal_strings_or_numbers() {
    let rows: Vec<PriceRow> = serde_json::from_value(json!([
        {"listing_id": 1, "price": "3.10", "offers": 4},
        {"listing_id": 2, "price": 3.1, "offers": 4},
        {"listing_id": 3, "price": 3, "offers": 1, "cm_product_id": 5},
        {"listing_id": 4, "price": null, "offers": 0},
        {"listing_id": 5, "offers": 0},
    ]))
    .unwrap();
    let prices: Vec<_> = rows.iter().map(|r| r.price.as_deref()).collect();
    assert_eq!(prices, [Some("3.10"), Some("3.1"), Some("3"), None, None]);
    assert_eq!(rows[2].cm_product_id, Some(5));
    assert!(serde_json::from_value::<PriceRow>(
        json!({"listing_id": 1, "price": [1], "offers": 1})
    )
    .is_err());
    assert!(serde_json::from_value::<PriceRow>(json!({"price": "1.00", "offers": 1})).is_err());
}

#[test]
fn a_number_price_is_stored_as_exact_cents() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let a = make().on(c, it[0]);
        let b = make().on(c, it[1]);
        let rows: Vec<PriceRow> = serde_json::from_value(json!([
            {"listing_id": a, "price": 4.35, "offers": 1},
            {"listing_id": b, "price": "0.29", "offers": 1},
        ]))
        .unwrap();
        prices::record(c, Market::CardTrader, &rows, &[])?;
        assert_eq!(prices_of(c, a).0, Some(435));
        assert_eq!(prices_of(c, b).0, Some(29));
        Ok(())
    })
    .unwrap();
}

// ---- repricing without rules ----

#[test]
fn the_market_price_is_rounded_to_the_sellers_step_and_the_market_minimum() {
    let db = setup();
    db.with(|c| {
        let step = |c: &Connection, market: &str, mp: &str| -> Option<i64> {
            let i = item(c, FABLE);
            let l = Make {
                market: if market == "cm" { "cm" } else { "ct" },
                status: "to_publish",
                price: None,
                ..make()
            }
            .on(c, i);
            let m = if market == "cm" {
                Market::Cardmarket
            } else {
                Market::CardTrader
            };
            prices::record(c, m, &[row(l, Some(mp), 1)], &[]).unwrap();
            prices_of(c, l).3
        };
        assert_eq!(step(c, "ct", "3.12"), Some(310)); // default step 0.05, half up
        assert_eq!(step(c, "ct", "3.13"), Some(315));
        assert_eq!(step(c, "cm", "0.02"), Some(5)); // under the minimum: up to a step
        c.execute("UPDATE settings SET price_rounding = '0.10'", [])?;
        assert_eq!(step(c, "ct", "3.15"), Some(320));
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_published_listing_is_pushed_again_when_the_minimum_lifts_it() {
    let db = setup();
    db.with(|c| {
        let i = item(c, SHEOLDRED);
        let l = Make {
            market: "cm",
            price: Some(1),
            ..make()
        }
        .on(c, i);
        let r = prices::record(c, Market::Cardmarket, &[], &[])?;
        assert_eq!(r.repriced, 1);
        let (_, _, _, price) = prices_of(c, l);
        assert_eq!(price, Some(5));
        let status: String = c.query_row("SELECT status FROM listing WHERE id = ?1", [l], |r| {
            r.get(0)
        })?;
        assert_eq!(status, "to_publish");
        Ok(())
    })
    .unwrap();
}

#[test]
fn hold_below_cost_lifts_a_price_to_the_cost() {
    let db = setup();
    db.with(|c| {
        let i = item(c, SHEOLDRED);
        c.execute(
            "UPDATE collection_item SET cost_cents = 800 WHERE id = ?1",
            [i],
        )?;
        let l = make().on(c, i); // price 5.00 under the cost
        assert_eq!(prices::record(c, Market::CardTrader, &[], &[])?.repriced, 0);
        c.execute("UPDATE settings SET hold_below_cost = 1", [])?;
        assert_eq!(prices::record(c, Market::CardTrader, &[], &[])?.repriced, 1);
        assert_eq!(prices_of(c, l).3, Some(800));
        Ok(())
    })
    .unwrap();
}

// ---- issues ----

fn kirk_candidates() -> Vec<Candidate> {
    vec![
        Candidate {
            name: "Kirk, Commanding Officer - Borderless".into(),
            expansion: "Star Trek Collectors".into(),
            number: "355".into(),
            id: Some(419873),
        },
        Candidate {
            name: "Kirk, Commanding Officer".into(),
            expansion: "Star Trek".into(),
            number: "243".into(),
            id: None,
        },
    ]
}

fn issue(listing_id: i64, reason: &str, candidates: Option<Vec<Candidate>>) -> PriceIssue {
    PriceIssue {
        listing_id,
        reason: reason.into(),
        candidates,
    }
}

#[test]
fn unresolved_is_kept_on_the_listing_and_logged() {
    let db = setup();
    db.with(|c| {
        let i = item(c, COUNTERSPELL);
        let l = Make { status: "to_publish", price: None, ..make() }.on(c, i);
        let reason = "no certain CardTrader blueprint (none found)";
        let r = prices::record(c, Market::CardTrader, &[], &[issue(l, reason, Some(kirk_candidates()))])?;
        assert_eq!((r.saved, r.skipped, r.repriced, r.unresolved), (0, 0, 0, 1));
        let (text, cands, at, read): (String, String, Option<String>, Option<String>) = c.query_row(
            "SELECT market_issue, market_issue_candidates, market_issue_at, market_price_at FROM listing WHERE id = ?1",
            [l],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        assert_eq!(text, reason);
        let cands: serde_json::Value = serde_json::from_str(&cands).unwrap();
        assert_eq!(
            cands,
            json!([
                {"name": "Kirk, Commanding Officer - Borderless", "expansion": "Star Trek Collectors", "number": "355", "id": 419873},
                {"name": "Kirk, Commanding Officer", "expansion": "Star Trek", "number": "243", "id": null},
            ])
        );
        assert!(at.is_some());
        assert!(read.is_none()); // still waiting: asked again by the next sync
        assert!(ids(&prices::needed(c, Market::CardTrader)?).contains(&l));
        assert_eq!(
            log_messages(c),
            [(
                "warn".to_owned(),
                "CardTrader: 1 listing without a market price: Counterspell (no certain CardTrader blueprint (none found))"
                    .to_owned()
            )]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_reading_clears_the_issue() {
    let db = setup();
    db.with(|c| {
        let i = item(c, COUNTERSPELL);
        let l = Make { status: "to_publish", price: None, ..make() }.on(c, i);
        prices::record(c, Market::CardTrader, &[], &[issue(l, "x", Some(kirk_candidates()))])?;
        prices::record(c, Market::CardTrader, &[row(l, Some("2.00"), 3)], &[])?;
        let got: (String, String, Option<String>) = c.query_row(
            "SELECT market_issue, market_issue_candidates, market_issue_at FROM listing WHERE id = ?1",
            [l],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(got, (String::new(), "[]".to_owned(), None));
        Ok(())
    })
    .unwrap();
}

#[test]
fn candidates_are_capped_and_other_markets_listings_skipped() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let ct = Make {
            status: "to_publish",
            price: None,
            ..make()
        }
        .on(c, it[0]);
        let cm = Make {
            market: "cm",
            status: "to_publish",
            price: None,
            ..make()
        }
        .on(c, it[1]);
        let many: Vec<Candidate> = (0..9)
            .map(|i| Candidate {
                name: format!("Card {i}"),
                expansion: "X".into(),
                number: i.to_string(),
                id: Some(i),
            })
            .collect();
        let r = prices::record(
            c,
            Market::CardTrader,
            &[],
            &[
                issue(ct, "several: A, B", Some(many)),
                issue(cm, "nope", None),
            ],
        )?;
        assert_eq!(r.unresolved, 1);
        let n: i64 = c.query_row(
            "SELECT json_array_length(market_issue_candidates) FROM listing WHERE id = ?1",
            [ct],
            |r| r.get(0),
        )?;
        assert_eq!(n as usize, prices::ISSUE_CANDIDATES);
        let cm_issue: String = c.query_row(
            "SELECT market_issue FROM listing WHERE id = ?1",
            [cm],
            |r| r.get(0),
        )?;
        assert_eq!(cm_issue, "");
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_blank_reason_and_a_long_one_are_normalized_and_the_log_line_is_cut() {
    let db = setup();
    db.with(|c| {
        let it = items(c);
        let a = make().on(c, it[0]);
        let b = make().on(c, it[1]);
        let long = "y".repeat(400);
        prices::record(
            c,
            Market::CardTrader,
            &[],
            &[issue(a, "", None), issue(b, &long, None)],
        )?;
        let reasons: Vec<String> = [a, b]
            .iter()
            .map(|id| {
                c.query_row(
                    "SELECT market_issue FROM listing WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .unwrap()
            })
            .collect();
        assert_eq!(reasons[0], "unknown reason");
        assert_eq!(reasons[1].chars().count(), 300);
        let log = log_messages(c);
        assert_eq!(log.len(), 1);
        assert!(log[0]
            .1
            .starts_with("CardTrader: 2 listings without a market price: "));
        assert_eq!(log[0].1.chars().count(), 300);
        assert!(log[0].1.ends_with('…'));
        Ok(())
    })
    .unwrap();
}

#[test]
fn no_unresolved_logs_nothing() {
    let db = setup();
    db.with(|c| {
        let i = item(c, SHEOLDRED);
        let l = make().on(c, i);
        prices::record(c, Market::CardTrader, &[row(l, Some("2.00"), 3)], &[])?;
        assert!(log_messages(c).is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn issues_deserialize_with_their_optional_fields() {
    let issues: Vec<PriceIssue> = serde_json::from_value(json!([
        {"listing_id": 1, "reason": "x", "candidates": [{"name": "A"}, {"name": "B", "expansion": "E", "number": "1", "id": 3}]},
        {"listing_id": 2, "reason": "y"},
    ]))
    .unwrap();
    assert_eq!(issues[0].candidates.as_ref().unwrap()[0].id, None);
    assert_eq!(issues[0].candidates.as_ref().unwrap()[1].id, Some(3));
    assert!(issues[1].candidates.is_none());
    assert!(serde_json::from_value::<PriceIssue>(json!({"reason": "x"})).is_err());
    assert!(serde_json::from_value::<PriceIssue>(json!({"listing_id": 1})).is_err());
    assert!(serde_json::from_value::<Candidate>(json!({"expansion": "no name"})).is_err());
}
