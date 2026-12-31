//! Marking orders shipped on the markets from the app: a Cardmarket window (fake), CardTrader through its API (a mock
//! server), the lock shared with the sync.

mod common;

use std::sync::Arc;
use std::time::Duration;

use ledger::cardtrader::token::CT_TOKEN_MISSING;
use ledger::domain::Market;
use ledger::orders::ship::{ShipRequest, ShipStartError, ShipState};
use ledger::orders::{save_order, OrderFields};
use ledger::sync::driver::{MarketDriver, TabId};
use ledger::sync::fake::{FakeDriver, FakeOptions};
use ledger::sync::job::{Busy, CtConfig, SyncJobs, SyncState};
use ledger::sync::types::MarketCode;
use ledger::Db;
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn order(db: &Db, market: Market, id: &str, state: &str, tracking: &str) -> i64 {
    db.with(|c| {
        let fields = OrderFields {
            code: format!("o{id}"),
            state: state.into(),
            tracking_code: tracking.into(),
            sent_at: (state == "sent").then(|| "2026-01-02T10:00:00.000000+00:00".to_owned()),
            paid_at: Some("2026-01-01T10:00:00.000000+00:00".into()),
            ..Default::default()
        };
        Ok(save_order(c, market, id, &fields, &[])?.0)
    })
    .unwrap()
}

fn jobs(db: &Db) -> (SyncJobs, FakeDriver) {
    let driver = FakeDriver::new(FakeOptions::default());
    let arc: Arc<dyn MarketDriver + Send + Sync> = Arc::new(driver.clone());
    (SyncJobs::new(db.clone(), arc), driver)
}

/// The CardTrader API on a mock server, and a data dir (with the token file when `token`).
async fn cardtrader(token: bool) -> (MockServer, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    if token {
        ledger::cardtrader::token::save(dir.path(), "t0k").unwrap();
    }
    (MockServer::start().await, dir)
}

fn ct_jobs(db: &Db, server: &MockServer, dir: &tempfile::TempDir) -> (SyncJobs, FakeDriver) {
    let (jobs, driver) = jobs(db);
    let jobs = jobs.with_cardtrader(CtConfig {
        api_base: server.uri(),
        data_dir: dir.path().to_path_buf(),
        job_poll: Some(Duration::from_millis(5)),
    });
    (jobs, driver)
}

/// Who am I, and order `id` shipped with `tracking` (each call expected once).
async fn ships_on_cardtrader(server: &MockServer, id: &str, tracking: &str) {
    Mock::given(method("GET"))
        .and(path("/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"id": 3, "name": "App", "shared_secret": "x", "user_id": 603950}),
        ))
        .mount(server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("/orders/{id}/tracking_code")))
        .and(body_json(json!({"tracking_code": tracking})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("/orders/{id}/ship")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 1, "state": "sent"})))
        .expect(1)
        .mount(server)
        .await;
}

fn req(id: i64, tracking: &str) -> ShipRequest {
    ShipRequest {
        id,
        tracking_code: tracking.into(),
    }
}

/// Both markets logged in; every `markShipped` is answered.
fn logged_in(driver: &FakeDriver) {
    driver.on_call(|_tab: TabId, r: Value| {
        Ok(match r["cmd"].as_str().unwrap_or_default() {
            "whoami" => json!({"username": "ledgershop"}),
            _ => Value::Null,
        })
    });
}

fn order_row(db: &Db, id: i64) -> (String, Option<String>, String) {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT state, sent_at, tracking_code FROM \"order\" WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?)
    })
    .unwrap()
}

fn shipment_tracking(db: &Db, order: i64) -> Option<String> {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT tracking_code FROM shipment WHERE order_id = ?1",
            [order],
            |r| r.get(0),
        )
        .ok())
    })
    .unwrap()
}

