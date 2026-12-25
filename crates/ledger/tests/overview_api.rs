mod common;

use axum::http::StatusCode;
use chrono::{Datelike, Duration, Utc};
use chrono_tz::Europe::Rome;
use common::http::{harness, Harness};
use rusqlite::params;
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";
const SOLITUDE: &str = "mtg:mh2:32";
const BOX: &str = "mtg:sealed:dmu-draft-booster-box";

/// Noon UTC, `days_ago` days back (the same Rome day). Use `days_ago >= 1`: noon today may still be in the future.
fn at(days_ago: i64) -> String {
    (Utc::now() - Duration::days(days_ago))
        .format("%Y-%m-%dT12:00:00.000000+00:00")
        .to_string()
}

fn hours_ago(hours: i64) -> String {
    (Utc::now() - Duration::hours(hours)).to_rfc3339()
}

fn exec(h: &Harness, sql: &str, args: impl rusqlite::Params) -> i64 {
    h.db.with(|c| {
        c.execute(sql, args)?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

struct Fx {
    h: Harness,
    n: i64,
}

impl Fx {
    async fn new() -> Fx {
        Fx {
            h: harness().await,
            n: 0,
        }
    }

    fn item(&self, printing: &str, quantity: i64, cost: Option<i64>) -> i64 {
        self.item_at(printing, quantity, cost, "t", "")
    }

    fn item_at(
        &self,
        printing: &str,
        quantity: i64,
        cost: Option<i64>,
        created: &str,
        location: &str,
    ) -> i64 {
        exec(
            &self.h,
            "INSERT INTO collection_item(printing_id, quantity, cost_cents, created_at, updated_at, location) \
             VALUES (?1, ?2, ?3, ?4, 't', ?5)",
            params![printing, quantity, cost, created, location],
        )
    }

    fn listing(
        &self,
        item: i64,
        market: &str,
        price: i64,
        quantity: i64,
        market_price: Option<i64>,
    ) {
        exec(
            &self.h,
            "INSERT INTO listing(item_id, market, price_cents, quantity, market_price_cents, status, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'published', 't')",
            params![item, market, price, quantity, market_price],
        );
    }

    fn order(&mut self, market: &str, paid_at: String, total: i64, state: &str) -> i64 {
        self.n += 1;
        exec(
            &self.h,
            "INSERT INTO \"order\"(market, market_order_id, code, state, paid_at, total_cents, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 't')",
            params![market, self.n.to_string(), format!("o{}", self.n), state, paid_at, total],
        )
    }

    /// A line of `order` selling `item` (its sold listing on the order's market is created on first use).
    fn line(&mut self, order: i64, item: i64, price: i64, qty: i64) {
        let market: String = self
            .h
            .db
            .with(|c| {
                Ok(
                    c.query_row("SELECT market FROM \"order\" WHERE id = ?1", [order], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        exec(
            &self.h,
            "INSERT OR IGNORE INTO listing(item_id, market, price_cents, status, updated_at) \
             VALUES (?1, ?2, ?3, 'sold', 't')",
            params![item, market, price],
        );
        let listing: i64 = self
            .h
            .db
            .with(|c| {
                Ok(c.query_row(
                    "SELECT id FROM listing WHERE item_id = ?1 AND market = ?2",
                    params![item, market],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        self.n += 1;
        exec(
            &self.h,
            "INSERT INTO order_item(order_id, market_item_id, listing_id, name, quantity, price_cents) \
             VALUES (?1, ?2, ?3, 'x', ?4, ?5)",
            params![order, self.n.to_string(), listing, qty, price],
        );
    }

    fn orphan(&mut self, order: i64, price: Option<i64>, qty: i64) {
        self.n += 1;
        exec(
            &self.h,
            "INSERT INTO order_item(order_id, market_item_id, listing_id, name, quantity, price_cents) \
             VALUES (?1, ?2, NULL, 'gone', ?3, ?4)",
            params![order, self.n.to_string(), qty, price],
        );
    }

    async fn overview(&self, query: &str) -> Value {
        let (status, body) = self
            .h
            .get_raw(&format!("/api/overview/?{query}"), true)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }
}

#[tokio::test]
async fn empty() {
    let fx = Fx::new().await;
    let d = fx.overview("").await;
    let weeks = d["revenue_weeks"].as_array().unwrap();
    assert_eq!(weeks.len(), 12);
    assert!(weeks.iter().all(|w| w["total"] == "0.00"));
    assert_eq!(d["period"], "30d");
    for k in [
        "revenue_30d",
        "revenue_prev_30d",
        "avg_basket_30d",
        "gross_profit_30d",
        "net_sales",
        "gross_margin_pct",
    ] {
        assert_eq!(d[k], Value::Null, "{k}");
    }
    assert_eq!(d["orders_30d"], 0);
    assert_eq!(d["stock_by_set"], json!([]));
    assert_eq!(d["alerts"], json!([]));
}

#[tokio::test]
async fn revenue() {
    let mut fx = Fx::new().await;
    let mtg = fx.item(SHEOLDRED, 5, None);
    for (id, days, total, state) in [
        (1, 1, 2000, "paid"),
        (2, 3, 1000, "paid"),
        (3, 40, 750, "paid"),
        (4, 1, 9900, "canceled"),
    ] {
        let _ = id;
        let o = fx.order("ct", at(days), total, state);
        fx.line(o, mtg, total, 1);
    }
    let no_line = fx.order("ct", at(1), 5000, "paid"); // no line of the game: not counted
    let _ = no_line;
    let d = fx.overview("").await;
    assert_eq!(
        (
            &d["revenue_30d"],
            &d["revenue_prev_30d"],
            &d["orders_30d"],
            &d["avg_basket_30d"]
        ),
        (&json!("30.00"), &json!("7.50"), &json!(2), &json!("15.00"))
    );
    assert_eq!(d["revenue"], d["revenue_30d"]);
    let weeks = d["revenue_weeks"].as_array().unwrap();
    let today = Utc::now().with_timezone(&Rome).date_naive();
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    assert_eq!(weeks.last().unwrap()["week_start"], monday.to_string());
    assert_eq!(
        weeks[0]["week_start"],
        (monday - Duration::weeks(11)).to_string()
    );
    let sum: f64 = weeks
        .iter()
        .map(|w| w["total"].as_str().unwrap().parse::<f64>().unwrap())
        .sum();
    assert_eq!(sum, 37.5);
    // a market filter leaves the other market out
    let cm = fx.overview("market=cm").await;
    assert_eq!(
        (&cm["revenue_30d"], &cm["orders_30d"]),
        (&Value::Null, &json!(0))
    );
}

#[tokio::test]
async fn an_order_counts_for_the_share_of_its_game_lines() {
    let mut fx = Fx::new().await;
    let o = fx.order("ct", at(1), 3300, "paid");
    let item = fx.item(SHEOLDRED, 1, None);
    fx.line(o, item, 2000, 1);
    fx.orphan(o, Some(1000), 1);
    let d = fx.overview("").await; // 33.00 x 20 / 30
    assert_eq!(
        (&d["revenue"], &d["orders"], &d["avg_basket"]),
        (&json!("22.00"), &json!(1), &json!("22.00"))
    );
    let sum: f64 = d["revenue_weeks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["total"].as_str().unwrap().parse::<f64>().unwrap())
        .sum();
    assert_eq!(sum, 22.0);
}

#[tokio::test]
async fn weeks_split_singles_and_sealed() {
    let mut fx = Fx::new().await;
    let card = fx.item(SHEOLDRED, 1, None);
    let sealed = fx.item(BOX, 1, None);
    let o = fx.order("ct", at(1), 3000, "paid");
    fx.line(o, card, 1000, 2);
    fx.line(o, sealed, 1000, 1);
    let d = fx.overview("").await;
    let w = d["revenue_weeks"].as_array().unwrap();
    let total = |k: &str| -> f64 {
        w.iter()
            .map(|x| x[k].as_str().unwrap().parse::<f64>().unwrap())
            .sum()
    };
    assert_eq!(
        (total("total"), total("singles"), total("sealed")),
        (30.0, 20.0, 10.0)
    );
}

#[tokio::test]
async fn gross_profit() {
    let mut fx = Fx::new().await;
    let sheoldred = fx.item(SHEOLDRED, 1, Some(1200));
    let counterspell = fx.item(COUNTERSPELL, 1, None); // no cost: 0
    let order = fx.order("ct", at(2), 5000, "paid");
    exec(
        &fx.h,
        "UPDATE \"order\" SET net_cents = 5000 WHERE id = ?1",
        [order],
    );
    fx.line(order, sheoldred, 2000, 2);
    fx.line(order, counterspell, 500, 1);
    let old = fx.order("ct", at(45), 2000, "paid");
    fx.line(old, sheoldred, 2000, 1);
    let d = fx.overview("").await; // the net 50 shared by value (40, 5 of 45)... minus 2 x 12 and 0
    assert_eq!(
        (
            &d["gross_profit"],
            &d["gross_profit_30d"],
            &d["net_sales"],
            &d["gross_margin_pct"]
        ),
        (
            &json!("26.00"),
            &json!("26.00"),
            &json!("50.00"),
            &json!("52.0")
        )
    );
}

#[tokio::test]
async fn stock_by_set() {
    let fx = Fx::new().await;
    let sheoldred = fx.item(SHEOLDRED, 3, None);
    fx.listing(sheoldred, "ct", 1000, 3, None);
    let counterspell = fx.item(COUNTERSPELL, 2, None);
    fx.listing(counterspell, "ct", 200, 1, None);
    fx.listing(counterspell, "cm", 300, 2, None);
    fx.item(SOLITUDE, 5, None); // not on sale
    let stock = |d: &Value| -> Vec<(String, String)> {
        d["stock_by_set"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["code"].as_str().unwrap().to_owned(),
                    s["value"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    let d = fx.overview("").await;
    assert_eq!(
        stock(&d),
        [
            ("DMU".into(), "30.00".into()),
            ("DMR".into(), "4.00".into())
        ]
    );
    assert!(d["stock_by_set"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| !s["name"].as_str().unwrap().is_empty()));
    assert_eq!(
        stock(&fx.overview("market=cm").await),
        [("DMR".to_owned(), "6.00".to_owned())]
    );
}

#[tokio::test]
async fn sell_through() {
    let mut fx = Fx::new().await;
    let item = fx.item(SHEOLDRED, 8, None);
    fx.item_at(COUNTERSPELL, 3, None, &hours_ago(24), "");
    let o = fx.order("ct", at(2), 2000, "paid");
    fx.line(o, item, 1000, 2);
    let p = fx.order("ct", at(40), 1000, "paid");
    fx.line(p, item, 1000, 1);
    let d = fx.overview("").await;
    // stock 11, sold 2: 2 / 13; before: (13 - 3) + 1 = 11 → 1 / 11
    assert_eq!(
        (&d["sell_through"], &d["sell_through_prev"]),
        (&json!("15.4"), &json!("9.1"))
    );
    let none = Fx::new().await.overview("").await;
    assert_eq!(
        (&none["sell_through"], &none["sell_through_prev"]),
        (&Value::Null, &Value::Null)
    );
}

#[tokio::test]
async fn periods() {
    let mut fx = Fx::new().await;
    let item = fx.item(SHEOLDRED, 1, None);
    let o = fx.order("ct", hours_ago(1), 1000, "paid");
    fx.line(o, item, 1000, 1);
    let old = fx.order("ct", at(10), 4000, "paid");
    fx.line(old, item, 4000, 1);
    for (period, revenue) in [("7d", "10.00"), ("30d", "50.00")] {
        let d = fx.overview(&format!("period={period}")).await;
        assert_eq!(
            (
                d["period"].as_str().unwrap(),
                d["revenue"].as_str().unwrap()
            ),
            (period, revenue)
        );
    }
    for period in ["qtd", "ytd"] {
        let d = fx.overview(&format!("period={period}")).await;
        assert_eq!(d["period"], period);
        assert!(d["orders"].as_i64().unwrap() >= 1);
        assert!(d["revenue_prev"].is_null() || d["revenue_prev"].is_string());
    }
    let prev = fx.overview("period=7d").await;
    assert_eq!(prev["revenue_prev"], json!("40.00"));
}

#[tokio::test]
async fn bad_filters_are_400() {
    let fx = Fx::new().await;
    for q in ["game=chess", "game=all", "market=zz", "period=90d"] {
        let (status, body) = fx.h.get_raw(&format!("/api/overview/?{q}"), true).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{q}");
        assert!(body.is_object());
    }
    assert_eq!(fx.overview("game=mtg").await["period"], "30d");
}

#[tokio::test]
async fn alerts() {
    let mut fx = Fx::new().await;
    // an order to pack, 10 days overdue
    fx.order("ct", at(10), 1000, "paid");
    // two listings below market: 12.50 -> 10.00 x 2, 5.00 -> 4.00 x 1
    let a = fx.item(SHEOLDRED, 2, None);
    fx.listing(a, "ct", 1000, 2, Some(1250));
    let b = fx.item(COUNTERSPELL, 1, None);
    fx.listing(b, "ct", 400, 1, Some(500));
    // a stale item, not listed
    fx.item_at(
        SOLITUDE,
        4,
        None,
        &(Utc::now() - Duration::days(100)).to_rfc3339(),
        "",
    );
    // a full location
    exec(
        &fx.h,
        "INSERT INTO location(code, capacity) VALUES ('A1', 10)",
        [],
    );
    fx.item_at(BOX, 10, None, "t", "A1");
    let d = fx.overview("").await;
    let alerts = d["alerts"].as_array().unwrap();
    let kinds: Vec<&str> = alerts.iter().map(|a| a["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "orders_to_pack",
            "below_market",
            "not_listed",
            "stale",
            "locations_full"
        ]
    );
    assert_eq!(
        alerts[0],
        json!({"kind": "orders_to_pack", "title": "1 order to pack",
               "sub": "1 overdue · 0 due today · oldest 10 days",
               "href": "/mtg/orders?tab=to_pack", "tone": "danger"})
    );
    assert_eq!(
        alerts[1],
        json!({"kind": "below_market", "title": "2 listings below market",
               "sub": "avg −20.0% · €6.00 under market", "href": "/mtg/sale?below_market=1", "tone": "warn"})
    );
    assert_eq!(alerts[2]["title"], "14 copies not listed");
    assert_eq!(alerts[2]["href"], "/mtg/inventory?view=not_listed");
    assert_eq!(alerts[3]["title"], "1 item unsold for 90+ days");
    assert_eq!(alerts[3]["sub"], "4 copies");
    assert_eq!(
        alerts[4],
        json!({"kind": "locations_full", "title": "1 location almost full", "sub": "A1 10/10",
               "href": "/mtg/inventory?location=A1", "tone": "warn"})
    );
    // the order alert follows the market filter
    let cm = fx.overview("market=cm").await;
    assert!(cm["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["kind"] != "orders_to_pack"));
}

#[tokio::test]
async fn overview_with_deleted_items_and_no_costs() {
    let mut fx = Fx::new().await;
    let item = fx.item(SHEOLDRED, i64::MAX / 4, None);
    let o = fx.order("ct", at(1), 1000, "paid");
    fx.line(o, item, i64::MAX / 8, i64::MAX / 8); // an absurd line
    let gone = fx.order("ct", at(2), 500, "paid");
    fx.orphan(gone, Some(500), 1); // its article was deleted
    fx.orphan(gone, None, 3);
    let free = fx.order("cm", at(2), 800, "paid");
    let cheap = fx.item(COUNTERSPELL, 1, None);
    fx.line(free, cheap, 800, 1); // no cost: 0
    let d = fx.overview("").await;
    assert_eq!(d["orders"], 2);
    assert!(d["gross_profit"].is_string() && d["net_sales"].is_string());
    assert!(d["sell_through"].is_string());
    assert_eq!(fx.overview("period=ytd").await["period"], "ytd");
}
