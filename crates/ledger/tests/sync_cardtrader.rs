//! The CardTrader run, its pure parts, the shared matching helpers and the prices phase (CardTrader and shared cases).
//! Ported from the extension's `cardtrader.test.ts`, `cardtrader-lookup.test.ts`, `match.test.ts` and `prices.test.ts`;
//! the agents' answers are JSON, as the agent sends them.

mod common;

use std::collections::{HashMap, HashSet};

use common::sync_plan::{change, item};
use ledger::sync::cardtrader::format::{CtBlueprint, CtEditBase, CtStockRow, INVENTORY_REREADS};
use ledger::sync::cardtrader::lookup::*;
use ledger::sync::cardtrader::plan::*;
use ledger::sync::cardtrader::{self, resolve_blueprints, CtBlueprintLookup, NOT_LOGGED_IN};
use ledger::sync::fake::{fail, ok, FakeAgent};
use ledger::sync::matching::*;
use ledger::sync::prices_phase::{read_prices, seller_name};
use ledger::sync::types::*;
use serde_json::{json, Value};

const BLUEPRINTS: &str =
    include_str!("../../../market-agents/test/fixtures/cardtrader/manasearch-blueprints.json");

fn blueprints() -> Vec<CtBlueprint> {
    serde_json::from_str(BLUEPRINTS).unwrap()
}

fn blueprints_answer() -> Value {
    json!({"rows": blueprints(), "singles": [73]})
}

fn row(id: &str, f: impl FnOnce(&mut CtStockRow)) -> CtStockRow {
    let mut r = CtStockRow {
        row: StockRow {
            market_listing_id: id.into(),
            ct_blueprint_id: Some(9001),
            cm_product_id: Some(576041),
            name: "Ragavan, Nimble Pilferer".into(),
            set_code: "MH2".into(),
            collector_number: "138".into(),
            condition: "NM".into(),
            language: "EN".into(),
            foil: false,
            quantity: Some(1),
            price: Some("10.00".into()),
        },
        tag: String::new(),
        edit: None,
    };
    f(&mut r);
    r
}

fn plain(id: &str) -> CtStockRow {
    row(id, |_| {})
}

fn ids(set: HashSet<i64>) -> Vec<i64> {
    let mut v: Vec<i64> = set.into_iter().collect();
    v.sort();
    v
}

// ---- splitPlan --------------------------------------------------------------------------------------------------

#[test]
fn split_plan_groups_creates_by_game_refuses_variants_and_skips_never_published_deletes() {
    let by_cm = change(|_| {});
    let by_set = change(|c| {
        c.item.cm_product_id = None;
        c.item.game = "pokemon".into();
        c.item.set_code = "SV1".into();
    });
    let no_set = change(|c| {
        c.item.cm_product_id = None;
        c.item.set_code = String::new();
    });
    let variant = change(|c| c.item.variant = "etched".into());
    let variant_known = change(|c| {
        c.item.variant = "etched".into();
        c.item.ct_blueprint_id = Some(6);
    });
    let unknown_game = change(|c| {
        c.item.cm_product_id = None;
        c.item.ct_blueprint_id = Some(5);
        c.item.game = "nope".into();
    });
    let by_blueprint = change(|c| {
        c.item.cm_product_id = None;
        c.item.ct_blueprint_id = Some(5);
    });
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "7".into();
        c.item.cm_product_id = None;
        c.item.set_code = String::new();
    });
    let never_published = change(|c| c.action = PlanAction::Delete);
    let remove = change(|c| {
        c.action = PlanAction::Delete;
        c.market_listing_id = "5".into();
    });
    let out = split_plan(&[
        by_cm.clone(),
        by_set.clone(),
        no_set.clone(),
        variant.clone(),
        variant_known.clone(),
        unknown_game.clone(),
        by_blueprint.clone(),
        update.clone(),
        never_published.clone(),
        remove.clone(),
    ]);
    let creates: Vec<(i64, Vec<i64>)> = out
        .creates
        .iter()
        .map(|(g, cs)| (*g, cs.iter().map(|c| c.listing_id).collect()))
        .collect();
    assert_eq!(
        creates,
        vec![
            (
                1,
                vec![
                    by_cm.listing_id,
                    no_set.listing_id,
                    variant_known.listing_id,
                    by_blueprint.listing_id
                ]
            ),
            (5, vec![by_set.listing_id]),
        ]
    );
    assert_eq!(out.updates, vec![update]);
    assert_eq!(out.deletes, vec![remove]);
    let failed = |id: i64, error: &str| ChangeResult {
        listing_id: id,
        ok: false,
        error: Some(error.into()),
        ..Default::default()
    };
    assert_eq!(
        out.failed,
        vec![
            failed(variant.listing_id, &no_certain_ct("variant")),
            failed(unknown_game.listing_id, GAME_UNKNOWN),
            ChangeResult {
                listing_id: never_published.listing_id,
                ok: true,
                ..Default::default()
            },
        ]
    );
}

// ---- reconcile --------------------------------------------------------------------------------------------------

fn before() -> Vec<CtStockRow> {
    vec![
        plain("1"),
        row("2", |r| r.row.quantity = Some(4)),
        plain("3"),
    ]
}

fn done(listing_id: i64, market_listing_id: &str) -> ChangeResult {
    ChangeResult {
        listing_id,
        ok: true,
        market_listing_id: Some(market_listing_id.into()),
        ..Default::default()
    }
}

fn no_notes() -> HashMap<i64, String> {
    HashMap::new()
}

#[test]
fn reconcile_never_reports_back_a_blueprint_that_came_in_the_plan() {
    let create = change(|c| {
        c.quantity = 1;
        c.price = "5".into();
        c.item.ct_blueprint_id = Some(9001);
    });
    let mut after = before();
    after.push(row("9", |r| {
        r.row.price = Some("5.00".into());
        r.row.ct_blueprint_id = Some(9002);
        r.tag = format!("cardledger:{}", create.listing_id);
    }));
    assert_eq!(
        reconcile(
            std::slice::from_ref(&create),
            &before(),
            &after,
            &no_notes()
        ),
        vec![done(create.listing_id, "9")]
    );
}

#[test]
fn reconcile_finds_created_products_by_their_tag_reporting_the_blueprint_cardtrader_chose() {
    let create = change(|c| {
        c.quantity = 2;
        c.price = "12.5".into();
    });
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 3;
        c.price = "10".into();
        c.item.ct_blueprint_id = Some(9001);
    });
    let remove = change(|c| {
        c.action = PlanAction::Delete;
        c.market_listing_id = "3".into();
    });
    let after = vec![
        plain("1"),
        row("2", |r| r.row.quantity = Some(3)),
        // same card, but not ours: the tagged one wins
        row("8", |r| {
            r.row.quantity = Some(2);
            r.row.price = Some("12.50".into());
        }),
        row("9", |r| {
            r.row.quantity = Some(2);
            r.row.price = Some("12.50".into());
            r.row.ct_blueprint_id = Some(9002);
            r.tag = format!("cardledger:{}", create.listing_id);
        }),
    ];
    let mut first = done(create.listing_id, "9");
    first.ct_blueprint_id = Some(9002);
    assert_eq!(
        reconcile(
            &[create.clone(), update.clone(), remove.clone()],
            &before(),
            &after,
            &no_notes()
        ),
        vec![
            first,
            done(update.listing_id, "2"),
            done(remove.listing_id, "3")
        ]
    );
}

#[test]
fn reconcile_falls_back_to_a_new_product_of_the_same_card_when_the_export_has_no_tag() {
    let pika = change(|c| {
        c.quantity = 1;
        c.price = "1.5".into();
        c.item.cm_product_id = None;
        c.item.game = "pokemon".into();
        c.item.set_code = "SV1".into();
        c.item.collector_number = "025".into();
        c.item.name = "Pikachu".into();
        c.item.language = "IT".into();
        c.item.foil = true;
    });
    let boxed = change(|c| {
        c.quantity = 3;
        c.price = "265".into();
        c.item.cm_product_id = None;
        c.item.collector_number = String::new();
        c.item.name = "MH2 Box".into();
        c.item.kind = "sealed".into();
        c.item.condition = "NM".into();
    });
    let pikachu = |id: &str, foil: bool| {
        row(id, |r| {
            r.row.ct_blueprint_id = Some(7001);
            r.row.cm_product_id = None;
            r.row.set_code = "SV1".into();
            r.row.collector_number = "25".into();
            r.row.name = "Pikachu".into();
            r.row.language = "IT".into();
            r.row.foil = foil;
            r.row.price = Some("1.50".into());
        })
    };
    let mut after = before();
    after.push(pikachu("10", false));
    after.push(pikachu("11", true));
    after.push(row("12", |r| {
        r.row.ct_blueprint_id = Some(8800);
        r.row.cm_product_id = None;
        r.row.collector_number = String::new();
        r.row.name = "mh2 box".into();
        r.row.condition = String::new();
        r.row.quantity = Some(3);
        r.row.price = Some("265.00".into());
    }));
    let mut a = done(pika.listing_id, "11");
    a.ct_blueprint_id = Some(7001);
    let mut b = done(boxed.listing_id, "12");
    b.ct_blueprint_id = Some(8800);
    assert_eq!(
        reconcile(&[pika, boxed], &before(), &after, &no_notes()),
        vec![a, b]
    );
}