fn cmds(driver: &FakeDriver) -> Vec<String> {
    driver
        .requests()
        .iter()
        .map(|r| r["cmd"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test]
async fn ships_orders_of_two_markets() {
    let db = Db::open_in_memory().unwrap();
    let cm = order(&db, Market::Cardmarket, "111", "paid", "");
    let ct = order(&db, Market::CardTrader, "222", "paid", "");
    let (server, dir) = cardtrader(true).await;
    ships_on_cardtrader(&server, "222", "CT-TRACK").await;
    let (jobs, driver) = ct_jobs(&db, &server, &dir);
    logged_in(&driver);
    jobs.ship()
        .start(vec![req(cm, "CM-TRACK"), req(ct, "CT-TRACK")])
        .unwrap();
    let status = jobs.ship().wait().await;
    assert_eq!(status.state, ShipState::Done, "{:?}", status.error);
    assert_eq!(
        (status.done, status.total, status.needs_user),
        (2, 2, false)
    );
    assert!(status.results.iter().all(|r| r.ok && r.error.is_none()));
    // Cardmarket in its window, CardTrader through the API
    let marks: Vec<Value> = driver
        .requests()
        .into_iter()
        .filter(|r| r["cmd"] == "markShipped")
        .collect();
    assert_eq!(marks.len(), 1);
    assert!(marks[0]["orderId"] == "111" && marks[0]["trackingCode"] == "CM-TRACK");
    assert_eq!(order_row(&db, cm).0, "sent");
    assert_eq!(order_row(&db, ct).0, "sent");
    // the one window opened is closed
    let calls = driver.calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("create")).count(), 1);
    assert_eq!(calls.iter().filter(|c| c.starts_with("remove")).count(), 1);
}

#[tokio::test]
async fn ct_ship_marks_the_order_shipped_through_the_api() {
    let db = Db::open_in_memory().unwrap();
    let id = order(&db, Market::CardTrader, "222", "paid", "");
    let (server, dir) = cardtrader(true).await;
    ships_on_cardtrader(&server, "222", "TRACK1").await;
    let (jobs, driver) = ct_jobs(&db, &server, &dir);
    jobs.ship().start(vec![req(id, " TRACK1 ")]).unwrap();
    let status = jobs.ship().wait().await;
    assert_eq!(status.state, ShipState::Done, "{:?}", status.error);
    assert!(status.results[0].ok, "{:?}", status.results);
    assert!(!status.needs_user);
    let (state, sent_at, tracking) = order_row(&db, id);
    assert_eq!((state.as_str(), tracking.as_str()), ("sent", "TRACK1"));
    assert!(sent_at.is_some());
    assert_eq!(shipment_tracking(&db, id).as_deref(), Some("TRACK1"));
    // no window
    assert!(driver.calls().is_empty(), "{:?}", driver.calls());
    let requests = server.received_requests().await.unwrap();
    assert!(requests
        .iter()
        .all(|r| r.headers.get("authorization").unwrap() == "Bearer t0k"));
}

