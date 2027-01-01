//! `/api/repricing/` (rules, preview of a rule, preview and runs, quote, ad-hoc) over the in-process API.

mod common;

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use common::http::{harness, Harness};
use ledger::domain::RunTrigger;
use ledger::repricing::repricer;
use rusqlite::params;
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";
const SOLITUDE: &str = "mtg:mh2:32";
const RAGAVAN: &str = "mtg:mh2:138";
const BOX: &str = "mtg:sealed:dmu-draft-booster-box";

fn market_price_of(printing: &str) -> Option<i64> {
    match printing {
        SHEOLDRED => Some(1000),
        COUNTERSPELL => Some(333),
        SOLITUDE => Some(2000),
        BOX => Some(10000),
        _ => None,
    }
}

fn cents(price: &str) -> i64 {
    ledger::money::parse(price).unwrap()
}

fn item(h: &Harness, printing: &str, quantity: i64, cost: Option<&str>) -> i64 {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO collection_item(printing_id, quantity, cost_cents, foil, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 0, '2026-01-01', '2026-01-01')",
            params![printing, quantity, cost.map(cents)],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

/// A listing of `item` (market price: the printing's); `qty` copies.
fn listing(
    h: &Harness,
    item: i64,
    market: &str,
    price: Option<&str>,
    status: &str,
    qty: i64,
) -> i64 {
    h.db.with(|c| {
        let printing: String = c.query_row(
            "SELECT printing_id FROM collection_item WHERE id = ?1",
            [item],
            |r| r.get(0),
        )?;
        c.execute(
            "INSERT INTO listing(item_id, market, status, quantity, price_cents, market_price_cents, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, '2026-01-01')",
            params![item, market, status, qty, price.map(cents), market_price_of(&printing)],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

fn sql(h: &Harness, statement: &str, args: impl rusqlite::Params) {
    h.db.with(|c| {
        c.execute(statement, args)?;
        Ok(())
    })
    .unwrap();
}

fn price_of(h: &Harness, listing: i64) -> Option<i64> {
    h.db.with(|c| {
        Ok(c.query_row(
            "SELECT price_cents FROM listing WHERE id = ?1",
            [listing],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

fn status_of(h: &Harness, listing: i64) -> String {
    h.db.with(|c| {
        Ok(
            c.query_row("SELECT status FROM listing WHERE id = ?1", [listing], |r| {
                r.get(0)
            })?,
        )
    })
    .unwrap()
}

/// A stored price rule at the end (`Market -10` by default); `set` overrides columns.
fn rule(h: &Harness, name: &str, set: &str) -> i64 {
    h.db.with(|c| {
        let position: i64 = c.query_row("SELECT COUNT(*) + 1 FROM repricing_rule", [], |r| r.get(0))?;
        c.execute(
            "INSERT INTO repricing_rule(name, position, adjust_pct_hundredths, created_at, updated_at) \
             VALUES (?1, ?2, -1000, '2026-01-01', '2026-01-01')",
            params![name, position],
        )?;
        let id = c.last_insert_rowid();
        if !set.is_empty() {
            c.execute(&format!("UPDATE repricing_rule SET {set} WHERE id = ?1"), [id])?;
        }
        Ok(id)
    })
    .unwrap()
}

async fn post(h: &Harness, uri: &str, body: Value) -> (StatusCode, Value) {
    h.send("POST", uri, Some(body)).await
}

async fn get(h: &Harness, uri: &str) -> Value {
    let (status, body) = h.get_raw(uri, true).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}

async fn rules(h: &Harness) -> Vec<Value> {
    get(h, "/api/repricing/rules/").await["results"]
        .as_array()
        .unwrap()
        .clone()
}

async fn rule_names(h: &Harness) -> Vec<(String, i64)> {
    rules(h)
        .await
        .iter()
        .map(|r| {
            (
                r["name"].as_str().unwrap().to_owned(),
                r["position"].as_i64().unwrap(),
            )
        })
        .collect()
}

// ---- rules ----

#[tokio::test]
async fn create_list_and_stats() {
    let h = harness().await;
    let it = item(&h, SHEOLDRED, 1, None);
    listing(&h, it, "ct", Some("12.00"), "published", 1);
    sql(
        &h,
        "UPDATE printing SET rarity = 'Mythic' WHERE id = ?1",
        [SHEOLDRED],
    );
    let (status, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({
            "name": "Mythics", "kind": "price", "reference": "market", "adjust_pct": "-5",
            "adjust_abs": "0.10", "round_to": "0.10",
            "conditions": [{"field": "rarity", "op": "in", "value": ["Mythic"]},
                           {"field": "market", "op": "between", "value": ["1", "50"]}],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["messages"],
        json!([{"level": "success", "text": "Rule Mythics created."}])
    );
    let all = rules(&h).await;
    assert_eq!(all.len(), 1);
    let r = &all[0];
    for (k, v) in [
        ("id", body["id"].clone()),
        ("name", json!("Mythics")),
        ("position", json!(1)),
        ("kind", json!("price")),
        ("reference", json!("market")),
        ("adjust_pct", json!("-5.00")),
        ("adjust_abs", json!("0.10")),
        ("round_to", json!("0.10")),
        ("interval_days", Value::Null),
        ("enabled", json!(true)),
        ("draft", json!(false)),
    ] {
        assert_eq!(r[k], v, "{k}");
    }
    assert_eq!(
        r["conditions"],
        json!([{"field": "rarity", "op": "in", "value": ["Mythic"]},
               {"field": "market", "op": "between", "value": ["1", "50"]}])
    );
    assert_eq!(
        r["stats"],
        json!({"matched": 1, "last_moved": null, "last_blocked": null})
    );
    assert!(r["created_at"].is_string() && r["updated_at"].is_string());
}

#[tokio::test]
async fn position() {
    let h = harness().await;
    rule(&h, "a", "");
    rule(&h, "b", "");
    let (status, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "first", "position": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    post(&h, "/api/repricing/rules/", json!({"name": "last"})).await;
    let names = rule_names(&h).await;
    assert_eq!(
        names,
        [("first", 1), ("a", 2), ("b", 3), ("last", 4)].map(|(n, p)| (n.to_owned(), p))
    );
}

#[tokio::test]
async fn patch_keeps_absent_fields_and_moves() {
    let h = harness().await;
    let a = rule(&h, "a", "round_to = '0.50'");
    rule(&h, "b", "");
    let (status, body) = h
        .send(
            "PATCH",
            &format!("/api/repricing/rules/{a}/"),
            Some(json!({"enabled": false, "position": 2})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"][0]["text"], "Rule a saved.");
    let all = rules(&h).await;
    assert_eq!(
        all.iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["b", "a"]
    );
    let moved = &all[1];
    assert_eq!(
        (
            &moved["enabled"],
            &moved["round_to"],
            &moved["adjust_pct"],
            &moved["position"]
        ),
        (&json!(false), &json!("0.50"), &json!("-10.00"), &json!(2))
    );
    let (status, _) = h
        .send(
            "PATCH",
            "/api/repricing/rules/999/",
            Some(json!({"name": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_renumbers() {
    let h = harness().await;
    rule(&h, "a", "");
    let b = rule(&h, "b", "");
    rule(&h, "c", "");
    let (status, body) = h
        .send("DELETE", &format!("/api/repricing/rules/{b}/"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["messages"][0]["text"], "Rule b deleted.");
    assert_eq!(
        rule_names(&h).await,
        [("a".to_owned(), 1), ("c".to_owned(), 2)]
    );
    let (status, _) = h
        .send("DELETE", &format!("/api/repricing/rules/{b}/"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn reorder() {
    let h = harness().await;
    let a = rule(&h, "a", "");
    rule(&h, "b", "");
    let c = rule(&h, "c", "");
    let (status, _) = post(&h, "/api/repricing/rules/reorder/", json!({"ids": [c, a]})).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<_> = rule_names(&h).await.into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["c", "a", "b"]);
    for ids in [
        json!([9999]),
        json!([a, a]),
        json!("x"),
        json!([true]),
        json!(null),
    ] {
        let (status, body) = post(&h, "/api/repricing/rules/reorder/", json!({"ids": ids})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{ids}");
        assert!(body["ids"].is_array());
    }
}

#[tokio::test]
async fn over_time_needs_interval_and_uses_current() {
    let h = harness().await;
    let (status, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "drop", "kind": "over_time", "adjust_pct": "-5"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body,
        json!({"interval_days": ["An over-time rule needs its interval in days."]})
    );
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "drop", "kind": "over_time", "adjust_pct": "-5", "interval_days": 7, "reference": "market"}),
    )
    .await;
    let id = body["id"].as_i64().unwrap();
    let row: (String, Option<i64>) =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT reference, interval_days FROM repricing_rule WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(row, ("current".to_owned(), Some(7)));
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "p", "interval_days": 7}),
    )
    .await;
    let id = body["id"].as_i64().unwrap();
    let interval: Option<i64> =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT interval_days FROM repricing_rule WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(interval, None);
}

#[tokio::test]
async fn condition_validation() {
    let h = harness().await;
    let bad = [
        json!("x"),
        json!([{"field": "color", "op": "in", "value": ["R"]}]),
        json!([{"field": "foil", "op": "in", "value": ["1"]}]),
        json!([{"field": "foil", "op": "eq", "value": "yes"}]),
        json!([{"field": "set", "op": "in", "value": []}]),
        json!([{"field": "set", "op": "in", "value": "dmu"}]),
        json!([{"field": "set", "op": "in", "value": null}]),
        json!([{"field": "set", "op": "in", "value": [null]}]),
        json!([{"field": "set", "op": "in", "value": [1]}]),
        json!([{"field": "set", "op": "in", "value": ["  "]}]),
        json!([{"field": "market", "op": "gte", "value": "abc"}]),
        json!([{"field": "market", "op": "gte", "value": null}]),
        json!([{"field": "market", "op": "between", "value": ["5", "1"]}]),
        json!([{"field": "market", "op": "between", "value": "5"}]),
        json!([{"field": "market", "op": "between", "value": ["1"]}]),
        json!([{"field": "market", "op": "gte", "value": "-1"}]),
        json!([{"field": "listed_days", "op": "between", "value": ["1", "5"]}]),
        json!([{"field": "rarity", "op": "in", "value": ["rare"], "extra": 1}]),
        json!([{"field": "game", "op": "in", "value": ["mtg"]}]),
        json!([5]),
        json!(5),
    ];
    for conditions in bad {
        let (status, body) = post(
            &h,
            "/api/repricing/rules/",
            json!({"name": "x", "conditions": conditions}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{conditions}");
        assert!(body.get("conditions").is_some(), "{conditions}: {body}");
    }
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "conditions": [{"field": "set", "op": "in", "value": ["a"]}, {"field": "color", "op": "in", "value": ["R"]}]}),
    )
    .await;
    assert_eq!(
        body["conditions"],
        json!(["Condition 2: unknown field 'color'."])
    );
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "round_to": "0.07"}),
    )
    .await;
    assert!(body.get("round_to").is_some());
    let (_, body) = post(&h, "/api/repricing/rules/", json!({"kind": "price"})).await;
    assert_eq!(body["name"], json!(["This field is required."]));
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "adjust_pct": "-100"}),
    )
    .await;
    assert_eq!(
        body["adjust_pct"],
        json!(["Ensure this value is greater than or equal to -99."])
    );
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "adjust_abs": "1.234"}),
    )
    .await;
    assert_eq!(
        body["adjust_abs"],
        json!(["Ensure that there are no more than 2 decimal places."])
    );
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "adjust_abs": "abc"}),
    )
    .await;
    assert_eq!(body["adjust_abs"], json!(["Enter a number."]));
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "interval_days": 400}),
    )
    .await;
    assert_eq!(
        body["interval_days"],
        json!(["Ensure this value is less than or equal to 365."])
    );
    let (_, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "position": 0}),
    )
    .await;
    assert_eq!(
        body["position"],
        json!(["Ensure this value is greater than or equal to 1."])
    );
    let (status, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "ok", "conditions": [
            {"field": "listed_days", "op": "gte", "value": 30}, {"field": "foil", "op": "eq", "value": true}]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_i64().unwrap();
    let stored: String =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT conditions FROM repricing_rule WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&stored).unwrap(),
        json!([{"field": "listed_days", "op": "gte", "value": "30"}, {"field": "foil", "op": "eq", "value": true}])
    );
}