#[test]
fn reconcile_takes_an_existing_product_of_the_same_card_that_the_import_grew() {
    // CardTrader adds an imported row to an identical product (card, condition, language, foil, price) instead of
    // creating one: failing it made every sync import it again, one more copy each time.
    let foil = change(|c| {
        c.quantity = 1;
        c.price = "10".into();
        c.item.foil = true;
        c.item.ct_blueprint_id = Some(9001);
    });
    let mut before_foil = before();
    before_foil.push(row("4", |r| {
        r.row.foil = true;
        r.row.quantity = Some(1);
    }));
    let mut after = before();
    after.push(row("4", |r| {
        r.row.foil = true;
        r.row.quantity = Some(2);
    }));
    assert_eq!(
        reconcile(
            std::slice::from_ref(&foil),
            &before_foil,
            &after,
            &no_notes()
        ),
        vec![done(foil.listing_id, "4")]
    );
}

#[test]
fn reconcile_reads_a_product_without_a_quantity_as_zero_when_the_import_grew_it() {
    // JS turns the null quantity of the product before into 0: 0 + 1 copy is what the import left.
    let foil = change(|c| {
        c.quantity = 1;
        c.price = "10".into();
        c.item.foil = true;
        c.item.ct_blueprint_id = Some(9001);
    });
    let mut before_foil = before();
    before_foil.push(row("4", |r| {
        r.row.foil = true;
        r.row.quantity = None;
    }));
    let mut after = before();
    after.push(row("4", |r| {
        r.row.foil = true;
        r.row.quantity = Some(1);
    }));
    assert_eq!(
        reconcile(
            std::slice::from_ref(&foil),
            &before_foil,
            &after,
            &no_notes()
        ),
        vec![done(foil.listing_id, "4")]
    );
}

#[test]
fn reconcile_does_not_take_an_existing_product_that_did_not_grow_nor_one_an_update_owns() {
    let create = change(|c| {
        c.quantity = 1;
        c.price = "10".into();
    });
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "1".into();
        c.quantity = 2;
        c.price = "10".into();
        c.item.ct_blueprint_id = Some(9001);
    });
    let after = vec![
        row("1", |r| r.row.quantity = Some(2)),
        row("2", |r| r.row.quantity = Some(4)),
        plain("3"),
    ];
    assert_eq!(
        reconcile(
            &[create.clone(), update.clone()],
            &before(),
            &after,
            &no_notes()
        ),
        vec![
            ChangeResult {
                listing_id: create.listing_id,
                ok: false,
                error: Some("not found on CardTrader after the import".into()),
                ..Default::default()
            },
            done(update.listing_id, "1"),
        ]
    );
}

#[test]
fn reconcile_fails_what_doesnt_show_up_with_cardtraders_message() {
    let create = change(|c| c.item.foil = true);
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 3;
    });
    let gone = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "77".into();
    });
    let remove = change(|c| {
        c.action = PlanAction::Delete;
        c.market_listing_id = "3".into();
    });
    let notes = HashMap::from([
        (create.listing_id, "bad file".to_owned()),
        (remove.listing_id, "refused".to_owned()),
    ]);
    let failure = |c: &PlanChange, market: Option<&str>, error: &str| ChangeResult {
        listing_id: c.listing_id,
        ok: false,
        market_listing_id: market.map(str::to_owned),
        error: Some(error.into()),
        ..Default::default()
    };
    assert_eq!(
        reconcile(
            &[create.clone(), update.clone(), gone.clone(), remove.clone()],
            &before(),
            &before(),
            &notes
        ),
        vec![
            failure(
                &create,
                None,
                "not found on CardTrader after the import (bad file)"
            ),
            failure(
                &update,
                Some("2"),
                "CardTrader shows 4 at 10.00 after the edit"
            ),
            failure(&gone, Some("77"), "product not on CardTrader anymore"),
            failure(
                &remove,
                Some("3"),
                "still on CardTrader after the removal (refused)"
            ),
        ]
    );
}

// ---- products to read -------------------------------------------------------------------------------------------

#[test]
fn finds_creates_that_one_inventory_read_cannot_tell_apart() {
    let before = vec![plain("1"), plain("2")];
    let create = |price: &str, blueprint: i64| {
        change(|c| {
            c.price = price.into();
            c.item.ct_blueprint_id = Some(blueprint);
        })
    };
    let (a, b, c) = (create("5", 9001), create("8", 9001), create("9", 9002));
    let mut inventory = before.clone();
    inventory.push(row("10", |r| r.row.price = Some("5.00".into())));
    inventory.push(row("11", |r| r.row.price = Some("8.00".into())));
    inventory.push(row("12", |r| {
        r.row.ct_blueprint_id = Some(9002);
        r.row.price = Some("9.00".into());
    }));
    let creates = [a.clone(), b.clone(), c];
    assert_eq!(ids(ambiguous_creates(&creates, &before, &inventory)), {
        let mut v = vec![a.listing_id, b.listing_id];
        v.sort();
        v
    });
    assert_eq!(
        products_to_read(&creates, &["2".to_owned()], &before, &inventory),
        ["2", "10", "11"]
    );
}

#[test]
fn reads_the_new_products_a_single_create_could_be_when_several_fit_it() {
    let before = vec![plain("1"), plain("2")];
    let a = change(|c| {
        c.price = "5".into();
        c.item.ct_blueprint_id = Some(9001);
    });
    let mut inventory = before.clone();
    inventory.push(row("10", |r| r.row.price = Some("5.00".into())));
    inventory.push(row("11", |r| r.row.price = Some("5.00".into())));
    assert_eq!(
        ids(ambiguous_creates(
            std::slice::from_ref(&a),
            &before,
            &inventory
        )),
        vec![a.listing_id]
    );
    assert_eq!(
        products_to_read(&[a], &[], &before, &inventory),
        ["10", "11"]
    );
}

// ---- run --------------------------------------------------------------------------------------------------------

fn plan(changes: Vec<PlanChange>) -> Plan {
    Plan {
        market: MarketCode::Ct,
        games: None,
        changes,
        unpriced: None,
        fees_wanted: None,
    }
}

fn order(id: &str, state: &str) -> Value {
    json!({
        "market_order_id": id, "state": state, "buyer_username": "", "buyer_name": "", "ship_name": "",
        "ship_street": "", "ship_zip": "", "ship_city": "", "ship_province": "", "ship_country": "",
        "ship_country_code": "", "ship_note": "", "shipping_method": "", "tracked": false, "tracking_code": "",
        "paid_at": null, "sent_at": null, "items_total": null, "shipping_cost": null, "market_fee": null,
        "total": null, "net": null, "currency": "EUR", "items": [],
    })
}

fn rows(rows: &[CtStockRow]) -> Reply {
    ok(serde_json::to_value(rows).unwrap())
}

type Reply = ledger::sync::fake::Reply;

fn whoami(name: &str) -> Reply {
    ok(json!({"username": name}))
}

fn no_orders() -> impl FnMut(&Value) -> Reply + Send + 'static {
    |_| ok(json!([]))
}

async fn run_with(agent: &mut FakeAgent, plan: &Plan) -> (ledger::Result<()>, MarketRunOutput) {
    let mut out = MarketRunOutput::default();
    let result = cardtrader::run(agent, plan, &mut out).await;
    (result, out)
}

fn cmds_of(agent: &FakeAgent) -> Vec<String> {
    agent.cmds()
}

