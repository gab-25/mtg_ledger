//! The sync jobs: a run through the fake windows, one job per market, the failures the user acts on, the API.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use ledger::error::Error;
use ledger::sync::cardtrader::NOT_LOGGED_IN;
use ledger::sync::driver::{MarketDriver, TabId};
use ledger::sync::fake::{FakeDriver, FakeOptions};
use ledger::sync::job::{SyncJobs, SyncPhase, SyncState};
use ledger::sync::price_guide::{PriceGuide, PriceGuideSource};
use ledger::sync::session::challenged_message;
use ledger::sync::types::MarketCode;
use ledger::Db;
use ledger::Result;
use serde_json::{json, Value};

const RAGAVAN: &str = "mtg:mh2:138";

/// A database with one priced `to_publish` CardTrader listing of Ragavan (its blueprint known); returns its id.
fn setup() -> (Db, i64) {
    let db = Db::open_in_memory().unwrap();
    common::seed(&db);
    let id = db
        .with(|c| {
            c.execute(
                "INSERT INTO collection_item(printing_id, condition, language, foil, quantity, created_at, updated_at) \
                 VALUES (?1, 'NM', 'EN', 0, 1, '2026-01-01', '2026-01-01')",
                [RAGAVAN],
            )?;
            let item = c.last_insert_rowid();
            c.execute(
                "INSERT INTO market_link(printing_id, cm_product_id, ct_blueprint_id) VALUES (?1, NULL, 9001)",
                [RAGAVAN],
            )?;
            c.execute(
                "INSERT INTO listing(item_id, market, status, price_cents, market_listing_id, quantity, pending_delete, updated_at) \
                 VALUES (?1, 'ct', 'to_publish', 500, '', 1, 0, '2026-01-01')",
                [item],
            )?;
            Ok(c.last_insert_rowid())
        })
        .unwrap();
    (db, id)
}

fn jobs(db: &Db, opts: FakeOptions) -> (SyncJobs, FakeDriver) {
    let driver = FakeDriver::new(opts);
    let arc: Arc<dyn MarketDriver + Send + Sync> = Arc::new(driver.clone());
    (SyncJobs::new(db.clone(), arc), driver)
}

/// A CardTrader whose inventory shows the listing as product 777 after the import.
fn logged_in_cardtrader(driver: &FakeDriver, listing: i64) {
    let reads = Arc::new(AtomicUsize::new(0));
    driver.on_call(move |_tab: TabId, req: Value| {
        Ok(match req["cmd"].as_str().unwrap_or_default() {
            "whoami" => json!({"username": "ledgershop"}),
            "readInventory" => {
                if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                    json!([])
                } else {
                    json!([{
                        "market_listing_id": "777", "ct_blueprint_id": 9001, "name": "Ragavan, Nimble Pilferer",
                        "set_code": "MH2", "collector_number": "138", "condition": "NM", "language": "EN",
                        "foil": false, "quantity": 1, "price": "5.00", "tag": format!("mtgledger:{listing}"),
                    }])
                }
            }
            "importProducts" => json!({"message": "1 rows, 0 with errors", "errors": 0}),
            "listOrders" => json!([]),
            "readProducts" => json!({}),
            _ => Value::Null,
        })
    });
}

fn listing_row(db: &Db, id: i64) -> (String, String) {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT status, market_listing_id FROM listing WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    })
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn run_applies_the_plan_and_reports() {
    let (db, listing) = setup();
    let (jobs, driver) = jobs(&db, FakeOptions::default());
    logged_in_cardtrader(&driver, listing);
    jobs.start(MarketCode::Ct).unwrap();
    assert_eq!(jobs.status(MarketCode::Ct).state, SyncState::Running);
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Done, "{:?}", status.error);
    assert_eq!((status.phase, status.needs_user), (None, false));
    assert!(status.finished_at.is_some());
    let summary = status.summary.unwrap();
    assert!(summary.ok);
    assert_eq!(
        (summary.changes, summary.published, summary.failed),
        (1, 1, 0)
    );
    assert_eq!(summary.handle.as_deref(), Some("ledgershop"));
    assert_eq!(summary.response.unwrap().applied, 1);
    assert_eq!(
        listing_row(&db, listing),
        ("published".into(), "777".into())
    );
    // the window is closed after a good run
    assert_eq!(driver.calls().last().unwrap(), "remove 99");
}

