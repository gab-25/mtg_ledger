mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";
const FABLE: &str = "mtg:neo:356";

async fn item(h: &Harness, printing: &str) -> i64 {
    let (status, body) = h.add(printing, json!({})).await;
    assert!(status.is_success(), "{body}");
    body["id"].as_i64().unwrap()
}

fn listing(
    h: &Harness,
    item: i64,
    market: &str,
    status: &str,
    price: Option<i64>,
    qty: i64,
    mid: &str,
) {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO listing(item_id, market, status, price_cents, quantity, market_listing_id, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, '2026-01-01T00:00:00+00:00')",
            rusqlite::params![item, market, status, price, qty, mid],
        )?;
        Ok(())
    })
    .unwrap();
}

fn conflict(
    h: &Harness,
    item: i64,
    field: &str,
    local: &str,
    remote: &str,
    amount: Option<i64>,
    at: &str,
) -> i64 {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO sync_conflict(market, item_id, field, local_value, remote_value, remote_amount, created_at)
             VALUES ('ct', ?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![item, field, local, remote, amount, at],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

/// The demo conflicts of CardLedger's `SyncTest`: quantity, price, status.
async fn demo(h: &Harness) -> (i64, i64, i64, i64, i64) {
    let sheoldred = item(h, SHEOLDRED).await;
    let counter = item(h, COUNTERSPELL).await;
    let fable = item(h, FABLE).await;
    listing(h, sheoldred, "ct", "published", Some(1000), 2, "7");
    listing(h, counter, "ct", "published", Some(80), 1, "8");
    listing(h, fable, "ct", "published", Some(500), 1, "9");
    let q = conflict(
        h,
        sheoldred,
        "quantity",
        "2 for sale",
        "1 for sale",
        Some(1),
        "2026-01-01T00:00:01+00:00",
    );
    let p = conflict(
        h,
        counter,
        "price",
        "€0.80",
        "€0.70",
        Some(70),
        "2026-01-01T00:00:02+00:00",
    );
    let s = conflict(
        h,
        fable,
        "status",
        "Published",
        "Not on CardTrader",
        None,
        "2026-01-01T00:00:03+00:00",
    );
    (counter, fable, q, p, s)
}

async fn resolve(h: &Harness, id: i64, keep: &str) -> (StatusCode, Value) {
    h.send(
        "POST",
        &format!("/api/sync/conflicts/{id}/resolve/"),
        Some(json!({"keep": keep})),
    )
    .await
}

fn price(h: &Harness, item: i64) -> Option<i64> {
    h.db.with(|c| {
        Ok(c.query_row(
            "SELECT price_cents FROM listing WHERE item_id = ?1",
            [item],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

#[tokio::test]
async fn keep_remote_price() {
    let h = harness().await;
    let (counter, _, _, p, _) = demo(&h).await;
    let (status, body) = resolve(&h, p, "remote").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["messages"][0]["text"],
        "Conflict on Counterspell resolved."
    );
    assert_eq!(price(&h, counter), Some(70));
    let res: String =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT resolution FROM sync_conflict WHERE id = ?1",
                [p],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(res, "remote");
    let (_, page) = h.get_raw("/api/sync/", true).await;
    assert_eq!(
        page["log"][0]["message"],
        "CardTrader: conflict on Counterspell resolved (kept remote)"
    );
    // already resolved: gone
    assert_eq!(resolve(&h, p, "remote").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn keep_remote_quantity_in_units() {
    let h = harness().await;
    let (_, _, q, _, _) = demo(&h).await;
    assert_eq!(resolve(&h, q, "remote").await.0, StatusCode::OK);
    let qty: i64 =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT quantity FROM listing WHERE market_listing_id = '7'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(qty, 1);
}

#[tokio::test]
async fn keep_remote_status_marks_sold() {
    let h = harness().await;
    let (_, fable, _, _, s) = demo(&h).await;
    assert_eq!(resolve(&h, s, "remote").await.0, StatusCode::OK);
    let row: (String, String, Option<String>) =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT status, market_listing_id, sold_at FROM listing WHERE item_id = ?1",
                [fable],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!((row.0.as_str(), row.1.as_str()), ("sold", ""));
    assert!(row.2.is_some());
}

#[tokio::test]
async fn keep_ledger_requeues() {
    let h = harness().await;
    let (_, fable, _, _, s) = demo(&h).await;
    assert_eq!(resolve(&h, s, "ledger").await.0, StatusCode::OK);
    let row: (String, String) =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT status, market_listing_id FROM listing WHERE item_id = ?1",
                [fable],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!((row.0.as_str(), row.1.as_str()), ("to_publish", ""));
}

#[tokio::test]
async fn resolve_needs_a_choice() {
    let h = harness().await;
    let (_, _, _, p, _) = demo(&h).await;
    let (status, body) = resolve(&h, p, "").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["detail"], "Choose which source to keep.");
    let res: String =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT resolution FROM sync_conflict WHERE id = ?1",
                [p],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(res, "open");
}

#[tokio::test]
async fn sync_page() {
    let h = harness().await;
    demo(&h).await;
    // a priced and an unpriced listing waiting to be published
    let sol = item(&h, "mtg:mh2:32").await;
    let ragavan = item(&h, "mtg:mh2:138").await;
    listing(&h, ragavan, "ct", "to_publish", Some(100), 1, "");
    listing(&h, sol, "ct", "to_publish", None, 1, "");
    let (status, data) = h.get_raw("/api/sync/", true).await;
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(data["conflicts"].as_array().unwrap().len(), 3);
    let keys: std::collections::BTreeSet<_> = data["conflicts"][0]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let want: std::collections::BTreeSet<_> = [
        "id",
        "name",
        "set_code",
        "condition",
        "language",
        "service",
        "market",
        "local_value",
        "remote_value",
    ]
    .map(String::from)
    .into();
    assert_eq!(keys, want);
    assert_eq!(data["conflicts"][0]["local_value"], "2 for sale"); // oldest first
    assert_eq!(data["conflicts"][0]["set_code"], "DMU");
    assert_eq!(data["pending_changes"], 1);
    assert_eq!(data["unpriced"], 1);
    let conns = data["connections"].as_array().unwrap();
    assert_eq!(conns.len(), 1);
    let ct = &conns[0];
    assert_eq!(
        (
            ct["code"].as_str(),
            ct["name"].as_str(),
            ct["open_conflicts"].as_i64()
        ),
        (Some("ct"), Some("CardTrader"), Some(3))
    );
    let keys: std::collections::BTreeSet<_> = ct.as_object().unwrap().keys().cloned().collect();
    let want: std::collections::BTreeSet<_> = [
        "code",
        "name",
        "connected",
        "status",
        "last_sync",
        "handle",
        "orders_synced_at",
        "open_conflicts",
    ]
    .map(String::from)
    .into();
    assert_eq!(keys, want);
}

#[tokio::test]
async fn conflicts_filter_and_order() {
    let h = harness().await;
    demo(&h).await;
    let names = |d: &Value| {
        d["conflicts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let (_, d) = h.get_raw("/api/sync/?ordering=name", true).await;
    assert_eq!(
        names(&d),
        [
            "Counterspell",
            "Fable of the Mirror-Breaker",
            "Sheoldred, the Apocalypse"
        ]
    );
    let (_, d) = h.get_raw("/api/sync/?ordering=-name", true).await;
    assert_eq!(names(&d)[0], "Sheoldred, the Apocalypse");
    let (_, d) = h.get_raw("/api/sync/?q=dmr", true).await;
    assert_eq!(names(&d), ["Counterspell"]);
    let (_, d) = h.get_raw("/api/sync/?name=fable", true).await;
    assert_eq!(names(&d), ["Fable of the Mirror-Breaker"]);
    let (_, d) = h.get_raw("/api/sync/?ledger=2%20for", true).await;
    assert_eq!(names(&d), ["Sheoldred, the Apocalypse"]);
    let (_, d) = h.get_raw("/api/sync/?remote=NOT%20ON", true).await;
    assert_eq!(names(&d), ["Fable of the Mirror-Breaker"]);
    let (_, d) = h.get_raw("/api/sync/?ordering=ledger", true).await;
    assert_eq!(names(&d)[0], "Sheoldred, the Apocalypse"); // not sortable: default order
    let (_, d) = h.get_raw("/api/sync/?service=cm", true).await;
    assert_eq!(names(&d).len(), 3, "an unknown market is no filter");
    // the log shows the last 20 entries, newest first
    h.db.with(|c| {
        for i in 0..25 {
            ledger::sync::log(c, ledger::sync::Level::Warn, &format!("m{i}"))?;
        }
        Ok(())
    })
    .unwrap();
    let (_, d) = h.get_raw("/api/sync/", true).await;
    assert_eq!(d["log"].as_array().unwrap().len(), 20);
    assert_eq!(d["log"][0]["message"], "m24");
    assert_eq!(
        (
            d["log"][0]["level"].as_str(),
            d["log"][0]["level_label"].as_str()
        ),
        (Some("warn"), Some("Warning"))
    );
}

#[tokio::test]
async fn mark_synced_records_status_and_handle() {
    let h = harness().await;
    h.db.with(|c| {
        ledger::sync::mark_synced(c, ledger::domain::Market::CardTrader, None, Some("seller1"))?;
        Ok(())
    })
    .unwrap();
    let (_, d) = h.get_raw("/api/sync/", true).await;
    let c = d["connections"].as_array().unwrap();
    assert_eq!(
        (c[0]["status"].as_str(), c[0]["handle"].as_str()),
        (Some("ok"), Some("seller1"))
    );
    assert!(c[0]["last_sync"].is_string());
    h.db.with(|c| {
        ledger::sync::mark_synced(
            c,
            ledger::domain::Market::CardTrader,
            Some(&"x".repeat(400)),
            None,
        )
    })
    .unwrap();
    let (_, d) = h.get_raw("/api/sync/", true).await;
    assert_eq!(d["connections"][0]["status"], "error");
    assert_eq!(d["connections"][0]["handle"], "seller1");
    let err: String =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT last_error FROM market_connection WHERE market='ct'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(err.len(), 300);
}
