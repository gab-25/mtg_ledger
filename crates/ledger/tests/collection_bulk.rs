mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const THOUGHTSEIZE: &str = "mtg:2xm:107";
const PLAYMAT: &str = "mtg:sealed:dmu-playmat";

async fn id(h: &Harness, printing: &str, fields: Value) -> i64 {
    let (status, body) = h.add(printing, fields).await;
    assert!(status.is_success(), "{body}");
    body["id"].as_i64().unwrap()
}

async fn bulk(h: &Harness, ids: Value, action: &str, fields: Value) -> (StatusCode, Value) {
    let mut body = json!({"ids": ids, "action": action});
    for (k, v) in fields.as_object().unwrap() {
        body[k] = v.clone();
    }
    h.send("POST", "/api/collection/bulk/", Some(body)).await
}

fn location(h: &Harness, id: i64) -> Option<String> {
    h.db.with(|c| {
        Ok(c.query_row(
            "SELECT location FROM collection_item WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .ok())
    })
    .unwrap()
}

fn exists(h: &Harness, id: i64) -> bool {
    location(h, id).is_some()
}

#[tokio::test]
async fn set_location() {
    let h = harness().await;
    let a = id(&h, SHEOLDRED, json!({"quantity": 2})).await;
    let b = id(&h, THOUGHTSEIZE, json!({})).await;
    let c = id(&h, PLAYMAT, json!({})).await;
    let (status, body) = bulk(
        &h,
        json!([a, b, 9999]),
        "set_location",
        json!({"location": "A3·12"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"count": 2, "messages": [{"level": "success", "text": "Moved 2 items to A3·12."}]})
    );
    assert_eq!(location(&h, a).as_deref(), Some("A3·12"));
    assert_eq!(location(&h, b).as_deref(), Some("A3·12"));
    assert_eq!(location(&h, c).as_deref(), Some(""));
    // a blank location clears it
    let (_, body) = bulk(&h, json!([a]), "set_location", json!({"location": "  "})).await;
    assert_eq!(
        body["messages"][0]["text"],
        "Cleared the location of 1 item."
    );
    assert_eq!(location(&h, a).as_deref(), Some(""));
}

#[tokio::test]
async fn delete_removes_items_and_their_listings() {
    let h = harness().await;
    let a = id(&h, SHEOLDRED, json!({})).await;
    let b = id(&h, THOUGHTSEIZE, json!({})).await;
    h.db.with(|c| {
        c.execute(
            "INSERT INTO listing(item_id, updated_at) VALUES (?1, '2026-01-01T00:00:00+00:00')",
            [a],
        )?;
        Ok(())
    })
    .unwrap();
    let (_, body) = bulk(&h, json!([a, 424242]), "delete", json!({})).await;
    assert_eq!(
        body["messages"][0]["text"],
        "Removed 1 item from the collection."
    );
    assert_eq!(body["count"], 1);
    assert!(!exists(&h, a));
    assert!(exists(&h, b));
    let listings: i64 =
        h.db.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM listing", [], |r| r.get(0))?))
            .unwrap();
    assert_eq!(listings, 0);
}

#[tokio::test]
async fn unknown_ids_are_a_warning() {
    let h = harness().await;
    let (status, body) = bulk(&h, json!([1, 2]), "delete", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"count": 0, "messages": [{"level": "warning", "text": "None of the selected items is in this collection."}]})
    );
}

fn listings(h: &Harness) -> Vec<(i64, String, i64, Option<i64>, String)> {
    h.db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT item_id, market, quantity, price_cents, status FROM listing ORDER BY item_id, market",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    })
    .unwrap()
}

#[tokio::test]
async fn bulk_list_creates_unpriced_listings() {
    let h = harness().await;
    let a = id(&h, SHEOLDRED, json!({"quantity": 3})).await;
    let b = id(&h, THOUGHTSEIZE, json!({})).await;
    let (status, body) = bulk(
        &h,
        json!([a, b, 9999]),
        "list",
        json!({"markets": ["cm", "ct"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"count": 2, "messages": [
            {"level": "success", "text": "Listed 2 items."},
            {"level": "warning", "text": "2 items will be priced at the next sync from the market."},
        ]})
    );
    let t = |i, m: &str, q| (i, m.to_string(), q, None, "to_publish".to_string());
    assert_eq!(
        listings(&h),
        [t(a, "cm", 3), t(a, "ct", 3), t(b, "cm", 1), t(b, "ct", 1)]
    );
}

#[tokio::test]
async fn bulk_list_defaults_to_cardtrader_and_skips_listed_and_empty_items() {
    let h = harness().await;
    let a = id(&h, SHEOLDRED, json!({})).await;
    let b = id(&h, THOUGHTSEIZE, json!({})).await;
    let c = id(&h, PLAYMAT, json!({})).await;
    h.send(
        "PUT",
        &format!("/api/collection/{c}/"),
        Some(json!({"condition": "NM", "language": "EN", "quantity": 0})),
    )
    .await;
    h.db.with(|conn| {
        conn.execute(
            "INSERT INTO listing(item_id, market, quantity, price_cents, status, updated_at) \
             VALUES (?1, 'ct', 1, 500, 'published', '2026-01-01T00:00:00+00:00')",
            [b],
        )?;
        Ok(())
    })
    .unwrap();
    let (_, body) = bulk(&h, json!([a, b, c]), "list", json!({})).await;
    assert_eq!(
        body,
        json!({"count": 1, "messages": [
            {"level": "success", "text": "Listed 1 item."},
            {"level": "warning", "text": "1 item will be priced at the next sync from the market."},
            {"level": "warning", "text": "Skipped 2 items with no copies left or already listed."},
        ]})
    );
    let rows = listings(&h);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1], (b, "ct".into(), 1, Some(500), "published".into()));
    assert_eq!(rows[0].0, a);
    // listed again: nothing is left to list
    let (_, body) = bulk(&h, json!([a]), "list", json!({})).await;
    assert_eq!(body["count"], 0);
    assert_eq!(body["messages"][0]["text"], "Listed 0 items.");
}

