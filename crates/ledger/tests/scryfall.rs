use std::io::Write;
use std::path::Path;

use chrono::NaiveDate;
use ledger::catalog::{http, scryfall, CardSet, Row, Sources};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SETS: &str = include_str!("fixtures/scryfall/sets.json");
const BULK_INDEX: &str = include_str!("fixtures/scryfall/bulk-data.json");
const CARDS: &str = include_str!("fixtures/scryfall/default_cards.jsonl");

fn gzip(text: &str) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(text.as_bytes()).unwrap();
    enc.finish().unwrap()
}

fn sources(server: &MockServer) -> Sources {
    Sources {
        scryfall_api: server.uri().parse().unwrap(),
        ..Sources::default()
    }
}

fn index_for(base: &str, updated_at: &str) -> String {
    BULK_INDEX
        .replace("__BASE__", base)
        .replace("2026-11-26T22:06:24.338+00:00", updated_at)
}

/// Mounts the sets and bulk index endpoints.
async fn mount_api(server: &MockServer, index: String) {
    Mock::given(method("GET"))
        .and(path("/sets"))
        .and(header("accept", "application/json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(SETS))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/bulk-data"))
        .and(header("accept", "application/json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(index))
        .mount(server)
        .await;
}

async fn mount_bulk(server: &MockServer, body: Vec<u8>, expect: Option<u64>) {
    let mut mock = Mock::given(method("GET"))
        .and(path("/default-cards.jsonl.gz"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body));
    if let Some(n) = expect {
        mock = mock.expect(n);
    }
    mock.mount(server).await;
}

async fn run(server: &MockServer, cache: &Path) -> ledger::Result<scryfall::ScryfallData> {
    scryfall::fetch(&http::client(), &sources(server), cache, &|_, _| {}).await
}

async fn fetched() -> scryfall::ScryfallData {
    let server = MockServer::start().await;
    mount_api(
        &server,
        index_for(&server.uri(), "2026-11-26T22:06:24.338+00:00"),
    )
    .await;
    mount_bulk(&server, gzip(CARDS), None).await;
    let cache = tempfile::tempdir().unwrap();
    run(&server, cache.path()).await.unwrap()
}

fn row<'a>(data: &'a scryfall::ScryfallData, id: &str) -> &'a Row {
    data.rows
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

#[tokio::test]
async fn keeps_only_english_paper_printings() {
    let data = fetched().await;
    let keys: Vec<&str> = data.rows.iter().map(|r| r.source_key.as_str()).collect();
    for dropped in ["ja1", "dig1", "arena1", "alch1", "art1", "front1"] {
        assert!(!keys.contains(&dropped), "{dropped} should be skipped");
    }
    let r = row(&data, "mtg:lea:161");
    assert_eq!(
        (r.name.as_str(), r.source_key.as_str(), r.kind.as_str()),
        ("Black Lotus", "ab12", "card")
    );
    assert_eq!(
        (r.set_code.as_str(), r.number.as_str(), r.rarity.as_str()),
        ("lea", "161", "rare")
    );
    assert_eq!((r.variant.as_str(), r.category.as_str()), ("", ""));
    assert_eq!(r.languages, ["en"]);
    assert_eq!(r.source_cardmarket_id, Some(777725));
    assert_eq!(data.updated_at, "2026-11-26T22:06:24.338+00:00");
}

#[tokio::test]
async fn digital_sets_are_dropped_and_dates_parsed() {
    let data = fetched().await;
    assert!(!data.sets.iter().any(|s| s.code == "ylea"));
    let sld = data.sets.iter().find(|s| s.code == "sld").unwrap();
    assert_eq!(
        sld,
        &CardSet {
            code: "sld".into(),
            name: "Secret Lair Drop".into(),
            released_at: None
        }
    );
    let lea = data.sets.iter().find(|s| s.code == "lea").unwrap();
    assert_eq!(lea.released_at, NaiveDate::from_ymd_opt(1993, 8, 5));
}

#[tokio::test]
async fn token_in_its_own_set_and_symbol_numbers_are_kept() {
    let data = fetched().await;
    let t = row(&data, "mtg:tlea:1");
    assert_eq!((t.name.as_str(), t.rarity.as_str()), ("Soldier", "common"));
    assert!(data.sets.iter().any(|s| s.code == "tlea"));
    assert_eq!(row(&data, "mtg:sld:123★").number, "123★");
}

#[tokio::test]
async fn names_with_accents_are_kept_verbatim() {
    let data = fetched().await;
    assert_eq!(row(&data, "mtg:ice:1").name, "Jötun Grunt");
    assert_eq!(row(&data, "mtg:ice:2").finishes, ["etched"]);
}

#[tokio::test]
async fn double_faced_card_takes_front_face_images() {
    let data = fetched().await;
    let r = row(&data, "mtg:lea:200");
    assert_eq!(r.image_url, "https://img/front-normal.jpg");
    assert_eq!(r.image_large_url, "https://img/front-large.jpg");
    assert_eq!(r.name, "Delver of Secrets // Insectile Aberration");
}

#[tokio::test]
async fn image_large_falls_back_to_png_then_normal() {
    let data = fetched().await;
    assert_eq!(
        row(&data, "mtg:lea:161").image_large_url,
        "https://img/ab12-large.jpg"
    );
    let png = row(&data, "mtg:lea:201");
    assert_eq!(
        (png.image_url.as_str(), png.image_large_url.as_str()),
        ("https://img/png1-normal.jpg", "https://img/png1.png")
    );
    let normal = row(&data, "mtg:lea:202");
    assert_eq!(normal.image_large_url, "https://img/nrm1-normal.jpg");
    let none = row(&data, "mtg:lea:400");
    assert_eq!(
        (none.image_url.as_str(), none.image_large_url.as_str()),
        ("", "")
    );
    assert_eq!(none.source_cardmarket_id, None);
}

#[tokio::test]
async fn same_id_rows_are_merged_with_all_finishes() {
    let data = fetched().await;
    assert_eq!(data.rows.iter().filter(|r| r.id == "mtg:mrg:1").count(), 1);
    let r = row(&data, "mtg:mrg:1");
    assert_eq!(r.finishes, ["foil", "nonfoil"]);
    assert_eq!(r.source_key, "m1");
    // two different market ids among the merged rows: none is kept
    assert_eq!(r.source_cardmarket_id, None);
}

#[tokio::test]
async fn cached_bulk_with_same_updated_at_is_not_downloaded_again() {
    let server = MockServer::start().await;
    mount_api(
        &server,
        index_for(&server.uri(), "2026-11-26T22:06:24.338+00:00"),
    )
    .await;
    mount_bulk(&server, gzip(CARDS), Some(1)).await;
    let cache = tempfile::tempdir().unwrap();
    let first = run(&server, cache.path()).await.unwrap();
    let second = run(&server, cache.path()).await.unwrap();
    assert_eq!(first.rows, second.rows);
}

#[tokio::test]
async fn new_bulk_replaces_old_versions_and_progress_is_reported() {
    let server = MockServer::start().await;
    let cache = tempfile::tempdir().unwrap();
    let folder = cache.path().join("scryfall");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("all_cards-2026-11-20.jsonl.gz"), b"old").unwrap();
    std::fs::write(folder.join("default_cards-old.jsonl.gz"), b"old").unwrap();
    mount_api(
        &server,
        index_for(&server.uri(), "2026-11-27T22:00:00.000+00:00"),
    )
    .await;
    mount_bulk(&server, gzip(CARDS), None).await;
    let calls = std::sync::Mutex::new(Vec::new());
    scryfall::fetch(&http::client(), &sources(&server), cache.path(), &|d, t| {
        calls.lock().unwrap().push((d, t))
    })
    .await
    .unwrap();
    let names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        ["default_cards-2026-11-27T22-00-00.000-00-00.jsonl.gz"]
    );
    let calls = calls.into_inner().unwrap();
    let total = gzip(CARDS).len() as u64;
    assert_eq!(calls.last(), Some(&(total, Some(total))));
}