#[tokio::test]
async fn reads_the_inventory_imports_creates_per_game_edits_and_deletes_verifies_then_reads_paid_and_sent_orders(
) {
    let edit1 = CtEditBase {
        blueprint_id: 9001,
        tag: String::new(),
        properties_hash: json!({"condition": "Near Mint", "mtg_language": "en"}),
    };
    let before = vec![
        row("1", |r| {
            r.row.quantity = Some(4);
            r.edit = Some(edit1.clone());
        }),
        plain("2"),
        row("3", |r| r.row.ct_blueprint_id = Some(9100)),
    ];
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "1".into();
        c.quantity = 2;
        c.price = "9".into();
        c.comment = "c".into();
    });
    let create = change(|c| {
        c.quantity = 1;
        c.price = "48".into();
        c.item.ct_blueprint_id = Some(9001);
    });
    let poke = change(|c| {
        c.quantity = 1;
        c.price = "2".into();
        c.item.cm_product_id = None;
        c.item.game = "pokemon".into();
        c.item.name = "Pikachu".into();
        c.item.set_code = "ssh".into();
        c.item.collector_number = "65".into();
    });
    let remove = change(|c| {
        c.action = PlanAction::Delete;
        c.market_listing_id = "3".into();
    });
    let zero = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 0;
    });
    // the index still shows the old 1 and the deleted 3; the products read one by one are current
    let after = vec![
        row("1", |r| r.row.quantity = Some(4)),
        plain("3"),
        row("8", |r| r.row.price = Some("48.00".into())),
        row("9", |r| {
            r.row.price = Some("2.00".into());
            r.row.ct_blueprint_id = Some(129150);
        }),
    ];
    let import_ok = || ok(json!({"message": "1 rows, 0 with errors", "errors": 0}));
    let now = json!({
        "1": row("1", |r| { r.row.quantity = Some(2); r.row.price = Some("9.00".into()); }),
        "2": null, "3": null,
        "8": row("8", |r| { r.row.price = Some("48.00".into()); r.tag = format!("cardledger:{}", create.listing_id); }),
        "9": row("9", |r| { r.row.price = Some("2.00".into()); r.row.ct_blueprint_id = Some(129150); r.tag = format!("cardledger:{}", poke.listing_id); }),
    });
    let mut agent = FakeAgent::new()
        .queue("whoami", [whoami("ledgershop")])
        .queue("readInventory", [rows(&before), rows(&after)])
        .queue("findBlueprints", [ok(blueprints_answer())])
        .queue("importProducts", [import_ok(), import_ok()])
        .queue("updateProduct", [ok(Value::Null)])
        .queue("deleteProduct", [ok(Value::Null), ok(Value::Null)])
        .queue("readProducts", [ok(now)])
        .func("listOrders", |req| {
            ok(if req["state"] == "paid" {
                json!(["1", "2"])
            } else {
                json!(["2", "3"])
            })
        })
        .func("readOrder", |req| {
            ok(order(
                req["orderId"].as_str().unwrap(),
                req["state"].as_str().unwrap(),
            ))
        });
    let p = plan(vec![
        update.clone(),
        create.clone(),
        poke.clone(),
        remove.clone(),
        zero.clone(),
    ]);
    let (result, out) = run_with(&mut agent, &p).await;
    result.unwrap();
    assert_eq!(
        cmds_of(&agent),
        [
            "whoami",
            "readInventory",
            "findBlueprints",
            "importProducts",
            "importProducts",
            "updateProduct",
            "deleteProduct",
            "deleteProduct",
            "readInventory",
            "readProducts",
            "listOrders",
            "readOrder",
            "readOrder",
            "listOrders",
            "readOrder"
        ]
    );
    let seen = &agent.seen;
    assert_eq!(
        seen[2],
        json!({"cmd": "findBlueprints", "gameId": 5, "game": "pokemon", "names": ["pikachu"]})
    );
    assert_eq!(seen[3]["gameId"], 1);
    assert!(seen[3]["csv"]
        .as_str()
        .unwrap()
        .contains(&format!("cardledger:{}", create.listing_id)));
    assert_eq!(seen[4]["gameId"], 5);
    assert!(seen[4]["csv"]
        .as_str()
        .unwrap()
        .split('\n')
        .nth(1)
        .unwrap()
        .starts_with("129150,"));
    assert_eq!(seen[5]["productId"], "1");
    assert_eq!(seen[5]["blueprintId"], 9001);
    assert_eq!(seen[5]["quantity"], 2);
    assert_eq!(seen[5]["price"], "9");
    assert_eq!(seen[5]["comment"], "c");
    assert_eq!(seen[5]["language"], "EN");
    assert_eq!(seen[5]["current"], serde_json::to_value(&edit1).unwrap());
    assert_eq!(
        seen[6..8],
        [
            json!({"cmd": "deleteProduct", "productId": "2", "blueprintId": 9001}),
            json!({"cmd": "deleteProduct", "productId": "3", "blueprintId": 9100}),
        ]
    );
    assert_eq!(seen[1], json!({"cmd": "readInventory", "gameIds": [1, 5]}));
    assert_eq!(
        seen[8],
        json!({"cmd": "readInventory", "gameIds": [1, 5], "settle": true})
    );
    assert_eq!(
        seen[9],
        json!({"cmd": "readProducts", "productIds": ["1", "2", "3"]})
    );
    assert_eq!(out.handle.as_deref(), Some("ledgershop"));
    let mut poke_done = done(poke.listing_id, "9");
    poke_done.ct_blueprint_id = Some(129150);
    let mut update_done = done(update.listing_id, "1");
    update_done.ct_blueprint_id = Some(9001);
    assert_eq!(
        out.results,
        vec![
            update_done,
            done(create.listing_id, "8"),
            poke_done,
            done(remove.listing_id, "3"),
            done(zero.listing_id, "2"),
        ]
    );
    let stock = out.stock.unwrap();
    assert_eq!(stock.len(), 3);
    assert!(serde_json::to_value(&stock[0])
        .unwrap()
        .get("tag")
        .is_none());
    assert_eq!(
        out.lookups,
        Some(LookupCount {
            known: 1,
            found: 1,
            missing: 0
        })
    );
    let orders: Vec<(String, OrderState)> = out
        .orders
        .unwrap()
        .into_iter()
        .map(|o| (o.market_order_id, o.state))
        .collect();
    assert_eq!(
        orders,
        [
            ("1".to_owned(), OrderState::Paid),
            ("2".to_owned(), OrderState::Paid),
            ("3".to_owned(), OrderState::Sent)
        ]
    );
}

fn import_ok() -> Reply {
    ok(json!({"message": "ok", "errors": 0}))
}

fn quiet_agent() -> FakeAgent {
    FakeAgent::new()
        .queue("whoami", [whoami("S")])
        .queue("importProducts", [import_ok()])
        .func("listOrders", no_orders())
}

fn create_of(price: &str, quantity: i64, blueprint: i64) -> PlanChange {
    change(|c| {
        c.quantity = quantity;
        c.price = price.into();
        c.item.ct_blueprint_id = Some(blueprint);
    })
}

#[tokio::test]
async fn matches_distinct_creates_from_one_inventory_read_without_reading_products() {
    let a = create_of("5", 1, 9001);
    let b = create_of("6", 2, 9002);
    let c = change(|c| {
        c.price = "7".into();
        c.item.ct_blueprint_id = Some(9003);
        c.item.condition = "EX".into();
    });
    let after = [
        row("21", |r| r.row.price = Some("5.00".into())),
        row("22", |r| {
            r.row.ct_blueprint_id = Some(9002);
            r.row.quantity = Some(2);
            r.row.price = Some("6.00".into());
        }),
        row("23", |r| {
            r.row.ct_blueprint_id = Some(9003);
            r.row.condition = "EX".into();
            r.row.price = Some("7.00".into());
        }),
    ];
    let mut agent = quiet_agent().queue("readInventory", [rows(&[]), rows(&after)]);
    let (result, out) = run_with(&mut agent, &plan(vec![a, b, c])).await;
    result.unwrap();
    assert!(!cmds_of(&agent).contains(&"readProducts".to_owned()));
    let got: Vec<(bool, Option<String>)> = out
        .results
        .iter()
        .map(|r| (r.ok, r.market_listing_id.clone()))
        .collect();
    assert_eq!(
        got,
        [
            (true, Some("21".into())),
            (true, Some("22".into())),
            (true, Some("23".into()))
        ]
    );
}

