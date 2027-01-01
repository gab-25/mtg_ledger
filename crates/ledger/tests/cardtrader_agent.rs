//! The CardTrader API agent: who am I, inventory, products, offers (fixtures built from the API documentation).

use ledger::cardtrader::agent::CtApiAgent;
use ledger::cardtrader::client::CtClient;
use ledger::sync::session::AgentCall;
use serde_json::{json, Value};
use std::time::Duration;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const EXPORT: &str = include_str!("fixtures/cardtrader-api/products-export.json");
const ORDERS: &str = include_str!("fixtures/cardtrader-api/orders-paid.json");
const MARKET: &str = include_str!("fixtures/cardtrader-api/marketplace-products.json");

fn agent(server: &MockServer) -> CtApiAgent {
    CtApiAgent::new(
        CtClient::new(server.uri(), "t0k".into()),
        std::env::temp_dir(),
    )
    .with_job_polling(Duration::from_millis(5), Duration::from_millis(400))
}

async fn mount(server: &MockServer, p: &str, body: &str) {
    Mock::given(method("GET"))
        .and(path(p))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body.to_string(), "application/json"))
        .mount(server)
        .await;
}

#[tokio::test]
async fn whoami_answers_the_username() {
    let server = MockServer::start().await;
    mount(
        &server,
        "/info",
        r#"{"id":3,"name":"App","shared_secret":"x","user_id":603950}"#,
    )
    .await;
    let v = agent(&server).call(json!({"cmd": "whoami"})).await.unwrap();
    assert_eq!(v, json!({"username": "603950"}));
}

#[tokio::test]
async fn read_inventory_maps_products_with_their_tag() {
    let server = MockServer::start().await;
    mount(&server, "/products/export", EXPORT).await;
    let v = agent(&server)
        .call(json!({"cmd": "readInventory", "settle": true}))
        .await
        .unwrap();
    let rows = v.as_array().unwrap();
    // The Pokemon product (game 5) is not Magic.
    assert_eq!(rows.len(), 2);
    let r = &rows[0];
    assert_eq!(r["market_listing_id"], "108455069");
    assert_eq!(r["tag"], "mtgledger:42");
    assert_eq!(r["quantity"], 2);
    assert_eq!(r["price"], "1.50");
    assert_eq!(r["condition"], "NM");
    assert_eq!(r["language"], "IT");
    assert_eq!(r["foil"], true);
    assert_eq!(r["ct_blueprint_id"], 7480);
    assert_eq!(r["collector_number"], "247");
    assert_eq!(r["name"], "Tranquil Cove");
    assert_eq!(r["edit"]["blueprint_id"], 7480);
    assert_eq!(r["edit"]["tag"], "ct-tag-1");
    assert_eq!(r["edit"]["properties_hash"]["mtg_language"], "it");
    // Sealed: no condition, no tag.
    assert_eq!(rows[1]["condition"], "");
    assert_eq!(rows[1]["tag"], "");
    assert_eq!(rows[1]["language"], "EN");
}

#[tokio::test]
async fn read_products_marks_a_missing_product_null() {
    let server = MockServer::start().await;
    mount(&server, "/products/export", EXPORT).await;
    let v = agent(&server)
        .call(json!({"cmd": "readProducts", "productIds": ["108455069", "999"]}))
        .await
        .unwrap();
    assert_eq!(v["108455069"]["tag"], "mtgledger:42");
    assert_eq!(v["999"], Value::Null);
}

