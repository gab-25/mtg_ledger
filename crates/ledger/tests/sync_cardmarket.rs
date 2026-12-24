//! The Cardmarket run, its pure parts, the product lookup and the prices phase (Cardmarket cases).
//! Ported from the extension's `cardmarket-plan.test.ts`, `cardmarket-lookup.test.ts`, `cardmarket-prices.test.ts` and
//! the Cardmarket part of `prices.test.ts`. The pages the extension's tests parse (HTML fixtures) are here as the JSON
//! the agent's parsers give for them (`tests/fixtures/cardmarket/`).

mod common;

use std::collections::HashMap;

use common::sync_plan::{change, item};
use ledger::sync::cardmarket::adapter::BULK_LOOKUP_MIN;
use ledger::sync::cardmarket::format::*;
use ledger::sync::cardmarket::lookup::*;
use ledger::sync::cardmarket::plan::*;
use ledger::sync::cardmarket::{self, resolve_products, CmCaches, CmProductLookup, NOT_LOGGED_IN};
use ledger::sync::fake::{fail, ok, FakeAgent};
use ledger::sync::matching::*;
use ledger::sync::prices_phase::read_prices;
use ledger::sync::session::AgentCall;
use ledger::sync::types::*;
use ledger::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

fn fixture<T: DeserializeOwned>(name: &str) -> T {
    let path = format!(
        "{}/tests/fixtures/cardmarket/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn search(name: &str) -> CmSearch {
    CmSearch {
        hits: 30,
        rows: fixture(name),
        complete: true,
    }
}

fn row(id: &str, f: impl FnOnce(&mut StockRow)) -> StockRow {
    let mut r = StockRow {
        market_listing_id: id.into(),
        cm_product_id: Some(576041),
        ct_blueprint_id: None,
        name: "Ragavan".into(),
        set_code: "MH2".into(),
        collector_number: "138".into(),
        condition: "NM".into(),
        language: "EN".into(),
        foil: false,
        quantity: Some(1),
        price: Some("10.00".into()),
    };
    f(&mut r);
    r
}

fn plain(id: &str) -> StockRow {
    row(id, |_| {})
}

fn failed(listing_id: i64, error: &str) -> ChangeResult {
    ChangeResult {
        listing_id,
        ok: false,
        error: Some(error.into()),
        ..Default::default()
    }
}

fn done(listing_id: i64, market_listing_id: &str) -> ChangeResult {
    ChangeResult {
        listing_id,
        ok: true,
        market_listing_id: Some(market_listing_id.into()),
        ..Default::default()
    }
}

// ---- splitPlan --------------------------------------------------------------------------------------------------

#[test]
fn split_plan_groups_by_game_and_fails_what_cardmarket_cant_take() {
    let fine = change(|_| {});
    let no_product = change(|c| c.item.cm_product_id = None);
    let no_name = change(|c| {
        c.item.cm_product_id = None;
        c.item.name = String::new();
    });
    let unknown_game = change(|c| c.item.game = "nope".into());
    let never_published = change(|c| c.action = PlanAction::Delete);
    let remove = change(|c| {
        c.action = PlanAction::Delete;
        c.market_listing_id = "5".into();
    });
    let poke = change(|c| c.item.game = "pokemon".into());
    let (work, failed_) = split_plan(&[
        fine.clone(),
        no_product.clone(),
        no_name.clone(),
        unknown_game.clone(),
        never_published.clone(),
        remove.clone(),
        poke.clone(),
    ]);
    let grouped: Vec<(String, Vec<i64>)> = work
        .iter()
        .map(|w| {
            (
                w.game.clone(),
                w.changes.iter().map(|c| c.listing_id).collect(),
            )
        })
        .collect();
    assert_eq!(
        grouped,
        vec![
            (
                "mtg".to_owned(),
                vec![fine.listing_id, no_product.listing_id, remove.listing_id]
            ),
            ("pokemon".to_owned(), vec![poke.listing_id]),
        ]
    );
    assert_eq!(
        failed_
            .iter()
            .map(|f| (f.listing_id, f.ok))
            .collect::<Vec<_>>(),
        vec![
            (no_name.listing_id, false),
            (unknown_game.listing_id, false),
            (never_published.listing_id, true)
        ]
    );
    assert_eq!(
        failed_[0].error.as_deref(),
        Some("no Cardmarket product for this item")
    );
}

#[test]
fn split_plan_keeps_the_old_refusal_for_a_create_without_a_set_code() {
    let no_set = change(|c| {
        c.item.cm_product_id = None;
        c.item.set_code = String::new();
    });
    assert_eq!(
        split_plan(std::slice::from_ref(&no_set)).1,
        vec![failed(
            no_set.listing_id,
            "no Cardmarket product for this item"
        )]
    );
}

#[test]
fn split_plan_fails_variants_before_any_search() {
    let v = change(|c| {
        c.item.cm_product_id = None;
        c.item.variant = "etched".into();
    });
    assert_eq!(
        split_plan(std::slice::from_ref(&v)).1,
        vec![failed(
            v.listing_id,
            "no certain Cardmarket product (variant)"
        )]
    );
}

// ---- bulk batches -----------------------------------------------------------------------------------------------

#[test]
fn bulk_batches_are_cut_at_100() {
    let creates: Vec<PlanChange> = (0..101)
        .map(|i| change(|c| c.item.cm_product_id = Some(1000 + i)))
        .collect();
    let (batches, held) = plan_batches(&creates);
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [100, 1]);
    assert_eq!(batches.concat(), creates);
    assert!(held.is_empty());
}

#[test]
fn the_second_of_two_identical_creates_is_held_and_other_conditions_are_kept() {
    let a = change(|c| c.price = "5".into());
    let b = change(|c| c.price = "5.00".into());
    let ex = change(|c| {
        c.price = "5".into();
        c.item.condition = "EX".into();
    });
    let (batches, held) = plan_batches(&[a.clone(), b.clone(), ex.clone()]);
    assert_eq!(batches, vec![vec![a, ex]]);
    assert_eq!(held, vec![failed(b.listing_id, HELD_IDENTICAL)]);
}

#[test]
fn a_bulk_row_takes_at_most_32_copies() {
    let c = change(|c| {
        c.quantity = 40;
        c.price = "3".into();
        c.comment = "c".into();
        c.item.foil = true;
    });
    assert_eq!(
        serde_json::to_value(bulk_row_of(&c)).unwrap(),
        json!({"productId": 576041, "quantity": 32, "price": "3", "language": "EN", "condition": "NM",
               "foil": true, "comment": "c"})
    );
}

#[test]
fn each_create_gets_its_own_new_article_from_the_answer() {
    let nm = change(|c| {
        c.price = "99".into();
        c.item.cm_product_id = Some(778509);
    });
    let ex = change(|c| {
        c.price = "99".into();
        c.item.cm_product_id = Some(778509);
        c.item.condition = "EX".into();
    });
    let big = change(|c| {
        c.quantity = 40;
        c.price = "1".into();
        c.item.cm_product_id = Some(6061);
    });
    let answer = [
        row("12", |r| {
            r.cm_product_id = Some(778509);
            r.condition = "EX".into();
            r.price = Some("99.00".into());
        }),
        row("11", |r| {
            r.cm_product_id = Some(778509);
            r.price = Some("99.00".into());
        }),
        row("13", |r| {
            r.cm_product_id = Some(6061);
            r.quantity = Some(32);
            r.price = Some("1.00".into());
        }),
    ];
    let expected: HashMap<i64, String> = [
        (nm.listing_id, "11".to_owned()),
        (ex.listing_id, "12".to_owned()),
        (big.listing_id, "13".to_owned()),
    ]
    .into();
    assert_eq!(assign_answer(&[nm, ex, big], &answer), expected);
}

#[test]
fn bulk_fields_check_each_row_and_build_the_posted_fields() {
    let r = bulk_row_of(&change(|c| {
        c.price = "3".into();
        c.item.foil = true;
    }));
    let fields = bulk_fields(std::slice::from_ref(&r)).unwrap();
    let pairs: Vec<(&str, &str)> = fields
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("idProduct[0]", "576041"),
            ("idLanguage[0]", "1"),
            ("idCondition[0]", "2"),
            ("comments[0]", ""),
            ("amount[0]", "1"),
            ("price[0]", "3.00"),
            ("isFoil[0]", "on"),
        ]
    );
    let bad = |f: &dyn Fn(&mut BulkRow)| {
        let mut r = r.clone();
        f(&mut r);
        bulk_fields(&[r]).unwrap_err().to_string()
    };
    assert_eq!(
        bad(&|r| r.language = "XX".into()),
        "Language \"XX\" is not known on Cardmarket."
    );
    assert_eq!(
        bad(&|r| r.condition = "ZZ".into()),
        "Condition \"ZZ\" is not known on Cardmarket."
    );
    assert_eq!(bad(&|r| r.price = "0".into()), "Invalid price \"0\".");
    assert_eq!(bad(&|r| r.price = "abc".into()), "Invalid price \"abc\".");
    assert_eq!(
        bad(&|r| r.quantity = 33),
        "A bulk listing row takes at most 32 copies (got 33)."
    );
    assert_eq!(
        bad(&|r| r.quantity = 0),
        "A bulk listing row takes at least 1 copy (got 0)."
    );
}

// ---- reconcile --------------------------------------------------------------------------------------------------

fn before() -> Vec<StockRow> {
    vec![plain("1"), row("2", |r| r.quantity = Some(4)), plain("3")]
}

fn no_notes() -> HashMap<i64, String> {
    HashMap::new()
}

fn no_assigned() -> HashMap<i64, String> {
    HashMap::new()
}

fn recon(changes: &[PlanChange], after: &[StockRow]) -> Vec<ChangeResult> {
    reconcile(changes, &before(), after, &no_notes(), &no_assigned())
}

fn ok_ids(results: &[ChangeResult]) -> Vec<(bool, Option<String>)> {
    results
        .iter()
        .map(|r| (r.ok, r.market_listing_id.clone()))
        .collect()
}

#[test]
fn reconcile_finds_created_articles_among_the_new_ones_and_checks_updates_and_deletes() {
    let create = change(|c| {
        c.quantity = 2;
        c.price = "12.5".into();
    });
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 3;
        c.price = "10".into();
    });
    let remove = change(|c| {
        c.action = PlanAction::Delete;
        c.market_listing_id = "3".into();
    });
    let after = [
        plain("1"),
        row("2", |r| r.quantity = Some(3)),
        row("9", |r| {
            r.quantity = Some(2);
            r.price = Some("12.50".into());
        }),
    ];
    assert_eq!(
        recon(&[create.clone(), update.clone(), remove.clone()], &after),
        vec![
            done(create.listing_id, "9"),
            done(update.listing_id, "2"),
            done(remove.listing_id, "3"),
        ]
    );
}

