mod common;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use common::http::{harness, Harness};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const RAGAVAN: &str = "mtg:mh2:138";
const PLAYMAT: &str = "mtg:sealed:dmu-playmat";

/// `POST /api/collection/import/` with `bytes` as the multipart field `file` (or no file at all).
async fn upload_to(h: &Harness, uri: &str, bytes: Option<&[u8]>) -> (StatusCode, Value) {
    let csrf = h
        .cookie
        .split("; ")
        .find_map(|c| c.strip_prefix("csrftoken="))
        .unwrap()
        .to_owned();
    let boundary = "XBOUNDARYX";
    let mut body = Vec::new();
    if let Some(bytes) = bytes {
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"c.csv\"\r\n\
                 Content-Type: text/csv\r\n\r\n"
            )
            .bytes(),
        );
        body.extend(bytes);
        body.extend(b"\r\n");
    }
    body.extend(format!("--{boundary}--\r\n").bytes());
    let req = Request::post(uri)
        .header(header::COOKIE, &h.cookie)
        .header("x-csrftoken", csrf)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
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

async fn upload(h: &Harness, text: &str) -> (StatusCode, Value) {
    upload_to(h, "/api/collection/import/", Some(text.as_bytes())).await
}

/// (printing, condition, language, foil, quantity, cost, location) of every stack, oldest first.
type Stack = (String, String, String, bool, i64, Option<i64>, String);

fn owned(h: &Harness) -> Vec<Stack> {
    h.db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT printing_id, condition, language, foil, quantity, cost_cents, location \
             FROM collection_item ORDER BY id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
    .unwrap()
}

fn printings(h: &Harness) -> Vec<String> {
    owned(h).into_iter().map(|r| r.0).collect()
}

fn warnings(body: &Value) -> Vec<String> {
    body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["level"] == "warning")
        .map(|m| m["text"].as_str().unwrap().to_owned())
        .collect()
}

fn first_message(body: &Value) -> &str {
    body["messages"][0]["text"].as_str().unwrap()
}

#[tokio::test]
async fn import_matches_set_and_number() {
    let h = harness().await;
    let (status, body) = upload(&h, "name,set,number\nanything,MH2,138\n").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(first_message(&body), "Imported: 1 new, 0 updated.");
    assert_eq!(printings(&h), [RAGAVAN]);
}

#[tokio::test]
async fn import_number_ignores_leading_zeros() {
    let h = harness().await;
    upload(&h, "name,set,number\nRagavan,MH2,0138\n").await;
    assert_eq!(printings(&h), [RAGAVAN]);
}

#[tokio::test]
async fn variant_selects_the_printing() {
    let h = harness().await;
    h.db.with(|c| {
        common::printing_with(
            c,
            "mh2",
            "138",
            "p",
            "Ragavan, Nimble Pilferer",
            "card",
            "",
            "",
        );
        Ok(())
    })
    .unwrap();
    upload(&h, "name,set,number,variant\nRagavan,MH2,138,p\n").await;
    assert_eq!(printings(&h), ["mtg:mh2:138:p"]);
}

#[tokio::test]
async fn blank_variant_prefers_the_plain_printing() {
    let h = harness().await;
    h.db.with(|c| {
        common::printing_with(
            c,
            "mh2",
            "138",
            "p",
            "Ragavan, Nimble Pilferer",
            "card",
            "",
            "",
        );
        Ok(())
    })
    .unwrap();
    upload(&h, "name,set,number\nRagavan,MH2,138\n").await;
    assert_eq!(printings(&h), [RAGAVAN]);
}

#[tokio::test]
async fn sealed_is_matched_by_set_and_name() {
    let h = harness().await;
    upload(&h, "name,set\ndominaria united playmat,DMU\n").await;
    assert_eq!(printings(&h), [PLAYMAT]);
}

#[tokio::test]
async fn sealed_is_stored_near_mint_and_not_foil() {
    let h = harness().await;
    upload(
        &h,
        "name,set,condition,foil\nDominaria United Playmat,DMU,LP,1\n",
    )
    .await;
    let rows = owned(&h);
    assert_eq!((rows[0].1.as_str(), rows[0].3), ("NM", false));
}

#[tokio::test]
async fn zero_number_is_unmatched_not_sealed() {
    let h = harness().await;
    let (_, body) = upload(&h, "name,set,number\nDominaria United Playmat,DMU,0\n").await;
    assert!(owned(&h).is_empty());
    assert!(warnings(&body)[0].contains("Line 2: DMU #0"));
}

#[tokio::test]
async fn number_zero_matches_a_printing_numbered_zero() {
    let h = harness().await;
    h.db.with(|c| {
        common::expansion(c, "ptc", "Prerelease", None);
        common::printing(c, "ptc", "0", "Prerelease Card", "card", "");
        Ok(())
    })
    .unwrap();
    upload(&h, "name,set,number\nPrerelease Card,PTC,0\n").await;
    assert_eq!(printings(&h), ["mtg:ptc:0"]);
}

