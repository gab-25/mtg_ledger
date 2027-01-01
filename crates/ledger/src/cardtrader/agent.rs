//! The CardTrader agent on the official API: answers the same JSON commands as the old page agent, from the API.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Method;
use serde_json::{json, Value};

use super::client::CtClient;
use crate::sync::cardtrader::format::{
    user_data_tag, CtBlueprint, CtBlueprints, CtEditBase, CtStockRow,
};
use crate::sync::matching::Offer;
use crate::sync::session::AgentCall;
use crate::sync::types::{OrderItemRow, OrderRow, OrderState, StockRow};
use crate::text::normalize_number;
use crate::{money, Error, Result};

/// CardTrader's game id of Magic.
const MAGIC_ID: i64 = 1;

/// `GET /jobs/:uuid` allows one request per second; a job is waited for this long.
const JOB_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// How long a product job is waited for, plus `JOB_TIMEOUT_PER_ROW` for each of its rows.
const JOB_TIMEOUT: Duration = Duration::from_secs(120);
const JOB_TIMEOUT_PER_ROW: Duration = Duration::from_secs(1);

/// How long a product job of `rows` rows is waited for (a big import takes CardTrader longer).
pub fn job_timeout(rows: usize) -> Duration {
    JOB_TIMEOUT + JOB_TIMEOUT_PER_ROW * u32::try_from(rows).unwrap_or(u32::MAX)
}

/// The blueprint list is rebuilt once a day (new expansions come a few times a year).
const BLUEPRINTS_TTL: Duration = Duration::from_secs(24 * 3600);
const BLUEPRINTS_CACHE: &str = "ct-blueprints.json";

/// At most this many pages of each orders list are read per run (as `MAX_ORDER_PAGES` of the old page agent).
const MAX_ORDER_PAGES: u32 = 5;
/// The most orders `GET /orders` returns in a page.
const ORDERS_PAGE_SIZE: usize = 100;

pub struct CtApiAgent {
    client: CtClient,
    /// Where the blueprint cache lives.
    cache_dir: PathBuf,
    job_poll_interval: Duration,
    /// Test only: a fixed job timeout instead of `job_timeout(rows)`.
    job_timeout: Option<Duration>,
    /// The orders `listOrders` read, by id: `readOrder` answers from here without a second request.
    orders: HashMap<String, Value>,
}

impl CtApiAgent {
    pub fn new(client: CtClient, cache_dir: PathBuf) -> Self {
        Self {
            client,
            cache_dir,
            job_poll_interval: JOB_POLL_INTERVAL,
            job_timeout: None,
            orders: HashMap::new(),
        }
    }

    /// How often a product job is polled (tests use a few milliseconds).
    pub fn with_job_poll_interval(mut self, interval: Duration) -> Self {
        self.job_poll_interval = interval;
        self
    }

    /// How often and for how long a product job is polled (tests use a few milliseconds).
    pub fn with_job_polling(mut self, interval: Duration, timeout: Duration) -> Self {
        self.job_poll_interval = interval;
        self.job_timeout = Some(timeout);
        self
    }

