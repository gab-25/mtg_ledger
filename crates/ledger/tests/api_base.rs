use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use ledger::api::{router, AppState, LaunchTicket};
use ledger::catalog::job::CatalogJob;
use ledger::catalog::{http, Sources};
use ledger::Db;
use serde_json::Value;
use tower::ServiceExt;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const INDEX_HTML: &str = include_str!("fixtures/ui/index.html");

struct Harness {
    app: Router,
    db: Db,
    ticket: String,
    _dir: tempfile::TempDir,
    _server: MockServer,
}

async fn harness() -> Harness {
    // Every upstream call hangs for a while, so a started job stays running during the test.
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let sources = Sources {
        scryfall_api: server.uri().parse().unwrap(),
        cardtrader_web: server.uri().parse().unwrap(),
    };
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    let job = CatalogJob::new(
        db.clone(),
        http::client(),
        sources,
        dir.path().join("cache"),
    );
    let (launch, ticket) = LaunchTicket::new();
    let ui_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ui");
    let app = router(AppState {
        db: db.clone(),
        catalog_job: job,
        sync_jobs: ledger::sync::fake::idle_jobs(db.clone()),
        launch,
        images: ledger::images::ImageCache::new(dir.path().join("images"), http::client()),
        media_dir: dir.path().join("media"),
        data_dir: dir.path().to_path_buf(),
        ui_dir: Some(ui_dir),
    });
    Harness {
        app,
        db,
        ticket,
        _dir: dir,
        _server: server,
    }
}

fn set_cookies(res: &Response<Body>) -> Vec<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect()
}

fn cookie_value(cookies: &[String], name: &str) -> String {
    let prefix = format!("{name}=");
    let c = cookies.iter().find(|c| c.starts_with(&prefix)).unwrap();
    c[prefix.len()..].split(';').next().unwrap().to_string()
}