#[tokio::test]
async fn reads_only_the_new_products_of_identical_creates_and_matches_them_by_tag() {
    let a = create_of("5", 1, 9001);
    let b = create_of("8", 1, 9001);
    let after = [
        row("31", |r| r.row.price = Some("8.00".into())),
        row("32", |r| r.row.price = Some("5.00".into())),
    ];
    let now = json!({
        "31": row("31", |r| { r.row.price = Some("8.00".into()); r.tag = format!("cardledger:{}", b.listing_id); }),
        "32": row("32", |r| { r.row.price = Some("5.00".into()); r.tag = format!("cardledger:{}", a.listing_id); }),
    });
    let mut agent = quiet_agent()
        .queue("readInventory", [rows(&[]), rows(&after)])
        .queue("readProducts", [ok(now)]);
    let (result, out) = run_with(&mut agent, &plan(vec![a.clone(), b.clone()])).await;
    result.unwrap();
    let read = agent
        .seen
        .iter()
        .find(|r| r["cmd"] == "readProducts")
        .unwrap();
    assert_eq!(
        *read,
        json!({"cmd": "readProducts", "productIds": ["31", "32"]})
    );
    let got: Vec<(i64, Option<String>)> = out
        .results
        .iter()
        .map(|r| (r.listing_id, r.market_listing_id.clone()))
        .collect();
    assert_eq!(
        got,
        [
            (a.listing_id, Some("32".into())),
            (b.listing_id, Some("31".into()))
        ]
    );
}

#[tokio::test]
async fn reads_the_inventory_again_while_it_lags_behind_the_import() {
    let a = create_of("5", 1, 9001);
    let b = create_of("6", 1, 9002);
    let first = vec![row("41", |r| r.row.price = Some("5.00".into()))];
    let mut second = first.clone();
    second.push(row("42", |r| {
        r.row.ct_blueprint_id = Some(9002);
        r.row.price = Some("6.00".into());
    }));
    let mut agent = quiet_agent().queue("readInventory", [rows(&[]), rows(&first), rows(&second)]);
    let (result, out) = run_with(&mut agent, &plan(vec![a, b])).await;
    result.unwrap();
    let reads: Vec<Value> = agent
        .seen
        .iter()
        .filter(|r| r["cmd"] == "readInventory")
        .cloned()
        .collect();
    assert_eq!(
        reads,
        [
            json!({"cmd": "readInventory", "gameIds": [1]}),
            json!({"cmd": "readInventory", "gameIds": [1], "settle": true}),
            json!({"cmd": "readInventory", "gameIds": [1], "settle": true}),
        ]
    );
    assert!(!cmds_of(&agent).contains(&"readProducts".to_owned()));
    assert!(out.results.iter().all(|r| r.ok));
}

#[tokio::test]
async fn gives_up_after_a_bounded_number_of_rereads_and_fails_what_never_showed_up() {
    let a = create_of("5", 1, 9001);
    let b = create_of("6", 1, 9002);
    let only = vec![row("51", |r| r.row.price = Some("5.00".into()))];
    let mut reads = vec![rows(&[])];
    reads.extend((0..INVENTORY_REREADS + 1).map(|_| rows(&only)));
    let mut agent = quiet_agent().queue("readInventory", reads);
    let (result, out) = run_with(&mut agent, &plan(vec![a.clone(), b.clone()])).await;
    result.unwrap();
    assert_eq!(
        agent
            .seen
            .iter()
            .filter(|r| r["cmd"] == "readInventory")
            .count(),
        INVENTORY_REREADS + 2
    );
    assert_eq!(
        out.results,
        vec![
            done(a.listing_id, "51"),
            ChangeResult {
                listing_id: b.listing_id,
                ok: false,
                error: Some("not found on CardTrader after the import".into()),
                ..Default::default()
            },
        ]
    );
}

#[tokio::test]
async fn reads_the_inventory_of_every_game_the_user_has_listings_of_also_with_nothing_to_push_in_it(
) {
    // A Lorcana create must not hide the Magic listings: each game's stock is read and reported.
    let lorcana = change(|c| {
        c.price = "1".into();
        c.item.ct_blueprint_id = Some(7001);
        c.item.game = "lorcana".into();
    });
    let magic = plain("1");
    let second = row("2", |r| {
        r.row.ct_blueprint_id = Some(7001);
        r.row.price = Some("1.00".into());
    });
    let mut agent = quiet_agent().queue(
        "readInventory",
        [rows(std::slice::from_ref(&magic)), rows(&[magic, second])],
    );
    let mut p = plan(vec![lorcana]);
    p.games = Some(vec!["lorcana".into(), "mtg".into(), "unknown".into()]);
    let (result, out) = run_with(&mut agent, &p).await;
    result.unwrap();
    let games: Vec<Value> = agent
        .seen
        .iter()
        .filter(|r| r["cmd"] == "readInventory")
        .map(|r| r["gameIds"].clone())
        .collect();
    assert_eq!(games, [json!([1, 18]), json!([1, 18])]);
    let stock: Vec<String> = out
        .stock
        .unwrap()
        .into_iter()
        .map(|r| r.market_listing_id)
        .collect();
    assert_eq!(stock, ["1", "2"]);
}

#[tokio::test]
async fn only_reads_the_inventory_once_with_nothing_to_push_and_keeps_an_actions_error_on_its_failure(
) {
    let mut quiet = FakeAgent::new()
        .queue("whoami", [whoami("S")])
        .queue("readInventory", [rows(&[])])
        .func("listOrders", no_orders());
    let (result, _) = run_with(&mut quiet, &plan(vec![])).await;
    result.unwrap();
    assert_eq!(
        cmds_of(&quiet),
        ["whoami", "readInventory", "listOrders", "listOrders"]
    );

    let c = change(|c| c.item.ct_blueprint_id = Some(9001));
    let mut broken = FakeAgent::new()
        .queue("whoami", [whoami("S")])
        .queue("readInventory", [rows(&[]), rows(&[])])
        .queue("importProducts", [fail("refused")])
        .func("listOrders", no_orders());
    let (result, out) = run_with(&mut broken, &plan(vec![c.clone()])).await;
    result.unwrap();
    assert_eq!(
        out.results,
        vec![ChangeResult {
            listing_id: c.listing_id,
            ok: false,
            error: Some("not found on CardTrader after the import (refused)".into()),
            ..Default::default()
        }]
    );
}

#[tokio::test]
async fn lists_nothing_on_a_doubtful_blueprint_and_fails_the_creates_when_the_blueprints_cant_be_read(
) {
    let boxed = change(|c| {
        c.item.cm_product_id = None;
        c.item.game = "pokemon".into();
        c.item.kind = "sealed".into();
        c.item.name = "Evolving Skies Booster Box".into();
        c.item.set_code = "evs".into();
        c.item.set_name = "Evolving Skies".into();
        c.item.collector_number = String::new();
    });
    let mut doubtful = FakeAgent::new()
        .queue("whoami", [whoami("S")])
        .queue("readInventory", [rows(&[])])
        .queue("findBlueprints", [ok(blueprints_answer())])
        .func("listOrders", no_orders());
    let (result, out) = run_with(&mut doubtful, &plan(vec![boxed.clone()])).await;
    result.unwrap();
    assert_eq!(out.results.len(), 1);
    let r = &out.results[0];
    assert_eq!(r.listing_id, boxed.listing_id);
    assert!(!r.ok);
    assert_eq!(
        r.error.as_deref(),
        Some("no certain CardTrader blueprint (several: Evolving Skies)")
    );
    assert!(!r.candidates.as_ref().unwrap().is_empty());
    assert!(!cmds_of(&doubtful).contains(&"importProducts".to_owned()));

    let pika = change(|c| {
        c.item.cm_product_id = None;
        c.item.game = "pokemon".into();
        c.item.name = "Pikachu".into();
        c.item.set_code = "ssh".into();
        c.item.collector_number = "65".into();
    });
    let mut down = FakeAgent::new()
        .queue("whoami", [whoami("S")])
        .queue("readInventory", [rows(&[])])
        .queue("findBlueprints", [fail("CardTrader answered 503")])
        .func("listOrders", no_orders());
    let (result, out) = run_with(&mut down, &plan(vec![pika.clone()])).await;
    result.unwrap();
    assert_eq!(
        out.results,
        vec![ChangeResult {
            listing_id: pika.listing_id,
            ok: false,
            error: Some("CardTrader blueprints unavailable (CardTrader answered 503)".into()),
            ..Default::default()
        }]
    );
}

#[tokio::test]
async fn variants_fail_before_any_lookup() {
    let v = change(|c| {
        c.item.cm_product_id = None;
        c.item.game = "pokemon".into();
        c.item.name = "Pikachu".into();
        c.item.variant = "reverse".into();
    });
    let mut agent = FakeAgent::new()
        .queue("whoami", [whoami("S")])
        .queue("readInventory", [rows(&[])])
        .func("listOrders", no_orders());
    let (result, out) = run_with(&mut agent, &plan(vec![v.clone()])).await;
    result.unwrap();
    assert_eq!(
        out.results,
        vec![ChangeResult {
            listing_id: v.listing_id,
            ok: false,
            error: Some("no certain CardTrader blueprint (variant)".into()),
            ..Default::default()
        }]
    );
    assert!(!cmds_of(&agent).contains(&"findBlueprints".to_owned()));
}