    /// Creates the products of `rows` with one `bulk_create` and waits for its job. The job's results keep the
    /// position of the payload (`job_index`), so they are matched to the rows by position. A row that cannot be
    /// built (bad price) or that the job rejects is reported in `errors`; the others count as created, and what
    /// CardTrader warned about while creating them is reported in `warnings` (the product exists all the same).
    async fn create_products(&self, rows: &[Value]) -> Result<Value> {
        let mut errors: Vec<Value> = Vec::new();
        let mut warnings: Vec<Value> = Vec::new();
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
            return Ok(json!({"created": 0, "errors": errors, "warnings": warnings}));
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
        let timeout = self
            .job_timeout
            .unwrap_or_else(|| job_timeout(products.len()));
        let job = self.wait_for_job(uuid, timeout).await?;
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
                Some(Some("ok")) => created += 1,
                Some(Some("warning")) => {
                    created += 1;
                    warnings.push(json!({
                        "listingId": listing_id,
                        "message": flatten_messages(result.and_then(|r| r.get("warnings")))
                            .unwrap_or_else(|| "warning".to_string()),
                    }));
                }
                Some(_) => errors.push(json!({
                    "listingId": listing_id,
                    "message": flatten_messages(result.and_then(|r| r.get("errors")))
                        .unwrap_or_else(|| "CardTrader rejected the product".to_string()),
                })),
                None => errors.push(json!({
                    "listingId": listing_id,
                    "message": "CardTrader returned no result for this product",
                })),
            }
        }
        Ok(json!({"created": created, "errors": errors, "warnings": warnings}))
    }

    /// Polls the job until it is no longer pending or running.
    async fn wait_for_job(&self, uuid: &str, timeout: Duration) -> Result<Value> {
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
            if start.elapsed() >= timeout {
                return Err(Error::Source(
                    "CardTrader did not finish the product import in time".to_string(),
                ));
            }
        }
    }

    async fn update_product(&self, req: &Value) -> Result<Value> {
        let id = product_id(req)?;
        let body = update_body(req)?;
        let answer = self
            .client
            .send(Method::PUT, &format!("/products/{id}"), Some(body))
            .await?;
        // A warning does not undo the update: it is answered, to be logged.
        Ok(match flatten_messages(answer.get("warnings")) {
            Some(w) => json!({"warnings": w}),
            None => Value::Null,
        })
    }

    async fn delete_product(&self, req: &Value) -> Result<Value> {
        let id = product_id(req)?;
        self.client
            .send(Method::DELETE, &format!("/products/{id}"), None)
            .await?;
        Ok(Value::Null)
    }

    /// The ids of the seller's orders in `state`, every page (at most `MAX_ORDER_PAGES`); the full orders are kept
    /// for `readOrder`.
    async fn list_orders(&mut self, state: &str) -> Result<Value> {
        let mut ids: Vec<String> = Vec::new();
        for page in 1..=MAX_ORDER_PAGES {
            let answer = self
                .client
                .get(
                    "/orders",
                    &[
                        ("order_as", "seller".to_string()),
                        ("state", state.to_string()),
                        ("limit", ORDERS_PAGE_SIZE.to_string()),
                        ("page", page.to_string()),
                    ],
                )
                .await?;
            let orders = answer.as_array().ok_or_else(|| {
                Error::Source("CardTrader's orders answer is not a list".to_string())
            })?;
            for order in orders {
                let Some(id) = order.get("id").and_then(Value::as_i64) else {
                    continue;
                };
                let id = id.to_string();
                if !ids.contains(&id) {
                    ids.push(id.clone());
                }
                self.orders.insert(id, order.clone());
            }
            if orders.len() < ORDERS_PAGE_SIZE {
                break;
            }
        }
        Ok(json!(ids))
    }

    /// An order as the app stores it: from the list read before, else from `GET /orders/:id`.
    async fn read_order(&self, id: &str, state: OrderState) -> Result<Value> {
        let order = match self.orders.get(id) {
            Some(order) => order.clone(),
            None => {
                if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
                    return Err(Error::Source(
                        "the CardTrader command needs a numeric orderId".to_string(),
                    ));
                }
                self.client.get(&format!("/orders/{id}"), &[]).await?
            }
        };
        to_json(order_row(&order, state))
    }

    /// Saves the tracking code (when there is one), then marks the order shipped.
    async fn mark_shipped(&self, id: &str, tracking_code: &str) -> Result<Value> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(Error::Source(
                "the CardTrader command needs a numeric orderId".to_string(),
            ));
        }
        let code = tracking_code.trim();
        if !code.is_empty() {
            self.client
                .send(
                    Method::PUT,
                    &format!("/orders/{id}/tracking_code"),
                    Some(json!({"tracking_code": code})),
                )
                .await?;
        }
        self.client
            .send(Method::PUT, &format!("/orders/{id}/ship"), None)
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

impl CtApiAgent {
    fn blueprints_path(&self) -> PathBuf {
        self.cache_dir.join(BLUEPRINTS_CACHE)
    }

    /// The cached list if it is younger than a day and readable.
    fn cached_blueprints(&self) -> Option<CtBlueprints> {
        let path = self.blueprints_path();
        let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
        let age = std::time::SystemTime::now()
            .duration_since(modified)
            .unwrap_or_default();
        if age >= BLUEPRINTS_TTL {
            return None;
        }
        serde_json::from_slice(&std::fs::read(&path).ok()?).ok()
    }

