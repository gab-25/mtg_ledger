//! The CardTrader agent on the official API: answers the same JSON commands as the old page agent, from the API.

use std::path::PathBuf;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::client::CtClient;
use crate::sync::cardtrader::format::{CtEditBase, CtStockRow};
use crate::sync::matching::Offer;
use crate::sync::session::AgentCall;
use crate::sync::types::StockRow;
use crate::text::normalize_number;
use crate::{money, Error, Result};

/// CardTrader's game id of Magic.
const MAGIC_ID: i64 = 1;

pub struct CtApiAgent {
    client: CtClient,
    /// Where the blueprint cache lives (used by the blueprint commands).
    #[allow(dead_code)]
    cache_dir: PathBuf,
}

impl CtApiAgent {
    pub fn new(client: CtClient, cache_dir: PathBuf) -> Self {
        Self { client, cache_dir }
    }

    async fn read_inventory(&self) -> Result<Vec<CtStockRow>> {
        let export = self.client.get("/products/export", &[]).await?;
        let products = export.as_array().ok_or_else(|| {
            Error::Source("CardTrader's products answer is not a list".to_string())
        })?;
        Ok(products
            .iter()
            .filter(|p| p.get("game_id").and_then(Value::as_i64).unwrap_or(MAGIC_ID) == MAGIC_ID)
            .filter_map(to_stock_row)
            .collect())
    }

    async fn read_products(&self, ids: &[String]) -> Result<Value> {
        let rows = self.read_inventory().await?;
        let mut out = serde_json::Map::new();
        for id in ids {
            let row = rows.iter().find(|r| &r.market_listing_id == id);
            out.insert(id.clone(), to_json(row)?);
        }
        Ok(Value::Object(out))
    }

    async fn read_offers(&self, blueprint_id: i64) -> Result<Vec<Offer>> {
        let answer = self
            .client
            .get(
                "/marketplace/products",
                &[("blueprint_id", blueprint_id.to_string())],
            )
            .await?;
        let products = answer
            .get(blueprint_id.to_string())
            .and_then(Value::as_array)
            .ok_or_else(|| {
                Error::Source("CardTrader's offers answer has no products".to_string())
            })?;
        Ok(products.iter().filter_map(to_offer).collect())
    }
}

#[async_trait]
impl AgentCall for CtApiAgent {
    async fn call(&mut self, req: Value) -> Result<Value> {
        let cmd = req.get("cmd").and_then(Value::as_str).unwrap_or("");
        match cmd {
            "whoami" => Ok(json!({"username": self.client.whoami().await?})),
            "readInventory" => Ok(to_json(self.read_inventory().await?)?),
            "readProducts" => {
                let ids: Vec<String> = req
                    .get("productIds")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                self.read_products(&ids).await
            }
            "readOffers" => {
                let id = req
                    .get("blueprintId")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| Error::Source("readOffers needs a blueprintId".to_string()))?;
                Ok(to_json(self.read_offers(id).await?)?)
            }
            other => Err(Error::Source(format!(
                "the CardTrader API agent does not know the command {other:?}"
            ))),
        }
    }
}

// --- mappings (ported from market-agents/src/markets/cardtrader/format.ts) ---------------------------------------

fn condition_from_ct(value: &str) -> String {
    let v = value.trim();
    match v.to_lowercase().as_str() {
        "mint" => "M",
        "near mint" => "NM",
        "slightly played" => "EX",
        "moderately played" => "GD",
        "played" => "LP",
        "heavily played" => "PL",
        "poor" => "PO",
        _ => return v.to_uppercase(),
    }
    .to_string()
}

