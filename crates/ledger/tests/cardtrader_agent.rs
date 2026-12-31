//! The CardTrader API agent: who am I, inventory, products, offers (fixtures built from the API documentation).

use ledger::cardtrader::agent::CtApiAgent;
use ledger::cardtrader::client::CtClient;
use ledger::sync::session::AgentCall;
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const EXPORT: &str = include_str!("fixtures/cardtrader-api/products-export.json");
const MARKET: &str = include_str!("fixtures/cardtrader-api/marketplace-products.json");

fn agent(server: &MockServer) -> CtApiAgent {
    CtApiAgent::new(
        CtClient::new(server.uri(), "t0k".into()),
        std::env::temp_dir(),
    )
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
