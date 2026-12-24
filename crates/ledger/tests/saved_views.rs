mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use serde_json::{json, Value};

const URL: &str = "/api/collection/views/";

async fn create(h: &Harness, name: &str, query: &str, extra: Value) -> i64 {
    let mut body = json!({"name": name, "query": query});
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    let (status, body) = h.send("POST", &format!("{URL}?game=mtg"), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_i64().unwrap()
}

async fn listed(h: &Harness, game: &str) -> Vec<(String, String, i64)> {
    let (status, body) = h.get_raw(&format!("{URL}?game={game}"), true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["name"].as_str().unwrap().to_owned(),
                v["query"].as_str().unwrap().to_owned(),
                v["position"].as_i64().unwrap(),
            )
        })
        .collect()
}

fn t(name: &str, query: &str, position: i64) -> (String, String, i64) {
    (name.into(), query.into(), position)
}

#[tokio::test]
async fn crud_and_order() {
    let h = harness().await;
    let a = create(&h, "Bulk", "?view=bulk&page=3", json!({})).await;
    let b = create(&h, "DMU foils", "set=DMU&foil=1", json!({})).await;
    create(&h, "First", "q=sol", json!({"position": 1})).await;
    assert_eq!(
        listed(&h, "mtg").await,
        [
            t("First", "q=sol", 1),
            t("Bulk", "view=bulk", 2),
            t("DMU foils", "set=DMU&foil=1", 3)
        ]
    );
    let (s, body) = h.get_raw(&format!("{URL}?game=pokemon"), true).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{body}");
    let (s, body) = h
        .send(
            "PATCH",
            &format!("{URL}{b}/"),
            Some(json!({"position": 1, "name": "Foils"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["view"]["position"], 1);
    assert_eq!(body["messages"][0]["text"], "View “Foils” saved.");
    assert_eq!(
        listed(&h, "mtg").await,
        [
            t("Foils", "set=DMU&foil=1", 1),
            t("First", "q=sol", 2),
            t("Bulk", "view=bulk", 3)
        ]
    );
    let (s, body) = h.send("DELETE", &format!("{URL}{a}/"), None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["messages"][0]["text"], "View “Bulk” deleted.");
    let ps: Vec<i64> = listed(&h, "mtg").await.iter().map(|v| v.2).collect();
    assert_eq!(ps, [1, 2]);
    let (s, _) = h.send("POST", URL, Some(json!({"name": " "}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = h.send("DELETE", &format!("{URL}{a}/"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = h
        .send("PATCH", &format!("{URL}999/"), Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn old_below_trend_query_is_answered_as_below_market() {
    let h = harness().await;
    h.db.with(|c| {
        c.execute(
            "INSERT INTO saved_view(name, query, position, created_at) VALUES ('Under', 'view=below_trend&foil=1', 1, 'x')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        listed(&h, "mtg").await,
        [t("Under", "view=below_market&foil=1", 1)]
    );
    create(&h, "Again", "?view=below_trend", json!({})).await;
    let stored: String =
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT query FROM saved_view WHERE name = 'Again'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(stored, "view=below_market");
}

#[tokio::test]
async fn page_and_game_are_dropped() {
    let h = harness().await;
    create(&h, "V", "view=bulk&page=3&game=mtg&set=DMU", json!({})).await;
    assert_eq!(listed(&h, "mtg").await, [t("V", "view=bulk&set=DMU", 1)]);
}

#[tokio::test]
async fn query_over_500_chars_is_a_field_error() {
    let h = harness().await;
    let long = format!("q={}", "a".repeat(499));
    assert_eq!(long.len(), 501);
    let (s, body) = h
        .send("POST", URL, Some(json!({"name": "V", "query": long})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["query"][0],
        "Ensure this value has at most 500 characters (it has 501)."
    );
    let (s, body) = h
        .send(
            "POST",
            URL,
            Some(json!({"name": "n".repeat(61), "query": ""})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(body["name"][0].as_str().unwrap().contains("at most 60"));
    assert!(listed(&h, "mtg").await.is_empty());
    // exactly 500 is fine
    let ok = format!("q={}", "a".repeat(498));
    create(&h, "V", &ok, json!({})).await;
}

#[tokio::test]
async fn delete_renumbers() {
    let h = harness().await;
    create(&h, "A", "q=a", json!({})).await;
    let b = create(&h, "B", "q=b", json!({})).await;
    create(&h, "C", "q=c", json!({})).await;
    h.send("DELETE", &format!("{URL}{b}/"), None).await;
    assert_eq!(
        listed(&h, "mtg").await,
        [t("A", "q=a", 1), t("C", "q=c", 2)]
    );
}

#[tokio::test]
async fn patch_keeps_absent_fields_and_validates_position() {
    let h = harness().await;
    let a = create(&h, "A", "q=a", json!({})).await;
    create(&h, "B", "q=b", json!({})).await;
    let (s, _) = h
        .send("PATCH", &format!("{URL}{a}/"), Some(json!({"name": "A2"})))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        listed(&h, "mtg").await,
        [t("A2", "q=a", 1), t("B", "q=b", 2)]
    );
    // a position past the end clamps to last
    h.send(
        "PATCH",
        &format!("{URL}{a}/"),
        Some(json!({"position": 99})),
    )
    .await;
    assert_eq!(
        listed(&h, "mtg").await,
        [t("B", "q=b", 1), t("A2", "q=a", 2)]
    );
    let (s, body) = h
        .send("PATCH", &format!("{URL}{a}/"), Some(json!({"position": 0})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["position"][0],
        "Ensure this value is greater than or equal to 1."
    );
    let (s, body) = h
        .send("PATCH", &format!("{URL}{a}/"), Some(json!({"name": " "})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(body["name"][0], "This field is required.");
}