fn language_from_ct(value: &str) -> String {
    let v = value.trim();
    match v.to_lowercase().as_str() {
        "en" | "english" => "EN",
        "it" | "italian" => "IT",
        "de" | "german" => "DE",
        "fr" | "french" => "FR",
        "es" | "spanish" => "ES",
        "pt" | "portuguese" => "PT",
        "jp" | "ja" | "japanese" => "JP",
        "kr" | "ko" | "korean" => "KO",
        "ru" | "russian" => "RU",
        "zh-cn" | "zh" | "simplified chinese" => "ZHS",
        "zh-tw" => "ZHT",
        _ => return v.to_uppercase(),
    }
    .to_string()
}

fn flag(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "true" | "1" | "yes" | "y" | "x"
        ),
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        _ => false,
    }
}

/// The value of the property whose name ends with `suffix` ("_language" -> "mtg_language").
fn suffixed<'a>(props: &'a serde_json::Map<String, Value>, suffix: &str) -> Option<&'a Value> {
    props
        .iter()
        .find(|(k, _)| k.ends_with(suffix))
        .map(|(_, v)| v)
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(v) => v.to_string(),
    }
}

fn props_of(p: &Value) -> serde_json::Map<String, Value> {
    p.get("properties_hash")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn condition_of(props: &serde_json::Map<String, Value>) -> String {
    match props.get("condition") {
        Some(v) if !text(Some(v)).is_empty() => condition_from_ct(&text(Some(v))),
        _ => String::new(),
    }
}

fn language_of(props: &serde_json::Map<String, Value>) -> String {
    suffixed(props, "_language")
        .map(|v| language_from_ct(&text(Some(v))))
        .unwrap_or_default()
}

/// A product of `GET /products/export` as an inventory row; `None` when it has no id.
fn to_stock_row(p: &Value) -> Option<CtStockRow> {
    let id = p.get("id").and_then(Value::as_i64)?;
    let props = props_of(p);
    let blueprint_id = p.get("blueprint_id").and_then(Value::as_i64).unwrap_or(0);
    let cents = p.get("price_cents").and_then(Value::as_i64);
    Some(CtStockRow {
        row: StockRow {
            market_listing_id: id.to_string(),
            cm_product_id: None,
            ct_blueprint_id: (blueprint_id != 0).then_some(blueprint_id),
            name: text(p.get("name_en")).trim().to_string(),
            // The export does not carry the expansion code.
            set_code: String::new(),
            collector_number: normalize_number(&text(props.get("collector_number"))),
            condition: condition_of(&props),
            language: language_of(&props),
            foil: flag(suffixed(&props, "_foil")),
            quantity: p.get("quantity").and_then(Value::as_i64),
            price: Some(money::to_api(cents).unwrap_or_else(|| "0.00".to_string())),
        },
        tag: text(p.get("user_data_field")).trim().to_string(),
        edit: Some(CtEditBase {
            blueprint_id,
            tag: text(p.get("tag")),
            properties_hash: Value::Object(props),
        }),
    })
}

/// A marketplace product as an offer: the price in EUR (`price.cents` when `price.currency` is EUR, else skipped, never
/// 0); signed, altered, graded and priceless products are skipped. The seller is the user id.
fn to_offer(p: &Value) -> Option<Offer> {
    let props = props_of(p);
    if p.get("graded").and_then(Value::as_bool) == Some(true)
        || props.get("signed").and_then(Value::as_bool) == Some(true)
        || props.get("altered").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let price = p.get("price")?;
    if price.get("currency").and_then(Value::as_str) != Some("EUR") {
        return None;
    }
    let cents = price.get("cents").and_then(Value::as_i64)?;
    Some(Offer {
        seller: p
            .pointer("/user/id")
            .and_then(Value::as_i64)
            .map(|i| i.to_string())
            .unwrap_or_default(),
        price: money::to_api(Some(cents))?,
        condition: condition_of(&props),
        language: language_of(&props),
        foil: flag(suffixed(&props, "_foil")),
        quantity: p.get("quantity").and_then(Value::as_i64).unwrap_or(0),
    })
}

fn to_json<T: serde::Serialize>(value: T) -> Result<Value> {
    serde_json::to_value(value).map_err(|e| Error::Source(e.to_string()))
}
