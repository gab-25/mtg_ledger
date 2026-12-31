//! The sync jobs: CardTrader through its API on a mock server, one job per market, the failures the user acts on,
//! the API.

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use ledger::cardtrader::client::TOKEN_REJECTED;
use ledger::cardtrader::token::CT_TOKEN_MISSING;
use ledger::sync::job::{CtConfig, SyncJobs, SyncPhase, SyncState};
use ledger::sync::types::MarketCode;
use ledger::Db;
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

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

/// The CardTrader API on a mock server, and a data dir (with the token file when `token`).
struct CardTrader {
    server: MockServer,
    dir: tempfile::TempDir,
}

impl CardTrader {
    async fn new(token: bool) -> CardTrader {
        let dir = tempfile::tempdir().unwrap();
        if token {
            ledger::cardtrader::token::save(dir.path(), "t0k").unwrap();
        }
        CardTrader {
            server: MockServer::start().await,
            dir,
        }
    }

    fn config(&self) -> CtConfig {
        CtConfig {
            api_base: self.server.uri(),
            data_dir: self.dir.path().to_path_buf(),
            job_poll: Some(Duration::from_millis(5)),
        }
    }

    async fn get(&self, p: &str, body: Value) {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&self.server)
            .await;
    }

    /// Who am I, answered after `delay` (a job still running meanwhile).
    async fn info_after(&self, delay: Duration) {
        Mock::given(method("GET"))
            .and(path("/info"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(
                        json!({"id": 3, "name": "App", "shared_secret": "x", "user_id": 603950}),
                    )
                    .set_delay(delay),
            )
            .mount(&self.server)
            .await;
    }

    /// Who am I, one cheaper offer for Ragavan (blueprint 9001), no orders.
    async fn account(&self) {
        self.info_after(Duration::ZERO).await;
        Mock::given(method("GET"))
            .and(path("/marketplace/products"))
            .and(query_param("blueprint_id", "9001"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"9001": [{
                "id": 1, "blueprint_id": 9001, "name_en": "Ragavan, Nimble Pilferer", "quantity": 2,
                "price": {"cents": 450, "currency": "EUR"},
                "properties_hash": {"condition": "Near Mint", "signed": false, "mtg_foil": false,
                                    "mtg_language": "en", "altered": false},
                "user": {"id": 41687, "username": "other"}, "graded": false, "bundle_size": 1,
            }]})))
            .mount(&self.server)
            .await;
        self.get("/orders", json!([])).await;
    }

    /// An empty inventory, then (after the create) product 777 tagged with `listing`.
    async fn creates_the_listing(&self, listing: i64) {
        Mock::given(method("GET"))
            .and(path("/products/export"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&self.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/products/export"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "id": 777, "blueprint_id": 9001, "quantity": 1, "price_cents": 500, "price_currency": "EUR",
                "game_id": 1, "category_id": 1, "user_id": 603950, "name_en": "Ragavan, Nimble Pilferer",
                "properties_hash": {"condition": "Near Mint", "mtg_foil": false, "mtg_language": "en",
                                    "collector_number": "138"},
                "user_data_field": format!("mtgledger:{listing}"), "tag": "",
            }])))
            .with_priority(2)
            .mount(&self.server)
            .await;
        Mock::given(method("POST"))
            .and(path("/products/bulk_create"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"job": "job-1"})))
            .expect(1)
            .mount(&self.server)
            .await;
        self.get(
            "/jobs/job-1",
            json!({"state": "completed", "results": [{"result": "ok", "job_index": 0, "product_id": 777}]}),
        )
        .await;
    }
}

fn ct_jobs(db: &Db, ct: &CardTrader) -> SyncJobs {
    SyncJobs::new(db.clone()).with_cardtrader(ct.config())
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

#[tokio::test]
async fn ct_sync_runs_through_the_api() {
    let (db, listing) = setup();
    // priced an hour ago: the prices phase reads every active listing, fresh or not
    let fresh = chrono::Utc::now() - chrono::Duration::hours(1);
    db.with(|c| {
        c.execute(
            "UPDATE listing SET market_price_cents = 4000, market_price_at = ?2 WHERE id = ?1",
            rusqlite::params![listing, fresh.to_rfc3339()],
        )?;
        Ok(())
    })
    .unwrap();
    let ct = CardTrader::new(true).await;
    ct.account().await;
    ct.creates_the_listing(listing).await;
    let jobs = ct_jobs(&db, &ct);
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
    assert_eq!(summary.handle.as_deref(), Some("603950"));
    assert_eq!(summary.response.unwrap().applied, 1);
    assert_eq!(
        listing_row(&db, listing),
        ("published".into(), "777".into())
    );
    assert_eq!(market_price(&db, listing).0, Some(450));
    let requests = ct.server.received_requests().await.unwrap();
    assert!(requests
        .iter()
        .all(|r| r.headers.get("authorization").unwrap() == "Bearer t0k"));
}

#[tokio::test(start_paused = true)]
async fn ct_sync_without_a_token_needs_the_user() {
    let (db, listing) = setup();
    let ct = CardTrader::new(false).await;
    let jobs = ct_jobs(&db, &ct);
    jobs.start(MarketCode::Ct).unwrap();
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Failed);
    assert!(status.needs_user);
    assert_eq!(status.error.as_deref(), Some(CT_TOKEN_MISSING));
    assert!(CT_TOKEN_MISSING.contains("Settings"));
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
    assert_eq!(reported, ("error".into(), CT_TOKEN_MISSING.into()));
}