#[tokio::test]
async fn failed_download_keeps_the_previous_cache() {
    let cache = tempfile::tempdir().unwrap();
    {
        let server = MockServer::start().await;
        mount_api(
            &server,
            index_for(&server.uri(), "2026-11-26T22:06:24.338+00:00"),
        )
        .await;
        mount_bulk(&server, gzip(CARDS), None).await;
        run(&server, cache.path()).await.unwrap();
    }
    let list = || {
        let mut v: Vec<String> = std::fs::read_dir(cache.path().join("scryfall"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    };
    let before = list();
    let server = MockServer::start().await;
    mount_api(
        &server,
        index_for(&server.uri(), "2026-11-27T22:00:00.000+00:00"),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/default-cards.jsonl.gz"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let err = run(&server, cache.path()).await.unwrap_err();
    assert!(err.to_string().starts_with("Scryfall:"), "{err}");
    assert_eq!(list(), before);
}

#[tokio::test]
async fn broken_cached_file_is_removed_and_reported() {
    let server = MockServer::start().await;
    mount_api(
        &server,
        index_for(&server.uri(), "2026-11-26T22:06:24.338+00:00"),
    )
    .await;
    mount_bulk(&server, b"not gzip".to_vec(), None).await;
    let cache = tempfile::tempdir().unwrap();
    assert!(run(&server, cache.path()).await.is_err());
    assert_eq!(
        std::fs::read_dir(cache.path().join("scryfall"))
            .unwrap()
            .count(),
        0
    );
}

#[tokio::test]
async fn missing_default_cards_entry_is_an_error() {
    let server = MockServer::start().await;
    mount_api(
        &server,
        r#"{"data":[{"type":"oracle_cards","updated_at":"x","jsonl_download_uri":"u"}]}"#.into(),
    )
    .await;
    let cache = tempfile::tempdir().unwrap();
    let err = run(&server, cache.path()).await.unwrap_err();
    assert!(err.to_string().contains("default_cards"), "{err}");
}

#[tokio::test]
async fn interrupted_download_leaves_no_bulk_file() {
    // A raw server that promises 1 MB, sends a little and closes the connection.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/gzip\r\nContent-Length: 1000000\r\n\r\npartial-body")
                .await;
            let _ = sock.shutdown().await;
        }
    });
    let server = MockServer::start().await;
    mount_api(&server, index_for(&base, "2026-11-26T22:06:24.338+00:00")).await;
    let cache = tempfile::tempdir().unwrap();
    let err = run(&server, cache.path()).await.unwrap_err();
    assert!(err.to_string().starts_with("Scryfall:"), "{err}");
    let left: Vec<_> = std::fs::read_dir(cache.path().join("scryfall"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "left: {left:?}");
}

#[tokio::test]
async fn stalled_download_times_out_and_leaves_no_bulk_file() {
    // A raw server that sends a few bytes and then holds the connection open without closing it.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/gzip\r\nContent-Length: 1000000\r\n\r\npartial-body")
                .await;
            held.push(sock);
        }
    });
    let server = MockServer::start().await;
    mount_api(&server, index_for(&base, "2026-11-26T22:06:24.338+00:00")).await;
    let cache = tempfile::tempdir().unwrap();
    let client = http::client_with(std::time::Duration::from_secs(1));
    let result = scryfall::fetch(&client, &sources(&server), cache.path(), &|_, _| {}).await;
    let err = result.unwrap_err();
    assert!(err.to_string().starts_with("Scryfall:"), "{err}");
    let left: Vec<_> = std::fs::read_dir(cache.path().join("scryfall"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "left: {left:?}");
}

#[tokio::test]
async fn prices_are_eur_cents() {
    let data = fetched().await;
    let lotus = row(&data, "mtg:lea:161");
    assert_eq!(
        (lotus.price_eur_cents, lotus.price_eur_foil_cents),
        (Some(1_234_567), None)
    );
    let normal = row(&data, "mtg:lea:202");
    assert_eq!(
        (normal.price_eur_cents, normal.price_eur_foil_cents),
        (Some(35), Some(120))
    );
    let no_prices = row(&data, "mtg:lea:201");
    assert_eq!(
        (no_prices.price_eur_cents, no_prices.price_eur_foil_cents),
        (None, None)
    );
}
