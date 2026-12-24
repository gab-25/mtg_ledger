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

#[tokio::test]
async fn bulk_list_is_refused_until_sale() {
    let h = harness().await;
    let a = id(&h, SHEOLDRED, json!({})).await;
    let (status, body) = bulk(&h, json!([a]), "list", json!({"markets": ["cm", "ct"]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body,
        json!({"action": ["Listing on the markets comes with the sale features."]})
    );
    let listings: i64 =
        h.db.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM listing", [], |r| r.get(0))?))
            .unwrap();
    assert_eq!(listings, 0);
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