#[tokio::test]
async fn read_offers_maps_the_marketplace_in_eur_and_skips_signed_altered_graded() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/marketplace/products"))
        .and(query_param("blueprint_id", "10050"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(MARKET.to_string(), "application/json"),
        )
        .mount(&server)
        .await;
    let v = agent(&server)
        .call(json!({"cmd": "readOffers", "blueprintId": 10050, "wants": [], "seller": "603950"}))
        .await
        .unwrap();
    let offers = v.as_array().unwrap();
    // USD, signed, altered, graded and priceless offers are out; the user's own offer is not (lowest_offer drops it).
    assert_eq!(offers.len(), 2);
    assert_eq!(offers[0]["seller"], "41687");
    assert_eq!(offers[0]["price"], "1.50");
    assert_eq!(offers[0]["condition"], "NM");
    assert_eq!(offers[0]["language"], "EN");
    assert_eq!(offers[0]["foil"], true);
    assert_eq!(offers[0]["quantity"], 4);
    assert_eq!(offers[1]["seller"], "603950");
    assert_eq!(offers[1]["price"], "12.34");
    assert_eq!(offers[1]["condition"], "EX");
    assert_eq!(offers[1]["language"], "DE");
}

#[tokio::test]
async fn unknown_command_is_an_error() {
    let server = MockServer::start().await;
    let err = agent(&server)
        .call(json!({"cmd": "frobnicate"}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("frobnicate"), "{err}");
}

fn create_rows() -> Value {
    json!([
        {"listingId": 7, "blueprintId": 13, "quantity": 4, "price": "3.5", "condition": "NM",
         "language": "IT", "foil": true, "comment": "hello", "isProduct": false},
        {"listingId": 8, "blueprintId": 14, "quantity": 1, "price": "20", "condition": "",
         "language": "EN", "foil": false, "comment": "", "isProduct": true},
    ])
}

async fn mount_bulk_create(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/products/bulk_create"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"job": "abc-123"})))
        .mount(server)
        .await;
}

#[tokio::test]
async fn create_products_bulk_creates_with_the_tag_and_waits_for_the_job() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/products/bulk_create"))
        .and(body_json(json!({"products": [
            {"blueprint_id": 13, "quantity": 4, "price": 3.5, "user_data_field": "mtgledger:7", "error_mode": "strict",
             "description": "hello",
             "properties": {"condition": "Near Mint", "mtg_foil": true, "mtg_language": "it"}},
            {"blueprint_id": 14, "quantity": 1, "price": 20.0, "user_data_field": "mtgledger:8", "error_mode": "strict",
             "properties": {"mtg_language": "en"}},
        ]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"job": "abc-123"})))
        .expect(1)
        .mount(&server)
        .await;
    // First "running", then "completed" (the earlier mount wins until it is used up).
    Mock::given(method("GET"))
        .and(path("/jobs/abc-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"state": "running"})))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/jobs/abc-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "completed",
            "results": [
                {"result": "ok", "job_index": 0, "product_id": 1},
                {"result": "ok", "job_index": 1, "product_id": 2},
            ],
        })))
        .with_priority(2)
        .mount(&server)
        .await;
    let v = agent(&server)
        .call(json!({"cmd": "createProducts", "rows": create_rows()}))
        .await
        .unwrap();
    assert_eq!(v, json!({"created": 2, "errors": [], "warnings": []}));
}

#[tokio::test]
async fn create_products_sends_mint_as_near_mint_and_no_foil_property_for_a_non_foil_card() {
    let server = MockServer::start().await;
    // Magic singles have no "Mint" condition, and a blueprint without `mtg_foil` (tokens) refuses it in strict
    // mode: a non-foil card leaves it out (CardTrader's default is non-foil).
    Mock::given(method("POST"))
        .and(path("/products/bulk_create"))
        .and(body_json(json!({"products": [
            {"blueprint_id": 13, "quantity": 1, "price": 2.0, "user_data_field": "mtgledger:9", "error_mode": "strict",
             "properties": {"condition": "Near Mint", "mtg_language": "en"}},
        ]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"job": "abc-123"})))
        .expect(1)
        .mount(&server)
        .await;
    mount(
        &server,
        "/jobs/abc-123",
        r#"{"state":"completed","results":[{"result":"ok","job_index":0,"product_id":1}]}"#,
    )
    .await;
    let rows = json!([{"listingId": 9, "blueprintId": 13, "quantity": 1, "price": "2", "condition": "M",
        "language": "EN", "foil": false, "comment": "", "isProduct": false}]);
    let v = agent(&server)
        .call(json!({"cmd": "createProducts", "rows": rows}))
        .await
        .unwrap();
    assert_eq!(v["created"], 1);
    assert_eq!(v["errors"], json!([]));
}

