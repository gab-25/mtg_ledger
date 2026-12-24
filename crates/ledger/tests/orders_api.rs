mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use ledger::collection::timestamp;
use ledger::domain::Market;
use ledger::orders::query::{problem_count, to_pack_count};
use ledger::orders::{save_order, OrderFields, OrderLine};
use rusqlite::params;
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const THOUGHTSEIZE: &str = "mtg:2xm:107";

// Paid long ago: past any deadline. The "future" ones are never due in the lifetime of the tests.
const OVERDUE: &str = "2026-11-12T09:00:00.000000+00:00";
const SOON: &str = "2099-11-12T09:00:00.000000+00:00";
const MID: &str = "2099-11-16T09:00:00.000000+00:00";
const LATER: &str = "2099-11-17T09:00:00.000000+00:00";
const LATEST: &str = "2099-11-18T08:00:00.000000+00:00";

/// A line of an order: name, quantity and the collection item it sold.
type Line<'a> = (&'a str, i64, Option<i64>);

fn exec(h: &Harness, sql: &str, args: impl rusqlite::Params) {
    h.db.with(|c| {
        c.execute(sql, args)?;
        Ok(())
    })
    .unwrap();
}

/// A collection item at `location` with a sold listing on `market`; returns the item id.
async fn item(h: &Harness, printing: &str, location: &str) -> i64 {
    let (status, body) = h
        .add(printing, json!({"quantity": 3, "location": location}))
        .await;
    assert!(status.is_success(), "{body}");
    let id = body["id"].as_i64().unwrap();
    exec(
        h,
        "INSERT INTO listing(item_id, market, status, quantity, price_cents, updated_at) \
         VALUES (?1, 'ct', 'sold', 1, 100, 't')",
        [id],
    );
    id
}

/// Creates an order; `paid_at` None leaves it unpaid. Returns its id.
fn order(
    h: &Harness,
    n: i64,
    state: &str,
    paid_at: Option<&str>,
    market: &str,
    lines: &[Line],
) -> i64 {
    exec(
        h,
        "INSERT INTO \"order\"(market, market_order_id, code, state, paid_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 't')",
        params![market, n.to_string(), format!("o{n}"), state, paid_at],
    );
    let id = h.db.with(|c| Ok(c.last_insert_rowid())).unwrap();
    for (i, (name, qty, item)) in lines.iter().enumerate() {
        exec(
            h,
            "INSERT INTO order_item(order_id, market_item_id, name, quantity, expansion, price_cents, listing_id) \
             VALUES (?1, ?2, ?3, ?4, 'M10', 200, \
               (SELECT id FROM listing WHERE item_id = ?5 AND market = 'ct'))",
            params![id, format!("{n}-{i}"), name, qty, item],
        );
    }
    id
}

fn to_pack_count_of(c: &mut rusqlite::Connection) -> ledger::Result<i64> {
    to_pack_count(c)
}

fn set(h: &Harness, id: i64, assignments: &str) {
    exec(
        h,
        &format!("UPDATE \"order\" SET {assignments} WHERE id = ?1"),
        [id],
    );
}

fn plain(h: &Harness, n: i64, state: &str, paid_at: &str) -> i64 {
    order(h, n, state, Some(paid_at), "ct", &[("Bolt", 1, None)])
}

async fn get(h: &Harness, uri: &str) -> Value {
    let (status, body) = h.get_raw(uri, true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn orders(h: &Harness, query: &str) -> Value {
    get(h, &format!("/api/orders/?{query}")).await
}

fn ids(body: &Value) -> Vec<i64> {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect()
}

fn tab_counts(body: &Value) -> Vec<(String, i64)> {
    body["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["key"].as_str().unwrap().to_owned(),
                t["count"].as_i64().unwrap(),
            )
        })
        .collect()
}

fn counts(pairs: [(&str, i64); 4]) -> Vec<(String, i64)> {
    pairs.iter().map(|(k, n)| (k.to_string(), *n)).collect()
}