    /// Writes the cache through a temporary file: a half-written cache is never read.
    fn store_blueprints(&self, list: &CtBlueprints) -> std::io::Result<()> {
        let path = self.blueprints_path();
        std::fs::create_dir_all(&self.cache_dir)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(list)?)?;
        std::fs::rename(&tmp, &path)
    }

    /// Every Magic blueprint, expansion by expansion; any failure fails the whole list (nothing partial is cached).
    async fn build_blueprints(&self) -> Result<CtBlueprints> {
        let expansions = self.client.get("/expansions", &[]).await?;
        let categories = self
            .client
            .get("/categories", &[("game_id", MAGIC_ID.to_string())])
            .await?;
        let singles = categories
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|c| {
                c.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.to_lowercase().contains("single"))
            })
            .filter_map(|c| c.get("id").and_then(Value::as_i64))
            .collect();
        let mut rows = Vec::new();
        for expansion in expansions
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
        {
            if expansion.get("game_id").and_then(Value::as_i64) != Some(MAGIC_ID) {
                continue;
            }
            let Some(id) = expansion.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let code = expansion.get("code").and_then(Value::as_str);
            let name = expansion.get("name").and_then(Value::as_str);
            let blueprints = self
                .client
                .get("/blueprints/export", &[("expansion_id", id.to_string())])
                .await?;
            rows.extend(
                blueprints
                    .as_array()
                    .map(|a| a.as_slice())
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|b| blueprint_row(b, code, name)),
            );
        }
        Ok(CtBlueprints { rows, singles })
    }

    async fn find_blueprints(&self) -> Result<Value> {
        if let Some(list) = self.cached_blueprints() {
            return to_json(list);
        }
        let list = self.build_blueprints().await?;
        if let Err(e) = self.store_blueprints(&list) {
            // the list is good for this sync; the next one builds it again
            eprintln!(
                "mtg-ledger: cannot cache CardTrader's blueprints at {}: {e}",
                self.blueprints_path().display()
            );
        }
        to_json(list)
    }
}

/// A blueprint as the site's search file wrote it: the display name is "Name", or "Name - version | number" when the
/// blueprint has a version ("Name - version" without a collector number).
fn blueprint_row(b: &Value, code: Option<&str>, expansion: Option<&str>) -> Option<CtBlueprint> {
    let rid = b.get("id").and_then(Value::as_i64)?;
    let name = b.get("name").and_then(Value::as_str)?;
    let c = b.get("category_id").and_then(Value::as_i64)?;
    let nonempty = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let cn = nonempty(
        b.get("fixed_properties")
            .and_then(|p| p.get("collector_number"))
            .or_else(|| b.get("collector_number")),
    );
    let n = match nonempty(b.get("version")) {
        Some(version) => match &cn {
            Some(cn) => format!("{name} - {version} | {cn}"),
            None => format!("{name} - {version}"),
        },
        None => name.to_owned(),
    };
    Some(CtBlueprint {
        rid,
        n,
        c,
        xx: code.map(str::to_owned),
        x: expansion.map(str::to_owned),
        cn,
    })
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
            "findBlueprints" => self.find_blueprints().await,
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
            "listOrders" => self.list_orders(str_of(&req, "state")).await,
            "readOrder" => {
                let state = match str_of(&req, "state") {
                    "sent" => OrderState::Sent,
                    "arrived" => OrderState::Arrived,
                    "canceled" => OrderState::Canceled,
                    _ => OrderState::Paid,
                };
                self.read_order(&text(req.get("orderId")), state).await
            }
            "markShipped" => {
                self.mark_shipped(&text(req.get("orderId")), str_of(&req, "trackingCode"))
                    .await
            }
            "updateProduct" => self.update_product(&req).await,
            "deleteProduct" => self.delete_product(&req).await,
            other => Err(Error::Source(format!(
                "the CardTrader API agent does not know the command {other:?}"
            ))),
        }
    }
}

// --- mappings (ported from the former TypeScript CardTrader page agent) -------------------------------------------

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

