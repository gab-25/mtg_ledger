//! Cardmarket's price guide: the public file Cardmarket regenerates every night with the prices of every Magic
//! product (`price_guide_1.json`). The prices phase of a Cardmarket sync takes a listing's market price from it, the
//! product's `trend` (`trend-foil` for a foil card), whatever the listing's condition and language.
//!
//! VERIFIED (2026-12-30): `{"version":1,"createdAt":"2026-12-30T02:47:53+0100","priceGuides":[{"idProduct":1,
//! "idCategory":1,"avg":0.08,"low":0.02,"trend":0.08,"avg1":…,"avg7":…,"avg30":…,"avg-foil":0.35,"low-foil":…,
//! "trend-foil":0.35,…},…]}`, about 27 MB; any value may be null.

use std::collections::HashMap;

use serde::Deserialize;

use crate::{Error, Result};

/// A product's trend as the guide gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuideTrend {
    /// A decimal with two places ("0.08"), the shape `prices::record` takes.
    Price(String),
    /// The product is in the guide without a (positive) trend for this variant.
    NoTrend,
    /// The product is not in the guide.
    Missing,
}

#[derive(Deserialize)]
struct File {
    #[serde(rename = "createdAt", default)]
    created_at: String,
    #[serde(rename = "priceGuides")]
    price_guides: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "idProduct")]
    id_product: i64,
    #[serde(default)]
    trend: Option<f64>,
    #[serde(rename = "trend-foil", default)]
    trend_foil: Option<f64>,
}

/// The trends of the guide by product id.
#[derive(Debug, Clone)]
pub struct PriceGuide {
    created_at: String,
    trends: HashMap<i64, (Option<f64>, Option<f64>)>,
}

impl PriceGuide {
    pub fn parse(bytes: &[u8]) -> Result<PriceGuide> {
        let file: File = serde_json::from_slice(bytes)
            .map_err(|e| Error::Source(format!("Cardmarket's price guide is unreadable: {e}")))?;
        Ok(PriceGuide {
            created_at: file.created_at,
            trends: file
                .price_guides
                .into_iter()
                .map(|e| (e.id_product, (e.trend, e.trend_foil)))
                .collect(),
        })
    }

    /// When Cardmarket generated the guide.
    pub fn created_at(&self) -> &str {
        &self.created_at
    }

    /// The trend of a listing of `product_id`: `trend-foil` for a foil card, `trend` otherwise (a sealed product has
    /// no foil trend). Zero or less is no trend: a market price of 0 would send the repricer to its minimum.
    pub fn trend(&self, product_id: i64, foil: bool, sealed: bool) -> GuideTrend {
        let Some((trend, trend_foil)) = self.trends.get(&product_id) else {
            return GuideTrend::Missing;
        };
        let value = if foil && !sealed { trend_foil } else { trend };
        match value {
            Some(v) if *v > 0.0 => GuideTrend::Price(format!("{v:.2}")),
            _ => GuideTrend::NoTrend,
        }
    }
}
