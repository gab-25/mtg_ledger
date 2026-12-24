mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const THOUGHTSEIZE: &str = "mtg:2xm:107";
const PLAYMAT: &str = "mtg:sealed:dmu-playmat";

/// The stock of the Django test: A1 x4 (with a row), B2 x3 (no row), one copy nowhere.
async fn stock(h: &Harness) {
    for (printing, qty, loc) in [
        (SHEOLDRED, 4, "A1"),
        (THOUGHTSEIZE, 3, "B2"),
        (PLAYMAT, 1, ""),
    ] {
        let (s, b) = h
            .add(printing, json!({"quantity": qty, "location": loc}))
            .await;
        assert!(s.is_success(), "{b}");
    }
}

async fn add(h: &Harness, body: Value) -> (StatusCode, Value) {
    h.send("POST", "/api/locations/", Some(body)).await
}

async fn rows(h: &Harness, query: &str) -> Vec<Value> {
    let (status, body) = h.get_raw(&format!("/api/locations/?{query}"), true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["results"].as_array().unwrap().clone()
}

fn item_locations(h: &Harness) -> Vec<String> {
    h.db.with(|c| {
        let mut stmt = c.prepare("SELECT location FROM collection_item ORDER BY id")?;
        let v = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(v)
    })
    .unwrap()
}

#[tokio::test]
async fn used_free_and_unregistered_codes() {
    let h = harness().await;
    stock(&h).await;
    let (status, body) = add(&h, json!({"code": "A1", "capacity": 5, "note": "red box"})).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["messages"][0]["text"], "Location A1 added.");
    assert!(body["id"].is_i64());
    assert_eq!(
        add(&h, json!({"code": "C3", "capacity": 100})).await.0,
        StatusCode::CREATED
    );
    let got: Vec<_> = rows(&h, "")
        .await
        .iter()
        .map(|r| {
            (
                r["code"].clone(),
                r["capacity"].clone(),
                r["used"].clone(),
                r["free"].clone(),
                r["note"].clone(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (json!("A1"), json!(5), json!(4), json!(1), json!("red box")),
            (json!("B2"), Value::Null, json!(3), Value::Null, json!("")),
            (json!("C3"), json!(100), json!(0), json!(100), json!("")),
        ]
    );
    assert!(rows(&h, "").await[1]["id"].is_null());
}

#[tokio::test]
async fn free_can_be_negative() {
    let h = harness().await;
    stock(&h).await;
    add(&h, json!({"code": "A1", "capacity": 3})).await;
    assert_eq!(rows(&h, "").await[0]["free"], -1);
}

#[tokio::test]
async fn duplicate_code_is_a_field_error() {
    let h = harness().await;
    assert_eq!(add(&h, json!({"code": "A1"})).await.0, StatusCode::CREATED);
    let (status, body) = add(&h, json!({"code": " A1 "})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"code": ["You already have a location A1."]}));
    assert_eq!(rows(&h, "").await.len(), 1);
}

#[tokio::test]
async fn form_errors() {
    let h = harness().await;
    let (_, body) = add(&h, json!({})).await;
    assert_eq!(body, json!({"code": ["This field is required."]}));
    let (_, body) = add(&h, json!({"code": "  "})).await;
    assert_eq!(body, json!({"code": ["This field is required."]}));
    let (_, body) = add(
        &h,
        json!({"code": "x".repeat(41), "capacity": -1, "note": "n".repeat(201)}),
    )
    .await;
    assert_eq!(
        body,
        json!({
            "code": ["Ensure this value has at most 40 characters (it has 41)."],
            "capacity": ["Ensure this value is greater than or equal to 0."],
            "note": ["Ensure this value has at most 200 characters (it has 201)."],
        })
    );
    let (_, body) = add(&h, json!({"code": "A", "capacity": "many"})).await;
    assert_eq!(body, json!({"capacity": ["Enter a whole number."]}));
    // an empty capacity is no limit, zero is a full box
    assert_eq!(
        add(&h, json!({"code": "A", "capacity": ""})).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        add(&h, json!({"code": "B", "capacity": 0})).await.0,
        StatusCode::CREATED
    );
    let got = rows(&h, "").await;
    assert_eq!(
        (got[0]["capacity"].clone(), got[1]["capacity"].clone()),
        (Value::Null, json!(0))
    );
}