#[tokio::test]
async fn unmatched_rows_are_reported_not_imported() {
    let h = harness().await;
    let (_, body) = upload(
        &h,
        "name,set,number\nX,MH2,999\nRagavan,MH2,138\nMystery Box,DMU,\n",
    )
    .await;
    assert_eq!(owned(&h).len(), 1);
    let warning = &warnings(&body)[0];
    assert!(
        warning.contains("2 rows not imported (no catalog printing): "),
        "{warning}"
    );
    assert!(warning.contains("Line 2: MH2 #999"));
    assert!(warning.contains("Line 4: DMU Mystery Box"));
}

#[tokio::test]
async fn unmatched_warning_lists_only_the_first_ten() {
    let h = harness().await;
    let rows: String = (0..12).map(|n| format!("X,MH2,{}\n", 900 + n)).collect();
    let (_, body) = upload(&h, &format!("name,set,number\n{rows}")).await;
    let warning = &warnings(&body)[0];
    assert!(warning.contains("12 rows not imported"));
    assert!(warning.contains("Line 11: MH2 #909"));
    assert!(!warning.contains("Line 12:"));
}

#[tokio::test]
async fn export_then_import_roundtrip() {
    let h = harness().await;
    let (s, _) = h.add(RAGAVAN, json!({"quantity": 2})).await;
    assert!(s.is_success());
    h.add("mtg:2xm:107", json!({"foil": true, "cost": "1.50", "location": "Box 1 · A", "condition": "LP", "language": "IT"}))
        .await;
    h.add(PLAYMAT, json!({})).await;

    let res = h
        .app
        .clone()
        .oneshot(
            Request::get("/api/collection/export/")
                .header(header::COOKIE, &h.cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()[header::CONTENT_TYPE].to_str().unwrap(),
        "text/csv; charset=utf-8"
    );
    assert_eq!(
        res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap(),
        format!(
            "attachment; filename=\"mtg-ledger-{}.csv\"",
            chrono::Local::now().format("%Y-%m-%d")
        )
    );
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(text
        .starts_with("name,set,condition,language,foil,quantity,number,variant,cost,location\r\n"));
    assert!(
        text.contains("\"Ragavan, Nimble Pilferer\",mh2,NM,EN,0,2,138,,,\r\n"),
        "{text}"
    );
    assert!(
        text.contains("Thoughtseize,2xm,LP,IT,1,1,107,,1.50,Box 1 · A\r\n"),
        "{text}"
    );

    let before = owned(&h);
    h.db.with(|c| Ok(c.execute("DELETE FROM collection_item", [])?))
        .unwrap();
    let (status, body) = upload(&h, &text).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(first_message(&body), "Imported: 3 new, 0 updated.");
    assert_eq!(owned(&h), before);
}

#[tokio::test]
async fn export_of_an_empty_collection_is_the_header() {
    let h = harness().await;
    let res = h
        .app
        .clone()
        .oneshot(
            Request::get("/api/collection/export/?game=mtg")
                .header(header::COOKIE, &h.cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        &bytes[..],
        b"name,set,condition,language,foil,quantity,number,variant,cost,location\r\n"
    );
}

#[tokio::test]
async fn missing_set_column_is_rejected() {
    let h = harness().await;
    let (status, body) = upload(&h, "name,number\nRagavan,138\n").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["file"][0]
        .as_str()
        .unwrap()
        .contains("Missing required columns: set"));
}

#[tokio::test]
async fn import_ignores_old_type_color_and_price_columns() {
    let h = harness().await;
    let (status, _) = upload(
        &h,
        "name,set,number,type,color,condition,language,quantity,price\nRagavan,MH2,138,Creature,R,NM,EN,4,abc\n",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(owned(&h)[0].4, 4);
}

#[tokio::test]
async fn import_columns() {
    let h = harness().await;
    let (status, body) = h.get_raw("/api/collection/import/", true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"columns": ["name", "set", "condition", "language", "foil", "quantity", "number", "variant", "cost", "location"]})
    );
}

#[tokio::test]
async fn import_rejects_bad_rows() {
    let h = harness().await;
    let (status, body) = upload(&h, "name,set,number,condition\nBolt,MH2,138,XX\n").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["file"][0]
        .as_str()
        .unwrap()
        .contains("invalid condition"));
    assert!(owned(&h).is_empty());
}

#[tokio::test]
async fn bom_semicolon_and_crlf_are_accepted() {
    let h = harness().await;
    let text = "\u{feff}name;set;number;quantity;cost;location\r\n\
                Ragavan;MH2;138;3;1,50;Box 1\r\n\
                \"Urza’s; Saga\";MH2;259;1;;\r\n";
    let (status, body) = upload(&h, text).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(first_message(&body), "Imported: 2 new, 0 updated.");
    let rows = owned(&h);
    assert_eq!(
        (rows[0].4, rows[0].5, rows[0].6.as_str()),
        (3, Some(150), "Box 1")
    );
    assert_eq!(rows[1].0, "mtg:mh2:259");
}

