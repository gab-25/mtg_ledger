use std::path::Path;

use ledger::catalog::cardtrader::{self, Blueprint};
use ledger::catalog::{http, Sources};
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BLUEPRINTS: &str = include_str!("fixtures/cardtrader/blueprints.json");
const URL_PATH: &str = "/en-EU/manasearch/1/blueprints.json";

fn sources(server: &MockServer) -> Sources {
    Sources {
        cardtrader_web: server.uri().parse().unwrap(),
        ..Sources::default()
    }
}

async fn serve(body: &str, status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(URL_PATH))
        .and(query_param("pool_items_locale", "en"))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&server)
        .await;
    server
}

async fn run(server: &MockServer, cache: &Path) -> ledger::Result<Vec<Blueprint>> {
    cardtrader::fetch(&http::client(), &sources(server), cache).await
}

fn cached(cache: &Path) -> std::path::PathBuf {
    cache.join("cardtrader").join("mtg.json")
}

#[tokio::test]
async fn singles_only_and_fields() {
    let server = serve(BLUEPRINTS, 200).await;
    let dir = tempfile::tempdir().unwrap();
    let result = run(&server, dir.path()).await.unwrap();
    assert_eq!(result.len(), 3);
    assert_eq!(
        result[0],
        Blueprint {
            id: 11,
            expansion_code: "snc".into(),
            expansion_name: "Streets of New Capenna".into(),
            number: "101".into(),
            name: "Robe of Mirrors".into(),
        }
    );
    assert_eq!(result[1].expansion_code, "csnc");
    assert_eq!(result[1].number, "365");
}

#[tokio::test]
async fn missing_optional_fields_are_empty() {
    let server = serve(BLUEPRINTS, 200).await;
    let dir = tempfile::tempdir().unwrap();
    let result = run(&server, dir.path()).await.unwrap();
    assert_eq!(
        result[2],
        Blueprint {
            id: 13,
            expansion_code: String::new(),
            expansion_name: String::new(),
            number: "51".into(),
            name: "Delver of Secrets".into(),
        }
    );
}

#[tokio::test]
async fn cached_file_written() {
    let server = serve(BLUEPRINTS, 200).await;
    let dir = tempfile::tempdir().unwrap();
    run(&server, dir.path()).await.unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(cached(dir.path())).unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::from_str::<serde_json::Value>(BLUEPRINTS).unwrap()
    );
    let names: Vec<_> = std::fs::read_dir(dir.path().join("cardtrader"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["mtg.json"]);
}

#[tokio::test]
async fn html_answer_is_a_source_error() {
    let server = serve("<html><title>Just a moment...</title></html>", 200).await;
    let dir = tempfile::tempdir().unwrap();
    let err = run(&server, dir.path()).await.unwrap_err();
    assert!(err.to_string().starts_with("CardTrader"), "{err}");
    assert!(!cached(dir.path()).exists());
}

#[tokio::test]
async fn http_error_is_a_source_error() {
    let server = serve("", 403).await;
    let dir = tempfile::tempdir().unwrap();
    let err = run(&server, dir.path()).await.unwrap_err();
    assert!(err.to_string().starts_with("CardTrader"), "{err}");
}

#[tokio::test]
async fn bad_shape_is_a_source_error() {
    let bodies = [
        json!({"not": "a list"}),
        json!([{"n": "x", "c": 1}]),
        json!([{"rid": 1, "c": 1}]),
        json!([{"rid": 1, "n": "x"}]),
        json!(["text"]),
        json!([{"rid": null, "n": "x", "c": 1}]),
        json!([{"rid": "abc", "n": "x", "c": 1}]),
        json!([{"rid": true, "n": "x", "c": 1}]),
        json!([{"rid": 0, "n": "x", "c": 1}]),
        json!([{"rid": -5, "n": "x", "c": 1}]),
        json!([{"rid": 1, "n": null, "c": 1}]),
    ];
    for body in bodies {
        let server = serve(&body.to_string(), 200).await;
        let dir = tempfile::tempdir().unwrap();
        let err = run(&server, dir.path()).await.unwrap_err();
        assert!(err.to_string().starts_with("CardTrader"), "{body}: {err}");
        assert!(!cached(dir.path()).exists(), "{body}");
    }
}

#[tokio::test]
async fn failed_fetch_keeps_previous_cache() {
    let dir = tempfile::tempdir().unwrap();
    let good = serve(BLUEPRINTS, 200).await;
    run(&good, dir.path()).await.unwrap();
    let before = std::fs::read(cached(dir.path())).unwrap();
    for body in [
        "<html>Just a moment...</html>".to_string(),
        json!([{"rid": null, "n": "x", "c": 1}]).to_string(),
    ] {
        let bad = serve(&body, 200).await;
        assert!(run(&bad, dir.path()).await.is_err());
        assert_eq!(std::fs::read(cached(dir.path())).unwrap(), before);
    }
}
