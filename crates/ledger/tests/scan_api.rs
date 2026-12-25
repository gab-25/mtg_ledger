//! The scan API (`/api/scan/`): ported from CardLedger's `test_scan.py`, `test_scan_api.py` and
//! `test_recognition_vision.py`, on the golden vision fixtures (`tests/fixtures/vision`).

mod common;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use common::http::{harness, Harness};
use http_body_util::BodyExt;
use ledger::scan::recognition::{match_outcome, same_name, Match, Reason};
use ledger::vision::recognize::{Outcome, OutcomeKind};
use serde_json::{json, Value};
use std::path::PathBuf;
use tower::ServiceExt;

const COUNTERSPELL: &str = "mtg:dmr:45";
const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
const NIL_UUID: &str = "00000000-0000-0000-0000-000000000000";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vision")
}

fn photo(name: &str) -> Vec<u8> {
    std::fs::read(fixtures().join("photos").join(name)).unwrap()
}

fn json_file(name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(fixtures().join(name)).unwrap()).unwrap()
}

/// The printings of the vision fixtures (sets `aaa` and `bbb`), with the ids the golden index holds.
fn seed_vision_catalog(h: &Harness) {
    let catalog = json_file("catalog.json");
    h.db.with(|c| {
        for set in catalog["sets"].as_array().unwrap() {
            common::expansion(
                c,
                set["code"].as_str().unwrap(),
                set["name"].as_str().unwrap(),
                None,
            );
        }
        for row in catalog["rows"].as_array().unwrap() {
            if row["kind"] != "card" {
                continue;
            }
            let name = row["name"].as_str().unwrap();
            c.execute(
                "INSERT INTO printing(id, expansion_code, kind, name, search_text, number, number_key, rarity, \
                 image_url, image_large_url) VALUES (?1, ?2, 'card', ?3, ?4, ?5, ?5, 'common', 'x', 'x')",
                rusqlite::params![
                    row["id"].as_str().unwrap(),
                    row["set_code"].as_str().unwrap(),
                    name,
                    ledger::text::search_text(name),
                    row["number"].as_str().unwrap()
                ],
            )?;
        }
        Ok(())
    })
    .unwrap();
}

/// Stores a fixture index as the app's recognition index.
fn give_index(h: &Harness, file: &str) {
    let dir = h.data_dir.join("vision");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fixtures().join(file), dir.join("mtg.bin")).unwrap();
}

/// A harness with the fixture catalog and the confirm-only index (the app's own).
async fn scanner() -> Harness {
    let h = harness().await;
    seed_vision_catalog(&h);
    give_index(&h, "index.bin");
    h
}

/// A harness whose index may answer without confirmation (`confirm_only = false`).
async fn open_scanner() -> Harness {
    let h = harness().await;
    seed_vision_catalog(&h);
    give_index(&h, "index_open.bin");
    h
}

async fn get(h: &Harness, uri: &str) -> (StatusCode, Value) {
    h.get_raw(uri, true).await
}

async fn post(h: &Harness, uri: &str, body: Value) -> (StatusCode, Value) {
    h.send("POST", uri, Some(body)).await
}

async fn patch(h: &Harness, uri: &str, body: Value) -> (StatusCode, Value) {
    h.send("PATCH", uri, Some(body)).await
}