#[tokio::test]
async fn create_products_reports_rejected_rows() {
    let server = MockServer::start().await;
    mount_bulk_create(&server).await;
    mount(
        &server,
        "/jobs/abc-123",
        r#"{"state":"completed","results":[
            {"result":"ok","job_index":0,"product_id":1},
            {"result":"error","job_index":1,"errors":{"blueprint_id":["Blueprint cant be blank"]}}]}"#,
    )
    .await;
    let v = agent(&server)
        .call(json!({"cmd": "createProducts", "rows": create_rows()}))
        .await
        .unwrap();
    assert_eq!(v["created"], 1);
    assert_eq!(
        v["errors"],
        json!([{"listingId": 8, "message": "blueprint_id: Blueprint cant be blank"}])
    );
}

#[tokio::test]
async fn create_products_gives_up_when_the_job_never_ends() {
    let server = MockServer::start().await;
    mount_bulk_create(&server).await;
    mount(&server, "/jobs/abc-123", r#"{"state":"running"}"#).await;
    let err = agent(&server)
        .call(json!({"cmd": "createProducts", "rows": create_rows()}))
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "CardTrader did not finish the product import in time"
    );
}

#[test]
fn a_product_job_is_waited_for_longer_the_more_rows_it_has() {
    use ledger::cardtrader::agent::job_timeout;
    assert_eq!(job_timeout(0), Duration::from_secs(120));
    assert_eq!(job_timeout(1), Duration::from_secs(121));
    assert_eq!(job_timeout(500), Duration::from_secs(620));
}

#[tokio::test]
async fn create_products_rejects_an_invalid_price_without_sending_it() {
    let server = MockServer::start().await;
    mount_bulk_create(&server).await;
    mount(
        &server,
        "/jobs/abc-123",
        r#"{"state":"completed","results":[{"result":"ok","job_index":0,"product_id":1}]}"#,
    )
    .await;
    let mut rows = create_rows();
    rows[0]["price"] = json!("0");
    let v = agent(&server)
        .call(json!({"cmd": "createProducts", "rows": rows}))
        .await
        .unwrap();
    assert_eq!(v["created"], 1);
    assert_eq!(v["errors"][0]["listingId"], 7);
    assert_eq!(v["errors"][0]["message"], "Invalid price \"0\".");
}

#[tokio::test]
async fn update_and_delete_use_the_single_product_endpoints() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/products/55"))
        .and(body_json(json!({
            "quantity": 2, "price": 9.0, "description": "c", "error_mode": "strict",
            "properties": {"condition": "Slightly Played", "mtg_language": "de", "mtg_foil": false},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": "ok"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/products/56"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": "ok"})))
        .expect(1)
        .mount(&server)
        .await;
    let mut a = agent(&server);
    let updated = a
        .call(json!({
            "cmd": "updateProduct", "productId": "55", "blueprintId": 13, "quantity": 2,
            "price": "9", "condition": "EX", "language": "DE", "foil": false, "comment": "c",
            "isProduct": false,
            "current": {"blueprint_id": 13, "tag": "", "properties_hash":
                {"condition": "Near Mint", "mtg_language": "en", "mtg_foil": true}},
        }))
        .await
        .unwrap();
    assert_eq!(updated, Value::Null);
    a.call(json!({"cmd": "deleteProduct", "productId": "56", "blueprintId": 13}))
        .await
        .unwrap();
}

/// The properties `updateProduct` sends for a card (`foil`) whose product has `props` (`None`: not known).
async fn update_properties(foil: bool, props: Option<Value>) -> Value {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/products/55"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": "ok"})))
        .mount(&server)
        .await;
    let mut req = json!({
        "cmd": "updateProduct", "productId": "55", "blueprintId": 13, "quantity": 1, "price": "2",
        "condition": "M", "language": "EN", "foil": foil, "comment": "", "isProduct": false,
    });
    if let Some(p) = props {
        req["current"] = json!({"blueprint_id": 13, "tag": "", "properties_hash": p});
    }
    agent(&server).call(req).await.unwrap();
    let sent = server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
    body["properties"].clone()
}

