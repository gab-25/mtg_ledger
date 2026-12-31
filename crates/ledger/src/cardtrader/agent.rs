//! The CardTrader agent on the official API: answers the same JSON commands as the old page agent, from the API.

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Method;
use serde_json::{json, Value};

use super::client::CtClient;
use crate::sync::cardtrader::format::{user_data_tag, CtEditBase, CtStockRow};
use crate::sync::matching::Offer;
use crate::sync::session::AgentCall;
use crate::sync::types::StockRow;
use crate::text::normalize_number;
use crate::{money, Error, Result};

/// CardTrader's game id of Magic.
const MAGIC_ID: i64 = 1;

/// `GET /jobs/:uuid` allows one request per second; a job is waited for this long.
const JOB_POLL_INTERVAL: Duration = Duration::from_secs(1);
const JOB_TIMEOUT: Duration = Duration::from_secs(120);

pub struct CtApiAgent {
    client: CtClient,
    /// Where the blueprint cache lives (used by the blueprint commands).
    #[allow(dead_code)]
    cache_dir: PathBuf,
    job_poll_interval: Duration,
    job_timeout: Duration,
}

impl CtApiAgent {
    pub fn new(client: CtClient, cache_dir: PathBuf) -> Self {
        Self {
            client,
            cache_dir,
            job_poll_interval: JOB_POLL_INTERVAL,
            job_timeout: JOB_TIMEOUT,
        }
    }

    /// How often and for how long a product job is polled (tests use a few milliseconds).
    pub fn with_job_polling(mut self, interval: Duration, timeout: Duration) -> Self {
        self.job_poll_interval = interval;
        self.job_timeout = timeout;
        self
    }

    /// Creates the products of `rows` with one `bulk_create` and waits for its job. The job's results keep the
    /// position of the payload (`job_index`), so they are matched to the rows by position. A row that cannot be
    /// built (bad price) or that the job rejects is reported in `errors`; the others count as created.
    async fn create_products(&self, rows: &[Value]) -> Result<Value> {
        let mut errors: Vec<Value> = Vec::new();
        let mut listing_ids: Vec<i64> = Vec::new();
        let mut products: Vec<Value> = Vec::new();
        for row in rows {
            let listing_id = row.get("listingId").and_then(Value::as_i64).unwrap_or(0);
            match create_body(row, listing_id) {
                Ok(body) => {
                    listing_ids.push(listing_id);
                    products.push(body);
                }
                Err(e) => errors.push(json!({"listingId": listing_id, "message": e.to_string()})),
            }
        }
        if products.is_empty() {
            return Ok(json!({"created": 0, "errors": errors}));
        }
        let started = self
            .client
            .send(
                Method::POST,
                "/products/bulk_create",
                Some(json!({"products": products})),
            )
            .await?;
        let uuid = started
            .get("job")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Source("CardTrader did not start a product job".to_string()))?;
        let job = self.wait_for_job(uuid).await?;
        let results = job
            .get("results")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut created = 0;
        for (index, listing_id) in listing_ids.iter().enumerate() {
            let result = results
                .iter()
                .find(|r| r.get("job_index").and_then(Value::as_u64) == Some(index as u64));
            match result.map(|r| r.get("result").and_then(Value::as_str)) {
                Some(Some("ok" | "warning")) => created += 1,
                Some(_) => errors.push(json!({
                    "listingId": listing_id,
                    "message": job_errors(result.and_then(|r| r.get("errors"))),
                })),
                None => errors.push(json!({
                    "listingId": listing_id,
                    "message": "CardTrader returned no result for this product",
                })),
            }
        }
        Ok(json!({"created": created, "errors": errors}))
    }

    /// Polls the job until it is no longer pending or running.
    async fn wait_for_job(&self, uuid: &str) -> Result<Value> {
        let start = tokio::time::Instant::now();
        loop {
            tokio::time::sleep(self.job_poll_interval).await;
            let job = self.client.get(&format!("/jobs/{uuid}"), &[]).await?;
            match job.get("state").and_then(Value::as_str) {
                Some("completed") => return Ok(job),
                Some("unprocessable") => {
                    return Err(Error::Source(
                        "CardTrader could not process the product import".to_string(),
                    ))
                }
                _ => {}
            }
            if start.elapsed() >= self.job_timeout {
                return Err(Error::Source(
                    "CardTrader did not finish the product import in time".to_string(),
                ));
            }
        }
    }

    async fn update_product(&self, req: &Value) -> Result<Value> {
        let id = product_id(req)?;
        let body = update_body(req)?;
        self.client
            .send(Method::PUT, &format!("/products/{id}"), Some(body))
            .await?;
        Ok(Value::Null)
    }

    async fn delete_product(&self, req: &Value) -> Result<Value> {
        let id = product_id(req)?;
        self.client
            .send(Method::DELETE, &format!("/products/{id}"), None)
            .await?;
        Ok(Value::Null)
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
            "createProducts" => {
                let rows = req
                    .get("rows")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                self.create_products(&rows).await
            }
            "updateProduct" => self.update_product(&req).await,
            "deleteProduct" => self.delete_product(&req).await,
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

fn condition_to_ct(code: &str) -> Option<&'static str> {
    Some(match code {
        "M" => "Mint",
        "NM" => "Near Mint",
        "EX" => "Slightly Played",
        "GD" => "Moderately Played",
        "LP" | "PL" => "Played",
        "PO" => "Poor",
        _ => return None,
    })
}