#[tokio::test]
async fn rename_moves_items_with_the_old_code() {
    let h = harness().await;
    for (printing, loc) in [
        (SHEOLDRED, "A3·12"),
        (THOUGHTSEIZE, "B2"),
        (PLAYMAT, "A3·12"),
    ] {
        h.add(printing, json!({"location": loc})).await;
    }
    let (_, body) = add(&h, json!({"code": "A3·12", "capacity": 10})).await;
    let pk = body["id"].as_i64().unwrap();
    let (status, body) = h
        .send(
            "PATCH",
            &format!("/api/locations/{pk}/"),
            Some(json!({"code": "A3 · 13"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"][0]["text"], "Location A3 · 13 saved.");
    assert_eq!(item_locations(&h), ["A3 · 13", "B2", "A3 · 13"]);
    let got = rows(&h, "").await;
    assert_eq!(
        (
            got[0]["code"].clone(),
            got[0]["capacity"].clone(),
            got[0]["used"].clone()
        ),
        (json!("A3 · 13"), json!(10), json!(2))
    );
}

#[tokio::test]
async fn patch_keeps_what_is_left_out() {
    let h = harness().await;
    let (_, body) = add(&h, json!({"code": "A1", "capacity": 10, "note": "box"})).await;
    let url = format!("/api/locations/{}/", body["id"]);
    let (status, _) = h.send("PATCH", &url, Some(json!({"capacity": 20}))).await;
    assert_eq!(status, StatusCode::OK);
    let got = &rows(&h, "").await[0];
    assert_eq!(
        (
            got["code"].clone(),
            got["capacity"].clone(),
            got["note"].clone()
        ),
        (json!("A1"), json!(20), json!("box"))
    );
    // renaming onto another location is refused, and nothing changes
    add(&h, json!({"code": "B2"})).await;
    let (status, body) = h.send("PATCH", &url, Some(json!({"code": "B2"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"code": ["You already have a location B2."]}));
    // a capacity of null removes the limit
    h.send("PATCH", &url, Some(json!({"capacity": null}))).await;
    assert!(rows(&h, "").await[0]["capacity"].is_null());
    let (status, _) = h
        .send("PATCH", "/api/locations/999/", Some(json!({"note": "x"})))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_keeps_item_text() {
    let h = harness().await;
    h.add(SHEOLDRED, json!({"location": "A1"})).await;
    let (_, body) = add(&h, json!({"code": "A1", "capacity": 10})).await;
    let url = format!("/api/locations/{}/", body["id"]);
    let (status, body) = h.send("DELETE", &url, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["messages"][0]["text"], "Location A1 deleted.");
    assert_eq!(item_locations(&h), ["A1"]);
    let got = rows(&h, "").await;
    assert_eq!(got.len(), 1);
    assert!(got[0]["id"].is_null() && got[0]["capacity"].is_null());
    assert_eq!(h.send("DELETE", &url, None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ordering_and_filters() {
    let h = harness().await;
    stock(&h).await;
    add(&h, json!({"code": "A1", "capacity": 5, "note": "Red"})).await;
    add(&h, json!({"code": "C3", "capacity": 100})).await;
    let codes = |v: Vec<Value>| {
        v.iter()
            .map(|r| r["code"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(codes(rows(&h, "ordering=-used").await), ["A1", "B2", "C3"]);
    assert_eq!(codes(rows(&h, "ordering=used").await), ["C3", "B2", "A1"]);
    // rows without a value come last either way
    assert_eq!(
        codes(rows(&h, "ordering=-capacity").await),
        ["C3", "A1", "B2"]
    );
    assert_eq!(
        codes(rows(&h, "ordering=capacity").await),
        ["A1", "C3", "B2"]
    );
    assert_eq!(codes(rows(&h, "ordering=-code").await), ["C3", "B2", "A1"]);
    assert_eq!(codes(rows(&h, "ordering=bogus").await), ["A1", "B2", "C3"]);
    assert_eq!(codes(rows(&h, "code=b").await), ["B2"]);
    assert_eq!(codes(rows(&h, "note=red").await), ["A1"]);
    assert_eq!(codes(rows(&h, "used_min=3&used_max=3").await), ["B2"]);
    assert_eq!(codes(rows(&h, "free_min=2").await), ["C3"]);
    assert_eq!(
        codes(rows(&h, "capacity_max=nope").await),
        ["A1", "B2", "C3"]
    );
}

#[tokio::test]
async fn suggest() {
    let h = harness().await;
    stock(&h).await;
    for (code, cap) in [("A1", 5), ("C3", 7), ("D4", 7)] {
        add(&h, json!({"code": code, "capacity": cap})).await;
    }
    // A1 has 1 free, C3 and D4 have 7 (ties by code); B2 has no capacity
    let hr = &h;
    let get = |q: &'static str| async move {
        hr.get_raw(&format!("/api/locations/suggest/{q}"), true)
            .await
    };
    assert_eq!(get("").await.1, json!({"code": "C3"}));
    assert_eq!(get("?copies=7").await.1, json!({"code": "C3"}));
    assert_eq!(get("?copies=8").await.1, json!({"code": null}));
    assert_eq!(
        get("?copies=99999999999999999999").await.1,
        json!({"code": null})
    );
    let (status, body) = get("?copies=x").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"copies": ["A whole number."]}));
    let (status, body) = get("?copies=0").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"copies": ["At least 1."]}));
}

#[tokio::test]
async fn locations_need_the_session() {
    let h = harness().await;
    assert_eq!(
        h.get_raw("/api/locations/", false).await.0,
        StatusCode::FORBIDDEN
    );
}