#[tokio::test]
async fn update_product_sends_the_foil_property_only_for_a_foil_card_or_a_product_that_has_it() {
    assert_eq!(
        update_properties(false, None).await,
        json!({"condition": "Near Mint", "mtg_language": "en"})
    );
    assert_eq!(
        update_properties(true, None).await,
        json!({"condition": "Near Mint", "mtg_language": "en", "mtg_foil": true})
    );
    let no_foil = json!({"condition": "Near Mint", "mtg_language": "en"});
    assert_eq!(
        update_properties(false, Some(no_foil.clone())).await,
        json!({"condition": "Near Mint", "mtg_language": "en"})
    );
    assert_eq!(
        update_properties(true, Some(no_foil)).await,
        json!({"condition": "Near Mint", "mtg_language": "en", "mtg_foil": true})
    );
    let foil = json!({"condition": "Near Mint", "mtg_language": "en", "mtg_foil": true});
    assert_eq!(
        update_properties(false, Some(foil)).await,
        json!({"condition": "Near Mint", "mtg_language": "en", "mtg_foil": false})
    );
}

#[tokio::test]
async fn update_product_leaves_out_a_foil_property_the_product_already_has_with_that_value() {
    // On a blueprint with one finish CardTrader answers "Read only property mtg_foil has been ignored" to any value.
    let non_foil = json!({"condition": "Near Mint", "mtg_language": "en", "mtg_foil": false});
    assert_eq!(
        update_properties(false, Some(non_foil)).await,
        json!({"condition": "Near Mint", "mtg_language": "en"})
    );
    let foil = json!({"condition": "Near Mint", "mtg_language": "en", "mtg_foil": true});
    assert_eq!(
        update_properties(true, Some(foil)).await,
        json!({"condition": "Near Mint", "mtg_language": "en"})
    );
}

#[tokio::test]
async fn create_products_counts_a_row_the_job_answers_with_a_warning_and_reports_the_warning() {
    let server = MockServer::start().await;
    mount_bulk_create(&server).await;
    mount(
        &server,
        "/jobs/abc-123",
        r#"{"state":"completed","results":[
            {"result":"warning","job_index":0,"product_id":1,
             "warnings":{"properties":{"mtg_foil":["Read only property mtg_foil has been ignored"]}}},
            {"result":"ok","job_index":1,"product_id":2}]}"#,
    )
    .await;
    let v = agent(&server)
        .call(json!({"cmd": "createProducts", "rows": create_rows()}))
        .await
        .unwrap();
    // The product exists: a warning is not a failure (the next sync would create it again).
    assert_eq!(v["created"], 2);
    assert_eq!(v["errors"], json!([]));
    assert_eq!(v["warnings"][0]["listingId"], 7);
    let m = v["warnings"][0]["message"].as_str().unwrap();
    assert!(m.contains("mtg_foil") && m.contains("ignored"), "{m}");
}

#[tokio::test]
async fn create_products_rejects_unmapped_condition_and_language_locally() {
    let server = MockServer::start().await;
    mount_bulk_create(&server).await;
    mount(
        &server,
        "/jobs/abc-123",
        r#"{"state":"completed","results":[{"result":"ok","job_index":0,"product_id":2}]}"#,
    )
    .await;
    let mut rows = create_rows();
    rows[0]["condition"] = json!("XX");
    rows[1]["language"] = json!("ZZ");
    let v = agent(&server)
        .call(json!({"cmd": "createProducts", "rows": [rows[0], rows[1]]}))
        .await
        .unwrap();
    assert_eq!(v["created"], 0);
    assert_eq!(
        v["errors"][0]["message"],
        "Unknown condition \"XX\" for CardTrader."
    );
    assert_eq!(
        v["errors"][1]["message"],
        "Unknown language \"ZZ\" for CardTrader."
    );
}

