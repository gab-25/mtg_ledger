//! The CardTrader token store and its settings endpoints.

mod common;

use std::os::unix::fs::PermissionsExt;

use axum::http::StatusCode;
use common::http::harness_ct;
use ledger::cardtrader::token::{self, TOKEN_FILE};
use serde_json::json;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const URI: &str = "/api/account/cardtrader/";

async fn info(server: &MockServer, status: u16) {
    Mock::given(method("GET"))
        .and(path("/info"))
        .and(header("Authorization", "Bearer s3cret"))
        .respond_with(
            ResponseTemplate::new(status).set_body_json(
                json!({"id":3,"name":"Test App","shared_secret":"x","user_id":603950}),
            ),
        )
        .mount(server)
        .await;
}

fn handle(h: &common::http::Harness) -> Option<String> {
    h.db.with(|c| {
        Ok(c.query_row(
            "SELECT handle FROM market_connection WHERE market = 'ct'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok())
    })
    .unwrap()
}

#[test]
fn token_roundtrip_is_private() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(token::load(dir.path()), None);
    token::save(dir.path(), "abc123").unwrap();
    assert_eq!(token::load(dir.path()).as_deref(), Some("abc123"));
    let mode = std::fs::metadata(dir.path().join(TOKEN_FILE))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    token::save(dir.path(), "def456").unwrap();
    assert_eq!(token::load(dir.path()).as_deref(), Some("def456"));
    token::clear(dir.path()).unwrap();
    assert_eq!(token::load(dir.path()), None);
    token::clear(dir.path()).unwrap();
    std::fs::write(dir.path().join(TOKEN_FILE), "  \n").unwrap();
    assert_eq!(token::load(dir.path()), None);
}

#[tokio::test]
async fn put_verifies_then_saves_and_never_returns_the_token() {
    let server = MockServer::start().await;
    info(&server, 200).await;
    let h = harness_ct(server.uri()).await;
    let (status, body) = h.get_raw(URI, true).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({"set": false, "handle": ""}))
    );
    let (status, body) = h
        .send("PUT", URI, Some(json!({"token": "  s3cret \n"})))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"set": true, "handle": "603950"}));
    assert!(!body.to_string().contains("s3cret"));
    assert_eq!(token::load(&h.data_dir).as_deref(), Some("s3cret"));
    assert_eq!(handle(&h).as_deref(), Some("603950"));
    let (_, again) = h.get_raw(URI, true).await;
    assert_eq!(again, json!({"set": true, "handle": "603950"}));
}

#[tokio::test]
async fn put_with_a_rejected_token_saves_nothing() {
    let server = MockServer::start().await;
    info(&server, 401).await;
    let h = harness_ct(server.uri()).await;
    let (status, body) = h.send("PUT", URI, Some(json!({"token": "s3cret"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body,
        json!({"token": ["CardTrader did not accept this token."]})
    );
    assert_eq!(token::load(&h.data_dir), None);
    assert_ne!(handle(&h).as_deref(), Some("603950"));
}

#[tokio::test]
async fn put_with_a_blank_token_saves_nothing() {
    let server = MockServer::start().await;
    let h = harness_ct(server.uri()).await;
    let (status, body) = h.send("PUT", URI, Some(json!({"token": "   "}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"token": ["This field may not be blank."]}));
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(token::load(&h.data_dir), None);
}

#[tokio::test]
async fn put_when_cardtrader_fails_saves_nothing_and_hides_the_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/info"))
        .respond_with(ResponseTemplate::new(500).set_body_string("boom s3cret"))
        .mount(&server)
        .await;
    let h = harness_ct(server.uri()).await;
    let (status, body) = h.send("PUT", URI, Some(json!({"token": "s3cret"}))).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert!(!body.to_string().contains("s3cret"));
    assert_eq!(token::load(&h.data_dir), None);
}

#[tokio::test]
async fn delete_clears_token_and_handle() {
    let server = MockServer::start().await;
    info(&server, 200).await;
    let h = harness_ct(server.uri()).await;
    let (status, _) = h.send("PUT", URI, Some(json!({"token": "s3cret"}))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = h.send("DELETE", URI, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(token::load(&h.data_dir), None);
    assert_eq!(handle(&h).as_deref(), Some(""));
    let (_, body) = h.get_raw(URI, true).await;
    assert_eq!(body, json!({"set": false, "handle": ""}));
    let (status, _) = h.send("DELETE", URI, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}