/// Magic singles have no "Mint" on CardTrader: Mint goes as Near Mint, its best condition.
fn condition_to_ct(code: &str) -> Option<&'static str> {
    Some(match code {
        "M" | "NM" => "Near Mint",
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

fn condition_property(req: &Value) -> Result<String> {
    let code = str_of(req, "condition");
    condition_to_ct(code)
        .map(str::to_string)
        .ok_or_else(|| Error::Source(format!("Unknown condition \"{code}\" for CardTrader.")))
}

/// `None` for an empty language (nothing to send).
fn language_property(req: &Value) -> Result<Option<String>> {
    let code = str_of(req, "language");
    if code.is_empty() {
        return Ok(None);
    }
    language_to_ct(code)
        .map(|l| Some(l.to_string()))
        .ok_or_else(|| Error::Source(format!("Unknown language \"{code}\" for CardTrader.")))
}

/// One product of `bulk_create`. Sealed products have no condition and no foil; `mtg_foil` goes only for a foil card
/// (non-foil is CardTrader's default, and strict mode refuses it on a blueprint without the property, e.g. tokens).
fn create_body(row: &Value, listing_id: i64) -> Result<Value> {
    let sealed = flag(row.get("isProduct"));
    let mut properties = serde_json::Map::new();
    if !sealed {
        properties.insert("condition".into(), json!(condition_property(row)?));
        if flag(row.get("foil")) {
            properties.insert("mtg_foil".into(), json!(true));
        }
    }
    if let Some(language) = language_property(row)? {
        properties.insert("mtg_language".into(), json!(language));
    }
    let mut body = json!({
        "blueprint_id": row.get("blueprintId").and_then(Value::as_i64).unwrap_or(0),
        "quantity": row.get("quantity").and_then(Value::as_i64).unwrap_or(0),
        "price": ct_price(row.get("price").unwrap_or(&Value::Null))?,
        "user_data_field": user_data_tag(listing_id),
        "error_mode": "strict",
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
/// its own `properties_hash`, `current`; the usual names without it). The foil property goes when the product has
/// one with another value (its new value: on a blueprint with one finish CardTrader warns that it is read-only, even
/// unchanged), else only for a foil card, as in `create_body`.
fn update_body(req: &Value) -> Result<Value> {
    let sealed = flag(req.get("isProduct"));
    let props = req
        .pointer("/current/properties_hash")
        .and_then(Value::as_object)
        .cloned();
    let has = |name: &str| props.as_ref().is_none_or(|p| p.contains_key(name));
    let mut properties = serde_json::Map::new();
    if !sealed && has("condition") {
        properties.insert("condition".into(), json!(condition_property(req)?));
    }
    let language_name = match &props {
        Some(p) => p.keys().find(|k| k.ends_with("_language")).cloned(),
        None => Some("mtg_language".to_string()),
    };
    if let (Some(name), Some(language)) = (language_name, language_property(req)?) {
        properties.insert(name, json!(language));
    }
    let foil = flag(req.get("foil"));
    let own_foil = props
        .as_ref()
        .and_then(|p| p.iter().find(|(k, _)| k.ends_with("_foil")))
        .map(|(k, v)| (k.clone(), flag(Some(v))));
    match (sealed, own_foil) {
        (true, _) => {}
        (false, Some((_, current))) if current == foil => {}
        (false, Some((name, _))) => {
            properties.insert(name, json!(foil));
        }
        (false, None) if foil => {
            properties.insert("mtg_foil".into(), json!(true));
        }
        (false, None) => {}
    }
    Ok(json!({
        "quantity": req.get("quantity").and_then(Value::as_i64).unwrap_or(0),
        "price": ct_price(req.get("price").unwrap_or(&Value::Null))?,
        "description": str_of(req, "comment"),
        "error_mode": "strict",
        "properties": properties,
    }))
}

/// The messages of a job result's `errors` / `warnings` (nested objects of field -> messages) as one text; `None`
/// when there are none.
fn flatten_messages(value: Option<&Value>) -> Option<String> {
    fn walk(prefix: &str, v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, inner) in m {
                    let name = if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{prefix}.{k}")
                    };
                    walk(&name, inner, out);
                }
            }
            Value::Array(a) if a.iter().all(Value::is_string) && !a.is_empty() => {
                let list: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
                out.push(if prefix.is_empty() {
                    list.join(", ")
                } else {
                    format!("{prefix}: {}", list.join(", "))
                });
            }
            Value::Array(a) => a.iter().for_each(|i| walk(prefix, i, out)),
            Value::String(t) => out.push(if prefix.is_empty() {
                t.clone()
            } else {
                format!("{prefix}: {t}")
            }),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk("", value?, &mut out);
    (!out.is_empty()).then(|| out.join("; "))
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

/// CardTrader's order states as the app's (`CT_STATES` of the old agent); an unknown one keeps `fallback`.
fn order_state(ct: &str, fallback: OrderState) -> OrderState {
    match ct {
        "paid" | "hub_pending" | "request_for_cancel" => OrderState::Paid,
        "sent" | "lost" | "closed" => OrderState::Sent,
        "arrived" | "done" => OrderState::Arrived,
        "canceled" | "cancelled" => OrderState::Canceled,
        _ => fallback,
    }
}

fn cents_of(m: Option<&Value>) -> Option<i64> {
    m?.get("cents").and_then(Value::as_i64)
}

/// An API `Order` (seen as its seller) as an `OrderRow`, like `orderFromJson` of the old page agent: amounts are the
/// seller's own (cents, as decimal strings) and `currency` is the one of `seller_total`, "EUR" without it.
fn order_row(o: &Value, list_state: OrderState) -> OrderRow {
    let address = o.get("order_shipping_address");
    let method = o.get("order_shipping_method");
    let addr = |k: &str| text(address.and_then(|a| a.get(k)));
    let total = cents_of(o.get("seller_total"));
    let fee = cents_of(o.get("seller_fee_amount"));
    let date = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    OrderRow {
        market_order_id: text(o.get("id")),
        state: order_state(str_of(o, "state"), list_state),
        buyer_username: text(o.pointer("/buyer/username")),
        buyer_name: addr("name"),
        ship_name: addr("name"),
        ship_street: addr("street"),
        ship_zip: addr("zip"),
        ship_city: addr("city"),
        ship_province: addr("state_or_province"),
        ship_country: addr("country"),
        ship_country_code: addr("country_code"),
        ship_note: addr("note"),
        shipping_method: text(method.and_then(|m| m.get("name"))),
        tracked: flag(method.and_then(|m| m.get("tracked"))),
        tracking_code: text(method.and_then(|m| m.get("tracking_code"))),
        paid_at: date("paid_at"),
        sent_at: date("sent_at"),
        items_total: money::to_api(cents_of(o.get("seller_subtotal"))),
        shipping_cost: money::to_api(cents_of(method.and_then(|m| m.get("seller_price")))),
        market_fee: money::to_api(fee),
        total: money::to_api(total),
        net: money::to_api(total.map(|t| t - fee.unwrap_or(0))),
        currency: o
            .pointer("/seller_total/currency")
            .and_then(Value::as_str)
            .unwrap_or("EUR")
            .to_string(),
        items: o
            .get("order_items")
            .and_then(Value::as_array)
            .map(|items| items.iter().map(order_item_row).collect())
            .unwrap_or_default(),
    }
}

fn order_item_row(i: &Value) -> OrderItemRow {
    let props = i
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let expansion = match i.get("expansion") {
        Some(Value::Object(e)) => text(e.get("code").or_else(|| e.get("name_en"))),
        other => text(other),
    };
    let listing = match i.get("product_id") {
        Some(Value::Number(n)) if n.as_i64() != Some(0) => Some(n.to_string()),
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let foil = props.iter().any(|(k, v)| {
        (k == "foil" || k.ends_with("_foil") || k.ends_with("_reverse") || k.ends_with("_holo"))
            && flag(Some(v))
    });
    OrderItemRow {
        market_item_id: text(i.get("id")),
        market_listing_id: listing,
        name: text(i.get("name")),
        expansion,
        condition: condition_of(&props),
        language: props
            .iter()
            .find(|(k, _)| k.ends_with("_language") || *k == "language")
            .map(|(_, v)| language_from_ct(&text(Some(v))))
            .unwrap_or_default(),
        foil,
        quantity: i.get("quantity").and_then(Value::as_i64).unwrap_or(1),
        price: money::to_api(cents_of(i.get("seller_price"))),
    }
}

fn to_json<T: serde::Serialize>(value: T) -> Result<Value> {
    serde_json::to_value(value).map_err(|e| Error::Source(e.to_string()))
}
