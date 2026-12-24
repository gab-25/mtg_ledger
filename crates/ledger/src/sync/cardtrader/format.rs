//! The parts of CardTrader's formats the adapter uses: games, the blueprints and inventory rows the agent answers
//! with, and the "Sell via spreadsheet" import CSV. Port of the matching parts of `cardtrader/format.ts` (the page
//! parsers stay in the TypeScript agent).

use std::ops::Deref;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sync::types::{PlanChange, StockRow};
use crate::{Error, Result};

/// ASSUMPTION ("My items" lags behind an import by a few seconds): after the work, while the inventory shows fewer new
/// products than were imported, it is read again at most this many more times.
pub const INVENTORY_REREADS: usize = 4;

/// VERIFIED (2026-11-26): CardTrader's game ids. An import is for one game; slugs not listed can't be created there.
pub const CT_GAMES: [(&str, i64); 14] = [
    ("mtg", 1),
    ("yugioh", 4),
    ("pokemon", 5),
    ("fab", 6),
    ("digimon", 8),
    ("dbs", 9),
    ("vanguard", 10),
    ("onepiece", 15),
    ("lorcana", 18),
    ("swu", 20),
    ("unionarena", 21),
    ("riftbound", 22),
    ("gundam", 23),
    ("sorcery", 24),
];

/// CardTrader's id of the game with this slug.
pub fn ct_game(slug: &str) -> Option<i64> {
    CT_GAMES.iter().find(|(s, _)| *s == slug).map(|(_, id)| *id)
}

/// One row of a game's blueprints (CardTrader's search file), only the fields the lookup uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CtBlueprint {
    pub rid: i64,
    /// Display name.
    pub n: String,
    /// Category id.
    pub c: i64,
    /// Expansion code.
    #[serde(default)]
    pub xx: Option<String>,
    /// Expansion name.
    #[serde(default)]
    pub x: Option<String>,
    /// Collector number as CardTrader writes it.
    #[serde(default)]
    pub cn: Option<String>,
}

/// What `findBlueprints` answers.
#[derive(Clone, Debug, Deserialize)]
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

pub const IMPORT_COLUMNS: [&str; 11] = [
    "blueprint_id",
    "mkm_id",
    "expansion_code",
    "collector_number",
    "name",
    "quantity",
    "price",
    "condition",
    "language",
    "foil",
    "user_data_field",
];
pub const IMPORT_DELIMITER: char = ',';
pub const USER_DATA_PREFIX: &str = "cardledger:";

pub fn user_data_tag(listing_id: i64) -> String {
    format!("{USER_DATA_PREFIX}{listing_id}")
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

/// A price as CardTrader's forms take it ("98.50"; VERIFIED).
pub fn ct_price(price: &str) -> Result<String> {
    match price.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && n > 0.0 => Ok(format!("{n:.2}")),
        _ => Err(Error::Source(format!("Invalid price \"{price}\"."))),
    }
}

/// The import CSV row of a create. Products (sealed, accessories) have no condition and no foil.
pub fn import_row(change: &PlanChange) -> Result<Vec<String>> {
    let item = &change.item;
    let sealed = item.kind == "sealed";
    Ok(vec![
        item.ct_blueprint_id
            .map(|v| v.to_string())
            .unwrap_or_default(),
        item.cm_product_id
            .map(|v| v.to_string())
            .unwrap_or_default(),
        item.set_code.to_lowercase(),
        item.collector_number.clone(),
        item.name.clone(),
        change.quantity.to_string(),
        ct_price(&change.price)?,
        if sealed {
            String::new()
        } else {
            condition_to_ct(&item.condition)
                .map(str::to_owned)
                .unwrap_or_else(|| item.condition.clone())
        },
        language_to_ct(&item.language)
            .map(str::to_owned)
            .unwrap_or_else(|| item.language.to_lowercase()),
        if sealed {
            String::new()
        } else if item.foil {
            "true".into()
        } else {
            "false".into()
        },
        user_data_tag(change.listing_id),
    ])
}

fn quote(value: &str) -> String {
    if value.contains(['"', '\r', '\n', IMPORT_DELIMITER]) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

/// A CSV text from a header and rows of values (CRLF line ends).
fn write_csv(header: &[&str], rows: &[Vec<String>]) -> String {
    let delimiter = IMPORT_DELIMITER.to_string();
    let header: Vec<String> = header.iter().map(|h| h.to_string()).collect();
    let mut out = String::new();
    for row in std::iter::once(&header).chain(rows) {
        out.push_str(
            &row.iter()
                .map(|v| quote(v))
                .collect::<Vec<_>>()
                .join(&delimiter),
        );
        out.push_str("\r\n");
    }
    out
}

/// The import CSV of creates (one game), with its header row.
pub fn build_import_csv(changes: &[PlanChange]) -> Result<String> {
    let rows = changes.iter().map(import_row).collect::<Result<Vec<_>>>()?;
    Ok(write_csv(&IMPORT_COLUMNS, &rows))
}
