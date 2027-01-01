mod common;

use axum::http::{header, StatusCode};
use chrono::{Duration, Utc};
use common::http::{harness, Harness};
use ledger::orders::shipments::today;
use rusqlite::params;
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const COUNTERSPELL: &str = "mtg:dmr:45";
const RAGAVAN: &str = "mtg:mh2:138";
const SOLITUDE: &str = "mtg:mh2:32";
const RING: &str = "mtg:ltr:246";
const PDF: &[u8] = b"%PDF-1.4 receipt";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n...";

async fn create(h: &Harness, fields: Value) -> (i64, String) {
    let mut body = json!({"type": "collection", "seller": "Mario", "price_paid": "100.00"});
    for (k, v) in fields.as_object().unwrap() {
        body[k] = v.clone();
    }
    let (status, body) = h.send("POST", "/api/purchases/", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (
        body["id"].as_i64().unwrap(),
        body["code"].as_str().unwrap().to_owned(),
    )
}

async fn lots(h: &Harness, query: &str) -> Value {
    let (status, body) = h.get_raw(&format!("/api/purchases/?{query}"), true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn detail(h: &Harness, id: i64) -> Value {
    let (status, body) = h.get_raw(&format!("/api/purchases/{id}/"), true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// An item of the lot (by id) with the cost in cents; returns the item id.
async fn item(h: &Harness, printing: &str, lot: &str, quantity: i64, cost: Option<&str>) -> i64 {
    let mut fields = json!({"quantity": quantity, "lot": lot});
    if let Some(c) = cost {
        fields["cost"] = json!(c);
    }
    let (status, body) = h.add(printing, fields).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_i64().unwrap()
}

fn exec(h: &Harness, sql: &str, args: impl rusqlite::Params) {
    h.db.with(|c| {
        c.execute(sql, args)?;
        Ok(())
    })
    .unwrap();
}

fn listing(h: &Harness, item: i64, market: &str, status: &str, price: Option<i64>, qty: i64) {
    exec(
        h,
        "INSERT INTO listing(item_id, market, status, price_cents, quantity, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 't')",
        params![item, market, status, price, qty],
    );
}

async fn cost_rule(h: &Harness) {
    let (status, body) = h
        .send(
            "POST",
            "/api/repricing/rules/",
            Some(json!({"name": "cost", "reference": "cost", "adjust_abs": "0.80"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

// ---- CRUD ----

#[tokio::test]
async fn create_with_defaults_and_sequence() {
    let h = harness().await;
    let (_, body) = h.get_raw("/api/purchases/next-code/", true).await;
    assert_eq!(body, json!({"code": "PL-0001"}));
    let (status, body) = h
        .send("POST", "/api/purchases/", Some(json!({"seller": "Mario"})))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["code"], "PL-0001");
    assert_eq!(body["messages"][0]["text"], "Purchase PL-0001 recorded.");
    let lot = detail(&h, body["id"].as_i64().unwrap()).await;
    assert_eq!(lot["type"], "collection");
    assert_eq!(lot["status"], "in_post");
    assert_eq!(lot["paid_by"], "cash");
    assert_eq!(lot["price_paid"], "0.00");
    assert_eq!(lot["bought_on"], today().format("%Y-%m-%d").to_string());
    assert_eq!(create(&h, json!({})).await.1, "PL-0002");
    let (_, body) = h.get_raw("/api/purchases/next-code/", true).await;
    assert_eq!(body["code"], "PL-0003");
}

#[tokio::test]
async fn validation() {
    let h = harness().await;
    let (status, body) = h
        .send(
            "POST",
            "/api/purchases/",
            Some(json!({"type": "gift", "price_paid": "-1", "bought_on": "yesterday"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut keys: Vec<&String> = body.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["bought_on", "price_paid", "type"]);
}

#[tokio::test]
async fn patch_keeps_absent_fields() {
    let h = harness().await;
    let (id, code) = create(
        &h,
        json!({"where": "Lucca", "cards_estimate": 500, "notes": "old binder"}),
    )
    .await;
    let (status, body) = h
        .send(
            "PATCH",
            &format!("/api/purchases/{id}/"),
            Some(json!({"status": "grading"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["messages"][0]["text"],
        format!("Purchase {code} saved.")
    );
    let lot = detail(&h, id).await;
    assert_eq!(lot["status"], "grading");
    assert_eq!(lot["where"], "Lucca");
    assert_eq!(lot["cards_estimate"], 500);
    assert_eq!(lot["notes"], "old binder");
    assert_eq!(lot["seller"], "Mario");
    assert_eq!(lot["attachments"], json!([]));
    assert_eq!(lot["code"], code);
    let (status, _) = h
        .send(
            "PATCH",
            "/api/purchases/999/",
            Some(json!({"status": "done"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_keeps_items() {
    let h = harness().await;
    let (id, code) = create(&h, json!({})).await;
    let it = item(&h, SHEOLDRED, &code, 1, None).await;
    let (status, _) = h
        .send("DELETE", &format!("/api/purchases/{id}/"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = h.get_raw(&format!("/api/purchases/{id}/"), true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, row) = h.get_raw(&format!("/api/collection/{it}/"), true).await;
    assert_eq!(status, StatusCode::OK);
    assert!(row["lot"].is_null());
}

// ---- figures ----

struct Figures {
    h: Harness,
    id: i64,
    code: String,
    counterspell: i64,
    ragavan: i64,
}

async fn figures() -> Figures {
    let h = harness().await;
    let (id, code) = create(&h, json!({"price_paid": "100.00", "cards_estimate": 10})).await;
    let sheoldred = item(&h, SHEOLDRED, &code, 2, None).await;
    listing(&h, sheoldred, "ct", "published", Some(5900), 2);
    let counterspell = item(&h, COUNTERSPELL, &code, 3, Some("0.20")).await;
    let ragavan = item(&h, RAGAVAN, &code, 1, None).await;
    Figures {
        h,
        id,
        code,
        counterspell,
        ragavan,
    }
}

#[tokio::test]
async fn row_figures() {
    let f = figures().await;
    let row = &lots(&f.h, "").await["results"][0];
    assert_eq!(row["code"], "PL-0001");
    assert_eq!(row["cards"], 6);
    assert_eq!(row["cards_estimate"], 10);
    assert_eq!(row["price_paid"], "100.00");
    assert_eq!(row["type_label"], "Collection");
    assert_eq!(row["status_label"], "In the post");
    assert_eq!(
        row["progress"],
        json!({"sorted": 6, "graded": 6, "priced": 5, "listed": 2, "total": 10})
    );
    assert_eq!(row["unlisted"], 4);
}

#[tokio::test]
async fn lot_has_no_trend_figures() {
    let f = figures().await;
    let row = detail(&f.h, f.id).await;
    for key in ["trend_value", "return_pct", "top_card"] {
        assert!(row.get(key).is_none(), "{key}");
    }
    let kpis = &lots(&f.h, "").await["kpis"];
    assert!(kpis.get("trend_bought_30d").is_none());
    assert!(kpis.get("avg_paid_pct").is_none());
    let (status, _) =
        f.h.send(
            "POST",
            &format!("/api/purchases/{}/allocate-cost/", f.id),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn lot_without_items() {
    let h = harness().await;
    let (id, _) = create(&h, json!({"cards_estimate": 40, "price_paid": "0"})).await;
    let row = detail(&h, id).await;
    assert_eq!(row["cards"], 40);
    assert_eq!(row["unlisted"], 0);
    assert_eq!(row["progress"]["total"], 40);
}

#[tokio::test]
async fn tabs_and_kpis() {
    let f = figures().await;
    let h = &f.h;
    create(
        h,
        json!({"status": "listing", "price_paid": "50.00", "cards_estimate": 20}),
    )
    .await;
    let (old, _) = create(h, json!({"status": "done", "price_paid": "30.00"})).await;
    let long_ago = (Utc::now() - Duration::days(40))
        .format("%Y-%m-%d")
        .to_string();
    exec(
        h,
        "UPDATE purchase_lot SET bought_on = ?1 WHERE id = ?2",
        params![long_ago, old],
    );
    let data = lots(h, "").await;
    assert_eq!(
        data["tabs"],
        json!([
            {"key": "all", "label": "All", "count": 3},
            {"key": "to_grade", "label": "To grade", "count": 1},
            {"key": "listing", "label": "Listing", "count": 1},
            {"key": "done", "label": "Done", "count": 1}
        ])
    );
    assert_eq!(
        data["kpis"],
        json!({"spent_30d": "150.00", "lots_30d": 2, "cards_30d": 26, "waiting": 1, "waiting_cards": 6})
    );
    let listing_tab = lots(h, "tab=listing").await;
    assert_eq!(listing_tab["tab"], "listing");
    assert_eq!(listing_tab["count"], 1);
    assert_eq!(listing_tab["results"][0]["status"], "listing");
    assert_eq!(lots(h, "tab=nope").await["tab"], "all");
}

#[tokio::test]
async fn filters_and_ordering() {
    let h = harness().await;
    create(&h, json!({"seller": "Anna", "price_paid": "10.00"})).await;
    create(&h, json!({"seller": "Bruno", "price_paid": "30.00"})).await;
    create(&h, json!({"seller": "Carla", "price_paid": "20.00"})).await;
    let sellers = |b: &Value| -> Vec<String> {
        b["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["seller"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        sellers(&lots(&h, "ordering=-paid").await),
        ["Bruno", "Carla", "Anna"]
    );
    assert_eq!(
        sellers(&lots(&h, "paid_min=15&paid_max=25").await),
        ["Carla"]
    );
    assert_eq!(sellers(&lots(&h, "seller=run").await), ["Bruno"]);
    assert_eq!(sellers(&lots(&h, "code=pl-0003").await), ["Carla"]);
    // the default order: newest bought first, then the highest number
    assert_eq!(sellers(&lots(&h, "").await), ["Carla", "Bruno", "Anna"]);
}

#[tokio::test]
async fn purchase_list_without_markets() {
    let f = figures().await;
    cost_rule(&f.h).await;
    let (status, body) =
        f.h.send(
            "POST",
            &format!("/api/purchases/{}/list/", f.id),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["count"], 2); // Counterspell priced; Ragavan waits for its market price
    let levels: Vec<&str> = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["level"].as_str().unwrap())
        .collect();
    assert_eq!(levels, ["success", "warning"]);
    assert_eq!(
        body["messages"][0]["text"],
        format!("Listed 2 items of {}.", f.code)
    );
    let rows: Vec<(String, Option<i64>, i64, String)> = f.h.db.with(|c| {
        let mut s = c.prepare(
            "SELECT market, price_cents, quantity, status FROM listing WHERE item_id = ?1 ORDER BY market",
        )?;
        let r = s.query_map([f.counterspell], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(r.collect::<Result<Vec<_>, _>>()?)
    })
    .unwrap();
    assert_eq!(
        rows,
        [("ct".to_owned(), Some(100), 3, "to_publish".to_owned())]
    );
    // a markets field from an old client is ignored; everything is listed now
    let (status, body) =
        f.h.send(
            "POST",
            &format!("/api/purchases/{}/list/", f.id),
            Some(json!({"markets": ["cm"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["count"], 0);
    let _ = f.ragavan;
}

#[tokio::test]
async fn nothing_to_list_warns() {
    let h = harness().await;
    let (id, code) = create(&h, json!({})).await;
    let (status, body) = h
        .send(
            "POST",
            &format!("/api/purchases/{id}/list/"),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], 0);
    assert_eq!(body["messages"][0]["level"], "warning");
    assert_eq!(
        body["messages"][0]["text"],
        format!("Nothing to list: every item of {code} is listed.")
    );
}

#[tokio::test]
async fn lot_list_waits_for_price() {
    let h = harness().await;
    cost_rule(&h).await;
    let (id, code) = create(&h, json!({})).await;
    let solitude = item(&h, SOLITUDE, &code, 1, Some("19.20")).await;
    let ring = item(&h, RING, &code, 1, None).await;
    let (status, body) = h
        .send(
            "POST",
            &format!("/api/purchases/{id}/list/"),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["count"], 2);
    assert_eq!(
        body["messages"][1]["text"],
        "1 item will be priced at the next sync from the market."
    );
    let price = |item: i64| -> (Option<i64>, String) {
        h.db.with(|c| {
            Ok(c.query_row(
                "SELECT price_cents, status FROM listing WHERE item_id = ?1 AND market = 'ct'",
                [item],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
    };
    assert_eq!(price(solitude), (Some(2000), "to_publish".to_owned()));
    assert_eq!(price(ring), (None, "to_publish".to_owned()));
}

// ---- attachments and /media ----

fn stored_files(h: &Harness) -> Vec<std::path::PathBuf> {
    match std::fs::read_dir(h.media.join("purchases")) {
        Ok(d) => d.map(|e| e.unwrap().path()).collect(),
        Err(_) => vec![],
    }
}

#[tokio::test]
async fn upload_list_and_delete() {
    let h = harness().await;
    let (id, _) = create(&h, json!({})).await;
    let uri = format!("/api/purchases/{id}/attachments/");
    let (status, body) = h.upload(&uri, "receipt.pdf", PDF).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment = &body["attachment"];
    assert_eq!(attachment["name"], "receipt.pdf");
    let url = attachment["url"].as_str().unwrap();
    assert!(url.starts_with("/media/purchases/"), "{url}");
    assert!(!url.contains("receipt"));
    assert!(url.ends_with(".pdf"));
    assert_eq!(stored_files(&h).len(), 1);
    let (status, headers, bytes) = h.get_bytes(url, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&bytes[..], PDF);
    assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    let aid = attachment["id"].as_i64().unwrap();
    let ids: Vec<i64> = detail(&h, id).await["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [aid]);
    let (status, one) = h.get_raw(&format!("{uri}{aid}/"), true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(one["name"], "receipt.pdf");
    let (status, _) = h.send("DELETE", &format!("{uri}{aid}/"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(stored_files(&h).is_empty());
}

#[tokio::test]
async fn deleting_an_attachment_deletes_its_file() {
    let h = harness().await;
    let (id, _) = create(&h, json!({})).await;
    let uri = format!("/api/purchases/{id}/attachments/");
    let (_, a) = h.upload(&uri, "a.pdf", PDF).await;
    let (_, b) = h.upload(&uri, "b.png", PNG).await;
    assert_eq!(stored_files(&h).len(), 2);
    let aid = a["attachment"]["id"].as_i64().unwrap();
    h.send("DELETE", &format!("{uri}{aid}/"), None).await;
    let left = stored_files(&h);
    assert_eq!(left.len(), 1);
    assert!(b["attachment"]["url"]
        .as_str()
        .unwrap()
        .ends_with(left[0].file_name().unwrap().to_str().unwrap()));
    let (status, _) = h.send("DELETE", &format!("{uri}{aid}/"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn rejects_other_files() {
    let h = harness().await;
    let (id, _) = create(&h, json!({})).await;
    let uri = format!("/api/purchases/{id}/attachments/");
    let (status, body) = h.upload(&uri, "x.exe", b"MZ executable").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["file"],
        json!(["Upload a PDF or an image (PNG, JPEG, GIF or WebP)."])
    );
    let (status, _) = h.upload(&uri, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED);
    let webp = b"RIFF\x00\x00\x00\x00WEBPVP8 ";
    let (status, _) = h.upload(&uri, "p.WEBP", webp).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = h.upload(&uri, "p.pdf", b"").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(stored_files(&h).len(), 2);
    let (status, _) = h
        .upload("/api/purchases/999/attachments/", "r.pdf", PDF)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn oversized_attachment_is_refused() {
    let h = harness().await;
    let (id, _) = create(&h, json!({})).await;
    let mut big = b"%PDF".to_vec();
    big.extend(std::iter::repeat_n(b'0', 10 * 1024 * 1024));
    let (status, body) = h
        .upload(
            &format!("/api/purchases/{id}/attachments/"),
            "big.pdf",
            &big,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["file"], json!(["The file must be at most 10 MB."]));
    assert!(stored_files(&h).is_empty());
}

#[tokio::test]
async fn stored_name_is_unguessable_with_a_short_extension() {
    let h = harness().await;
    let (id, _) = create(&h, json!({})).await;
    let uri = format!("/api/purchases/{id}/attachments/");
    let (_, body) = h
        .upload(&uri, "../../etc/Scan.JPEG", b"\xff\xd8\xff\xe0jpeg")
        .await;
    assert_eq!(body["attachment"]["name"], "Scan.JPEG");
    let url = body["attachment"]["url"].as_str().unwrap();
    let file = url.rsplit('/').next().unwrap();
    let (stem, ext) = file.split_once('.').unwrap();
    assert_eq!(stem.len(), 32);
    assert!(stem.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(ext, "jpg");
}

#[tokio::test]
async fn extension_comes_from_the_signature_not_the_name() {
    let h = harness().await;
    let (id, _) = create(&h, json!({})).await;
    let uri = format!("/api/purchases/{id}/attachments/");
    let (status, body) = h.upload(&uri, "receipt", PDF).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["attachment"]["name"], "receipt");
    let url = body["attachment"]["url"].as_str().unwrap();
    assert!(url.ends_with(".pdf"), "{url}");
    let (status, headers, _) = h.get_bytes(url, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/pdf");
    // a misleading name does not decide it either
    let (_, body) = h.upload(&uri, "x.exe", PDF).await;
    assert!(body["attachment"]["url"]
        .as_str()
        .unwrap()
        .ends_with(".pdf"));
}

#[tokio::test]
async fn deleting_the_lot_deletes_files() {
    let h = harness().await;
    let (id, _) = create(&h, json!({})).await;
    h.upload(&format!("/api/purchases/{id}/attachments/"), "a.pdf", PDF)
        .await;
    assert_eq!(stored_files(&h).len(), 1);
    let (status, _) = h
        .send("DELETE", &format!("/api/purchases/{id}/"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(stored_files(&h).is_empty());
    let n: i64 = h
        .db
        .with(|c| Ok(c.query_row("SELECT COUNT(*) FROM purchase_attachment", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn media_refuses_parent_paths() {
    let h = harness().await;
    std::fs::create_dir_all(h.media.join("purchases")).unwrap();
    std::fs::write(h.media.parent().unwrap().join("secret.txt"), "secret").unwrap();
    std::fs::write(h.media.join("purchases/ok.txt"), "fine").unwrap();
    let (status, _, body) = h.get_bytes("/media/purchases/ok.txt", true).await;
    assert_eq!((status, &body[..]), (StatusCode::OK, &b"fine"[..]));
    for uri in [
        "/media/../secret.txt",
        "/media/purchases/../../secret.txt",
        "/media/purchases/%2e%2e/%2e%2e/secret.txt",
        "/media/%2e%2e/secret.txt",
        "/media//etc/passwd",
        "/media/%2Fetc%2Fpasswd",
        "/media/purchases/missing.pdf",
        "/media/purchases",
    ] {
        let (status, _, body) = h.get_bytes(uri, true).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert!(!String::from_utf8_lossy(&body).contains("secret"), "{uri}");
    }
}

#[tokio::test]
async fn media_needs_the_session() {
    let h = harness().await;
    std::fs::create_dir_all(h.media.join("purchases")).unwrap();
    std::fs::write(h.media.join("purchases/ok.txt"), "fine").unwrap();
    let (status, _, _) = h.get_bytes("/media/purchases/ok.txt", false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