#[tokio::test]
async fn non_utf8_is_a_field_error() {
    let h = harness().await;
    let (status, body) = upload_to(
        &h,
        "/api/collection/import/",
        Some(b"name,set,number\nRagav\xe1n,MH2,138\n"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"file": ["The file is not UTF-8 text."]}));
}

#[tokio::test]
async fn no_file_is_a_required_field() {
    let h = harness().await;
    let (status, body) = upload_to(&h, "/api/collection/import/", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"file": ["No file was submitted."]}));
}

#[tokio::test]
async fn bad_row_imports_nothing() {
    let h = harness().await;
    for bad in [
        "Ragavan,MH2,138,abc,",
        "Ragavan,MH2,138,-1,",
        "Ragavan,MH2,138,99999999999999,",
        "Ragavan,MH2,138,1,abc",
        "Ragavan,MH2,138,1,-2.00",
    ] {
        let text = format!("name,set,number,quantity,cost\nSolitude,MH2,32,1,\n{bad}\n");
        let (status, body) = upload(&h, &text).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
        assert!(
            body["file"][0].as_str().unwrap().starts_with("Line 3: "),
            "{body}"
        );
        assert!(owned(&h).is_empty(), "{bad}");
    }
}

#[tokio::test]
async fn too_long_location_is_a_row_error() {
    let h = harness().await;
    let text = format!(
        "name,set,number,location\nRagavan,MH2,138,{}\n",
        "x".repeat(41)
    );
    let (status, body) = upload(&h, &text).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["file"][0]
        .as_str()
        .unwrap()
        .contains("location longer than 40"));
    assert!(owned(&h).is_empty());
}

#[tokio::test]
async fn rows_replace_the_matching_stack_as_django_does() {
    let h = harness().await;
    h.add(
        RAGAVAN,
        json!({"quantity": 2, "cost": "3.00", "location": "A"}),
    )
    .await;
    // blank cost and location keep the stack's; the quantity is the row's; a later row replaces an earlier one
    let (_, body) = upload(
        &h,
        "name,set,number,quantity\nRagavan,MH2,138,3\nRagavan,MH2,138,5\n",
    )
    .await;
    assert_eq!(first_message(&body), "Imported: 0 new, 2 updated.");
    let rows = owned(&h);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].4, rows[0].5, rows[0].6.as_str()),
        (5, Some(300), "A")
    );
    upload(&h, "name,set,number,cost,location\nRagavan,MH2,138,4.5,B\n").await;
    let rows = owned(&h);
    assert_eq!(
        (rows[0].4, rows[0].5, rows[0].6.as_str()),
        (1, Some(450), "B")
    );
}

#[tokio::test]
async fn export_then_import_is_idempotent() {
    let h = harness().await;
    h.add(RAGAVAN, json!({"quantity": 2})).await;
    h.add(
        "mtg:2xm:107",
        json!({"foil": true, "quantity": 4, "cost": "1.50", "location": "Box 1"}),
    )
    .await;
    let res = h
        .app
        .clone()
        .oneshot(
            Request::get("/api/collection/export/")
                .header(header::COOKIE, &h.cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let before = owned(&h);
    let (status, body) = upload_to(&h, "/api/collection/import/", Some(&bytes)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(first_message(&body), "Imported: 0 new, 2 updated.");
    assert_eq!(owned(&h), before);
}

#[tokio::test]
async fn a_larger_file_than_the_default_limit_is_accepted() {
    let h = harness().await;
    // 3 MB in one ignored column: over axum's 2 MB default body limit
    let (status, body) = upload(
        &h,
        &format!(
            "name,set,number,notes\nX,MH2,999,{}\n",
            "x".repeat(3_000_000)
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn import_stays_in_magic() {
    let h = harness().await;
    let (status, _) = upload_to(
        &h,
        "/api/collection/import/?game=pokemon",
        Some(b"name,set,number\nRagavan,MH2,138\n"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(owned(&h).is_empty());
}

#[tokio::test]
async fn cost_with_many_decimals_is_rounded_half_even() {
    let h = harness().await;
    for (cost, cents) in [("0.125", 12), ("0.135", 14), ("1.500", 150), ("2,345", 234)] {
        let text = format!("name,set,number,cost\nRagavan,MH2,138,\"{cost}\"\n");
        let (status, body) = upload(&h, &text).await;
        assert_eq!(status, StatusCode::OK, "{cost}: {body}");
        assert_eq!(owned(&h)[0].5, Some(cents), "{cost}");
    }
}
