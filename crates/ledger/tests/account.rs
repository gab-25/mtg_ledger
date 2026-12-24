mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const THOUGHTSEIZE: &str = "mtg:2xm:107";

async fn me(h: &Harness) -> Value {
    let (status, body) = h.get_raw("/api/me/", true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn settings(h: &Harness) -> Value {
    let (status, body) = h.get_raw("/api/account/settings/", true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

fn listing(
    h: &Harness,
    item: i64,
    market: &str,
    status: &str,
    price: Option<i64>,
    pending_delete: i64,
) {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO listing(item_id, market, status, price_cents, pending_delete, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '2026-01-01T00:00:00+00:00')",
            rusqlite::params![item, market, status, price, pending_delete],
        )?;
        Ok(())
    })
    .unwrap();
}

fn lot(h: &Harness, number: i64, status: &str) {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO purchase_lot(number, code, bought_on, status, created_at)
             VALUES (?1, ?2, '2026-01-01', ?3, '2026-01-01T00:00:00+00:00')",
            rusqlite::params![number, format!("L-{number}"), status],
        )?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn me_defaults() {
    let h = harness().await;
    let body = me(&h).await;
    let user = &body["user"];
    assert_eq!(user["username"], "local");
    assert_eq!(user["full_name"], "");
    assert_eq!(user["shop_name"], "");
    assert_eq!(body["counts"]["copies"], 0);
    assert_eq!(body["counts"]["lots_to_process"], 0);
}

#[tokio::test]
async fn me_counts_copies_and_listings() {
    let h = harness().await;
    let (_, a) = h.add(SHEOLDRED, json!({"quantity": 3})).await;
    let (_, b) = h.add(THOUGHTSEIZE, json!({"quantity": 2})).await;
    let (a, b) = (a["id"].as_i64().unwrap(), b["id"].as_i64().unwrap());
    listing(&h, a, "ct", "published", Some(100), 0);
    listing(&h, a, "cm", "published", Some(100), 1); // being deleted: not live
    listing(&h, b, "ct", "to_publish", Some(150), 0); // pending
    listing(&h, b, "cm", "to_publish", None, 0); // unpriced
    lot(&h, 1, "in_post");
    lot(&h, 2, "received");
    lot(&h, 3, "grading");
    lot(&h, 4, "listing");
    lot(&h, 5, "done");
    let counts = me(&h).await["counts"].clone();
    assert_eq!(counts["copies"], 5);
    assert_eq!(counts["live_listings"], 1);
    assert_eq!(counts["pending_changes"], 1);
    assert_eq!(counts["unpriced"], 1);
    assert_eq!(counts["lots_to_process"], 3);
    assert_eq!(counts["orders_to_ship"], 0);
    assert_eq!(counts["rules_total"], 0);
    // the Magic game filter is accepted, another game is not found
    let (status, body) = h.get_raw("/api/me/?game=mtg", true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["counts"]["copies"], 5);
    let (status, _) = h.get_raw("/api/me/?game=pokemon", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn profile_update_shows_in_me() {
    let h = harness().await;
    let (status, body) = h
        .send(
            "PUT",
            "/api/account/profile/",
            Some(json!({"first_name": " Gab ", "last_name": "Rossi", "email": "gab@example.com", "shop_name": "Gab Cards"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"][0]["level"], "success");
    assert_eq!(body["messages"][0]["text"], "Profile updated.");
    let user = me(&h).await["user"].clone();
    assert_eq!(user["username"], "local");
    assert_eq!(user["first_name"], "Gab");
    assert_eq!(user["full_name"], "Gab Rossi");
    assert_eq!(user["email"], "gab@example.com");
    assert_eq!(user["shop_name"], "Gab Cards");
}

#[tokio::test]
async fn profile_partial_update_keeps_other_fields() {
    let h = harness().await;
    h.send(
        "PUT",
        "/api/account/profile/",
        Some(json!({"first_name": "Gab", "last_name": "Rossi", "email": "gab@example.com", "shop_name": "Gab Cards"})),
    )
    .await;
    let (status, _) = h
        .send(
            "PUT",
            "/api/account/profile/",
            Some(json!({"shop_name": "New Shop"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let user = me(&h).await["user"].clone();
    assert_eq!(user["shop_name"], "New Shop");
    assert_eq!(user["first_name"], "Gab");
    assert_eq!(user["last_name"], "Rossi");
    assert_eq!(user["email"], "gab@example.com");
    // a key sent blank does clear
    h.send("PUT", "/api/account/profile/", Some(json!({"email": ""})))
        .await;
    assert_eq!(me(&h).await["user"]["email"], "");
}

#[tokio::test]
async fn bad_email_is_a_field_error() {
    let h = harness().await;
    for bad in [
        "not-an-email",
        "a@b",
        "a b@example.com",
        "@example.com",
        "a@@example.com",
    ] {
        let (status, body) = h
            .send(
                "PUT",
                "/api/account/profile/",
                Some(json!({"email": bad, "shop_name": "Changed"})),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(body["email"][0], "Enter a valid email address.", "{bad}");
    }
    // nothing was written
    assert_eq!(me(&h).await["user"]["shop_name"], "");
}

#[tokio::test]
async fn profile_length_errors() {
    let h = harness().await;
    let (status, body) = h
        .send(
            "PUT",
            "/api/account/profile/",
            Some(json!({"first_name": "x".repeat(151), "shop_name": "y".repeat(121)})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["first_name"][0],
        "Ensure this value has at most 150 characters (it has 151)."
    );
    assert_eq!(
        body["shop_name"][0],
        "Ensure this value has at most 120 characters (it has 121)."
    );
}

#[tokio::test]
async fn settings_defaults() {
    let h = harness().await;
    assert_eq!(
        settings(&h).await,
        json!({"auto_import_orders": true, "push_prices": true, "hold_below_cost": false,
               "default_condition": "NM", "price_rounding": ""})
    );
}

#[tokio::test]
async fn settings_partial_put() {
    let h = harness().await;
    let (status, body) = h
        .send(
            "PUT",
            "/api/account/settings/",
            Some(json!({"hold_below_cost": true, "price_rounding": "0.10"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"][0]["text"], "Settings saved.");
    h.send(
        "PUT",
        "/api/account/settings/",
        Some(json!({"auto_import_orders": false})),
    )
    .await;
    assert_eq!(
        settings(&h).await,
        json!({"auto_import_orders": false, "push_prices": true, "hold_below_cost": true,
               "default_condition": "NM", "price_rounding": "0.10"})
    );
}

#[tokio::test]
async fn settings_validation() {
    let h = harness().await;
    let (status, body) = h
        .send(
            "PUT",
            "/api/account/settings/",
            Some(json!({"default_condition": "ZZ", "price_rounding": "0.07", "hold_below_cost": true})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut keys: Vec<_> = body.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["default_condition", "price_rounding"]);
    assert_eq!(
        body["default_condition"][0],
        "Select a valid choice. ZZ is not one of the available choices."
    );
    assert_eq!(settings(&h).await["hold_below_cost"], false); // nothing written
    for step in ["", "0.05", "0.10", "0.50", "1.00"] {
        let (status, _) = h
            .send(
                "PUT",
                "/api/account/settings/",
                Some(json!({"price_rounding": step})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{step}");
    }
    let (status, _) = h
        .send(
            "PUT",
            "/api/account/settings/",
            Some(json!({"price_rounding": "abc"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(settings(&h).await["price_rounding"], "1.00");
    // a condition sent blank is required
    let (status, body) = h
        .send(
            "PUT",
            "/api/account/settings/",
            Some(json!({"default_condition": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["default_condition"][0], "This field is required.");
    let (status, _) = h
        .send(
            "PUT",
            "/api/account/settings/",
            Some(json!({"default_condition": "LP"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings(&h).await["default_condition"], "LP");
}

#[tokio::test]
async fn me_markets_reflect_connections() {
    let h = harness().await;
    let body = me(&h).await;
    assert_eq!(body["markets"][0]["status"], "never");
    assert_eq!(
        body["extension"],
        json!({"paired": true, "last_seen_at": null})
    );
    h.db.with(|c| {
        ledger::sync::mark_synced(c, ledger::domain::Market::CardTrader, None, Some("seller1"))?;
        ledger::sync::mark_synced(
            c,
            ledger::domain::Market::Cardmarket,
            Some("login needed"),
            None,
        )?;
        Ok(())
    })
    .unwrap();
    let body = me(&h).await;
    let (cm, ct) = (&body["markets"][0], &body["markets"][1]);
    assert_eq!(
        (
            cm["code"].as_str(),
            cm["status"].as_str(),
            cm["connected"].as_bool()
        ),
        (Some("cm"), Some("error"), Some(true))
    );
    assert_eq!(
        (ct["status"].as_str(), ct["handle"].as_str()),
        (Some("ok"), Some("seller1"))
    );
    assert!(ct["last_sync"].is_string());
    assert_eq!(body["extension"]["paired"], true);
    assert_eq!(
        body["extension"]["last_seen_at"],
        body["markets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["last_sync"].as_str())
            .max()
            .unwrap()
    );
}

fn order(h: &Harness, n: i64, state: &str, extra: &str) -> i64 {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO \"order\"(market, market_order_id, code, state, paid_at, updated_at) \
             VALUES ('ct', ?1, ?2, ?3, '2026-12-20T10:00:00+00:00', 't')",
            rusqlite::params![n.to_string(), format!("o{n}"), state],
        )?;
        let id = c.last_insert_rowid();
        if !extra.is_empty() {
            c.execute(&format!("UPDATE \"order\" SET {extra} WHERE id = ?1"), [id])?;
        }
        c.execute(
            "INSERT INTO order_item(order_id, market_item_id, name) VALUES (?1, 'x', 'Bolt')",
            [id],
        )?;
        Ok(id)
    })
    .unwrap()
}

#[tokio::test]
async fn me_counts_orders_and_shipments() {
    let h = harness().await;
    order(&h, 1, "paid", ""); // to pack, to ship
    order(&h, 2, "paid", "packed_at = 't'"); // packed: still to ship
    order(&h, 3, "canceled", ""); // neither
    let late = order(
        &h,
        4,
        "sent",
        "sent_at = '2020-01-01T00:00:00+00:00', tracking_code = 'T'",
    );
    h.db.with(|c| ledger::orders::shipments::record_shipment(c, late))
        .unwrap();
    let counts = me(&h).await["counts"].clone();
    assert_eq!(counts["orders_to_ship"], 2);
    assert_eq!(counts["orders_to_pack"], 1);
    assert_eq!(counts["shipment_problems"], 1);
}

#[tokio::test]
async fn me_counts_the_rules() {
    let h = harness().await;
    for (name, enabled, draft) in [("on", 1, 0), ("off", 0, 0), ("draft", 1, 1)] {
        h.db.with(|c| {
            c.execute(
                "INSERT INTO repricing_rule(name, enabled, draft, created_at, updated_at) VALUES (?1, ?2, ?3, 't', 't')",
                rusqlite::params![name, enabled, draft],
            )?;
            Ok(())
        })
        .unwrap();
    }
    let counts = me(&h).await["counts"].clone();
    assert_eq!(
        (counts["rules_on"].as_i64(), counts["rules_total"].as_i64()),
        (Some(1), Some(3))
    );
}