async fn body_json(res: Response<Body>) -> Value {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn body_text(res: Response<Body>) -> String {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// Redeems the ticket and returns the `Cookie` header value a browser would send.
async fn login(h: &Harness) -> (String, String) {
    let res = h
        .app
        .clone()
        .oneshot(
            Request::get(format!("/launch?ticket={}", h.ticket))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    let cookies = set_cookies(&res);
    let session = cookie_value(&cookies, "ledger_session");
    let csrf = cookie_value(&cookies, "csrftoken");
    (format!("ledger_session={session}; csrftoken={csrf}"), csrf)
}

fn get(uri: &str, cookie: &str) -> Request<Body> {
    Request::get(uri)
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap()
}

fn post(uri: &str, cookie: &str, csrf: Option<&str>) -> Request<Body> {
    let mut b = Request::post(uri).header(header::COOKIE, cookie);
    if let Some(t) = csrf {
        b = b.header("X-CSRFToken", t);
    }
    b.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn api_without_session_is_not_authenticated() {
    let h = harness().await;
    let res = h
        .app
        .clone()
        .oneshot(Request::get("/api/games/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(res).await["code"], "not_authenticated");

    let res = h
        .app
        .clone()
        .oneshot(get("/api/games/", "ledger_session=forged"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn launch_lands_on_the_overview() {
    let h = harness().await;
    let uri = format!("/launch?ticket={}", h.ticket);
    let res = h
        .app
        .clone()
        .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(res.headers()[header::LOCATION], "/mtg/overview");
}

#[tokio::test]
async fn launch_ticket_sets_cookies_once() {
    let h = harness().await;
    let uri = format!("/launch?ticket={}", h.ticket);
    let res = h
        .app
        .clone()
        .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(res.headers()[header::LOCATION], "/mtg/overview");
    let cookies = set_cookies(&res);
    assert_eq!(cookies.len(), 2);
    let session = cookies
        .iter()
        .find(|c| c.starts_with("ledger_session="))
        .unwrap();
    assert!(session.contains("HttpOnly") && session.contains("SameSite=Strict"));
    assert_eq!(cookie_value(&cookies, "ledger_session").len(), 64);
    let csrf = cookies
        .iter()
        .find(|c| c.starts_with("csrftoken="))
        .unwrap();
    assert!(!csrf.contains("HttpOnly"));

    let again = h
        .app
        .clone()
        .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::FORBIDDEN);
    assert!(set_cookies(&again).is_empty());

    let wrong = harness().await;
    let res = wrong
        .app
        .clone()
        .oneshot(
            Request::get("/launch?ticket=nope")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn post_without_csrf_header_is_refused() {
    let h = harness().await;
    let (cookie, csrf) = login(&h).await;
    for token in [None, Some("wrong")] {
        let res = h
            .app
            .clone()
            .oneshot(post("/api/catalog/update/", &cookie, token))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_json(res).await["code"], "csrf_failed");
    }
    let res = h
        .app
        .clone()
        .oneshot(post("/api/catalog/update/", &cookie, Some(&csrf)))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::ACCEPTED);
}

#[tokio::test]
async fn csrf_endpoint_answers_204_and_sets_missing_cookie() {
    let h = harness().await;
    let (cookie, _) = login(&h).await;
    let session_only = cookie.split(';').next().unwrap().to_string();
    let res = h
        .app
        .clone()
        .oneshot(get("/api/auth/csrf/", &session_only))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(set_cookies(&res).len(), 1);
    let res = h
        .app
        .clone()
        .oneshot(get("/api/auth/csrf/", &cookie))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(set_cookies(&res).is_empty());
}

#[tokio::test]
async fn games_lists_only_magic() {
    let h = harness().await;
    let (cookie, _) = login(&h).await;
    let res = h
        .app
        .clone()
        .oneshot(get("/api/games/", &cookie))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        body_json(res).await,
        serde_json::json!([{"slug": "mtg", "name": "Magic: The Gathering"}])
    );
}

#[tokio::test]
async fn me_has_the_ui_shape() {
    let h = harness().await;
    let (cookie, _) = login(&h).await;
    let res = h
        .app
        .clone()
        .oneshot(get("/api/me/", &cookie))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let me = body_json(res).await;
    assert_eq!(me["user"]["shop_name"], "");
    assert_eq!(me["user"]["username"], "local");
    assert!(me["user"]["date_joined"].is_string());
    assert_eq!(me["counts"]["copies"], 0);
    assert_eq!(me["markets"][0]["code"], "cm");
    assert_eq!(me["markets"][0]["status"], "never");
    assert_eq!(me["markets"][1]["code"], "ct");
    assert_eq!(me["extension"]["paired"], true);
}

#[tokio::test]
async fn catalog_update_status_reports_the_persisted_last_update() {
    let h = harness().await;
    let (cookie, _) = login(&h).await;
    let res = h
        .app
        .clone()
        .oneshot(get("/api/catalog/update/", &cookie))
        .await
        .unwrap();
    let body = body_json(res).await;
    assert_eq!(body["state"], "idle");
    assert!(body["last_updated_at"].is_null());

    h.db.with(|c| {
        c.execute(
            "UPDATE catalog_state SET imported_at = '2026-12-23T10:00:00+00:00'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let res = h
        .app
        .clone()
        .oneshot(get("/api/catalog/update/", &cookie))
        .await
        .unwrap();
    let body = body_json(res).await;
    assert_eq!(body["state"], "idle");
    assert_eq!(body["last_updated_at"], "2026-12-23T10:00:00+00:00");
}

#[tokio::test]
async fn catalog_update_twice_is_busy() {
    let h = harness().await;
    let (cookie, csrf) = login(&h).await;
    let first = h
        .app
        .clone()
        .oneshot(post("/api/catalog/update/", &cookie, Some(&csrf)))
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::ACCEPTED);
    assert_eq!(body_json(first).await["state"], "running");

    let second = h
        .app
        .clone()
        .oneshot(post("/api/catalog/update/", &cookie, Some(&csrf)))
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::CONFLICT);
    let body = body_json(second).await;
    assert_eq!(body["code"], "busy");
    assert!(body["detail"].is_string());
    assert_eq!(body["status"]["state"], "running");

    let status = h
        .app
        .clone()
        .oneshot(get("/api/catalog/update/", &cookie))
        .await
        .unwrap();
    assert_eq!(body_json(status).await["state"], "running");
}

#[tokio::test]
async fn unknown_page_serves_index_html() {
    let h = harness().await;
    let res = h
        .app
        .clone()
        .oneshot(Request::get("/mtg/catalog").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_text(res).await, INDEX_HTML);

    let res = h
        .app
        .clone()
        .oneshot(Request::get("/app.js").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(body_text(res).await.contains("console.log"));
}

#[tokio::test]
async fn unknown_api_path_is_json_404_never_index_html() {
    let h = harness().await;
    let (cookie, _) = login(&h).await;
    let res = h
        .app
        .clone()
        .oneshot(get("/api/nope/", &cookie))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(res).await["code"], "not_found");

    let res = h
        .app
        .clone()
        .oneshot(Request::get("/api/nope/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn serve_binds_a_random_port() {
    let h = harness().await;
    let _ = &h.ticket;
    let (launch, _) = LaunchTicket::new();
    let db = Db::open_in_memory().unwrap();
    let state = AppState {
        sync_jobs: ledger::sync::fake::idle_jobs(db.clone()),
        db,
        catalog_job: CatalogJob::new(
            Db::open_in_memory().unwrap(),
            http::client(),
            Sources::default(),
            h._dir.path().join("c"),
        ),
        launch,
        images: ledger::images::ImageCache::new(h._dir.path().join("images"), http::client()),
        media_dir: h._dir.path().join("media"),
        data_dir: h._dir.path().to_path_buf(),
        ui_dir: None,
    };
    let (addr, handle) = ledger::api::serve(state, "127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    assert_ne!(addr.port(), 0);
    handle.abort();
}

#[tokio::test]
async fn game_param_accepts_mtg_and_refuses_others() {
    let h = harness().await;
    let (cookie, _) = login(&h).await;
    for (uri, status) in [
        ("/api/me/?game=mtg", StatusCode::OK),
        ("/api/me/", StatusCode::OK),
        ("/api/me/?game=pokemon", StatusCode::NOT_FOUND),
        ("/api/games/?game=pokemon", StatusCode::NOT_FOUND),
        ("/api/games/?game=mtg", StatusCode::OK),
    ] {
        let res = h.app.clone().oneshot(get(uri, &cookie)).await.unwrap();
        assert_eq!(res.status(), status, "{uri}");
        if status == StatusCode::NOT_FOUND {
            assert_eq!(body_json(res).await["code"], "not_found");
        }
    }
}

#[tokio::test]
async fn serve_refuses_non_loopback_addresses() {
    let h = harness().await;
    let (launch, _) = LaunchTicket::new();
    let db = Db::open_in_memory().unwrap();
    let state = AppState {
        sync_jobs: ledger::sync::fake::idle_jobs(db.clone()),
        db,
        catalog_job: CatalogJob::new(
            Db::open_in_memory().unwrap(),
            http::client(),
            Sources::default(),
            h._dir.path().join("c"),
        ),
        launch,
        images: ledger::images::ImageCache::new(h._dir.path().join("images"), http::client()),
        media_dir: h._dir.path().join("media"),
        data_dir: h._dir.path().to_path_buf(),
        ui_dir: None,
    };
    assert!(ledger::api::serve(state, "0.0.0.0:0".parse().unwrap())
        .await
        .is_err());
}
