mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use rusqlite::params;
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const THOUGHTSEIZE: &str = "mtg:2xm:107";
const PLAYMAT: &str = "mtg:sealed:dmu-playmat";

async fn item(h: &Harness, printing: &str, fields: Value) -> i64 {
    let (status, body) = h.add(printing, fields).await;
    assert!(status.is_success(), "{body}");
    body["id"].as_i64().unwrap()
}

async fn put(h: &Harness, item: i64, body: Value) -> (StatusCode, Value) {
    h.send("PUT", &format!("/api/listings/{item}/"), Some(body))
        .await
}

async fn listings(h: &Harness, query: &str) -> Value {
    let (status, body) = h.get_raw(&format!("/api/listings/?{query}"), true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

fn names(body: &Value) -> Vec<(String, String)> {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["name"].as_str().unwrap().to_owned(),
                r["market"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// Sets raw columns of the listing of an item on a market.
fn set(h: &Harness, item: i64, market: &str, assignments: &str) {
    h.db.with(|c| {
        c.execute(
            &format!("UPDATE listing SET {assignments} WHERE item_id = ?1 AND market = ?2"),
            params![item, market],
        )?;
        Ok(())
    })
    .unwrap();
}

#[derive(Debug, PartialEq)]
struct Stored {
    status: String,
    quantity: i64,
    price: Option<i64>,
    market_listing_id: String,
    pending_delete: bool,
    sold_at: Option<String>,
    error_message: String,
}

fn stored(h: &Harness, item: i64, market: &str) -> Option<Stored> {
    h.db.with(|c| {
        Ok(c.query_row(
            "SELECT status, quantity, price_cents, market_listing_id, pending_delete, sold_at, error_message \
             FROM listing WHERE item_id = ?1 AND market = ?2",
            params![item, market],
            |r| {
                Ok(Stored {
                    status: r.get(0)?,
                    quantity: r.get(1)?,
                    price: r.get(2)?,
                    market_listing_id: r.get(3)?,
                    pending_delete: r.get(4)?,
                    sold_at: r.get(5)?,
                    error_message: r.get(6)?,
                })
            },
        )
        .ok())
    })
    .unwrap()
}

/// An item with a CardTrader listing of the given price (cents) and market price.
async fn listed(h: &Harness, printing: &str, price: i64, market_price: Option<i64>) -> i64 {
    let id = item(h, printing, json!({"quantity": 2})).await;
    let (status, body) = put(
        h,
        id,
        json!({"quantity": 1, "price": format!("{}.{:02}", price / 100, price % 100), "status": "to_publish"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    if let Some(mp) = market_price {
        set(
            h,
            id,
            "ct",
            &format!(
                "market_price_cents = {mp}, market_price_at = '2026-12-24T10:00:00.000000+00:00'"
            ),
        );
    }
    id
}

#[tokio::test]
async fn listings_stats_and_filter() {
    let h = harness().await;
    listed(&h, SHEOLDRED, 900, None).await;
    listed(&h, THOUGHTSEIZE, 100, None).await;
    let sold = listed(&h, PLAYMAT, 500, None).await;
    set(
        &h,
        sold,
        "ct",
        "status = 'sold', sold_at = strftime('%Y-%m-%dT%H:%M:%S+00:00','now')",
    );
    let body = listings(&h, "").await;
    assert_eq!(
        body["stats"],
        json!({"active": 2, "value": "10.00", "sold_month": 1, "to_publish": 2, "paused": 0, "error": 0,
               "below_market": 0})
    );
    assert_eq!(body["by_market"]["ct"], body["stats"]);
    assert_eq!(body["by_market"]["cm"]["active"], 0);
    assert_eq!(body["by_market"]["cm"]["value"], "0.00");
    assert_eq!(body["status"], "");
    assert_eq!(body["market"], "");
    assert_eq!(body["below_market"], false);
    let pending = listings(&h, "status=to_publish").await;
    let row = &pending["results"][0];
    let mut keys: Vec<&str> = row
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "badge",
            "condition",
            "error_message",
            "foil",
            "id",
            "item_id",
            "language",
            "listed_at",
            "market",
            "market_issue",
            "market_offers",
            "market_price",
            "market_price_at",
            "name",
            "price",
            "quantity",
            "set_code",
            "status",
            "vs_market"
        ]
    );
    assert_eq!(
        row["badge"],
        json!({"label": "To publish", "tone": "pending"})
    );

    let sold = listings(&h, "status=sold").await;
    assert_eq!(sold["status"], "sold");
    assert_eq!(sold["results"].as_array().unwrap().len(), 1);
    assert_eq!(
        sold["results"][0]["badge"],
        json!({"label": "Sold", "tone": "neutral"})
    );
    // the stats ignore the filters
    assert_eq!(sold["stats"]["active"], 2);
    // an unknown status is not echoed
    assert_eq!(listings(&h, "status=nope").await["status"], "");
    assert_eq!(listings(&h, "market=cm").await["market"], "cm");
    assert!(listings(&h, "market=cm").await["results"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn column_filters_and_ordering() {
    let h = harness().await;
    listed(&h, SHEOLDRED, 900, None).await;
    listed(&h, THOUGHTSEIZE, 100, None).await;
    let b = listed(&h, PLAYMAT, 500, None).await;
    set(&h, b, "ct", "status = 'paused'");
    let ct = |n: &str, m: &str| (n.to_owned(), m.to_owned());
    let all = names(&listings(&h, "").await);
    assert_eq!(all.len(), 3);
    // default: by name
    let mut sorted = all.clone();
    sorted.sort_by_key(|(n, _)| n.to_lowercase());
    assert_eq!(all, sorted);
    let by_price = names(&listings(&h, "ordering=-price").await);
    assert_eq!(
        by_price[0].0,
        all.iter().find(|r| r.0.starts_with("Sheoldred")).unwrap().0
    );
    assert_eq!(names(&listings(&h, "price_max=4.99").await).len(), 1);
    assert_eq!(names(&listings(&h, "price_min=5").await).len(), 2);
    assert_eq!(
        names(&listings(&h, "status=paused,published").await).len(),
        1
    );
    assert_eq!(names(&listings(&h, "q=sheoldred").await).len(), 1);
    assert_eq!(names(&listings(&h, "set=DMU").await).len(), 2);
    assert_eq!(
        names(&listings(&h, "cond=NM&lang=EN&foil=0").await).len(),
        3
    );
    assert_eq!(names(&listings(&h, "foil=1").await).len(), 0);
    assert_eq!(names(&listings(&h, "qty_min=2").await).len(), 0);
    // an unreadable value is ignored
    assert_eq!(
        names(&listings(&h, "price_min=abc&ordering=bogus").await).len(),
        3
    );
    let _ = ct;
}

#[tokio::test]
async fn below_market_filter_stats_and_vs_market() {
    let h = harness().await;
    let under = listed(&h, SHEOLDRED, 90, Some(100)).await;
    listed(&h, THOUGHTSEIZE, 110, Some(100)).await;
    let body = listings(&h, "below_market=1").await;
    assert_eq!(body["below_market"], true);
    let rows: Vec<(&str, &str)> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["name"].as_str().unwrap(),
                r["vs_market"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1, "-10.0");
    assert_eq!(body["stats"]["below_market"], 1);
    assert_eq!(body["by_market"]["ct"]["below_market"], 1);
    // a removed listing under its market price is not underpriced
    set(&h, under, "ct", "pending_delete = 1");
    assert!(listings(&h, "below_market=1").await["results"]
        .as_array()
        .unwrap()
        .is_empty());
    let rows = names(&listings(&h, "vs_market_min=5&ordering=-vs_market").await);
    assert_eq!(rows.len(), 1);
    // the unpriced and the unread have no gap
    let v = listings(&h, "").await;
    assert_eq!(v["results"][0]["vs_market"], "10.0");
}

#[tokio::test]
async fn edit_published_listing_requeues() {
    let h = harness().await;
    let id = listed(&h, SHEOLDRED, 100, None).await;
    set(&h, id, "ct", "status = 'published', market_listing_id = '77', listed_at = '2026-12-01T00:00:00.000000+00:00'");
    // nothing but the status sent as it is: stays published
    let (status, _) = put(
        &h,
        id,
        json!({"quantity": 1, "price": "1.00", "status": "published"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored(&h, id, "ct").unwrap().status, "published");
    // a changed price puts it back to publish
    let (status, _) = put(
        &h,
        id,
        json!({"quantity": 1, "price": "0.99", "status": "published"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let s = stored(&h, id, "ct").unwrap();
    assert_eq!((s.price, s.status.as_str()), (Some(99), "to_publish"));
}

#[tokio::test]
async fn mark_sold_sets_sold_at() {
    let h = harness().await;
    let id = listed(&h, SHEOLDRED, 100, None).await;
    assert!(stored(&h, id, "ct").unwrap().sold_at.is_none());
    put(
        &h,
        id,
        json!({"quantity": 1, "price": "1.00", "status": "sold"}),
    )
    .await;
    let s = stored(&h, id, "ct").unwrap();
    assert_eq!(s.status, "sold");
    let at = s.sold_at.unwrap();
    // saved again as sold: the date stays
    put(
        &h,
        id,
        json!({"quantity": 1, "price": "1.00", "status": "sold"}),
    )
    .await;
    assert_eq!(stored(&h, id, "ct").unwrap().sold_at.unwrap(), at);
}

#[tokio::test]
async fn put_new_listing_without_price_waits_for_the_market() {
    let h = harness().await;
    let id = item(&h, SHEOLDRED, json!({})).await;
    for body in [
        json!({"market": "cm", "quantity": 1, "status": "to_publish"}),
        json!({"market": "cm", "quantity": 1, "price": "", "status": "to_publish"}),
    ] {
        h.db.with(|c| Ok(c.execute("DELETE FROM listing", [])?))
            .unwrap();
        let (status, resp) = put(&h, id, body).await;
        assert_eq!(status, StatusCode::OK, "{resp}");
        let s = stored(&h, id, "cm").unwrap();
        assert_eq!((s.price, s.status.as_str()), (None, "to_publish"));
    }
}

#[tokio::test]
async fn put_new_listing_with_price_defaults_to_cardtrader() {
    let h = harness().await;
    let id = item(&h, SHEOLDRED, json!({})).await;
    let (status, body) = put(
        &h,
        id,
        json!({"quantity": 1, "price": "7.50", "status": "to_publish"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["messages"][0]["text"],
        "Listing for Sheoldred, the Apocalypse saved."
    );
    assert_eq!(stored(&h, id, "ct").unwrap().price, Some(750));
}

#[tokio::test]
async fn put_validation() {
    let h = harness().await;
    let id = item(&h, SHEOLDRED, json!({"quantity": 2})).await;
    let (status, body) = put(
        &h,
        id,
        json!({"quantity": 3, "price": "1.00", "status": "to_publish"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"quantity": ["You only own 2 copies."]}));
    let one = item(&h, THOUGHTSEIZE, json!({})).await;
    let (_, body) = put(
        &h,
        one,
        json!({"quantity": 2, "price": "1.00", "status": "to_publish"}),
    )
    .await;
    assert_eq!(body, json!({"quantity": ["You only own 1 copy."]}));
    let (_, body) = put(&h, id, json!({"quantity": 0, "status": "to_publish"})).await;
    assert_eq!(body, json!({"quantity": ["List at least one copy."]}));
    let (_, body) = put(&h, id, json!({})).await;
    assert_eq!(
        body,
        json!({"quantity": ["This field is required."], "status": ["This field is required."]})
    );
    let (_, body) = put(
        &h,
        id,
        json!({"quantity": 1, "price": "1,5", "status": "bogus"}),
    )
    .await;
    assert_eq!(
        body["price"],
        json!(["Use a dot as the decimal separator."])
    );
    assert_eq!(
        body["status"],
        json!(["Select a valid choice. bogus is not one of the available choices."])
    );
    let (status, body) = put(
        &h,
        id,
        json!({"market": "xx", "quantity": 1, "status": "to_publish"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"market": ["Unknown market 'xx'."]}));
    // a listing on its market needs a price
    put(
        &h,
        id,
        json!({"quantity": 1, "price": "2.00", "status": "to_publish"}),
    )
    .await;
    set(
        &h,
        id,
        "ct",
        "status = 'published', market_listing_id = '5'",
    );
    let (status, body) = put(
        &h,
        id,
        json!({"quantity": 1, "price": "", "status": "published"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body,
        json!({"price": ["A listing on its market needs a price."]})
    );
    let (status, _) = put(&h, 9999, json!({"quantity": 1, "status": "to_publish"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn put_reopens_a_removed_listing_and_clears_the_error() {
    let h = harness().await;
    let id = listed(&h, SHEOLDRED, 100, None).await;
    set(
        &h,
        id,
        "ct",
        "status = 'published', market_listing_id = '5', pending_delete = 1",
    );
    put(
        &h,
        id,
        json!({"quantity": 1, "price": "1.00", "status": "published"}),
    )
    .await;
    let s = stored(&h, id, "ct").unwrap();
    assert_eq!((s.status.as_str(), s.pending_delete), ("to_publish", false));
    set(&h, id, "ct", "status = 'error', error_message = 'rejected'");
    put(
        &h,
        id,
        json!({"quantity": 1, "price": "1.00", "status": "error"}),
    )
    .await;
    assert_eq!(stored(&h, id, "ct").unwrap().error_message, "rejected");
    put(
        &h,
        id,
        json!({"quantity": 1, "price": "1.00", "status": "paused"}),
    )
    .await;
    assert_eq!(stored(&h, id, "ct").unwrap().error_message, "");
}

#[tokio::test]
async fn new_listing_defaults_and_detail() {
    let h = harness().await;
    let id = item(&h, SHEOLDRED, json!({"quantity": 2})).await;
    let (status, data) = h.get_raw(&format!("/api/listings/{id}/"), true).await;
    assert_eq!(status, StatusCode::OK);
    assert!(data.get("game").is_none());
    assert_eq!(data["item"]["name"], "Sheoldred, the Apocalypse");
    assert_eq!(data["item"]["set_code"], "DMU");
    assert_eq!(data["item"]["quantity"], 2);
    assert_eq!(
        data["listing"],
        json!({"exists": false, "quantity": 1, "price": null, "status": "to_publish"})
    );
    assert_eq!(data["listings"], json!([]));
    put(
        &h,
        id,
        json!({"quantity": 1, "price": "2.00", "status": "to_publish"}),
    )
    .await;
    put(
        &h,
        id,
        json!({"market": "cm", "quantity": 2, "status": "to_publish"}),
    )
    .await;
    let (_, data) = h.get_raw(&format!("/api/listings/{id}/"), true).await;
    assert_eq!(data["listing"]["exists"], true);
    assert_eq!(data["listing"]["price"], "2.00");
    let rows = data["listings"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["market"], "cm");
    assert_eq!(rows[0]["market_issue"], Value::Null);
    assert_eq!(rows[0]["market_link"]["source"], Value::Null);
    assert_eq!(rows[0]["market_link"]["url"], Value::Null);
    assert_eq!(rows[1]["market"], "ct");
    assert_eq!(rows[1]["market_listing_id"], "");
    // a learned id links to the product; the catalog's wins
    h.db.with(|c| {
        c.execute(
            "INSERT INTO market_link(printing_id, cm_product_id, ct_blueprint_id) VALUES ('mtg:dmu:107', 10, 20)",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let (_, data) = h.get_raw(&format!("/api/listings/{id}/"), true).await;
    assert_eq!(
        data["listings"][0]["market_link"],
        json!({"product_id": 10, "source": "learned",
               "url": "https://www.cardmarket.com/en/Magic/Products?idProduct=10"})
    );
    h.db.with(|c| {
        Ok(c.execute(
            "UPDATE printing SET ct_blueprint_id = 99 WHERE id = 'mtg:dmu:107'",
            [],
        )?)
    })
    .unwrap();
    let (_, data) = h.get_raw(&format!("/api/listings/{id}/"), true).await;
    assert_eq!(
        data["listings"][1]["market_link"],
        json!({"product_id": 99, "source": "catalog", "url": "https://www.cardtrader.com/en/cards/99"})
    );
    let (status, _) = h.get_raw("/api/listings/9999/", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h.get_raw("/api/listings/abc/", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn market_issue_is_returned() {
    let h = harness().await;
    let id = listed(&h, SHEOLDRED, 100, None).await;
    set(
        &h,
        id,
        "ct",
        "market_issue = 'no product', market_issue_candidates = '[{\"name\":\"X\",\"expansion\":\"Y\",\"number\":\"1\",\"id\":3}]', \
         market_issue_at = '2026-12-24T10:00:00.000000+00:00'",
    );
    let row = &listings(&h, "").await["results"][0];
    assert_eq!(row["market_issue"]["text"], "no product");
    assert_eq!(row["market_issue"]["candidates"][0]["id"], 3);
    assert_eq!(
        row["market_issue"]["at"],
        "2026-12-24T10:00:00.000000+00:00"
    );
}

async fn delete(h: &Harness, id: i64, query: &str) -> (StatusCode, Value) {
    h.send("DELETE", &format!("/api/listings/{id}/{query}"), None)
        .await
}

#[tokio::test]
async fn delete_removes_or_flags_the_listing() {
    let h = harness().await;
    let id = listed(&h, SHEOLDRED, 100, None).await;
    let (status, body) = delete(&h, id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["messages"][0]["text"], "Listing removed.");
    assert!(stored(&h, id, "ct").is_none());
    let (status, _) = delete(&h, id, "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // still on its market: flagged, deleted there by the next sync
    put(
        &h,
        id,
        json!({"market": "cm", "quantity": 1, "price": "1.00", "status": "to_publish"}),
    )
    .await;
    set(
        &h,
        id,
        "cm",
        "status = 'published', market_listing_id = '9'",
    );
    assert_eq!(delete(&h, id, "?market=cm").await.0, StatusCode::OK);
    assert!(stored(&h, id, "cm").unwrap().pending_delete);
    assert!(listings(&h, "").await["results"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(delete(&h, id, "?market=cm").await.0, StatusCode::NOT_FOUND);
    // sold ones are deleted outright
    set(&h, id, "cm", "status = 'sold', pending_delete = 0");
    assert_eq!(delete(&h, id, "?market=cm").await.0, StatusCode::OK);
    assert!(stored(&h, id, "cm").is_none());
    assert_eq!(
        delete(&h, id, "?market=zz").await.0,
        StatusCode::BAD_REQUEST
    );
}

async fn bulk(h: &Harness, body: Value) -> (StatusCode, Value) {
    h.send("POST", "/api/listings/bulk/", Some(body)).await
}

#[tokio::test]
async fn bulk_pause_resume_delete() {
    let h = harness().await;
    let a = listed(&h, SHEOLDRED, 100, None).await;
    let b = listed(&h, THOUGHTSEIZE, 100, None).await;
    put(
        &h,
        a,
        json!({"market": "cm", "quantity": 1, "price": "1.00", "status": "to_publish"}),
    )
    .await;
    set(&h, b, "ct", "status = 'error', error_message = 'x'");
    let (status, body) = bulk(
        &h,
        json!({"ids": [a, b, 999], "action": "pause", "market": "ct"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"messages": [{"level": "success", "text": "Paused 2 listings."}], "count": 2})
    );
    assert_eq!(stored(&h, a, "cm").unwrap().status, "to_publish");
    let s = stored(&h, b, "ct").unwrap();
    assert_eq!(
        (s.status.as_str(), s.error_message.as_str()),
        ("paused", "")
    );
    let (_, body) = bulk(&h, json!({"ids": [b], "action": "resume"})).await;
    assert_eq!(
        body["messages"][0]["text"],
        "Resumed 1 listing: they will be published by the next sync."
    );
    assert_eq!(stored(&h, b, "ct").unwrap().status, "to_publish");
    // nothing to resume: a warning
    let (_, body) = bulk(&h, json!({"ids": [b], "action": "resume"})).await;
    assert_eq!(
        body,
        json!({"messages": [{"level": "warning", "text": "Resumed 0 listings: they will be published by the next sync."}],
               "count": 0})
    );
    set(&h, a, "cm", "status = 'published', market_listing_id = '3'");
    let (_, body) = bulk(&h, json!({"ids": [a, b], "action": "delete"})).await;
    assert_eq!(body["messages"][0]["text"], "Removed 3 listings.");
    assert!(stored(&h, a, "ct").is_none());
    assert!(stored(&h, a, "cm").unwrap().pending_delete);
    assert!(stored(&h, b, "ct").is_none());
}

#[tokio::test]
async fn bulk_validation() {
    let h = harness().await;
    for ids in [
        json!([]),
        json!(["x"]),
        json!([true]),
        json!([1.5]),
        Value::Null,
        json!("1"),
    ] {
        let (status, body) = bulk(&h, json!({"ids": ids, "action": "pause"})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body, json!({"ids": ["A non-empty list of item ids."]}));
    }
    let (status, body) = bulk(&h, json!({"ids": [1], "action": "list"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"action": ["One of pause, resume, delete."]}));
    let (_, body) = bulk(&h, json!({"ids": [1], "action": "pause", "market": "zz"})).await;
    assert_eq!(body, json!({"market": ["Unknown market 'zz'."]}));
}

#[tokio::test]
async fn quote_without_rules() {
    let h = harness().await;
    let (status, body) = h
        .get_raw(
            "/api/repricing/quote/?printing=mtg:dmu:107&condition=NM&cost=1.5&foil=1",
            true,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let note = "No rule sets a price: it will be priced at the next sync from the market.";
    assert_eq!(
        body,
        json!({"markets": [
            {"market": "cm", "price": null, "rule": null, "floor_rule": null, "note": note},
            {"market": "ct", "price": null, "rule": null, "floor_rule": null, "note": note},
        ]})
    );
    for (query, field, message) in [
        ("printing=nope", "printing", "Unknown catalog printing."),
        ("", "printing", "Unknown catalog printing."),
        (
            "printing=mtg:dmu:107&condition=XX",
            "condition",
            "Unknown condition 'XX'.",
        ),
        (
            "printing=mtg:dmu:107&language=XX",
            "language",
            "Unknown language 'XX'.",
        ),
        ("printing=mtg:dmu:107&cost=abc", "cost", "Enter a number."),
        ("printing=mtg:dmu:107&cost=-1", "cost", "Enter a number."),
    ] {
        let (status, body) = h
            .get_raw(&format!("/api/repricing/quote/?{query}"), true)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body, json!({field: [message]}), "{query}");
    }
}

#[tokio::test]
async fn needs_authentication() {
    let h = harness().await;
    for uri in [
        "/api/listings/",
        "/api/listings/1/",
        "/api/repricing/quote/",
    ] {
        let (status, _) = h.get_raw(uri, false).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
    }
}
