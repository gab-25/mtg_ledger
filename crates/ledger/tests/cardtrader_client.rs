//! The CardTrader API client: token header, 401, 429 retries, secrecy of the token, pacing, whoami.
//! (Real time, not `start_paused`: a paused clock lets reqwest's own timeouts fire while it waits for the socket.)

use std::time::Duration;

use ledger::cardtrader::client::{CtClient, TOKEN_REJECTED};
use ledger::sync::session::needs_user;
use serde_json::json;
use std::time::Instant;
use wiremock::matchers::{header, method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(server: &MockServer) -> CtClient {
    CtClient::new(server.uri(), "t0k".into())
}

#[tokio::test]
async fn sends_the_bearer_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/info"))
        .and(header("Authorization", "Bearer t0k"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true})))
        .mount(&server)
        .await;
    let v = client(&server).get("/info", &[]).await.unwrap();
    assert_eq!(v, json!({"ok": true}));
}

#[tokio::test]
async fn no_content_is_null() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let v = client(&server)
        .send(reqwest::Method::DELETE, "/products/1", None)
        .await
        .unwrap();
    assert!(v.is_null());
}

#[tokio::test]
async fn a_401_is_token_rejected_and_needs_user() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401).set_body_string("nope"))
        .mount(&server)
        .await;
    let err = client(&server).get("/info", &[]).await.unwrap_err();
    assert!(err.to_string().contains(TOKEN_REJECTED), "{err}");
    assert!(needs_user(&err.to_string()));
}

#[tokio::test]
async fn retries_on_429_then_succeeds() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "1"))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": 1})))
        .mount(&server)
        .await;
    let start = Instant::now();
    let v = client(&server).get("/info", &[]).await.unwrap();
    assert_eq!(v, json!({"ok": 1}));
    assert!(start.elapsed() >= Duration::from_secs(2));
}

#[tokio::test]
async fn retries_on_503_then_succeeds() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503).insert_header("Retry-After", "0"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": 1})))
        .mount(&server)
        .await;
    let v = client(&server).get("/info", &[]).await.unwrap();
    assert_eq!(v, json!({"ok": 1}));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[test]
fn retry_waits_follow_retry_after_capped_at_a_minute_else_back_off() {
    use ledger::cardtrader::client::retry_wait;
    assert_eq!(retry_wait(0, Some(3)), Duration::from_secs(3));
    assert_eq!(retry_wait(2, Some(0)), Duration::ZERO);
    assert_eq!(retry_wait(0, Some(3600)), Duration::from_secs(60));
    assert_eq!(retry_wait(1, Some(u64::MAX)), Duration::from_secs(60));
    assert_eq!(retry_wait(0, None), Duration::from_secs(1));
    assert_eq!(retry_wait(3, None), Duration::from_secs(8));
    assert_eq!(retry_wait(40, None), Duration::from_secs(60));
}

#[tokio::test]
async fn gives_up_after_repeated_429() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "0"))
        .mount(&server)
        .await;
    let err = client(&server).get("/info", &[]).await.unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("too many requests"),
        "{err}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 5);
}

#[tokio::test]
async fn errors_never_contain_the_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(500).set_body_string("boom, your token is t0k, really t0k"),
        )
        .mount(&server)
        .await;
    let err = client(&server).get("/info", &[]).await.unwrap_err();
    let text = err.to_string();
    assert!(!text.contains("t0k"), "{text}");
    assert!(text.contains("500"), "{text}");

    // a connection error: nothing listens on port 1. Not a just-dropped mock server's port: tests run in parallel and
    // another test's server can take that port meanwhile (seen on CI: this request got another test's answer).
    let err = CtClient::new("http://127.0.0.1:1".into(), "t0k".into())
        .get("/info", &[("q", "t0k".into())])
        .await
        .unwrap_err();
    assert!(!err.to_string().contains("t0k"), "{err}");
}

#[tokio::test]
async fn marketplace_calls_are_paced() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path_regex("^/marketplace/products$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let c = client(&server);
    let start = Instant::now();
    for i in 0..25 {
        c.get("/marketplace/products", &[("blueprint_id", i.to_string())])
            .await
            .unwrap();
    }
    assert!(
        start.elapsed() >= Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn whoami_reads_the_user_id() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/info"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"id":3,"name":"Test App","shared_secret":"x","user_id":603950}),
            ),
        )
        .mount(&server)
        .await;
    assert_eq!(client(&server).whoami().await.unwrap(), "603950");
}

#[tokio::test]
async fn whoami_fails_without_a_user_id() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":1,"name":"App"})))
        .mount(&server)
        .await;
    assert!(client(&server).whoami().await.is_err());
}