fn language_to_ct(code: &str) -> Option<&'static str> {
    Some(match code {
        "EN" => "en",
        "IT" => "it",
        "DE" => "de",
        "FR" => "fr",
        "ES" => "es",
        "PT" => "pt",
        "JP" => "jp",
        "KO" => "kr",
        "RU" => "ru",
        "ZHS" => "zh-CN",
        "ZHT" => "zh-TW",
        _ => return None,
    })
}

/// A price as CardTrader takes it (two decimals); a missing or non-positive price is an error.
fn ct_price(price: &Value) -> Result<Value> {
    let n = match price {
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Number(n) => n.as_f64(),
        _ => None,
    };
    match n {
        Some(n) if n.is_finite() && n > 0.0 => {
            let rounded: f64 = format!("{n:.2}").parse().unwrap_or(n);
            Ok(json!(rounded))
        }
        _ => Err(Error::Source(format!(
            "Invalid price \"{}\".",
            text(Some(price))
        ))),
    }
}

fn str_of<'a>(req: &'a Value, key: &str) -> &'a str {
    req.get(key).and_then(Value::as_str).unwrap_or("")
}

fn condition_property(req: &Value) -> String {
    let code = str_of(req, "condition");
    condition_to_ct(code).unwrap_or(code).to_string()
}

fn language_property(req: &Value) -> String {
    let code = str_of(req, "language");
    language_to_ct(code)
        .map(str::to_string)
        .unwrap_or_else(|| code.to_lowercase())
}

/// One product of `bulk_create`. Sealed products have no condition and no foil.
fn create_body(row: &Value, listing_id: i64) -> Result<Value> {
    let sealed = flag(row.get("isProduct"));
    let mut properties = serde_json::Map::new();
    if !sealed {
        properties.insert("condition".into(), json!(condition_property(row)));
        properties.insert("mtg_foil".into(), json!(flag(row.get("foil"))));
    }
    properties.insert("mtg_language".into(), json!(language_property(row)));
    let mut body = json!({
        "blueprint_id": row.get("blueprintId").and_then(Value::as_i64).unwrap_or(0),
        "quantity": row.get("quantity").and_then(Value::as_i64).unwrap_or(0),
        "price": ct_price(row.get("price").unwrap_or(&Value::Null))?,
        "user_data_field": user_data_tag(listing_id),
        "properties": properties,
    });
    let comment = str_of(row, "comment");
    if !comment.is_empty() {
        body["description"] = json!(comment);
    }
    Ok(body)
}

fn product_id(req: &Value) -> Result<String> {
    let id = str_of(req, "productId");
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::Source(
            "the CardTrader command needs a numeric productId".to_string(),
        ));
    }
    Ok(id.to_string())
}

/// The body of `PUT /products/:id`: quantity, price, description and the properties the product has (named as in
/// its own `properties_hash`, `current`; the usual names without it).
fn update_body(req: &Value) -> Result<Value> {
    let sealed = flag(req.get("isProduct"));
    let props = req
        .pointer("/current/properties_hash")
        .and_then(Value::as_object)
        .cloned();
    let has = |name: &str| props.as_ref().is_none_or(|p| p.contains_key(name));
    let mut properties = serde_json::Map::new();
    if !sealed && has("condition") {
        properties.insert("condition".into(), json!(condition_property(req)));
    }
    let language_name = match &props {
        Some(p) => p.keys().find(|k| k.ends_with("_language")).cloned(),
        None => Some("mtg_language".to_string()),
    };
    if let Some(name) = language_name {
        properties.insert(name, json!(language_property(req)));
    }
    let foil_name = match &props {
        Some(p) => p.keys().find(|k| k.ends_with("_foil")).cloned(),
        None => Some("mtg_foil".to_string()),
    };
    if let (false, Some(name)) = (sealed, foil_name) {
        properties.insert(name, json!(flag(req.get("foil"))));
    }
    Ok(json!({
        "quantity": req.get("quantity").and_then(Value::as_i64).unwrap_or(0),
        "price": ct_price(req.get("price").unwrap_or(&Value::Null))?,
        "description": str_of(req, "comment"),
        "properties": properties,
    }))
}

/// The messages of a job result's `errors` ({"field": ["message", ...]}) as one text.
fn job_errors(errors: Option<&Value>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(map) = errors.and_then(Value::as_object) {
        for (field, messages) in map {
            let list: Vec<String> = match messages {
                Value::Array(a) => a.iter().map(|m| text(Some(m))).collect(),
                other => vec![text(Some(other))],
            };
            parts.push(format!("{field}: {}", list.join(", ")));
        }
    }
    if parts.is_empty() {
        "CardTrader rejected the product".to_string()
    } else {
        parts.join("; ")
    }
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
