mod common;

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use chrono_tz::Europe::Rome;
use common::http::{harness, Harness};
use rusqlite::params;
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";

/// Noon UTC, `days_ago` days back (the same Rome day).
fn at(days_ago: i64) -> String {
    (Utc::now() - Duration::days(days_ago))
        .format("%Y-%m-%dT12:00:00.000000+00:00")
        .to_string()
}

fn today() -> chrono::NaiveDate {
    Utc::now().with_timezone(&Rome).date_naive()
}

struct Fx {
    h: Harness,
    n: i64,
    sheoldred: i64,
    counterspell: i64,
}

fn exec(h: &Harness, sql: &str, args: impl rusqlite::Params) -> i64 {
    h.db.with(|c| {
        c.execute(sql, args)?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

fn item(h: &Harness, printing: &str, quantity: i64, cost: Option<i64>) -> i64 {
    exec(
        h,
        "INSERT INTO collection_item(printing_id, quantity, cost_cents, created_at, updated_at) \
         VALUES (?1, ?2, ?3, 't', 't')",
        params![printing, quantity, cost],
    )
}

impl Fx {
    #[allow(clippy::too_many_arguments)]
    fn order(
        &mut self,
        market: &str,
        paid_at: String,
        total: i64,
        fee: Option<i64>,
        net: Option<i64>,
        state: &str,
        country: &str,
    ) -> i64 {
        self.n += 1;
        exec(
            &self.h,
            "INSERT INTO \"order\"(market, market_order_id, code, state, paid_at, total_cents, market_fee_cents, \
             net_cents, ship_country_code, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 't')",
            params![
                market,
                self.n.to_string(),
                format!("o{}", self.n),
                state,
                paid_at,
                total,
                fee,
                net,
                country
            ],
        )
    }

    /// A line of `order` selling `item` (its listing on the order's market is created on first use).
    fn line(&mut self, order: i64, item: i64, price: i64, qty: i64, listed_at: Option<String>) {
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
            "INSERT OR IGNORE INTO listing(item_id, market, price_cents, listed_at, status, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 'sold', 't')",
            params![item, market, price, listed_at],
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

    /// A line whose listing is gone.
    fn orphan_line(&mut self, order: i64, price: Option<i64>, qty: i64) {
        self.n += 1;
        exec(
            &self.h,
            "INSERT INTO order_item(order_id, market_item_id, listing_id, name, quantity, price_cents) \
             VALUES (?1, ?2, NULL, 'gone', ?3, ?4)",
            params![order, self.n.to_string(), qty, price],
        );
    }

    async fn report(&self, query: &str) -> Value {
        let (status, body) = self
            .h
            .get_raw(&format!("/api/reports/?{query}"), true)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }
}

async fn fixtures() -> Fx {
    let h = harness().await;
    let sheoldred = item(&h, SHEOLDRED, 2, Some(1000));
    let counterspell = item(&h, COUNTERSPELL, 1, None);
    let mut fx = Fx {
        h,
        n: 0,
        sheoldred,
        counterspell,
    };
    let a = fx.order("cm", at(2), 5000, Some(500), None, "paid", "IT");
    fx.line(a, sheoldred, 2000, 2, Some(at(10)));
    fx.line(a, counterspell, 1000, 1, None);
    exec(
        &fx.h,
        "INSERT INTO shipment(order_id, postage_cost_cents) VALUES (?1, 300)",
        [a],
    );
    // a ct order whose only line lost its listing: it counts for no game
    let b = fx.order("ct", at(5), 3300, Some(300), Some(3000), "paid", "DE");
    fx.orphan_line(b, Some(3000), 1);
    let c = fx.order("ct", at(3), 9900, None, None, "canceled", "");
    fx.line(c, counterspell, 9900, 1, None);
    let d = fx.order("cm", at(40), 2000, None, Some(2000), "paid", "");
    fx.line(d, counterspell, 2000, 1, None);
    fx
}

#[tokio::test]
async fn kpis_and_range() {
    let fx = fixtures().await;
    let data = fx.report("").await;
    let t = today();
    assert_eq!(
        data["range"],
        json!({"from": (t - Duration::days(29)).to_string(), "to": t.to_string(),
               "prev_from": (t - Duration::days(59)).to_string(),
               "prev_to": (t - Duration::days(30)).to_string()})
    );
    // 45 - 3 postage - 2 x 10 cost; Counterspell has no cost: 0
    assert_eq!(
        data["kpis"],
        json!({"net_sales": "45.00", "net_sales_prev": "20.00", "gross_profit": "25.00",
               "profit_coverage_pct": "80.0", "orders": 1, "avg_basket": "45.00",
               "fees": "5.00", "postage": "3.00", "cost_of_goods": "20.00", "net_profit": "22.00"})
    );
    let weeks = data["weeks"].as_array().unwrap();
    let total: f64 = weeks
        .iter()
        .map(|w| w["net_sales"].as_str().unwrap().parse::<f64>().unwrap())
        .sum();
    assert_eq!(total, 45.0);
    use chrono::Datelike;
    let monday = t - Duration::days(t.weekday().num_days_from_monday() as i64);
    assert_eq!(weeks.last().unwrap()["week_start"], monday.to_string());
}

#[tokio::test]
async fn breakdowns() {
    let fx = fixtures().await;
    let data = fx.report("").await;
    assert_eq!(
        data["by_market"],
        json!([
            {"market": "cm", "share_pct": "100.0", "net_sales": "45.00", "orders": 1, "fees": "5.00",
             "margin_pct": "55.6"},
            {"market": "ct", "share_pct": "0.0", "net_sales": "0.00", "orders": 0, "fees": "0.00",
             "margin_pct": null},
        ])
    );
    let sets = data["by_set"].as_array().unwrap();
    let head: Vec<_> = sets
        .iter()
        .map(|s| {
            (
                s["name"].as_str().unwrap(),
                s["game"].as_str().unwrap(),
                s["units"].as_i64().unwrap(),
                s["net_sales"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        head,
        vec![
            ("Dominaria United", "mtg", 2, "36.00"),
            ("Dominaria Remastered", "mtg", 1, "9.00")
        ]
    );
    assert_eq!(
        (&sets[0]["code"], &sets[1]["code"]),
        (&json!("DMU"), &json!("DMR"))
    );
    assert_eq!(
        (
            &sets[0]["profit"],
            &sets[0]["margin_pct"],
            &sets[0]["days_to_sell"]
        ),
        (&json!("16.00"), &json!("44.4"), &json!(8.0))
    );
    // no cost: 0
    assert_eq!(
        (&sets[1]["profit"], &sets[1]["margin_pct"]),
        (&json!("9.00"), &json!("100.0"))
    );
    assert_eq!(sets[1]["days_to_sell"], Value::Null);
    assert_eq!(
        data["by_country"],
        json!([{"code": "IT", "orders": 1, "share_pct": "100.0"}])
    );
}

#[tokio::test]
async fn set_table_columns_filter_and_sort() {
    let fx = fixtures().await;
    let names = |d: &Value| -> Vec<String> {
        d["by_set"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        names(&fx.report("set=remaster").await),
        ["Dominaria Remastered"]
    );
    assert_eq!(names(&fx.report("set=dmu").await), ["Dominaria United"]);
    assert_eq!(names(&fx.report("units_min=2").await), ["Dominaria United"]);
    assert_eq!(
        names(&fx.report("ordering=sales").await),
        ["Dominaria Remastered", "Dominaria United"]
    );
    assert_eq!(
        names(&fx.report("ordering=-days").await),
        ["Dominaria United", "Dominaria Remastered"]
    );
    // sales and profit take euros: DMU has 36.00 net and 16.00 profit
    assert_eq!(
        names(&fx.report("sales_min=40").await),
        Vec::<String>::new()
    );
    assert_eq!(
        names(&fx.report("sales_min=30").await),
        ["Dominaria United"]
    );
    assert_eq!(
        names(&fx.report("profit_max=10").await),
        ["Dominaria Remastered"]
    );
    // an unreadable value is ignored
    assert_eq!(
        names(&fx.report("units_min=abc&ordering=nope").await).len(),
        2
    );
}

#[tokio::test]
async fn filters() {
    let mut fx = fixtures().await;
    // Magic: only on cm so far
    assert_eq!(fx.report("market=ct").await["kpis"]["net_sales"], "0.00");
    let e = fx.order("ct", at(1), 1500, None, Some(1500), "paid", "FR");
    let cs = fx.counterspell;
    fx.line(e, cs, 1500, 1, None);
    assert_eq!(fx.report("market=ct").await["kpis"]["net_sales"], "15.00");
    let mtg = fx.report("game=mtg").await;
    assert_eq!(
        (
            &mtg["kpis"]["net_sales"],
            &mtg["kpis"]["orders"],
            &mtg["kpis"]["net_sales_prev"]
        ),
        (&json!("60.00"), &json!(2), &json!("20.00"))
    );
    let t = today();
    let narrow = fx
        .report(&format!("from={}&to={}", t - Duration::days(3), t))
        .await;
    assert_eq!(
        (
            &narrow["kpis"]["net_sales"],
            &narrow["range"]["prev_to"],
            &narrow["range"]["prev_from"]
        ),
        (
            &json!("60.00"),
            &json!((t - Duration::days(4)).to_string()),
            &json!((t - Duration::days(7)).to_string())
        )
    );
    assert_eq!(narrow["kpis"]["net_sales_prev"], "0.00");
}

#[tokio::test]
async fn game_share_of_a_mixed_order() {
    let mut fx = fixtures().await;
    // a line that lost its listing belongs to no game: only its share left out of the order
    let mixed = fx.order("ct", at(1), 4000, Some(400), Some(4000), "paid", "");
    fx.orphan_line(mixed, Some(3000), 1);
    let cs = fx.counterspell;
    fx.line(mixed, cs, 1000, 1, None);
    let data = fx.report("game=mtg").await;
    // 45 + 40 x 10/40; fees 5 + 4 x 1/4
    assert_eq!(
        (
            &data["kpis"]["net_sales"],
            &data["kpis"]["orders"],
            &data["kpis"]["fees"]
        ),
        (&json!("55.00"), &json!(2), &json!("6.00"))
    );
}

#[tokio::test]
async fn order_line_without_listing_counts_for_no_game() {
    let mut fx = fixtures().await;
    // no price on any line: no listing, nothing counted; an order with no lines at all as well
    let x = fx.order("cm", at(1), 1000, None, Some(1000), "paid", "");
    fx.orphan_line(x, None, 2);
    fx.order("cm", at(1), 1000, None, Some(1000), "paid", "");
    let data = fx.report("").await;
    assert_eq!(data["kpis"]["orders"], 1);
    assert_eq!(data["kpis"]["net_sales"], "45.00");
    assert_eq!(
        data["by_country"],
        json!([{"code": "IT", "orders": 1, "share_pct": "100.0"}])
    );
    // a priceless counted line shares the order evenly
    let y = fx.order("cm", at(1), 1000, None, Some(1000), "paid", "");
    fx.orphan_line(y, None, 1);
    let (sh, cs) = (fx.sheoldred, fx.counterspell);
    fx.line(y, sh, 0, 1, None);
    fx.line(y, cs, 0, 1, None);
    exec(
        &fx.h,
        "UPDATE order_item SET price_cents = NULL WHERE order_id = ?1",
        [y],
    );
    let data = fx.report("").await;
    assert_eq!(data["kpis"]["net_sales"], "51.67");
}

#[tokio::test]
async fn huge_quantities_do_not_overflow() {
    let mut fx = fixtures().await;
    let (sh, cs) = (fx.sheoldred, fx.counterspell);
    let big = item(&fx.h, COUNTERSPELL, i64::MAX, Some(9_999_999_999));
    let x = fx.order("cm", at(1), 100, None, Some(100), "paid", "");
    for it in [sh, cs, big] {
        fx.line(x, it, 9_999_999_999, i64::MAX, None);
    }
    for market in ["", "cm"] {
        let data = fx.report(&format!("market={market}")).await;
        let net: f64 = data["kpis"]["net_sales"].as_str().unwrap().parse().unwrap();
        assert!(net >= 45.0, "{net}");
        assert!(data["kpis"]["net_profit"].is_string());
        assert_eq!(data["kpis"]["orders"], 2);
    }
    let (status, _, _) = fx.h.get_bytes("/api/reports/sets.csv", true).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn net_profit_without_costs() {
    let mut fx = fixtures().await;
    // no sales at all: no profit
    let none = fx.report("from=2020-01-01&to=2020-01-31").await["kpis"].clone();
    assert_eq!(
        (
            &none["gross_profit"],
            &none["profit_coverage_pct"],
            &none["net_profit"],
            &none["avg_basket"]
        ),
        (&json!(null), &json!(null), &json!("0.00"), &json!(null))
    );
    // lines without cost: both profits are the net sales
    let e = fx.order("ct", at(1), 1500, None, Some(1500), "paid", "");
    let cs = fx.counterspell;
    fx.line(e, cs, 1500, 1, None);
    let kpis = fx.report("market=ct").await["kpis"].clone();
    assert_eq!(
        (
            &kpis["gross_profit"],
            &kpis["profit_coverage_pct"],
            &kpis["cost_of_goods"],
            &kpis["net_profit"]
        ),
        (
            &json!("15.00"),
            &json!("0.0"),
            &json!("0.00"),
            &json!("15.00")
        )
    );
}

#[tokio::test]
async fn validation() {
    let fx = fixtures().await;
    for q in [
        "from=2026-12-01&to=2026-11-01",
        "from=tomorrow",
        "market=ebay",
        "game=chess",
        "game=all",
        "game=pokemon",
    ] {
        let (status, body) = fx.h.get_raw(&format!("/api/reports/?{q}"), true).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{q}: {body}");
        let (status, _) =
            fx.h.get_raw(&format!("/api/reports/sets.csv?{q}"), true)
                .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{q}");
    }
}

#[tokio::test]
async fn sets_csv() {
    let fx = fixtures().await;
    let (status, headers, body) = fx.h.get_bytes("/api/reports/sets.csv?game=mtg", true).await;
    assert_eq!(status, StatusCode::OK);
    let t = today();
    assert_eq!(
        headers["content-disposition"],
        format!(
            "attachment; filename=\"mtg-ledger-sets-{}-{}.csv\"",
            t - Duration::days(29),
            t
        )
    );
    assert!(headers["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/csv"));
    let rows: Vec<Vec<String>> = csv::Reader::from_reader(&body[..])
        .records()
        .map(|r| r.unwrap().iter().map(str::to_owned).collect())
        .collect();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(text.starts_with("name,code,game,units,net_sales,profit,margin_pct,days_to_sell\r\n"));
    assert_eq!(
        rows.iter().map(|r| r[0].as_str()).collect::<Vec<_>>(),
        ["Dominaria United", "Dominaria Remastered"]
    );
    assert_eq!(rows[0][3..], ["2", "36.00", "16.00", "44.4", "8.0"]);
    // not signed in
    let (status, _, _) = fx.h.get_bytes("/api/reports/sets.csv", false).await;
    assert_ne!(status, StatusCode::OK);
}
