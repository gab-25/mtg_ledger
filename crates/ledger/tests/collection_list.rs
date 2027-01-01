mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use ledger::Db;
use rusqlite::params;
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";
const SOLITUDE: &str = "mtg:mh2:32";
const RAGAVAN: &str = "mtg:mh2:138";
const ONE_RING: &str = "mtg:ltr:246";
const BOWMASTERS: &str = "mtg:ltr:154";
const THOUGHTSEIZE: &str = "mtg:2xm:107";
const PLAYMAT: &str = "mtg:sealed:dmu-playmat";

struct New {
    printing: &'static str,
    condition: &'static str,
    foil: i64,
    quantity: i64,
    cost: Option<i64>,
    location: &'static str,
    lot: Option<&'static str>,
    created_at: &'static str,
}

fn new(printing: &'static str) -> New {
    New {
        printing,
        condition: "NM",
        foil: 0,
        quantity: 1,
        cost: None,
        location: "",
        lot: None,
        created_at: "2026-12-20T10:00:00.000000+00:00",
    }
}

impl New {
    fn insert(self, db: &Db) -> i64 {
        db.with(|c| {
            let lot_id: Option<i64> = match self.lot {
                None => None,
                Some(code) => {
                    c.execute(
                        "INSERT OR IGNORE INTO purchase_lot(number, code, bought_on, created_at) \
                         VALUES (?1, ?2, '2026-01-01', '2026-01-01T00:00:00+00:00')",
                        params![code.rsplit('-').next().unwrap().parse::<i64>().unwrap(), code],
                    )?;
                    Some(c.query_row("SELECT id FROM purchase_lot WHERE code = ?1", [code], |r| r.get(0))?)
                }
            };
            c.execute(
                "INSERT INTO collection_item(printing_id, condition, foil, quantity, cost_cents, location, lot_id, \
                 created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![
                    self.printing, self.condition, self.foil, self.quantity, self.cost, self.location, lot_id,
                    self.created_at
                ],
            )?;
            Ok(c.last_insert_rowid())
        })
        .unwrap()
    }
}

fn item(h: &Harness, printing: &'static str) -> i64 {
    new(printing).insert(&h.db)
}

fn listing(
    h: &Harness,
    item: i64,
    market: &str,
    price: Option<i64>,
    market_price: Option<i64>,
    status: &str,
) -> i64 {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO listing(item_id, market, quantity, price_cents, market_price_cents, market_offers, \
             market_price_at, status, updated_at) VALUES (?1, ?2, \
             (SELECT quantity FROM collection_item WHERE id = ?1), ?3, ?4, ?5, ?6, ?7, '2026-12-20T10:00:00+00:00')",
            params![
                item,
                market,
                price,
                market_price,
                market_price.map(|_| 3),
                market_price.map(|_| "2026-12-24T08:00:00+00:00"),
                status
            ],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

fn live(h: &Harness, item: i64, market: &str, price: i64, market_price: Option<i64>) -> i64 {
    listing(h, item, market, Some(price), market_price, "published")
}

fn row<'a>(body: &'a Value, name: &str) -> &'a Value {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .unwrap_or_else(|| panic!("no row named {name}"))
}

// ---- pages ----