#[tokio::test(start_paused = true)]
async fn ct_ship_without_a_token_needs_the_user() {
    let db = Db::open_in_memory().unwrap();
    let a = order(&db, Market::CardTrader, "221", "paid", "");
    let b = order(&db, Market::CardTrader, "222", "paid", "");
    let (server, dir) = cardtrader(false).await;
    let (jobs, driver) = ct_jobs(&db, &server, &dir);
    jobs.ship().start(vec![req(a, "A"), req(b, "B")]).unwrap();
    let status = jobs.ship().wait().await;
    assert_eq!(status.state, ShipState::Done);
    assert!(status.needs_user);
    assert_eq!(status.results.len(), 2);
    for r in &status.results {
        assert!(!r.ok);
        assert_eq!(r.error.as_deref(), Some(CT_TOKEN_MISSING));
    }
    assert!(CT_TOKEN_MISSING.contains("Settings"));
    assert_eq!(order_row(&db, a).0, "paid");
    assert_eq!(order_row(&db, b).0, "paid");
    assert!(driver.calls().is_empty(), "{:?}", driver.calls());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn one_market_not_logged_in_fails_only_its_orders() {
    let db = Db::open_in_memory().unwrap();
    let cm1 = order(&db, Market::Cardmarket, "111", "paid", "");
    let cm2 = order(&db, Market::Cardmarket, "112", "paid", "");
    let ct = order(&db, Market::CardTrader, "222", "paid", "");
    let (server, dir) = cardtrader(true).await;
    ships_on_cardtrader(&server, "222", "C").await;
    let (jobs, driver) = ct_jobs(&db, &server, &dir);
    // not logged in to Cardmarket
    driver.on_call(|_tab: TabId, r: Value| {
        Ok(match r["cmd"].as_str().unwrap_or_default() {
            "whoami" => json!({"username": null}),
            _ => Value::Null,
        })
    });
    jobs.ship()
        .start(vec![req(cm1, "A"), req(cm2, "B"), req(ct, "C")])
        .unwrap();
    let status = jobs.ship().wait().await;
    assert_eq!(status.state, ShipState::Done);
    assert!(status.needs_user);
    let by = |id: i64| status.results.iter().find(|r| r.id == id).unwrap();
    for id in [cm1, cm2] {
        assert!(!by(id).ok);
        assert!(by(id)
            .error
            .as_deref()
            .unwrap()
            .contains("Not logged in to Cardmarket"));
        assert_eq!(order_row(&db, id).0, "paid");
    }
    assert!(by(ct).ok, "{:?}", by(ct));
    assert_eq!(order_row(&db, ct).0, "sent");
    // the Cardmarket window stays visible for the login
    let calls = driver.calls();
    assert!(calls.contains(&"focus 99".to_owned()), "{calls:?}");
    assert!(!calls.iter().any(|c| c.starts_with("remove")), "{calls:?}");
    // the stop was at the first order: the second one never reached the market
    assert_eq!(
        cmds(&driver).iter().filter(|c| *c == "markShipped").count(),
        0
    );
}

#[tokio::test(start_paused = true)]
async fn ship_while_sync_runs_is_busy() {
    let db = Db::open_in_memory().unwrap();
    let ct = order(&db, Market::CardTrader, "222", "paid", "");
    let cm = order(&db, Market::Cardmarket, "111", "paid", "");
    let (jobs, driver) = jobs(&db);
    logged_in(&driver);
    jobs.start(MarketCode::Ct).unwrap();
    assert!(matches!(
        jobs.ship().start(vec![req(ct, "X")]),
        Err(ShipStartError::Busy)
    ));
    // an order of the other market in the same request: nothing is held, nothing runs
    assert!(matches!(
        jobs.ship().start(vec![req(cm, "Y"), req(ct, "X")]),
        Err(ShipStartError::Busy)
    ));
    assert_eq!(jobs.ship().status().state, ShipState::Idle);
    // the other market is free
    jobs.ship().start(vec![req(cm, "Y")]).unwrap();
    assert_eq!(jobs.ship().wait().await.state, ShipState::Done);
    // the sync ends (without a CardTrader config it fails at once): the market is free again
    assert_ne!(jobs.wait(MarketCode::Ct).await.state, SyncState::Running);
    assert_eq!(order_row(&db, ct).0, "paid");
    // free again once the sync is over
    jobs.ship().start(vec![req(ct, "X")]).unwrap();
    assert_eq!(jobs.ship().wait().await.state, ShipState::Done);
}

#[tokio::test(start_paused = true)]
async fn sync_while_ship_runs_is_busy() {
    let db = Db::open_in_memory().unwrap();
    let ct = order(&db, Market::CardTrader, "222", "paid", "");
    let (jobs, driver) = jobs(&db);
    logged_in(&driver);
    jobs.ship().start(vec![req(ct, "X")]).unwrap();
    assert_eq!(jobs.ship().status().state, ShipState::Running);
    assert_eq!(jobs.start(MarketCode::Ct), Err(Busy));
    // a second ship is busy too
    assert!(matches!(
        jobs.ship().start(vec![req(ct, "X")]),
        Err(ShipStartError::Running)
    ));
    // the other market's sync is free
    jobs.start(MarketCode::Cm).unwrap();
    assert_eq!(jobs.ship().wait().await.state, ShipState::Done);
    jobs.wait(MarketCode::Cm).await;
    jobs.start(MarketCode::Ct).unwrap();
    jobs.wait(MarketCode::Ct).await;
}

#[tokio::test(start_paused = true)]
async fn already_shipped_order_only_updates_tracking() {
    let db = Db::open_in_memory().unwrap();
    let id = order(&db, Market::CardTrader, "222", "sent", "OLD");
    let (jobs, driver) = jobs(&db);
    logged_in(&driver);
    jobs.ship().start(vec![req(id, "NEW")]).unwrap();
    let status = jobs.ship().wait().await;
    assert_eq!(status.state, ShipState::Done);
    assert!(status.results[0].ok);
    // nothing on the market, no window
    assert!(driver.requests().is_empty());
    assert!(driver.calls().is_empty());
    let (state, sent_at, tracking) = order_row(&db, id);
    assert_eq!(state, "sent");
    assert_eq!(sent_at.as_deref(), Some("2026-01-02T10:00:00.000000+00:00"));
    assert_eq!(tracking, "NEW");
    assert_eq!(shipment_tracking(&db, id).as_deref(), Some("NEW"));
}

#[tokio::test(start_paused = true)]
async fn mark_shipped_creates_the_shipment() {
    let db = Db::open_in_memory().unwrap();
    let id = order(&db, Market::CardTrader, "222", "hub_pending", "");
    let before = db
        .with(|c| ledger::orders::ship::mark_shipped(c, Market::CardTrader, "999", "T"))
        .unwrap();
    assert_eq!(before, None, "no such order");
    let found = db
        .with(|c| ledger::orders::ship::mark_shipped(c, Market::CardTrader, "222", "  TRACK1  "))
        .unwrap();
    assert_eq!(found, Some(id));
    let (state, sent_at, tracking) = order_row(&db, id);
    assert_eq!((state.as_str(), tracking.as_str()), ("sent", "TRACK1"));
    assert!(sent_at.is_some());
    assert_eq!(shipment_tracking(&db, id).as_deref(), Some("TRACK1"));
    let log: String = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT message FROM sync_log ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(log, "CardTrader: order #o222 shipped");
}

#[tokio::test]
async fn ship_api_validates_and_reports_unknown_orders() {
    let h = common::http::harness().await;
    for body in [
        json!({}),
        json!({"orders": []}),
        json!({"orders": [{"id": "x"}]}),
    ] {
        let (status, res) = h.send("POST", "/api/orders/ship/", Some(body)).await;
        assert_eq!(status, axum::http::StatusCode::BAD_REQUEST, "{res}");
        assert!(res["orders"].is_array());
    }
    let (status, res) = h
        .send(
            "POST",
            "/api/orders/ship/",
            Some(json!({"orders": [{"id": 4242, "tracking_code": "T"}]})),
        )
        .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED, "{res}");
    assert_eq!(res["total"], 1);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let (status, res) = h.get_raw("/api/orders/ship/", true).await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(res["state"], "done");
    assert_eq!(res["results"][0]["ok"], false);
    assert_eq!(res["results"][0]["error"], "Order not found.");
}

