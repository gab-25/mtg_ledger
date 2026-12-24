use std::io::Write;
use std::time::Duration;

use ledger::catalog::job::{Busy, CatalogJob, JobState};
use ledger::catalog::{http, Sources};
use ledger::Db;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SETS: &str = include_str!("fixtures/scryfall/sets.json");
const BULK_INDEX: &str = include_str!("fixtures/scryfall/bulk-data.json");
const CARDS: &str = include_str!("fixtures/scryfall/default_cards.jsonl");
const BLUEPRINTS: &str = include_str!("fixtures/cardtrader/blueprints.json");

fn gzip(text: &str) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(text.as_bytes()).unwrap();
    enc.finish().unwrap()
}

struct Setup {
    server: MockServer,
    updated_at: &'static str,
    bulk: ResponseTemplate,
    cardtrader: ResponseTemplate,
}

impl Setup {
    fn new() -> Setup {
        Setup {
            server: futures_block(MockServer::start()),
            updated_at: "2026-11-26T22:06:24.338+00:00",
            bulk: ResponseTemplate::new(200).set_body_bytes(gzip(CARDS)),
            cardtrader: ResponseTemplate::new(200).set_body_string(BLUEPRINTS),
        }
    }
}

fn futures_block<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(f))
}

async fn mount(s: &Setup) {
    let index = BULK_INDEX
        .replace("__BASE__", &s.server.uri())
        .replace("2026-11-26T22:06:24.338+00:00", s.updated_at);
    for (p, t) in [
        ("/sets", ResponseTemplate::new(200).set_body_string(SETS)),
        (
            "/bulk-data",
            ResponseTemplate::new(200).set_body_string(index),
        ),
        ("/default-cards.jsonl.gz", s.bulk.clone()),
        ("/en-EU/manasearch/1/blueprints.json", s.cardtrader.clone()),
    ] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(t)
            .mount(&s.server)
            .await;
    }
}

fn job(db: &Db, s: &Setup, cache: &std::path::Path) -> CatalogJob {
    let sources = Sources {
        scryfall_api: s.server.uri().parse().unwrap(),
        cardtrader_web: s.server.uri().parse().unwrap(),
    };
    CatalogJob::new(db.clone(), http::client(), sources, cache.to_path_buf())
}

fn printings(db: &Db) -> i64 {
    db.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM printing", [], |r| r.get(0))?))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn job_runs_all_phases_and_imports() {
    let s = Setup::new();
    mount(&s).await;
    let db = Db::open_in_memory().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let job = job(&db, &s, cache.path());
    assert_eq!(job.status().state, JobState::Idle);
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Done, "{status:?}");
    assert!(printings(&db) > 0);
    assert_eq!(status.report.len(), 4, "{:?}", status.report);
    assert!(status.report[0].starts_with("Sets: "));
    assert!(status.report[1].starts_with("Cards: "));
    assert!(status.report[1].contains("downloaded"));
    assert!(status.report[2].starts_with("CardTrader: "));
    assert!(status.report[3].starts_with("Import: "));
    assert!(status.started_at.is_some() && status.finished_at.is_some());
    assert_eq!(status.phase, None);
    let (updated, stored): (String, String) = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT scryfall_updated_at, last_report FROM catalog_state",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(updated, "2026-11-26T22:06:24.338+00:00");
    let stored: Vec<String> = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored, status.report);

    // Same bulk again: served from the cache.
    job.start().unwrap();
    let again = job.wait().await;
    assert_eq!(again.state, JobState::Done);
    assert!(
        again.report[1].contains("unchanged since"),
        "{:?}",
        again.report
    );
    let json = serde_json::to_value(&again).unwrap();
    assert_eq!(json["state"], "done");
}

#[tokio::test(flavor = "multi_thread")]
async fn second_start_while_running_is_busy() {
    let mut s = Setup::new();
    s.bulk = ResponseTemplate::new(200)
        .set_body_bytes(gzip(CARDS))
        .set_delay(Duration::from_millis(500));
    mount(&s).await;
    let db = Db::open_in_memory().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let job = job(&db, &s, cache.path());
    job.start().unwrap();
    assert_eq!(job.status().state, JobState::Running);
    assert_eq!(job.start(), Err(Busy));
    assert_eq!(job.wait().await.state, JobState::Done);
}

#[tokio::test(flavor = "multi_thread")]
async fn cardtrader_failure_is_a_warning_not_a_failure() {
    let mut s = Setup::new();
    s.cardtrader = ResponseTemplate::new(200).set_body_string("<html>Just a moment...</html>");
    mount(&s).await;
    let db = Db::open_in_memory().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let job = job(&db, &s, cache.path());
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Done, "{status:?}");
    assert!(status.report.iter().any(|l| l.starts_with("WARNING:")));
    assert!(printings(&db) > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn scryfall_failure_keeps_previous_catalog() {
    let first = Setup::new();
    mount(&first).await;
    let db = Db::open_in_memory().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let j1 = job(&db, &first, cache.path());
    j1.start().unwrap();
    assert_eq!(j1.wait().await.state, JobState::Done);
    let before = printings(&db);
    assert!(before > 0);

    let mut second = Setup::new();
    second.updated_at = "2026-12-01T00:00:00.000+00:00";
    second.bulk = ResponseTemplate::new(500);
    mount(&second).await;
    let j2 = job(&db, &second, cache.path());
    j2.start().unwrap();
    let status = j2.wait().await;
    assert_eq!(status.state, JobState::Failed);
    assert!(status.error.is_some());
    assert_eq!(printings(&db), before);

    // The next update starts clean.
    let third = Setup::new();
    mount(&third).await;
    let j3 = job(&db, &third, cache.path());
    j3.start().unwrap();
    let status = j3.wait().await;
    assert_eq!(status.state, JobState::Done, "{status:?}");
    assert_eq!(status.error, None);
    assert_eq!(status.report.len(), 4, "{:?}", status.report);
    assert_eq!(printings(&db), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn panic_in_the_job_fails_it_and_allows_a_new_start() {
    let s = Setup::new();
    mount(&s).await;
    let db = Db::open_in_memory().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let job = job(&db, &s, cache.path());
    job.set_progress_hook(|| panic!("boom"));
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Failed);
    assert_eq!(
        status.error.as_deref(),
        Some("internal error: job panicked")
    );
    assert!(status.finished_at.is_some());

    job.set_progress_hook(|| {});
    job.start().unwrap();
    assert_eq!(job.wait().await.state, JobState::Done);
}