#[tokio::test]
async fn stops_the_whole_sync_when_cloudflare_challenges_a_request() {
    let c = change(|c| c.item.ct_blueprint_id = Some(9001));
    let mut agent = FakeAgent::new()
        .queue("whoami", [whoami("S")])
        .queue("readInventory", [rows(&[])])
        .queue(
            "importProducts",
            [fail("CardTrader asks you to confirm you're human: complete the check in the CardTrader tab, then sync again.")],
        )
        .func("listOrders", no_orders());
    let (result, _) = run_with(&mut agent, &plan(vec![c])).await;
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("confirm you're human"));
    assert_eq!(
        cmds_of(&agent),
        ["whoami", "readInventory", "importProducts"]
    );
}

#[tokio::test]
async fn stops_when_not_logged_in() {
    let mut agent = FakeAgent::new().queue("whoami", [ok(json!({"username": null}))]);
    let (result, _) = run_with(&mut agent, &plan(vec![])).await;
    assert_eq!(result.unwrap_err().to_string(), NOT_LOGGED_IN);
}

#[tokio::test]
async fn marks_shipped_on_the_order_page() {
    let mut agent = FakeAgent::new().queue("whoami", [whoami("S")]);
    cardtrader::ship(&mut agent, "880001", "RR1").await.unwrap();
    assert_eq!(
        agent.seen[1],
        json!({"cmd": "markShipped", "orderId": "880001", "trackingCode": "RR1"})
    );
}

// ---- resolveCtBlueprints ----------------------------------------------------------------------------------------

fn pokemon(f: impl FnOnce(&mut PlanItem)) -> PlanItem {
    item(|i| {
        i.cm_product_id = None;
        i.game = "pokemon".into();
        f(i);
    })
}

fn pikachu_ssh() -> PlanItem {
    pokemon(|i| {
        i.name = "Pikachu".into();
        i.set_code = "ssh".into();
        i.collector_number = "65".into();
    })
}

fn booster_box() -> PlanItem {
    pokemon(|i| {
        i.kind = "sealed".into();
        i.name = "Evolving Skies Booster Box".into();
        i.set_code = "evs".into();
        i.set_name = "Evolving Skies".into();
        i.collector_number = String::new();
    })
}

#[tokio::test]
async fn finds_the_blueprints_of_a_batch_with_one_download_for_the_game_a_known_one_is_kept() {
    let pika = pikachu_ssh();
    let again = {
        let mut i = pikachu_ssh();
        i.name = "pikachu".into();
        i.foil = true;
        i
    };
    let known = pokemon(|i| i.ct_blueprint_id = Some(9001));
    let boxed = booster_box();
    let mut agent = FakeAgent::new().queue("findBlueprints", [ok(blueprints_answer())]);
    let found = resolve_blueprints(
        &mut agent,
        5,
        &[pika.clone(), again.clone(), known.clone(), boxed.clone()],
    )
    .await
    .unwrap();
    assert_eq!(
        agent.seen,
        [
            json!({"cmd": "findBlueprints", "gameId": 5, "game": "pokemon", "names": ["pikachu", "evolving skies booster box"]})
        ]
    );
    let hit = |id: i64, learned: bool| CtBlueprintLookup::Found {
        blueprint_id: id,
        learned,
    };
    assert_eq!(found[&pika.id], hit(129150, true));
    assert_eq!(found[&again.id], hit(129150, true));
    assert_eq!(found[&known.id], hit(9001, false));
    assert!(
        matches!(&found[&boxed.id], CtBlueprintLookup::Failed { error, .. }
        if error == "no certain CardTrader blueprint (several: Evolving Skies)")
    );
}

#[tokio::test]
async fn downloads_nothing_when_every_item_has_its_blueprint_and_reports_unavailable_blueprints() {
    let known = item(|i| i.ct_blueprint_id = Some(9001));
    let mut quiet = FakeAgent::new();
    let found = resolve_blueprints(&mut quiet, 1, std::slice::from_ref(&known))
        .await
        .unwrap();
    assert_eq!(
        found[&known.id],
        CtBlueprintLookup::Found {
            blueprint_id: 9001,
            learned: false
        }
    );
    assert!(quiet.seen.is_empty());

    let pika = pikachu_ssh();
    let mut down = FakeAgent::new().queue("findBlueprints", [fail("CardTrader answered 503")]);
    let found = resolve_blueprints(&mut down, 5, std::slice::from_ref(&pika))
        .await
        .unwrap();
    assert_eq!(
        found[&pika.id],
        CtBlueprintLookup::Failed {
            error: "CardTrader blueprints unavailable (CardTrader answered 503)".into(),
            candidates: None
        }
    );
}

// ---- lookup -----------------------------------------------------------------------------------------------------

#[test]
fn a_row_matches_an_items_name_when_its_display_name_is_the_name_or_the_name_then_a_separator() {
    assert!(ct_name_matches("Pikachu - 65/202", "Pikachu"));
    assert!(ct_name_matches(
        "Pikachu - 30th Celebration Stamp | 58/102",
        "pikachu"
    ));
    assert!(ct_name_matches(
        "Evolving Skies Booster Box",
        "Evolving  Skies booster box"
    ));
    assert!(ct_name_matches(
        "Elsa - Snow Queen - 42/204",
        "Elsa - Snow Queen"
    ));
    assert!(ct_name_matches(
        "Elsa - Snow Queen | Enchanted",
        "Elsa - Snow Queen"
    ));
    assert!(ct_name_matches(
        "Pokémon Center Pikachu | 1",
        "Pokemon Center Pikachu"
    ));
    assert!(!ct_name_matches(
        "Pikachu & Zekrom GX - 30th Celebration Stamp | 33/181",
        "Pikachu"
    ));
    assert!(!ct_name_matches("Pikachu V - 43/185", "Pikachu"));
    assert!(!ct_name_matches(
        "Elsa - Spirit of Winter - 42/204",
        "Elsa - Snow Queen"
    ));
    assert!(!ct_name_matches("Pikachu", ""));
}

#[test]
fn the_rest_of_the_display_name_after_the_items_name_is_its_extra_segment() {
    assert_eq!(
        ct_name_rest("Pikachu - 30th Celebration Stamp | 58/102", "Pikachu").as_deref(),
        Some("30th celebration stamp | 58/102")
    );
    assert_eq!(
        ct_name_rest("Elsa - Snow Queen - 42/204", "elsa - snow queen").as_deref(),
        Some("42/204")
    );
    assert_eq!(
        ct_name_rest("Evolving Skies Booster Box", "Evolving Skies Booster Box").as_deref(),
        Some("")
    );
    assert_eq!(ct_name_rest("Pikachu V - 43/185", "Pikachu"), None);
}

#[test]
fn the_names_a_row_can_match_for_one_set_lookup_per_row() {
    assert_eq!(
        ct_name_keys("Elsa - Snow Queen - 42/204"),
        ["elsa - snow queen - 42/204", "elsa", "elsa - snow queen"]
    );
    assert_eq!(
        ct_name_keys("Pikachu - 30th Celebration Stamp | 58/102"),
        [
            "pikachu - 30th celebration stamp | 58/102",
            "pikachu",
            "pikachu - 30th celebration stamp"
        ]
    );
    assert_eq!(
        ct_name_keys("Evolving Skies Booster Box"),
        ["evolving skies booster box"]
    );
}

fn pick(f: impl FnOnce(&mut PlanItem)) -> Certain<CtBlueprint> {
    let mut i = item(|i| {
        i.game = "pokemon".into();
        i.name = "Pikachu".into();
    });
    f(&mut i);
    pick_ct_blueprint(&i, &blueprints(), &[73])
}

/// The blueprint id of a certain pick, else the reason.
fn rid(p: &Certain<CtBlueprint>) -> String {
    match p {
        Certain::Found { row, .. } => row.rid.to_string(),
        Certain::Failed { reason, .. } => reason.clone(),
    }
}

fn found(p: &Certain<CtBlueprint>) -> (usize, i64) {
    match p {
        Certain::Found { row, rule } => (*rule, row.rid),
        Certain::Failed { reason, .. } => panic!("not found: {reason}"),
    }
}

#[test]
fn collector_numbers_as_cardtrader_writes_them() {
    let got: Vec<String> = [
        Some("065/202"),
        Some("TEU 33"),
        Some("BS 58"),
        Some("058"),
        None,
    ]
    .into_iter()
    .map(ct_number)
    .collect();
    assert_eq!(got, ["065", "33", "58", "058", ""]);
}

