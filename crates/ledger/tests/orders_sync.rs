mod common;

use chrono::{Duration, SecondsFormat, Utc};
use ledger::domain::Market;
use ledger::orders::shipments::{
    add_working_days, carrier_for, due, due_by, expected_by, record_shipment,
};
use ledger::orders::{fees_wanted, save_order, OrderFields, OrderLine, FEES_CAP};
use ledger::sync::plan::plan;
use ledger::sync::report::apply;
use ledger::sync::types::{PlanAction, Report};
use ledger::Db;
use rusqlite::{params, Connection};
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const RAGAVAN: &str = "mtg:mh2:138";

fn setup() -> Db {
    let db = Db::open_in_memory().unwrap();
    common::seed(&db);
    db
}

fn date(y: i32, m: u32, d: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

/// A copy with `quantity` copies, and a listing of `quantity` copies on `market`.
fn listed(
    c: &Connection,
    printing: &str,
    market: &str,
    market_id: &str,
    status: &str,
    quantity: i64,
    item_quantity: i64,
) -> (i64, i64) {
    c.execute(
        "INSERT INTO collection_item(printing_id, quantity, created_at, updated_at) VALUES (?1, ?2, 't', 't')",
        params![printing, item_quantity],
    )
    .unwrap();
    let item = c.last_insert_rowid();
    (
        item,
        listing_on(c, item, market, market_id, status, quantity),
    )
}

fn listing_on(
    c: &Connection,
    item: i64,
    market: &str,
    market_id: &str,
    status: &str,
    quantity: i64,
) -> i64 {
    c.execute(
        "INSERT INTO listing(item_id, market, market_listing_id, status, quantity, price_cents, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 500, 't')",
        params![item, market, market_id, status, quantity],
    )
    .unwrap();
    c.last_insert_rowid()
}

/// (quantity, status, pending_delete, sold_at set) of a listing.
fn listing_state(c: &Connection, id: i64) -> (i64, String, bool, bool) {
    c.query_row(
        "SELECT quantity, status, pending_delete, sold_at IS NOT NULL FROM listing WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .unwrap()
}

fn item_quantity(c: &Connection, id: i64) -> i64 {
    c.query_row(
        "SELECT quantity FROM collection_item WHERE id = ?1",
        [id],
        |r| r.get(0),
    )
    .unwrap()
}

fn now_minus(days: i64) -> String {
    (Utc::now() - Duration::days(days)).to_rfc3339_opts(SecondsFormat::Micros, false)
}

fn line(listing: &str, name: &str, quantity: i64, n: i64) -> OrderLine {
    OrderLine {
        market_item_id: format!("L{n}"),
        market_listing_id: listing.into(),
        name: name.into(),
        expansion: "MH2".into(),
        quantity: Some(quantity),
        price_cents: Some(500),
        condition: "NM".into(),
        language: "EN".into(),
        foil: false,
    }
}

/// CardTrader's `ct_order` of the Django tests: lines are (market listing id, name, quantity).
fn ct_order(
    c: &Connection,
    id: i64,
    state: &str,
    lines: &[(&str, &str, i64)],
    ct0: bool,
) -> (i64, bool) {
    let fields = OrderFields {
        code: format!("code{id}"),
        state: state.into(),
        via_cardtrader_zero: Some(ct0),
        buyer_username: "buyer1".into(),
        buyer_email: Some("b@example.com".into()),
        paid_at: Some(now_minus(0)),
        packing_number: Some(4),
        total_cents: Some(1234),
        currency: "EUR".into(),
        ship_name: "Ada".into(),
        shipping_method: "Letter".into(),
        size: lines.iter().map(|l| l.2).sum(),
        ..OrderFields::default()
    };
    let lines: Vec<OrderLine> = lines
        .iter()
        .enumerate()
        .map(|(n, (l, name, q))| line(l, name, *q, id * 10 + n as i64))
        .collect();
    save_order(c, Market::CardTrader, &id.to_string(), &fields, &lines).unwrap()
}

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

fn order_json(state: &str, listing: &str, quantity: i64) -> Value {
    json!({
        "market_order_id": "1001", "state": state, "buyer_username": "bob", "buyer_name": "Bob Rossi",
        "ship_name": "Bob Rossi", "ship_street": "", "ship_zip": "", "ship_city": "Roma", "ship_province": "",
        "ship_country": "", "ship_country_code": "IT", "ship_note": "", "shipping_method": "Letter",
        "tracked": false, "tracking_code": "", "paid_at": now_minus(1), "sent_at": null,
        "items_total": "10.00", "shipping_cost": "1.50", "market_fee": "0.50", "total": "11.50", "net": null,
        "currency": "EUR",
        "items": [{"market_item_id": "L1", "market_listing_id": listing, "name": "Sheoldred, the Apocalypse",
                   "expansion": "DMU", "condition": "LP", "language": "IT", "foil": false, "quantity": quantity,
                   "price": "10.00"}]
    })
}

fn run_orders(c: &Connection, market: &str, orders: Value) -> ledger::sync::types::ReportResponse {
    apply(c, &report(market, json!({ "orders": orders }))).unwrap()
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

// ---- stock ----

#[test]
fn order_decrements_stock_once() {
    let db = setup();
    db.with(|c| {
        let (item, listing) = listed(c, SHEOLDRED, "ct", "55", "published", 2, 2);
        let lines = [("55", "Sheoldred", 1)];
        ct_order(c, 1, "paid", &lines, false);
        ct_order(c, 1, "paid", &lines, false); // idempotent
        assert_eq!(listing_state(c, listing).0, 1);
        assert_eq!(item_quantity(c, item), 1);
        let (linked, total, ship): (i64, i64, String) = c.query_row(
            "SELECT (SELECT listing_id FROM order_item WHERE order_id = o.id), total_cents, ship_name \
             FROM \"order\" o WHERE market_order_id = '1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!((linked, total, ship.as_str()), (listing, 1234, "Ada"));
        assert_eq!(count(c, "SELECT COUNT(*) FROM order_item"), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn sold_out_listing_becomes_sold() {
    let db = setup();
    db.with(|c| {
        let (_, listing) = listed(c, RAGAVAN, "ct", "777", "published", 1, 1);
        ct_order(c, 2, "paid", &[("777", "Ragavan", 1)], false);
        let (quantity, status, _, sold_at) = listing_state(c, listing);
        assert_eq!((quantity, status.as_str(), sold_at), (0, "sold", true));
        Ok(())
    })
    .unwrap();
}

#[test]
fn ct_zero_rules() {
    let db = setup();
    db.with(|c| {
        let (item, _) = listed(c, RAGAVAN, "ct", "777", "published", 1, 1);
        // hub_pending decrements; the weekly merged order (paid, via CT0) does not
        ct_order(c, 3, "hub_pending", &[("777", "Ragavan", 1)], true);
        ct_order(c, 4, "paid", &[("777", "Ragavan", 1)], true);
        assert_eq!(item_quantity(c, item), 0);
        let applied = |id: &str| -> bool {
            c.query_row(
                "SELECT stock_applied FROM \"order\" WHERE market_order_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(applied("3"));
        assert!(!applied("4"));
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_paid_ct_zero_order_is_applied_when_it_is_merged() {
    let db = setup();
    db.with(|c| {
        let (item, _) = listed(c, RAGAVAN, "ct", "777", "published", 2, 2);
        ct_order(c, 5, "paid", &[("777", "Ragavan", 1)], true);
        assert_eq!(item_quantity(c, item), 2);
        ct_order(c, 5, "closed", &[("777", "Ragavan", 1)], true);
        assert_eq!(item_quantity(c, item), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn orders_decrement_stock_once_and_share_it() {
    let db = setup();
    db.with(|c| {
        let (item, ct) = listed(c, SHEOLDRED, "ct", "77", "published", 2, 2);
        let cm = listing_on(c, item, "cm", "C1", "published", 2);
        let r = run_orders(c, "cm", json!([order_json("paid", "C1", 1)]));
        assert_eq!(r.orders_new, 1);
        let r = run_orders(c, "cm", json!([order_json("sent", "C1", 1)])); // updated, not re-applied
        assert_eq!(r.orders_new, 0);
        let (state, name, net, size, linked): (String, String, i64, i64, i64) = c.query_row(
            "SELECT state, buyer_name, net_cents, size, (SELECT listing_id FROM order_item WHERE order_id = o.id) \
             FROM \"order\" o WHERE market = 'cm' AND market_order_id = '1001'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        assert_eq!((state.as_str(), name.as_str(), net, size, linked), ("sent", "Bob Rossi", 1100, 1, cm));
        assert_eq!(listing_state(c, cm).0, 1);
        assert_eq!(item_quantity(c, item), 1);
        // shared stock: CardTrader's listing is capped to the copy left and queued for the next sync
        let (quantity, status, _, _) = listing_state(c, ct);
        assert_eq!((quantity, status.as_str()), (1, "to_publish"));
        let p = plan(c, Market::CardTrader)?;
        let change = p.changes.iter().find(|ch| ch.listing_id == ct).unwrap();
        assert_eq!(change.action, PlanAction::Update);
        Ok(())
    })
    .unwrap();
}

#[test]
fn last_copy_sold_removes_other_markets_listing() {
    let db = setup();
    db.with(|c| {
        let (item, ct) = listed(c, RAGAVAN, "ct", "88", "published", 1, 1);
        let cm = listing_on(c, item, "cm", "C1", "published", 1);
        let mut order = order_json("paid", "C1", 1);
        order["items"][0]["name"] = json!("Ragavan");
        run_orders(c, "cm", json!([order]));
        assert!(listing_state(c, ct).2); // pending delete
        let p = plan(c, Market::CardTrader)?;
        let change = p.changes.iter().find(|ch| ch.listing_id == ct).unwrap();
        assert_eq!(change.action, PlanAction::Delete);
        assert_eq!(listing_state(c, cm).1, "sold");
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_last_copy_sold_deletes_a_listing_not_yet_on_its_market() {
    let db = setup();
    db.with(|c| {
        let (item, ct) = listed(c, RAGAVAN, "ct", "", "to_publish", 1, 1);
        listing_on(c, item, "cm", "C1", "published", 1);
        run_orders(c, "cm", json!([order_json("paid", "C1", 1)]));
        let gone: bool = c.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM listing WHERE id = ?1)",
            [ct],
            |r| r.get(0),
        )?;
        assert!(gone);
        Ok(())
    })
    .unwrap();
}

#[test]
fn same_order_in_three_syncs_decrements_once() {
    let db = setup();
    db.with(|c| {
        let (item, listing) = listed(c, SHEOLDRED, "cm", "C1", "published", 3, 3);
        let first = run_orders(c, "cm", json!([order_json("paid", "C1", 1)]));
        let mut sent = order_json("sent", "C1", 1);
        sent["sent_at"] = json!(now_minus(0));
        sent["tracking_code"] = json!("JD1");
        let second = run_orders(c, "cm", json!([sent.clone()]));
        sent["state"] = json!("arrived");
        let third = run_orders(c, "cm", json!([sent]));
        assert_eq!(
            (first.orders_new, second.orders_new, third.orders_new),
            (1, 0, 0)
        );
        assert_eq!(count(c, "SELECT COUNT(*) FROM \"order\""), 1);
        assert_eq!(count(c, "SELECT COUNT(*) FROM order_item"), 1);
        assert_eq!(listing_state(c, listing).0, 2);
        assert_eq!(item_quantity(c, item), 2);
        // one shipment, delivered the first time the order is seen arrived
        assert_eq!(count(c, "SELECT COUNT(*) FROM shipment"), 1);
        let (tracking, delivered): (String, bool) = c.query_row(
            "SELECT tracking_code, delivered_at IS NOT NULL FROM shipment",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!((tracking.as_str(), delivered), ("JD1", true));
        Ok(())
    })
    .unwrap();
}

#[test]
fn selling_more_than_owned_stops_at_zero() {
    let db = setup();
    db.with(|c| {
        let (item, listing) = listed(c, SHEOLDRED, "cm", "C1", "published", 1, 2);
        let other = listing_on(c, item, "ct", "77", "published", 2);
        let r = run_orders(c, "cm", json!([order_json("paid", "C1", 5)]));
        assert_eq!(r.orders_new, 1);
        assert_eq!(item_quantity(c, item), 0);
        let (quantity, status, _, _) = listing_state(c, listing);
        assert_eq!((quantity, status.as_str()), (0, "sold"));
        assert!(listing_state(c, other).2); // the other market's listing is removed
                                            // the order is saved with what the market said
        let q: i64 = c.query_row("SELECT quantity FROM order_item", [], |r| r.get(0))?;
        assert_eq!(q, 5);
        // a second order of a sold-out copy never goes negative
        let mut again = order_json("paid", "C1", 1);
        again["market_order_id"] = json!("1002");
        again["items"][0]["market_item_id"] = json!("L2");
        run_orders(c, "cm", json!([again]));
        assert_eq!(item_quantity(c, item), 0);
        assert_eq!(listing_state(c, listing).0, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn two_lines_of_one_listing_both_count() {
    let db = setup();
    db.with(|c| {
        let (item, listing) = listed(c, SHEOLDRED, "cm", "C1", "published", 5, 5);
        let mut order = order_json("paid", "C1", 2);
        let mut second = order["items"][0].clone();
        second["market_item_id"] = json!("L2");
        order["items"].as_array_mut().unwrap().push(second);
        run_orders(c, "cm", json!([order]));
        assert_eq!(listing_state(c, listing).0, 1);
        assert_eq!(item_quantity(c, item), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn order_of_a_deleted_item_is_saved_without_item() {
    let db = setup();
    db.with(|c| {
        let (item, listing) = listed(c, SHEOLDRED, "cm", "C1", "published", 1, 1);
        c.execute("DELETE FROM collection_item WHERE id = ?1", [item])?;
        assert_eq!(count(c, "SELECT COUNT(*) FROM listing"), 0);
        let _ = listing;
        let r = run_orders(c, "cm", json!([order_json("paid", "C1", 1)]));
        assert_eq!(r.orders_new, 1);
        let (listing_id, market_listing, name): (Option<i64>, String, String) = c.query_row(
            "SELECT listing_id, market_listing_id, name FROM order_item",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(listing_id, None);
        assert_eq!(market_listing, "C1");
        assert_eq!(name, "Sheoldred, the Apocalypse");
        let applied: bool = c.query_row("SELECT stock_applied FROM \"order\"", [], |r| r.get(0))?;
        assert!(applied); // nothing to take out, done all the same
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_line_ties_to_the_listing_of_its_own_market() {
    let db = setup();
    db.with(|c| {
        let (item, ct) = listed(c, SHEOLDRED, "ct", "C1", "published", 2, 2);
        run_orders(c, "cm", json!([order_json("paid", "C1", 1)]));
        let linked: Option<i64> =
            c.query_row("SELECT listing_id FROM order_item", [], |r| r.get(0))?;
        assert_eq!(linked, None);
        assert_eq!((listing_state(c, ct).0, item_quantity(c, item)), (2, 2));
        Ok(())
    })
    .unwrap();
}

#[test]
fn canceled_after_paid_does_not_restore_stock() {
    let db = setup();
    db.with(|c| {
        let (item, _) = listed(c, SHEOLDRED, "cm", "C1", "published", 2, 2);
        run_orders(c, "cm", json!([order_json("paid", "C1", 1)]));
        run_orders(c, "cm", json!([order_json("canceled", "C1", 1)]));
        assert_eq!(item_quantity(c, item), 1);
        let state: String = c.query_row("SELECT state FROM \"order\"", [], |r| r.get(0))?;
        assert_eq!(state, "canceled");
        // a canceled order never seen paid takes nothing
        let mut other = order_json("canceled", "C1", 1);
        other["market_order_id"] = json!("2002");
        run_orders(c, "cm", json!([other]));
        assert_eq!(item_quantity(c, item), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn orders_fill_the_columns() {
    let db = setup();
    db.with(|c| {
        let r = run_orders(c, "cm", json!([order_json("paid", "C1", 1)]));
        assert_eq!(r.orders_new, 1);
        let (code, items, ship, fee, total, net, created, paid, raw, updated): (
            String,
            i64,
            i64,
            i64,
            i64,
            i64,
            String,
            String,
            String,
            String,
        ) = c.query_row(
            "SELECT code, items_total_cents, shipping_cost_cents, market_fee_cents, total_cents, net_cents, \
             created_at, paid_at, raw, updated_at FROM \"order\"",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            },
        )?;
        assert_eq!((code.as_str(), items, ship, fee, total, net), ("1001", 1000, 150, 50, 1150, 1100));
        assert_eq!(created, paid);
        assert!(!updated.is_empty());
        let raw: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(raw["market_order_id"], "1001");
        Ok(())
    })
    .unwrap();
}

#[test]
fn orders_synced_at_is_set_when_orders_are_read() {
    let db = setup();
    db.with(|c| {
        apply(c, &report("cm", json!({}))).unwrap();
        let at = |c: &Connection| -> Option<String> {
            c.query_row(
                "SELECT orders_synced_at FROM market_connection WHERE market = 'cm'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(at(c).is_none());
        run_orders(c, "cm", json!([]));
        assert!(at(c).is_some());
        let ct: Option<String> = c
            .query_row(
                "SELECT orders_synced_at FROM market_connection WHERE market = 'ct'",
                [],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        assert!(ct.is_none());
        Ok(())
    })
    .unwrap();
}

#[test]
fn an_invalid_order_is_skipped_with_a_warning_and_the_rest_is_saved() {
    let db = setup();
    db.with(|c| {
        listed(c, SHEOLDRED, "cm", "C1", "published", 3, 3);
        let mut bad_money = order_json("paid", "C1", 1);
        bad_money["market_order_id"] = json!("B1");
        bad_money["total"] = json!("1.505");
        let mut bad_quantity = order_json("paid", "C1", 1);
        bad_quantity["market_order_id"] = json!("B2");
        bad_quantity["items"][0]["quantity"] = json!(0);
        let mut bad_date = order_json("paid", "C1", 1);
        bad_date["market_order_id"] = json!("B3");
        bad_date["paid_at"] = json!("yesterday");
        let good = order_json("paid", "C1", 1);
        let r = apply(
            c,
            &report(
                "cm",
                json!({"orders": [bad_money, bad_quantity, bad_date, good],
                       "results": [], "fees": [{"market_order_id": "1001", "market_fee": "0.23"}]}),
            ),
        )
        .unwrap();
        assert_eq!(r.orders_new, 1);
        let ids: Vec<String> = c
            .prepare("SELECT market_order_id FROM \"order\"")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        assert_eq!(ids, ["1001"]);
        let warnings: Vec<String> = c
            .prepare("SELECT message FROM sync_log WHERE level = 'warn' ORDER BY id")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        for (w, id) in warnings.iter().zip(["B1", "B2", "B3"]) {
            assert!(w.contains(&format!("order {id} skipped")), "{warnings:?}");
        }
        let fee: i64 = c.query_row("SELECT market_fee_cents FROM \"order\"", [], |r| r.get(0))?;
        assert_eq!(fee, 23);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_report_with_an_error_still_saves_the_orders_read() {
    let db = setup();
    db.with(|c| {
        apply(
            c,
            &report(
                "cm",
                json!({"orders": [order_json("paid", "C1", 1)], "error": "stopped"}),
            ),
        )
        .unwrap();
        assert_eq!(count(c, "SELECT COUNT(*) FROM \"order\""), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_line_without_market_item_id_gets_a_position_id_and_a_zero_quantity_is_one() {
    let db = setup();
    db.with(|c| {
        let mut l1 = line("", "A", 1, 1);
        l1.market_item_id = String::new();
        let mut l2 = line("", "B", 1, 2);
        l2.market_item_id = String::new();
        l2.quantity = Some(0);
        save_order(
            c,
            Market::Cardmarket,
            "X",
            &OrderFields::default(),
            &[l1, l2],
        )
        .unwrap();
        let rows: Vec<(String, i64)> = c
            .prepare("SELECT market_item_id, quantity FROM order_item ORDER BY id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        assert_eq!(rows, [("line-1".to_owned(), 1), ("line-2".to_owned(), 1)]);
        Ok(())
    })
    .unwrap();
}

// ---- fees ----

fn make_order(
    c: &Connection,
    id: &str,
    market: Market,
    state: &str,
    days_ago: i64,
    fee: Option<i64>,
    total: Option<i64>,
) {
    let fields = OrderFields {
        state: state.into(),
        paid_at: Some(now_minus(days_ago)),
        total_cents: total,
        market_fee_cents: fee,
        ..OrderFields::default()
    };
    save_order(c, market, id, &fields, &[]).unwrap();
}

fn fee_net(c: &Connection, id: &str) -> (Option<i64>, Option<i64>) {
    c.query_row(
        "SELECT market_fee_cents, net_cents FROM \"order\" WHERE market_order_id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

#[test]
fn plan_lists_shipped_cm_orders_without_fee() {
    let db = setup();
    db.with(|c| {
        make_order(c, "A", Market::Cardmarket, "sent", 1, None, Some(863));
        make_order(c, "B", Market::Cardmarket, "sent", 1, Some(10), Some(863));
        make_order(c, "C", Market::Cardmarket, "paid", 1, None, Some(863));
        make_order(c, "D", Market::CardTrader, "sent", 1, None, Some(863));
        let wanted = |c: &Connection, m| plan(c, m).unwrap().fees_wanted.unwrap();
        assert_eq!(wanted(c, Market::Cardmarket), ["A"]);
        assert!(wanted(c, Market::CardTrader).is_empty());
        for n in 0..25 {
            make_order(
                c,
                &format!("N{n}"),
                Market::Cardmarket,
                "sent",
                30 - n,
                None,
                Some(863),
            );
        }
        let w = wanted(c, Market::Cardmarket);
        assert_eq!(w.len(), FEES_CAP);
        assert_eq!(&w[..2], ["A", "N24"]); // newest paid first
        Ok(())
    })
    .unwrap();
}

#[test]
fn plan_gives_up_on_old_orders() {
    let db = setup();
    db.with(|c| {
        make_order(c, "old", Market::Cardmarket, "sent", 61, None, None);
        make_order(c, "recent", Market::Cardmarket, "sent", 59, None, None);
        assert_eq!(fees_wanted(c, Market::Cardmarket)?, ["recent"]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn fees_are_saved_and_not_asked_again() {
    let db = setup();
    db.with(|c| {
        make_order(
            c,
            "1319340364",
            Market::Cardmarket,
            "sent",
            1,
            None,
            Some(863),
        );
        make_order(c, "9", Market::CardTrader, "sent", 1, None, Some(863));
        let r = apply(
            c,
            &report(
                "cm",
                json!({"fees": [{"market_order_id": "1319340364", "market_fee": "0.23"},
                                {"market_order_id": "404", "market_fee": "1.00"},
                                {"market_order_id": "9", "market_fee": "1.00"}]}),
            ),
        )
        .unwrap();
        assert_eq!(r.orders_new, 0);
        assert_eq!(fee_net(c, "1319340364"), (Some(23), Some(840)));
        assert_eq!(fee_net(c, "9"), (None, None)); // the other market's
        assert!(fees_wanted(c, Market::Cardmarket)?.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn fee_without_total_leaves_net_unknown() {
    let db = setup();
    db.with(|c| {
        make_order(c, "1", Market::Cardmarket, "sent", 1, None, None);
        apply(
            c,
            &report(
                "cm",
                json!({"fees": [{"market_order_id": "1", "market_fee": "0.23"}]}),
            ),
        )
        .unwrap();
        assert_eq!(fee_net(c, "1"), (Some(23), None));
        Ok(())
    })
    .unwrap();
}

#[test]
fn reread_order_keeps_learned_fee() {
    let db = setup();
    db.with(|c| {
        make_order(c, "1", Market::Cardmarket, "sent", 1, None, Some(863));
        apply(
            c,
            &report(
                "cm",
                json!({"fees": [{"market_order_id": "1", "market_fee": "0.23"}]}),
            ),
        )
        .unwrap();
        let mut order = order_json("sent", "C1", 1);
        order["market_order_id"] = json!("1");
        order["total"] = json!("8.63");
        order["market_fee"] = Value::Null;
        order["net"] = Value::Null;
        run_orders(c, "cm", json!([order]));
        assert_eq!(fee_net(c, "1"), (Some(23), Some(840)));
        Ok(())
    })
    .unwrap();
}

// ---- shipments ----

fn shipment(
    c: &Connection,
    order: &str,
) -> (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    c.query_row(
        "SELECT carrier, tracking_code, shipped_at, expected_by, delivered_at FROM shipment \
         WHERE order_id = (SELECT id FROM \"order\" WHERE market_order_id = ?1)",
        [order],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
    .unwrap()
}

#[test]
fn record_shipment_fills_blanks_and_keeps_edits() {
    let db = setup();
    db.with(|c| {
        let mut fields = OrderFields {
            shipping_method: "DHL Parcel".into(),
            tracked: true,
            ..OrderFields::default()
        };
        let (id, _) = save_order(c, Market::CardTrader, "S1", &fields, &[]).unwrap();
        assert_eq!(record_shipment(c, id)?, None); // not shipped yet
        fields.state = "sent".into();
        fields.sent_at = Some("2026-11-17T10:00:00.000000+00:00".into());
        fields.tracking_code = "JD1".into();
        save_order(c, Market::CardTrader, "S1", &fields, &[]).unwrap();
        let (carrier, tracking, shipped, expected, delivered) = shipment(c, "S1");
        assert_eq!(
            (
                carrier.as_str(),
                tracking.as_str(),
                shipped.as_deref(),
                expected.as_deref(),
                delivered
            ),
            (
                "DHL",
                "JD1",
                Some("2026-11-17T10:00:00.000000+00:00"),
                Some("2026-11-22"),
                None
            )
        );
        c.execute("UPDATE shipment SET carrier = 'UPS'", [])?;
        fields.state = "arrived".into();
        save_order(c, Market::CardTrader, "S1", &fields, &[]).unwrap();
        let (carrier, _, _, _, delivered) = shipment(c, "S1");
        assert_eq!(carrier, "UPS"); // the edit stays
        assert!(delivered.is_some());
        assert_eq!(count(c, "SELECT COUNT(*) FROM shipment"), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_returned_shipment_is_not_delivered_by_a_later_sync() {
    let db = setup();
    db.with(|c| {
        let fields = OrderFields {
            state: "sent".into(),
            ..OrderFields::default()
        };
        save_order(c, Market::CardTrader, "R1", &fields, &[]).unwrap();
        c.execute(
            "UPDATE shipment SET returned_at = '2026-11-20T00:00:00+00:00'",
            [],
        )?;
        let fields = OrderFields {
            state: "arrived".into(),
            ..OrderFields::default()
        };
        save_order(c, Market::CardTrader, "R1", &fields, &[]).unwrap();
        assert!(shipment(c, "R1").4.is_none());
        Ok(())
    })
    .unwrap();
}

#[test]
fn an_order_reported_already_sent_gets_a_shipment() {
    let db = setup();
    db.with(|c| {
        let fields = OrderFields {
            code: "X1".into(),
            state: "sent".into(),
            sent_at: Some("2026-11-16T10:00:00+00:00".into()),
            shipping_method: "Lettre suivie".into(),
            ..OrderFields::default()
        };
        save_order(c, Market::Cardmarket, "X1", &fields, &[]).unwrap();
        let (carrier, _, shipped, expected, _) = shipment(c, "X1");
        assert_eq!(carrier, "La Poste");
        assert_eq!(shipped.as_deref(), Some("2026-11-16T10:00:00+00:00"));
        assert_eq!(expected.as_deref(), Some("2026-11-26")); // untracked: 10 days
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_shipped_order_without_sent_at_is_shipped_now() {
    let db = setup();
    db.with(|c| {
        let fields = OrderFields {
            state: "sent".into(),
            ..OrderFields::default()
        };
        save_order(c, Market::Cardmarket, "X2", &fields, &[]).unwrap();
        assert!(shipment(c, "X2").2.is_some());
        Ok(())
    })
    .unwrap();
}

#[test]
fn working_days_and_due() {
    let friday = date(2026, 11, 13);
    assert_eq!(add_working_days(friday, 1), date(2026, 11, 16));
    let at = |d: u32| format!("2026-11-{d:02}T10:00:00+00:00");
    assert_eq!(due_by(Some(&at(13)), None), Some(date(2026, 11, 17))); // default 2 working days
    assert_eq!(due_by(Some(&at(13)), Some(4)), Some(date(2026, 11, 19)));
    assert_eq!(due_by(None, Some(2)), None);
    // late evening UTC is already the next day in Rome
    assert_eq!(
        due_by(Some("2026-11-15T23:30:00+00:00"), Some(0)),
        Some(date(2026, 11, 16))
    );
    let today = date(2026, 11, 18);
    let states: Vec<_> = [
        Some(date(2026, 11, 17)),
        Some(today),
        Some(date(2026, 11, 19)),
        None,
    ]
    .into_iter()
    .map(|d| due(d, today))
    .collect();
    assert_eq!(states, [Some("overdue"), Some("today"), Some("ok"), None]);
}

#[test]
fn expected_by_and_carrier() {
    let at = Some("2026-11-10T10:00:00+00:00");
    assert_eq!(expected_by(at, None, true), Some(date(2026, 11, 15)));
    assert_eq!(expected_by(at, None, false), Some(date(2026, 11, 20)));
    assert_eq!(expected_by(at, Some(3), false), Some(date(2026, 11, 13)));
    assert_eq!(expected_by(None, None, true), None);
    assert_eq!(carrier_for("DHL Express"), "DHL");
    assert_eq!(carrier_for("Raccomandata 1"), "Poste Italiane");
    assert_eq!(carrier_for("Priority Letter"), "");
    assert_eq!(carrier_for("Groups shipping"), ""); // whole words only
    assert_eq!(carrier_for("Royal Mail Tracked"), "Royal Mail");
    assert_eq!(carrier_for(""), "");
}
