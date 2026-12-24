//! The Cardmarket formats the adapter uses: the games, the bulk listing limits and rows, the shapes of a search and of
//! the bulk listing pages. Port of the adapter-used parts of `cardmarket/format.ts` (the page parsing stays in the agent).

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// CardLedger game slug → Cardmarket's section of the site.
pub const CM_GAMES: [(&str, &str); 10] = [
    ("mtg", "Magic"),
    ("pokemon", "Pokemon"),
    ("yugioh", "YuGiOh"),
    ("onepiece", "OnePiece"),
    ("lorcana", "Lorcana"),
    ("riftbound", "Riftbound"),
    ("fab", "FleshAndBlood"),
    ("swu", "StarWarsUnlimited"),
    ("dbs", "DragonBallSuper"),
    ("digimon", "Digimon"),
];

pub fn cm_game(slug: &str) -> Option<&'static str> {
    CM_GAMES.iter().find(|(s, _)| *s == slug).map(|(_, p)| *p)
}

/// The site section of a game, or the error of a game Cardmarket does not have.
pub fn game_path(slug: &str) -> Result<&'static str> {
    cm_game(slug).ok_or_else(|| {
        Error::Source(format!(
            "Game \"{slug}\" is not known on Cardmarket (see CM_GAMES in cardmarket/format.ts)."
        ))
    })
}

pub const BULK_MAX_ROWS: usize = 100;
pub const BULK_MAX_AMOUNT: i64 = 32;

/// One product of a search. `number` and `rarity` are "" when Cardmarket shows none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CmSearchRow {
    pub product_id: i64,
    pub name: String,
    pub expansion: String,
    /// The product page's path ("/en/Magic/Products/Singles/Magic-2011/Lightning-Bolt").
    pub path: String,
    pub number: String,
    pub rarity: String,
}

/// A whole search: `complete` is false when the hits are over the pages read (then no row is read).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CmSearch {
    pub hits: i64,
    pub rows: Vec<CmSearchRow>,
    pub complete: bool,
}

/// Whether a product path is a single card's (/Products/Singles/...); sealed products and accessories are not.
pub fn is_singles_path(path: &str) -> bool {
    path.contains("/Products/Singles/")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CmExpansionOption {
    pub id: i64,
    pub name: String,
}

/// One product of a bulk listing page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CmBulkRow {
    pub product_id: i64,
    /// The English name, with " (V.n)" when the expansion has several versions of it.
    pub name: String,
    pub rarity: String,
    pub path: String,
}

/// One article of a bulk listing (CardLedger codes), as the agent's `bulkList` takes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkRow {
    pub product_id: i64,
    pub quantity: i64,
    pub price: String,
    pub language: String,
    pub condition: String,
    pub foil: bool,
    pub comment: String,
}

fn language_id(code: &str) -> Option<i64> {
    Some(match code {
        "EN" => 1,
        "FR" => 2,
        "DE" => 3,
        "ES" => 4,
        "IT" => 5,
        "ZHS" => 6,
        "JP" => 7,
        "PT" => 8,
        "RU" => 9,
        "KO" => 10,
        "ZHT" => 11,
        _ => return None,
    })
}

fn condition_id(code: &str) -> Option<i64> {
    Some(match code {
        "M" => 1,
        "NM" => 2,
        "EX" => 3,
        "GD" => 4,
        "LP" => 5,
        "PL" => 6,
        "PO" => 7,
        _ => return None,
    })
}

/// `Number(x)` of a decimal text: empty is 0, unparseable is NaN.
pub(crate) fn js_number(s: &str) -> f64 {
    match s.trim() {
        "" => 0.0,
        s => s.parse().unwrap_or(f64::NAN),
    }
}

/// The posted fields of bulk rows, in order (row i: idProduct[i], ...; isFoil[i] only for a foil article). The adapter
/// uses it to check a row alone: the agent builds the same fields when it posts.
pub fn bulk_fields(rows: &[BulkRow]) -> Result<Vec<(String, String)>> {
    if rows.len() > BULK_MAX_ROWS {
        return Err(Error::Source(format!(
            "A bulk listing takes at most {BULK_MAX_ROWS} articles (got {}).",
            rows.len()
        )));
    }
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        if r.quantity > BULK_MAX_AMOUNT {
            return Err(Error::Source(format!(
                "A bulk listing row takes at most {BULK_MAX_AMOUNT} copies (got {}).",
                r.quantity
            )));
        }
        if r.quantity < 1 {
            return Err(Error::Source(format!(
                "A bulk listing row takes at least 1 copy (got {}).",
                r.quantity
            )));
        }
        let language = language_id(&r.language).ok_or_else(|| {
            Error::Source(format!(
                "Language \"{}\" is not known on Cardmarket.",
                r.language
            ))
        })?;
        let condition = condition_id(&r.condition).ok_or_else(|| {
            Error::Source(format!(
                "Condition \"{}\" is not known on Cardmarket.",
                r.condition
            ))
        })?;
        let price = js_number(&r.price);
        if !price.is_finite() || price <= 0.0 {
            return Err(Error::Source(format!("Invalid price \"{}\".", r.price)));
        }
        let mut field = |name: &str, value: String| out.push((format!("{name}[{i}]"), value));
        field("idProduct", r.product_id.to_string());
        field("idLanguage", language.to_string());
        field("idCondition", condition.to_string());
        field("comments", r.comment.clone());
        field("amount", r.quantity.to_string());
        field("price", format!("{price:.2}"));
        if r.foil {
            field("isFoil", "on".into());
        }
    }
    Ok(out)
}