#[tokio::test(start_paused = true)]
async fn second_start_same_market_is_busy() {
    let (db, listing) = setup();
    let (jobs, driver) = jobs(
        &db,
        FakeOptions {
            load_polls: 4,
            ..Default::default()
        },
    );
    logged_in_cardtrader(&driver, listing);
    jobs.start(MarketCode::Ct).unwrap();
    assert!(jobs.start(MarketCode::Ct).is_err());
    assert_eq!(
        jobs.status(MarketCode::Ct).phase,
        Some(SyncPhase::Prices),
        "the first job's status is untouched"
    );
    assert_eq!(jobs.wait(MarketCode::Ct).await.state, SyncState::Done);
    // free again once finished
    jobs.start(MarketCode::Ct).unwrap();
    jobs.wait(MarketCode::Ct).await;
}

#[tokio::test(start_paused = true)]
async fn markets_run_concurrently() {
    let (db, listing) = setup();
    let (jobs, driver) = jobs(
        &db,
        FakeOptions {
            load_polls: 4,
            ..Default::default()
        },
    );
    logged_in_cardtrader(&driver, listing);
    jobs.start(MarketCode::Ct).unwrap();
    jobs.start(MarketCode::Cm).unwrap();
    assert_eq!(jobs.status(MarketCode::Ct).state, SyncState::Running);
    assert_eq!(jobs.status(MarketCode::Cm).state, SyncState::Running);
    let (ct, cm) = (
        jobs.wait(MarketCode::Ct).await,
        jobs.wait(MarketCode::Cm).await,
    );
    assert_eq!((ct.market, cm.market), (MarketCode::Ct, MarketCode::Cm));
    assert_eq!(ct.state, SyncState::Done, "{:?}", ct.error);
    assert_ne!(cm.state, SyncState::Running);
    let injected: Vec<MarketCode> = driver.injects().into_iter().map(|(_, m)| m).collect();
    assert!(injected.contains(&MarketCode::Ct) && injected.contains(&MarketCode::Cm));
}

#[tokio::test(start_paused = true)]
async fn not_logged_in_fails_with_the_extension_message_and_needs_user() {
    let (db, listing) = setup();
    let (jobs, driver) = jobs(&db, FakeOptions::default());
    driver.on_call(|_, _| Ok(json!({})));
    jobs.start(MarketCode::Ct).unwrap();
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Failed);
    assert_eq!(status.error.as_deref(), Some(NOT_LOGGED_IN));
    assert!(status.needs_user);
    // the window stays in front for the login, nothing is marked published
    assert_eq!(driver.calls().last().unwrap(), "focus 99");
    assert!(!driver.calls().iter().any(|c| c.starts_with("remove")));
    assert_eq!(listing_row(&db, listing).0, "to_publish");
    let reported = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT status, last_error FROM market_connection WHERE market = 'ct'",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(reported, ("error".into(), NOT_LOGGED_IN.into()));

    // after the login, Sync again starts over
    logged_in_cardtrader(&driver, listing);
    jobs.start(MarketCode::Ct).unwrap();
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Done, "{:?}", status.error);
    assert!(!status.needs_user && status.error.is_none());
    assert_eq!(
        listing_row(&db, listing),
        ("published".into(), "777".into())
    );
}