async fn expansion_id(h: &Harness, code: &str) -> i64 {
    let (_, setup) = get(h, "/api/scan/setup/").await;
    setup["expansions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["code"] == code)
        .unwrap()["id"]
        .as_i64()
        .unwrap()
}

/// Starts a session on an expansion (a code, or None for every one); returns its uuid.
async fn start_in(h: &Harness, code: Option<&str>, extra: Value) -> String {
    let id = match code {
        Some(code) => json!(expansion_id(h, code).await),
        None => Value::Null,
    };
    let mut body = json!({"expansion_id": id, "condition": "NM"});
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    let (status, body) = post(h, "/api/scan/sessions/", body).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["session"]["uuid"].as_str().unwrap().to_owned()
}

async fn start(h: &Harness) -> String {
    start_in(h, None, json!({})).await
}

/// `POST …/captures/` with a `frame` file and, when given, a `capture_id`.
async fn upload(
    h: &Harness,
    uuid: &str,
    capture_id: Option<&str>,
    frame: Option<&[u8]>,
) -> (StatusCode, Value) {
    let csrf = h
        .cookie
        .split("; ")
        .find_map(|c| c.strip_prefix("csrftoken="))
        .unwrap()
        .to_owned();
    let mut body = Vec::new();
    if let Some(id) = capture_id {
        body.extend_from_slice(
            format!("--XB\r\nContent-Disposition: form-data; name=\"capture_id\"\r\n\r\n{id}\r\n")
                .as_bytes(),
        );
    }
    if let Some(frame) = frame {
        body.extend_from_slice(
            b"--XB\r\nContent-Disposition: form-data; name=\"frame\"; filename=\"card.jpg\"\r\n\
              Content-Type: image/jpeg\r\n\r\n",
        );
        body.extend_from_slice(frame);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b"--XB--\r\n");
    let req = Request::post(format!("/api/scan/sessions/{uuid}/captures/"))
        .header(header::COOKIE, &h.cookie)
        .header("x-csrftoken", csrf)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=XB")
        .body(Body::from(body))
        .unwrap();
    let res = h.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn capture(h: &Harness, uuid: &str, id: &str, name: &str) -> (StatusCode, Value) {
    upload(h, uuid, Some(id), Some(&photo(name))).await
}

fn count(h: &Harness, sql: &str) -> i64 {
    h.db.with(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}

fn assert_error(res: &(StatusCode, Value), status: StatusCode, code: &str) {
    assert_eq!(res.0, status, "{}", res.1);
    assert_eq!(res.1["code"], code, "{}", res.1);
    assert!(res.1["detail"].is_string());
}

fn assert_invalid(res: &(StatusCode, Value), fields: &[&str]) {
    assert_eq!(res.0, StatusCode::BAD_REQUEST, "{}", res.1);
    let mut got: Vec<&String> = res.1.as_object().unwrap().keys().collect();
    got.sort();
    let mut want: Vec<String> = fields.iter().map(|f| f.to_string()).collect();
    want.sort();
    assert_eq!(got, want.iter().collect::<Vec<_>>(), "{}", res.1);
}

/// A manual add of a printing; returns the body.
async fn manual(h: &Harness, uuid: &str, printing: &str, language: &str, foil: bool) -> Value {
    let (status, body) = post(
        h,
        &format!("/api/scan/sessions/{uuid}/manual/"),
        json!({"printing_id": printing, "language": language, "foil": foil}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

// ---- setup and sessions ----

#[tokio::test]
async fn setup_lists_expansions_and_choices() {
    let h = harness().await;
    let (status, body) = get(&h, "/api/scan/setup/").await;
    assert_eq!(status, StatusCode::OK);
    let dmr = expansion_id(&h, "dmr").await;
    assert!(body["expansions"]
        .as_array()
        .unwrap()
        .contains(&json!({"id": dmr, "code": "dmr", "name": "Dominaria Remastered"})));
    assert!(body["conditions"]
        .as_array()
        .unwrap()
        .contains(&json!({"code": "NM", "label": "Near Mint"})));
    assert!(body["languages"]
        .as_array()
        .unwrap()
        .contains(&json!({"code": "IT", "label": "Italian"})));
    assert_eq!(
        body["defaults"],
        json!({"expansion_id": null, "condition": "NM", "language": "EN"})
    );
    // the harness has a catalog but no recognition index yet
    assert_eq!(body["missing"].as_array().unwrap().len(), 1);
    assert_eq!(body["warnings"], json!([]));
}

#[tokio::test]
async fn setup_with_an_index_has_nothing_missing() {
    let h = scanner().await;
    let (_, body) = get(&h, "/api/scan/setup/").await;
    assert_eq!(
        (&body["missing"], &body["warnings"]),
        (&json!([]), &json!([]))
    );
}

#[tokio::test]
async fn setup_without_an_index_says_the_catalog_update_builds_it() {
    let h = harness().await;
    seed_vision_catalog(&h);
    let (_, body) = get(&h, "/api/scan/setup/").await;
    let missing = body["missing"].as_array().unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(
        missing[0],
        json!({"message": "Card recognition is not available until the catalog update builds it: run \"Update catalog\". You can still add cards by name.", "url": ""})
    );
}

#[tokio::test]
async fn setup_defaults_follow_the_last_session() {
    let h = harness().await;
    start_in(
        &h,
        Some("dmr"),
        json!({"condition": "EX", "language": "it"}),
    )
    .await;
    let dmr = expansion_id(&h, "dmr").await;
    let (_, body) = get(&h, "/api/scan/setup/").await;
    assert_eq!(
        body["defaults"],
        json!({"expansion_id": dmr, "condition": "EX", "language": "IT"})
    );
}

#[tokio::test]
async fn setup_with_an_empty_catalog_says_so() {
    let h = harness().await;
    h.db.with(|c| {
        c.execute("DELETE FROM printing", [])?;
        c.execute("DELETE FROM expansion", [])?;
        Ok(())
    })
    .unwrap();
    let (_, body) = get(&h, "/api/scan/setup/").await;
    let missing = body["missing"].as_array().unwrap();
    assert_eq!(missing.len(), 1);
    assert!(missing[0]["message"]
        .as_str()
        .unwrap()
        .starts_with("The card catalog is empty"));
    assert_eq!(missing[0]["url"], "");
}

#[tokio::test]
async fn session_creation_and_validation() {
    let h = harness().await;
    let dmr = expansion_id(&h, "dmr").await;
    let (status, body) = post(
        &h,
        "/api/scan/sessions/",
        json!({"expansion_id": dmr, "condition": "EX", "language": "IT"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let session = &body["session"];
    assert_eq!(session["expansion"]["code"], "dmr");
    assert_eq!(
        (
            &session["status"],
            &session["game"],
            &session["count"],
            &session["default_condition"],
            &session["default_language"],
            &session["lot"],
            &session["last_line"],
            &body["warnings"]
        ),
        (
            &json!("open"),
            &json!("mtg"),
            &json!(0),
            &json!("EX"),
            &json!("IT"),
            &Value::Null,
            &Value::Null,
            &json!([])
        )
    );
    // every default
    let (status, body) = post(&h, "/api/scan/sessions/", json!({})).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["session"]["expansion"], Value::Null);
    assert_eq!(
        (
            &body["session"]["default_condition"],
            &body["session"]["default_language"]
        ),
        (&json!("NM"), &json!("EN"))
    );
    for (bad, field) in [
        (json!({"language": "KL"}), "language"),
        (json!({"condition": "XX"}), "condition"),
        (json!({"expansion_id": 999999}), "expansion_id"),
        (json!({"lot": "PL-9999"}), "lot"),
    ] {
        let res = post(&h, "/api/scan/sessions/", bad).await;
        assert_invalid(&res, &[field]);
    }
}

#[tokio::test]
async fn session_lot_is_checked_and_can_be_changed() {
    let h = harness().await;
    h.db.with(|c| {
        c.execute(
            "INSERT INTO purchase_lot(number, code, bought_on, created_at) VALUES (1, 'PL-0001', '2024-01-01', 't')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let res = post(&h, "/api/scan/sessions/", json!({"lot": "nope"})).await;
    assert_eq!(res.1["lot"], json!(["Unknown purchase lot 'nope'."]));
    let uuid = start_in(&h, None, json!({"lot": "pl-0001"})).await;
    let (_, body) = get(&h, &format!("/api/scan/sessions/{uuid}/")).await;
    assert_eq!(body["session"]["lot"], "PL-0001");
    let (status, body) = patch(
        &h,
        &format!("/api/scan/sessions/{uuid}/"),
        json!({"lot": ""}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["session"]["lot"], Value::Null);
    let (_, body) = patch(
        &h,
        &format!("/api/scan/sessions/{uuid}/"),
        json!({"lot": "PL-0001"}),
    )
    .await;
    assert_eq!(body["session"]["lot"], "PL-0001");
    assert_invalid(
        &patch(
            &h,
            &format!("/api/scan/sessions/{uuid}/"),
            json!({"lot": "PL-7"}),
        )
        .await,
        &["lot"],
    );
}

#[tokio::test]
async fn session_detail_shows_the_last_line() {
    let h = harness().await;
    let uuid = start_in(&h, Some("dmr"), json!({})).await;
    let url = format!("/api/scan/sessions/{uuid}/");
    assert_eq!(get(&h, &url).await.1["session"]["last_line"], Value::Null);
    manual(&h, &uuid, COUNTERSPELL, "EN", false).await;
    let (_, body) = get(&h, &url).await;
    let session = &body["session"];
    assert_eq!(session["count"], 1);
    let line = &session["last_line"];
    assert_eq!(line["printing"]["id"], COUNTERSPELL);
    assert_eq!(line["printing"]["expansion"]["code"], "dmr");
    assert_eq!(
        (&line["language"], &line["condition"]),
        (&json!("EN"), &json!("NM"))
    );
    assert_eq!(
        line["printing"]["image_url"],
        "/api/images/mtg:dmr:45/normal"
    );
    for gone in ["price", "for_sale", "listed"] {
        assert!(line.get(gone).is_none());
    }
}

#[tokio::test]
async fn saved_session_is_still_readable_and_unknown_is_404() {
    let h = harness().await;
    let uuid = start(&h).await;
    h.db.with(|c| Ok(c.execute("UPDATE scan_session SET status = 'saved'", [])?))
        .unwrap();
    let (_, body) = get(&h, &format!("/api/scan/sessions/{uuid}/")).await;
    assert_eq!(body["session"]["status"], "saved");
    assert_error(
        &get(&h, &format!("/api/scan/sessions/{NIL_UUID}/")).await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
    assert_error(
        &get(&h, "/api/scan/sessions/not-a-uuid/").await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
}

#[tokio::test]
async fn session_list_is_open_sessions_by_recent_activity_capped() {
    let h = harness().await;
    assert_eq!(get(&h, "/api/scan/sessions/").await.1["results"], json!([]));
    let older = start(&h).await;
    let newer = start(&h).await;
    let saved = start(&h).await;
    h.db.with(|c| {
        c.execute(
            "UPDATE scan_session SET status = 'saved' WHERE uuid = ?1",
            [&saved],
        )?;
        c.execute(
            "UPDATE scan_session SET updated_at = '2024-01-01T00:00:00.000000+00:00' WHERE uuid = ?1",
            [&older],
        )?;
        c.execute(
            "UPDATE scan_session SET updated_at = '2024-01-02T00:00:00.000000+00:00' WHERE uuid = ?1",
            [&newer],
        )?;
        Ok(())
    })
    .unwrap();
    let uuids = |body: &Value| -> Vec<String> {
        body["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["uuid"].as_str().unwrap().to_owned())
            .collect()
    };
    let (_, body) = get(&h, "/api/scan/sessions/?game=mtg").await;
    assert_eq!(uuids(&body), [newer.clone(), older.clone()]);
    assert!(body["results"][0]["created_at"].is_string());
    // a card scanned in the older one is activity
    manual(&h, &older, COUNTERSPELL, "EN", false).await;
    let (_, body) = get(&h, "/api/scan/sessions/").await;
    assert_eq!(uuids(&body), [older.clone(), newer.clone()]);
    let item = &body["results"][0];
    assert_eq!(
        (&item["count"], &item["status"]),
        (&json!(1), &json!("open"))
    );
    assert_eq!(item["last_line"]["printing"]["id"], COUNTERSPELL);
    assert!(item.get("phone_url").is_none());
    for _ in 0..12 {
        start(&h).await;
    }
    assert_eq!(
        get(&h, "/api/scan/sessions/").await.1["results"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
    assert_error(
        &get(&h, "/api/scan/sessions/?game=pokemon").await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
}

#[tokio::test]
async fn discarding_a_session_removes_its_cards_and_captures() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    assert_eq!(
        capture(&h, &uuid, "c1", "c01_a0_bg1.png").await.1["result"],
        "added"
    );
    let (status, _) = h
        .send("DELETE", &format!("/api/scan/sessions/{uuid}/"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for table in ["scan_session", "scan_line", "scan_capture"] {
        assert_eq!(
            count(&h, &format!("SELECT COUNT(*) FROM {table}")),
            0,
            "{table}"
        );
    }
    assert_eq!(get(&h, "/api/scan/sessions/").await.1["results"], json!([]));
    assert_error(
        &h.send("DELETE", &format!("/api/scan/sessions/{uuid}/"), None)
            .await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
}

#[tokio::test]
async fn a_saved_session_cannot_be_discarded() {
    let h = harness().await;
    let uuid = start(&h).await;
    h.db.with(|c| Ok(c.execute("UPDATE scan_session SET status = 'saved'", [])?))
        .unwrap();
    let res = h
        .send("DELETE", &format!("/api/scan/sessions/{uuid}/"), None)
        .await;
    assert_error(&res, StatusCode::CONFLICT, "closed");
    assert_eq!(res.1["detail"], "This scan session was already saved.");
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_session"), 1);
}

// ---- captures ----

#[tokio::test]
async fn confirm_only_index_asks_for_confirmation_and_keeps_the_frame() {
    let h = scanner().await;
    let uuid = start(&h).await;
    let (status, body) = capture(&h, &uuid, "c1", "c01_a0_bg1.png").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (&body["result"], &body["message"]),
        (&json!("confirm"), &json!("Which one is it?"))
    );
    assert_eq!(body["count"], 1);
    let line = &body["line"];
    assert_eq!(line["needs_confirmation"], true);
    assert_eq!(line["printing"], Value::Null);
    assert_eq!(line["read_name"], "Card 01");
    assert_eq!(
        (&line["language"], &line["foil"], &line["condition"]),
        (&json!("EN"), &json!(false), &json!("NM"))
    );
    let candidates = line["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0]["id"], "mtg:aaa:001");
    assert_eq!(candidates[0]["matches_name"], true);
    assert_eq!(candidates[0]["expansion"]["code"], "aaa");
    let url = line["frame_url"].as_str().unwrap();
    assert_eq!(
        url,
        format!(
            "/api/scan/lines/{}/frame.jpg",
            line["uuid"].as_str().unwrap()
        )
    );
    let (status, headers, bytes) = h.get_bytes(url, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(bytes.as_ref(), photo("c01_a0_bg1.png").as_slice());
}

#[tokio::test]
async fn open_index_adds_certain_cards_and_merges_copies() {
    let h = open_scanner().await;
    let uuid = start_in(&h, Some("aaa"), json!({"language": "IT"})).await;
    let (status, body) = capture(&h, &uuid, "a", "c01_a0_bg1.png").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (&body["result"], &body["message"]),
        (&json!("added"), &json!("Added · 1 copy"))
    );
    let line = &body["line"];
    assert_eq!(line["printing"]["id"], "mtg:aaa:001");
    assert_eq!(
        (
            &line["language"],
            &line["foil"],
            &line["needs_confirmation"]
        ),
        (&json!("IT"), &json!(false), &json!(false))
    );
    assert_eq!(line["frame_url"], Value::Null);
    let (_, body) = capture(&h, &uuid, "b", "c01_a0_bg1.png").await;
    assert_eq!(
        (&body["message"], &body["count"]),
        (&json!("Added · 2 copies"), &json!(2))
    );
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 1);
    assert_eq!(count(&h, "SELECT quantity FROM scan_line"), 2);
}

/// Every fixture photo through the API gives what `recognize` gives (the golden `expected.json`).
#[tokio::test]
async fn photos_are_recognised_as_the_reference_does() {
    let expected = json_file("expected.json");
    for (file, mode, locked) in [
        ("index.bin", "confirm_nolock", false),
        ("index_open.bin", "open_lock", true),
    ] {
        let h = harness().await;
        seed_vision_catalog(&h);
        give_index(&h, file);
        for (name, info) in expected["photos"].as_object().unwrap() {
            let Some(want) = info["recognize"].get(mode) else {
                continue;
            };
            let lock = info["set_lock"].as_str().filter(|_| locked);
            let uuid = start_in(&h, lock, json!({})).await;
            let ext = if name == "jpeg_q70" { "jpg" } else { "png" };
            let (status, body) = capture(&h, &uuid, "x", &format!("{name}.{ext}")).await;
            assert_eq!(status, StatusCode::OK, "{name}: {body}");
            let ids: Vec<&str> = body["line"]["candidates"]
                .as_array()
                .map(|c| c.iter().map(|p| p["id"].as_str().unwrap()).collect())
                .unwrap_or_default();
            let want_ids: Vec<&str> = want["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            match want["outcome"].as_str().unwrap() {
                "no_card" => assert_eq!(body["result"], "no_card", "{name} {mode}"),
                "ok" => {
                    assert_eq!(body["result"], "added", "{name} {mode}");
                    assert_eq!(
                        body["line"]["printing"]["id"], want["product_id"],
                        "{name} {mode}"
                    );
                }
                _ => {
                    assert_eq!(body["result"], "confirm", "{name} {mode}");
                    assert_eq!(ids, want_ids, "{name} {mode}");
                }
            }
        }
    }
}

#[tokio::test]
async fn capture_without_an_index_says_recognition_is_not_available() {
    let h = harness().await;
    seed_vision_catalog(&h);
    let uuid = start(&h).await;
    let res = capture(&h, &uuid, "noindex", "c01_a0_bg1.png").await;
    assert_error(&res, StatusCode::SERVICE_UNAVAILABLE, "service_missing");
    assert_eq!(
        res.1["detail"],
        "Card recognition is not available until the catalog update builds it: run \"Update catalog\". You can still add cards by name."
    );
    assert!(res.1.get("help_url").is_none());
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 0);
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_capture"), 0);
    // manual search still works without an index
    let body = manual(&h, &uuid, COUNTERSPELL, "EN", false).await;
    assert_eq!(body["count"], 1);
}

#[tokio::test]
async fn capture_with_an_empty_catalog_says_so() {
    let h = harness().await;
    let uuid = start(&h).await;
    h.db.with(|c| {
        c.execute("DELETE FROM printing", [])?;
        c.execute("DELETE FROM expansion", [])?;
        Ok(())
    })
    .unwrap();
    let res = upload(&h, &uuid, Some("x"), Some(b"abc")).await;
    assert_error(&res, StatusCode::SERVICE_UNAVAILABLE, "service_missing");
    assert!(res.1["detail"]
        .as_str()
        .unwrap()
        .starts_with("The card catalog is empty"));
}

#[tokio::test]
async fn a_frame_without_a_card_is_no_card_and_can_be_retried() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    for empty in ["empty_table.png", "hand.png"] {
        let (status, body) = capture(&h, &uuid, "retry", empty).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (
                &body["result"],
                &body["message"],
                &body["line"],
                &body["count"]
            ),
            (
                &json!("no_card"),
                &json!("No card in the picture — frame a card"),
                &Value::Null,
                &json!(0)
            )
        );
        assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_capture"), 0);
        assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 0);
    }
    let (_, body) = upload(&h, &uuid, Some("retry"), Some(b"not an image at all")).await;
    assert_eq!(body["result"], "no_card");
    let (_, body) = capture(&h, &uuid, "retry", "c01_a0_bg1.png").await;
    assert_eq!(
        (&body["result"], &body["count"]),
        (&json!("added"), &json!(1))
    );
}

#[tokio::test]
async fn same_capture_twice_is_recognised_once() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    let (_, first) = capture(&h, &uuid, "twice", "c01_a0_bg1.png").await;
    assert_eq!(first["result"], "added");
    // the second upload shows an empty table: recognised again it would be no_card
    let (status, second) = capture(&h, &uuid, "twice", "empty_table.png").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&second["result"], &second["count"]),
        (&json!("added"), &json!(1))
    );
    assert_eq!(second["line"]["uuid"], first["line"]["uuid"]);
    assert_eq!(count(&h, "SELECT quantity FROM scan_line"), 1);
    // a retry after a merge says what the merged line holds now
    capture(&h, &uuid, "b", "c01_a0_bg1.png").await;
    let (_, again) = capture(&h, &uuid, "b", "c01_a0_bg1.png").await;
    assert_eq!(
        (&again["count"], &again["message"]),
        (&json!(2), &json!("Added · 2 copies"))
    );
    assert_eq!(count(&h, "SELECT quantity FROM scan_line"), 2);
}

#[tokio::test]
async fn same_capture_twice_asks_confirmation_once() {
    let h = scanner().await;
    let uuid = start(&h).await;
    let (_, first) = capture(&h, &uuid, "twice", "c02_a15_bg2.png").await;
    let (_, second) = capture(&h, &uuid, "twice", "c02_a15_bg2.png").await;
    assert_eq!(
        (&first["result"], &second["result"]),
        (&json!("confirm"), &json!("confirm"))
    );
    assert_eq!(second["line"]["uuid"], first["line"]["uuid"]);
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 1);
}

#[tokio::test]
async fn a_capture_in_progress_is_busy() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    h.db.with(|c| {
        c.execute(
            "INSERT INTO scan_capture(session_id, capture_id, created_at) VALUES (1, 'busy', 't')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let (status, body) = capture(&h, &uuid, "busy", "c01_a0_bg1.png").await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["result"], "busy");
    assert!(body["message"]
        .as_str()
        .unwrap()
        .contains("Still recognising"));
    assert_eq!((&body["line"], &body["count"]), (&Value::Null, &json!(0)));
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 0);
}

#[tokio::test]
async fn simultaneous_uploads_of_one_capture_recognise_it_once() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    let frame = photo("c01_a0_bg1.png");
    let (a, b) = tokio::join!(
        upload(&h, &uuid, Some("same"), Some(&frame)),
        upload(&h, &uuid, Some("same"), Some(&frame))
    );
    let mut results = [a, b];
    results.sort_by_key(|r| r.0);
    // one is recognised (200 added); the other is busy (202) or, if it came after, the same line
    assert_eq!(results[0].0, StatusCode::OK, "{}", results[0].1);
    assert_eq!(results[0].1["result"], "added");
    assert!(matches!(
        results[1].1["result"].as_str(),
        Some("busy") | Some("added")
    ));
    assert_eq!(count(&h, "SELECT quantity FROM scan_line"), 1);
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_capture"), 1);
}

#[tokio::test]
async fn an_undone_capture_is_handled() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    let (_, body) = capture(&h, &uuid, "u", "c01_a0_bg1.png").await;
    let line = body["line"]["uuid"].as_str().unwrap();
    post(&h, &format!("/api/scan/lines/{line}/undo/"), json!({})).await;
    let (status, body) = capture(&h, &uuid, "u", "c01_a0_bg1.png").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            &body["result"],
            &body["message"],
            &body["line"],
            &body["count"]
        ),
        (
            &json!("handled"),
            &json!("Already handled"),
            &Value::Null,
            &json!(0)
        )
    );
}

#[tokio::test]
async fn capture_validates_the_frame() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    let res = upload(&h, &uuid, Some("x"), None).await;
    assert_invalid(&res, &["frame"]);
    assert_eq!(res.1["frame"], json!(["No file was submitted."]));
    assert_eq!(
        upload(&h, &uuid, Some("x"), Some(b"")).await.1["frame"],
        json!(["The submitted file is empty."])
    );
    for size in [MAX_FRAME_BYTES + 1, 4 * MAX_FRAME_BYTES] {
        let res = upload(&h, &uuid, Some("big"), Some(&vec![0xff; size])).await;
        assert_invalid(&res, &["frame"]);
        assert_eq!(
            res.1["frame"],
            json!(["The photo is too large — try again."]),
            "{size}"
        );
    }
    let long = "x".repeat(65);
    let res = upload(&h, &uuid, Some(&long), Some(b"abc")).await;
    assert_eq!(
        res.1["capture_id"],
        json!(["Ensure this field has no more than 64 characters."])
    );
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_capture"), 0);
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 0);
    // exactly the limit is accepted (and is not a card)
    let (status, body) = upload(&h, &uuid, Some("max"), Some(&vec![0xff; MAX_FRAME_BYTES])).await;
    assert_eq!(
        (status, &body["result"]),
        (StatusCode::OK, &json!("no_card"))
    );
    // no capture_id at all: recognised, not remembered
    let (_, body) = upload(&h, &uuid, None, Some(&photo("c01_a0_bg1.png"))).await;
    assert_eq!(body["result"], "added");
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_capture"), 0);
}

#[tokio::test]
async fn capture_needs_multipart_and_an_open_session() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    let res = post(
        &h,
        &format!("/api/scan/sessions/{uuid}/captures/"),
        json!({}),
    )
    .await;
    assert_error(
        &res,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "unsupported_media_type",
    );
    h.db.with(|c| Ok(c.execute("UPDATE scan_session SET status = 'saved'", [])?))
        .unwrap();
    assert_error(
        &capture(&h, &uuid, "x", "c01_a0_bg1.png").await,
        StatusCode::CONFLICT,
        "closed",
    );
    assert_error(
        &capture(&h, NIL_UUID, "x", "c01_a0_bg1.png").await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_capture"), 0);
}

/// Recognition runs in `spawn_blocking`: while a photo is being recognised, other requests are answered.
#[tokio::test]
async fn recognition_does_not_block_other_requests() {
    let h = open_scanner().await;
    let uuid = start(&h).await;
    let app = h.app.clone();
    let cookie = h.cookie.clone();
    let csrf = cookie
        .split("; ")
        .find_map(|c| c.strip_prefix("csrftoken="))
        .unwrap()
        .to_owned();
    let mut body =
        b"--XB\r\nContent-Disposition: form-data; name=\"frame\"; filename=\"f.jpg\"\r\n\r\n"
            .to_vec();
    body.extend_from_slice(&photo("noise_card8.png"));
    body.extend_from_slice(b"\r\n--XB--\r\n");
    let req = Request::post(format!("/api/scan/sessions/{uuid}/captures/"))
        .header(header::COOKIE, &cookie)
        .header("x-csrftoken", csrf)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=XB")
        .body(Body::from(body))
        .unwrap();
    let running = tokio::spawn(async move { app.oneshot(req).await.unwrap().status() });
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    let mut served_meanwhile = 0;
    while !running.is_finished() {
        let (status, _) = get(&h, "/api/scan/sessions/").await;
        assert_eq!(status, StatusCode::OK);
        if !running.is_finished() {
            served_meanwhile += 1;
        }
    }
    assert!(
        served_meanwhile >= 1,
        "no request was served while recognising"
    );
    assert_eq!(running.await.unwrap(), StatusCode::OK);
}

// ---- confirmation ----

/// A session with one line waiting for confirmation (the confirm-only index), the line's JSON.
async fn pending_line(h: &Harness) -> (String, Value) {
    let uuid = start(h).await;
    let (_, body) = capture(h, &uuid, "p", "c07_am10_bg7.png").await;
    assert_eq!(body["result"], "confirm", "{body}");
    (uuid, body["line"].clone())
}

#[tokio::test]
async fn uncertain_capture_then_confirm() {
    let h = scanner().await;
    let (uuid, line) = pending_line(&h).await;
    let ids: Vec<&str> = line["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&"mtg:bbb:007") && ids.contains(&"mtg:aaa:107"));
    assert_eq!(line["read_name"], "Card 07");
    assert_eq!(line["candidates"][0]["name"], "Card 07");
    let lines = line["uuid"].as_str().unwrap();
    let (status, body) = post(
        &h,
        &format!("/api/scan/lines/{lines}/confirm/"),
        json!({"printing_id": "mtg:aaa:107", "language": "IT", "condition": "EX", "foil": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let confirmed = &body["line"];
    assert_eq!(confirmed["needs_confirmation"], false);
    assert_eq!(
        (
            &confirmed["language"],
            &confirmed["condition"],
            &confirmed["foil"],
            &confirmed["frame_url"],
            &confirmed["printing"]["id"]
        ),
        (
            &json!("IT"),
            &json!("EX"),
            &json!(true),
            &Value::Null,
            &json!("mtg:aaa:107")
        )
    );
    assert_eq!(
        (&confirmed["candidates"], &body["count"]),
        (&json!([]), &json!(1))
    );
    assert_eq!(
        get(&h, &format!("/api/scan/lines/{lines}/frame.jpg"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // a confirmed line is returned unchanged
    let (_, again) = post(
        &h,
        &format!("/api/scan/lines/{lines}/confirm/"),
        json!({"printing_id": "mtg:aaa:001", "language": "EN"}),
    )
    .await;
    assert_eq!(again["line"], body["line"]);
    let (_, review) = get(&h, &format!("/api/scan/sessions/{uuid}/review/")).await;
    assert_eq!(
        (
            review["lines"].as_array().unwrap().len(),
            review["pending"].as_array().unwrap().len()
        ),
        (1, 0)
    );
}

#[tokio::test]
async fn confirming_into_an_existing_line_merges_it() {
    let h = scanner().await;
    let (uuid, line) = pending_line(&h).await;
    manual(&h, &uuid, "mtg:bbb:007", "EN", false).await;
    let lines = line["uuid"].as_str().unwrap();
    let (_, body) = post(
        &h,
        &format!("/api/scan/lines/{lines}/confirm/"),
        json!({"printing_id": "mtg:bbb:007", "language": "EN"}),
    )
    .await;
    assert_eq!(
        (&body["line"]["quantity"], &body["count"]),
        (&json!(2), &json!(2))
    );
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 1);
}

#[tokio::test]
async fn confirm_validates_card_and_language() {
    let h = scanner().await;
    let (_, line) = pending_line(&h).await;
    let url = format!(
        "/api/scan/lines/{}/confirm/",
        line["uuid"].as_str().unwrap()
    );
    assert_invalid(
        &post(&h, &url, json!({"printing_id": "mtg:bbb:007"})).await,
        &["language"],
    );
    assert_invalid(
        &post(&h, &url, json!({"language": "EN"})).await,
        &["printing_id"],
    );
    let res = post(
        &h,
        &url,
        json!({"printing_id": "mtg:bbb:999", "language": "IT"}),
    )
    .await;
    assert_invalid(&res, &["printing_id"]);
    assert_eq!(
        res.1["printing_id"],
        json!(["Invalid pk \"mtg:bbb:999\" - object does not exist."])
    );
    assert_invalid(
        &post(
            &h,
            &url,
            json!({"printing_id": "mtg:bbb:007", "language": "EN", "condition": "XX"}),
        )
        .await,
        &["condition"],
    );
    assert_eq!(count(&h, "SELECT needs_confirmation FROM scan_line"), 1);
}

#[tokio::test]
async fn save_is_blocked_while_cards_need_confirmation() {
    let h = scanner().await;
    let (uuid, _) = pending_line(&h).await;
    let res = post(&h, &format!("/api/scan/sessions/{uuid}/save/"), json!({})).await;
    assert_error(&res, StatusCode::CONFLICT, "blocked");
    assert_eq!(res.1["detail"], "Some cards still need confirmation.");
    let (_, review) = get(&h, &format!("/api/scan/sessions/{uuid}/review/")).await;
    assert_eq!(
        (
            review["pending"].as_array().unwrap().len(),
            review["lines"].as_array().unwrap().len()
        ),
        (1, 0)
    );
    assert_eq!(
        (&review["copies"], &review["unique"]),
        (&json!(1), &json!(0))
    );
}

// ---- search and manual ----

#[tokio::test]
async fn manual_search_finds_printings_by_name() {
    let h = harness().await;
    let uuid = start_in(&h, Some("dmr"), json!({})).await;
    let base = format!("/api/scan/sessions/{uuid}/search/");
    let (_, body) = get(&h, &format!("{base}?q=counter")).await;
    assert_eq!(body["where"], "dmr");
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    let mut keys: Vec<&String> = results[0].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "expansion",
            "id",
            "image_large_url",
            "image_url",
            "kind",
            "name",
            "number",
            "rarity",
            "variant"
        ]
    );
    assert_eq!(
        (
            &results[0]["id"],
            &results[0]["number"],
            &results[0]["variant"]
        ),
        (&json!(COUNTERSPELL), &json!("45"), &json!(""))
    );
    assert_eq!(body["warnings"], json!([]));
    // another set, then every set
    let (_, body) = get(&h, &format!("{base}?q=SHEOLDRED&set=dmu")).await;
    assert_eq!(
        (body["results"][0]["name"].as_str(), &body["where"]),
        (Some("Sheoldred, the Apocalypse"), &json!("dmu"))
    );
    let (_, body) = get(&h, &format!("{base}?q=counter&set=all")).await;
    assert_eq!(body["where"], Value::Null);
    assert_eq!(body["results"].as_array().unwrap().len(), 1);
    // the session's set when the one asked for is unknown; nothing for a blank query
    let (_, body) = get(&h, &format!("{base}?q=counter&set=zzz")).await;
    assert_eq!(body["where"], "dmr");
    assert_eq!(
        get(&h, &format!("{base}?q=%20")).await.1["results"],
        json!([])
    );
    let (_, body) = get(&h, &format!("{base}?q=a&set=all")).await;
    let n = body["results"].as_array().unwrap().len();
    assert!((2..=20).contains(&n), "{n}");
    // the search works on a saved session too
    h.db.with(|c| Ok(c.execute("UPDATE scan_session SET status = 'saved'", [])?))
        .unwrap();
    assert_eq!(
        get(&h, &format!("{base}?q=counter")).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn search_is_capped_at_twenty_and_ordered_by_name() {
    let h = harness().await;
    h.db.with(|c| {
        for n in 0..25 {
            common::printing(
                c,
                "dmr",
                &format!("{}", 500 + n),
                &format!("Zed {n:02}"),
                "card",
                "",
            );
        }
        Ok(())
    })
    .unwrap();
    let uuid = start(&h).await;
    let (_, body) = get(&h, &format!("/api/scan/sessions/{uuid}/search/?q=zed")).await;
    let names: Vec<&str> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 20);
    assert_eq!((names[0], names[19]), ("Zed 00", "Zed 19"));
    assert_eq!(body["where"], Value::Null);
}

#[tokio::test]
async fn manual_adds_validates_and_merges() {
    let h = harness().await;
    let uuid = start_in(&h, Some("dmr"), json!({"condition": "EX"})).await;
    let body = manual(&h, &uuid, "mtg:dmu:107", "EN", true).await;
    let line = &body["line"];
    assert_eq!(line["printing"]["id"], "mtg:dmu:107");
    assert_eq!(
        (
            &line["printing"]["kind"],
            &line["printing"]["number"],
            &line["printing"]["expansion"]["code"],
            &line["condition"],
            &line["foil"]
        ),
        (
            &json!("card"),
            &json!("107"),
            &json!("dmu"),
            &json!("EX"),
            &json!(true)
        )
    );
    let again = manual(&h, &uuid, "mtg:dmu:107", "EN", true).await;
    assert_eq!(
        (&again["line"]["quantity"], &again["count"]),
        (&json!(2), &json!(2))
    );
    let other = manual(&h, &uuid, "mtg:dmu:107", "EN", false).await;
    assert_eq!(
        (&other["line"]["quantity"], &other["count"]),
        (&json!(1), &json!(3))
    );
    let url = format!("/api/scan/sessions/{uuid}/manual/");
    let res = post(
        &h,
        &url,
        json!({"printing_id": "mtg:dmu:999", "language": "EN"}),
    )
    .await;
    assert_invalid(&res, &["printing_id"]);
    assert_invalid(
        &post(&h, &url, json!({"printing_id": COUNTERSPELL})).await,
        &["language"],
    );
    assert_invalid(
        &post(&h, &url, json!({})).await,
        &["language", "printing_id"],
    );
    assert_invalid(
        &post(
            &h,
            &url,
            json!({"printing_id": COUNTERSPELL, "language": "KL"}),
        )
        .await,
        &["language"],
    );
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 2);
}

// ---- lines ----

async fn one_line(h: &Harness) -> (String, String) {
    let uuid = start(h).await;
    let body = manual(h, &uuid, COUNTERSPELL, "EN", false).await;
    let line = body["line"]["uuid"].as_str().unwrap().to_owned();
    (uuid, line)
}

#[tokio::test]
async fn patching_a_line() {
    let h = harness().await;
    let (_, line) = one_line(&h).await;
    let url = format!("/api/scan/lines/{line}/");
    let (status, body) = patch(
        &h,
        &url,
        json!({"foil": true, "condition": "EX", "language": "it", "quantity": 3}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let l = &body["line"];
    assert_eq!(
        (
            &l["foil"],
            &l["condition"],
            &l["language"],
            &l["quantity"],
            &body["count"]
        ),
        (
            &json!(true),
            &json!("EX"),
            &json!("IT"),
            &json!(3),
            &json!(3)
        )
    );
    let (_, body) = patch(&h, &url, json!({"quantity": 0})).await;
    assert_eq!(body, json!({"line": null, "count": 0}));
    assert_error(
        &patch(&h, &url, json!({"quantity": 1})).await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
}

#[tokio::test]
async fn patch_validation() {
    let h = harness().await;
    let (_, line) = one_line(&h).await;
    let url = format!("/api/scan/lines/{line}/");
    for (data, fields) in [
        (json!({"foil": "maybe"}), vec!["foil"]),
        (json!({"condition": "XX"}), vec!["condition"]),
        (json!({"language": "KL"}), vec!["language"]),
        (json!({"quantity": -1}), vec!["quantity"]),
        (json!({"quantity": "two"}), vec!["quantity"]),
        (json!({"quantity": true}), vec!["quantity"]),
        (json!({"for_sale": false}), vec!["for_sale"]),
        (json!({"price": "1"}), vec!["price"]),
        (json!({"foil": true, "price": "1"}), vec!["price"]),
        (json!({}), vec!["non_field_errors"]),
        (json!(["foil"]), vec!["non_field_errors"]),
    ] {
        assert_invalid(&patch(&h, &url, data.clone()).await, &fields);
    }
    let res = patch(&h, &url, json!({})).await;
    assert_eq!(res.1["non_field_errors"], json!(["Nothing to change."]));
    assert_eq!(count(&h, "SELECT foil FROM scan_line"), 0);
    assert_eq!(count(&h, "SELECT quantity FROM scan_line"), 1);
}

#[tokio::test]
async fn editing_a_line_merges_it_into_its_twin() {
    let h = harness().await;
    let uuid = start(&h).await;
    let a = manual(&h, &uuid, COUNTERSPELL, "IT", false).await["line"]["uuid"]
        .as_str()
        .unwrap()
        .to_owned();
    let b = manual(&h, &uuid, COUNTERSPELL, "IT", true).await["line"]["uuid"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(a, b);
    let (_, body) = patch(&h, &format!("/api/scan/lines/{b}/"), json!({"foil": false})).await;
    assert_eq!(
        (
            body["line"]["uuid"].as_str().unwrap(),
            &body["line"]["quantity"]
        ),
        (a.as_str(), &json!(2))
    );
    assert_eq!(count(&h, "SELECT COUNT(*) FROM scan_line"), 1);
}

#[tokio::test]
async fn undo_removes_one_copy_then_the_line() {
    let h = harness().await;
    let (uuid, line) = one_line(&h).await;
    manual(&h, &uuid, COUNTERSPELL, "EN", false).await;
    let url = format!("/api/scan/lines/{line}/undo/");
    let (_, body) = post(&h, &url, json!({})).await;
    assert_eq!(
        (&body["line"]["quantity"], &body["count"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(
        post(&h, &url, json!({})).await.1,
        json!({"line": null, "count": 0})
    );
    assert_error(
        &post(&h, &url, json!({})).await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
}

// ---- review and save ----

#[tokio::test]
async fn review_orders_newest_first_and_an_edit_does_not_move_a_line() {
    let h = harness().await;
    let uuid = start(&h).await;
    let first = manual(&h, &uuid, COUNTERSPELL, "EN", false).await["line"]["uuid"]
        .as_str()
        .unwrap()
        .to_owned();
    let second = manual(&h, &uuid, "mtg:dmu:107", "EN", false).await["line"]["uuid"]
        .as_str()
        .unwrap()
        .to_owned();
    let order = || async {
        get(&h, &format!("/api/scan/sessions/{uuid}/review/"))
            .await
            .1["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["uuid"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(order().await, [second.clone(), first.clone()]);
    patch(
        &h,
        &format!("/api/scan/lines/{first}/"),
        json!({"condition": "EX"}),
    )
    .await;
    patch(
        &h,
        &format!("/api/scan/lines/{first}/"),
        json!({"quantity": 3}),
    )
    .await;
    assert_eq!(order().await, [second, first]);
}

#[tokio::test]
async fn saving_creates_collection_items_with_the_lot() {
    let h = open_scanner().await;
    h.db.with(|c| {
        c.execute(
            "INSERT INTO purchase_lot(number, code, bought_on, created_at) VALUES (1, 'PL-0001', '2024-01-01', 't')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let uuid = start_in(&h, None, json!({"lot": "PL-0001", "language": "IT"})).await;
    capture(&h, &uuid, "a", "c01_a0_bg1.png").await;
    capture(&h, &uuid, "b", "c01_a0_bg1.png").await;
    manual(&h, &uuid, COUNTERSPELL, "EN", true).await;
    let (_, review) = get(&h, &format!("/api/scan/sessions/{uuid}/review/")).await;
    assert_eq!(
        (&review["copies"], &review["unique"], review.get("listed")),
        (&json!(3), &json!(2), None)
    );
    let (status, body) = post(&h, &format!("/api/scan/sessions/{uuid}/save/"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"saved": 3, "redirect": "/mtg/inventory", "messages": [{"level": "success", "text": "Saved 3 cards."}]})
    );
    let items: Vec<(String, String, String, i64, i64, Option<String>)> = h
        .db
        .with(|c| {
            let mut stmt = c.prepare(
                "SELECT i.printing_id, i.condition, i.language, i.foil, i.quantity, l.code FROM collection_item i \
                 LEFT JOIN purchase_lot l ON l.id = i.lot_id ORDER BY i.printing_id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .unwrap();
    assert_eq!(
        items,
        [
            (
                "mtg:aaa:001".into(),
                "NM".into(),
                "IT".into(),
                0,
                2,
                Some("PL-0001".into())
            ),
            (
                COUNTERSPELL.into(),
                "NM".into(),
                "EN".into(),
                1,
                1,
                Some("PL-0001".into())
            ),
        ]
    );
    assert_eq!(
        count(
            &h,
            "SELECT COUNT(*) FROM sync_log WHERE message = 'Camera scan: 3 cards saved'"
        ),
        1
    );
    assert_eq!(count(&h, "SELECT COUNT(*) FROM listing"), 0);
    let (_, session) = get(&h, &format!("/api/scan/sessions/{uuid}/")).await;
    assert_eq!(session["session"]["status"], "saved");
}

#[tokio::test]
async fn saving_adds_to_existing_copies_and_keeps_their_lot_without_one() {
    let h = harness().await;
    let (status, body) = h
        .add(COUNTERSPELL, json!({"quantity": 2, "language": "IT"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let uuid = start(&h).await;
    manual(&h, &uuid, COUNTERSPELL, "IT", false).await;
    manual(&h, &uuid, COUNTERSPELL, "IT", false).await;
    post(&h, &format!("/api/scan/sessions/{uuid}/save/"), json!({})).await;
    assert_eq!(count(&h, "SELECT COUNT(*) FROM collection_item"), 1);
    assert_eq!(count(&h, "SELECT quantity FROM collection_item"), 4);
}

#[tokio::test]
async fn printings_sharing_a_number_stay_separate() {
    let h = harness().await;
    h.db.with(|c| {
        common::printing_with(c, "dmr", "45", "showcase", "Counterspell", "card", "", "");
        Ok(())
    })
    .unwrap();
    let uuid = start(&h).await;
    manual(&h, &uuid, COUNTERSPELL, "IT", false).await;
    manual(&h, &uuid, "mtg:dmr:45:showcase", "IT", false).await;
    post(&h, &format!("/api/scan/sessions/{uuid}/save/"), json!({})).await;
    assert_eq!(count(&h, "SELECT COUNT(*) FROM collection_item"), 2);
}

#[tokio::test]
async fn a_closed_session_rejects_changes() {
    let h = harness().await;
    let (uuid, line) = one_line(&h).await;
    assert_eq!(
        post(&h, &format!("/api/scan/sessions/{uuid}/save/"), json!({}))
            .await
            .0,
        StatusCode::OK
    );
    let closed = |res: (StatusCode, Value)| assert_error(&res, StatusCode::CONFLICT, "closed");
    closed(post(&h, &format!("/api/scan/sessions/{uuid}/save/"), json!({})).await);
    closed(
        post(
            &h,
            &format!("/api/scan/sessions/{uuid}/manual/"),
            json!({"printing_id": COUNTERSPELL, "language": "EN"}),
        )
        .await,
    );
    closed(
        patch(
            &h,
            &format!("/api/scan/lines/{line}/"),
            json!({"foil": true}),
        )
        .await,
    );
    closed(
        patch(
            &h,
            &format!("/api/scan/sessions/{uuid}/"),
            json!({"lot": ""}),
        )
        .await,
    );
    closed(post(&h, &format!("/api/scan/lines/{line}/undo/"), json!({})).await);
    closed(post(&h, &format!("/api/scan/lines/{line}/confirm/"), json!({})).await);
    assert_eq!(
        get(&h, &format!("/api/scan/sessions/{uuid}/review/"))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(count(&h, "SELECT quantity FROM collection_item"), 1);
}

// ---- protocol ----

#[tokio::test]
async fn the_scan_api_needs_the_session() {
    let h = harness().await;
    let uuid = start(&h).await;
    for uri in [
        "/api/scan/setup/".to_owned(),
        "/api/scan/sessions/".to_owned(),
        format!("/api/scan/sessions/{uuid}/review/"),
        format!("/api/scan/lines/{uuid}/frame.jpg"),
    ] {
        let (status, body) = h.get_raw(&uri, false).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(body["code"], "not_authenticated");
    }
    let res = h
        .app
        .clone()
        .oneshot(
            Request::post("/api/scan/sessions/")
                .header(header::COOKIE, &h.cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_game_parameter_is_magic_only() {
    let h = harness().await;
    assert_eq!(get(&h, "/api/scan/setup/?game=mtg").await.0, StatusCode::OK);
    assert_eq!(
        get(&h, "/api/scan/setup/?game=pokemon").await.0,
        StatusCode::NOT_FOUND
    );
    let res = post(&h, "/api/scan/sessions/", json!({"game": "chess"})).await;
    assert_invalid(&res, &["game"]);
    assert_eq!(res.1["game"], json!(["Unknown game 'chess'."]));
    assert_eq!(
        post(&h, "/api/scan/sessions/", json!({"game": "mtg"}))
            .await
            .0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn wrong_methods_are_405() {
    let h = harness().await;
    let uuid = start(&h).await;
    let res = h.send("DELETE", "/api/scan/sessions/", None).await;
    assert_eq!(res.0, StatusCode::METHOD_NOT_ALLOWED);
    let res = post(&h, &format!("/api/scan/sessions/{uuid}/review/"), json!({})).await;
    assert_eq!(res.0, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn frame_of_a_line_without_one_is_404() {
    let h = harness().await;
    let (_, line) = one_line(&h).await;
    assert_eq!(
        get(&h, &format!("/api/scan/lines/{line}/frame.jpg"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&h, &format!("/api/scan/lines/{NIL_UUID}/frame.jpg"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

// ---- from the recognition answer to printings (`test_recognition_vision.py`) ----

fn outcome(kind: OutcomeKind, product: Option<&str>, candidates: &[&str]) -> Outcome {
    Outcome {
        outcome: kind,
        product_id: product.map(str::to_owned),
        candidates: candidates.iter().map(|c| c.to_string()).collect(),
    }
}

fn mapped(h: &Harness, o: Outcome) -> Match {
    h.db.with(|c| Ok(match_outcome(c, o)?)).unwrap()
}

fn ids(m: &Match) -> Vec<&str> {
    m.candidates.iter().map(|(id, _)| id.as_str()).collect()
}

#[tokio::test]
async fn the_recognition_answer_maps_to_printings() {
    let h = harness().await;
    let (a, b) = ("mtg:neo:141", "mtg:neo:356");
    // a certain match keeps its candidates in order
    let m = mapped(&h, outcome(OutcomeKind::Ok, Some(a), &[a, b]));
    assert_eq!(
        (m.reason, m.printing.as_deref(), ids(&m)),
        (Reason::Ok, Some(a), vec![a, b])
    );
    assert_eq!(m.candidates[0].1, "Fable of the Mirror-Breaker");
    // ids the catalog lost are dropped, keeping the order; a certain id that is gone leaves the others to confirm
    let m = mapped(
        &h,
        outcome(
            OutcomeKind::Ok,
            Some("mtg:neo:999"),
            &["mtg:neo:999", b, "mtg:neo:888", a],
        ),
    );
    assert_eq!(
        (m.reason, m.printing.clone(), ids(&m)),
        (Reason::Ambiguous, None, vec![b, a])
    );
    let m = mapped(
        &h,
        outcome(OutcomeKind::Ambiguous, None, &["mtg:neo:999", a]),
    );
    assert_eq!((m.reason, ids(&m)), (Reason::Ambiguous, vec![a]));
    // nothing left: not found
    let m = mapped(
        &h,
        outcome(OutcomeKind::Ok, Some("mtg:neo:999"), &["mtg:neo:999"]),
    );
    assert_eq!(
        (m.reason, m.printing, m.candidates),
        (Reason::NotFound, None, vec![])
    );
    // no card, and not found (its candidates are unrelated nearest entries: none shown)
    let m = mapped(&h, outcome(OutcomeKind::NoCard, None, &[]));
    assert_eq!(
        (m.reason, m.printing, m.candidates),
        (Reason::NoCard, None, vec![])
    );
    let m = mapped(&h, outcome(OutcomeKind::NotFound, None, &[a, b]));
    assert_eq!(
        (m.reason, m.printing, m.candidates),
        (Reason::NotFound, None, vec![])
    );
}

#[test]
fn names_match_by_front_face_and_keep_magic_suffixes() {
    assert!(same_name("Counterspell", " counterspell "));
    assert!(same_name("Fire // Ice", "fire"));
    assert!(!same_name("Spirit Token (White 1/1)", "Spirit Token"));
    assert!(same_name(
        "Spirit Token (White 1/1)",
        "Spirit Token (White 1/1)"
    ));
}