async fn stage(h: &Harness, id: i64) -> String {
    get(h, &format!("/api/orders/{id}/")).await["stage"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn stored_picked(h: &Harness, line: i64) -> bool {
    h.db.with(|c| {
        Ok(
            c.query_row("SELECT picked FROM order_item WHERE id = ?1", [line], |r| {
                r.get(0)
            })?,
        )
    })
    .unwrap()
}

fn line_id(h: &Harness, order: i64, name: &str) -> i64 {
    h.db.with(|c| {
        Ok(c.query_row(
            "SELECT id FROM order_item WHERE order_id = ?1 AND name = ?2",
            params![order, name],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

fn pick(h: &Harness, order: i64, name: &str) {
    exec(
        h,
        "UPDATE order_item SET picked = 1 WHERE order_id = ?1 AND name = ?2",
        params![order, name],
    );
}

// ---- stages ----

#[tokio::test]
async fn stages() {
    let h = harness().await;
    let to_pack = plain(&h, 1, "paid", SOON);
    let picking = order(
        &h,
        2,
        "paid",
        Some(SOON),
        "ct",
        &[("A", 1, None), ("B", 1, None)],
    );
    pick(&h, picking, "A");
    let packed = plain(&h, 3, "paid", SOON);
    set(&h, packed, "packed_at = 't'");
    let shipped = plain(&h, 4, "sent", SOON);
    set(&h, shipped, "packed_at = 't', sent_at = 't'");
    let arrived = plain(&h, 5, "arrived", SOON);
    let noted = plain(&h, 6, "paid", SOON);
    set(&h, noted, "issue_note = 'Card damaged', packed_at = 't'");
    let lost = plain(&h, 7, "lost", SOON);
    let rfc = plain(&h, 8, "request_for_cancel", SOON);
    let canceled_paid = plain(&h, 9, "canceled", SOON);
    let canceled_unpaid = plain(&h, 10, "canceled", SOON);
    set(&h, canceled_unpaid, "paid_at = NULL");
    let closed = plain(&h, 11, "closed", SOON);
    let hub = plain(&h, 12, "hub_pending", SOON);
    let done = plain(&h, 13, "done", SOON);
    let expected = [
        (to_pack, "to_pack"),
        (picking, "picking"),
        (packed, "packed"),
        (shipped, "shipped"),
        (arrived, "shipped"),
        (noted, "issue"),
        (lost, "issue"),
        (rfc, "issue"),
        (canceled_paid, "issue"),
        (canceled_unpaid, "shipped"),
        (closed, "shipped"),
        (hub, "to_pack"),
        (done, "shipped"),
    ];
    for (id, want) in expected {
        assert_eq!(stage(&h, id).await, want, "order {id}");
    }
}

// ---- the list ----

#[tokio::test]
async fn due_in_rows() {
    let h = harness().await;
    let today = timestamp();
    let yesterday = (chrono::Utc::now() - chrono::Duration::days(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    let due_today = plain(&h, 1, "paid", &today);
    set(&h, due_today, "max_shipping_days = 0");
    let overdue = plain(&h, 2, "paid", &yesterday);
    set(&h, overdue, "max_shipping_days = 0");
    let late_paid = plain(&h, 3, "paid", OVERDUE);
    let ok = plain(&h, 4, "paid", SOON);
    let longer = plain(&h, 5, "paid", "2099-11-13T09:00:00.000000+00:00");
    set(&h, longer, "max_shipping_days = 4");
    let body = orders(&h, "").await;
    let row = |id: i64| {
        body["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    };
    let rome_today = ledger::orders::shipments::today()
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(
        (
            row(due_today)["due"].clone(),
            row(due_today)["due_by"].clone()
        ),
        (json!("today"), json!(rome_today))
    );
    assert_eq!(row(overdue)["due"], "overdue");
    // Thursday 12 November 2026 + 2 working days (the default) = Monday 16
    assert_eq!(row(late_paid)["due_by"], "2026-11-16");
    assert_eq!(row(late_paid)["due"], "overdue");
    assert_eq!(row(ok)["due"], "ok");
    // Friday 13 November 2099 + 4 working days = Thursday 19
    assert_eq!(
        (row(longer)["due"].clone(), row(longer)["due_by"].clone()),
        (json!("ok"), json!("2099-11-19"))
    );
    let shipped = plain(&h, 6, "sent", SOON);
    set(&h, shipped, &format!("sent_at = '{today}'"));
    let body = orders(&h, "tab=shipped").await;
    let r = &body["results"][0];
    assert_eq!(
        (
            r["id"].clone(),
            r["due"].clone(),
            r["due_by"].clone(),
            r["stage"].clone()
        ),
        (json!(shipped), Value::Null, Value::Null, json!("shipped"))
    );
}

#[tokio::test]
async fn tabs_counts_and_order() {
    let h = harness().await;
    let recent = plain(&h, 1, "paid", LATEST);
    let old = plain(&h, 2, "paid", LATER);
    let overdue = plain(&h, 3, "paid", OVERDUE);
    let picking = order(
        &h,
        4,
        "paid",
        Some(MID),
        "ct",
        &[("A", 2, None), ("B", 1, None)],
    );
    pick(&h, picking, "A");
    let packed = plain(&h, 5, "paid", SOON);
    set(&h, packed, "packed_at = 't'");
    let first_sent = plain(&h, 6, "sent", SOON);
    set(
        &h,
        first_sent,
        "sent_at = '2026-11-16T09:00:00.000000+00:00'",
    );
    let last_sent = plain(&h, 7, "sent", SOON);
    set(&h, last_sent, &format!("sent_at = '{}'", timestamp()));
    plain(&h, 8, "lost", SOON);
    plain(&h, 9, "closed", SOON);
    order(
        &h,
        10,
        "paid",
        Some("2099-11-19T09:00:00.000000+00:00"),
        "cm",
        &[("Bolt", 1, None)],
    );
    let data = orders(&h, "").await;
    assert_eq!(data["tab"], "to_pack");
    assert_eq!(
        tab_counts(&data),
        counts([("to_pack", 5), ("packed", 1), ("shipped", 2), ("issues", 1)])
    );
    let labels: Vec<&str> = data["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["To pack", "Packed", "Shipped", "Issues"]);
    assert_eq!(&ids(&data)[..4], [overdue, picking, old, recent]);
    let row = data["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == picking)
        .unwrap();
    assert_eq!(
        (
            row["stage"].clone(),
            row["picked_count"].clone(),
            row["items_count"].clone()
        ),
        (json!("picking"), json!(2), json!(3))
    );
    assert_eq!(data["stats"]["shipped_today"], 1);
    assert_eq!(
        ids(&orders(&h, "tab=shipped").await),
        [last_sent, first_sent]
    );
    // the market filter also narrows the counts
    let cm = orders(&h, "market=cm").await;
    assert_eq!(
        tab_counts(&cm),
        counts([("to_pack", 1), ("packed", 0), ("shipped", 0), ("issues", 0)])
    );
    assert_eq!(cm["market"], "cm");
    // old keys still work
    assert_eq!(orders(&h, "tab=to_ship").await["tab"], "to_pack");
    assert_eq!(orders(&h, "tab=ct_zero").await["tab"], "to_pack");
    assert_eq!(orders(&h, "tab=completed").await["tab"], "shipped");
    assert_eq!(orders(&h, "tab=nope").await["tab"], "to_pack");
}

#[tokio::test]
async fn orders_tabs_and_stats() {
    let h = harness().await;
    for n in 1..=3 {
        let id = plain(&h, n, "paid", SOON);
        set(&h, id, "size = 1");
    }
    plain(&h, 4, "hub_pending", SOON);
    let data = orders(&h, "").await;
    assert_eq!(data["tab"], "to_pack");
    assert_eq!(data["results"].as_array().unwrap().len(), 4); // the paid ones and the CT Zero pending one
    assert_eq!(data["stats"]["items_to_ship"], 3);
    assert_eq!(data["stats"]["to_ship"], 3);
    let keys: Vec<&str> = data["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["to_pack", "packed", "shipped", "issues"]);
    assert_eq!(
        data["tabs"][0],
        json!({"key": "to_pack", "label": "To pack", "count": 4})
    );
    assert_eq!(data["orders_synced_at"], Value::Null);
    exec(&h, "UPDATE market_connection SET orders_synced_at = '2026-12-01T10:00:00.000000+00:00' WHERE market = 'cm'", []);
    exec(&h, "UPDATE market_connection SET orders_synced_at = '2026-12-02T10:00:00.000000+00:00' WHERE market = 'ct'", []);
    assert_eq!(
        orders(&h, "").await["orders_synced_at"],
        "2026-12-02T10:00:00.000000+00:00"
    );
    assert_eq!(
        orders(&h, "market=cm").await["orders_synced_at"],
        "2026-12-01T10:00:00.000000+00:00"
    );
}

#[tokio::test]
async fn stats_of_shipping_and_revenue() {
    let h = harness().await;
    let now = timestamp();
    let paid = plain(&h, 1, "paid", &now);
    set(&h, paid, "total_cents = 1000, size = 2");
    let canceled = plain(&h, 2, "canceled", &now);
    set(&h, canceled, "total_cents = 5000");
    let sent = plain(&h, 3, "sent", &now);
    set(&h, sent, &format!("total_cents = 234, sent_at = '{now}'"));
    let stats = orders(&h, "").await["stats"].clone();
    assert_eq!(
        stats,
        json!({"to_ship": 1, "items_to_ship": 2, "shipped_month": 1, "shipped_today": 1, "revenue_month": "12.34"})
    );
    let empty = orders(&h, "market=cm").await["stats"].clone();
    assert_eq!(empty["revenue_month"], "0.00");
}

#[tokio::test]
async fn column_filters_and_ordering() {
    let h = harness().await;
    let a = plain(&h, 1, "paid", SOON);
    set(&h, a, "buyer_username = 'ada', buyer_name = 'Ada L', ship_country_code = 'IT', total_cents = 1500, shipping_method = 'DHL Parcel'");
    let b = order(
        &h,
        2,
        "paid",
        Some(MID),
        "cm",
        &[("X", 2, None), ("Y", 3, None)],
    );
    set(&h, b, "buyer_username = 'bob', buyer_name = 'Robert', ship_country_code = 'de', total_cents = 500");
    let c = plain(&h, 3, "paid", LATER);
    set(&h, c, "buyer_username = 'cy', total_cents = 900");
    assert_eq!(ids(&orders(&h, "buyer=ROBERT").await), [b]);
    assert_eq!(
        ids(&orders(&h, "country=it,DE&ordering=code").await),
        [a, b]
    );
    assert_eq!(ids(&orders(&h, "items_min=2").await), [b]);
    assert_eq!(
        ids(&orders(&h, "value_min=9&value_max=15&ordering=-value").await),
        [a, c]
    );
    assert_eq!(ids(&orders(&h, "shipping=parcel").await), [a]);
    assert_eq!(
        ids(&orders(&h, "paid_from=2099-11-16&paid_to=2099-11-16").await),
        [b]
    );
    assert_eq!(
        ids(&orders(&h, "market=cm,ct&ordering=-buyer").await),
        [c, b, a]
    );
    assert_eq!(ids(&orders(&h, "stage=picking").await), Vec::<i64>::new());
    assert_eq!(
        ids(&orders(&h, "value_min=junk&ordering=nope").await),
        [a, b, c]
    ); // default: by the queue
    assert_eq!(
        tab_counts(&orders(&h, "buyer=ada").await)[0],
        ("to_pack".to_owned(), 1)
    );
}

// ---- the detail ----

#[tokio::test]
async fn detail_fields_and_next() {
    let h = harness().await;
    let first = plain(&h, 1, "paid", SOON);
    let second = plain(&h, 2, "paid", LATER);
    let data = get(&h, &format!("/api/orders/{first}/")).await;
    assert_eq!(data["next_id"], second);
    for key in [
        "stage",
        "due",
        "due_by",
        "picked_count",
        "items_count",
        "packed_at",
        "issue_note",
        "badge",
    ] {
        assert!(data.get(key).is_some(), "{key}");
    }
    assert_eq!(data["items"][0]["picked"], false);
    assert_eq!(
        data["badge"],
        json!({"label": "To ship", "tone": "pending"})
    );
    // the last one goes back to the first
    assert_eq!(
        get(&h, &format!("/api/orders/{second}/")).await["next_id"],
        first
    );
    let (status, _) = h.get_raw("/api/orders/9999/", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h.get_raw("/api/orders/x/", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn order_detail() {
    let h = harness().await;
    let sheoldred = item(&h, SHEOLDRED, "").await;
    let id = order(
        &h,
        1,
        "paid",
        Some(SOON),
        "ct",
        &[("Sheoldred", 1, Some(sheoldred))],
    );
    set(
        &h,
        id,
        "ship_name = 'Ada', ship_street = 'Via Po 1', ship_zip = '10100', ship_city = 'Torino', \
         ship_province = 'TO', ship_country = 'Italy', total_cents = 1234",
    );
    let data = get(&h, &format!("/api/orders/{id}/")).await;
    assert_eq!(
        data["address_lines"],
        json!(["Ada", "Via Po 1", "10100 Torino TO", "Italy"])
    );
    assert_eq!(data["can_ship"], true);
    assert_eq!(
        (data["state"].clone(), data["state_label"].clone()),
        (json!("paid"), json!("To ship"))
    );
    let line = &data["items"][0];
    assert_eq!(
        (line["name"].clone(), line["item_pk"].clone()),
        (json!("Sheoldred"), json!(sheoldred))
    );
    assert_eq!(line["price"], "2.00");
    assert_eq!(data["total"], "12.34");
    // a state the app does not know
    set(&h, id, "state = 'on_hold_x'");
    let data = get(&h, &format!("/api/orders/{id}/")).await;
    assert_eq!(
        (data["state_label"].clone(), data["badge"].clone()),
        (
            json!("On hold x"),
            json!({"label": "On hold x", "tone": "neutral"})
        )
    );
}

// ---- pick and pack ----

#[tokio::test]
async fn pick_then_pack() {
    let h = harness().await;
    let id = order(
        &h,
        1,
        "paid",
        Some(SOON),
        "ct",
        &[("A", 2, None), ("B", 1, None)],
    );
    let later = plain(&h, 2, "paid", "2099-11-12T09:05:00.000000+00:00");
    let (a, b) = (line_id(&h, id, "A"), line_id(&h, id, "B"));
    let path = format!("/api/orders/{id}/items/{a}/");
    let (status, body) = h.send("PATCH", &path, Some(json!({"picked": true}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"picked_count": 2, "items_count": 3, "stage": "picking"})
    );
    assert!(stored_picked(&h, a));
    let (status, body) = h.send("PATCH", &path, Some(json!({}))).await; // picked required
    assert_eq!(
        (status, body),
        (
            StatusCode::BAD_REQUEST,
            json!({"picked": ["This field is required."]})
        )
    );
    // not every line picked
    let (status, body) = h
        .send("POST", &format!("/api/orders/{id}/pack/"), Some(json!({})))
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("blocked"))
    );
    assert_eq!(body["detail"], "Pick every line first, or pack it anyway.");
    h.send(
        "PATCH",
        &format!("/api/orders/{id}/items/{b}/"),
        Some(json!({"picked": true})),
    )
    .await;
    let (status, body) = h
        .send("POST", &format!("/api/orders/{id}/pack/"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["next_id"], later);
    assert_eq!(
        body["messages"],
        json!([{"level": "success", "text": "Order #o1 packed."}])
    );
    assert_eq!(stage(&h, id).await, "packed");
    let first_packed: String =
        h.db.with(|c| {
            Ok(
                c.query_row("SELECT packed_at FROM \"order\" WHERE id = ?1", [id], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    // packing again keeps the first time
    h.send("POST", &format!("/api/orders/{id}/pack/"), None)
        .await;
    let again: String =
        h.db.with(|c| {
            Ok(
                c.query_row("SELECT packed_at FROM \"order\" WHERE id = ?1", [id], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(first_packed, again);
    // unpack
    let (status, body) = h
        .send("POST", &format!("/api/orders/{id}/unpack/"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["messages"][0]["text"], "Order #o1 is back to pack.");
    assert_eq!(stage(&h, id).await, "picking");
    let (status, _) = h.send("PATCH", &path, Some(json!({"picked": false}))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!stored_picked(&h, a));
}

#[tokio::test]
async fn force_and_last() {
    let h = harness().await;
    let id = plain(&h, 1, "paid", SOON);
    let (status, body) = h
        .send(
            "POST",
            &format!("/api/orders/{id}/pack/"),
            Some(json!({"force": true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["next_id"], Value::Null);
    let sent = plain(&h, 2, "sent", SOON);
    let (status, body) = h
        .send(
            "POST",
            &format!("/api/orders/{sent}/pack/"),
            Some(json!({"force": true})),
        )
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::CONFLICT, json!("blocked"))
    );
    assert_eq!(body["detail"], "Order #o2 is no longer to be shipped.");
    let (status, _) = h
        .send("POST", &format!("/api/orders/{sent}/unpack/"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // an order that is a hub_pending one can be packed
    let hub = plain(&h, 3, "hub_pending", SOON);
    let (status, _) = h
        .send(
            "POST",
            &format!("/api/orders/{hub}/pack/"),
            Some(json!({"force": "true"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // not found
    let (status, _) = h.send("POST", "/api/orders/9999/pack/", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let line = line_id(&h, id, "Bolt");
    let (status, _) = h
        .send(
            "PATCH",
            &format!("/api/orders/{sent}/items/{line}/"),
            Some(json!({"picked": true})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND); // a line of another order
}

#[tokio::test]
async fn issue() {
    let h = harness().await;
    let id = plain(&h, 1, "paid", SOON);
    set(&h, id, "packed_at = 't'");
    let path = format!("/api/orders/{id}/issue/");
    let (status, body) = h
        .send("POST", &path, Some(json!({"note": " Wrong card "})))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"][0]["text"], "Issue noted on order #o1.");
    let stored = |h: &Harness| -> (String, Option<String>) {
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT issue_note, issue_at FROM \"order\" WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
    };
    let (note, at) = stored(&h);
    assert_eq!(note, "Wrong card");
    assert!(at.is_some());
    assert_eq!(
        orders(&h, "tab=issues").await["results"][0]["issue_note"],
        "Wrong card"
    );
    let (_, body) = h.send("POST", &path, Some(json!({"note": ""}))).await;
    assert_eq!(body["messages"][0]["text"], "Issue cleared on order #o1.");
    assert_eq!(stored(&h), (String::new(), None));
    assert_eq!(stage(&h, id).await, "packed");
    let (status, body) = h
        .send("POST", &path, Some(json!({"note": "x".repeat(1001)})))
        .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::BAD_REQUEST,
            json!({"note": ["Ensure this value has at most 1000 characters (it has 1001)."]})
        )
    );
}

// ---- pick list and slips ----

#[tokio::test]
async fn pick_list_merged_and_sorted() {
    let h = harness().await;
    let bolt = item(&h, SHEOLDRED, "B2").await;
    let ring = item(&h, THOUGHTSEIZE, "A1").await;
    let first = order(
        &h,
        1,
        "paid",
        Some(SOON),
        "ct",
        &[
            ("Bolt", 1, Some(bolt)),
            ("Island", 2, None),
            ("Ring", 1, Some(ring)),
        ],
    );
    let second = order(
        &h,
        2,
        "paid",
        Some(SOON),
        "ct",
        &[
            ("Bolt", 2, Some(bolt)),
            ("Island", 1, None),
            ("Akroma", 1, None),
        ],
    );
    pick(&h, first, "Bolt");
    let data = get(&h, &format!("/api/orders/pick-list/?ids={second},{first}")).await;
    assert_eq!(
        data["orders"],
        json!([{"id": second, "code": "o2", "market": "ct"}, {"id": first, "code": "o1", "market": "ct"}])
    );
    let lines: Vec<Value> = data["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            json!([
                l["location"],
                l["name"],
                l["quantity"],
                l["orders"],
                l["picked"]
            ])
        })
        .collect();
    assert_eq!(
        lines,
        [
            json!(["A1", "Ring", 1, ["o1"], false]),
            json!(["B2", "Bolt", 3, ["o2", "o1"], false]),
            json!(["", "Akroma", 1, ["o2"], false]),
            json!(["", "Island", 3, ["o2", "o1"], false]),
        ]
    );
    pick(&h, second, "Bolt");
    let data = get(
        &h,
        &format!("/api/orders/pick-list/?ids={first},{second},{first},9999"),
    )
    .await;
    let bolt_line = data["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == "Bolt")
        .unwrap();
    assert_eq!(bolt_line["picked"], true);
    assert_eq!(data["orders"].as_array().unwrap().len(), 2);
    let (status, body) = h.get_raw("/api/orders/pick-list/?ids=1,x", true).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::BAD_REQUEST,
            json!({"ids": ["Enter comma-separated order ids."]})
        )
    );
    assert_eq!(
        get(&h, "/api/orders/pick-list/").await,
        json!({"orders": [], "lines": []})
    );
}

#[tokio::test]
async fn slips_sender_is_the_shop_name() {
    let h = harness().await;
    let a = plain(&h, 1, "paid", SOON);
    let b = plain(&h, 2, "paid", SOON);
    let uri = format!("/api/orders/slips/?ids={b},{a}");
    assert_eq!(get(&h, &uri).await["business"], json!({"shop_name": ""}));
    let (status, body) = h
        .send(
            "PUT",
            "/api/account/profile/",
            Some(json!({"shop_name": "Gab Cards"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let data = get(&h, &uri).await;
    assert_eq!(data["business"], json!({"shop_name": "Gab Cards"}));
    assert_eq!(ids(&json!({"results": data["orders"]})), [b, a]);
    assert!(data["orders"][0].get("items").is_some());
    assert!(data["orders"][0].get("invoice_number").is_none());
}

// ---- canceled orders and the counters ----

#[tokio::test]
async fn canceled_order_leaves_the_work_tabs_and_keeps_stock() {
    let h = harness().await;
    let copy = {
        let (_, body) = h.add(SHEOLDRED, json!({"quantity": 3})).await;
        body["id"].as_i64().unwrap()
    };
    exec(
        &h,
        "INSERT INTO listing(item_id, market, market_listing_id, status, quantity, price_cents, updated_at) \
         VALUES (?1, 'ct', 'L1', 'published', 3, 100, 't')",
        [copy],
    );
    let mut fields = OrderFields {
        code: "C1".into(),
        state: "paid".into(),
        paid_at: Some(OVERDUE.into()),
        ..OrderFields::default()
    };
    let line = OrderLine {
        market_item_id: "1".into(),
        market_listing_id: "L1".into(),
        name: "Sheoldred".into(),
        quantity: Some(1),
        ..OrderLine::default()
    };
    let save = |fields: &OrderFields| {
        h.db.with(|c| {
            save_order(
                c,
                Market::CardTrader,
                "100",
                fields,
                std::slice::from_ref(&line),
            )
        })
        .unwrap()
        .0
    };
    let id = save(&fields);
    let quantity = |h: &Harness| -> i64 {
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT quantity FROM collection_item WHERE id = ?1",
                [copy],
                |r| r.get(0),
            )?)
        })
        .unwrap()
    };
    assert_eq!(quantity(&h), 2);
    set(&h, id, "packed_at = 't'");
    let before = orders(&h, "").await;
    assert_eq!(
        tab_counts(&before),
        counts([("to_pack", 0), ("packed", 1), ("shipped", 0), ("issues", 0)])
    );
    fields.state = "request_for_cancel".into();
    save(&fields);
    fields.state = "canceled".into();
    save(&fields);
    // stock is not given back by itself, the order is out of the work tabs and shows in the issues
    assert_eq!(quantity(&h), 2);
    let after = orders(&h, "").await;
    assert_eq!(
        tab_counts(&after),
        counts([("to_pack", 0), ("packed", 0), ("shipped", 0), ("issues", 1)])
    );
    assert_eq!(ids(&orders(&h, "tab=packed").await), Vec::<i64>::new());
    assert_eq!(ids(&orders(&h, "tab=issues").await), [id]);
    assert_eq!(stage(&h, id).await, "issue");
    assert_eq!(h.db.with(to_pack_count_of).unwrap(), 0);
}

#[tokio::test]
async fn counters_of_the_sidebar() {
    let h = harness().await;
    plain(&h, 1, "paid", SOON);
    let picking = order(&h, 2, "paid", Some(SOON), "cm", &[("Bolt", 1, None)]);
    pick(&h, picking, "Bolt");
    let packed = plain(&h, 3, "paid", SOON);
    set(&h, packed, "packed_at = 't'");
    // shipped long ago, never delivered: late
    for (n, sent_at, state) in [
        (4, OVERDUE.to_owned(), "sent"),
        (5, timestamp(), "sent"),
        (6, OVERDUE.to_owned(), "arrived"),
    ] {
        let id = plain(&h, n, state, SOON);
        set(
            &h,
            id,
            &format!("sent_at = '{sent_at}', tracking_code = 'T'"),
        );
        h.db.with(|c| ledger::orders::shipments::record_shipment(c, id))
            .unwrap();
    }
    // untracked and past its expected date: a problem too; one returned is not
    let untracked = plain(&h, 7, "sent", SOON);
    set(&h, untracked, &format!("sent_at = '{OVERDUE}'"));
    let shipment =
        h.db.with(|c| ledger::orders::shipments::record_shipment(c, untracked))
            .unwrap()
            .unwrap();
    let returned = plain(&h, 8, "sent", SOON);
    set(&h, returned, &format!("sent_at = '{OVERDUE}'"));
    h.db.with(|c| ledger::orders::shipments::record_shipment(c, returned))
        .unwrap();
    exec(
        &h,
        "UPDATE shipment SET returned_at = 't' WHERE order_id = ?1",
        [returned],
    );
    assert!(shipment > 0);
    let (to_pack, problems) =
        h.db.with(|c| Ok((to_pack_count(c)?, problem_count(c)?)))
            .unwrap();
    assert_eq!((to_pack, problems), (2, 2));
}