#[tokio::test(start_paused = true)]
async fn order_shipped_after_the_request_is_not_shipped_again() {
    let db = Db::open_in_memory().unwrap();
    let a = order(&db, Market::Cardmarket, "221", "paid", "");
    let b = order(&db, Market::Cardmarket, "222", "paid", "");
    let (jobs, driver) = jobs(&db);
    // while the first order is shipped on the market, the second one gets shipped elsewhere
    let db2 = db.clone();
    let seen = std::sync::atomic::AtomicUsize::new(0);
    driver.on_call(move |_tab: TabId, r: Value| {
        Ok(match r["cmd"].as_str().unwrap_or_default() {
            "whoami" => {
                if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    db2.with(|c| {
                        ledger::orders::ship::mark_shipped(c, Market::Cardmarket, "222", "EARLY")
                    })
                    .unwrap();
                }
                json!({"username": "ledgershop"})
            }
            _ => Value::Null,
        })
    });
    jobs.ship().start(vec![req(a, "A"), req(b, "B")]).unwrap();
    let status = jobs.ship().wait().await;
    assert_eq!((status.done, status.total), (2, 2));
    assert!(status.results.iter().all(|r| r.ok));
    let marks: Vec<Value> = driver
        .requests()
        .into_iter()
        .filter(|r| r["cmd"] == "markShipped")
        .collect();
    assert_eq!(marks.len(), 1, "the second order is not shipped again");
    assert_eq!(marks[0]["orderId"], "221");
    assert_eq!(order_row(&db, b).2, "B", "its tracking is kept");
}