#[tokio::test]
async fn reference_trend_refused() {
    let h = harness().await;
    for reference in ["trend", "low", "avg7", "avg30"] {
        let (status, body) = post(
            &h,
            "/api/repricing/rules/",
            json!({"name": "x", "reference": reference}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{reference}");
        assert!(body.get("reference").is_some());
    }
    let (status, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "conditions": [{"field": "trend", "op": "gte", "value": "1"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.get("conditions").is_some());
    assert!(rules(&h).await.is_empty());
}

#[tokio::test]
async fn stats_after_a_run() {
    let h = harness().await;
    rule(&h, "cheap", "adjust_pct_hundredths = -5000");
    rule(&h, "floor", "kind = 'floor', adjust_pct_hundredths = -2000");
    let a = item(&h, SHEOLDRED, 1, None);
    listing(&h, a, "ct", Some("12.00"), "published", 1); // 12.00 -> 5.00, held at market - 20% = 8.00
    let b = item(&h, SOLITUDE, 1, None);
    let l = listing(&h, b, "ct", Some("10.00"), "published", 1);
    sql(
        &h,
        "UPDATE listing SET market_price_cents = NULL WHERE id = ?1",
        [l],
    ); // no market price: unchanged
    post(&h, "/api/repricing/run/", json!({})).await;
    let by_name: std::collections::HashMap<String, Value> = rules(&h)
        .await
        .into_iter()
        .map(|r| (r["name"].as_str().unwrap().to_owned(), r["stats"].clone()))
        .collect();
    assert_eq!(
        by_name["cheap"],
        json!({"matched": 2, "last_moved": 1, "last_blocked": 0})
    );
    assert_eq!(
        by_name["floor"],
        json!({"matched": 2, "last_moved": 1, "last_blocked": 1})
    );
}

#[tokio::test]
async fn stats_skip_quiet_runs() {
    let h = harness().await;
    rule(&h, "cheap", "adjust_pct_hundredths = -5000");
    let a = item(&h, SHEOLDRED, 1, None);
    listing(&h, a, "ct", Some("12.00"), "published", 1);
    post(&h, "/api/repricing/run/", json!({})).await;
    h.db.with(|c| {
        repricer::run(c, RunTrigger::Sync)?;
        Ok(())
    })
    .unwrap();
    post(&h, "/api/repricing/run/", json!({})).await; // quiet but kept
    let runs: i64 =
        h.db.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM repricing_run", [], |r| r.get(0))?))
            .unwrap();
    assert_eq!(runs, 2);
    assert_eq!(rules(&h).await[0]["stats"]["last_moved"], 1);
}

// ---- preview of a rule ----

#[tokio::test]
async fn rule_preview_counts() {
    let h = harness().await;
    for (printing, price, status) in [
        (SHEOLDRED, Some("12.00"), "published"), // market 10 -> 9.00: down
        (COUNTERSPELL, Some("1.00"), "published"), // 3.33 -> 3.00: up
        (SOLITUDE, Some("18.00"), "published"),  // 20 -> 18.00: no move
        (RAGAVAN, Some("5.00"), "published"),    // no market price
        (BOX, None, "to_publish"),               // 100 -> 90.00: a first price
    ] {
        let it = item(&h, printing, 1, None);
        listing(&h, it, "ct", price, status, 1);
    }
    let body = json!({"name": "", "kind": "price", "reference": "market", "adjust_pct": "-10", "enabled": false});
    let (status, out) = post(&h, "/api/repricing/rules/preview/", body).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(out, json!({"matched": 5, "moves": 3, "up": 1, "down": 1}));
    assert!(rules(&h).await.is_empty());
}

#[tokio::test]
async fn rule_preview_treats_a_non_object_body_as_an_empty_one() {
    let h = harness().await;
    for body in [json!([1, 2]), json!(5), json!("x")] {
        let (status, out) = post(&h, "/api/repricing/rules/preview/", body).await;
        assert_eq!(status, StatusCode::OK, "{out}"); // like {}: no panic
    }
}

#[tokio::test]
async fn rule_preview_at_its_position() {
    let h = harness().await;
    let it = item(&h, SHEOLDRED, 1, None);
    listing(&h, it, "ct", Some("12.00"), "published", 1);
    let first = rule(&h, "first", "adjust_pct_hundredths = 2000"); // 12.00: no move
    let body = json!({"name": "new", "reference": "market", "adjust_pct": "-10"});
    let moves = |b: Value| async {
        let (status, out) = post(&h, "/api/repricing/rules/preview/", b).await;
        assert_eq!(status, StatusCode::OK, "{out}");
        out["moves"].as_i64().unwrap()
    };
    assert_eq!(moves(body.clone()).await, 0); // last: first wins
    let mut at_one = body.clone();
    at_one["position"] = json!(1);
    assert_eq!(moves(at_one).await, 1);
    let mut replacing = body;
    replacing["id"] = json!(first);
    assert_eq!(moves(replacing).await, 1); // replacing the saved rule, at its position
}

#[tokio::test]
async fn rule_preview_invalid() {
    let h = harness().await;
    let (status, _) = post(&h, "/api/repricing/rules/preview/", json!({"kind": "boom"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = post(
        &h,
        "/api/repricing/rules/preview/",
        json!({"id": 999, "name": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = post(&h, "/api/repricing/rules/preview/", json!({"id": "a"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["id"], json!(["A rule id."]));
}

// ---- preview and runs ----

struct World {
    published: i64,
    waiting: i64,
    paused: i64,
    counterspell: i64,
    rule: i64,
}

fn world(h: &Harness) -> World {
    let sheoldred = item(h, SHEOLDRED, 2, None);
    let published = listing(h, sheoldred, "ct", Some("12.00"), "published", 2);
    sql(
        h,
        "UPDATE listing SET market_listing_id = '77' WHERE id = ?1",
        [published],
    );
    let other = item(h, SHEOLDRED, 1, None);
    let waiting = listing(h, other, "ct", Some("12.00"), "to_publish", 1);
    let counterspell = item(h, COUNTERSPELL, 1, None);
    let paused = listing(h, counterspell, "ct", Some("1.00"), "paused", 1);
    let solitude = item(h, SOLITUDE, 1, None);
    listing(h, solitude, "ct", Some("5.00"), "error", 1);
    let solitude = item(h, SOLITUDE, 1, None);
    listing(h, solitude, "ct", Some("5.00"), "sold", 1);
    let rule = rule(h, "Market -10", "");
    World {
        published,
        waiting,
        paused,
        counterspell,
        rule,
    }
}

#[tokio::test]
async fn preview() {
    let h = harness().await;
    let w = world(&h);
    let data = get(&h, "/api/repricing/preview/").await;
    assert_eq!(
        data["totals"],
        json!({"changes": 3, "raised": 1, "lowered": 2, "value_delta": "-7.00", "blocked": 0})
    );
    assert_eq!(
        data["biggest"][0],
        json!({"listing_id": w.published, "name": "Sheoldred, the Apocalypse", "set_code": "DMU", "condition": "NM",
               "foil": false, "from": "12.00", "to": "9.00"})
    );
    assert_eq!(data["biggest"].as_array().unwrap().len(), 3);
    assert_eq!(
        (&data["count"], &data["page"], &data["num_pages"]),
        (&json!(3), &json!(1), &json!(1))
    );
    let row = data["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["listing_id"] == w.paused)
        .unwrap();
    assert_eq!(
        *row,
        json!({"listing_id": w.paused, "item_id": w.counterspell, "name": "Counterspell", "set_code": "DMR",
               "condition": "NM", "language": "EN", "foil": false, "from": "1.00", "to": "3.00",
               "rule": "Market -10", "floor_rule": null, "blocked_by_floor": false})
    );
    // a leftover `market` filter is ignored, not rejected
    for market in ["ct", "cm", "xx"] {
        let all = get(&h, &format!("/api/repricing/preview/?market={market}")).await;
        assert_eq!(all["results"].as_array().unwrap().len(), 3, "{market}");
    }
    assert_eq!(price_of(&h, w.published), Some(1200)); // nothing saved
    let runs: i64 =
        h.db.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM repricing_run", [], |r| r.get(0))?))
            .unwrap();
    assert_eq!(runs, 0);
}

#[tokio::test]
async fn preview_columns_ordering_and_pages() {
    let h = harness().await;
    let w = world(&h);
    let ids = |body: &Value| -> Vec<i64> {
        body["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["listing_id"].as_i64().unwrap())
            .collect()
    };
    // by the rules' order (the listings' order) by default
    assert_eq!(ids(&get(&h, "/api/repricing/preview/").await).len(), 3);
    assert_eq!(
        ids(&get(&h, "/api/repricing/preview/?name=counter").await),
        [w.paused]
    );
    assert_eq!(
        ids(&get(&h, "/api/repricing/preview/?q=DMU").await),
        [w.published, w.waiting]
    );
    assert_eq!(
        ids(&get(&h, "/api/repricing/preview/?set=dmr").await),
        [w.paused]
    );
    assert_eq!(
        ids(&get(&h, "/api/repricing/preview/?new_max=3").await),
        [w.paused]
    );
    assert_eq!(
        ids(&get(&h, "/api/repricing/preview/?old_min=2").await).len(),
        2
    );
    assert_eq!(
        ids(&get(&h, "/api/repricing/preview/?ordering=new").await)[0],
        w.paused
    );
    assert_eq!(
        ids(&get(
            &h,
            "/api/repricing/preview/?ordering=-old&foil=0&cond=NM&lang=EN"
        )
        .await)
        .len(),
        3
    );
    assert!(ids(&get(&h, "/api/repricing/preview/?blocked=1").await).is_empty());
    assert_eq!(
        ids(&get(&h, "/api/repricing/preview/?rule=market").await).len(),
        3
    );
    assert_eq!(
        ids(&get(&h, "/api/repricing/preview/?ordering=nonsense&new_max=abc").await).len(),
        3
    );
    // a page out of range is the last
    assert_eq!(get(&h, "/api/repricing/preview/?page=9").await["page"], 1);
}

#[tokio::test]
async fn preview_blocked_by_floor() {
    let h = harness().await;
    let w = world(&h);
    rule(
        &h,
        "floor",
        "kind = 'floor', adjust_pct_hundredths = -3000, adjust_abs_cents = 50",
    );
    let data = get(&h, "/api/repricing/preview/").await;
    let find = |data: &Value, id: i64| {
        data["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["listing_id"] == id)
            .unwrap()
            .clone()
    };
    let row = find(&data, w.published);
    assert_eq!(
        (&row["to"], &row["floor_rule"], &row["blocked_by_floor"]),
        (&json!("9.00"), &Value::Null, &json!(false))
    );
    sql(
        &h,
        "UPDATE repricing_rule SET adjust_pct_hundredths = -5000 WHERE id = ?1",
        [w.rule],
    );
    let data = get(&h, "/api/repricing/preview/").await;
    let row = find(&data, w.published);
    assert_eq!(
        (&row["to"], &row["floor_rule"], &row["blocked_by_floor"]),
        (&json!("7.50"), &json!("floor"), &json!(true))
    );
    assert_eq!(data["totals"]["blocked"], 3);
    let blocked = get(&h, "/api/repricing/preview/?blocked=1").await;
    assert_eq!(blocked["count"], 3);
}

#[tokio::test]
async fn run_applies() {
    let h = harness().await;
    let w = world(&h);
    let (status, data) = post(&h, "/api/repricing/run/", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&data["changes"], &data["raised"], &data["lowered"]),
        (&json!(3), &json!(1), &json!(2))
    );
    assert_eq!(
        data["messages"],
        json!([{"level": "success", "text": "Repriced 3 listings: 1 up, 2 down. The next sync pushes them."}])
    );
    assert_eq!(
        (price_of(&h, w.published), status_of(&h, w.published)),
        (Some(900), "to_publish".into())
    );
    assert_eq!(
        (price_of(&h, w.waiting), status_of(&h, w.waiting)),
        (Some(900), "to_publish".into())
    );
    assert_eq!(
        (price_of(&h, w.paused), status_of(&h, w.paused)),
        (Some(300), "paused".into())
    );
    let run_id = data["run_id"].as_i64().unwrap();
    let row: (String, i64, i64, Option<String>) = h
        .db
        .with(|c| {
            Ok(c.query_row(
                "SELECT trigger, changes, value_delta_cents, finished_at FROM repricing_run WHERE id = ?1",
                [run_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?)
        })
        .unwrap();
    assert_eq!((row.0.as_str(), row.1, row.2), ("manual", 3, -700));
    assert!(row.3.is_some());
    let (_, again) = post(&h, "/api/repricing/run/", json!({})).await;
    assert_eq!(again["changes"], 0);
    assert_eq!(again["messages"][0]["text"], "No price to change.");
}

#[tokio::test]
async fn run_message_of_one_listing() {
    let h = harness().await;
    rule(&h, "r", "");
    let it = item(&h, SHEOLDRED, 1, None);
    listing(&h, it, "ct", Some("12.00"), "published", 1);
    let (_, data) = post(&h, "/api/repricing/run/", json!({})).await;
    assert_eq!(
        data["messages"][0]["text"],
        "Repriced 1 listing: 0 up, 1 down. The next sync pushes them."
    );
}

#[tokio::test]
async fn hold_below_cost_and_seller_rounding() {
    let h = harness().await;
    let w = world(&h);
    sql(
        &h,
        "UPDATE settings SET hold_below_cost = 1, price_rounding = '0.50' WHERE id = 1",
        [],
    );
    let sheoldred: i64 =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT item_id FROM listing WHERE id = ?1",
                [w.published],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    sql(
        &h,
        "UPDATE collection_item SET cost_cents = 980 WHERE id = ?1",
        [sheoldred],
    );
    post(&h, "/api/repricing/run/", json!({})).await;
    assert_eq!(price_of(&h, w.published), Some(1000)); // 9.00 held at cost 9.80, up to 0.50
    assert_eq!(price_of(&h, w.paused), Some(300));
}

#[tokio::test]
async fn runs_and_detail() {
    let h = harness().await;
    let w = world(&h);
    let run_id = post(&h, "/api/repricing/run/", json!({})).await.1["run_id"]
        .as_i64()
        .unwrap();
    let runs = get(&h, "/api/repricing/runs/").await["results"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(runs.len(), 1);
    let mut run = runs[0].clone();
    assert!(run["started_at"].is_string() && run["finished_at"].is_string());
    run.as_object_mut().unwrap().remove("started_at");
    run.as_object_mut().unwrap().remove("finished_at");
    assert_eq!(
        run,
        json!({"id": run_id, "trigger": "manual", "dry_run": false, "changes": 3, "raised": 1, "lowered": 2,
               "value_delta": "-7.00", "blocked": 0})
    );
    let detail = get(&h, &format!("/api/repricing/runs/{run_id}/")).await;
    assert_eq!(
        (
            &detail["id"],
            &detail["count"],
            &detail["page"],
            &detail["num_pages"]
        ),
        (&json!(run_id), &json!(3), &json!(1), &json!(1))
    );
    assert_eq!(detail["changes"], 3);
    assert_eq!(
        detail["results"][0],
        json!({"listing_id": w.paused, "item_id": w.counterspell, "name": "Counterspell", "set_code": "DMR",
               "condition": "NM", "language": "EN", "foil": false, "from": "1.00", "to": "3.00",
               "rule": "Market -10", "floor_rule": null, "blocked_by_floor": false})
    );
    // the change stays readable after its rule and listing are gone
    sql(&h, "DELETE FROM repricing_rule WHERE id = ?1", [w.rule]);
    sql(&h, "DELETE FROM listing WHERE id = ?1", [w.paused]);
    let row = get(&h, &format!("/api/repricing/runs/{run_id}/")).await["results"][0].clone();
    assert_eq!(
        (&row["listing_id"], &row["name"], &row["rule"]),
        (&Value::Null, &json!("Counterspell"), &json!("Market -10"))
    );
    let (status, _) = h.get_raw("/api/repricing/runs/9999/", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn runs_and_detail_columns() {
    let h = harness().await;
    world(&h);
    let run_id = post(&h, "/api/repricing/run/", json!({})).await.1["run_id"]
        .as_i64()
        .unwrap();
    let names = |body: &Value| -> Vec<String> {
        body["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let base = format!("/api/repricing/runs/{run_id}/");
    assert_eq!(
        names(&get(&h, &base).await),
        [
            "Counterspell",
            "Sheoldred, the Apocalypse",
            "Sheoldred, the Apocalypse"
        ]
    );
    assert_eq!(
        names(&get(&h, &format!("{base}?ordering=-new")).await)[0],
        "Sheoldred, the Apocalypse"
    );
    assert_eq!(names(&get(&h, &format!("{base}?market=cm")).await).len(), 3); // ignored
    assert_eq!(
        names(&get(&h, &format!("{base}?q=dmr")).await),
        ["Counterspell"]
    );
    assert_eq!(
        names(&get(&h, &format!("{base}?old_max=1.5&rule=-10")).await),
        ["Counterspell"]
    );
    assert_eq!(get(&h, &format!("{base}?blocked=1")).await["count"], 0);
    async fn runs(h: &Harness, q: &str) -> Value {
        get(h, &format!("/api/repricing/runs/{q}")).await
    }
    assert_eq!(
        runs(&h, "?trigger=manual").await["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        runs(&h, "?trigger=sync").await["results"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        runs(&h, "?changes_min=3&changes_max=3&delta_max=-7").await["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        runs(&h, "?changes_min=4").await["results"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let tomorrow = (Utc::now() + Duration::days(2))
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(
        runs(&h, &format!("?started_from={today}")).await["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        runs(&h, &format!("?started_from={tomorrow}")).await["results"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[tokio::test]
async fn keeps_the_last_50_runs() {
    let h = harness().await;
    world(&h);
    for _ in 0..51 {
        sql(
            &h,
            "INSERT INTO repricing_run(started_at) VALUES ('2026-01-01T00:00:00.000000+00:00')",
            [],
        );
    }
    let newest = post(&h, "/api/repricing/run/", json!({})).await.1["run_id"]
        .as_i64()
        .unwrap();
    let (count, has_newest): (i64, bool) =
        h.db.with(|c| {
            Ok((
                c.query_row("SELECT COUNT(*) FROM repricing_run", [], |r| r.get(0))?,
                c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM repricing_run WHERE id = ?1)",
                    [newest],
                    |r| r.get(0),
                )?,
            ))
        })
        .unwrap();
    assert_eq!((count, has_newest), (repricer::KEEP_RUNS as i64, true));
}

#[tokio::test]
async fn drafts_and_disabled_rules_do_nothing() {
    let h = harness().await;
    let w = world(&h);
    sql(
        &h,
        "UPDATE repricing_rule SET draft = 1 WHERE id = ?1",
        [w.rule],
    );
    assert_eq!(
        get(&h, "/api/repricing/preview/").await["totals"]["changes"],
        0
    );
    sql(
        &h,
        "UPDATE repricing_rule SET draft = 0, enabled = 0 WHERE id = ?1",
        [w.rule],
    );
    assert_eq!(
        get(&h, "/api/repricing/preview/").await["totals"]["changes"],
        0
    );
}

#[tokio::test]
async fn sealed_conditions_and_set_code() {
    let h = harness().await;
    let w = world(&h);
    let boxed = item(&h, BOX, 1, None);
    let l = listing(&h, boxed, "ct", Some("50.00"), "published", 1);
    sql(
        &h,
        "UPDATE repricing_rule SET conditions = ?2 WHERE id = ?1",
        params![
            w.rule,
            json!([{"field": "is_product", "op": "eq", "value": true}]).to_string()
        ],
    );
    let body = get(&h, "/api/repricing/preview/").await;
    let rows: Vec<(i64, String, String)> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["listing_id"].as_i64().unwrap(),
                r["set_code"].as_str().unwrap().to_owned(),
                r["to"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(rows, [(l, "DMU".to_owned(), "90.00".to_owned())]);
}

// ---- quote ----

async fn quote(h: &Harness, query: &str) -> Value {
    let body = get(h, &format!("/api/repricing/quote/?{query}")).await;
    assert!(body.get("markets").is_none(), "{body}");
    body["quote"].clone()
}

#[tokio::test]
async fn quote_without_a_matching_rule_has_no_price() {
    let h = harness().await;
    rule(&h, "market", "");
    for printing in [SHEOLDRED, RAGAVAN, BOX] {
        let q = quote(&h, &format!("printing={printing}")).await;
        assert_eq!(
            q,
            json!({"price": null, "rule": null, "floor_rule": null,
                   "note": "No rule sets a price: it will be priced at the next sync from the market."})
        );
    }
}

#[tokio::test]
async fn quote_with_rules() {
    let h = harness().await;
    let up = rule(
        &h,
        "first",
        "reference = 'cost', adjust_pct_hundredths = 1000",
    );
    rule(
        &h,
        "second",
        "reference = 'cost', adjust_pct_hundredths = -1000",
    );
    rule(
        &h,
        "floor",
        "kind = 'floor', reference = 'cost', adjust_pct_hundredths = 0, adjust_abs_cents = 50",
    );
    let q = quote(&h, &format!("printing={SHEOLDRED}&cost=9.50")).await;
    assert_eq!(
        (&q["price"], &q["rule"], &q["floor_rule"], &q["note"]),
        (&json!("10.45"), &json!("first"), &Value::Null, &json!(""))
    );
    sql(
        &h,
        "UPDATE repricing_rule SET enabled = 0 WHERE id = ?1",
        [up],
    );
    let q = quote(&h, &format!("printing={SHEOLDRED}&cost=9.50")).await;
    assert_eq!(
        (&q["price"], &q["rule"], &q["floor_rule"], &q["note"]),
        (
            &json!("10.00"),
            &json!("second"),
            &json!("floor"),
            &json!("Raised to the floor of floor.")
        )
    );
    assert_eq!(
        quote(&h, &format!("printing={SHEOLDRED}")).await["ct"]["price"],
        Value::Null
    );
}

#[tokio::test]
async fn quote_validation() {
    let h = harness().await;
    for uri in [
        "/api/repricing/quote/".to_owned(),
        "/api/repricing/quote/?printing=".to_owned(),
        "/api/repricing/quote/?blueprint=1301".to_owned(),
        format!("/api/repricing/quote/?printing={SHEOLDRED}&condition=XX"),
        format!("/api/repricing/quote/?printing={SHEOLDRED}&cost=abc"),
    ] {
        let (status, _) = h.get_raw(&uri, true).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
    }
    let (_, body) = h
        .get_raw("/api/repricing/quote/?printing=mtg:zzz:1", true)
        .await;
    assert_eq!(body, json!({"printing": ["Unknown catalog printing."]}));
}

#[tokio::test]
async fn quote_of_a_sealed_product_is_not_foil() {
    let h = harness().await;
    rule(
        &h,
        "non-foil",
        &format!(
            "reference = 'cost', adjust_pct_hundredths = 0, conditions = '{}'",
            json!([{"field": "foil", "op": "eq", "value": false}])
        ),
    );
    let q = quote(&h, &format!("printing={BOX}&foil=1&cost=100")).await;
    assert_eq!(
        (&q["price"], &q["rule"]),
        (&json!("100.00"), &json!("non-foil"))
    );
}

// ---- ad-hoc ----

struct Adhoc {
    sheoldred: i64,
    listed: i64,
    counterspell: i64,
    ragavan: i64,
}

fn adhoc_world(h: &Harness) -> Adhoc {
    let sheoldred = item(h, SHEOLDRED, 2, None);
    let listed = listing(h, sheoldred, "ct", Some("12.00"), "published", 1); // market price 10.00
    let counterspell = item(h, COUNTERSPELL, 3, None);
    let ragavan = item(h, RAGAVAN, 1, None);
    Adhoc {
        sheoldred,
        listed,
        counterspell,
        ragavan,
    }
}

async fn adhoc(h: &Harness, w: &Adhoc, over: Value) -> (StatusCode, Value) {
    let mut body = json!({"ids": [w.sheoldred, w.counterspell, w.ragavan], "mode": "market_pct", "value": "-10",
                          "basis": "market", "dry_run": true});
    for (k, v) in over.as_object().unwrap() {
        body[k] = v.clone();
    }
    post(h, "/api/repricing/adhoc/", body).await
}

fn line(body: &Value, item: i64) -> Value {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["item_id"] == item)
        .unwrap()
        .clone()
}

#[tokio::test]
async fn adhoc_market_pct() {
    let h = harness().await;
    let w = adhoc_world(&h);
    let (status, data) = adhoc(&h, &w, json!({"basis": ""})).await; // the default basis: market
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(
        line(&data, w.sheoldred),
        json!({"item_id": w.sheoldred, "name": "Sheoldred, the Apocalypse", "now": "12.00",
               "new": "9.00", "note": ""})
    );
    assert_eq!(line(&data, w.counterspell)["new"], Value::Null);
    assert_eq!(line(&data, w.ragavan)["note"], "No market price.");
    assert_eq!(price_of(&h, w.listed), Some(1200));
    let runs: i64 =
        h.db.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM repricing_run", [], |r| r.get(0))?))
            .unwrap();
    assert_eq!(runs, 0);
    assert!(adhoc(&h, &w, json!({"mode": "trend_pct"}))
        .await
        .1
        .get("mode")
        .is_some());
    for basis in ["trend", "low", "avg30"] {
        assert!(adhoc(&h, &w, json!({"basis": basis}))
            .await
            .1
            .get("basis")
            .is_some());
    }
}

#[tokio::test]
async fn adhoc_modes() {
    let h = harness().await;
    let w = adhoc_world(&h);
    sql(
        &h,
        "UPDATE collection_item SET cost_cents = 800 WHERE id = ?1",
        [w.sheoldred],
    );
    let new = |over: Value| {
        let (h, w) = (&h, &w);
        async move { line(&adhoc(h, w, over).await.1, w.sheoldred)["new"].clone() }
    };
    assert_eq!(
        new(json!({"mode": "set", "value": "7.77"})).await,
        json!("7.75")
    );
    assert_eq!(
        new(json!({"mode": "change", "value": "-1", "unit": "eur", "basis": "current"})).await,
        json!("11.00")
    );
    assert_eq!(
        new(json!({"mode": "change", "value": "10", "unit": "pct", "basis": "cost"})).await,
        json!("8.80")
    );
    assert_eq!(
        new(json!({"mode": "market_pct", "value": "0", "basis": "market"})).await,
        json!("10.00")
    );
    let (_, data) = adhoc(
        &h,
        &w,
        json!({"mode": "change", "value": "1", "basis": "current"}),
    )
    .await;
    assert_eq!(line(&data, w.counterspell)["note"], "No current price.");
    let (_, data) = adhoc(
        &h,
        &w,
        json!({"mode": "change", "value": "1", "basis": "cost"}),
    )
    .await;
    assert_eq!(line(&data, w.ragavan)["note"], "No cost.");
}

#[tokio::test]
async fn adhoc_floors_and_cost() {
    let h = harness().await;
    let w = adhoc_world(&h);
    sql(
        &h,
        "UPDATE settings SET hold_below_cost = 1 WHERE id = 1",
        [],
    );
    sql(
        &h,
        "UPDATE collection_item SET cost_cents = 400 WHERE id = ?1",
        [w.counterspell],
    );
    rule(&h, "floor", "kind = 'floor', adjust_pct_hundredths = -2000");
    let (_, data) = adhoc(&h, &w, json!({"mode": "set", "value": "1.00"})).await;
    let s = line(&data, w.sheoldred);
    assert_eq!(s["new"], json!("8.00"));
    assert!(s["note"]
        .as_str()
        .unwrap()
        .contains("Raised to the floor of floor"));
    let c = line(&data, w.counterspell);
    assert_eq!(c["new"], json!("4.00"));
    assert!(c["note"].as_str().unwrap().contains("Held at cost"));
}

#[tokio::test]
async fn adhoc_apply_creates_listings() {
    let h = harness().await;
    let w = adhoc_world(&h);
    sql(&h, "DELETE FROM listing WHERE id = ?1", [w.listed]);
    sql(
        &h,
        "UPDATE collection_item SET cost_cents = 1000 WHERE id = ?1",
        [w.sheoldred],
    );
    sql(
        &h,
        "UPDATE collection_item SET cost_cents = 333 WHERE id = ?1",
        [w.counterspell],
    );
    let (status, data) = adhoc(
        &h,
        &w,
        json!({"mode": "change", "unit": "pct", "basis": "cost", "dry_run": false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(
        data,
        json!({"count": 2, "messages": [
            {"level": "success", "text": "Repriced 2 items. The next sync pushes the prices."},
            {"level": "warning", "text": "Skipped 1 item without a price to set."}]})
    );
    let ct: (Option<i64>, i64, String) = h
        .db
        .with(|c| {
            Ok(c.query_row(
                "SELECT price_cents, quantity, status FROM listing WHERE item_id = ?1 AND market = 'ct'",
                [w.sheoldred],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!(ct, (Some(900), 2, "to_publish".into()));
    let (trigger, changes): (String, i64) =
        h.db.with(|c| {
            Ok(
                c.query_row("SELECT trigger, changes FROM repricing_run", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?,
            )
        })
        .unwrap();
    assert_eq!((trigger.as_str(), changes), ("adhoc", 2));
}

#[tokio::test]
async fn adhoc_apply_updates_a_published_listing() {
    let h = harness().await;
    let w = adhoc_world(&h);
    adhoc(&h, &w, json!({"dry_run": false, "ids": [w.sheoldred]})).await;
    assert_eq!(
        (price_of(&h, w.listed), status_of(&h, w.listed)),
        (Some(900), "to_publish".into())
    );
    let listings: i64 =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM listing WHERE item_id = ?1",
                [w.sheoldred],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(listings, 1);
}

#[tokio::test]
async fn adhoc_validation() {
    let h = harness().await;
    let w = adhoc_world(&h);
    for ids in [json!([]), json!("x"), json!([true]), json!(null)] {
        let (status, body) = adhoc(&h, &w, json!({"ids": ids})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body, json!({"ids": ["A non-empty list of item ids."]}));
    }
    assert!(adhoc(&h, &w, json!({"mode": "x"}))
        .await
        .1
        .get("mode")
        .is_some());
    // a leftover `markets` is ignored, not rejected
    let (status, body) = adhoc(&h, &w, json!({"markets": ["xx"]})).await;
    assert_eq!((status, body.get("markets")), (StatusCode::OK, None));
    assert_eq!(
        adhoc(&h, &w, json!({"mode": "set", "value": "0"})).await.1["value"],
        json!(["The price must be over 0."])
    );
    assert_eq!(
        adhoc(&h, &w, json!({"mode": "market_pct", "value": "-100"}))
            .await
            .1["value"],
        json!(["Over -100%."])
    );
    assert!(adhoc(&h, &w, json!({"value": "100001"}))
        .await
        .1
        .get("value")
        .is_some());
    assert!(adhoc(&h, &w, json!({"unit": "usd"}))
        .await
        .1
        .get("unit")
        .is_some());
    // an unknown item id is left out
    assert_eq!(
        adhoc(&h, &w, json!({"ids": [999999]})).await.1,
        json!({"results": []})
    );
    let (status, body) = adhoc(&h, &w, json!({"ids": [999999], "dry_run": false})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], 0);
    assert_eq!(body["messages"][0]["level"], "warning");
}

// ---- no markets ----

#[tokio::test]
async fn rule_form_rejects_other_market() {
    let h = harness().await;
    let (status, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "kind": "price", "reference": "other_market", "adjust_pct": "-5"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.get("reference").is_some(), "{body}");
    let (status, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "kind": "price", "reference": "market",
               "conditions": [{"field": "both_markets", "op": "eq", "value": true}]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.get("conditions").is_some(), "{body}");
    assert!(rules(&h).await.is_empty());
}

#[tokio::test]
async fn rule_json_has_no_markets() {
    let h = harness().await;
    // a leftover `markets` in the body is ignored, not rejected
    let (status, body) = post(
        &h,
        "/api/repricing/rules/",
        json!({"name": "x", "kind": "price", "reference": "market", "adjust_pct": "-5", "markets": "cm"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let all = rules(&h).await;
    assert_eq!(all.len(), 1);
    assert!(all[0].get("markets").is_none(), "{}", all[0]);
}

#[tokio::test]
async fn quote_is_single() {
    let h = harness().await;
    let body = get(
        &h,
        &format!("/api/repricing/quote/?printing={SHEOLDRED}&market=cm"),
    )
    .await;
    assert!(body.get("markets").is_none(), "{body}");
    let quote = body["quote"].as_object().unwrap();
    assert!(quote.get("market").is_none(), "{body}");
    assert_eq!(quote["price"], Value::Null);
}

#[tokio::test]
async fn adhoc_reprices_without_markets() {
    let h = harness().await;
    let w = adhoc_world(&h);
    // `markets` is ignored, even when it names nothing known
    let (status, data) = adhoc(
        &h,
        &w,
        json!({"markets": ["cm"], "dry_run": false, "ids": [w.sheoldred]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(price_of(&h, w.listed), Some(900));
}

#[tokio::test]
async fn history_rows_have_no_market() {
    let h = harness().await;
    let _w = world(&h);
    let run_id = post(&h, "/api/repricing/run/", json!({})).await.1["run_id"]
        .as_i64()
        .unwrap();
    let detail = get(&h, &format!("/api/repricing/runs/{run_id}/?market=cm")).await;
    let rows = detail["results"].as_array().unwrap();
    assert_eq!(rows.len(), 3); // the leftover filter is ignored
    assert!(rows.iter().all(|r| r.get("market").is_none()));
    let preview = get(&h, "/api/repricing/preview/").await;
    assert!(preview["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r.get("market").is_none()));
    assert!(preview["totals"].get("by_market").is_none());
}