#[tokio::test]
async fn bulk_list_validates_markets() {
    let h = harness().await;
    let a = id(&h, SHEOLDRED, json!({})).await;
    let (status, body) = bulk(&h, json!([a]), "list", json!({"markets": ["xx"]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body,
        json!({"markets": ["Select a valid choice. xx is not one of the available choices."]})
    );
    assert!(listings(&h).is_empty());
}

#[tokio::test]
async fn validation() {
    let h = harness().await;
    let a = id(&h, SHEOLDRED, json!({})).await;
    let (status, _) = bulk(&h, json!([]), "delete", json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for ids in [
        json!(["x"]),
        json!([true]),
        json!([1.5]),
        json!("1"),
        Value::Null,
    ] {
        let (status, body) = bulk(&h, ids, "delete", json!({})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body, json!({"ids": ["A non-empty list of item ids."]}));
    }
    let (_, body) = bulk(&h, json!([a]), "burn", json!({})).await;
    assert_eq!(
        body,
        json!({"action": ["Select a valid choice. burn is not one of the available choices."]})
    );
    let (_, body) = h
        .send("POST", "/api/collection/bulk/", Some(json!({"ids": [a]})))
        .await;
    assert_eq!(body, json!({"action": ["This field is required."]}));
    let (_, body) = bulk(
        &h,
        json!([a]),
        "set_location",
        json!({"location": "x".repeat(41)}),
    )
    .await;
    assert_eq!(
        body,
        json!({"location": ["Ensure this value has at most 40 characters (it has 41)."]})
    );
    assert_eq!(location(&h, a).as_deref(), Some(""));
    // another game is no collection of Magic
    let (status, _) = h
        .send(
            "POST",
            "/api/collection/bulk/?game=chess",
            Some(json!({"ids": [a], "action": "delete"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(exists(&h, a));
}

fn add_listing(
    h: &Harness,
    item: i64,
    market: &str,
    status: &str,
    market_id: &str,
    pending_delete: i64,
) {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO listing(item_id, market, status, market_listing_id, pending_delete, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, '2026-01-01T00:00:00+00:00')",
            rusqlite::params![item, market, status, market_id, pending_delete],
        )?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn bulk_delete_keeps_items_still_on_sale() {
    let h = harness().await;
    let live = id(&h, SHEOLDRED, json!({})).await;
    let draft = id(&h, THOUGHTSEIZE, json!({})).await;
    let sold = id(&h, PLAYMAT, json!({})).await;
    add_listing(&h, live, "cm", "published", "555", 0);
    add_listing(&h, draft, "cm", "to_publish", "", 0);
    add_listing(&h, sold, "cm", "sold", "777", 0);
    let (status, body) = bulk(&h, json!([live, draft, sold]), "delete", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], 2);
    assert_eq!(
        body["messages"][0]["text"],
        "Removed 2 items from the collection."
    );
    assert_eq!(
        body["messages"][1]["text"],
        "1 item is still on sale: remove them from sale and sync first."
    );
    assert!(exists(&h, live));
    assert!(!exists(&h, draft));
    assert!(!exists(&h, sold));
    // the live listing is still there for the next sync to remove
    assert_eq!(listings(&h).len(), 1);
}

#[tokio::test]
async fn bulk_delete_of_only_items_on_sale_removes_nothing() {
    let h = harness().await;
    let live = id(&h, SHEOLDRED, json!({})).await;
    add_listing(&h, live, "ct", "paused", "9", 0);
    let (status, body) = bulk(&h, json!([live]), "delete", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], 0);
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert!(exists(&h, live));
}

#[tokio::test]
async fn bulk_delete_allows_a_listing_waiting_for_removal() {
    let h = harness().await;
    let a = id(&h, SHEOLDRED, json!({})).await;
    add_listing(&h, a, "cm", "published", "555", 1);
    let (_, body) = bulk(&h, json!([a]), "delete", json!({})).await;
    assert_eq!(body["count"], 1);
    assert!(!exists(&h, a));
}
