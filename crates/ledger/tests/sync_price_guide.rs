//! Cardmarket's price guide: parsing, the trend of a listing, the one-day download cache.

use std::path::Path;
use std::time::{Duration, SystemTime};

use ledger::catalog::http;
use ledger::sync::price_guide::{
    GuideTrend, HttpPriceGuide, PriceGuide, PriceGuideSource, CACHE_FILE,
};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The real file's shape (keys as Cardmarket writes them), with keys the app ignores.
const GUIDE: &str = r#"{"version":1,"createdAt":"2026-12-30T02:47:53+0100","priceGuides":[
  {"idProduct":1,"idCategory":1,"avg":0.08,"low":0.02,"trend":0.08,"avg1":0.08,"avg7":0.08,"avg30":0.06,
   "avg-foil":0.35,"low-foil":0.05,"trend-foil":0.35,"avg1-foil":0.3,"avg7-foil":0.32,"avg30-foil":0.35,"extra":"x"},
  {"idProduct":4,"idCategory":1,"trend":0.44,"trend-foil":4.61},
  {"idProduct":5,"idCategory":1,"trend":12.5,"trend-foil":null},
  {"idProduct":6,"idCategory":1,"trend":null,"trend-foil":0},
  {"idProduct":7,"idCategory":1,"trend":0,"trend-foil":-1},
  {"idProduct":8,"idCategory":1,"trend":-2}
]}"#;

fn guide() -> PriceGuide {
    PriceGuide::parse(GUIDE.as_bytes()).unwrap()
}

fn price(p: &str) -> GuideTrend {
    GuideTrend::Price(p.into())
}

#[test]
fn trend_of_a_non_foil_card() {
    assert_eq!(guide().trend(1, false, false), price("0.08"));
    assert_eq!(guide().trend(5, false, false), price("12.50"));
}

#[test]
fn trend_foil_of_a_foil_card() {
    assert_eq!(guide().trend(4, true, false), price("4.61"));
    assert_eq!(guide().trend(1, true, false), price("0.35"));
}

#[test]
fn sealed_uses_trend_even_if_foil() {
    assert_eq!(guide().trend(4, true, true), price("0.44"));
}

#[test]
fn null_zero_or_negative_trend_is_no_trend() {
    let g = guide();
    assert_eq!(g.trend(5, true, false), GuideTrend::NoTrend);
    assert_eq!(g.trend(6, false, false), GuideTrend::NoTrend);
    assert_eq!(g.trend(6, true, false), GuideTrend::NoTrend);
    assert_eq!(g.trend(7, false, false), GuideTrend::NoTrend);
    assert_eq!(g.trend(7, true, false), GuideTrend::NoTrend);
    assert_eq!(g.trend(8, false, false), GuideTrend::NoTrend);
    // a product without the foil key at all
    assert_eq!(g.trend(8, true, false), GuideTrend::NoTrend);
}

#[test]
fn unknown_product_is_missing() {
    assert_eq!(guide().trend(999, false, false), GuideTrend::Missing);
}

#[test]
fn created_at_is_kept() {
    assert_eq!(guide().created_at(), "2026-12-30T02:47:53+0100");
}

#[test]
fn invalid_json_or_missing_price_guides_is_an_error() {
    assert!(PriceGuide::parse(b"{").is_err());
    assert!(PriceGuide::parse(br#"{"version":1}"#).is_err());
    assert!(PriceGuide::parse(b"oops").is_err());
}

// --- download and cache --------------------------------------------------------------------------------------------

async fn server(response: ResponseTemplate, calls: u64) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/price_guide_1.json"))
        .respond_with(response)
        .expect(calls)
        .mount(&server)
        .await;
    server
}

fn source(server: &MockServer, cache: &Path) -> HttpPriceGuide {
    HttpPriceGuide::new(
        http::client(),
        format!("{}/price_guide_1.json", server.uri()),
        cache.to_path_buf(),
    )
}

fn ok_guide() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(GUIDE)
}

fn age(file: &Path, hours: u64) {
    let when = SystemTime::now() - Duration::from_secs(hours * 3600);
    std::fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[tokio::test]
async fn downloads_and_caches() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache").join(CACHE_FILE);
    let server = server(ok_guide(), 1).await;
    let src = source(&server, &cache);
    let first = src.load().await.unwrap();
    assert_eq!(first.trend(1, false, false), price("0.08"));
    assert!(cache.is_file());
    let second = src.load().await.unwrap();
    assert_eq!(second.created_at(), "2026-12-30T02:47:53+0100");
    // `expect(1)` is checked when the server drops: the second load came from the cache.
}

#[tokio::test]
async fn a_cache_older_than_a_day_is_downloaded_again() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join(CACHE_FILE);
    std::fs::write(&cache, GUIDE.replace("2026-12-30T02:47:53+0100", "old")).unwrap();
    age(&cache, 25);
    let server = server(ok_guide(), 1).await;
    let guide = source(&server, &cache).load().await.unwrap();
    assert_eq!(guide.created_at(), "2026-12-30T02:47:53+0100");
    assert!(std::fs::read_to_string(&cache)
        .unwrap()
        .contains("2026-12-30T02:47:53+0100"));
}

#[tokio::test]
async fn a_fresh_cache_is_used_without_downloading() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join(CACHE_FILE);
    std::fs::write(&cache, GUIDE.replace("2026-12-30T02:47:53+0100", "cached")).unwrap();
    age(&cache, 23);
    let server = server(ok_guide(), 0).await;
    let guide = source(&server, &cache).load().await.unwrap();
    assert_eq!(guide.created_at(), "cached");
}

#[tokio::test]
async fn a_corrupt_fresh_cache_is_downloaded_again() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join(CACHE_FILE);
    std::fs::write(&cache, "{").unwrap();
    let server = server(ok_guide(), 1).await;
    let guide = source(&server, &cache).load().await.unwrap();
    assert_eq!(guide.trend(4, true, false), price("4.61"));
}

#[tokio::test]
async fn http_error_or_bad_json_is_an_error() {
    for response in [
        ResponseTemplate::new(500),
        ResponseTemplate::new(200).set_body_string("oops"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join(CACHE_FILE);
        let server = server(response, 1).await;
        let err = source(&server, &cache).load().await.unwrap_err();
        assert!(err.to_string().contains("price guide"), "{err}");
        assert!(!cache.exists());
    }
}

// --- final review fixes ----------------------------------------------------------------------------------------------

#[test]
fn a_trend_that_rounds_to_zero_cents_is_no_trend() {
    let g =
        PriceGuide::parse(br#"{"priceGuides":[{"idProduct":1,"trend":0.004,"trend-foil":0.005}]}"#)
            .unwrap();
    assert_eq!(g.trend(1, false, false), GuideTrend::NoTrend);
    assert_eq!(g.trend(1, true, false), price("0.01"));
}

#[test]
fn an_entry_without_a_product_id_is_skipped_not_fatal() {
    let g = PriceGuide::parse(
        br#"{"priceGuides":[{"idProduct":null,"trend":1},{"trend":2},{"idProduct":3,"trend":3}]}"#,
    )
    .unwrap();
    assert_eq!(g.trend(3, false, false), price("3.00"));
}