#[test]
fn reconcile_fails_what_doesnt_show_up_with_cardmarkets_message() {
    let create = change(|c| c.item.foil = true);
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 3;
    });
    let remove = change(|c| {
        c.action = PlanAction::Delete;
        c.market_listing_id = "3".into();
    });
    let notes: HashMap<i64, String> = [(
        create.listing_id,
        "Cardmarket did not list product 576041: bad price".to_owned(),
    )]
    .into();
    let out = reconcile(
        &[create, update, remove],
        &before(),
        &before(),
        &notes,
        &no_assigned(),
    );
    assert_eq!(
        out.iter()
            .map(|r| (r.ok, r.error.as_deref().unwrap()))
            .collect::<Vec<_>>(),
        vec![
            (false, "not found on Cardmarket after listing it (Cardmarket did not list product 576041: bad price)"),
            (false, "Cardmarket shows 4 at 10.00 after the edit"),
            (false, "still on Cardmarket after the removal"),
        ]
    );
}

#[test]
fn reconcile_takes_a_creates_article_from_the_bulk_answer_and_never_a_merge_into_an_existing_one() {
    let listed = change(|c| {
        c.quantity = 2;
        c.price = "12.5".into();
    });
    let merged = change(|c| c.price = "10".into());
    let after = [
        row("1", |r| r.quantity = Some(2)),
        row("2", |r| r.quantity = Some(4)),
        plain("3"),
        row("9", |r| {
            r.quantity = Some(2);
            r.price = Some("12.50".into());
        }),
    ];
    let assigned: HashMap<i64, String> = [
        (listed.listing_id, "9".to_owned()),
        (merged.listing_id, "1".to_owned()),
    ]
    .into();
    assert_eq!(
        reconcile(
            &[listed.clone(), merged.clone()],
            &before(),
            &after,
            &no_notes(),
            &assigned
        ),
        vec![
            done(listed.listing_id, "9"),
            failed(
                merged.listing_id,
                "merged into an existing Cardmarket article"
            ),
        ]
    );
}

#[test]
fn reconcile_checks_the_answered_article_in_the_stock_read_afterwards() {
    let c = change(|c| {
        c.quantity = 2;
        c.price = "12.5".into();
    });
    let mut after = before();
    after.push(row("9", |r| r.price = Some("12.50".into())));
    let assigned: HashMap<i64, String> = [(c.listing_id, "9".to_owned())].into();
    assert_eq!(
        reconcile(
            std::slice::from_ref(&c),
            &before(),
            &after,
            &no_notes(),
            &assigned
        ),
        vec![failed(
            c.listing_id,
            "Cardmarket shows 1 at 12.50 after the edit"
        )]
    );
}

#[test]
fn reconcile_never_gives_a_create_without_an_answer_the_article_answered_for_another_create() {
    let lost = change(|c| c.price = "12.5".into());
    let answered = change(|c| {
        c.price = "12.5".into();
        c.comment = "other stack".into();
    });
    let mut after = before();
    after.push(row("9", |r| r.price = Some("12.50".into())));
    let assigned: HashMap<i64, String> = [(answered.listing_id, "9".to_owned())].into();
    let out = reconcile(&[lost, answered], &before(), &after, &no_notes(), &assigned);
    assert_eq!(ok_ids(&out), [(false, None), (true, Some("9".to_owned()))]);
}

#[test]
fn reconcile_gives_creates_of_one_card_at_different_prices_the_article_with_their_own_price() {
    let five = change(|c| c.price = "5".into());
    let six = change(|c| c.price = "6".into());
    let mut after = before();
    after.push(row("9", |r| r.price = Some("6.00".into())));
    after.push(row("10", |r| r.price = Some("5.00".into())));
    assert_eq!(
        ok_ids(&recon(&[five, six], &after)),
        [(true, Some("10".to_owned())), (true, Some("9".to_owned()))]
    );
}

#[test]
fn reconcile_rescues_a_create_whose_answer_was_lost() {
    let c = change(|c| {
        c.quantity = 2;
        c.price = "12.5".into();
    });
    let mut after = before();
    after.push(row("9", |r| {
        r.quantity = Some(2);
        r.price = Some("12.50".into());
    }));
    let notes: HashMap<i64, String> = [(c.listing_id, "timeout".to_owned())].into();
    assert_eq!(
        reconcile(
            std::slice::from_ref(&c),
            &before(),
            &after,
            &notes,
            &no_assigned()
        ),
        vec![done(c.listing_id, "9")]
    );
}

#[test]
fn reconcile_follows_an_updated_article_cardmarket_replaced_and_never_gives_one_article_to_two_changes(
) {
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "1".into();
        c.price = "11".into();
    });
    let create_a = change(|c| c.price = "11".into());
    let after = [
        row("2", |r| r.quantity = Some(4)),
        plain("3"),
        row("7", |r| r.price = Some("11.00".into())),
    ];
    assert_eq!(
        ok_ids(&recon(&[create_a, update], &after)),
        [(false, None), (true, Some("7".to_owned()))]
    );
}

// ---- a fake Cardmarket agent ------------------------------------------------------------------------------------

const CHALLENGE: &str = "Cardmarket asks you to confirm you're human: complete the check in the Cardmarket tab, then sync again.";

#[derive(Default)]
struct Opts {
    no_login: bool,
    refuse: Option<&'static str>,
    /// This command answers Cloudflare's check.
    challenge: Option<&'static str>,
    orders: HashMap<String, Vec<String>>,
    searches: HashMap<String, CmSearch>,
    expansions: Vec<CmExpansionOption>,
    bulk: HashMap<i64, Vec<CmBulkRow>>,
    /// What a bulk post answers instead of listing its rows: `lost` lists them but answers a failure without rows.
    bulk_answer: Option<&'static str>,
    /// The "+" action fails (the "-" still works).
    refuse_top_up: bool,
    /// The stock read after the work fails.
    fail_after_read: bool,
    /// `readCommission` per order id ("throw": the read fails).
    commissions: HashMap<String, &'static str>,
}

/// A Cardmarket whose mtg stock follows the page actions (listing, edit, +/-).
struct CmAgent {
    o: Opts,
    calls: Vec<Value>,
    reads: usize,
    stock: Vec<StockRow>,
    next_id: i64,
}

fn fixed(price: &Value) -> String {
    let n: f64 = match price {
        Value::String(s) => s.parse().unwrap(),
        other => other.as_f64().unwrap(),
    };
    format!("{n:.2}")
}

fn order_json(id: &str, state: &str) -> Value {
    json!({
        "market_order_id": id, "state": state, "buyer_username": "", "buyer_name": "", "ship_name": "",
        "ship_street": "", "ship_zip": "", "ship_city": "", "ship_province": "", "ship_country": "",
        "ship_country_code": "", "ship_note": "", "shipping_method": "", "tracked": false,
        "tracking_code": "", "paid_at": null, "sent_at": null, "items_total": null, "shipping_cost": null,
        "market_fee": null, "total": null, "net": null, "currency": "EUR", "items": [],
    })
}

fn stock_json(r: &StockRow) -> Value {
    serde_json::to_value(r).unwrap()
}

impl CmAgent {
    fn new(o: Opts) -> Self {
        CmAgent {
            o,
            calls: Vec::new(),
            reads: 0,
            stock: vec![
                plain("1"),
                row("2", |r| r.quantity = Some(4)),
                row("3", |r| r.quantity = Some(2)),
            ],
            next_id: 8,
        }
    }

    fn cmds(&self) -> Vec<String> {
        self.calls
            .iter()
            .map(|c| c["cmd"].as_str().unwrap().to_owned())
            .collect()
    }

    fn of(&self, cmd: &str) -> Vec<&Value> {
        self.calls.iter().filter(|c| c["cmd"] == cmd).collect()
    }

