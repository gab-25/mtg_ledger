//! A logged-in in-process API harness over an in-memory database seeded with the test catalog.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use ledger::api::{router, AppState, LaunchTicket};
use ledger::catalog::job::CatalogJob;
use ledger::catalog::{http, Sources};
use ledger::Db;
use serde_json::Value;
use tower::ServiceExt;

pub struct Harness {
    pub app: Router,
    pub cookie: String,
    pub db: Db,
    pub media: std::path::PathBuf,
    pub data_dir: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

pub async fn harness() -> Harness {
    harness_with(|db| ledger::sync::job::SyncJobs::new(db.clone())).await
}

/// A harness whose sync/ship jobs are built from the database by `jobs`.
pub async fn harness_with(jobs: impl FnOnce(&Db) -> ledger::sync::job::SyncJobs) -> Harness {
    harness_full(jobs, ledger::cardtrader::client::API_BASE.to_string()).await
}

/// A harness whose CardTrader API calls go to `ct_api_base` (a mock server).
pub async fn harness_ct(ct_api_base: String) -> Harness {
    harness_full(
        |db| ledger::sync::job::SyncJobs::new(db.clone()),
        ct_api_base,
    )
    .await
}

async fn harness_full(
    jobs: impl FnOnce(&Db) -> ledger::sync::job::SyncJobs,
    ct_api_base: String,
) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    super::seed(&db);
    let sources = Sources {
        scryfall_api: "http://127.0.0.1:9".parse().unwrap(),
        cardtrader_web: "http://127.0.0.1:9".parse().unwrap(),
    };
    let job = CatalogJob::new(
        db.clone(),
        http::client(),
        sources,
        dir.path().join("cache"),
    );
    let (launch, ticket) = LaunchTicket::new();
    let app = router(AppState {
        db: db.clone(),
        catalog_job: job,
        sync_jobs: jobs(&db),
        launch,
        images: ledger::images::ImageCache::new(dir.path().join("images"), http::client()),
        media_dir: dir.path().join("media"),
        data_dir: dir.path().to_path_buf(),
        ui_dir: None,
        ct_api_base,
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
    let cookies: Vec<String> = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned())
        .collect();
    Harness {
        app,
        cookie: cookies.join("; "),
        db,
        media: dir.path().join("media"),
        data_dir: dir.path().to_path_buf(),
        _dir: dir,
    }
}

impl Harness {
    /// A GET answering the raw response (status, headers, body).
    pub async fn get_bytes(
        &self,
        uri: &str,
        cookie: bool,
    ) -> (StatusCode, axum::http::HeaderMap, bytes::Bytes) {
        let mut req = Request::get(uri);
        if cookie {
            req = req.header(header::COOKIE, &self.cookie);
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let (parts, body) = res.into_parts();
        (
            parts.status,
            parts.headers,
            body.collect().await.unwrap().to_bytes(),
        )
    }

    /// A multipart POST with one file field `file`.
    pub async fn upload(&self, uri: &str, name: &str, content: &[u8]) -> (StatusCode, Value) {
        let csrf = self
            .cookie
            .split("; ")
            .find_map(|c| c.strip_prefix("csrftoken="))
            .unwrap()
            .to_owned();
        let mut body = format!(
            "--XBOUNDARY\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(content);
        body.extend_from_slice(b"\r\n--XBOUNDARY--\r\n");
        let req = Request::post(uri)
            .header(header::COOKIE, &self.cookie)
            .header("x-csrftoken", csrf)
            .header(
                header::CONTENT_TYPE,
                "multipart/form-data; boundary=XBOUNDARY",
            )
            .body(Body::from(body))
            .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    pub async fn get_raw(&self, uri: &str, cookie: bool) -> (StatusCode, Value) {
        let mut req = Request::get(uri);
        if cookie {
            req = req.header(header::COOKIE, &self.cookie);
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// A write (POST, PUT, DELETE) with the CSRF header, a JSON body when given.
    pub async fn send(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let csrf = self
            .cookie
            .split("; ")
            .find_map(|c| c.strip_prefix("csrftoken="))
            .unwrap()
            .to_owned();
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, &self.cookie)
            .header("x-csrftoken", csrf)
            .header(header::CONTENT_TYPE, "application/json");
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = self
            .app
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// `POST /api/collection/` with the usual defaults under `fields`.
    pub async fn add(&self, printing: &str, fields: Value) -> (StatusCode, Value) {
        let mut body = serde_json::json!({"printing": printing, "condition": "NM", "language": "EN", "quantity": 1});
        for (k, v) in fields.as_object().unwrap() {
            body[k] = v.clone();
        }
        self.send("POST", "/api/collection/", Some(body)).await
    }

    /// `GET /api/collection/?<query>`, expecting 200.
    pub async fn collection(&self, query: &str) -> Value {
        let (status, body) = self
            .get_raw(&format!("/api/collection/?{query}"), true)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// The names of the rows of a collection query, in order.
    pub async fn names(&self, query: &str) -> Vec<String> {
        self.collection(query).await["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    }
}
