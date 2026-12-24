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
        sync_jobs: ledger::sync::fake::idle_jobs(db.clone()),
        launch,
        images: ImageCache::new(
            dir.path().join("images"),
            http::client_with(std::time::Duration::from_secs(2)),
        ),
        media_dir: dir.path().join("media"),
        ui_dir: None,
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
