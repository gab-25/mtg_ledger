mod common;

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use common::http::{harness, Harness};
use ledger::orders::query::problem_count;
use ledger::orders::shipments::record_shipment;
use rusqlite::params;
use serde_json::{json, Value};

/// Noon UTC, `days_ago` days back (the same Rome day).
fn at(days_ago: i64) -> String {
    (Utc::now() - Duration::days(days_ago))
        .format("%Y-%m-%dT12:00:00.000000+00:00")
        .to_string()
}

fn day(days_ago: i64) -> String {
    (Utc::now() - Duration::days(days_ago))
        .format("%Y-%m-%d")
        .to_string()
}

fn exec(h: &Harness, sql: &str, args: impl rusqlite::Params) {
    h.db.with(|c| {
        c.execute(sql, args)?;
        Ok(())
    })
    .unwrap();
}

#[derive(Default)]
struct Ship<'a> {
    tracked: bool,
    tracking: &'a str,
    market: &'a str,
    total: i64,
    delivered: Option<String>,
    returned: Option<String>,
    postage: Option<i64>,
    state: &'a str,
}

/// A sent order shipped `days_ago` days back with its shipment (through `record_shipment`); returns the shipment id.
fn ship(h: &Harness, n: i64, days_ago: i64, s: Ship) -> i64 {
    let market = if s.market.is_empty() { "ct" } else { s.market };
    let state = if s.state.is_empty() { "sent" } else { s.state };
    exec(
        h,
        "INSERT INTO \"order\"(market, market_order_id, code, state, sent_at, tracked, tracking_code, \
         total_cents, buyer_username, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 't')",
        params![
            market,
            n.to_string(),
            format!("o{n}"),
            state,
            at(days_ago),
            s.tracked,
            s.tracking,
            s.total,
            format!("buyer{n}")
        ],
    );
    let order = h.db.with(|c| Ok(c.last_insert_rowid())).unwrap();
    let id =
        h.db.with(|c| Ok(record_shipment(c, order)?.unwrap()))
            .unwrap();
    exec(
        h,
        "UPDATE shipment SET delivered_at = ?2, returned_at = ?3, postage_cost_cents = ?4 WHERE id = ?1",
        params![id, s.delivered, s.returned, s.postage],
    );
    id
}

fn tracked(tracking: &str) -> Ship<'_> {
    Ship {
        tracked: true,
        tracking,
        total: 1000,
        ..Ship::default()
    }
}