/// A Cardmarket run whose bulk listing was answered (the create is confirmed) and whose next request, the stock
/// read afterwards, is challenged twice: the confirmed create is reported, the run fails for the user.
#[tokio::test(start_paused = true)]
async fn a_challenge_after_a_confirmed_create_keeps_the_listing_published() {
    let (db, listing) = setup();
    db.with(|c| {
        c.execute("UPDATE listing SET market = 'cm' WHERE id = ?1", [listing])?;
        c.execute(
            "UPDATE market_link SET cm_product_id = 576041, ct_blueprint_id = NULL",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let (jobs, driver) = jobs(&db, FakeOptions::default());
    let reads = Arc::new(AtomicUsize::new(0));
    driver.on_call(move |_tab: TabId, req: Value| {
        Ok(match req["cmd"].as_str().unwrap_or_default() {
            "whoami" => json!({"username": "ledgershop"}),
            "readStock" => {
                // the first read (before) is fine; the one afterwards is challenged, and again after the reload
                if reads.fetch_add(1, Ordering::SeqCst) > 0 {
                    return Err(Error::Source(challenged_message("Cardmarket")));
                }
                json!([])
            }
            "bulkList" => {
                let r = &req["rows"][0];
                json!({"ok": true, "message": "on sale", "rows": [{
                    "market_listing_id": "888", "cm_product_id": r["productId"], "name": "Ragavan",
                    "quantity": r["quantity"], "price": "5.00", "condition": r["condition"],
                    "language": r["language"], "foil": r["foil"],
                }]})
            }
            _ => Value::Null,
        })
    });
    jobs.start(MarketCode::Cm).unwrap();
    let status = jobs.wait(MarketCode::Cm).await;
    assert_eq!(status.state, SyncState::Failed, "{:?}", status.error);
    assert!(status.needs_user, "{:?}", status.error);
    assert_eq!(
        listing_row(&db, listing),
        ("published".into(), "888".into())
    );
}

// ---- Cardmarket's price guide -------------------------------------------------------------------------------------

/// A price guide that is always the same (or always fails).
struct FixedGuide(std::result::Result<&'static str, &'static str>);

#[async_trait::async_trait]
impl PriceGuideSource for FixedGuide {
    async fn load(&self) -> Result<PriceGuide> {
        match self.0 {
            Ok(json) => PriceGuide::parse(json.as_bytes()),
            Err(e) => Err(Error::Source(e.into())),
        }
    }
}

const RAGAVAN_GUIDE: &str = r#"{"version":1,"createdAt":"x","priceGuides":[{"idProduct":576041,"trend":61.3,"trend-foil":90}]}"#;

/// The setup's listing moved to Cardmarket (product 576041) and published, with an old market price; returns its id.
fn cardmarket_listing(db: &Db, listing: i64) {
    db.with(|c| {
        c.execute(
            "UPDATE listing SET market = 'cm', status = 'published', market_listing_id = '888', \
             market_price_cents = 4000, market_offers = 7, market_price_at = '2026-01-01T00:00:00+00:00' WHERE id = ?1",
            [listing],
        )?;
        c.execute(
            "UPDATE market_link SET cm_product_id = 576041, ct_blueprint_id = NULL",
            [],
        )?;
        Ok(())
    })
    .unwrap();
}

/// A logged-in Cardmarket with an empty stock; returns the commands the agent received.
fn quiet_cardmarket(driver: &FakeDriver) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    driver.on_call(move |_tab: TabId, req: Value| {
        let cmd = req["cmd"].as_str().unwrap_or_default().to_owned();
        log.lock().unwrap().push(cmd.clone());
        Ok(match cmd.as_str() {
            "whoami" => json!({"username": "ledgershop"}),
            "readStock" | "listOrders" => json!([]),
            _ => Value::Null,
        })
    });
    seen
}

fn market_price(db: &Db, listing: i64) -> (Option<i64>, Option<i64>) {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT market_price_cents, market_offers FROM listing WHERE id = ?1",
            [listing],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    })
    .unwrap()
}

