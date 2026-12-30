//! Cardmarket's price guide: the public file Cardmarket regenerates every night with the prices of every Magic
//! product (`price_guide_1.json`). The prices phase of a Cardmarket sync takes a listing's market price from it, the
//! product's `trend` (`trend-foil` for a foil card), whatever the listing's condition and language.
//!
//! VERIFIED (2026-12-30): `{"version":1,"createdAt":"2026-12-30T02:47:53+0100","priceGuides":[{"idProduct":1,
//! "idCategory":1,"avg":0.08,"low":0.02,"trend":0.08,"avg1":…,"avg7":…,"avg30":…,"avg-foil":0.35,"low-foil":…,
//! "trend-foil":0.35,…},…]}`, about 27 MB; any value may be null.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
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
    /// An entry without one is skipped: one odd row must not cost every price.
    #[serde(rename = "idProduct", default)]
    id_product: Option<i64>,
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
                .filter_map(|e| Some((e.id_product?, (e.trend, e.trend_foil))))
                .collect(),
        })
    }

    /// When Cardmarket generated the guide.
    pub fn created_at(&self) -> &str {
        &self.created_at
    }

    /// The trend of a listing of `product_id`: `trend-foil` for a foil card, `trend` otherwise (a sealed product has
    /// no foil trend). Less than a cent once rounded is no trend: a market price of 0 would send the repricer to its
    /// minimum.
    pub fn trend(&self, product_id: i64, foil: bool, sealed: bool) -> GuideTrend {
        let Some((trend, trend_foil)) = self.trends.get(&product_id) else {
            return GuideTrend::Missing;
        };
        let value = if foil && !sealed { trend_foil } else { trend };
        let cents = value.map(|v| (v * 100.0).round()).unwrap_or(0.0);
        if cents >= 1.0 {
            GuideTrend::Price(format!("{:.2}", cents / 100.0))
        } else {
            GuideTrend::NoTrend
        }
    }
}

/// Cardmarket's price guide of Magic.
pub const CM_PRICE_GUIDE_URL: &str =
    "https://downloads.s3.cardmarket.com/productCatalog/priceGuide/price_guide_1.json";
/// The downloaded guide, in the data dir's `cache/`.
pub const CACHE_FILE: &str = "cm-price-guide.json";
/// Cardmarket regenerates the guide once a day: a younger copy is used as it is.
const CACHE_TTL: Duration = Duration::from_secs(24 * 3600);

/// Where a sync gets the price guide (`HttpPriceGuide`; tests give a fixed one).
#[async_trait]
pub trait PriceGuideSource: Send + Sync {
    async fn load(&self) -> Result<PriceGuide>;
}

/// The guide downloaded from Cardmarket, kept on disk for a day.
pub struct HttpPriceGuide {
    client: reqwest::Client,
    url: String,
    cache_path: PathBuf,
}

impl HttpPriceGuide {
    pub fn new(client: reqwest::Client, url: String, cache_path: PathBuf) -> Self {
        Self {
            client,
            url,
            cache_path,
        }
    }

    /// The cached guide if it is younger than a day and readable.
    fn cached(&self) -> Option<PriceGuide> {
        let modified = std::fs::metadata(&self.cache_path).ok()?.modified().ok()?;
        let age = SystemTime::now()
            .duration_since(modified)
            .unwrap_or_default();
        if age >= CACHE_TTL {
            return None;
        }
        PriceGuide::parse(&std::fs::read(&self.cache_path).ok()?).ok()
    }

    async fn download(&self) -> Result<Vec<u8>> {
        let failed = |e: String| Error::Source(format!("Cardmarket's price guide: {e}"));
        let resp = self
            .client
            .get(&self.url)
            .send()
            .await
            .map_err(|e| failed(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(failed(format!("HTTP {}", resp.status())));
        }
        Ok(resp
            .bytes()
            .await
            .map_err(|e| failed(e.to_string()))?
            .to_vec())
    }

    /// Writes the cache through a temporary file: a half-written cache is never read.
    fn store(&self, bytes: &[u8]) -> std::io::Result<()> {
        if let Some(dir) = self.cache_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.cache_path.with_extension("json.tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &self.cache_path)
    }
}

#[async_trait]
impl PriceGuideSource for HttpPriceGuide {
    async fn load(&self) -> Result<PriceGuide> {
        if let Some(guide) = self.cached() {
            return Ok(guide);
        }
        let bytes = self.download().await?;
        let guide = PriceGuide::parse(&bytes)?;
        if let Err(e) = self.store(&bytes) {
            // the guide is good for this sync; the next one downloads it again
            eprintln!(
                "mtg-ledger: cannot cache Cardmarket's price guide at {}: {e}",
                self.cache_path.display()
            );
        }
        Ok(guide)
    }
}