#[tokio::test]
async fn update_product_answers_its_warnings_and_fails_on_unknown_condition() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/products/55"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": "ok",
            "warnings": {"properties": {"mtg_foil": ["Read only property mtg_foil has been ignored"]}},
        })))
        .mount(&server)
        .await;
    let mut a = agent(&server);
    let req = json!({"cmd": "updateProduct", "productId": "55", "quantity": 1, "price": "2",
        "condition": "NM", "language": "EN", "foil": true, "comment": "", "isProduct": false});
    let answer = a.call(req.clone()).await.unwrap();
    let w = answer["warnings"].as_str().unwrap();
    assert!(w.contains("mtg_foil") && w.contains("ignored"), "{w}");
    let mut bad = req;
    bad["condition"] = json!("XX");
    let err = a.call(bad).await.unwrap_err().to_string();
    assert_eq!(err, "Unknown condition \"XX\" for CardTrader.");
}

fn order_stub(id: i64) -> Value {
    json!({"id": id, "state": "paid", "order_items": []})
}

#[tokio::test]
async fn list_orders_reads_every_page() {
    let server = MockServer::start().await;
    let first: Vec<Value> = (1..=100).map(order_stub).collect();
    Mock::given(method("GET"))
        .and(path("/orders"))
        .and(query_param("order_as", "seller"))
        .and(query_param("state", "paid"))
        .and(query_param("limit", "100"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(first))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/orders"))
        .and(query_param("state", "paid"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vec![order_stub(101)]))
        .expect(1)
        .mount(&server)
        .await;
    let v = agent(&server)
        .call(json!({"cmd": "listOrders", "state": "paid"}))
        .await
        .unwrap();
    let ids = v.as_array().unwrap();
    assert_eq!(ids.len(), 101);
    assert_eq!(ids[0], "1");
    assert_eq!(ids[100], "101");
}

async fn mount_paid_orders(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/orders"))
        .and(query_param("state", "paid"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(ORDERS, "application/json"))
        .mount(server)
        .await;
}

#[tokio::test]
async fn read_order_maps_buyer_address_and_lines() {
    let server = MockServer::start().await;
    mount_paid_orders(&server).await;
    let mut a = agent(&server);
    let ids = a
        .call(json!({"cmd": "listOrders", "state": "paid"}))
        .await
        .unwrap();
    assert_eq!(ids, json!(["733733"]));
    // Served from the list: no request to /orders/733733 is mounted.
    let o = a
        .call(json!({"cmd": "readOrder", "orderId": "733733", "state": "paid"}))
        .await
        .unwrap();
    assert_eq!(o["market_order_id"], "733733");
    assert_eq!(o["state"], "paid");
    assert_eq!(o["buyer_username"], "mario.rossi");
    assert_eq!(o["buyer_name"], "Mario Rossi");
    assert_eq!(o["ship_name"], "Mario Rossi");
    assert_eq!(o["ship_street"], "Via Roma 1");
    assert_eq!(o["ship_zip"], "35010");
    assert_eq!(o["ship_city"], "Borgoricco");
    assert_eq!(o["ship_province"], "PD");
    assert_eq!(o["ship_country"], "Italy");
    assert_eq!(o["ship_country_code"], "IT");
    assert_eq!(o["ship_note"], "Citofono 4");
    assert_eq!(o["shipping_method"], "Tracked Letter");
    assert_eq!(o["tracked"], true);
    assert_eq!(o["tracking_code"], "TRK123");
    assert_eq!(o["paid_at"], "2026-12-20T10:15:00.000Z");
    assert_eq!(o["sent_at"], Value::Null);
    assert_eq!(o["items_total"], "8.35");
    assert_eq!(o["shipping_cost"], "2.00");
    assert_eq!(o["market_fee"], "0.50");
    assert_eq!(o["total"], "10.35");
    assert_eq!(o["net"], "9.85");
    assert_eq!(o["currency"], "EUR");
    let items = o["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["market_item_id"], "34");
    assert_eq!(items[0]["market_listing_id"], "19799784");
    assert_eq!(items[0]["name"], "Tranquil Cove");
    assert_eq!(items[0]["expansion"], "Commander 2018");
    assert_eq!(items[0]["condition"], "NM");
    assert_eq!(items[0]["language"], "IT");
    assert_eq!(items[0]["foil"], true);
    assert_eq!(items[0]["quantity"], 2);
    assert_eq!(items[0]["price"], "0.25");
    assert!(items[1].get("market_listing_id").is_none());
    assert_eq!(items[1]["condition"], "EX");
    assert_eq!(items[1]["foil"], false);
    assert_eq!(items[1]["price"], "7.85");
}

#[tokio::test]
async fn read_order_not_listed_falls_back_to_the_order_endpoint() {
    let server = MockServer::start().await;
    let one: Vec<Value> = serde_json::from_str(ORDERS).unwrap();
    Mock::given(method("GET"))
        .and(path("/orders/733733"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&one[0]))
        .expect(1)
        .mount(&server)
        .await;
    let o = agent(&server)
        .call(json!({"cmd": "readOrder", "orderId": "733733", "state": "sent"}))
        .await
        .unwrap();
    assert_eq!(o["buyer_username"], "mario.rossi");
    // The order's own state wins over the list the caller read it from.
    assert_eq!(o["state"], "paid");
}

async fn mount_put(server: &MockServer, p: &str, status: u16, body: Value) {
    Mock::given(method("PUT"))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn mark_shipped_sets_tracking_then_ships() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/orders/55/tracking_code"))
        .and(body_json(json!({"tracking_code": "AB123"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    mount_put(
        &server,
        "/orders/55/ship",
        200,
        json!({"id": 55, "state": "sent"}),
    )
    .await;
    let v = agent(&server)
        .call(json!({"cmd": "markShipped", "orderId": "55", "trackingCode": "  AB123 "}))
        .await
        .unwrap();
    assert_eq!(v, Value::Null);
    let reqs = server.received_requests().await.unwrap();
    assert!(reqs[0].url.path().ends_with("tracking_code"));
    assert!(reqs[1].url.path().ends_with("/ship"));
}

#[tokio::test]
async fn mark_shipped_without_tracking_only_ships() {
    let server = MockServer::start().await;
    mount_put(
        &server,
        "/orders/55/ship",
        200,
        json!({"id": 55, "state": "sent"}),
    )
    .await;
    agent(&server)
        .call(json!({"cmd": "markShipped", "orderId": "55", "trackingCode": "  "}))
        .await
        .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn mark_shipped_reports_the_api_refusal() {
    let server = MockServer::start().await;
    mount_put(
        &server,
        "/orders/55/ship",
        422,
        json!({"errors": ["Order cannot be shipped in this state"]}),
    )
    .await;
    let err = agent(&server)
        .call(json!({"cmd": "markShipped", "orderId": "55", "trackingCode": ""}))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("cannot be shipped"), "{err}");
    assert!(!err.contains("t0k"), "{err}");
}

// --- findBlueprints -------------------------------------------------------------------------------------------------

fn bp_agent(server: &MockServer, dir: &std::path::Path) -> CtApiAgent {
    CtApiAgent::new(CtClient::new(server.uri(), "t0k".into()), dir.to_path_buf())
}

async fn mount_blueprint_api(server: &MockServer, expect: u64) {
    let get = |p: &'static str| Mock::given(method("GET")).and(path(p));
    get("/expansions")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 1, "game_id": 1, "code": "m20", "name": "Core Set 2020"},
            {"id": 2, "game_id": 1, "code": "pm20", "name": "Core Set 2020 Promos"},
            {"id": 3, "game_id": 5, "code": "xyz", "name": "Pokemon Thing"}
        ])))
        .expect(expect)
        .mount(server)
        .await;
    get("/categories")
        .and(query_param("game_id", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 1, "name": "Magic Single Card", "game_id": 1, "properties": []},
            {"id": 3, "name": "Magic Booster Box", "game_id": 1, "properties": []}
        ])))
        .expect(expect)
        .mount(server)
        .await;
    get("/blueprints/export")
        .and(query_param("expansion_id", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 100, "name": "Ponder", "version": null, "game_id": 1, "category_id": 1, "expansion_id": 1,
             "fixed_properties": {"collector_number": "65"}},
            {"id": 101, "name": "Ponder", "version": "Showcase", "game_id": 1, "category_id": 1, "expansion_id": 1,
             "fixed_properties": {"collector_number": "300"}},
            {"id": 102, "name": "Core Booster Box", "version": null, "game_id": 1, "category_id": 3, "expansion_id": 1}
        ])))
        .expect(expect)
        .mount(server)
        .await;
    get("/blueprints/export")
        .and(query_param("expansion_id", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 200, "name": "Ponder", "version": "Promo Pack", "game_id": 1, "category_id": 1, "expansion_id": 2}
        ])))
        .expect(expect)
        .mount(server)
        .await;
}