fn warnings(db: &Db) -> Vec<String> {
    db.with(|c| {
        let mut stmt =
            c.prepare("SELECT message FROM sync_log WHERE level = 'warn' ORDER BY id")?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(rows)
    })
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn cm_sync_prices_listings_from_the_price_guide() {
    let (db, listing) = setup();
    cardmarket_listing(&db, listing);
    let (jobs, driver) = jobs(&db, FakeOptions::default());
    let jobs = jobs.with_price_guide(Arc::new(FixedGuide(Ok(RAGAVAN_GUIDE))));
    let seen = quiet_cardmarket(&driver);
    jobs.start(MarketCode::Cm).unwrap();
    let status = jobs.wait(MarketCode::Cm).await;
    assert_eq!(status.state, SyncState::Done, "{:?}", status.error);
    assert_eq!(market_price(&db, listing), (Some(6130), None));
    let seen = seen.lock().unwrap().clone();
    assert!(!seen.contains(&"readOffers".to_owned()), "{seen:?}");
}

#[tokio::test(start_paused = true)]
async fn a_failed_price_guide_logs_a_warning_and_the_sync_goes_on() {
    let (db, listing) = setup();
    cardmarket_listing(&db, listing);
    let (jobs, driver) = jobs(&db, FakeOptions::default());
    let jobs = jobs.with_price_guide(Arc::new(FixedGuide(Err("HTTP 503"))));
    quiet_cardmarket(&driver);
    jobs.start(MarketCode::Cm).unwrap();
    let status = jobs.wait(MarketCode::Cm).await;
    assert_eq!(status.state, SyncState::Done, "{:?}", status.error);
    assert_eq!(market_price(&db, listing), (Some(4000), Some(7)));
    let warned = warnings(&db);
    assert!(
        warned
            .iter()
            .any(|m| m.contains("price guide") && m.contains("HTTP 503")),
        "{warned:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn without_a_price_guide_the_cm_prices_phase_is_skipped() {
    let (db, listing) = setup();
    cardmarket_listing(&db, listing);
    let (jobs, driver) = jobs(&db, FakeOptions::default());
    quiet_cardmarket(&driver);
    jobs.start(MarketCode::Cm).unwrap();
    let status = jobs.wait(MarketCode::Cm).await;
    assert_eq!(status.state, SyncState::Done, "{:?}", status.error);
    assert_eq!(market_price(&db, listing), (Some(4000), Some(7)));
}

#[tokio::test(start_paused = true)]
async fn window_closed_mid_run_fails_and_allows_restart() {
    let (db, listing) = setup();
    let (jobs, driver) = jobs(
        &db,
        FakeOptions {
            closed_after: Some(0),
            ..Default::default()
        },
    );
    logged_in_cardtrader(&driver, listing);
    jobs.start(MarketCode::Ct).unwrap();
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Failed);
    assert_eq!(
        status.error.as_deref(),
        Some("The CardTrader tab just opened was closed: sync again.")
    );
    assert!(!status.needs_user);
    assert_eq!(listing_row(&db, listing).0, "to_publish");
    assert!(jobs.start(MarketCode::Ct).is_ok());
    jobs.wait(MarketCode::Ct).await;
}

#[tokio::test(start_paused = true)]
async fn panic_fails_the_job() {
    let (db, _) = setup();
    let (jobs, driver) = jobs(&db, FakeOptions::default());
    driver.on_call(|_, _| panic!("boom"));
    jobs.start(MarketCode::Ct).unwrap();
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Failed);
    assert_eq!(
        status.error.as_deref(),
        Some("internal error: job panicked")
    );
    assert!(status.phase.is_none() && status.finished_at.is_some());
}

#[tokio::test]
async fn api_starts_a_market_and_answers_busy_with_the_status() {
    let h = common::http::harness().await;
    let (status, _) = h.send("POST", "/api/sync/run/", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = h.send("POST", "/api/sync/run/?market=zz", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = h.send("POST", "/api/sync/run/?market=ct", None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(
        (body["market"].as_str(), body["state"].as_str()),
        (Some("ct"), Some("running"))
    );
    let (status, body) = h.send("POST", "/api/sync/run/?market=ct", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "busy");
    assert_eq!(body["status"]["state"], "running");
    assert!(body["detail"].as_str().unwrap().contains("already running"));

    // the other market is free
    let (status, _) = h.send("POST", "/api/sync/run/?market=cm", None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, body) = h.get_raw("/api/sync/run/", true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["cm"]["market"], "cm");
    assert_eq!(body["ct"]["state"], "running");
}

#[tokio::test]
async fn api_sync_while_a_ship_holds_the_market_says_so() {
    use ledger::domain::Market;
    use ledger::orders::{save_order, OrderFields};

    let driver = FakeDriver::new(FakeOptions {
        load_polls: 1_000_000,
        ..FakeOptions::default()
    });
    let arc: Arc<dyn MarketDriver + Send + Sync> = Arc::new(driver);
    let h = common::http::harness_with(|db| SyncJobs::new(db.clone(), arc)).await;
    let order =
        h.db.with(|c| {
            let fields = OrderFields {
                code: "o222".into(),
                state: "paid".into(),
                paid_at: Some("2026-01-01T10:00:00.000000+00:00".into()),
                ..Default::default()
            };
            Ok(save_order(c, Market::CardTrader, "222", &fields, &[])?.0)
        })
        .unwrap();
    let (status, _) = h
        .send(
            "POST",
            "/api/orders/ship/",
            Some(json!({"orders": [{"id": order, "tracking_code": "X"}]})),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let (status, body) = h.send("POST", "/api/sync/run/?market=ct", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "busy");
    assert_ne!(body["status"]["state"], "running");
    assert_eq!(
        body["detail"],
        "A shipment is running for this market: try again when it ends."
    );
}