#[tokio::test(start_paused = true)]
async fn ct_sync_without_the_cardtrader_config_needs_the_token() {
    let (db, _) = setup();
    let jobs = SyncJobs::new(db.clone());
    jobs.start(MarketCode::Ct).unwrap();
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Failed);
    assert!(status.needs_user);
    assert_eq!(status.error.as_deref(), Some(CT_TOKEN_MISSING));
}

#[tokio::test]
async fn a_rejected_token_mid_sync_stops_with_the_settings_message() {
    let (db, listing) = setup();
    let ct = CardTrader::new(true).await;
    ct.account().await;
    Mock::given(method("GET"))
        .and(path("/products/export"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"error": "unauthorized"})))
        .mount(&ct.server)
        .await;
    let jobs = ct_jobs(&db, &ct);
    jobs.start(MarketCode::Ct).unwrap();
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Failed);
    assert_eq!(status.error.as_deref(), Some(TOKEN_REJECTED));
    assert!(status.needs_user);
    assert_eq!(listing_row(&db, listing).0, "to_publish");
}

#[tokio::test]
async fn second_start_same_market_is_busy() {
    let (db, listing) = setup();
    db.with(|c| Ok(c.execute("DELETE FROM listing WHERE id = ?1", [listing])?))
        .unwrap();
    let ct = CardTrader::new(true).await;
    ct.info_after(Duration::from_millis(300)).await;
    ct.get("/products/export", json!([])).await;
    ct.get("/orders", json!([])).await;
    let jobs = ct_jobs(&db, &ct);
    jobs.start(MarketCode::Ct).unwrap();
    assert!(jobs.start(MarketCode::Ct).is_err());
    assert_eq!(
        jobs.status(MarketCode::Ct).phase,
        Some(SyncPhase::Prices),
        "the first job's status is untouched"
    );
    let status = jobs.wait(MarketCode::Ct).await;
    assert_eq!(status.state, SyncState::Done, "{:?}", status.error);
    // free again once finished
    jobs.start(MarketCode::Ct).unwrap();
    jobs.wait(MarketCode::Ct).await;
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

#[tokio::test]
async fn api_starts_a_market_and_answers_busy_with_the_status() {
    let ct = CardTrader::new(true).await;
    // CardTrader answers slowly: the job is still running at the second request
    ct.info_after(Duration::from_millis(500)).await;
    ct.get("/products/export", json!([])).await;
    ct.get("/orders", json!([])).await;
    let config = ct.config();
    let h =
        common::http::harness_with(|db| SyncJobs::new(db.clone()).with_cardtrader(config)).await;
    h.db.with(|c| {
        c.execute(
            "INSERT INTO collection_item(printing_id, condition, language, foil, quantity, created_at, updated_at) \
             VALUES (?1, 'NM', 'EN', 0, 1, '2026-01-01', '2026-01-01')",
            [RAGAVAN],
        )?;
        c.execute(
            "INSERT INTO listing(item_id, market, status, price_cents, market_listing_id, quantity, pending_delete, updated_at) \
             VALUES (?1, 'ct', 'published', 500, '777', 1, 0, '2026-01-01')",
            [c.last_insert_rowid()],
        )?;
        Ok(())
    })
    .unwrap();
    let (status, _) = h.send("POST", "/api/sync/run/", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = h.send("POST", "/api/sync/run/?market=zz", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Cardmarket is gone: rejected like any unknown market
    let (status, _) = h.send("POST", "/api/sync/run/?market=cm", None).await;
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

    let (status, body) = h.get_raw("/api/sync/run/", true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ct"]["market"], "ct");
    assert_eq!(body["ct"]["state"], "running");
    assert!(body.get("cm").is_none());
}

#[tokio::test]
async fn api_sync_while_a_ship_holds_the_market_says_so() {
    use ledger::domain::Market;
    use ledger::orders::{save_order, OrderFields};

    let ct = CardTrader::new(true).await;
    // the shipment's first call hangs: it holds the market meanwhile
    ct.info_after(Duration::from_secs(5)).await;
    let config = ct.config();
    let h =
        common::http::harness_with(|db| SyncJobs::new(db.clone()).with_cardtrader(config)).await;
    let order =
        h.db.with(|c| {
            let fields = OrderFields {
                code: "o111".into(),
                state: "paid".into(),
                paid_at: Some("2026-01-01T10:00:00.000000+00:00".into()),
                ..Default::default()
            };
            Ok(save_order(c, Market::CardTrader, "111", &fields, &[])?.0)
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
