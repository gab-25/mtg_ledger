//! The shapes the market agents and the sync exchange (`src/types.ts` of the CardLedger extension): the field
//! names are the extension's, so the JSON an agent sends or receives deserializes as is.
//!
//! Money fields stay decimal strings ("3.10") as the agents read them off the markets; they are converted to cents
//! where they are used.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::domain::Market;

/// `"cm"` or `"ct"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarketCode {
    #[serde(rename = "cm")]
    Cm,
    #[serde(rename = "ct")]
    Ct,
}

impl From<Market> for MarketCode {
    fn from(m: Market) -> Self {
        match m {
            Market::Cardmarket => MarketCode::Cm,
            Market::CardTrader => MarketCode::Ct,
        }
    }
}

impl From<MarketCode> for Market {
    fn from(m: MarketCode) -> Self {
        match m {
            MarketCode::Cm => Market::Cardmarket,
            MarketCode::Ct => Market::CardTrader,
        }
    }
}

/// A decimal amount an agent sends: a string ("3.10") or a JSON number (3.1), kept as its decimal text so that
/// nothing is lost to binary floats before it becomes cents.
fn amount<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(Value::Number(n)) => Ok(Some(n.to_string())),
        Some(other) => Err(serde::de::Error::custom(format!(
            "expected a decimal amount, got {other}"
        ))),
    }
}

/// The catalog printing and the copy of an item as an agent finds it on a market.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanItem {
    pub id: i64,
    /// The catalog printing id, `mtg:<set code>:<number>[:<variant>]`.
    pub printing_id: String,
    pub name: String,
    /// The catalog's own (lower-case) set code.
    pub set_code: String,
    pub set_name: String,
    /// The Cardmarket expansion name learned for this printing's set, if any.
    pub cm_expansion_name: Option<String>,
    pub collector_number: String,
    pub variant: String,
    pub rarity: String,
    /// `card` or `sealed`.
    pub kind: String,
    pub cm_product_id: Option<i64>,
    pub ct_blueprint_id: Option<i64>,
    pub condition: String,
    pub language: String,
    pub foil: bool,
}

/// `create`, `update` or `delete`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanAction {
    Create,
    Update,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanChange {
    pub listing_id: i64,
    pub action: PlanAction,
    pub market_listing_id: String,
    pub item: PlanItem,
    pub quantity: i64,
    pub price: String,
    pub comment: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub market: MarketCode,
    /// Whether the user has listings on the market (any status): then the stock and the orders are read on every
    /// sync, also with nothing to push.
    #[serde(default)]
    pub has_listings: bool,
    pub changes: Vec<PlanChange>,
    /// Listing ids left out of `changes` because they have no price yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpriced: Option<Vec<i64>>,
    /// Cardmarket: ids of the shipped orders whose commission is not known yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fees_wanted: Option<Vec<String>>,
}

/// The commission the market took on one order, in euros ("0.23").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeeRow {
    pub market_order_id: String,
    #[serde(deserialize_with = "required_amount")]
    pub market_fee: String,
}

fn required_amount<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    amount(d)?.ok_or_else(|| serde::de::Error::custom("expected a decimal amount"))
}

/// A listing whose price the agent must read on its market (prices phase).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceItem {
    pub listing_id: i64,
    pub condition: String,
    pub language: String,
    pub foil: bool,
    pub item: PlanItem,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PricesNeeded {
    pub market: MarketCode,
    pub items: Vec<PriceItem>,
}

/// One of the market's closest products shown to the seller when the lookup found none for certain (`id`:
/// Cardmarket product / CardTrader blueprint).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub name: String,
    #[serde(default)]
    pub expansion: String,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub id: Option<i64>,
}

/// A listing asked about that got no price row: why (product not found, offers unreadable, ...).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceIssue {
    pub listing_id: i64,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidates: Option<Vec<Candidate>>,
}