    fn describe(&self) -> Vec<String> {
        self.calls
            .iter()
            .map(|c| {
                ["cmd", "game", "articleId", "delta", "state", "orderId"]
                    .iter()
                    .filter_map(|k| match &c[*k] {
                        Value::Null => None,
                        Value::String(s) if s.is_empty() => None,
                        Value::String(s) => Some(s.clone()),
                        other => Some(other.to_string()),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    fn new_row(&mut self, f: impl FnOnce(&mut StockRow)) -> StockRow {
        let id = self.next_id;
        self.next_id += 1;
        row(&id.to_string(), f)
    }
}

#[async_trait::async_trait]
impl AgentCall for CmAgent {
    async fn call(&mut self, req: Value) -> Result<Value> {
        self.calls.push(req.clone());
        let cmd = req["cmd"].as_str().unwrap().to_owned();
        if Some(cmd.as_str()) == self.o.refuse {
            return Err(Error::Source(format!("refused {cmd}")));
        }
        if Some(cmd.as_str()) == self.o.challenge {
            return Err(Error::Source(CHALLENGE.into()));
        }
        Ok(match cmd.as_str() {
            "whoami" => {
                json!({"username": if self.o.no_login { Value::Null } else { json!("LedgerShop") }})
            }
            "readStock" => {
                self.reads += 1;
                if self.o.fail_after_read && self.reads > 1 {
                    return Err(Error::Source("Cardmarket answered 503".into()));
                }
                if req["game"] == "mtg" {
                    Value::Array(self.stock.iter().map(stock_json).collect())
                } else {
                    json!([])
                }
            }
            "listArticle" => {
                let r = self.new_row(|r| {
                    r.cm_product_id = req["productId"].as_i64();
                    r.quantity = req["quantity"].as_i64();
                    r.price = Some(fixed(&req["price"]));
                    r.condition = req["condition"].as_str().unwrap().into();
                    r.language = req["language"].as_str().unwrap().into();
                    r.foil = req["foil"].as_bool().unwrap();
                });
                self.stock.push(r);
                json!({"message": "Your item(s) have been listed!"})
            }
            "bulkList" => {
                let rows = req["rows"].as_array().unwrap().clone();
                match self.o.bulk_answer {
                    Some("refused") => {
                        return Ok(
                            json!({"ok": false, "message": "Something went wrong", "rows": []}),
                        )
                    }
                    Some("merge") => {
                        let r = &rows[0];
                        for s in &mut self.stock {
                            if s.market_listing_id == "1" {
                                s.quantity =
                                    Some(s.quantity.unwrap() + r["quantity"].as_i64().unwrap());
                            }
                        }
                        let answered = row("1", |a| {
                            a.cm_product_id = r["productId"].as_i64();
                            a.quantity = r["quantity"].as_i64();
                            a.price = Some(fixed(&r["price"]));
                        });
                        return Ok(
                            json!({"ok": true, "message": "ok", "rows": [stock_json(&answered)]}),
                        );
                    }
                    _ => {}
                }
                let mut listed = Vec::new();
                for r in &rows {
                    listed.push(self.new_row(|a| {
                        a.cm_product_id = r["productId"].as_i64();
                        a.quantity = r["quantity"].as_i64();
                        a.price = Some(fixed(&r["price"]));
                        a.condition = r["condition"].as_str().unwrap().into();
                        a.language = r["language"].as_str().unwrap().into();
                        a.foil = r["foil"].as_bool().unwrap();
                    }));
                }
                self.stock.extend(listed.clone());
                if self.o.bulk_answer == Some("lost") {
                    return Ok(json!({"ok": false, "message": "timeout", "rows": []}));
                }
                json!({"ok": true, "message": "Your articles are on sale now.",
                       "rows": listed.iter().map(stock_json).collect::<Vec<_>>()})
            }
            "bulkExpansions" => serde_json::to_value(&self.o.expansions).unwrap(),
            "readBulkExpansion" => {
                let id = req["idExpansion"].as_i64().unwrap();
                serde_json::to_value(self.o.bulk.get(&id).cloned().unwrap_or_default()).unwrap()
            }
            "editArticle" => {
                for s in &mut self.stock {
                    if Some(s.market_listing_id.as_str()) == req["articleId"].as_str() {
                        s.price = Some(fixed(&req["price"]));
                        s.condition = req["condition"].as_str().unwrap().into();
                    }
                }
                json!({"message": null})
            }
            "changeAmount" => {
                let delta = req["delta"].as_i64().unwrap();
                if self.o.refuse_top_up && delta > 0 {
                    return Err(Error::Source("refused +".into()));
                }
                for s in &mut self.stock {
                    if Some(s.market_listing_id.as_str()) == req["articleId"].as_str() {
                        s.quantity = Some(s.quantity.unwrap() + delta);
                    }
                }
                self.stock.retain(|s| s.quantity.unwrap() > 0);
                json!({"message": null})
            }
            "listOrders" => {
                let key = format!(
                    "{}:{}",
                    req["game"].as_str().unwrap(),
                    req["state"].as_str().unwrap()
                );
                json!(self.o.orders.get(&key).cloned().unwrap_or_default())
            }
            "searchProducts" => {
                let name = req["name"].as_str().unwrap();
                match self.o.searches.get(name) {
                    Some(found) => serde_json::to_value(found).unwrap(),
                    None => return Err(Error::Source(format!("no search for {name}"))),
                }
            }
            "readOrder" => order_json(
                req["orderId"].as_str().unwrap(),
                req["state"].as_str().unwrap(),
            ),
            "readCommission" => match self.o.commissions.get(req["orderId"].as_str().unwrap()) {
                Some(&"throw") => return Err(Error::Source("page failed".into())),
                Some(fee) => json!(fee),
                None => Value::Null,
            },
            _ => Value::Null,
        })
    }
}

fn plan_of(changes: Vec<PlanChange>) -> Plan {
    Plan {
        market: MarketCode::Cm,
        games: None,
        changes,
        unpriced: None,
        fees_wanted: None,
    }
}

fn games(slugs: &[&str]) -> Vec<String> {
    slugs.iter().map(|s| (*s).to_owned()).collect()
}

async fn run_with(
    agent: &mut CmAgent,
    changes: Vec<PlanChange>,
    games: &[&str],
) -> (Result<()>, MarketRunOutput) {
    let mut out = MarketRunOutput::default();
    let result = cardmarket::run(agent, &plan_of(changes), &self::games(games), &mut out).await;
    (result, out)
}

fn results_of(results: &[ChangeResult], ids: &[i64]) -> Vec<ChangeResult> {
    results
        .iter()
        .filter(|r| ids.contains(&r.listing_id))
        .cloned()
        .collect()
}

// ---- runCardmarket ----------------------------------------------------------------------------------------------

#[tokio::test]
async fn reads_the_stock_applies_each_change_with_its_page_action_reads_it_again_then_the_orders_of_every_game(
) {
    let create = change(|c| {
        c.quantity = 2;
        c.price = "10".into();
    });
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 3;
        c.price = "9".into();
    });
    let remove = change(|c| {
        c.action = PlanAction::Delete;
        c.market_listing_id = "3".into();
    });
    let gone = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "77".into();
        c.quantity = 1;
    });
    let mut agent = CmAgent::new(Opts {
        orders: [
            (
                "mtg:Paid".to_owned(),
                vec!["11".to_owned(), "12".to_owned()],
            ),
            (
                "mtg:Sent".to_owned(),
                vec!["12".to_owned(), "13".to_owned()],
            ),
        ]
        .into(),
        ..Default::default()
    });
    let (result, out) = run_with(
        &mut agent,
        vec![create.clone(), update.clone(), remove.clone(), gone.clone()],
        &["mtg", "pokemon", "unknown"],
    )
    .await;
    result.unwrap();
    assert_eq!(
        agent.describe(),
        [
            "whoami",
            "readStock mtg",
            "editArticle mtg 2",
            "changeAmount mtg 2 -1",
            "changeAmount mtg 3 -2",
            "bulkList mtg",
            "readStock mtg",
            "readStock pokemon",
            "listOrders mtg Paid",
            "readOrder mtg paid 11",
            "readOrder mtg paid 12",
            "listOrders mtg Sent",
            "readOrder mtg sent 13",
            "listOrders pokemon Paid",
            "listOrders pokemon Sent",
        ]
    );
    let bulk = &agent.calls[5]["rows"][0];
    assert_eq!(bulk["productId"], 576041);
    assert_eq!(bulk["quantity"], 2);
    assert_eq!(bulk["price"], "10");
    assert_eq!(bulk["language"], "EN");
    assert_eq!(bulk["condition"], "NM");
    assert_eq!(bulk["foil"], false);
    assert_eq!(agent.calls[2]["copies"], 4);
    assert_eq!(agent.calls[2]["price"], "9");
    assert_eq!(out.handle.as_deref(), Some("LedgerShop"));
    assert_eq!(
        out.results,
        vec![
            done(create.listing_id, "8"),
            done(update.listing_id, "2"),
            done(remove.listing_id, "3"),
            ChangeResult {
                market_listing_id: Some("77".into()),
                ..failed(
                    gone.listing_id,
                    "article not on Cardmarket anymore (article not in the Cardmarket offers)"
                )
            },
        ]
    );
    assert_eq!(
        out.stock
            .unwrap()
            .iter()
            .map(|s| (s.market_listing_id.clone(), s.quantity))
            .collect::<Vec<_>>(),
        [
            ("1".to_owned(), Some(1)),
            ("2".to_owned(), Some(3)),
            ("8".to_owned(), Some(2))
        ]
    );
    assert_eq!(
        out.orders
            .unwrap()
            .iter()
            .map(|o| (o.market_order_id.clone(), o.state))
            .collect::<Vec<_>>(),
        [
            ("11".to_owned(), OrderState::Paid),
            ("12".to_owned(), OrderState::Paid),
            ("13".to_owned(), OrderState::Sent)
        ]
    );
}

#[tokio::test]
async fn keeps_going_when_an_action_is_refused_and_reports_why() {
    let create = change(|_| {});
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "1".into();
        c.quantity = 1;
        c.price = "12".into();
    });
    let mut agent = CmAgent::new(Opts {
        refuse: Some("bulkList"),
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![create, update], &[]).await;
    result.unwrap();
    assert_eq!(
        out.results
            .iter()
            .map(|r| (r.ok, r.error.as_deref()))
            .collect::<Vec<_>>(),
        [
            (
                false,
                Some("not found on Cardmarket after listing it (refused bulkList)")
            ),
            (true, None)
        ]
    );
}

#[tokio::test]
async fn stops_when_the_tab_is_not_logged_in() {
    let mut agent = CmAgent::new(Opts {
        no_login: true,
        ..Default::default()
    });
    let (result, _) = run_with(&mut agent, vec![], &["mtg"]).await;
    assert_eq!(result.unwrap_err().to_string(), NOT_LOGGED_IN);
    assert_eq!(agent.calls.len(), 1);
}

fn bolt_search() -> CmSearch {
    CmSearch {
        hits: 84,
        rows: fixture("search-lightning-bolt"),
        complete: true,
    }
}

fn box_search() -> CmSearch {
    search("search-evolving-skies-booster-box")
}

fn no_hits() -> CmSearch {
    CmSearch {
        hits: 0,
        rows: vec![],
        complete: true,
    }
}