#[tokio::test]
async fn find_blueprints_lists_every_magic_blueprint() {
    let server = MockServer::start().await;
    mount_blueprint_api(&server, 1).await;
    let dir = tempfile::tempdir().unwrap();
    let v = bp_agent(&server, dir.path())
        .call(json!({"cmd": "findBlueprints", "names": ["Nothing Like It"]}))
        .await
        .unwrap();
    assert_eq!(v["singles"], json!([1]));
    let rows = v["rows"].as_array().unwrap();
    // The Pokemon expansion (game 5) is never asked for; the names do not filter.
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows[0],
        json!({"rid": 100, "n": "Ponder", "c": 1, "xx": "m20", "x": "Core Set 2020", "cn": "65"})
    );
    assert_eq!(rows[1]["n"], "Ponder - Showcase | 300");
    assert_eq!(rows[1]["cn"], "300");
    assert_eq!(rows[2]["n"], "Core Booster Box");
    assert_eq!(rows[2].get("cn"), None);
    // A version without a collector number has no "| number" part.
    assert_eq!(rows[3]["n"], "Ponder - Promo Pack");
    assert_eq!(rows[3]["xx"], "pm20");
}

#[tokio::test]
async fn find_blueprints_uses_a_fresh_cache() {
    let server = MockServer::start().await;
    // expect(1): the second call must not reach the API.
    mount_blueprint_api(&server, 1).await;
    let dir = tempfile::tempdir().unwrap();
    let req = json!({"cmd": "findBlueprints", "names": []});
    let first = bp_agent(&server, dir.path())
        .call(req.clone())
        .await
        .unwrap();
    assert!(dir.path().join("ct-blueprints.json").exists());
    let second = bp_agent(&server, dir.path()).call(req).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

#[tokio::test]
async fn find_blueprints_rebuilds_a_stale_or_corrupt_cache() {
    let server = MockServer::start().await;
    // the first build, then one for the stale file and one for the corrupt one
    mount_blueprint_api(&server, 3).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("ct-blueprints.json");
    let req = json!({"cmd": "findBlueprints", "names": []});
    bp_agent(&server, dir.path())
        .call(req.clone())
        .await
        .unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(25 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let v = bp_agent(&server, dir.path())
        .call(req.clone())
        .await
        .unwrap();
    assert_eq!(v["rows"].as_array().unwrap().len(), 4);
    std::fs::write(&file, "not json").unwrap();
    let v = bp_agent(&server, dir.path()).call(req).await.unwrap();
    assert_eq!(v["rows"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn find_blueprints_failing_expansion_fails_the_call_and_caches_nothing() {
    let server = MockServer::start().await;
    mount(
        &server,
        "/expansions",
        r#"[{"id":1,"game_id":1,"code":"m20","name":"Core Set 2020"}]"#,
    )
    .await;
    mount(
        &server,
        "/categories",
        r#"[{"id":1,"name":"Magic Single Card","game_id":1}]"#,
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/blueprints/export"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let err = bp_agent(&server, dir.path())
        .call(json!({"cmd": "findBlueprints", "names": []}))
        .await;
    assert!(err.is_err());
    assert!(!dir.path().join("ct-blueprints.json").exists());
}
