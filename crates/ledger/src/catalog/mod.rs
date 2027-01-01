//! Catalog sources and the types they produce.

pub mod cardtrader;
pub mod http;
pub mod import;
pub mod job;
pub mod matcher;
pub mod scryfall;

use chrono::NaiveDate;
use url::Url;

/// Base URLs of the external sources; tests point them at a mock server.
#[derive(Debug, Clone)]
pub struct Sources {
    pub scryfall_api: Url,
    pub cardtrader_web: Url,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            scryfall_api: Url::parse("https://api.scryfall.com").expect("valid url"),
            cardtrader_web: Url::parse("https://www.cardtrader.com").expect("valid url"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSet {
    pub code: String,
    pub name: String,
    pub released_at: Option<NaiveDate>,
}

/// One printing as a source describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub set_code: String,
    pub number: String,
    pub variant: String,
    pub rarity: String,
    pub languages: Vec<String>,
    pub finishes: Vec<String>,
    pub category: String,
    pub image_url: String,
    pub image_large_url: String,
    pub source_key: String,
    pub source_cardmarket_id: Option<i64>,
    /// Scryfall's EUR prices in cents (none for other sources).
    pub price_eur_cents: Option<i64>,
    pub price_eur_foil_cents: Option<i64>,
}

/// The id of a printing: `mtg:lea:161`, with `:variant` appended when there is one.
pub fn row_id(set_code: &str, number: &str, variant: &str) -> String {
    let mut id = format!("mtg:{}:{number}", set_code.to_lowercase());
    if !variant.is_empty() {
        id.push(':');
        id.push_str(variant);
    }
    id
}

/// Lower case with `_` between words: `firstEdition` -> `first_edition`, `Non Foil` -> `non_foil`.
pub fn finish(value: &str) -> String {
    let mut spaced = String::new();
    let mut prev: Option<char> = None;
    for c in value.trim().chars() {
        if c.is_ascii_uppercase()
            && prev.is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit())
        {
            spaced.push(' ');
        }
        spaced.push(c);
        prev = Some(c);
    }
    let mut out = String::new();
    let mut in_sep = false;
    for c in spaced.chars() {
        if c.is_whitespace() || c == '_' || c == '-' {
            in_sep = true;
        } else {
            if in_sep {
                out.push('_');
                in_sep = false;
            }
            out.extend(c.to_lowercase());
        }
    }
    if in_sep {
        out.push('_');
    }
    out
}

/// Merges rows sharing an id: the first by `source_key`, with the languages and finishes of all; a market id is kept
/// only when the rows agree on a single one; each price is the first one given.
pub fn merge_rows(mut rows: Vec<Row>) -> Row {
    rows.sort_by(|a, b| a.source_key.cmp(&b.source_key));
    let mut languages: Vec<String> = rows.iter().flat_map(|r| r.languages.clone()).collect();
    let mut finishes: Vec<String> = rows.iter().flat_map(|r| r.finishes.clone()).collect();
    for v in [&mut languages, &mut finishes] {
        v.sort();
        v.dedup();
    }
    let mut ids: Vec<i64> = rows.iter().filter_map(|r| r.source_cardmarket_id).collect();
    ids.sort();
    ids.dedup();
    let price_eur_cents = rows.iter().find_map(|r| r.price_eur_cents);
    let price_eur_foil_cents = rows.iter().find_map(|r| r.price_eur_foil_cents);
    let mut first = rows.swap_remove(0);
    first.languages = languages;
    first.finishes = finishes;
    first.source_cardmarket_id = if ids.len() == 1 { Some(ids[0]) } else { None };
    first.price_eur_cents = price_eur_cents;
    first.price_eur_foil_cents = price_eur_foil_cents;
    first
}

#[cfg(test)]
mod tests {
    use super::finish;

    #[test]
    fn finish_normalizes_words() {
        assert_eq!(finish("firstEdition"), "first_edition");
        assert_eq!(finish("Non Foil"), "non_foil");
        assert_eq!(finish("etched"), "etched");
    }
}