#[tokio::test]
async fn requires_login() {
    let h = harness().await;
    let (status, _) = h.get_raw("/api/collection/", false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(h.collection("").await["count"], 0);
}

#[tokio::test]
async fn empty_collection_payload() {
    let h = harness().await;
    let body = h.collection("").await;
    assert_eq!(
        body,
        json!({
            "results": [], "count": 0, "page": 1, "num_pages": 1,
            "stats": {"total": null, "cost_value": null, "unique": 0, "for_sale": 0,
                      "value_on_sale": "0.00", "below_market": 0, "not_listed": 0, "stale": 0},
            "views": {"all": 0, "below_market": 0, "not_listed": 0, "stale": 0, "bulk": 0},
            "view": "all", "sets": [], "categories": [], "filtered": false,
        })
    );
}

#[tokio::test]
async fn collection_shows_stats_and_status() {
    let h = harness().await;
    let ragavan = new(RAGAVAN);
    let ragavan = New {
        quantity: 4,
        cost: Some(150),
        ..ragavan
    }
    .insert(&h.db);
    listing(&h, ragavan, "ct", Some(300), None, "to_publish");
    item(&h, SOLITUDE);
    let sheoldred = New {
        quantity: 3,
        cost: Some(250),
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    live(&h, sheoldred, "ct", 900, Some(1000));
    item(&h, SHEOLDRED); // a second stack of the same printing: one unique printing
    let data = h.collection("").await;
    let badge = |name: &str| row(&data, name)["badge"].clone();
    assert_eq!(
        badge("Ragavan, Nimble Pilferer"),
        json!({"label": "Sync pending", "tone": "pending"})
    );
    assert_eq!(
        badge("Solitude"),
        json!({"label": "In collection", "tone": "neutral"})
    );
    let sheoldreds: Vec<_> = data["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["name"] == "Sheoldred, the Apocalypse")
        .map(|r| r["badge"].clone())
        .collect();
    assert!(sheoldreds.contains(&json!({"label": "For sale", "tone": "gold"})));
    assert_eq!(data["stats"]["total"], 9);
    assert_eq!(data["stats"]["unique"], 3);
    assert_eq!(data["stats"]["cost_value"], "13.50");
    assert_eq!(data["stats"]["for_sale"], 7);
    assert_eq!(data["stats"]["not_listed"], 2);
    assert_eq!(data["stats"]["below_market"], 1);
    assert_eq!(data["filtered"], false);
    assert_eq!(data["sets"], json!(["DMU", "MH2"]));
    // value on sale: Sheoldred 3 copies x 9.00 + Ragavan 4 copies x 3.00 (a to-publish listing is active)
    assert_eq!(data["stats"]["value_on_sale"], "39.00");
}

#[tokio::test]
async fn collection_filters() {
    let h = harness().await;
    item(&h, THOUGHTSEIZE);
    item(&h, ONE_RING);
    item(&h, BOWMASTERS);
    let data = h.collection("q=seize").await;
    assert_eq!(h.names("q=seize").await, ["Thoughtseize"]);
    assert_eq!(data["filtered"], true);
    assert!(data["results"][0].get("pip").is_none());
    assert_eq!(
        h.collection("set=LTR&cond=NM").await["results"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        h.names("q=ltr&ordering=-name").await,
        ["The One Ring", "Orcish Bowmasters"]
    );
    assert_eq!(h.collection("q=%20%20").await["filtered"], false);
}

#[tokio::test]
async fn collection_filter_choices() {
    let h = harness().await;
    for printing in [ONE_RING, SHEOLDRED, THOUGHTSEIZE, BOWMASTERS] {
        item(&h, printing);
    }
    let data = h.collection("").await;
    assert_eq!(data["sets"], json!(["2XM", "DMU", "LTR"]));
    assert!(data.get("color_filters").is_none());
}

#[tokio::test]
async fn pagination_payload() {
    let h = harness().await;
    for _ in 0..60 {
        item(&h, SHEOLDRED);
    }
    let data = h.collection("set=DMU").await;
    assert_eq!(
        (
            data["count"].as_i64(),
            data["page"].as_i64(),
            data["num_pages"].as_i64(),
            data["results"].as_array().unwrap().len()
        ),
        (Some(60), Some(1), Some(2), 50)
    );
    let data = h.collection("set=DMU&page=99").await;
    assert_eq!(
        (
            data["page"].as_i64(),
            data["results"].as_array().unwrap().len()
        ),
        (Some(2), 10)
    );
    let data = h.collection("set=DMU&page=junk").await;
    assert_eq!(data["page"], 1);
    let data = h.collection("set=DMU&page=0").await;
    assert_eq!(data["page"], 2);
}

#[tokio::test]
async fn choices() {
    let h = harness().await;
    let (status, data) = h.get_raw("/api/choices/", true).await;
    assert_eq!(status, StatusCode::OK);
    assert!(data["conditions"]
        .as_array()
        .unwrap()
        .contains(&json!(["NM", "Near Mint"])));
    assert_eq!(data["conditions"].as_array().unwrap().len(), 7);
    assert_eq!(data["conditions"][0], json!(["M", "Mint"]));
    assert!(data["languages"]
        .as_array()
        .unwrap()
        .contains(&json!(["EN", "English"])));
    assert!(data["languages"]
        .as_array()
        .unwrap()
        .contains(&json!(["ZHS", "Chinese (S)"])));
    assert_eq!(
        data["listing_statuses"],
        json!([
            ["published", "Published"],
            ["to_publish", "To publish"],
            ["paused", "Paused"],
            ["error", "Error"],
            ["sold", "Sold"]
        ])
    );
    assert!(data.get("colors").is_none());
    let (status, _) = h.get_raw("/api/choices/", false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn kind_and_category_filters() {
    let h = harness().await;
    item(&h, PLAYMAT);
    item(&h, ONE_RING);
    for query in ["kind=sealed", "category=other"] {
        let data = h.collection(query).await;
        assert_eq!(data["results"].as_array().unwrap().len(), 1, "{query}");
        let r = &data["results"][0];
        assert_eq!(
            (&r["name"], &r["kind"], &r["category"]),
            (
                &json!("Dominaria United Playmat"),
                &json!("sealed"),
                &json!("other")
            )
        );
        assert_eq!(data["filtered"], true);
    }
    assert!(!h
        .names("kind=card")
        .await
        .contains(&"Dominaria United Playmat".to_owned()));
    assert!(h.collection("category=booster_box").await["results"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(h.collection("kind=bogus").await["count"], 2);
    let everything = h.collection("").await;
    assert_eq!(everything["categories"], json!(["other"]));
    assert_eq!(row(&everything, "The One Ring")["category"], "");
}

#[tokio::test]
async fn rows_carry_the_printing_and_image_urls() {
    let h = harness().await;
    let id = New {
        quantity: 2,
        cost: Some(1250),
        location: "A3·12",
        lot: Some("PL-0412"),
        foil: 1,
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    let body = h.collection("").await;
    let r = row(&body, "Sheoldred, the Apocalypse");
    assert_eq!(
        r,
        &json!({
            "id": id, "printing": "mtg:dmu:107", "kind": "card", "name": "Sheoldred, the Apocalypse",
            "expansion_code": "dmu", "expansion_name": "Dominaria United", "number": "107", "variant": "",
            "rarity": "", "finishes": ["nonfoil", "foil"], "category": "",
            "image_url": "/api/images/mtg:dmu:107/normal", "image_large_url": "/api/images/mtg:dmu:107/large",
            "in_catalog": true, "set_code": "DMU",
            "foil": true, "condition": "NM", "condition_label": "Near Mint", "language": "EN", "quantity": 2,
            "market_price": null,
            "badge": {"label": "In collection", "tone": "neutral"}, "market": [],
            "cost": "12.50", "location": "A3·12", "listing_price": null, "vs_market": null, "margin": null,
            "listings": [], "added_at": "2026-12-20T10:00:00.000000+00:00", "lot": "PL-0412",
        })
    );
    for gone in [
        "ct_id",
        "category_id",
        "category_name",
        "is_product",
        "blueprint",
        "year",
        "owned_qty",
    ] {
        assert!(r.get(gone).is_none(), "{gone}");
    }
    h.db.with(|c| {
        c.execute(
            "UPDATE printing SET image_url = '', image_large_url = '' WHERE id = ?1",
            [SHEOLDRED],
        )?;
        Ok(())
    })
    .unwrap();
    let body = h.collection("").await;
    let r = row(&body, "Sheoldred, the Apocalypse");
    assert_eq!(
        (&r["image_url"], &r["image_large_url"]),
        (&json!(""), &json!(""))
    );
}

#[tokio::test]
async fn a_printing_gone_from_the_catalog_is_still_shown() {
    let h = harness().await;
    item(&h, SHEOLDRED);
    h.db.with(|c| {
        c.execute(
            "UPDATE printing SET in_catalog = 0 WHERE id = ?1",
            [SHEOLDRED],
        )?;
        Ok(())
    })
    .unwrap();
    let body = h.collection("").await;
    assert_eq!(row(&body, "Sheoldred, the Apocalypse")["in_catalog"], false);
}

// ---- prices ----

#[tokio::test]
async fn row_price_without_listing_is_null() {
    let h = harness().await;
    item(&h, SHEOLDRED);
    item(&h, ONE_RING);
    let data = h.collection("").await;
    assert!(row(&data, "Sheoldred, the Apocalypse")["market_price"].is_null());
    assert!(row(&data, "The One Ring")["market_price"].is_null());
    assert_eq!(data["stats"]["unique"], 2);
}

#[tokio::test]
async fn row_price_is_the_lowest_market_price() {
    let h = harness().await;
    let id = item(&h, SHEOLDRED);
    live(&h, id, "ct", 1300, Some(1275));
    live(&h, id, "cm", 1300, Some(1400));
    // a sold and a removed listing do not count, nor does an unpriced one
    let other = item(&h, COUNTERSPELL);
    listing(&h, other, "ct", Some(100), Some(5), "sold");
    let removed = live(&h, other, "cm", 100, Some(7));
    h.db.with(|c| {
        c.execute(
            "UPDATE listing SET pending_delete = 1 WHERE id = ?1",
            [removed],
        )?;
        Ok(())
    })
    .unwrap();
    let data = h.collection("").await;
    let r = row(&data, "Sheoldred, the Apocalypse");
    assert_eq!(r["market_price"], "12.75");
    assert!(r.get("price").is_none());
    assert_eq!(
        r["market"],
        json!([
            {"market": "cm", "price": "14.00", "offers": 3, "at": "2026-12-24T08:00:00+00:00"},
            {"market": "ct", "price": "12.75", "offers": 3, "at": "2026-12-24T08:00:00+00:00"},
        ])
    );
    assert_eq!(
        r["listings"],
        json!([{"market": "cm", "status": "published", "price": "13.00"},
               {"market": "ct", "status": "published", "price": "13.00"}])
    );
    let c = row(&data, "Counterspell");
    assert!(c["market_price"].is_null());
    assert_eq!(c["market"], json!([]));
    assert_eq!(c["listings"], json!([]));
    assert_eq!(c["badge"]["label"], "In collection");
}

#[tokio::test]
async fn order_market_min_across_markets() {
    let h = harness().await;
    let a = item(&h, SHEOLDRED);
    live(&h, a, "cm", 600, Some(500));
    live(&h, a, "ct", 600, Some(200));
    let b = item(&h, COUNTERSPELL);
    live(&h, b, "ct", 600, Some(300));
    item(&h, SOLITUDE); // no market price: last both ways
    assert_eq!(
        h.names("ordering=market").await,
        ["Sheoldred, the Apocalypse", "Counterspell", "Solitude"]
    );
    assert_eq!(
        h.names("ordering=-market").await,
        ["Counterspell", "Sheoldred, the Apocalypse", "Solitude"]
    );
    assert_eq!(h.names("market_min=2.5").await, ["Counterspell"]);
    assert_eq!(h.names("market_max=2").await, ["Sheoldred, the Apocalypse"]);
}

#[tokio::test]
async fn price_range_on_lowest_listing() {
    let h = harness().await;
    let a = item(&h, SHEOLDRED);
    live(&h, a, "cm", 1000, None);
    live(&h, a, "ct", 400, None);
    item(&h, COUNTERSPELL); // not listed: out of any price range
    assert_eq!(h.names("price_max=4").await, ["Sheoldred, the Apocalypse"]);
    assert!(h.names("price_min=5").await.is_empty());
    let data = h.collection("").await;
    assert_eq!(
        row(&data, "Sheoldred, the Apocalypse")["listing_price"],
        "4.00"
    );
}

#[tokio::test]
async fn vs_market_worst_gap() {
    let h = harness().await;
    let a = item(&h, SHEOLDRED);
    live(&h, a, "cm", 900, Some(1000));
    live(&h, a, "ct", 1200, Some(1000));
    let b = item(&h, COUNTERSPELL);
    live(&h, b, "ct", 1200, Some(0)); // a market price of 0: no gap
    let data = h.collection("").await;
    assert_eq!(
        row(&data, "Sheoldred, the Apocalypse")["vs_market"],
        "-10.0"
    );
    assert!(row(&data, "Counterspell")["vs_market"].is_null());
    assert_eq!(
        h.names("vs_market_max=-5").await,
        ["Sheoldred, the Apocalypse"]
    );
    assert!(h.names("vs_market_min=0").await.is_empty());
}

#[tokio::test]
async fn margin() {
    let h = harness().await;
    let a = New {
        cost: Some(200),
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    live(&h, a, "ct", 300, None);
    let b = item(&h, COUNTERSPELL); // no cost
    live(&h, b, "ct", 300, None);
    let c = New {
        cost: Some(400),
        ..new(SOLITUDE)
    }
    .insert(&h.db);
    live(&h, c, "ct", 500, None);
    let data = h.collection("").await;
    assert_eq!(row(&data, "Sheoldred, the Apocalypse")["margin"], "50");
    assert_eq!(row(&data, "Solitude")["margin"], "25");
    assert!(row(&data, "Counterspell")["margin"].is_null());
    assert_eq!(
        h.names("ordering=-margin").await,
        ["Sheoldred, the Apocalypse", "Solitude", "Counterspell"]
    );
    assert_eq!(
        h.names("ordering=margin").await,
        ["Solitude", "Sheoldred, the Apocalypse", "Counterspell"]
    );
    assert_eq!(
        h.names("margin_min=30").await,
        ["Sheoldred, the Apocalypse"]
    );
}

#[tokio::test]
async fn margin_and_vs_market_filter_on_the_displayed_value() {
    let h = harness().await;
    let a = New {
        cost: Some(500),
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    live(&h, a, "ct", 748, Some(750)); // margin 49.6, gap -0.27
    let b = New {
        cost: Some(500),
        ..new(COUNTERSPELL)
    }
    .insert(&h.db);
    live(&h, b, "ct", 740, Some(800)); // margin 48, gap -7.5
    let data = h.collection("").await;
    assert_eq!(row(&data, "Sheoldred, the Apocalypse")["margin"], "50");
    assert_eq!(
        h.names("margin_min=50").await,
        ["Sheoldred, the Apocalypse"]
    );
    assert_eq!(h.names("margin_max=49").await, ["Counterspell"]);
    assert_eq!(row(&data, "Sheoldred, the Apocalypse")["vs_market"], "-0.3");
    assert_eq!(
        h.names("vs_market_min=-0.3&vs_market_max=-0.3").await,
        ["Sheoldred, the Apocalypse"]
    );
    assert_eq!(
        h.names("vs_market_min=-0.25&vs_market_max=-0.25").await,
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn margin_rounds_half_away_from_zero() {
    let h = harness().await;
    let a = New {
        cost: Some(800),
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    live(&h, a, "ct", 796, None); // -0.5%
    let b = New {
        cost: Some(800),
        ..new(COUNTERSPELL)
    }
    .insert(&h.db);
    live(&h, b, "ct", 804, None); // +0.5%
    let data = h.collection("").await;
    assert_eq!(row(&data, "Sheoldred, the Apocalypse")["margin"], "-1");
    assert_eq!(row(&data, "Counterspell")["margin"], "1");
}

// ---- columns ----

#[tokio::test]
async fn blank_location_sorts_last_both_ways() {
    let h = harness().await;
    item(&h, SHEOLDRED);
    New {
        location: "B2",
        ..new(COUNTERSPELL)
    }
    .insert(&h.db);
    New {
        location: "A1",
        ..new(SOLITUDE)
    }
    .insert(&h.db);
    assert_eq!(
        h.names("ordering=location").await,
        ["Solitude", "Counterspell", "Sheoldred, the Apocalypse"]
    );
    assert_eq!(
        h.names("ordering=-location").await,
        ["Counterspell", "Solitude", "Sheoldred, the Apocalypse"]
    );
    assert_eq!(h.names("location=A1").await, ["Solitude"]);
    assert_eq!(
        h.names("location=A1,B2").await,
        ["Counterspell", "Solitude"]
    );
}

#[tokio::test]
async fn foil_and_set_filters() {
    let h = harness().await;
    New {
        foil: 1,
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    item(&h, COUNTERSPELL);
    assert_eq!(h.names("foil=1").await, ["Sheoldred, the Apocalypse"]);
    assert_eq!(h.names("foil=0").await, ["Counterspell"]);
    assert_eq!(h.names("foil=1,0").await.len(), 2);
    assert_eq!(h.names("foil=2").await.len(), 2);
    assert_eq!(h.names("set=DMR").await, ["Counterspell"]);
    assert_eq!(h.names("set=dmr").await, ["Counterspell"]);
    assert_eq!(h.names("set=dmr,dmu").await.len(), 2);
}

#[tokio::test]
async fn cond_multi_lot_exact_and_lang() {
    let h = harness().await;
    New {
        lot: Some("PL-0001"),
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    New {
        condition: "LP",
        lot: Some("PL-00010"),
        ..new(COUNTERSPELL)
    }
    .insert(&h.db);
    New {
        condition: "PL",
        ..new(SOLITUDE)
    }
    .insert(&h.db);
    h.db.with(|c| {
        c.execute(
            "UPDATE collection_item SET language = 'IT' WHERE printing_id = ?1",
            [SOLITUDE],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        h.names("cond=NM,LP").await,
        ["Counterspell", "Sheoldred, the Apocalypse"]
    );
    assert_eq!(h.names("cond=NM").await, ["Sheoldred, the Apocalypse"]);
    assert_eq!(h.names("cond=XX,PL").await, ["Solitude"]);
    assert_eq!(h.names("cond=XX").await.len(), 3);
    assert_eq!(h.names("lot=PL-0001").await, ["Sheoldred, the Apocalypse"]);
    assert_eq!(
        h.names("lot=pl-0001,PL-00010").await,
        ["Counterspell", "Sheoldred, the Apocalypse"]
    );
    assert_eq!(h.names("lang=IT").await, ["Solitude"]);
    assert_eq!(h.names("lang=it").await.len(), 3); // unknown value dropped: no filter
}

#[tokio::test]
async fn order_cond_by_grade_and_listing_state() {
    let h = harness().await;
    let live_item = New {
        condition: "PL",
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    live(&h, live_item, "ct", 900, Some(800));
    let under = New {
        condition: "M",
        ..new(COUNTERSPELL)
    }
    .insert(&h.db);
    live(&h, under, "ct", 900, Some(1000));
    let pending = New {
        condition: "LP",
        ..new(SOLITUDE)
    }
    .insert(&h.db);
    listing(&h, pending, "ct", Some(900), None, "to_publish");
    New {
        condition: "NM",
        ..new(RAGAVAN)
    }
    .insert(&h.db); // not listed
    assert_eq!(
        h.names("ordering=cond").await,
        [
            "Counterspell",
            "Ragavan, Nimble Pilferer",
            "Solitude",
            "Sheoldred, the Apocalypse"
        ]
    );
    assert_eq!(
        h.names("ordering=listing").await,
        [
            "Ragavan, Nimble Pilferer",
            "Solitude",
            "Counterspell",
            "Sheoldred, the Apocalypse"
        ]
    );
}

#[tokio::test]
async fn number_columns_and_unreadable_values_are_ignored() {
    let h = harness().await;
    New {
        quantity: 5,
        cost: Some(150),
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    New {
        quantity: 1,
        cost: Some(1000),
        ..new(COUNTERSPELL)
    }
    .insert(&h.db);
    item(&h, SOLITUDE);
    assert_eq!(h.names("qty_min=2").await, ["Sheoldred, the Apocalypse"]);
    assert_eq!(h.names("qty_max=1").await, ["Counterspell", "Solitude"]);
    assert_eq!(h.names("qty_min=1.5").await, ["Sheoldred, the Apocalypse"]);
    assert_eq!(
        h.names("cost_max=1.50").await,
        ["Sheoldred, the Apocalypse"]
    );
    assert_eq!(h.names("cost_min=2").await, ["Counterspell"]);
    assert_eq!(
        h.names("ordering=cost").await,
        ["Sheoldred, the Apocalypse", "Counterspell", "Solitude"]
    );
    assert_eq!(
        h.names("ordering=-cost").await,
        ["Counterspell", "Sheoldred, the Apocalypse", "Solitude"]
    );
    for junk in [
        "qty_min=abc",
        "qty_max=",
        "cost_min=1E%2B200000",
        "cost_max=-1E%2B200000",
        "cost_min=NaN",
        "cost_min=Infinity",
        "qty_min=1e999999999",
        "market_min=%20",
        "added_from=yesterday",
        "added_to=2026-13-45",
        "added_to=9999-12-31",
        "added_from=0001-01-01",
        "ordering=nonsense",
        "ordering=-q",
        "ordering=foil",
        "view=nonsense",
        "kind=junk",
    ] {
        assert_eq!(h.collection(junk).await["count"], 3, "{junk}");
    }
    assert_eq!(h.collection("qty_min=abc").await["filtered"], true);
}

#[tokio::test]
async fn added_filters_by_day_in_rome() {
    let h = harness().await;
    // 23:30 UTC on 1 Dec is already 2 Dec in Rome (UTC+1)
    New {
        created_at: "2026-12-01T23:30:00.000000+00:00",
        ..new(SHEOLDRED)
    }
    .insert(&h.db);
    New {
        created_at: "2026-12-02T23:30:00.000000+00:00",
        ..new(COUNTERSPELL)
    }
    .insert(&h.db); // 3 Dec in Rome
    New {
        created_at: "2026-07-01T22:30:00.000000+00:00",
        ..new(SOLITUDE)
    }
    .insert(&h.db); // 2 Jul, UTC+2
    assert_eq!(
        h.names("added_from=2026-12-02&added_to=2026-12-02").await,
        ["Sheoldred, the Apocalypse"]
    );
    assert_eq!(
        h.names("added_from=2026-12-03&added_to=2026-12-03").await,
        ["Counterspell"]
    );
    assert_eq!(
        h.names("added_from=2026-12-01&added_to=2026-12-01").await,
        Vec::<String>::new()
    );
    assert_eq!(h.names("added_from=2026-12-02").await.len(), 2);
    assert_eq!(h.names("added_to=2026-07-02").await, ["Solitude"]);
    assert_eq!(h.names("added_to=2026-07-01").await, Vec::<String>::new());
    assert_eq!(
        h.names("ordering=-added").await,
        ["Counterspell", "Sheoldred, the Apocalypse", "Solitude"]
    );
}

#[tokio::test]
async fn paging_with_ordering() {
    let h = harness().await;
    for _ in 0..60 {
        New {
            cost: Some(100),
            ..new(SHEOLDRED)
        }
        .insert(&h.db);
    }
    let first = h.collection("ordering=cost").await;
    let second = h.collection("ordering=cost&page=2").await;
    assert_eq!(first["count"], 60);
    let mut ids: Vec<i64> = first["results"]
        .as_array()
        .unwrap()
        .iter()
        .chain(second["results"].as_array().unwrap())
        .map(|r| r["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 60);
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 60);
}

// ---- views ----

#[tokio::test]
async fn views_count_with_the_other_filters() {
    let h = harness().await;
    for (printing, qty) in [(SHEOLDRED, 2), (COUNTERSPELL, 1), (SOLITUDE, 3)] {
        let id = New {
            quantity: qty,
            ..new(printing)
        }
        .insert(&h.db);
        live(&h, id, "ct", 900, Some(1000)); // below market
    }
    assert_eq!(h.collection("").await["views"]["below_market"], 3);
    let data = h.collection("qty_min=2").await;
    assert_eq!(data["views"]["below_market"], 2);
    assert_eq!(data["views"]["all"], 2);
    assert_eq!(data["stats"]["below_market"], 3); // the page's KPIs ignore the columns
    assert_eq!(data["filtered"], true);
    let data = h.collection("view=below_market&qty_min=2").await;
    assert_eq!(data["views"]["below_market"], 2);
    assert_eq!(data["views"]["all"], 2);
    assert_eq!(data["count"], 2);
    assert_eq!(data["view"], "below_market");
    assert_eq!(data["filtered"], true);
}

#[tokio::test]
async fn old_view_key_is_read_as_below_market() {
    let h = harness().await;
    let a = item(&h, SHEOLDRED);
    live(&h, a, "ct", 900, Some(1000));
    item(&h, COUNTERSPELL);
    let data = h.collection("view=below_trend").await;
    assert_eq!(data["view"], "below_market");
    assert_eq!(data["count"], 1);
}

#[tokio::test]
async fn the_views() {
    let h = harness().await;
    // below market: an active listing under its own market price
    let below = item(&h, SHEOLDRED);
    live(&h, below, "ct", 900, Some(1000));
    // at market, not below
    let at = item(&h, COUNTERSPELL);
    live(&h, at, "ct", 1000, Some(1000));
    // listed only through a sold listing: counts as not listed; and a removed one too
    let sold = item(&h, SOLITUDE);
    listing(&h, sold, "ct", Some(100), Some(10), "sold");
    // an error listing is listed (not_listed false) but is no market price
    let err = item(&h, RAGAVAN);
    listing(&h, err, "ct", None, None, "error");
    // bulk: lowest market price under 0.50
    let bulk = item(&h, ONE_RING);
    live(&h, bulk, "ct", 30, Some(49));
    let edge = item(&h, BOWMASTERS);
    live(&h, edge, "ct", 60, Some(50)); // exactly 0.50 is not bulk
                                        // stale: added over 90 days ago and still in stock; out of stock is not
    New {
        created_at: "2020-01-01T00:00:00.000000+00:00",
        ..new(THOUGHTSEIZE)
    }
    .insert(&h.db);
    New {
        created_at: "2020-01-01T00:00:00.000000+00:00",
        quantity: 0,
        ..new(PLAYMAT)
    }
    .insert(&h.db);
    let all = h.collection("").await;
    assert_eq!(
        all["views"],
        json!({"all": 8, "below_market": 2, "not_listed": 3, "stale": 1, "bulk": 1})
    );
    assert_eq!(
        h.names("view=below_market").await,
        ["Sheoldred, the Apocalypse", "The One Ring"]
    );
    assert_eq!(h.names("view=bulk").await, ["The One Ring"]);
    assert_eq!(h.names("view=stale").await, ["Thoughtseize"]);
    assert_eq!(
        h.names("view=not_listed").await,
        ["Dominaria United Playmat", "Solitude", "Thoughtseize"]
    );
    assert_eq!(all["stats"]["stale"], 1);
    assert_eq!(all["stats"]["not_listed"], 3);
}

#[tokio::test]
async fn stats_survive_overflowing_totals() {
    let h = harness().await;
    for id in [RAGAVAN, SHEOLDRED] {
        New {
            quantity: 2_147_483_647,
            cost: Some(9_999_999_999),
            ..new(id)
        }
        .insert(&h.db);
    }
    let data = h.collection("").await;
    assert_eq!(data["stats"]["unique"], 2);
    assert!(data["stats"]["cost_value"].is_string());
}

#[tokio::test]
async fn rows_carry_no_catalog_prices() {
    let h = harness().await;
    item(&h, SHEOLDRED);
    let body = h.collection("").await;
    let sheoldred = row(&body, "Sheoldred, the Apocalypse");
    assert!(sheoldred.get("price_eur").is_none());
    assert!(sheoldred.get("price_eur_foil").is_none());
}