#[tokio::test(start_paused = true)]
async fn order_with_an_unknown_market_fails_with_a_result() {
    let db = Db::open_in_memory().unwrap();
    let id = order(&db, Market::CardTrader, "222", "sent", "");
    db.with(|c| {
        c.execute("PRAGMA ignore_check_constraints = 1", [])?;
        c.execute("UPDATE \"order\" SET market = 'xx' WHERE id = ?1", [id])?;
        Ok(())
    })
    .unwrap();
    let (jobs, _driver) = jobs(&db);
    jobs.ship().start(vec![req(id, "T")]).unwrap();
    let status = jobs.ship().wait().await;
    assert_eq!(status.state, ShipState::Done);
    assert_eq!((status.done, status.total), (1, 1));
    assert!(!status.results[0].ok);
    assert_eq!(status.results[0].error.as_deref(), Some("Unknown market."));
}

#[tokio::test(start_paused = true)]
async fn order_canceled_before_its_turn_fails_and_saves_nothing() {
    let db = Db::open_in_memory().unwrap();
    let first = order(&db, Market::Cardmarket, "221", "paid", "");
    let id = order(&db, Market::Cardmarket, "222", "paid", "");
    let (jobs, driver) = jobs(&db);
    // the second order is canceled after the request was read, while the first one is marked shipped
    let canceler = db.clone();
    driver.on_call(move |_tab: TabId, r: Value| {
        Ok(match r["cmd"].as_str().unwrap_or_default() {
            "markShipped" => {
                canceler
                    .with(|c| {
                        c.execute(
                            "UPDATE \"order\" SET state = 'canceled' WHERE id = ?1",
                            [id],
                        )?;
                        Ok(())
                    })
                    .unwrap();
                Value::Null
            }
            "whoami" => json!({"username": "ledgershop"}),
            _ => Value::Null,
        })
    });
    jobs.ship()
        .start(vec![req(first, "EARLY"), req(id, "LATE")])
        .unwrap();
    let status = jobs.ship().wait().await;
    assert_eq!(status.state, ShipState::Done);
    assert!(status.results.iter().any(|r| r.id == first && r.ok));
    let result = status.results.iter().find(|r| r.id == id).unwrap();
    assert!(!result.ok, "{:?} {:?}", status, cmds(&driver));
    assert!(
        result
            .error
            .as_deref()
            .unwrap()
            .starts_with("This order cannot be shipped (it is "),
        "{:?}",
        result.error
    );
    assert_eq!(
        cmds(&driver).iter().filter(|c| *c == "markShipped").count(),
        1
    );
    assert_eq!(order_row(&db, id), ("canceled".into(), None, "".into()));
    assert_eq!(shipment_tracking(&db, id), None);
    let shipped_lines: i64 = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM sync_log WHERE message LIKE '%#o222 shipped%'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(shipped_lines, 0);
}
