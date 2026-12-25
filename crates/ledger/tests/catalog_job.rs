use std::io::Write;
use std::time::Duration;

use ledger::catalog::job::{Busy, CatalogJob, JobState, Phase, VisionConfig};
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
    /// The cards file with its image URLs pointing at the server.
    cards: String,
    cardtrader: ResponseTemplate,
}

impl Setup {
    fn new() -> Setup {
        Setup {
            server: futures_block(MockServer::start()),
            updated_at: "2026-11-26T22:06:24.338+00:00",
            bulk: ResponseTemplate::new(200).set_body_bytes(gzip(CARDS)),
            cards: String::new(),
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

// ---- images and index ----

const CARD_IMAGE: &[u8] = include_bytes!("fixtures/vision/cards/1.png");

fn vision_job(db: &Db, s: &Setup, cache: &std::path::Path, data: &std::path::Path) -> CatalogJob {
    job(db, s, cache).with_vision(VisionConfig {
        request_interval: Duration::ZERO,
        ..VisionConfig::new(data.to_path_buf())
    })
}

/// A setup whose card images are served by the same server, as PNG whatever the extension.
async fn with_images(delay: Duration) -> Setup {
    let mut s = Setup::new();
    let cards = CARDS.replace("https://img/", &format!("{}/img/", s.server.uri()));
    s.bulk = ResponseTemplate::new(200).set_body_bytes(gzip(&cards));
    s.cards = cards;
    mount(&s).await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex("^/img/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(CARD_IMAGE)
                .set_delay(delay),
        )
        .mount(&s.server)
        .await;
    s
}

async fn image_requests(s: &Setup) -> usize {
    s.server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().starts_with("/img/"))
        .count()
}

fn catalog_cards(db: &Db) -> i64 {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*) FROM printing WHERE kind = 'card' AND in_catalog = 1",
            [],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

/// The cards of the catalog that have an image URL (the others can never be hashed).
fn imaged_cards(db: &Db) -> i64 {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*) FROM printing WHERE kind = 'card' AND in_catalog = 1 AND image_url != ''",
            [],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

fn line<'a>(report: &'a [String], prefix: &str) -> &'a str {
    report
        .iter()
        .find(|l| l.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} line in {report:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn update_downloads_missing_images_then_builds_the_index() {
    let s = with_images(Duration::ZERO).await;
    let db = Db::open_in_memory().unwrap();
    let (cache, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let job = vision_job(&db, &s, cache.path(), data.path());
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Done, "{status:?}");

    let cards = catalog_cards(&db) as usize;
    let fetched = image_requests(&s).await;
    assert!(fetched > 0);
    assert_eq!(
        line(&status.report, "Images: "),
        format!("Images: {fetched} downloaded, 0 already cached, 0 missing")
    );
    let imaged = imaged_cards(&db);
    assert_eq!(imaged as usize, fetched);
    assert_eq!(
        line(&status.report, "Index: "),
        format!(
            "Index: {cards} entries, {imaged} with hash, {} without hash",
            cards - fetched
        )
    );
    // The cards without any image URL are summarized in one line.
    let warnings: Vec<_> = status
        .report
        .iter()
        .filter(|l| l.starts_with("WARNING"))
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("no image URL"));

    let index = ledger::vision::store::load_current(data.path()).expect("the index exists");
    assert_eq!(index.ids.len(), cards);
    assert_eq!(index.has_hash.iter().filter(|h| **h).count() as i64, imaged);
    assert!(data.path().join("vision/hashes-inner.bin").exists());
    assert!(!data.path().join("vision/mtg.bin.part").exists());
    let stored: Vec<String> = serde_json::from_str(
        &db.with(|c| {
            Ok(
                c.query_row("SELECT last_report FROM catalog_state", [], |r| {
                    r.get::<_, String>(0)
                })?,
            )
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored, status.report);

    // Everything is cached now: nothing is requested again.
    job.start().unwrap();
    let again = job.wait().await;
    assert_eq!(again.state, JobState::Done);
    assert_eq!(
        line(&again.report, "Images: "),
        format!("Images: 0 downloaded, {fetched} already cached, 0 missing")
    );
    assert_eq!(image_requests(&s).await, fetched);
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_update_resumes_from_missing_images() {
    let s = with_images(Duration::ZERO).await;
    let db = Db::open_in_memory().unwrap();
    let (cache, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let job = vision_job(&db, &s, cache.path(), data.path());
    job.start().unwrap();
    assert_eq!(job.wait().await.state, JobState::Done);
    let fetched = image_requests(&s).await;

    // As after a crash: some files never arrived, one was left half written under a temporary name, and the
    // index of the previous run is gone.
    let images = data.path().join("images");
    let mut files: Vec<_> = std::fs::read_dir(&images)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let lost = files.len() / 2;
    for f in &files[..lost] {
        std::fs::remove_file(f).unwrap();
    }
    std::fs::write(images.join("deadbeef.jpg.1-1.part"), b"half").unwrap();
    std::fs::remove_file(data.path().join("vision/mtg.bin")).unwrap();

    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Done, "{status:?}");
    assert_eq!(
        line(&status.report, "Images: "),
        format!(
            "Images: {lost} downloaded, {} already cached, 0 missing",
            fetched - lost
        )
    );
    assert_eq!(image_requests(&s).await, fetched + lost);
    assert!(ledger::vision::store::load_current(data.path()).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_image_is_a_warning_not_a_failure() {
    let s = with_images(Duration::ZERO).await;
    Mock::given(method("GET"))
        .and(path("/img/nrm1-normal.jpg"))
        .respond_with(ResponseTemplate::new(404))
        .with_priority(1)
        .mount(&s.server)
        .await;
    let db = Db::open_in_memory().unwrap();
    let (cache, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let job = vision_job(&db, &s, cache.path(), data.path());
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Done, "{status:?}");
    assert!(
        line(&status.report, "Images: ").ends_with(", 1 missing"),
        "{:?}",
        status.report
    );
    let warnings: Vec<_> = status
        .report
        .iter()
        .filter(|l| l.starts_with("WARNING:"))
        .collect();
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(warnings[0].contains("nrm1-normal.jpg"), "{warnings:?}");
    assert!(warnings[1].contains("no downloaded image"), "{warnings:?}");
    assert!(warnings[1].contains("Normal Only"), "{warnings:?}");
    assert!(warnings[2].contains("no image URL"), "{warnings:?}");
    let (cards, imaged) = (catalog_cards(&db), imaged_cards(&db));
    assert_eq!(
        line(&status.report, "Index: "),
        format!(
            "Index: {cards} entries, {} with hash, {} without hash",
            imaged - 1,
            cards - imaged + 1
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn corrupt_and_missing_images_are_told_apart_and_summarized() {
    let s = with_images(Duration::ZERO).await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex("^/img/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(b"not an image".to_vec()),
        )
        .with_priority(1)
        .mount(&s.server)
        .await;
    let db = Db::open_in_memory().unwrap();
    let (cache, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let job = vision_job(&db, &s, cache.path(), data.path());
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Done, "{status:?}");
    let cards = catalog_cards(&db);
    assert!(cards > 5);
    // Counts and a few examples, not a line per card.
    assert!(status.report.len() <= 10, "{:?}", status.report);
    let corrupt = line(&status.report, "WARNING: ");
    assert!(corrupt.contains("cannot be read"), "{corrupt}");
    assert!(
        corrupt.starts_with(&format!("WARNING: {} cards", imaged_cards(&db))),
        "{corrupt}"
    );
    assert!(!status
        .report
        .iter()
        .any(|l| l.contains("no downloaded image")));
}

#[tokio::test(flavor = "multi_thread")]
async fn catalog_is_searchable_before_images_finish() {
    let s = with_images(Duration::from_millis(400)).await;
    let db = Db::open_in_memory().unwrap();
    let (cache, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let job = vision_job(&db, &s, cache.path(), data.path());
    job.start().unwrap();
    let mut waited = 0;
    while job.status().phase != Some(Phase::Images) {
        assert_eq!(job.status().state, JobState::Running, "{:?}", job.status());
        tokio::time::sleep(Duration::from_millis(10)).await;
        waited += 1;
        assert!(waited < 1000, "never reached the images phase");
    }
    assert!(printings(&db) > 0);
    // Search works on the committed catalog while the images download.
    let found: i64 = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM printing WHERE search_text LIKE '%lotus%'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(found, 1);
    assert_eq!(job.status().state, JobState::Running);
    assert!(ledger::vision::store::load_current(data.path()).is_none());
    assert_eq!(job.wait().await.state, JobState::Done);
    assert!(ledger::vision::store::load_current(data.path()).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn images_failure_says_the_catalog_was_imported() {
    let s = with_images(Duration::ZERO).await;
    let db = Db::open_in_memory().unwrap();
    let (cache, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    // A file where the image folder should be: storing an image fails (like a full disk would).
    std::fs::write(data.path().join("images"), b"in the way").unwrap();
    let job = vision_job(&db, &s, cache.path(), data.path());
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Failed, "{status:?}");
    let error = status.error.unwrap();
    assert!(
        error.starts_with("Catalog imported; card images failed: "),
        "{error}"
    );
    assert!(catalog_cards(&db) > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn index_failure_says_the_catalog_was_imported() {
    let s = with_images(Duration::ZERO).await;
    let db = Db::open_in_memory().unwrap();
    let (cache, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(data.path().join("vision"), b"in the way").unwrap();
    let job = vision_job(&db, &s, cache.path(), data.path());
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Failed, "{status:?}");
    let error = status.error.unwrap();
    assert!(
        error.starts_with("Catalog imported; scan index failed: "),
        "{error}"
    );
    assert!(catalog_cards(&db) > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn network_down_during_images_warns_and_still_builds_the_index() {
    let mut s = Setup::new();
    // Image URLs on a port where nothing listens.
    let cards = CARDS.replace("https://img/", "http://127.0.0.1:1/img/");
    s.bulk = ResponseTemplate::new(200).set_body_bytes(gzip(&cards));
    s.cards = cards;
    mount(&s).await;
    let db = Db::open_in_memory().unwrap();
    let (cache, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let job = job(&db, &s, cache.path()).with_vision(VisionConfig {
        request_interval: Duration::ZERO,
        max_network_errors: 2,
        ..VisionConfig::new(data.path().to_path_buf())
    });
    job.start().unwrap();
    let status = job.wait().await;
    assert_eq!(status.state, JobState::Done, "{status:?}");
    assert!(
        status
            .report
            .iter()
            .any(|l| l.starts_with("WARNING:") && l.contains("network did not answer")),
        "{:?}",
        status.report
    );
    line(&status.report, "Index: ");
    assert!(ledger::vision::store::load_current(data.path()).is_some());
}
