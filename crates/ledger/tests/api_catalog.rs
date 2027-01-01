mod common;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use ledger::api::{router, AppState, LaunchTicket};
use ledger::catalog::job::CatalogJob;
use ledger::catalog::{http, Sources};
use ledger::Db;
use serde_json::{json, Value};
use tower::ServiceExt;

struct Harness {
    app: Router,
    cookie: String,
    db: Db,
    _dir: tempfile::TempDir,
}

async fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    common::seed(&db);
    let sources = Sources {
        scryfall_api: "http://127.0.0.1:9".parse().unwrap(),
        cardtrader_web: "http://127.0.0.1:9".parse().unwrap(),
    };
    let job = CatalogJob::new(
        db.clone(),
        http::client(),
        sources,
        dir.path().join("cache"),
    );
    let (launch, ticket) = LaunchTicket::new();
    let app = router(AppState {
        db: db.clone(),
        catalog_job: job,
        sync_jobs: ledger::sync::job::SyncJobs::new(db.clone()),
        launch,
        images: ledger::images::ImageCache::new(dir.path().join("images"), http::client()),
        media_dir: dir.path().join("media"),
        data_dir: dir.path().to_path_buf(),
        ui_dir: None,
        ct_api_base: ledger::cardtrader::client::API_BASE.to_string(),
    });
    let res = app
        .clone()
        .oneshot(
            Request::get(format!("/launch?ticket={ticket}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let cookies: Vec<String> = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned())
        .collect();
    Harness {
        app,
        cookie: cookies.join("; "),
        db,
        _dir: dir,
    }
}

impl Harness {
    async fn get_raw(&self, uri: &str, cookie: bool) -> (StatusCode, Value) {
        let mut req = Request::get(uri);
        if cookie {
            req = req.header(header::COOKIE, &self.cookie);
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn catalog(&self, query: &str) -> Value {
        let (status, body) = self.get_raw(&format!("/api/catalog/?{query}"), true).await;
        assert_eq!(status, StatusCode::OK);
        body
    }
}

fn names(body: &Value) -> Vec<String> {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn requires_login() {
    let h = harness().await;
    let (status, body) = h.get_raw("/api/catalog/", false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "not_authenticated");
}

#[tokio::test]
async fn row_fields() {
    let h = harness().await;
    let body = h.catalog("q=sheoldred").await;
    let row = &body["results"][0];
    assert_eq!(
        row,
        &json!({
            "id": "mtg:dmu:107", "kind": "card", "name": "Sheoldred, the Apocalypse",
            "expansion_code": "dmu", "expansion_name": "Dominaria United", "number": "107", "variant": "",
            "rarity": "", "finishes": ["nonfoil", "foil"], "category": "",
            "image_url": "/api/images/mtg:dmu:107/normal", "image_large_url": "/api/images/mtg:dmu:107/large",
            "in_catalog": true, "year": 2022, "owned_qty": null, "sold_30d": 0, "owned_locations": [],
            "price_eur": null, "price_eur_foil": null,
        })
    );
    // a sealed product without a stored image has none
    let sealed = h.catalog("kind=sealed").await;
    assert_eq!(sealed["results"][0]["image_url"], "");
    assert_eq!(sealed["results"][0]["image_large_url"], "");
}

#[tokio::test]
async fn search_name_case_insensitive_substring() {
    let h = harness().await;
    let body = h.catalog("q=the%20apocal").await;
    assert_eq!(body["searched"], true);
    assert_eq!(names(&body), ["Sheoldred, the Apocalypse"]);
    assert_eq!(body["results"][0]["expansion_name"], "Dominaria United");
    assert!(body["results"][0]["owned_qty"].is_null());
}

#[tokio::test]
async fn set_and_number_filter_echoes_filters() {
    let h = harness().await;
    let body = h.catalog("set=mh2&number=0138").await;
    assert_eq!(body["results"][0]["id"], "mtg:mh2:138");
    assert_eq!(body["results"].as_array().unwrap().len(), 1);
    assert_eq!(
        body["filters"],
        json!({"q": "", "set": "mh2", "number": "138", "kind": "", "category": "", "owned": false,
               "rarity": "", "ordering": ""})
    );
}

#[tokio::test]
async fn kind_and_category_filters() {
    let h = harness().await;
    let body = h.catalog("kind=sealed").await;
    assert_eq!(body["searched"], true);
    assert_eq!(body["count"], 2);
    assert_eq!(body["filters"]["kind"], "sealed");
    let body = h.catalog("category=booster_box").await;
    assert_eq!(body["results"][0]["id"], "mtg:sealed:dmu-draft-booster-box");
    assert_eq!(body["filters"]["category"], "booster_box");
    assert_eq!(h.catalog("kind=card").await["count"], 12);
}

#[tokio::test]
async fn bad_kind_is_ignored() {
    let h = harness().await;
    let body = h.catalog("kind=accessory").await;
    assert_eq!(body["searched"], false);
    assert_eq!(body["filters"]["kind"], "");
}

#[tokio::test]
async fn categories_are_strings() {
    let h = harness().await;
    h.db.with(|c| {
        common::printing(c, "ltr", "900", "Some Box", "sealed", "etb");
        Ok(())
    })
    .unwrap();
    let (status, body) = h.get_raw("/api/catalog/categories/", true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!(["booster_box", "etb", "other"]));
}

#[tokio::test]
async fn owned_matches_nothing_in_an_empty_collection() {
    let h = harness().await;
    let body = h.catalog("owned=1").await;
    assert_eq!(body["count"], 0);
    assert_eq!(body["filters"]["owned"], true);
    assert_eq!(body["suggestion"], Value::Null);
}

#[tokio::test]
async fn no_criteria_lists_latest_releases() {
    let h = harness().await;
    let body = h.catalog("q=%20%20").await;
    assert_eq!(body["searched"], false);
    assert_eq!(
        body["filters"],
        json!({"q": "", "set": "", "number": "", "kind": "", "category": "", "owned": false,
               "rarity": "", "ordering": ""})
    );
    let ids: Vec<&str> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids[0], "mtg:ltr:154");
    assert_eq!(ids[6..8], ["mtg:neo:141", "mtg:neo:356"]);
    assert_eq!(
        (
            body["count"].as_i64(),
            body["page"].as_i64(),
            body["num_pages"].as_i64()
        ),
        (Some(14), Some(1), Some(1))
    );
    assert_eq!(body["rarities"], json!([]));
}

#[tokio::test]
async fn latest_releases_paginate() {
    let h = harness().await;
    h.db.with(|c| {
        common::expansion(c, "new", "NEW", Some("2026-01-01"));
        for i in 0..52 {
            common::printing(
                c,
                "new",
                &i.to_string(),
                &format!("Card {i:02}"),
                "card",
                "",
            );
        }
        Ok(())
    })
    .unwrap();
    let first = h.catalog("").await;
    let second = h.catalog("page=2").await;
    assert_eq!(second["searched"], false);
    assert_eq!(
        (
            second["count"].as_i64(),
            second["page"].as_i64(),
            second["num_pages"].as_i64()
        ),
        (Some(66), Some(2), Some(2))
    );
    assert!(first["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["expansion_code"] == "new"));
    let tail = second["results"].as_array().unwrap();
    assert_eq!(tail.len(), 16);
    assert_eq!(tail[14]["expansion_code"], "2xm");
}

#[tokio::test]
async fn pager_keeps_filters_and_clamps_pages() {
    let h = harness().await;
    h.db.with(|c| {
        common::expansion(c, "tdmu", "Tokens", Some("2022-09-09"));
        for i in 0..60 {
            common::printing(c, "tdmu", &i.to_string(), &format!("Token {i}"), "card", "");
        }
        Ok(())
    })
    .unwrap();
    let body = h.catalog("set=tdmu&page=2").await;
    assert_eq!(
        (
            body["count"].as_i64(),
            body["page"].as_i64(),
            body["num_pages"].as_i64(),
            body["results"].as_array().unwrap().len()
        ),
        (Some(60), Some(2), Some(2), 10)
    );
    assert_eq!(h.catalog("set=tdmu&page=9").await["page"], 2);
    assert_eq!(h.catalog("set=tdmu&page=0").await["page"], 2);
    assert_eq!(h.catalog("set=tdmu&page=abc").await["page"], 1);
}

#[tokio::test]
async fn no_results_message_and_suggestion() {
    let h = harness().await;
    let body = h.catalog("q=zzzz").await;
    assert_eq!(
        (&body["searched"], &body["count"], &body["results"]),
        (&json!(true), &json!(0), &json!([]))
    );
    assert_eq!(body["suggestion"], Value::Null);
    assert_eq!(body["num_pages"], 1);
    // a close name is suggested only when nothing was found
    let body = h.catalog("q=counterspel%20zz").await;
    assert_eq!(body["count"], 0);
    assert_eq!(body["suggestion"], "Counterspell");
    assert_eq!(h.catalog("q=counterspell").await["suggestion"], Value::Null);
}

#[tokio::test]
async fn ordering_and_ranges_are_accepted() {
    let h = harness().await;
    let body = h.catalog("set=mh2&ordering=-name").await;
    assert_eq!(names(&body)[0], "Urza’s Saga");
    assert_eq!(body["filters"]["ordering"], "-name");
    assert_eq!(
        h.catalog("set=mh2&year_min=abc&stock_max=x").await["count"],
        4
    );
    assert_eq!(h.catalog("year_min=2023&year_max=2023").await["count"], 3);
    assert_eq!(h.catalog("stock_min=1").await["count"], 0);
}

#[tokio::test]
async fn rarities_list_the_stored_rarities() {
    let h = harness().await;
    h.db.with(|c| {
        common::printing_with(c, "ltr", "1", "", "Rare One", "card", "", "rare");
        common::printing_with(c, "ltr", "2", "", "Common One", "card", "", "common");
        Ok(())
    })
    .unwrap();
    let body = h.catalog("rarity=rare").await;
    assert_eq!(body["rarities"], json!(["common", "rare"]));
    assert_eq!(names(&body), ["Rare One"]);
    assert_eq!(body["filters"]["rarity"], "rare");
}

#[tokio::test]
async fn huge_query_answers_200() {
    let h = harness().await;
    let q: String = (0..5000).map(|i| format!("w{i}+")).collect();
    let body = h.catalog(&format!("q={q}")).await;
    assert_eq!(body["count"], 0);
}

fn own(h: &Harness, printing: &str, quantity: i64, location: &str) {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO collection_item(printing_id, quantity, location, created_at, updated_at) \
             VALUES (?1, ?2, ?3, '2026-12-20T10:00:00+00:00', '2026-12-20T10:00:00+00:00')",
            rusqlite::params![printing, quantity, location],
        )?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn catalog_shows_owned_copies_and_locations() {
    let h = harness().await;
    own(&h, "mtg:dmu:107", 2, "A1");
    own(&h, "mtg:dmu:107", 3, "B2");
    own(&h, "mtg:dmu:107", 1, ""); // no location: not listed
    own(&h, "mtg:dmu:107", 1, "A1"); // a repeated location is listed once
    own(&h, "mtg:dmr:45", 0, "Z9"); // no copies left: not owned
    let body = h.catalog("q=sheoldred").await;
    assert_eq!(body["results"][0]["owned_qty"], 7);
    assert_eq!(body["results"][0]["owned_locations"], json!(["A1", "B2"]));
    let body = h.catalog("q=counterspell").await;
    assert!(body["results"][0]["owned_qty"].is_null());
    assert_eq!(body["results"][0]["owned_locations"], json!(["Z9"]));
    assert_eq!(body["results"][0]["sold_30d"], 0);
}

#[tokio::test]
async fn owned_filter_returns_only_owned() {
    let h = harness().await;
    own(&h, "mtg:dmu:107", 3, "");
    own(&h, "mtg:mh2:138", 1, "");
    own(&h, "mtg:dmr:45", 0, ""); // none left
    let body = h.catalog("owned=1").await;
    assert_eq!(
        names(&body),
        ["Ragavan, Nimble Pilferer", "Sheoldred, the Apocalypse"]
    );
    assert_eq!(body["count"], 2);
    assert_eq!(body["searched"], true);
    assert_eq!(h.catalog("stock_min=2").await["count"], 1);
    assert_eq!(h.catalog("stock_max=1").await["count"], 1);
    assert_eq!(h.catalog("stock_min=1&stock_max=3").await["count"], 2);
    assert_eq!(
        names(&h.catalog("owned=1&ordering=-stock").await)[0],
        "Sheoldred, the Apocalypse"
    );
    assert_eq!(
        names(&h.catalog("owned=1&ordering=stock").await)[0],
        "Ragavan, Nimble Pilferer"
    );
    // unowned printings sort last both ways
    assert_eq!(
        names(&h.catalog("set=mh2&ordering=stock").await)[0],
        "Ragavan, Nimble Pilferer"
    );
    assert_eq!(
        names(&h.catalog("set=mh2&ordering=-stock").await)[0],
        "Ragavan, Nimble Pilferer"
    );
}

/// An order of `state` paid `days_ago` days ago, selling `qty` copies of a fresh listing of `printing`'s item.
fn sell(h: &Harness, n: i64, printing: &str, state: &str, days_ago: i64, qty: i64) {
    let at = (chrono::Utc::now() - chrono::Duration::days(days_ago)).to_rfc3339();
    h.db.with(|c| {
        c.execute(
            "INSERT INTO collection_item(printing_id, quantity, created_at, updated_at) VALUES (?1, 5, 't', 't')",
            [printing],
        )?;
        let item = c.last_insert_rowid();
        c.execute(
            "INSERT INTO listing(item_id, market, quantity, status, updated_at) VALUES (?1, 'ct', 5, 'published', 't')",
            [item],
        )?;
        let listing = c.last_insert_rowid();
        c.execute(
            "INSERT INTO \"order\"(market, market_order_id, code, state, paid_at, updated_at) VALUES ('ct', ?1, ?1, ?2, ?3, 't')",
            rusqlite::params![n.to_string(), state, at],
        )?;
        let order = c.last_insert_rowid();
        c.execute(
            "INSERT INTO order_item(order_id, market_item_id, listing_id, name, quantity) VALUES (?1, ?1, ?2, 'x', ?3)",
            rusqlite::params![order, listing, qty],
        )?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn sold_30d_counts_recent_paid_orders() {
    let h = harness().await;
    sell(&h, 1, "mtg:dmu:107", "paid", 2, 2);
    sell(&h, 2, "mtg:dmu:107", "sent", 10, 1);
    sell(&h, 3, "mtg:dmu:107", "paid", 40, 4); // too old
    let body = h.catalog("q=sheoldred").await;
    assert_eq!(body["results"][0]["sold_30d"], 3);
    assert_eq!(
        h.catalog("q=counterspell").await["results"][0]["sold_30d"],
        0
    );
}

#[tokio::test]
async fn canceled_orders_are_not_sold() {
    let h = harness().await;
    sell(&h, 1, "mtg:dmu:107", "canceled", 1, 3);
    sell(&h, 2, "mtg:dmu:107", "closed", 1, 2);
    sell(&h, 3, "mtg:dmu:107", "paid", 1, 1);
    assert_eq!(h.catalog("q=sheoldred").await["results"][0]["sold_30d"], 1);
}

#[tokio::test]
async fn sold_filter_and_ordering() {
    let h = harness().await;
    sell(&h, 1, "mtg:dmu:107", "paid", 1, 3);
    sell(&h, 2, "mtg:mh2:138", "paid", 1, 1);
    assert_eq!(
        names(&h.catalog("sold_min=1&ordering=-sold").await),
        ["Sheoldred, the Apocalypse", "Ragavan, Nimble Pilferer"]
    );
    assert_eq!(
        names(&h.catalog("sold_min=1&ordering=sold").await),
        ["Ragavan, Nimble Pilferer", "Sheoldred, the Apocalypse"]
    );
    assert_eq!(h.catalog("sold_min=2").await["count"], 1);
    assert_eq!(h.catalog("sold_min=1&sold_max=2").await["count"], 1);
    let all = h.catalog("").await["count"].as_i64().unwrap();
    assert_eq!(
        h.catalog("sold_max=0").await["count"].as_i64().unwrap(),
        all - 2
    );
    assert_eq!(
        h.catalog("sold_min=0").await["count"].as_i64().unwrap(),
        all
    );
    assert_eq!(
        names(&h.catalog("ordering=-sold").await)[0],
        "Sheoldred, the Apocalypse"
    );
}

fn price(h: &Harness, printing: &str, eur: Option<i64>, foil: Option<i64>) {
    h.db.with(|c| {
        c.execute(
            "UPDATE printing SET price_eur_cents = ?1, price_eur_foil_cents = ?2 WHERE id = ?3",
            rusqlite::params![eur, foil, printing],
        )?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn prices_are_decimal_strings() {
    let h = harness().await;
    price(&h, "mtg:dmu:107", Some(4550), Some(12000));
    let row = &h.catalog("q=sheoldred").await["results"][0];
    assert_eq!(row["price_eur"], "45.50");
    assert_eq!(row["price_eur_foil"], "120.00");
}

#[tokio::test]
async fn prices_updated_at_is_the_scryfall_date() {
    let h = harness().await;
    assert_eq!(h.catalog("").await["prices_updated_at"], Value::Null);
    h.db.with(|c| {
        c.execute(
            "UPDATE catalog_state SET scryfall_updated_at = '2026-12-30T10:00:00+00:00'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        h.catalog("").await["prices_updated_at"],
        "2026-12-30T10:00:00+00:00"
    );
}

#[tokio::test]
async fn price_ordering_puts_unpriced_last() {
    let h = harness().await;
    price(&h, "mtg:dmu:107", Some(4550), None);
    price(&h, "mtg:mh2:138", Some(3000), None);
    for (ordering, first_two) in [
        (
            "price",
            ["Ragavan, Nimble Pilferer", "Sheoldred, the Apocalypse"],
        ),
        (
            "-price",
            ["Sheoldred, the Apocalypse", "Ragavan, Nimble Pilferer"],
        ),
    ] {
        let body = h.catalog(&format!("ordering={ordering}")).await;
        assert_eq!(names(&body)[..2], first_two, "{ordering}");
        assert_eq!(body["results"][2]["price_eur"], Value::Null, "{ordering}");
        assert_eq!(body["filters"]["ordering"], ordering);
    }
}

#[tokio::test]
async fn price_range_is_in_euros_with_decimals() {
    let h = harness().await;
    price(&h, "mtg:mh2:138", Some(30), None);
    price(&h, "mtg:dmu:107", Some(4550), None);
    assert_eq!(
        names(&h.catalog("price_min=0.3&price_max=0.3").await),
        ["Ragavan, Nimble Pilferer"]
    );
    assert_eq!(
        names(&h.catalog("price_min=0.31").await),
        ["Sheoldred, the Apocalypse"]
    );
    assert_eq!(
        names(&h.catalog("price_max=45.49").await),
        ["Ragavan, Nimble Pilferer"]
    );
    assert_eq!(h.catalog("price_min=0").await["count"], 2);
}
