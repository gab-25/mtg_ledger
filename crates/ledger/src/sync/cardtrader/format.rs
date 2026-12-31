//! The parts of CardTrader's formats the adapter uses: the blueprints and inventory rows the agent answers
//! with, and the tag of the listings
//! the app creates.

use std::ops::Deref;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sync::types::StockRow;

/// ASSUMPTION ("My items" lags behind an import by a few seconds): after the work, while the inventory shows fewer new
/// products than were imported, it is read again at most this many more times.
pub const INVENTORY_REREADS: usize = 4;

/// One row of Magic's blueprints (CardTrader's search file), only the fields the lookup uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CtBlueprint {
    pub rid: i64,
    /// Display name.
    pub n: String,
    /// Category id.
    pub c: i64,
    /// Expansion code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xx: Option<String>,
    /// Expansion name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    /// Collector number as CardTrader writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cn: Option<String>,
}

/// What `findBlueprints` answers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CtBlueprints {
    pub rows: Vec<CtBlueprint>,
    pub singles: Vec<i64>,
}

/// The parts of a product an edit needs (CardTrader's own tag, not `user_data_field`), so it is not read again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CtEditBase {
    pub blueprint_id: i64,
    pub tag: String,
    pub properties_hash: Value,
}

/// A product of the inventory: the report's stock row plus its user_data_field (`tag`, when known) and edit details.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CtStockRow {
    #[serde(flatten)]
    pub row: StockRow,
    #[serde(default)]
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<CtEditBase>,
}

impl Deref for CtStockRow {
    type Target = StockRow;
    fn deref(&self) -> &StockRow {
        &self.row
    }
}

/// The report's stock row of an inventory row (without the tag and edit details).
pub fn to_stock_row(row: &CtStockRow) -> StockRow {
    row.row.clone()
}

pub const USER_DATA_PREFIX: &str = "mtgledger:";

pub fn user_data_tag(listing_id: i64) -> String {
    format!("{USER_DATA_PREFIX}{listing_id}")
}