fn searches(
    entries: impl IntoIterator<Item = (&'static str, CmSearch)>,
) -> HashMap<String, CmSearch> {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
}

fn bolt_item(c: &mut PlanChange) {
    c.item.cm_product_id = None;
    c.item.name = "Lightning Bolt".into();
    c.item.set_name = "Magic 2011".into();
    c.item.collector_number = "149".into();
}

#[tokio::test]
async fn finds_the_product_of_a_create_once_per_name_and_reports_it() {
    let a = change(bolt_item);
    let b = change(|c| {
        bolt_item(c);
        c.item.cm_expansion_name = Some("Magic 2011".into());
        c.item.foil = true;
    });
    let mut agent = CmAgent::new(Opts {
        searches: searches([("Lightning Bolt", bolt_search())]),
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![a.clone(), b.clone()], &[]).await;
    result.unwrap();
    assert_eq!(agent.of("searchProducts").len(), 1);
    let listed: Vec<i64> = agent
        .of("bulkList")
        .iter()
        .flat_map(|c| c["rows"].as_array().unwrap())
        .map(|r| r["productId"].as_i64().unwrap())
        .collect();
    assert_eq!(listed, [241866, 241866]);
    assert_eq!(
        out.results,
        vec![
            ChangeResult {
                cm_product_id: Some(241866),
                cm_expansion_name: Some("Magic 2011".into()),
                ..done(a.listing_id, "8")
            },
            ChangeResult {
                cm_product_id: Some(241866),
                ..done(b.listing_id, "9")
            },
        ]
    );
    assert_eq!(
        out.lookups,
        Some(LookupCount {
            known: 0,
            found: 2,
            missing: 0
        })
    );
}

#[tokio::test]
async fn uses_the_product_a_create_carries_without_any_lookup_and_never_reports_it_back() {
    let known = change(|c| {
        bolt_item(c);
        c.item.cm_product_id = Some(241866);
    });
    let missing = change(|c| {
        c.item.cm_product_id = None;
        c.item.name = "Nothing Like It".into();
        c.item.set_name = "Magic 2011".into();
        c.item.collector_number = "1".into();
    });
    let mut agent = CmAgent::new(Opts {
        searches: searches([("Nothing Like It", no_hits())]),
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![known.clone(), missing.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        agent
            .of("searchProducts")
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Nothing Like It"]
    );
    assert_eq!(
        results_of(&out.results, &[known.listing_id]),
        vec![done(known.listing_id, "8")]
    );
    assert!(!results_of(&out.results, &[missing.listing_id])[0].ok);
    assert_eq!(
        out.lookups,
        Some(LookupCount {
            known: 1,
            found: 0,
            missing: 1
        })
    );
}

#[tokio::test]
async fn lists_nothing_on_a_doubtful_match() {
    // Only the numbered rows: with a number-less "Lightning Bolt" around, rule 3 would not even be tried.
    let mut numbered = bolt_search();
    numbered.rows.retain(|r| !r.number.is_empty());
    let c = change(|c| {
        c.item.cm_product_id = None;
        c.item.name = "Lightning Bolt".into();
        c.item.set_name = "x".into();
        c.item.collector_number = "141".into();
    });
    let mut agent = CmAgent::new(Opts {
        searches: searches([("Lightning Bolt", numbered)]),
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![c.clone()], &[]).await;
    result.unwrap();
    assert_eq!(out.results.len(), 1);
    assert_eq!(out.results[0].listing_id, c.listing_id);
    assert!(!out.results[0].ok);
    assert_eq!(
        out.results[0].error.as_deref(),
        Some("no certain Cardmarket product (several: Masters 25, The List, Ravnica: Cluedo Edition)")
    );
    // the closest products go with the failure: the item's number first
    let candidates = out.results[0].candidates.as_ref().unwrap();
    assert_eq!(
        candidates.iter().map(|x| x.id).collect::<Vec<_>>(),
        [319044, 568840, 752712, 241866, 826124].map(Some)
    );
    assert_eq!(
        candidates[0],
        Candidate {
            name: "Lightning Bolt".into(),
            expansion: "Masters 25".into(),
            number: "141".into(),
            id: Some(319044)
        }
    );
    assert!(agent.of("bulkList").is_empty());
}

#[tokio::test]
async fn sealed_duplicates_are_not_listed() {
    let s = change(|c| {
        c.item.cm_product_id = None;
        c.item.game = "pokemon".into();
        c.item.kind = "sealed".into();
        c.item.name = "Evolving Skies Booster Box".into();
        c.item.set_code = "swsh7".into();
        c.item.set_name = "Evolving Skies".into();
        c.item.collector_number = String::new();
    });
    let mut agent = CmAgent::new(Opts {
        searches: searches([("Evolving Skies Booster Box", box_search())]),
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![s.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        agent.of("searchProducts"),
        [
            &json!({"cmd": "searchProducts", "game": "pokemon", "name": "Evolving Skies Booster Box"})
        ]
    );
    assert_eq!(out.results.len(), 1);
    assert_eq!(out.results[0].listing_id, s.listing_id);
    assert!(!out.results[0].ok);
    assert_eq!(
        out.results[0].error.as_deref(),
        Some("no certain Cardmarket product (several: Evolving Skies)")
    );
    assert!(agent.of("bulkList").is_empty());
}

#[tokio::test]
async fn fails_the_creates_of_a_name_whose_search_fails_searching_it_once() {
    let a = change(bolt_item);
    let b = change(|c| {
        bolt_item(c);
        c.item.name = "lightning  bolt".into();
    });
    let mut agent = CmAgent::new(Opts {
        refuse: Some("searchProducts"),
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![a.clone(), b.clone()], &[]).await;
    result.unwrap();
    assert_eq!(agent.of("searchProducts").len(), 1);
    let error = "Cardmarket search failed (refused searchProducts)";
    assert_eq!(
        out.results,
        vec![failed(a.listing_id, error), failed(b.listing_id, error)]
    );
}

#[tokio::test]
async fn lists_the_creates_of_a_game_with_one_bulk_post_taking_their_articles_from_the_answer() {
    let a = change(|c| {
        c.quantity = 1;
        c.price = "5".into();
        c.item.cm_product_id = Some(101);
    });
    let b = change(|c| {
        c.quantity = 2;
        c.price = "6".into();
        c.item.cm_product_id = Some(102);
    });
    let c3 = change(|c| {
        c.quantity = 1;
        c.price = "7".into();
        c.item.cm_product_id = Some(103);
        c.item.foil = true;
    });
    let mut agent = CmAgent::new(Opts::default());
    let (result, out) = run_with(&mut agent, vec![a.clone(), b.clone(), c3.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        agent.describe(),
        [
            "whoami",
            "readStock mtg",
            "bulkList mtg",
            "readStock mtg",
            "listOrders mtg Paid",
            "listOrders mtg Sent"
        ]
    );
    assert_eq!(agent.calls[2]["rows"].as_array().unwrap().len(), 3);
    assert_eq!(
        out.results,
        vec![
            done(a.listing_id, "8"),
            done(b.listing_id, "9"),
            done(c3.listing_id, "10")
        ]
    );
}

fn blb() -> Vec<CmBulkRow> {
    fixture("bulk-listing-page")
}

fn bloomburrow() -> Vec<CmExpansionOption> {
    vec![CmExpansionOption {
        id: 5658,
        name: "Bloomburrow".into(),
    }]
}

/// Enough other Bloomburrow cards (unique names on the page) for the bulk lookup to be worth its page reads.
fn fillers(n: usize) -> Vec<PlanChange> {
    let rows = blb();
    rows.iter()
        .filter(|r| {
            !r.name.contains("(V.")
                && rows.iter().filter(|o| o.name == r.name).count() == 1
                && r.name != "Wear Down"
        })
        .take(n)
        .map(|r| {
            change(|c| {
                c.item.cm_product_id = None;
                c.item.name = r.name.clone();
                c.item.rarity = r.rarity.clone();
                c.item.set_code = "blb".into();
                c.item.set_name = "Bloomburrow".into();
            })
        })
        .collect()
}

fn wear_down(f: impl FnOnce(&mut PlanChange)) -> PlanChange {
    change(|c| {
        c.item.cm_product_id = None;
        c.item.name = "Wear Down".into();
        c.item.rarity = "Uncommon".into();
        c.item.set_code = "blb".into();
        c.item.set_name = "Bloomburrow".into();
        f(c);
    })
}

#[tokio::test]
async fn finds_unknown_products_in_the_expansions_bulk_listing_searching_only_what_it_cant_tell() {
    let wear = wear_down(|c| c.item.cm_expansion_name = Some("Bloomburrow".into()));
    let forest = change(|c| {
        c.item.cm_product_id = None;
        c.item.name = "Forest".into();
        c.item.set_code = "blb".into();
        c.item.set_name = "Bloomburrow".into();
        c.item.collector_number = "278".into();
    });
    let mut agent = CmAgent::new(Opts {
        expansions: bloomburrow(),
        bulk: [(5658, blb())].into(),
        searches: searches([("Forest", no_hits())]),
        ..Default::default()
    });
    let mut changes = vec![wear.clone(), forest.clone()];
    changes.extend(fillers(BULK_LOOKUP_MIN - 2));
    let (result, out) = run_with(&mut agent, changes, &[]).await;
    result.unwrap();
    assert_eq!(agent.of("bulkExpansions").len(), 1);
    assert_eq!(
        agent.of("readBulkExpansion"),
        [&json!({"cmd": "readBulkExpansion", "game": "mtg", "idExpansion": 5658})]
    );
    assert_eq!(
        agent.of("searchProducts"),
        [&json!({"cmd": "searchProducts", "game": "mtg", "name": "Forest"})]
    );
    let wear_id = blb()
        .iter()
        .find(|r| r.name == "Wear Down")
        .unwrap()
        .product_id;
    assert_eq!(
        results_of(&out.results, &[wear.listing_id, forest.listing_id]),
        vec![
            failed(
                forest.listing_id,
                "no certain Cardmarket product (none found)"
            ),
            ChangeResult {
                cm_product_id: Some(wear_id),
                ..done(wear.listing_id, "8")
            },
        ]
    );
}

#[tokio::test]
async fn reports_the_expansion_name_it_used_when_the_item_had_none_learned() {
    let wear = wear_down(|_| {});
    let mut agent = CmAgent::new(Opts {
        expansions: bloomburrow(),
        bulk: [(5658, blb())].into(),
        ..Default::default()
    });
    let mut changes = vec![wear.clone()];
    changes.extend(fillers(BULK_LOOKUP_MIN - 1));
    let (result, out) = run_with(&mut agent, changes, &[]).await;
    result.unwrap();
    let got = &results_of(&out.results, &[wear.listing_id])[0];
    assert!(got.ok);
    assert_eq!(got.cm_expansion_name.as_deref(), Some("Bloomburrow"));
}

#[tokio::test]
async fn searches_by_name_when_an_expansion_has_only_a_few_cards_to_find() {
    let few = fillers(3);
    let found = searches(few.iter().map(|c| {
        (
            Box::leak(c.item.name.clone().into_boxed_str()) as &'static str,
            no_hits(),
        )
    }));
    let mut agent = CmAgent::new(Opts {
        expansions: bloomburrow(),
        bulk: [(5658, blb())].into(),
        searches: found,
        ..Default::default()
    });
    let (result, _) = run_with(&mut agent, few, &[]).await;
    result.unwrap();
    assert!(agent.of("bulkExpansions").is_empty() && agent.of("readBulkExpansion").is_empty());
    assert_eq!(agent.of("searchProducts").len(), 3);
}

#[tokio::test]
async fn reads_the_commissions_the_backend_asks_for_after_the_orders_a_failed_fee_read_is_skipped()
{
    let mut agent = CmAgent::new(Opts {
        orders: [("mtg:Sent".to_owned(), vec!["13".to_owned()])].into(),
        commissions: [("13".to_owned(), "0.23"), ("15".to_owned(), "throw")].into(),
        ..Default::default()
    });
    let mut plan = plan_of(vec![]);
    plan.fees_wanted = Some(games(&["13", "14", "15"]));
    let mut out = MarketRunOutput::default();
    cardmarket::run(&mut agent, &plan, &games(&["mtg"]), &mut out)
        .await
        .unwrap();
    let described = agent.describe();
    assert_eq!(
        described[described.len() - 4..],
        [
            "readOrder mtg sent 13",
            "readCommission mtg 13",
            "readCommission mtg 14",
            "readCommission mtg 15"
        ]
    );
    assert_eq!(
        out.fees,
        Some(vec![FeeRow {
            market_order_id: "13".into(),
            market_fee: "0.23".into()
        }])
    );
    assert_eq!(out.orders.unwrap().len(), 1);
}

#[tokio::test]
async fn reads_no_commission_when_none_is_asked_and_uses_magics_pages_when_the_run_has_no_game() {
    let mut none = CmAgent::new(Opts::default());
    let (result, out) = run_with(&mut none, vec![], &[]).await;
    result.unwrap();
    assert!(none.of("readCommission").is_empty());
    assert_eq!(out.fees, Some(vec![]));
    let mut asked = CmAgent::new(Opts {
        commissions: [("7".to_owned(), "0.10")].into(),
        ..Default::default()
    });
    let mut plan = plan_of(vec![]);
    plan.fees_wanted = Some(games(&["7"]));
    cardmarket::run(&mut asked, &plan, &[], &mut MarketRunOutput::default())
        .await
        .unwrap();
    assert_eq!(asked.describe().last().unwrap(), "readCommission mtg 7");
}

#[tokio::test]
async fn stops_on_a_challenge_while_reading_a_commission() {
    let mut agent = CmAgent::new(Opts {
        challenge: Some("readCommission"),
        ..Default::default()
    });
    let mut plan = plan_of(vec![]);
    plan.fees_wanted = Some(games(&["1"]));
    let err = cardmarket::run(
        &mut agent,
        &plan,
        &games(&["mtg"]),
        &mut MarketRunOutput::default(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("confirm you're human"));
}

#[tokio::test]
async fn stops_the_whole_sync_when_cloudflare_challenges_a_request() {
    let a = change(|c| {
        c.price = "5".into();
        c.item.cm_product_id = Some(101);
    });
    let mut agent = CmAgent::new(Opts {
        challenge: Some("bulkList"),
        orders: [("mtg:Paid".to_owned(), vec!["11".to_owned()])].into(),
        ..Default::default()
    });
    let (result, _) = run_with(&mut agent, vec![a], &["mtg"]).await;
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("confirm you're human"));
    assert_eq!(agent.cmds(), ["whoami", "readStock", "bulkList"]);
}

#[tokio::test]
async fn trusts_the_stock_read_afterwards_over_a_lost_answer_and_reports_a_refused_batch() {
    let a = change(|c| {
        c.price = "5".into();
        c.item.cm_product_id = Some(101);
    });
    let mut lost = CmAgent::new(Opts {
        bulk_answer: Some("lost"),
        ..Default::default()
    });
    let (result, out) = run_with(&mut lost, vec![a.clone()], &[]).await;
    result.unwrap();
    assert_eq!(out.results, vec![done(a.listing_id, "8")]);

    let b = change(|c| {
        c.price = "5".into();
        c.item.cm_product_id = Some(101);
    });
    let mut refused = CmAgent::new(Opts {
        bulk_answer: Some("refused"),
        ..Default::default()
    });
    let (result, out) = run_with(&mut refused, vec![b.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        out.results,
        vec![failed(
            b.listing_id,
            "not found on Cardmarket after listing it (Something went wrong)"
        )]
    );
}

#[tokio::test]
async fn lists_32_copies_in_the_bulk_row_and_adds_the_rest_to_the_new_article() {
    let big = change(|c| {
        c.quantity = 40;
        c.price = "1".into();
        c.item.cm_product_id = Some(101);
    });
    let mut agent = CmAgent::new(Opts::default());
    let (result, out) = run_with(&mut agent, vec![big.clone()], &[]).await;
    result.unwrap();
    assert_eq!(agent.of("bulkList")[0]["rows"][0]["quantity"], 32);
    assert_eq!(
        agent.of("changeAmount"),
        [&json!({"cmd": "changeAmount", "game": "mtg", "articleId": "8", "delta": 8})]
    );
    assert_eq!(out.results, vec![done(big.listing_id, "8")]);
}

#[tokio::test]
async fn holds_an_identical_create_for_a_later_sync() {
    let a = change(|c| {
        c.price = "5".into();
        c.item.cm_product_id = Some(101);
    });
    let b = change(|c| {
        c.price = "5".into();
        c.item.cm_product_id = Some(101);
    });
    let mut agent = CmAgent::new(Opts::default());
    let (result, out) = run_with(&mut agent, vec![a.clone(), b.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        out.results,
        vec![
            failed(
                b.listing_id,
                "identical to another listing of this sync: listed by a later sync"
            ),
            done(a.listing_id, "8"),
        ]
    );
}

#[tokio::test]
async fn searches_a_card_the_expansions_extras_also_has() {
    let wear = wear_down(|_| {});
    let extras = vec![CmBulkRow {
        product_id: 9,
        name: "Wear Down".into(),
        rarity: "Uncommon".into(),
        path: "/x".into(),
    }];
    let mut expansions = bloomburrow();
    expansions.push(CmExpansionOption {
        id: 9999,
        name: "Bloomburrow: Extras".into(),
    });
    let mut agent = CmAgent::new(Opts {
        expansions,
        bulk: [(5658, blb()), (9999, extras)].into(),
        searches: searches([("Wear Down", no_hits())]),
        ..Default::default()
    });
    let mut changes = vec![wear];
    changes.extend(fillers(BULK_LOOKUP_MIN - 1));
    let (result, _) = run_with(&mut agent, changes, &[]).await;
    result.unwrap();
    assert_eq!(
        agent
            .of("readBulkExpansion")
            .iter()
            .map(|c| c["idExpansion"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [5658, 9999]
    );
    assert_eq!(agent.of("searchProducts").len(), 1);
}

#[tokio::test]
async fn adds_the_copies_over_32_from_the_stock_read_afterwards_also_when_the_answer_was_lost() {
    let big = change(|c| {
        c.quantity = 40;
        c.price = "1".into();
        c.item.cm_product_id = Some(101);
    });
    let mut agent = CmAgent::new(Opts {
        bulk_answer: Some("lost"),
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![big.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        agent.of("changeAmount"),
        [&json!({"cmd": "changeAmount", "game": "mtg", "articleId": "8", "delta": 8})]
    );
    assert_eq!(out.results, vec![done(big.listing_id, "8")]);
}

#[tokio::test]
async fn removes_a_partial_article_when_the_copies_over_32_cant_be_added() {
    let big = change(|c| {
        c.quantity = 40;
        c.price = "1".into();
        c.item.cm_product_id = Some(101);
    });
    let mut agent = CmAgent::new(Opts {
        refuse_top_up: true,
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![big.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        agent
            .of("changeAmount")
            .iter()
            .map(|c| c["delta"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [8, -32]
    );
    assert_eq!(
        out.results,
        vec![failed(
            big.listing_id,
            "not found on Cardmarket after listing it (refused +)"
        )]
    );
    assert!(!out
        .stock
        .unwrap()
        .iter()
        .any(|s| s.cm_product_id == Some(101)));
}

#[tokio::test]
async fn reports_the_answered_articles_when_the_stock_cant_be_read_afterwards() {
    let a = change(|c| {
        c.price = "5".into();
        c.item.cm_product_id = Some(101);
    });
    let u = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 4;
        c.price = "9".into();
    });
    let mut agent = CmAgent::new(Opts {
        fail_after_read: true,
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![a.clone(), u.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        out.results,
        vec![
            done(a.listing_id, "8"),
            ChangeResult {
                market_listing_id: Some("2".into()),
                ..failed(
                    u.listing_id,
                    "not checked: the stock could not be read afterwards (Cardmarket answered 503)"
                )
            },
        ]
    );
}

#[tokio::test]
async fn takes_back_the_copies_cardmarket_merged_into_an_existing_article() {
    let a = change(|c| {
        c.quantity = 2;
        c.price = "10".into();
    });
    let mut agent = CmAgent::new(Opts {
        bulk_answer: Some("merge"),
        ..Default::default()
    });
    let (result, out) = run_with(&mut agent, vec![a.clone()], &[]).await;
    result.unwrap();
    assert_eq!(
        agent.of("changeAmount"),
        [&json!({"cmd": "changeAmount", "game": "mtg", "articleId": "1", "delta": -2})]
    );
    assert_eq!(
        out.results,
        vec![failed(
            a.listing_id,
            "merged into an existing Cardmarket article"
        )]
    );
    let stock = out.stock.unwrap();
    assert_eq!(
        stock
            .iter()
            .find(|s| s.market_listing_id == "1")
            .unwrap()
            .quantity,
        Some(1)
    );
}

#[tokio::test]
async fn fails_only_the_create_with_a_bad_row_the_rest_of_the_batch_is_listed() {
    let bad = change(|c| {
        c.price = "5".into();
        c.item.cm_product_id = Some(101);
        c.item.language = "XX".into();
    });
    let good = change(|c| {
        c.price = "6".into();
        c.item.cm_product_id = Some(102);
    });
    let mut agent = CmAgent::new(Opts::default());
    let (result, out) = run_with(&mut agent, vec![bad.clone(), good.clone()], &[]).await;
    result.unwrap();
    assert_eq!(agent.of("bulkList")[0]["rows"].as_array().unwrap().len(), 1);
    assert_eq!(
        out.results,
        vec![
            failed(
                bad.listing_id,
                "Language \"XX\" is not known on Cardmarket."
            ),
            done(good.listing_id, "8"),
        ]
    );
}

#[tokio::test]
async fn lists_sealed_products_one_by_one_with_the_product_pages_sell_form() {
    let sealed = change(|c| {
        c.price = "100".into();
        c.item.cm_product_id = Some(885560);
        c.item.kind = "sealed".into();
    });
    let mut agent = CmAgent::new(Opts::default());
    let (result, out) = run_with(&mut agent, vec![sealed.clone()], &[]).await;
    result.unwrap();
    assert!(agent.of("bulkList").is_empty());
    let listed = agent.of("listArticle");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["productId"], 885560);
    assert_eq!(listed[0]["quantity"], 1);
    assert_eq!(out.results, vec![done(sealed.listing_id, "8")]);
}

#[tokio::test]
async fn an_update_without_product_id_uses_its_stock_row_no_search() {
    let u = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 4;
        c.price = "9".into();
        c.item.cm_product_id = None;
    });
    let mut agent = CmAgent::new(Opts::default());
    let (result, out) = run_with(&mut agent, vec![u.clone()], &[]).await;
    result.unwrap();
    assert!(agent.of("searchProducts").is_empty());
    let edits = agent.of("editArticle");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0]["articleId"], "2");
    assert_eq!(edits[0]["price"], "9");
    assert_eq!(out.results, vec![done(u.listing_id, "2")]);
}

#[tokio::test]
async fn the_agent_requests_carry_what_the_typescript_adapter_sent() {
    let create = change(|c| {
        c.quantity = 2;
        c.comment = "note".into();
    });
    let update = change(|c| {
        c.action = PlanAction::Update;
        c.market_listing_id = "2".into();
        c.quantity = 3;
        c.price = "9".into();
    });
    let sealed = change(|c| {
        c.item.cm_product_id = Some(885560);
        c.item.kind = "sealed".into();
    });
    let mut agent = CmAgent::new(Opts::default());
    let (result, _) = run_with(&mut agent, vec![create, update, sealed], &["mtg"]).await;
    result.unwrap();
    assert_eq!(agent.calls[1], json!({"cmd": "readStock", "game": "mtg"}));
    assert_eq!(
        agent.of("editArticle")[0],
        &json!({"cmd": "editArticle", "game": "mtg", "articleId": "2", "copies": 4, "price": "9",
                "language": "EN", "condition": "NM", "foil": false, "comment": ""})
    );
    assert_eq!(
        agent.of("listArticle")[0],
        &json!({"cmd": "listArticle", "game": "mtg", "productId": 885560, "quantity": 1,
                "price": "10.00", "language": "EN", "condition": "NM", "foil": false, "comment": ""})
    );
    assert_eq!(
        agent.of("bulkList")[0],
        &json!({"cmd": "bulkList", "game": "mtg", "rows": [{"productId": 576041, "quantity": 2,
                "price": "10.00", "language": "EN", "condition": "NM", "foil": false, "comment": "note"}]})
    );
    assert_eq!(
        agent.of("listOrders")[0],
        &json!({"cmd": "listOrders", "game": "mtg", "state": "Paid"})
    );
}

// ---- resolveCmProducts ------------------------------------------------------------------------------------------

#[tokio::test]
async fn finds_the_products_of_a_batch_of_price_items_with_one_search_per_name_a_known_product_is_kept(
) {
    let a = item(|i| {
        i.cm_product_id = None;
        i.name = "Lightning Bolt".into();
        i.set_name = "Magic 2011".into();
        i.collector_number = "149".into();
    });
    let b = item(|i| {
        i.cm_product_id = None;
        i.name = "lightning  bolt".into();
        i.set_name = "Magic 2011".into();
        i.collector_number = "149".into();
        i.cm_expansion_name = Some("Magic 2011".into());
        i.foil = true;
    });
    let known = item(|i| i.cm_product_id = Some(101));
    let doubtful = item(|i| {
        i.cm_product_id = None;
        i.name = "Lightning Bolt".into();
        i.set_name = "x".into();
        i.collector_number = "141".into();
    });
    let mut agent = FakeAgent::new().func("searchProducts", |_| {
        ok(serde_json::to_value(bolt_search()).unwrap())
    });
    let found = resolve_products(
        &mut agent,
        "mtg",
        &[a.clone(), b.clone(), known.clone(), doubtful.clone()],
        &mut CmCaches::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        agent.seen,
        [json!({"cmd": "searchProducts", "game": "mtg", "name": "Lightning Bolt"})]
    );
    assert_eq!(
        found[&a.id],
        CmProductLookup::Found {
            product_id: 241866,
            learned: Some(Learned {
                cm_product_id: Some(241866),
                cm_expansion_name: Some("Magic 2011".into()),
                ..Default::default()
            })
        }
    );
    assert_eq!(
        found[&b.id],
        CmProductLookup::Found {
            product_id: 241866,
            learned: Some(Learned {
                cm_product_id: Some(241866),
                ..Default::default()
            })
        }
    );
    assert_eq!(
        found[&known.id],
        CmProductLookup::Found {
            product_id: 101,
            learned: None
        }
    );
    match &found[&doubtful.id] {
        CmProductLookup::Failed { error, candidates } => {
            assert!(error.starts_with("no certain Cardmarket product"));
            assert!(candidates.is_some());
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn reads_the_expansions_bulk_pages_once_enough_items_of_one_set_need_finding() {
    let rows = blb();
    let items: Vec<PlanItem> = rows
        .iter()
        .filter(|r| {
            !r.name.contains("(V.") && rows.iter().filter(|o| o.name == r.name).count() == 1
        })
        .take(BULK_LOOKUP_MIN)
        .map(|r| {
            item(|i| {
                i.cm_product_id = None;
                i.name = r.name.clone();
                i.rarity = r.rarity.clone();
                i.set_code = "blb".into();
                i.set_name = "Bloomburrow".into();
            })
        })
        .collect();
    let mut agent = FakeAgent::new()
        .queue(
            "bulkExpansions",
            [ok(json!([{"id": 5658, "name": "Bloomburrow"}]))],
        )
        .queue(
            "readBulkExpansion",
            [ok(serde_json::to_value(&rows).unwrap())],
        );
    let found = resolve_products(&mut agent, "mtg", &items, &mut CmCaches::default())
        .await
        .unwrap();
    assert_eq!(agent.cmds(), ["bulkExpansions", "readBulkExpansion"]);
    for i in &items {
        let id = rows.iter().find(|r| r.name == i.name).unwrap().product_id;
        assert_eq!(
            found[&i.id],
            CmProductLookup::Found {
                product_id: id,
                learned: Some(Learned {
                    cm_product_id: Some(id),
                    cm_expansion_name: Some("Bloomburrow".into()),
                    ..Default::default()
                })
            }
        );
    }
}

#[tokio::test]
async fn reports_a_failed_search_and_stops_on_cloudflares_check() {
    let a = item(|i| {
        i.cm_product_id = None;
        i.name = "Lightning Bolt".into();
    });
    let mut refused = FakeAgent::new().func("searchProducts", |_| fail("refused searchProducts"));
    let found = resolve_products(
        &mut refused,
        "mtg",
        std::slice::from_ref(&a),
        &mut CmCaches::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        found[&a.id],
        CmProductLookup::Failed {
            error: "Cardmarket search failed (refused searchProducts)".into(),
            candidates: None
        }
    );
    let mut challenged = FakeAgent::new().func("searchProducts", |_| fail(CHALLENGE));
    let err = resolve_products(
        &mut challenged,
        "mtg",
        std::slice::from_ref(&a),
        &mut CmCaches::default(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("confirm you're human"));
}

// ---- Cardmarket lookup ------------------------------------------------------------------------------------------

fn id_of(p: &Certain<CmSearchRow>) -> std::result::Result<i64, String> {
    match p {
        Certain::Found { row, .. } => Ok(row.product_id),
        Certain::Failed { reason, .. } => Err(reason.clone()),
    }
}

fn none_found() -> std::result::Result<i64, String> {
    Err("none found".into())
}

fn cm_row(product_id: i64, name: &str, expansion: &str, number: &str) -> CmSearchRow {
    CmSearchRow {
        product_id,
        name: name.into(),
        expansion: expansion.into(),
        number: number.into(),
        path: format!("/en/Magic/Products/Singles/x/{product_id}"),
        rarity: String::new(),
    }
}

fn prosper() -> CmSearch {
    CmSearch {
        hits: 5,
        complete: true,
        rows: vec![
            cm_row(918975, "Prosper, Tome-Bound", "Stardates Cards", "24"),
            cm_row(
                793334,
                "Prosper, Tome-Bound",
                "Mystery Booster 2: Reprints from Across Magic's History",
                "",
            ),
            cm_row(
                872145,
                "Prosper, Tome-Bound",
                "Secret Lair Drop Series: Roll for Initiative Superdrop",
                "2496",
            ),
            cm_row(
                572677,
                "Prosper, Tome-Bound (V.1)",
                "Commander: Adventures in the Forgotten Realms: Extras",
                "324",
            ),
            cm_row(
                571475,
                "Prosper, Tome-Bound",
                "Commander: Adventures in the Forgotten Realms",
                "2",
            ),
        ],
    }
}

fn prosper_item(f: impl FnOnce(&mut PlanItem)) -> PlanItem {
    item(|i| {
        i.name = "Prosper, Tome-Bound".into();
        i.set_name = "Stardates".into();
        i.collector_number = "24".into();
        f(i);
    })
}

#[test]
fn an_expansion_cardmarket_names_longer_than_the_set_rule_3() {
    let p = prosper();
    let out = pick_cm_product(&prosper_item(|_| {}), &p);
    match &out {
        Certain::Found { row, rule } => assert_eq!((row.product_id, *rule), (918975, 3)),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        id_of(&pick_cm_product(
            &prosper_item(|i| i.collector_number = "25".into()),
            &p
        )),
        none_found()
    );
}

#[test]
fn rule_3_is_off_when_the_sets_own_expansion_has_the_name() {
    let mut own = prosper();
    own.rows
        .push(cm_row(1, "Prosper, Tome-Bound", "Stardates", "99"));
    assert_eq!(
        id_of(&pick_cm_product(&prosper_item(|_| {}), &own)),
        none_found()
    );
}

#[test]
fn a_failure_carries_the_closest_rows_the_items_expansion_first_then_its_number() {
    let out = pick_cm_product(
        &prosper_item(|i| {
            i.set_name = "Wizards Play Network 2026".into();
            i.collector_number = "2".into();
        }),
        &prosper(),
    );
    let Certain::Failed { candidates, .. } = out else {
        panic!("found")
    };
    assert_eq!(
        candidates.unwrap().iter().map(|c| c.id).collect::<Vec<_>>(),
        [571475, 918975, 793334, 872145, 572677].map(Some)
    );
}

#[test]
fn singles_paths() {
    assert!(is_singles_path(
        "/en/Magic/Products/Singles/Magic-2011/Lightning-Bolt"
    ));
    assert!(!is_singles_path(
        "/en/YuGiOh/Products/Sleeves/Dark-Magician-Girl-Sleeves"
    ));
    assert!(!is_singles_path(
        "/en/Pokemon/Products/Booster-Boxes/Evolving-Skies-Booster-Box"
    ));
}

#[test]
fn base_names_drop_one_trailing_parenthetical() {
    assert_eq!(
        [
            "Pikachu  (JU 60)",
            "Dark Magician (V.1 - Ultra Rare)",
            "Lightning Bolt"
        ]
        .map(cm_base_name),
        ["Pikachu", "Dark Magician", "Lightning Bolt"]
    );
    // only a trailing, un-nested one
    assert_eq!(cm_base_name("A (b) c"), "A (b) c");
    assert_eq!(cm_base_name("A (b (c))"), "A (b (c))");
}

fn bolt_pick(f: impl FnOnce(&mut PlanItem), s: &CmSearch) -> Certain<CmSearchRow> {
    pick_cm_product(
        &item(|i| {
            i.name = "Lightning Bolt".into();
            f(i);
        }),
        s,
    )
}

fn numbered_bolt() -> CmSearch {
    // Rule 4 needs every same-name row to have a number: the real rows of the Lightning Bolt search that have one.
    let mut s = search("search-lightning-bolt");
    s.rows.retain(|r| !r.number.is_empty());
    s
}

#[test]
fn rule_2_by_set_name_rule_4_by_number_alone() {
    let bolt = search("search-lightning-bolt");
    let set = |name: &'static str, n: &'static str| {
        move |i: &mut PlanItem| {
            i.set_name = name.into();
            i.collector_number = n.into();
        }
    };
    assert_eq!(
        id_of(&bolt_pick(set("Magic 2011", "149"), &bolt)),
        Ok(241866)
    );
    match bolt_pick(set("M11 typo", "149"), &numbered_bolt()) {
        Certain::Found { row, rule } => assert_eq!((row.product_id, rule), (241866, 4)),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        id_of(&bolt_pick(set("M11 typo", "149"), &bolt)),
        none_found()
    );
}

#[test]
fn rule_1_by_the_learned_expansion_name_wins() {
    match bolt_pick(
        |i| {
            i.cm_expansion_name = Some("Masters 25".into());
            i.set_name = "x".into();
            i.collector_number = "141".into();
        },
        &search("search-lightning-bolt"),
    ) {
        Certain::Found { row, rule } => assert_eq!((row.product_id, rule), (319044, 1)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn one_number_in_several_expansions_is_not_certain() {
    assert_eq!(
        id_of(&bolt_pick(
            |i| {
                i.set_name = "x".into();
                i.collector_number = "141".into();
            },
            &numbered_bolt()
        )),
        Err("several: Masters 25, The List, Ravnica: Cluedo Edition".to_owned())
    );
}

#[test]
fn a_row_without_number_is_certain_only_alone_in_its_expansion() {
    let bolt = search("search-lightning-bolt");
    let pick = |set: &str, n: &str| {
        id_of(&bolt_pick(
            |i| {
                i.set_name = set.into();
                i.collector_number = n.into();
            },
            &bolt,
        ))
    };
    // Alpha #161 is not on the page; rule 3 must not take Foreign Black Bordered #161 while number-less rows exist.
    assert_eq!(pick("Limited Edition Alpha", "161"), none_found());
    assert_eq!(pick("Revised", "162"), Ok(5689));
    assert_eq!(pick("Revised Edition", "162"), none_found());
}

#[test]
fn pokemon_names_accents_and_apostrophes() {
    let pika = search("search-pikachu");
    let pick = |name: &str, set: &str, n: &str| {
        id_of(&pick_cm_product(
            &item(|i| {
                i.game = "pokemon".into();
                i.name = name.into();
                i.set_name = set.into();
                i.collector_number = n.into();
            }),
            &pika,
        ))
    };
    assert_eq!(pick("Pikachu", "Sword & Shield", "065"), Ok(436459));
    assert_eq!(pick("Lt. Surge’s Pikachu", "Gym Heroes", "81"), Ok(274217));
}

#[test]
fn yugioh_full_and_short_numbers_rarity_no_rule_3_longer_names_left_out() {
    let dm = search("search-dark-magician");
    let ygo = |f: &dyn Fn(&mut PlanItem)| {
        id_of(&pick_cm_product(
            &item(|i| {
                i.game = "yugioh".into();
                i.name = "Dark Magician".into();
                i.rarity = "Ultra Rare".into();
                f(i);
            }),
            &dm,
        ))
    };
    assert_eq!(
        ygo(&|i| {
            i.cm_expansion_name = Some("Legendary Collection: 25th Anniversary Edition".into());
            i.collector_number = "LC01-EN005".into();
        }),
        Ok(706624)
    );
    assert_eq!(
        ygo(&|i| {
            i.set_name = "Duel Power".into();
            i.collector_number = "DUPO-EN101".into();
        }),
        Ok(371759)
    );
    assert_eq!(
        ygo(&|i| {
            i.set_name = "Yugi's Legendary Decks".into();
            i.collector_number = "YGLD-ENC09".into();
        }),
        Ok(286199)
    );
    assert_eq!(
        ygo(&|i| {
            i.set_name = "Duel Power".into();
            i.collector_number = "DUPO-EN101".into();
            i.rarity = "Secret Rare".into();
        }),
        none_found()
    );
    assert_eq!(
        ygo(&|i| {
            i.set_name = "Elsewhere".into();
            i.collector_number = "DUPO-EN101".into();
        }),
        none_found()
    );
    assert_eq!(
        ygo(&|i| {
            i.set_name = "Legendary Duelists: Magical Hero".into();
            i.collector_number = "LED6-EN000".into();
            i.rarity = "Common".into();
        }),
        none_found()
    );
}

#[test]
fn sealed_base_name_and_expansion_only_18_boosters_makes_it_several() {
    let boxes = search("search-evolving-skies-booster-box");
    let sealed = |name: &str| {
        id_of(&pick_cm_product(
            &item(|i| {
                i.game = "pokemon".into();
                i.kind = "sealed".into();
                i.name = name.into();
                i.set_name = "Evolving Skies".into();
                i.collector_number = String::new();
            }),
            &boxes,
        ))
    };
    assert_eq!(
        sealed("Evolving Skies Booster Box"),
        Err("several: Evolving Skies".to_owned())
    );
    assert_eq!(sealed("Evolving Skies 6 Booster Box Case"), Ok(668177));
    assert_eq!(
        id_of(&pick_cm_product(
            &item(|i| {
                i.game = "yugioh".into();
                i.name = "Dark Magician".into();
                i.set_name = "Yugioh Products".into();
                i.kind = "sealed".into();
                i.collector_number = String::new();
            }),
            &search("search-dark-magician")
        )),
        none_found()
    );
}

#[test]
fn over_the_cap_and_variants() {
    let capped = CmSearch {
        hits: 301,
        rows: vec![],
        complete: false,
    };
    assert_eq!(
        id_of(&pick_cm_product(
            &item(|i| i.name = "Pikachu".into()),
            &capped
        )),
        Err("too many results".to_owned())
    );
    assert_eq!(
        cm_refusal(&item(|i| i.variant = "etched".into())),
        Some("variant")
    );
    assert_eq!(
        cm_refusal(&item(|i| {
            i.game = "yugioh".into();
            i.variant = "Ultra Rare".into();
        })),
        None
    );
    assert_eq!(
        id_of(&bolt_pick(
            |i| {
                i.set_name = "Magic 2011".into();
                i.collector_number = "149".into();
                i.variant = "etched".into();
            },
            &search("search-lightning-bolt")
        )),
        Err("variant".to_owned())
    );
}

// ---- Cardmarket lookup from an expansion's bulk listing ----------------------------------------------------------

fn bloom(f: impl FnOnce(&mut PlanItem)) -> PlanItem {
    item(|i| {
        i.cm_product_id = None;
        i.set_code = "blb".into();
        i.set_name = "Bloomburrow".into();
        i.rarity = String::new();
        f(i);
    })
}

#[test]
fn picks_the_one_product_of_that_name_in_the_expansion() {
    let rows = blb();
    let wear = rows.iter().find(|r| r.name == "Wear Down").unwrap();
    for name in ["Wear Down", "wear  down"] {
        assert_eq!(
            pick_cm_bulk_product(&bloom(|i| i.name = name.into()), &rows, &[]).as_ref(),
            Some(wear)
        );
    }
}

#[test]
fn never_picks_a_name_with_several_versions_a_sealed_product_a_variant_or_an_unknown_name() {
    let rows = blb();
    let pick = |f: &dyn Fn(&mut PlanItem), rows: &[CmBulkRow]| {
        pick_cm_bulk_product(&bloom(|i| f(i)), rows, &[])
    };
    assert_eq!(pick(&|i| i.name = "Forest".into(), &rows), None);
    assert_eq!(
        pick(
            &|i| {
                i.name = "Wear Down".into();
                i.kind = "sealed".into();
            },
            &rows
        ),
        None
    );
    assert_eq!(
        pick(
            &|i| {
                i.name = "Wear Down".into();
                i.variant = "showcase".into();
            },
            &rows
        ),
        None
    );
    assert_eq!(pick(&|i| i.name = "Not A Card".into(), &rows), None);
    let mut twice = rows.clone();
    twice.push(CmBulkRow {
        product_id: 1,
        ..rows.iter().find(|r| r.name == "Wear Down").unwrap().clone()
    });
    assert_eq!(pick(&|i| i.name = "Wear Down".into(), &twice), None);
}

#[test]
fn never_picks_a_card_whose_rarity_differs_or_whose_name_is_also_in_a_sibling_expansion() {
    let rows = blb();
    let wear = rows.iter().find(|r| r.name == "Wear Down").unwrap().clone();
    let card = |rarity: &str| {
        bloom(|i| {
            i.name = "Wear Down".into();
            i.rarity = rarity.into();
        })
    };
    assert_eq!(
        pick_cm_bulk_product(&card(&wear.rarity), &rows, &[]),
        Some(wear.clone())
    );
    assert_eq!(pick_cm_bulk_product(&card("Mythic"), &rows, &[]), None);
    let extras = [CmBulkRow {
        product_id: 9,
        name: "Wear Down".into(),
        rarity: wear.rarity.clone(),
        path: "/en/Magic/Products/Singles/Bloomburrow-Extras/Wear-Down".into(),
    }];
    assert_eq!(pick_cm_bulk_product(&card(""), &rows, &extras), None);
    let versions = [CmBulkRow {
        name: "Wear Down (V.2)".into(),
        ..extras[0].clone()
    }];
    assert_eq!(pick_cm_bulk_product(&card(""), &rows, &versions), None);
    let other = [CmBulkRow {
        name: "Other".into(),
        ..extras[0].clone()
    }];
    assert_eq!(pick_cm_bulk_product(&card(""), &rows, &other), Some(wear));
}

#[test]
fn names_the_sibling_expansions_of_an_expansion() {
    let opt = |id, name: &str| CmExpansionOption {
        id,
        name: name.into(),
    };
    let opts = [
        opt(1, "Bloomburrow"),
        opt(2, "Bloomburrow: Extras"),
        opt(3, "Bloomburrow: Promos"),
        opt(4, "Bloomburrow Commander"),
    ];
    assert_eq!(sibling_expansion_ids("Bloomburrow", &opts), [2, 3]);
}

#[test]
fn finds_the_expansion_by_the_learned_cardmarket_name_else_by_the_set_name() {
    let options: Vec<CmExpansionOption> = fixture("bulk-listing-index");
    assert_eq!(
        expansion_id_for(
            &bloom(|i| {
                i.cm_expansion_name = Some("Bloomburrow".into());
                i.set_name = "Something else".into();
            }),
            &options
        ),
        Some(5658)
    );
    assert_eq!(
        expansion_id_for(&bloom(|i| i.set_name = " bloomburrow ".into()), &options),
        Some(5658)
    );
    assert_eq!(
        expansion_id_for(&bloom(|i| i.set_name = "No Such Set".into()), &options),
        None
    );
    let twin = |id, name: &str| CmExpansionOption {
        id,
        name: name.into(),
    };
    assert_eq!(
        expansion_id_for(
            &bloom(|i| i.set_name = "Twin".into()),
            &[twin(1, "Twin"), twin(2, "twin")]
        ),
        None
    );
}

// ---- lowest offer on Cardmarket pages -----------------------------------------------------------------------------

fn want(f: impl FnOnce(&mut OfferWant)) -> OfferWant {
    let mut w = OfferWant {
        condition: "NM".into(),
        language: "EN".into(),
        foil: false,
        sealed: false,
    };
    f(&mut w);
    w
}

fn offer(f: impl FnOnce(&mut Offer)) -> Offer {
    let mut o = Offer {
        seller: "someone".into(),
        price: "1.00".into(),
        condition: "NM".into(),
        language: "EN".into(),
        foil: false,
        quantity: 1,
    };
    f(&mut o);
    o
}

fn lowest(offers: &[Offer], w: &OfferWant, own: &str) -> (Option<String>, i64) {
    lowest_offer(offers, w, own)
}

fn priced(price: &str, count: i64) -> (Option<String>, i64) {
    (Some(price.to_owned()), count)
}

#[test]
fn skips_the_own_sellers_cheapest_offer_any_letter_case_and_takes_the_next_sellers() {
    let offers: Vec<Offer> = fixture("product-offers");
    assert_eq!(
        lowest(&offers, &want(|_| {}), "SELLER1"),
        priced("1.80", 49)
    );
    assert_eq!(lowest(&offers, &want(|_| {}), "nobody"), priced("1.50", 50));
}

#[test]
fn compares_prices_as_numbers_not_as_the_page_orders_them() {
    let foil: Vec<Offer> = fixture("product-offers-foil");
    assert_eq!(
        lowest(&foil, &want(|w| w.foil = true), "seller1"),
        priced("0.02", 49)
    );
    assert_eq!(
        lowest(
            &[
                offer(|o| o.price = "10.00".into()),
                offer(|o| o.price = "9.50".into())
            ],
            &want(|_| {}),
            "me"
        ),
        priced("9.50", 2)
    );
}

#[test]
fn keeps_only_the_exact_condition_language_and_foil() {
    let offers = [
        offer(|o| {
            o.condition = "M".into();
            o.price = "0.50".into();
        }),
        offer(|o| {
            o.language = "IT".into();
            o.price = "0.60".into();
        }),
        offer(|o| {
            o.foil = true;
            o.price = "0.70".into();
        }),
        offer(|o| o.price = "2.00".into()),
    ];
    assert_eq!(lowest(&offers, &want(|_| {}), "me"), priced("2.00", 1));
}

#[test]
fn no_match_no_price_and_no_offers() {
    let offers: Vec<Offer> = fixture("product-offers");
    assert_eq!(
        lowest(&offers, &want(|w| w.condition = "LP".into()), "me"),
        (None, 0)
    );
    assert_eq!(lowest(&[], &want(|_| {}), "me"), (None, 0));
    assert_eq!(
        lowest(&[offer(|o| o.seller = "Me".into())], &want(|_| {}), "me"),
        (None, 0)
    );
}

#[test]
fn a_sealed_product_ignores_the_condition() {
    let offers = [
        offer(|o| {
            o.condition = "M".into();
            o.price = "90.00".into();
        }),
        offer(|o| {
            o.condition = String::new();
            o.price = "95.00".into();
        }),
    ];
    assert_eq!(
        lowest(&offers, &want(|w| w.sealed = true), "me"),
        priced("90.00", 2)
    );
}

#[test]
fn an_offer_without_a_quantity_is_read_as_zero() {
    let o: Offer = serde_json::from_value(json!({
        "seller": "s", "price": "1.00", "condition": "NM", "language": "EN", "foil": false
    }))
    .unwrap();
    assert_eq!(o.quantity, 0);
}

// ---- prices phase on Cardmarket ----------------------------------------------------------------------------------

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
        market: MarketCode::Cm,
        items,
    }
}

fn offer_json(seller: &str, price: &str, condition: &str) -> Value {
    json!({"seller": seller, "price": price, "condition": condition, "language": "EN", "foil": false, "quantity": 1})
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

#[tokio::test]
async fn reads_one_product_condition_language_foil_once_and_leaves_the_sellers_own_offers_out() {
    let a = price_item(1001, |p| p.item.cm_product_id = Some(11));
    let b = price_item(1002, |p| p.item.cm_product_id = Some(11));
    let mut agent = FakeAgent::new().queue(
        "readOffers",
        [ok(json!([
            offer_json("Shop", "0.50", "NM"),
            offer_json("Other", "1.20", "NM"),
            offer_json("Third", "1.50", "NM")
        ]))],
    );
    let out = read_prices(
        MarketCode::Cm,
        &mut agent,
        &needed(vec![a, b]),
        Some("shop"),
    )
    .await
    .unwrap();
    assert_eq!(
        agent.seen,
        [
            json!({"cmd": "readOffers", "game": "mtg", "productId": 11, "language": "EN",
                "condition": "NM", "foil": false, "sealed": false})
        ]
    );
    assert_eq!(
        out.rows,
        vec![row_of(1001, Some("1.20"), 2), row_of(1002, Some("1.20"), 2)]
    );
}

#[tokio::test]
async fn reads_each_condition_apart_and_a_sealed_product_by_language_only() {
    let nm = price_item(1, |p| p.item.cm_product_id = Some(11));
    let ex = price_item(2, |p| {
        p.condition = "EX".into();
        p.item.cm_product_id = Some(11);
    });
    let boxed = price_item(3, |p| {
        p.item.cm_product_id = Some(99);
        p.item.kind = "sealed".into();
    });
    let mut agent = FakeAgent::new().func("readOffers", |_| {
        ok(json!([offer_json("Other", "3.00", "EX")]))
    });
    let out = read_prices(
        MarketCode::Cm,
        &mut agent,
        &needed(vec![nm, ex, boxed]),
        Some("Shop"),
    )
    .await
    .unwrap();
    let reads: Vec<(Value, Value, Value)> = agent
        .seen
        .iter()
        .map(|r| {
            (
                r["productId"].clone(),
                r["condition"].clone(),
                r["sealed"].clone(),
            )
        })
        .collect();
    assert_eq!(
        reads,
        [
            (json!(11), json!("NM"), json!(false)),
            (json!(11), json!("EX"), json!(false)),
            (json!(99), json!("NM"), json!(true))
        ]
    );
    assert_eq!(
        out.rows,
        vec![
            row_of(1, None, 0),
            row_of(2, Some("3.00"), 1),
            row_of(3, Some("3.00"), 1)
        ]
    );
}

#[tokio::test]
async fn finds_a_missing_product_reported_as_learned_and_leaves_out_an_item_it_cant_find() {
    let found = price_item(1, |p| {
        p.item.cm_product_id = None;
        p.item.name = "Lightning Bolt".into();
        p.item.set_name = "Magic 2011".into();
        p.item.collector_number = "149".into();
        p.item.cm_expansion_name = Some("Magic 2011".into());
    });
    let lost = price_item(2, |p| {
        p.item.cm_product_id = None;
        p.item.name = "Nothing Like It".into();
    });
    let mut agent = FakeAgent::new()
        .func("searchProducts", |req| {
            if req["name"] == "Nothing Like It" {
                fail("search down")
            } else {
                ok(serde_json::to_value(bolt_search()).unwrap())
            }
        })
        .func("readOffers", |_| {
            ok(json!([offer_json("Other", "40.00", "NM")]))
        });
    let out = read_prices(
        MarketCode::Cm,
        &mut agent,
        &needed(vec![found, lost]),
        Some("Shop"),
    )
    .await
    .unwrap();
    assert_eq!(
        out.rows,
        vec![PriceRow {
            cm_product_id: Some(241866),
            ..row_of(1, Some("40.00"), 1)
        }]
    );
    assert_eq!(out.unresolved.len(), 1);
    assert_eq!(
        out.unresolved[0].reason,
        "Cardmarket search failed (search down)"
    );
    assert_eq!(
        out.lookups,
        LookupCount {
            known: 0,
            found: 1,
            missing: 1
        }
    );
}

#[tokio::test]
async fn leaves_out_the_items_of_a_group_that_cant_be_read_keeps_the_others() {
    let bad = price_item(1, |p| p.item.cm_product_id = Some(1));
    let good = price_item(2, |p| p.item.cm_product_id = Some(2));
    let mut agent = FakeAgent::new().func("readOffers", |req| {
        if req["productId"] == 1 {
            fail("page broke")
        } else {
            ok(json!([offer_json("Other", "2.00", "NM")]))
        }
    });
    let out = read_prices(
        MarketCode::Cm,
        &mut agent,
        &needed(vec![bad, good]),
        Some("Shop"),
    )
    .await
    .unwrap();
    assert_eq!(out.rows, vec![row_of(2, Some("2.00"), 1)]);
}

#[tokio::test]
async fn stops_on_cloudflares_check_handing_back_the_rows_already_read() {
    let items: Vec<PriceItem> = (1..=3)
        .map(|id| price_item(id, |p| p.item.cm_product_id = Some(id)))
        .collect();
    let mut agent = FakeAgent::new().func("readOffers", |req| {
        if req["productId"] == 2 {
            fail(CHALLENGE)
        } else {
            ok(json!([offer_json("Other", "1.00", "NM")]))
        }
    });
    let out = read_prices(MarketCode::Cm, &mut agent, &needed(items), Some("Shop"))
        .await
        .unwrap();
    assert_eq!(out.rows, vec![row_of(1, Some("1.00"), 1)]);
    assert!(out
        .stop
        .unwrap()
        .to_string()
        .contains("confirm you're human"));
}

#[tokio::test]
async fn stops_when_the_market_says_not_logged_in_not_a_skipped_group() {
    let items: Vec<PriceItem> = (1..=3)
        .map(|id| price_item(id, |p| p.item.cm_product_id = Some(id)))
        .collect();
    let mut agent = FakeAgent::new().func("readOffers", |req| {
        if req["productId"] == 2 {
            fail("Not logged in to Cardmarket: log in on www.cardmarket.com, then sync again.")
        } else {
            ok(json!([offer_json("Other", "1.00", "NM")]))
        }
    });
    let out = read_prices(MarketCode::Cm, &mut agent, &needed(items), Some("Shop"))
        .await
        .unwrap();
    assert_eq!(
        agent
            .seen
            .iter()
            .map(|r| r["productId"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(out.rows.len(), 1);
    assert!(out
        .stop
        .unwrap()
        .to_string()
        .to_lowercase()
        .contains("not logged in"));
}

#[tokio::test]
async fn stops_after_the_first_3_group_reads_all_fail_with_the_last_error() {
    let items: Vec<PriceItem> = (1..=4)
        .map(|id| price_item(id, |p| p.item.cm_product_id = Some(id)))
        .collect();
    let mut agent = FakeAgent::new().func("readOffers", |req| {
        fail(&format!("broke {}", req["productId"]))
    });
    let out = read_prices(MarketCode::Cm, &mut agent, &needed(items), Some("Shop"))
        .await
        .unwrap();
    assert_eq!(
        agent
            .seen
            .iter()
            .map(|r| r["productId"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(out.rows.is_empty());
    assert!(out.stop.unwrap().to_string().contains("broke 3"));
}

#[tokio::test]
async fn no_breaker_once_a_read_succeeded_later_failures_are_skipped_groups() {
    let items: Vec<PriceItem> = (1..=5)
        .map(|id| price_item(id, |p| p.item.cm_product_id = Some(id)))
        .collect();
    let mut agent = FakeAgent::new().func("readOffers", |req| {
        if req["productId"] != 1 {
            fail("broke")
        } else {
            ok(json!([offer_json("Other", "1.00", "NM")]))
        }
    });
    let out = read_prices(MarketCode::Cm, &mut agent, &needed(items), Some("Shop"))
        .await
        .unwrap();
    assert_eq!(out.rows.len(), 1);
    assert!(out.stop.is_none());
}

// ---- shipping ---------------------------------------------------------------------------------------------------

#[tokio::test]
async fn ship_checks_the_login_then_marks_the_order_shipped() {
    let mut agent = FakeAgent::new().queue("whoami", [ok(json!({"username": "Shop"}))]);
    cardmarket::adapter::ship(&mut agent, "mtg", "77", "TRK1")
        .await
        .unwrap();
    assert_eq!(
        agent.seen[1],
        json!({"cmd": "markShipped", "game": "mtg", "orderId": "77", "trackingCode": "TRK1"})
    );
    let mut none = FakeAgent::new().queue("whoami", [ok(json!({"username": null}))]);
    let err = cardmarket::adapter::ship(&mut none, "mtg", "77", "")
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), NOT_LOGGED_IN);
}