async fn get(h: &Harness, query: &str) -> Value {
    let (status, body) = h.get_raw(&format!("/api/shipments/?{query}"), true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

fn ids(body: &Value) -> Vec<i64> {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect()
}

fn statuses(body: &Value) -> Vec<(i64, String)> {
    let mut rows: Vec<_> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_i64().unwrap(),
                r["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    rows.sort();
    rows
}

fn stored(
    h: &Harness,
    id: i64,
) -> (
    String,
    String,
    Option<i64>,
    String,
    Option<String>,
    Option<String>,
) {
    h.db.with(|c| {
        Ok(c.query_row(
            "SELECT carrier, tracking_code, postage_cost_cents, note, delivered_at, returned_at \
             FROM shipment WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )?)
    })
    .unwrap()
}

/// The scenario of `ShipmentsApiTest.test_statuses_tabs_and_kpis`: day numbers become days back from today (day 19).
struct Scenario {
    on_way: i64,
    late: i64,
    untracked: i64,
    untracked_late: i64,
    on_time: i64,
    tardy: i64,
    early: i64,
    returned: i64,
    arrived: i64,
}

fn scenario(h: &Harness) -> Scenario {
    let d = |n: i64| 19 - n;
    Scenario {
        on_way: ship(h, 1, d(16), tracked("T1")),
        late: ship(
            h,
            2,
            d(10),
            Ship {
                total: 3000,
                ..tracked("T2")
            },
        ),
        untracked: ship(
            h,
            3,
            d(16),
            Ship {
                market: "cm",
                total: 1000,
                ..Ship::default()
            },
        ),
        untracked_late: ship(
            h,
            4,
            d(1),
            Ship {
                total: 500,
                ..Ship::default()
            },
        ),
        on_time: ship(
            h,
            5,
            d(10),
            Ship {
                delivered: Some(at(d(14))),
                postage: Some(200),
                ..tracked("T3")
            },
        ),
        tardy: ship(
            h,
            6,
            d(5),
            Ship {
                delivered: Some(at(d(12))),
                postage: Some(450),
                ..tracked("T4")
            },
        ),
        early: ship(
            h,
            7,
            d(12),
            Ship {
                delivered: Some(at(d(15))),
                ..tracked("T7")
            },
        ),
        returned: ship(
            h,
            8,
            d(9),
            Ship {
                returned: Some(at(d(17))),
                ..tracked("T5")
            },
        ),
        arrived: ship(
            h,
            9,
            d(15),
            Ship {
                state: "arrived",
                ..tracked("T6")
            },
        ),
    }
}

#[tokio::test]
async fn statuses_tabs_and_kpis() {
    let h = harness().await;
    let s = scenario(&h);
    let data = get(&h, "").await;
    assert_eq!(data["tab"], "in_transit");
    assert_eq!(
        statuses(&data),
        vec![
            (s.on_way, "in_transit".to_owned()),
            (s.late, "late".to_owned()),
            (s.untracked, "no_tracking".to_owned()),
            (s.untracked_late, "no_tracking".to_owned()),
        ]
    );
    // newest first, then newest id
    assert_eq!(
        ids(&data),
        vec![s.untracked, s.on_way, s.late, s.untracked_late]
    );
    let tabs: Vec<(String, i64)> = data["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["key"].as_str().unwrap().to_owned(),
                t["count"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        tabs,
        [
            ("in_transit", 4),
            ("delivered", 4),
            ("problems", 2),
            ("returned", 1)
        ]
        .map(|(k, n)| (k.to_owned(), n))
    );
    let problems = get(&h, "tab=problems").await;
    let mut got = ids(&problems);
    got.sort();
    let mut want = vec![s.late, s.untracked_late];
    want.sort();
    assert_eq!(got, want);
    let delivered = get(&h, "tab=delivered").await;
    assert_eq!(statuses(&delivered), {
        let mut v: Vec<_> = [s.on_time, s.tardy, s.early, s.arrived]
            .iter()
            .map(|i| (*i, "delivered".to_owned()))
            .collect();
        v.sort();
        v
    });
    assert_eq!(
        statuses(&get(&h, "tab=returned").await),
        vec![(s.returned, "returned".to_owned())]
    );
    let row = data["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == s.on_way)
        .unwrap();
    assert_eq!(row["order_code"], "o1");
    assert_eq!(row["market"], "ct");
    assert_eq!(row["buyer_username"], "buyer1");
    assert_eq!(row["expected_by"], day(19 - 16 - 5));
    assert_eq!(row["days_since_shipped"], 3);
    assert_eq!(row["tracked"], true);
    assert_eq!(row["total"], "10.00");
    assert_eq!(row["postage_cost"], Value::Null);
    assert_eq!(row["note"], "");
    assert_eq!(row["returned_at"], Value::Null);
    assert_eq!(row["tracking_code"], "T1");
    let untracked = data["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == s.untracked)
        .unwrap();
    assert_eq!(untracked["tracked"], false);
    assert_eq!(
        data["kpis"],
        json!({
            "in_transit": 4, "in_transit_by_market": {"cm": 1, "ct": 3}, "delivered_30d": 3,
            "on_time_pct": "66.7", "problems": 2, "value_at_risk": "35.00", "postage_30d": "6.50",
            "postage_per_order": "3.25",
        })
    );
    assert_eq!(
        (
            data["count"].clone(),
            data["page"].clone(),
            data["num_pages"].clone()
        ),
        (json!(4), json!(1), json!(1))
    );
    let cm = get(&h, "market=cm").await;
    assert_eq!(cm["market"], "cm");
    assert_eq!(cm["kpis"]["in_transit"], 1);
    assert_eq!(
        cm["kpis"]["in_transit_by_market"],
        json!({"cm": 1, "ct": 3})
    );
    assert_eq!(get(&h, "tab=nope").await["tab"], "in_transit");
    // the sidebar counter agrees with the problems tab
    assert_eq!(h.db.with(|c| problem_count(c)).unwrap(), 2);
}

#[tokio::test]
async fn empty_kpis() {
    let h = harness().await;
    let kpis = get(&h, "").await["kpis"].clone();
    assert_eq!(kpis["on_time_pct"], Value::Null);
    assert_eq!(kpis["value_at_risk"], Value::Null);
    assert_eq!(kpis["postage_30d"], Value::Null);
    assert_eq!(kpis["postage_per_order"], Value::Null);
    assert_eq!(kpis["in_transit_by_market"], json!({"cm": 0, "ct": 0}));
}

#[tokio::test]
async fn column_filters_and_ordering() {
    let h = harness().await;
    let a = ship(
        &h,
        1,
        5,
        Ship {
            total: 1000,
            tracking: "AB123",
            tracked: true,
            ..Ship::default()
        },
    );
    let b = ship(
        &h,
        2,
        3,
        Ship {
            market: "cm",
            total: 5000,
            tracked: true,
            tracking: "ZZ9",
            ..Ship::default()
        },
    );
    exec(&h, "UPDATE shipment SET carrier = 'DHL' WHERE id = ?1", [b]);
    assert_eq!(ids(&get(&h, "code=O2").await), vec![b]);
    assert_eq!(ids(&get(&h, "market=cm").await), vec![b]);
    assert_eq!(ids(&get(&h, "buyer=YER1").await), vec![a]);
    assert_eq!(ids(&get(&h, "carrier=dhl").await), vec![b]);
    assert_eq!(ids(&get(&h, "carrier=ab12").await), vec![a]);
    assert_eq!(ids(&get(&h, "value_min=20").await), vec![b]);
    assert_eq!(ids(&get(&h, "value_max=20").await), vec![a]);
    assert_eq!(
        ids(&get(&h, &format!("shipped_from={}", day(4))).await),
        vec![b]
    );
    assert_eq!(
        ids(&get(&h, &format!("shipped_to={}", day(4))).await),
        vec![a]
    );
    assert_eq!(
        ids(&get(&h, &format!("expected_from={}", day(-1))).await),
        vec![b]
    );
    assert_eq!(ids(&get(&h, "status=late").await), Vec::<i64>::new());
    assert_eq!(ids(&get(&h, "status=in_transit,late").await).len(), 2);
    // an unreadable value is ignored
    assert_eq!(
        ids(&get(&h, "value_min=abc&shipped_from=x&market=zz").await).len(),
        2
    );
    assert_eq!(ids(&get(&h, "ordering=value").await), vec![a, b]);
    assert_eq!(ids(&get(&h, "ordering=-value").await), vec![b, a]);
    assert_eq!(ids(&get(&h, "ordering=-code").await), vec![b, a]);
    assert_eq!(ids(&get(&h, "ordering=carrier").await), vec![b, a]); // not sortable: the default order
                                                                     // the filters narrow the tab counts too
    let tabs = get(&h, "market=cm").await["tabs"].clone();
    assert_eq!(tabs[0]["count"], 1);
}

#[tokio::test]
async fn patch() {
    let h = harness().await;
    let id = ship(&h, 1, 3, tracked("T1"));
    exec(
        &h,
        "UPDATE shipment SET carrier = 'DHL' WHERE id = ?1",
        [id],
    );
    let uri = format!("/api/shipments/{id}/");
    let (status, body) = h
        .send(
            "PATCH",
            &uri,
            Some(json!({"postage_cost": "3.20", "note": "Fragile"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["messages"][0],
        json!({"level": "success", "text": "Shipment of order #o1 updated."})
    );
    let (carrier, tracking, postage, note, delivered, _) = stored(&h, id);
    assert_eq!(
        (carrier.as_str(), tracking.as_str(), postage, note.as_str()),
        ("DHL", "T1", Some(320), "Fragile")
    );
    assert!(delivered.is_none());
    h.send("PATCH", &uri, Some(json!({"delivered": true})))
        .await;
    assert!(stored(&h, id).4.is_some());
    h.send("PATCH", &uri, Some(json!({"returned": true}))).await;
    let row = &get(&h, "tab=returned").await["results"][0];
    assert_eq!(row["status"], "returned");
    h.send("PATCH", &uri, Some(json!({"delivered": true})))
        .await;
    assert!(stored(&h, id).5.is_none());
    h.send(
        "PATCH",
        &uri,
        Some(json!({"delivered": false, "carrier": "UPS", "tracking_code": "U9"})),
    )
    .await;
    let (carrier, tracking, _, _, delivered, _) = stored(&h, id);
    assert_eq!(
        (carrier.as_str(), tracking.as_str(), delivered),
        ("UPS", "U9", None)
    );
    // a blank postage clears it
    h.send("PATCH", &uri, Some(json!({"postage_cost": ""})))
        .await;
    assert_eq!(stored(&h, id).2, None);
    let (status, body) = h
        .send(
            "PATCH",
            &uri,
            Some(json!({"postage_cost": "-1", "note": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["postage_cost"].is_array());
    assert_eq!(stored(&h, id).3, "Fragile"); // nothing saved
    let (status, body) = h
        .send("PATCH", &uri, Some(json!({"carrier": "x".repeat(81)})))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = h
        .send("PATCH", "/api/shipments/999/", Some(json!({"note": "x"})))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(get(&h, "").await["kpis"]["in_transit"], 1);
}