#[test]
fn plain_rows_carry_only_their_own_number() {
    let rows = blueprints();
    let by = |id: i64| rows.iter().find(|r| r.rid == id).unwrap().clone();
    let pika = item(|i| {
        i.game = "pokemon".into();
        i.name = "Pikachu".into();
    });
    assert!(is_plain_ct_row(&by(129150), &pika)); // Pikachu - 65/202, cn 065/202
    assert!(!is_plain_ct_row(&by(413202), &pika)); // 30th Celebration Stamp | 58/102
    assert!(!is_plain_ct_row(&by(406713), &pika)); // 30/30 Stamp | Holo Rare 052/128
    assert!(!is_plain_ct_row(&by(111384), &pika)); // PokeTour 1999 58/102: more than the number
    let other = CtBlueprint {
        rid: 1,
        n: "Pikachu - 12/99".into(),
        c: 73,
        xx: None,
        x: None,
        cn: Some("065/202".into()),
    };
    assert!(!is_plain_ct_row(&other, &pika)); // not its own number
}

#[test]
fn yugioh_a_segment_equal_to_the_items_rarity_is_plain() {
    let dm = item(|i| {
        i.game = "yugioh".into();
        i.name = "Dark Magician".into();
        i.rarity = "Ultra Rare".into();
    });
    let bp = |rid, n: &str| CtBlueprint {
        rid,
        n: n.into(),
        c: 1,
        xx: None,
        x: None,
        cn: Some("LOB-EN005".into()),
    };
    assert!(is_plain_ct_row(&bp(1, "Dark Magician - Ultra Rare"), &dm));
    assert!(!is_plain_ct_row(&bp(2, "Dark Magician - Secret Rare"), &dm));
}

#[test]
fn by_expansion_code_by_expansion_name_by_number() {
    assert_eq!(
        found(&pick(|i| {
            i.set_code = "ssh".into();
            i.set_name = "?".into();
            i.collector_number = "65".into();
        })),
        (1, 129150)
    );
    assert_eq!(
        found(&pick(|i| {
            i.set_code = "swsh1".into();
            i.set_name = "Sword & Shield".into();
            i.collector_number = "065".into();
        })),
        (2, 129150)
    );
    assert_eq!(
        found(&pick(|i| {
            i.set_code = "x".into();
            i.set_name = "y".into();
            i.collector_number = "58".into();
        })),
        (4, 111205)
    );
}

#[test]
fn stamped_variants_never_match_a_plain_item_nor_send_it_to_another_set() {
    assert_eq!(
        rid(&pick(|i| {
            i.set_code = "30c".into();
            i.set_name = "30th Celebration".into();
            i.collector_number = "58".into();
        })),
        "none found"
    );
}

#[test]
fn one_number_in_several_expansions_is_several() {
    assert_eq!(
        rid(&pick(|i| {
            i.set_code = "x".into();
            i.set_name = "y".into();
            i.collector_number = "35".into();
        })),
        "several: Evolutions, 30th Celebration Simplified Chinese"
    );
    assert_eq!(
        rid(&pick(|i| {
            i.set_code = "evo".into();
            i.set_name = "y".into();
            i.collector_number = "35".into();
        })),
        "118370"
    );
}

#[test]
fn no_rule_d_for_yugioh() {
    let ygo = vec![CtBlueprint {
        rid: 9,
        n: "Dark Magician".into(),
        c: 1,
        xx: Some("lob".into()),
        x: Some("Legend of Blue Eyes".into()),
        cn: Some("LOB-EN005".into()),
    }];
    let dm = |f: &dyn Fn(&mut PlanItem)| {
        let mut i = item(|i| {
            i.game = "yugioh".into();
            i.name = "Dark Magician".into();
            i.collector_number = "LOB-EN005".into();
        });
        f(&mut i);
        pick_ct_blueprint(&i, &ygo, &[1])
    };
    assert_eq!(rid(&dm(&|i| i.set_code = "lob".into())), "9");
    assert_eq!(
        rid(&dm(&|i| {
            i.set_code = "x".into();
            i.set_name = "y".into();
        })),
        "none found"
    );
}

#[test]
fn sealed_name_plus_expansion_18_boosters_ties() {
    let sealed = |name: &str| {
        let i = pokemon(|i| {
            i.kind = "sealed".into();
            i.name = name.into();
            i.set_code = "evs".into();
            i.set_name = "Evolving Skies".into();
            i.collector_number = String::new();
        });
        pick_ct_blueprint(&i, &blueprints(), &[73])
    };
    assert_eq!(
        rid(&sealed("Evolving Skies Booster Box")),
        "several: Evolving Skies"
    );
    assert_eq!(
        rid(&sealed("Evolving Skies Booster Box - 18 Boosters")),
        "317182"
    );
}

fn mtg_rows() -> Vec<CtBlueprint> {
    // CardTrader's MTG blueprints of these names (singles category 1), as blueprints.json served them (2026-12-09).
    let bp = |rid, n: &str, xx: &str, x: &str, cn: &str| CtBlueprint {
        rid,
        n: n.into(),
        c: 1,
        xx: Some(xx.into()),
        x: Some(x.into()),
        cn: Some(cn.into()),
    };
    vec![
        bp(
            421950,
            "Kirk, Commanding Officer - Borderless",
            "ctrk",
            "Star Trek Collectors",
            "330",
        ),
        bp(
            419873,
            "Kirk, Commanding Officer - Borderless",
            "ctrk",
            "Star Trek Collectors",
            "355",
        ),
        bp(
            405473,
            "Kirk, Commanding Officer",
            "trk",
            "Star Trek",
            "243",
        ),
        bp(
            419908,
            "Dr. McCoy, Surly Surgeon - Showcase",
            "ctrk",
            "Star Trek Collectors",
            "402",
        ),
        bp(
            420016,
            "Dr. McCoy, Surly Surgeon - Showcase | Surge Foil",
            "ctrk",
            "Star Trek Collectors",
            "526",
        ),
        bp(
            405255,
            "Dr. McCoy, Surly Surgeon",
            "trk",
            "Star Trek",
            "014",
        ),
        bp(
            420139,
            "Prosper, Tome-Bound - Spock, Mirror Malefactor",
            "sds",
            "Stardates",
            "024",
        ),
        bp(
            160512,
            "Prosper, Tome-Bound",
            "afc",
            "Commander: Adventures in the Forgotten Realms",
            "002",
        ),
    ]
}

fn card(f: impl FnOnce(&mut PlanItem)) -> Certain<CtBlueprint> {
    let mut i = item(|i| {
        i.game = "mtg".into();
        i.set_name = "Star Trek".into();
    });
    f(&mut i);
    pick_ct_blueprint(&i, &mtg_rows(), &[1])
}

#[test]
fn magic_a_number_of_the_set_found_in_its_collectors_expansion_whatever_follows_the_name() {
    assert_eq!(
        found(&card(|i| {
            i.name = "Kirk, Commanding Officer".into();
            i.set_code = "trk".into();
            i.collector_number = "355".into();
        })),
        (3, 419873)
    );
    assert_eq!(
        found(&card(|i| {
            i.name = "Dr. McCoy, Surly Surgeon".into();
            i.set_code = "trk".into();
            i.collector_number = "402".into();
        })),
        (3, 419908)
    );
    // the plain card still by (a)
    assert_eq!(
        found(&card(|i| {
            i.name = "Kirk, Commanding Officer".into();
            i.set_code = "trk".into();
            i.collector_number = "243".into();
        })),
        (1, 405473)
    );
}

#[test]
fn magic_an_alternate_name_after_the_cards_in_its_own_set() {
    assert_eq!(
        found(&card(|i| {
            i.name = "Prosper, Tome-Bound".into();
            i.set_code = "sds".into();
            i.set_name = "Stardates".into();
            i.collector_number = "24".into();
        })),
        (3, 420139)
    );
}

#[test]
fn magic_never_for_a_variant_nor_outside_magic() {
    assert_eq!(
        rid(&card(|i| {
            i.name = "Kirk, Commanding Officer".into();
            i.set_code = "trk".into();
            i.collector_number = "355".into();
            i.variant = "etched".into();
        })),
        "none found"
    );
    let lorcana = item(|i| {
        i.game = "lorcana".into();
        i.name = "Kirk, Commanding Officer".into();
        i.set_code = "trk".into();
        i.set_name = "Star Trek".into();
        i.collector_number = "355".into();
    });
    assert_eq!(
        rid(&pick_ct_blueprint(&lorcana, &mtg_rows(), &[1])),
        "none found"
    );
}

