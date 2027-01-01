mod common;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use ledger::api::{router, AppState, LaunchTicket};
use ledger::catalog::job::CatalogJob;
use ledger::catalog::{http, Sources};
use ledger::images::ImageCache;
use ledger::Db;
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 0, 255, 128];

struct Harness {
    app: Router,
    cookie: String,
    db: Db,
    dir: tempfile::TempDir,
}

async fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    common::seed(&db);
    let job = CatalogJob::new(
        db.clone(),
        http::client(),
        Sources::default(),
        dir.path().join("cache"),
    );
    let (launch, ticket) = LaunchTicket::new();
    let app = router(AppState {
        db: db.clone(),
        catalog_job: job,
        sync_jobs: ledger::sync::job::SyncJobs::new(db.clone()),
        launch,
        images: ImageCache::new(
            dir.path().join("images"),
            http::client_with(std::time::Duration::from_secs(2)),
        ),
        media_dir: dir.path().join("media"),
        data_dir: dir.path().to_path_buf(),
        ui_dir: None,
        ct_api_base: ledger::cardtrader::client::API_BASE.to_string(),
    });
    let res = app
        .clone()
        .oneshot(
            Request::get(format!("/launch?ticket={ticket}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned())
        .collect::<Vec<_>>()
        .join("; ");
    Harness {
        app,
        cookie,
        db,
        dir,
    }
}

impl Harness {
    fn set_url(&self, id: &str, url: &str) {
        self.db
            .with(|c| {
                c.execute(
                    "UPDATE printing SET image_url = ?2, image_large_url = ?2 WHERE id = ?1",
                    [id, url],
                )
                .unwrap();
                Ok(())
            })
            .unwrap();
    }

    async fn get(&self, uri: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let res = self
            .app
            .clone()
            .oneshot(
                Request::get(uri)
                    .header(header::COOKIE, &self.cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
        (status, headers, body)
    }

    fn cached_files(&self) -> usize {
        std::fs::read_dir(self.dir.path().join("images"))
            .map(|d| d.count())
            .unwrap_or(0)
    }
}

#[tokio::test]
async fn first_request_downloads_then_serves_from_disk() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/cards/x.jpg"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(JPEG)
                .insert_header("content-type", "image/jpeg"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let h = harness().await;
    h.set_url("mtg:dmu:107", &format!("{}/cards/x.jpg", server.uri()));

    for _ in 0..2 {
        let (status, headers, body) = h.get("/api/images/mtg:dmu:107/normal").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(headers[header::CACHE_CONTROL], "private, max-age=86400");
        assert_eq!(body, JPEG);
    }
    assert_eq!(h.cached_files(), 1);
    let (status, _, body) = h.get("/api/images/mtg:dmu:107/large").await;
    assert_eq!((status, body.as_slice()), (StatusCode::OK, JPEG));
}

#[tokio::test]
async fn png_urls_are_served_as_png() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(vec![0x89, b'P', b'N', b'G'])
                .insert_header("content-type", "image/png"),
        )
        .mount(&server)
        .await;
    let h = harness().await;
    h.set_url("mtg:dmu:107", &format!("{}/a/b.png?123", server.uri()));
    let (status, headers, _) = h.get("/api/images/mtg:dmu:107/normal").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
}

#[tokio::test]
async fn upstream_404_is_not_found_and_not_cached() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let h = harness().await;
    h.set_url("mtg:dmu:107", &format!("{}/gone.jpg", server.uri()));
    let (status, _, body) = h.get("/api/images/mtg:dmu:107/normal").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(String::from_utf8(body).unwrap().contains("not_found"));
    assert_eq!(h.cached_files(), 0);
}

#[tokio::test]
async fn offline_is_not_found() {
    let h = harness().await;
    h.set_url("mtg:dmu:107", "http://127.0.0.1:9/x.jpg");
    let (status, _, _) = h.get("/api/images/mtg:dmu:107/normal").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(h.cached_files(), 0);
}

#[tokio::test]
async fn unknown_printing_is_not_found() {
    let h = harness().await;
    for uri in [
        "/api/images/mtg:zzz:1/normal",
        "/api/images/mtg:dmu:107/huge",
        // sealed products carry no image
        "/api/images/mtg:dmu:/normal",
    ] {
        let (status, _, _) = h.get(uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn non_http_urls_are_never_fetched() {
    let h = harness().await;
    h.set_url("mtg:dmu:107", "file:///etc/passwd");
    let (status, _, _) = h.get("/api/images/mtg:dmu:107/normal").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ids_with_non_ascii_characters_are_decoded() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(JPEG)
                .insert_header("content-type", "image/jpeg"),
        )
        .mount(&server)
        .await;
    let h = harness().await;
    h.db.with(|c| {
        common::expansion(c, "star", "Star Set", None);
        common::printing(c, "star", "12★", "Starred", "card", "");
        Ok(())
    })
    .unwrap();
    h.set_url("mtg:star:12★", &format!("{}/s.jpg", server.uri()));
    let (status, _, body) = h.get("/api/images/mtg:star:12%E2%98%85/normal").await;
    assert_eq!((status, body.as_slice()), (StatusCode::OK, JPEG));
}

#[tokio::test]
async fn ids_with_hash_and_star_round_trip_through_the_url_the_api_builds() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(JPEG)
                .insert_header("content-type", "image/jpeg"),
        )
        .mount(&server)
        .await;
    let h = harness().await;
    h.db.with(|c| {
        common::expansion(c, "star", "Star Set", None);
        common::printing(c, "star", "12#★", "Starred", "card", "");
        Ok(())
    })
    .unwrap();
    h.set_url("mtg:star:12#★", &format!("{}/s.jpg", server.uri()));
    let (status, _, body) = h.get("/api/images/mtg:star:12%23%E2%98%85/normal").await;
    assert_eq!((status, body.as_slice()), (StatusCode::OK, JPEG));
}

#[tokio::test]
async fn images_need_the_session() {
    let h = harness().await;
    let res = h
        .app
        .clone()
        .oneshot(
            Request::get("/api/images/mtg:dmu:107/normal")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn non_image_content_type_is_not_cached() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes("<html>captive portal</html>")
                .insert_header("content-type", "text/html"),
        )
        .mount(&server)
        .await;
    let h = harness().await;
    h.set_url("mtg:dmu:107", &format!("{}/x.jpg", server.uri()));
    let (status, _, _) = h.get("/api/images/mtg:dmu:107/normal").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(h.cached_files(), 0);
}

#[tokio::test]
async fn concurrent_downloads_of_one_url_leave_intact_bytes() {
    let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(body.clone())
                .insert_header("content-type", "image/jpeg"),
        )
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let cache = ImageCache::new(dir.path().join("images"), http::client());
    let url = format!("{}/big.jpg", server.uri());
    let tasks: Vec<_> = (0..12)
        .map(|_| {
            let (cache, url) = (cache.clone(), url.clone());
            tokio::spawn(async move { cache.get(&url).await.unwrap().unwrap().0 })
        })
        .collect();
    for t in tasks {
        assert_eq!(t.await.unwrap().as_ref(), body.as_slice());
    }
    let (again, _) = cache.get(&url).await.unwrap().unwrap();
    assert_eq!(again.as_ref(), body.as_slice());
    let files: Vec<_> = std::fs::read_dir(dir.path().join("images"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(!files[0].ends_with(".part"));
}

// ---- bulk download ----

use ledger::images::{ImageTarget, Pacer, BULK_INTERVAL};
use std::time::{Duration, Instant};

fn targets(server: &MockServer, n: usize) -> Vec<ImageTarget> {
    (0..n)
        .map(|i| ImageTarget {
            url: format!("{}/n/{i}.jpg", server.uri()),
            fallback: Some(format!("{}/l/{i}.jpg", server.uri())),
        })
        .collect()
}

async fn serve_images(server: &MockServer) {
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(JPEG),
        )
        .mount(server)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn download_rate_is_limited() {
    // 4 tasks wait at once: the slots are still 100 ms apart, so no 10 consecutive ones fit in under a second.
    assert_eq!(BULK_INTERVAL, Duration::from_millis(100));
    let pacer = std::sync::Arc::new(Pacer::new(BULK_INTERVAL));
    let start = Instant::now();
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let pacer = pacer.clone();
        tasks.push(tokio::spawn(async move {
            let mut at = Vec::new();
            for _ in 0..4 {
                pacer.wait().await;
                at.push(start.elapsed());
            }
            at
        }));
    }
    let mut at: Vec<Duration> = Vec::new();
    for t in tasks {
        at.extend(t.await.unwrap());
    }
    at.sort();
    assert_eq!(at.len(), 16);
    for w in at.windows(11) {
        assert!(
            w[10] - w[0] >= Duration::from_millis(950),
            "11 requests within {:?}",
            w[10] - w[0]
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn bulk_download_goes_through_the_pacer() {
    let server = MockServer::start().await;
    serve_images(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let cache = ImageCache::new(dir.path().to_path_buf(), http::client());
    let start = Instant::now();
    let report = cache
        .download_missing(targets(&server, 12), BULK_INTERVAL, |_, _| {})
        .await
        .unwrap();
    // 12 requests at 10 per second take at least 1.1 s whatever the parallelism.
    assert!(
        start.elapsed() >= Duration::from_millis(1050),
        "{:?}",
        start.elapsed()
    );
    assert_eq!((report.downloaded, report.already_cached), (12, 0));
    assert!(report.missing.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn bulk_download_skips_what_is_on_disk_and_reports_missing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/n/3.jpg"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/l/3.jpg"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/n/4.jpg"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    serve_images(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let cache = ImageCache::new(dir.path().to_path_buf(), http::client());
    let files = ledger::images::ImageCacheDir::new(dir.path().to_path_buf());
    let all = targets(&server, 6);
    // 0 is cached under its own name, 1 only as its fallback: neither is requested.
    for url in [&all[0].url, all[1].fallback.as_ref().unwrap()] {
        std::fs::write(files.path_of(url), JPEG).unwrap();
    }
    // A half written download never has the final name.
    std::fs::write(dir.path().join("x.jpg.1-1.part"), b"half").unwrap();

    let ticks = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = ticks.clone();
    let report = cache
        .download_missing(all.clone(), Duration::ZERO, move |d, t| {
            seen.lock().unwrap().push((d, t))
        })
        .await
        .unwrap();
    assert_eq!(report.already_cached, 2);
    assert_eq!(report.downloaded, 3); // 2, 4 (through its fallback), 5
    assert_eq!(report.missing, vec![all[3].url.clone()]);
    assert!(files.path_of(&all[4].fallback.clone().unwrap()).exists());
    assert!(!files.path_of(&all[3].url).exists());
    assert!(!files.path_of(&all[3].fallback.clone().unwrap()).exists());
    {
        let ticks = ticks.lock().unwrap();
        assert_eq!(ticks.len(), 6);
        assert!(ticks.iter().all(|(_, t)| *t == 6));
        assert_eq!(ticks.iter().map(|(d, _)| *d).max(), Some(6));
    }
    let requested: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_owned())
        .collect();
    assert!(!requested
        .iter()
        .any(|p| p == "/n/0.jpg" || p == "/n/1.jpg" || p == "/l/1.jpg"));
}

#[tokio::test(flavor = "multi_thread")]
async fn throttled_download_waits_retry_after_and_tries_the_url_again() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    serve_images(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let cache = ImageCache::new(dir.path().to_path_buf(), http::client());
    let started = Instant::now();
    let report = cache
        .download_missing(targets(&server, 1), Duration::ZERO, |_, _| {})
        .await
        .unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(950),
        "did not wait"
    );
    assert_eq!((report.downloaded, report.missing.len()), (1, 0));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_503_pauses_every_worker_not_just_the_one_that_got_it() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    serve_images(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let cache = ImageCache::new(dir.path().to_path_buf(), http::client());
    let started = Instant::now();
    let report = cache
        .download_missing(targets(&server, 8), Duration::ZERO, |_, _| {})
        .await
        .unwrap();
    assert!(started.elapsed() >= Duration::from_millis(950));
    assert_eq!((report.downloaded, report.missing.len()), (8, 0));
    // everything after the 503 was sent once the pause was over
    let times = server.received_requests().await.unwrap().len();
    assert_eq!(times, 9);
}

#[tokio::test(flavor = "multi_thread")]
async fn too_many_consecutive_network_errors_abort_the_download() {
    // Nothing listens there: every request fails without a response.
    let dead: Vec<ImageTarget> = (0..200)
        .map(|i| ImageTarget {
            url: format!("http://127.0.0.1:1/n/{i}.jpg"),
            fallback: None,
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let cache = ImageCache::new(dir.path().to_path_buf(), http::client());
    let ticks = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let seen = ticks.clone();
    let report = cache
        .download_missing(dead, Duration::ZERO, move |_, _| {
            seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        })
        .await
        .unwrap();
    assert!(report.aborted);
    assert!(
        report.missing.len() < 40,
        "{} marked missing",
        report.missing.len()
    );
    assert!(ticks.load(std::sync::atomic::Ordering::Relaxed) < 40);
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_of_any_kind_reset_the_network_error_count() {
    // 404s are "missing", not network trouble: a long run of them never aborts.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let cache = ImageCache::new(dir.path().to_path_buf(), http::client());
    let report = cache
        .download_missing(targets(&server, 60), Duration::ZERO, |_, _| {})
        .await
        .unwrap();
    assert!(!report.aborted);
    assert_eq!(report.missing.len(), 60);
}