/// `price` is the lowest comparable offer (decimal), None when there is none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceRow {
    pub listing_id: i64,
    #[serde(default, deserialize_with = "amount")]
    pub price: Option<String>,
    /// The comparable offers counted; `None` when the source has no count (Cardmarket's price guide).
    #[serde(default)]
    pub offers: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cm_product_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ct_blueprint_id: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricesResult {
    pub saved: i64,
    pub skipped: i64,
    pub repriced: i64,
    /// Issues kept.
    pub unresolved: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangeResult {
    pub listing_id: i64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market_listing_id: Option<String>,
    /// CardTrader: the blueprint the market chose for the listing, when it was not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ct_blueprint_id: Option<i64>,
    /// Cardmarket: the product the listing was matched to, when it was not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cm_product_id: Option<i64>,
    /// Cardmarket: the expansion name the market showed for the listing's set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cm_expansion_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What the market warned about while making the change (CardTrader: e.g. a property it ignored); the change
    /// still counts, the warning is logged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// A failed lookup: the market's closest products, kept on the listing for the seller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidates: Option<Vec<Candidate>>,
}

/// A listing read off the market's stock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StockRow {
    pub market_listing_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cm_product_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ct_blueprint_id: Option<i64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub set_code: String,
    #[serde(default)]
    pub collector_number: String,
    #[serde(default)]
    pub condition: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub foil: bool,
    #[serde(default)]
    pub quantity: Option<i64>,
    #[serde(default, deserialize_with = "amount")]
    pub price: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrderState {
    Paid,
    Sent,
    Arrived,
    Canceled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrderItemRow {
    pub market_item_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market_listing_id: Option<String>,
    pub name: String,
    pub expansion: String,
    pub condition: String,
    pub language: String,
    pub foil: bool,
    pub quantity: i64,
    #[serde(default, deserialize_with = "amount")]
    pub price: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrderRow {
    pub market_order_id: String,
    pub state: OrderState,
    pub buyer_username: String,
    pub buyer_name: String,
    pub ship_name: String,
    pub ship_street: String,
    pub ship_zip: String,
    pub ship_city: String,
    pub ship_province: String,
    pub ship_country: String,
    pub ship_country_code: String,
    pub ship_note: String,
    pub shipping_method: String,
    pub tracked: bool,
    pub tracking_code: String,
    pub paid_at: Option<String>,
    pub sent_at: Option<String>,
    #[serde(default, deserialize_with = "amount")]
    pub items_total: Option<String>,
    #[serde(default, deserialize_with = "amount")]
    pub shipping_cost: Option<String>,
    #[serde(default, deserialize_with = "amount")]
    pub market_fee: Option<String>,
    #[serde(default, deserialize_with = "amount")]
    pub total: Option<String>,
    #[serde(default, deserialize_with = "amount")]
    pub net: Option<String>,
    pub currency: String,
    pub items: Vec<OrderItemRow>,
}

/// How many of a run's creates got their market id known, found by the lookup, or not at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookupCount {
    pub known: i64,
    pub found: i64,
    pub missing: i64,
}

/// What one adapter run gathers; the orchestrator turns it into the report.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MarketRunOutput {
    pub results: Vec<ChangeResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock: Option<Vec<StockRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orders: Option<Vec<OrderRow>>,
    /// Commissions read for the plan's `fees_wanted` (Cardmarket).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fees: Option<Vec<FeeRow>>,
    /// Seller name on the market, when the adapter learns it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    /// How the plan's creates got their market id (shown and logged, not reported).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookups: Option<LookupCount>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub run_id: String,
    pub market: MarketCode,
    pub started_at: String,
    pub finished_at: String,
    pub results: Vec<ChangeResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock: Option<Vec<StockRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orders: Option<Vec<OrderRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fees: Option<Vec<FeeRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Seller name on the market, when the run learned it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportResponse {
    pub applied: i64,
    pub conflicts: i64,
    pub orders_new: i64,
    pub unmatched: Vec<Value>,
}