#[test]
fn magic_a_failure_carries_the_closest_rows_the_items_expansion_first_then_its_number() {
    let out = card(|i| {
        i.name = "Kirk, Commanding Officer".into();
        i.set_code = "trk".into();
        i.collector_number = "999".into();
    });
    let Certain::Failed { reason, candidates } = out else {
        panic!("expected a failure")
    };
    assert_eq!(reason, "none found");
    let c = |name: &str, expansion: &str, number: &str, id: i64| Candidate {
        name: name.into(),
        expansion: expansion.into(),
        number: number.into(),
        id: Some(id),
    };
    assert_eq!(
        candidates.unwrap(),
        vec![
            c(
                "Kirk, Commanding Officer - Borderless",
                "Star Trek Collectors",
                "330",
                421950
            ),
            c(
                "Kirk, Commanding Officer - Borderless",
                "Star Trek Collectors",
                "355",
                419873
            ),
            c("Kirk, Commanding Officer", "Star Trek", "243", 405473),
        ]
    );
}

#[test]
fn cards_need_the_singles_category() {
    let i = pikachu_ssh();
    assert_eq!(
        rid(&pick_ct_blueprint(&i, &blueprints(), &[])),
        "singles category unknown"
    );
}

// ---- shared matching ----------------------------------------------------------------------------------------------

#[test]
fn norm_name_folds_case_accents_apostrophes_and_whitespace() {
    assert_eq!(norm_name("  Pokémon   Center "), "pokemon center");
    assert_eq!(
        norm_name("Lt. Surge’s Pikachu"),
        norm_name("Lt. Surge's Pikachu")
    );
    assert_ne!(norm_name("Dark Magician Girl"), norm_name("Dark Magician"));
}

#[test]
fn number_key_is_cores_number_key() {
    let got: Vec<String> = ["012a", "0A", "000", "", " 1 49 ", "2019-01"]
        .iter()
        .map(|s| number_key(s))
        .collect();
    assert_eq!(got, ["12A", "A", "0", "", "149", "2019-01"]);
}

#[test]
fn yugioh_numbers_match_full_codes_and_short_numbers() {
    assert_eq!(ygo_number_keys("LOB-EN001"), ["LOB-EN001", "1"]);
    assert!(number_matches("yugioh", "LC01-EN005", "LC01-005"));
    assert!(number_matches("yugioh", "DUPO-EN101", "101"));
    assert!(number_matches("yugioh", "YGLD-ENC09", "C09"));
    assert!(number_matches("yugioh", "LED6-EN000", "000"));
    assert!(!number_matches("yugioh", "YGLD-ENC09", "B02"));
    assert!(number_matches("mtg", "149", "0149"));
    assert!(!number_matches("mtg", "162", ""));
}

#[test]
fn same_rarity_ignores_case_and_spaces() {
    assert!(same_rarity("Ultra Rare", "ultrarare"));
    assert!(!same_rarity("Ultra Rare", "Ultra Parallel Rare"));
    assert!(!same_rarity("", ""));
}

#[test]
fn same_words_compares_word_sets_ignoring_order_case_accents_and_punctuation() {
    assert!(same_words("Holo Rare", "Rare Holo"));
    assert!(same_words("Illustration Rare", "illustration  rare"));
    assert!(same_words("Poké-Ball Rare", "rare poke ball"));
    assert!(!same_words("Ultra Rare", "Ultra Rare Holo"));
    assert!(!same_words("", ""));
}

#[test]
fn has_variant_never_for_yugioh() {
    assert!(has_variant(&item(|i| i.variant = "etched".into())));
    assert!(!has_variant(&item(|i| i.variant = "  ".into())));
    assert!(!has_variant(&item(|i| {
        i.game = "yugioh".into();
        i.variant = "Ultra Rare".into();
    })));
}

#[test]
fn certain_first_tier_with_exactly_one_row_else_several_or_none() {
    let exp = |r: &&str| r.to_string();
    assert_eq!(
        certain(&[vec![], vec!["A"], vec!["A", "B"]], exp),
        Certain::Found { row: "A", rule: 2 }
    );
    assert_eq!(
        certain(&[vec!["A", "A", "B"], vec![]], exp),
        Certain::Failed {
            reason: "several: A, B".into(),
            candidates: None
        }
    );
    assert_eq!(
        certain::<&str>(&[vec![], vec![]], exp),
        Certain::Failed {
            reason: "none found".into(),
            candidates: None
        }
    );
}

#[test]
fn with_learned_adds_fields_to_ok_results_only_never_overwriting() {
    let learned = HashMap::from([
        (
            1,
            Learned {
                cm_product_id: Some(5),
                ..Default::default()
            },
        ),
        (
            2,
            Learned {
                cm_product_id: Some(6),
                ..Default::default()
            },
        ),
    ]);
    let ok_result = |id: i64| ChangeResult {
        listing_id: id,
        ok: true,
        ..Default::default()
    };
    let failed = ChangeResult {
        listing_id: 2,
        ok: false,
        error: Some("x".into()),
        ..Default::default()
    };
    assert_eq!(
        with_learned(vec![ok_result(1), failed.clone()], &learned),
        vec![
            ChangeResult {
                cm_product_id: Some(5),
                ..ok_result(1)
            },
            failed
        ]
    );
    let has = ChangeResult {
        cm_product_id: Some(9),
        ..ok_result(1)
    };
    assert_eq!(with_learned(vec![has.clone()], &learned), vec![has]);
}

#[test]
fn lowest_offer_leaves_the_sellers_own_and_other_conditions_out() {
    let offer = |seller: &str, price: &str, f: &dyn Fn(&mut Offer)| {
        let mut o = Offer {
            seller: seller.into(),
            price: price.into(),
            condition: "NM".into(),
            language: "EN".into(),
            foil: false,
            quantity: 1,
        };
        f(&mut o);
        o
    };
    let want = OfferWant {
        condition: "NM".into(),
        language: "EN".into(),
        foil: false,
        sealed: false,
    };
    let offers = [
        offer("Shop", "0.50", &|_| {}),
        offer("Other", "1.20", &|_| {}),
        offer("Third", "1.50", &|_| {}),
        offer("X", "0.10", &|o| o.condition = "EX".into()),
    ];
    assert_eq!(
        lowest_offer(&offers, &want, " shop "),
        (Some("1.20".into()), 2)
    );
    assert_eq!(
        lowest_offer(
            &offers,
            &OfferWant {
                sealed: true,
                ..want.clone()
            },
            "shop"
        ),
        (Some("0.10".into()), 3)
    );
    assert_eq!(lowest_offer(&[], &want, "shop"), (None, 0));
}

#[test]
fn lookup_count_never_goes_negative() {
    assert_eq!(
        lookup_count(5, 2, 1),
        LookupCount {
            known: 2,
            found: 1,
            missing: 2
        }
    );
    assert_eq!(lookup_count(1, 2, 1).missing, 0);
}

// ---- prices phase ---------------------------------------------------------------------------------------------------

fn price_item(listing_id: i64, f: impl FnOnce(&mut PriceItem)) -> PriceItem {
    let mut p = PriceItem {
        listing_id,
        condition: "NM".into(),
        language: "EN".into(),
        foil: false,
        item: item(|_| {}),
    };
    f(&mut p);
    p
}

fn needed(items: Vec<PriceItem>) -> PricesNeeded {
    PricesNeeded {
        market: MarketCode::Ct,
        items,
    }
}

fn offer_json(seller: &str, price: &str, foil: bool) -> Value {
    json!({"seller": seller, "price": price, "condition": "NM", "language": "EN", "foil": foil, "quantity": 1})
}

fn row_of(listing_id: i64, price: Option<&str>, offers: i64) -> PriceRow {
    PriceRow {
        listing_id,
        price: price.map(str::to_owned),
        offers,
        cm_product_id: None,
        ct_blueprint_id: None,
    }
}

const CHALLENGE: &str = "Cardmarket asks you to confirm you're human: complete the check in the Cardmarket tab, then sync again.";

