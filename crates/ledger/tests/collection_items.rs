mod common;

use axum::http::StatusCode;
use common::http::{harness, Harness};
use rusqlite::params;
use serde_json::{json, Value};

const SHEOLDRED: &str = "mtg:dmu:107";
const THOUGHTSEIZE: &str = "mtg:2xm:107";
const PLAYMAT: &str = "mtg:sealed:dmu-playmat";
const BOOSTER_BOX: &str = "mtg:sealed:dmu-draft-booster-box";

/// (condition, language, foil, quantity, cost_cents, location, lot_id) of an item.
type Stored = (String, String, bool, i64, Option<i64>, String, Option<i64>);

fn stored(h: &Harness, id: i64) -> Stored {
    h.db.with(|c| {
        Ok(c.query_row(
            "SELECT condition, language, foil, quantity, cost_cents, location, lot_id FROM collection_item WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )?)
    })
    .unwrap()
}

fn count(h: &Harness) -> i64 {
    h.db.with(|c| Ok(c.query_row("SELECT COUNT(*) FROM collection_item", [], |r| r.get(0))?))
        .unwrap()
}

fn lot(h: &Harness, code: &str) -> i64 {
    h.db.with(|c| {
        c.execute(
            "INSERT INTO purchase_lot(number, code, bought_on, created_at) VALUES (?1, ?2, '2026-01-01', '2026-01-01T00:00:00+00:00')",
            params![code.rsplit('-').next().unwrap().parse::<i64>().unwrap(), code],
        )?;
        Ok(c.query_row("SELECT id FROM purchase_lot WHERE code = ?1", [code], |r| r.get(0))?)
    })
    .unwrap()
}

fn text(body: &Value) -> &str {
    body["messages"][0]["text"].as_str().unwrap()
}

#[tokio::test]
async fn add_printing_from_catalog() {
    let h = harness().await;
    let (status, body) = h
        .add(SHEOLDRED, json!({"condition": "LP", "language": "IT", "foil": true, "quantity": 2, "price": "50.00"}))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        body["messages"],
        json!([{"level": "success", "text": "Added 2× Sheoldred, the Apocalypse."}])
    );
    let id = body["id"].as_i64().unwrap();
    assert_eq!(
        stored(&h, id),
        ("LP".into(), "IT".into(), true, 2, None, "".into(), None)
    );
}

#[tokio::test]
async fn add_sealed_ignores_condition_and_foil() {
    let h = harness().await;
    let (_, body) = h
        .add(PLAYMAT, json!({"condition": "PL", "foil": true}))
        .await;
    let id = body["id"].as_i64().unwrap();
    let s = stored(&h, id);
    assert_eq!((s.0.as_str(), s.2), ("NM", false));
    assert_eq!(
        h.get_raw(&format!("/api/collection/{id}/"), true).await.1["name"],
        "Dominaria United Playmat"
    );
}

#[tokio::test]
async fn add_product_keeps_the_chosen_language() {
    let h = harness().await;
    let (_, body) = h.add(PLAYMAT, json!({"language": "IT"})).await;
    assert_eq!(stored(&h, body["id"].as_i64().unwrap()).1, "IT");
}

#[tokio::test]
async fn add_same_stack_merges() {
    let h = harness().await;
    let (s1, first) = h.add(BOOSTER_BOX, json!({"quantity": 1})).await;
    let (s2, second) = h
        .add(
            BOOSTER_BOX,
            json!({"quantity": 2, "location": "A1", "cost": "3.50"}),
        )
        .await;
    assert_eq!((s1, s2), (StatusCode::CREATED, StatusCode::OK));
    assert_eq!(second["id"], first["id"]);
    assert_eq!(
        text(&second),
        "Added 2× Dominaria United Draft Booster Box to the copies you already had."
    );
    let s = stored(&h, first["id"].as_i64().unwrap());
    assert_eq!((s.3, s.4, s.5.as_str()), (3, Some(350), "A1"));
    // blank fields leave the stack's own
    h.add(BOOSTER_BOX, json!({"quantity": 1})).await;
    let s = stored(&h, first["id"].as_i64().unwrap());
    assert_eq!((s.3, s.4, s.5.as_str()), (4, Some(350), "A1"));
}

#[tokio::test]
async fn add_with_existing_duplicate_stacks_merges_into_the_oldest() {
    let h = harness().await;
    let (_, first) = h.add(BOOSTER_BOX, json!({"quantity": 1})).await;
    let first = first["id"].as_i64().unwrap();
    let twin =
        h.db.with(|c| {
            c.execute(
                "INSERT INTO collection_item(printing_id, quantity, created_at, updated_at) \
                 SELECT printing_id, 4, created_at, updated_at FROM collection_item WHERE id = ?1",
                [first],
            )?;
            Ok(c.last_insert_rowid())
        })
        .unwrap();
    let (status, resp) = h.add(BOOSTER_BOX, json!({"quantity": 2})).await;
    assert_eq!(
        (status, resp["id"].as_i64().unwrap()),
        (StatusCode::OK, first)
    );
    assert_eq!((stored(&h, first).3, stored(&h, twin).3), (3, 4));
}

#[tokio::test]
async fn add_product_without_language_field() {
    let h = harness().await;
    let (status, body) = h
        .send(
            "POST",
            "/api/collection/",
            Some(json!({"printing": PLAYMAT, "quantity": 1})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(stored(&h, body["id"].as_i64().unwrap()).1, "EN");
}

#[tokio::test]
async fn blank_condition_takes_the_default_from_the_settings() {
    let h = harness().await;
    h.db.with(|c| Ok(c.execute("UPDATE settings SET default_condition = 'EX'", [])?))
        .unwrap();
    let (_, body) = h
        .send(
            "POST",
            "/api/collection/",
            Some(json!({"printing": SHEOLDRED, "quantity": 1})),
        )
        .await;
    assert_eq!(stored(&h, body["id"].as_i64().unwrap()).0, "EX");
}

#[tokio::test]
async fn unknown_printing_is_400() {
    let h = harness().await;
    let (status, body) = h.add("mtg:zzz:1", json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["printing"], json!(["Unknown catalog printing."]));
    assert_eq!(count(&h), 0);
}

#[tokio::test]
async fn lot_is_the_code_of_an_existing_lot() {
    let h = harness().await;
    let lot_id = lot(&h, "PL-0001");
    let (status, body) = h.add(SHEOLDRED, json!({"lot": "pl-0001"})).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(stored(&h, body["id"].as_i64().unwrap()).6, Some(lot_id));
    let (status, body) = h.add(THOUGHTSEIZE, json!({"lot": "PL-0009"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["lot"], json!(["Unknown purchase lot 'PL-0009'."]));
    assert_eq!(count(&h), 1);
}

#[tokio::test]
async fn edit_changes_only_the_copy() {
    let h = harness().await;
    let (_, body) = h.add(SHEOLDRED, json!({})).await;
    let id = body["id"].as_i64().unwrap();
    let (status, _) = h
        .send(
            "PUT",
            &format!("/api/collection/{id}/"),
            Some(json!({"name": "X", "condition": "LP", "language": "IT", "foil": true, "quantity": 5})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let s = stored(&h, id);
    assert_eq!((s.0.as_str(), s.3), ("LP", 5));
    assert_eq!(
        h.get_raw(&format!("/api/collection/{id}/"), true).await.1["name"],
        "Sheoldred, the Apocalypse"
    );
}

#[tokio::test]
async fn edit_product_keeps_nm_non_foil() {
    let h = harness().await;
    let (_, body) = h.add(BOOSTER_BOX, json!({})).await;
    let id = body["id"].as_i64().unwrap();
    h.send(
        "PUT",
        &format!("/api/collection/{id}/"),
        Some(json!({"condition": "PL", "language": "EN", "foil": true, "quantity": 1})),
    )
    .await;
    let s = stored(&h, id);
    assert_eq!((s.0.as_str(), s.2), ("NM", false));
}

#[tokio::test]
async fn edit_keeps_what_it_does_not_send() {
    let h = harness().await;
    let lot_id = lot(&h, "PL-0002");
    let (_, body) = h
        .add(
            SHEOLDRED,
            json!({"cost": "1.25", "location": "B2", "lot": "PL-0002"}),
        )
        .await;
    let id = body["id"].as_i64().unwrap();
    let url = format!("/api/collection/{id}/");
    let (status, _) = h
        .send(
            "PUT",
            &url,
            Some(json!({"condition": "NM", "language": "EN", "quantity": 3})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        stored(&h, id),
        (
            "NM".into(),
            "EN".into(),
            false,
            3,
            Some(125),
            "B2".into(),
            Some(lot_id)
        )
    );
    // sent blank: cleared
    h.send(
        "PUT",
        &url,
        Some(json!({"condition": "NM", "language": "EN", "quantity": 3, "cost": "", "location": "", "lot": null})),
    )
    .await;
    assert_eq!(
        stored(&h, id),
        ("NM".into(), "EN".into(), false, 3, None, "".into(), None)
    );
    // an unknown lot changes nothing
    let (status, body) = h
        .send(
            "PUT",
            &url,
            Some(json!({"condition": "LP", "language": "EN", "quantity": 9, "lot": "PL-0077"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["lot"], json!(["Unknown purchase lot 'PL-0077'."]));
    assert_eq!(stored(&h, id).3, 3);
    // condition, language and quantity are required
    let (status, body) = h.send("PUT", &url, Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for f in ["condition", "language", "quantity"] {
        assert_eq!(body[f], json!(["This field is required."]), "{f}");
    }
}

#[tokio::test]
async fn edit_and_delete_item() {
    let h = harness().await;
    let (_, body) = h.add(THOUGHTSEIZE, json!({"quantity": 2})).await;
    let id = body["id"].as_i64().unwrap();
    let url = format!("/api/collection/{id}/");
    let (status, data) = h.get_raw(&url, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            &data["name"],
            &data["set_code"],
            &data["quantity"],
            &data["printing"],
            &data["number"],
            &data["kind"],
            &data["game"]
        ),
        (
            &json!("Thoughtseize"),
            &json!("2XM"),
            &json!(2),
            &json!(THOUGHTSEIZE),
            &json!("107"),
            &json!("card"),
            &json!("mtg")
        )
    );
    assert_eq!(data["has_listing"], json!(false));
    for gone in [
        "collector_number",
        "is_product",
        "category_id",
        "category_name",
    ] {
        assert!(data.get(gone).is_none(), "{gone}");
    }
    let mut put = data.clone();
    put["quantity"] = json!(9);
    put["foil"] = json!(true);
    let (status, resp) = h.send("PUT", &url, Some(put)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text(&resp), "Saved Thoughtseize.");
    let s = stored(&h, id);
    assert_eq!((s.3, s.2), (9, true));
    let (status, resp) = h.send("DELETE", &url, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text(&resp), "Removed Thoughtseize from the collection.");
    assert_eq!(count(&h), 0);
}

#[tokio::test]
async fn collection_item_stores_no_price() {
    let h = harness().await;
    let columns: Vec<String> =
        h.db.with(|c| {
            let mut stmt = c.prepare("SELECT name FROM pragma_table_info('collection_item')")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .unwrap();
    assert!(!columns.iter().any(|c| c == "price" || c == "price_cents"));
}

#[tokio::test]
async fn add_ignores_price_in_body() {
    let h = harness().await;
    let (status, _) = h.add(SHEOLDRED, json!({"price": "abc"})).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn bad_numbers_are_field_errors() {
    let h = harness().await;
    let cases = [
        (
            "quantity",
            json!(0),
            "Ensure this value is greater than or equal to 1.",
        ),
        (
            "quantity",
            json!(-1),
            "Ensure this value is greater than or equal to 1.",
        ),
        ("quantity", json!("abc"), "Enter a whole number."),
        (
            "quantity",
            json!(10_000_000_000i64),
            "Ensure this value is less than or equal to 2147483647.",
        ),
        ("cost", json!("1,50"), "Use a dot as the decimal separator."),
        (
            "cost",
            json!("-2"),
            "Ensure this value is greater than or equal to 0.",
        ),
    ];
    for (field, value, message) in cases {
        let (status, body) = h.add(SHEOLDRED, json!({ field: value })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}={value}");
        assert_eq!(body[field], json!([message]), "{field}={value}");
        assert_eq!(count(&h), 0, "{field}={value}");
    }
    // the same on an edit leaves the item as it was
    let (_, body) = h.add(SHEOLDRED, json!({"quantity": 2})).await;
    let url = format!("/api/collection/{}/", body["id"]);
    let (status, body) = h
        .send(
            "PUT",
            &url,
            Some(json!({"condition": "NM", "language": "EN", "quantity": -1, "cost": "1,50"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.get("quantity").is_some() && body.get("cost").is_some());
    assert_eq!(count(&h), 1);
}

#[tokio::test]
async fn bad_choices_and_missing_fields_are_field_errors() {
    let h = harness().await;
    let (status, body) = h
        .add(SHEOLDRED, json!({"condition": "XX", "language": "ZZ"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["condition"],
        json!(["Select a valid choice. XX is not one of the available choices."])
    );
    assert_eq!(
        body["language"],
        json!(["Select a valid choice. ZZ is not one of the available choices."])
    );
    let (status, body) = h.send("POST", "/api/collection/", Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["printing"], json!(["This field is required."]));
    assert_eq!(body["quantity"], json!(["This field is required."]));
    assert_eq!(count(&h), 0);
}

#[tokio::test]
async fn merging_cannot_overflow_the_quantity() {
    let h = harness().await;
    h.add(SHEOLDRED, json!({"quantity": 2_147_483_647i64}))
        .await;
    let (status, body) = h.add(SHEOLDRED, json!({"quantity": 1})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.get("quantity").is_some());
}

#[tokio::test]
async fn list_on_is_refused_until_sale() {
    let h = harness().await;
    let (status, body) = h.add(SHEOLDRED, json!({"list_on": ["ct"]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["list_on"],
        json!(["Listing on the markets comes with the sale features."])
    );
    assert_eq!(count(&h), 0);
    let (status, _) = h.add(SHEOLDRED, json!({"list_on": []})).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn unknown_item_is_404() {
    let h = harness().await;
    let put = json!({"condition": "NM", "language": "EN", "quantity": 1});
    for (method, body) in [("GET", None), ("PUT", Some(put)), ("DELETE", None)] {
        for id in ["999", "abc"] {
            let (status, _) = h
                .send(method, &format!("/api/collection/{id}/"), body.clone())
                .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {id}");
        }
    }
}