#[tokio::test]
async fn reads_a_blueprint_once_for_every_condition_language_and_foil_of_it() {
    let nm = price_item(1001, |p| p.item.ct_blueprint_id = Some(7));
    let foil = price_item(1002, |p| {
        p.foil = true;
        p.item.ct_blueprint_id = Some(7);
    });
    let mut agent = FakeAgent::new().queue(
        "readOffers",
        [ok(json!([
            offer_json("ctshop", "0.10", false),
            offer_json("other", "0.80", false),
            offer_json("other", "2.50", true)
        ]))],
    );
    let out = read_prices(
        MarketCode::Ct,
        &mut agent,
        &needed(vec![nm, foil]),
        Some("CtShop"),
    )
    .await
    .unwrap();
    assert_eq!(
        agent.seen,
        [json!({
            "cmd": "readOffers", "blueprintId": 7, "seller": "CtShop",
            "wants": [
                {"condition": "NM", "language": "EN", "foil": false, "sealed": false},
                {"condition": "NM", "language": "EN", "foil": true, "sealed": false},
            ],
        })]
    );
    assert_eq!(
        out.rows,
        vec![row_of(1001, Some("0.80"), 1), row_of(1002, Some("2.50"), 1)]
    );
}

#[tokio::test]
async fn finds_a_missing_blueprint_and_leaves_out_unknown_games_failed_reads_and_unfound_items() {
    let learned = price_item(2001, |p| {
        p.item = pokemon(|i| {
            i.name = "Pikachu".into();
            i.set_code = "ssh".into();
            i.collector_number = "65".into();
        })
    });
    let unknown_game = price_item(2002, |p| {
        p.item.ct_blueprint_id = Some(5);
        p.item.game = "nogame".into();
    });
    let failing = price_item(2003, |p| p.item.ct_blueprint_id = Some(6));
    let unfound = price_item(2004, |p| p.item = booster_box());
    let mut agent = FakeAgent::new()
        .queue("findBlueprints", [ok(blueprints_answer())])
        .func("readOffers", |req| {
            if req["blueprintId"] == 6 {
                fail("refused")
            } else {
                ok(json!([offer_json("other", "30.00", false)]))
            }
        });
    let out = read_prices(
        MarketCode::Ct,
        &mut agent,
        &needed(vec![learned, unknown_game, failing, unfound]),
        Some("CtShop"),
    )
    .await
    .unwrap();
    let mut learned_row = row_of(2001, Some("30.00"), 1);
    learned_row.ct_blueprint_id = Some(129150);
    assert_eq!(out.rows, vec![learned_row]);
    // the ones left out come back with why, in the order asked; a failed lookup with the closest rows
    let why: Vec<(i64, &str)> = out
        .unresolved
        .iter()
        .map(|u| (u.listing_id, u.reason.as_str()))
        .collect();
    assert_eq!(
        why,
        [
            (
                2002,
                "game not known on CardTrader (CT_GAMES in cardtrader/format.ts)"
            ),
            (2003, "offers unreadable (refused)"),
            (
                2004,
                "no certain CardTrader blueprint (several: Evolving Skies)"
            ),
        ]
    );
    assert!(!out.unresolved[2].candidates.as_ref().unwrap().is_empty());
    assert!(out.unresolved[0].candidates.is_none());
    // two came with their blueprint, one was looked up now, one could not be
    assert_eq!(
        out.lookups,
        LookupCount {
            known: 2,
            found: 1,
            missing: 1
        }
    );
}

#[tokio::test]
async fn prices_stop_on_cloudflares_check() {
    let mut agent = FakeAgent::new().queue("readOffers", [fail(CHALLENGE)]);
    let out = read_prices(
        MarketCode::Ct,
        &mut agent,
        &needed(vec![price_item(1, |p| p.item.ct_blueprint_id = Some(1))]),
        Some("x"),
    )
    .await
    .unwrap();
    assert!(out.rows.is_empty());
    assert!(out
        .stop
        .unwrap()
        .to_string()
        .contains("confirm you're human"));
}

#[tokio::test]
async fn prices_stop_when_the_market_says_not_logged_in_handing_back_the_rows_already_read() {
    let items: Vec<PriceItem> = (1..=3)
        .map(|id| price_item(3000 + id, |p| p.item.ct_blueprint_id = Some(id)))
        .collect();
    let mut agent = FakeAgent::new().func("readOffers", |req| {
        if req["blueprintId"] == 2 {
            fail("Not logged in to CardTrader: log in on www.cardtrader.com, then sync again.")
        } else {
            ok(json!([offer_json("other", "1.00", false)]))
        }
    });
    let out = read_prices(MarketCode::Ct, &mut agent, &needed(items), Some("Shop"))
        .await
        .unwrap();
    assert_eq!(agent.seen.len(), 2);
    assert_eq!(out.rows, vec![row_of(3001, Some("1.00"), 1)]);
    assert!(out
        .stop
        .unwrap()
        .to_string()
        .to_lowercase()
        .contains("not logged in"));
}

#[tokio::test]
async fn prices_stop_after_the_first_3_group_reads_all_fail_with_the_last_error() {
    let items: Vec<PriceItem> = (1..=4)
        .map(|id| price_item(4000 + id, |p| p.item.ct_blueprint_id = Some(id)))
        .collect();
    let mut agent = FakeAgent::new().func("readOffers", |req| {
        fail(&format!("broke {}", req["blueprintId"]))
    });
    let out = read_prices(MarketCode::Ct, &mut agent, &needed(items), Some("Shop"))
        .await
        .unwrap();
    assert_eq!(agent.seen.len(), 3);
    assert!(out.rows.is_empty());
    assert!(out.stop.unwrap().to_string().contains("broke 3"));
}

#[tokio::test]
async fn prices_have_no_breaker_once_a_read_succeeded() {
    let items: Vec<PriceItem> = (1..=5)
        .map(|id| price_item(5000 + id, |p| p.item.ct_blueprint_id = Some(id)))
        .collect();
    let mut agent = FakeAgent::new().func("readOffers", |req| {
        if req["blueprintId"] != 1 {
            fail("broke")
        } else {
            ok(json!([offer_json("other", "1.00", false)]))
        }
    });
    let out = read_prices(MarketCode::Ct, &mut agent, &needed(items), Some("Shop"))
        .await
        .unwrap();
    assert_eq!(out.rows.len(), 1);
    assert!(out.stop.is_none());
    assert_eq!(out.unresolved.len(), 4);
}

#[tokio::test]
async fn prices_read_the_sellers_name_when_it_is_not_given() {
    let mut agent = FakeAgent::new().queue("whoami", [whoami("CtShop")]).queue(
        "readOffers",
        [ok(json!([
            offer_json("ctshop", "0.10", false),
            offer_json("other", "0.80", false)
        ]))],
    );
    let out = read_prices(
        MarketCode::Ct,
        &mut agent,
        &needed(vec![price_item(1, |p| p.item.ct_blueprint_id = Some(7))]),
        None,
    )
    .await
    .unwrap();
    assert_eq!(agent.cmds(), ["whoami", "readOffers"]);
    assert_eq!(agent.seen[1]["seller"], "CtShop");
    assert_eq!(out.rows, vec![row_of(1, Some("0.80"), 1)]);
}

#[tokio::test]
async fn seller_name_is_whoamis_username_and_not_logged_in_is_the_markets_error() {
    let mut shop = FakeAgent::new().queue("whoami", [whoami("Shop")]);
    assert_eq!(
        seller_name(MarketCode::Cm, &mut shop).await.unwrap(),
        "Shop"
    );
    for (market, text) in [
        (MarketCode::Cm, "Not logged in to Cardmarket"),
        (MarketCode::Ct, "Not logged in to CardTrader"),
    ] {
        let mut none = FakeAgent::new().queue("whoami", [ok(json!({"username": null}))]);
        let err = seller_name(market, &mut none).await.unwrap_err();
        assert!(err.to_string().starts_with(text), "{err}");
    }
}

// ---- import CSV -----------------------------------------------------------------------------------------------------

#[test]
fn the_import_csv_has_a_header_crlf_ends_quoted_values_and_the_listings_tag() {
    use ledger::sync::cardtrader::format::build_import_csv;
    let c = change(|c| {
        c.quantity = 2;
        c.price = "12.5".into();
        c.item.name = "Jace, \"the\" Mind Sculptor".into();
        c.item.language = "IT".into();
        c.item.foil = true;
    });
    let csv = build_import_csv(std::slice::from_ref(&c)).unwrap();
    assert_eq!(
        csv,
        format!(
            "blueprint_id,mkm_id,expansion_code,collector_number,name,quantity,price,condition,language,foil,user_data_field\r\n\
             ,576041,mh2,138,\"Jace, \"\"the\"\" Mind Sculptor\",2,12.50,Near Mint,it,true,cardledger:{}\r\n",
            c.listing_id
        )
    );
    let bad = change(|c| c.price = "0".into());
    assert_eq!(
        build_import_csv(&[bad]).unwrap_err().to_string(),
        "Invalid price \"0\"."
    );
}
