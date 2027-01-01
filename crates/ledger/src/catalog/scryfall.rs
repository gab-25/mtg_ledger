//! Scryfall's `default_cards` bulk file: one row per English paper printing. Only the bulk file is used (never
//! per-card calls) and images are never altered.

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use flate2::read::MultiGzDecoder;
use futures_util::StreamExt;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;

use super::{finish, merge_rows, row_id, CardSet, Row, Sources};
use crate::{Error, Result};

/// Layouts that are not game cards: art series cards and the Jumpstart theme ("front") cards.
const EXCLUDED_LAYOUTS: [&str; 2] = ["art_series", "front_card"];

#[derive(Debug, Clone)]
pub struct ScryfallData {
    pub sets: Vec<CardSet>,
    pub rows: Vec<Row>,
    /// The bulk index's `updated_at` for the file the rows come from.
    pub updated_at: String,
}

fn source_err(e: impl std::fmt::Display) -> Error {
    Error::Source(format!("Scryfall: {e}"))
}

/// A reqwest error with its causes, so the report says what actually went wrong.
fn http_err(e: reqwest::Error) -> Error {
    let mut msg = e.to_string();
    let mut cause = std::error::Error::source(&e);
    while let Some(c) = cause {
        msg.push_str(": ");
        msg.push_str(&c.to_string());
        cause = c.source();
    }
    source_err(msg)
}

#[derive(Deserialize)]
struct SetsList {
    data: Vec<SetEntry>,
}

#[derive(Deserialize)]
struct SetEntry {
    code: String,
    name: String,
    #[serde(default)]
    released_at: Option<String>,
    #[serde(default)]
    digital: bool,
}

#[derive(Deserialize)]
struct BulkList {
    data: Vec<BulkEntry>,
}

#[derive(Deserialize)]
struct BulkEntry {
    #[serde(rename = "type")]
    kind: String,
    updated_at: Option<String>,
    jsonl_download_uri: Option<String>,
}

#[derive(Deserialize, Default)]
struct ImageUris {
    normal: Option<String>,
    large: Option<String>,
    png: Option<String>,
}

#[derive(Deserialize)]
struct Face {
    image_uris: Option<ImageUris>,
}

/// The card's prices; Scryfall gives each as a decimal string or null.
#[derive(Deserialize, Default)]
struct Prices {
    #[serde(default)]
    eur: Option<String>,
    #[serde(default)]
    eur_foil: Option<String>,
}

#[derive(Deserialize)]
struct Card {
    id: String,
    name: String,
    #[serde(default)]
    lang: String,
    set: String,
    collector_number: String,
    #[serde(default)]
    rarity: Option<String>,
    #[serde(default)]
    finishes: Option<Vec<String>>,
    #[serde(default)]
    digital: bool,
    #[serde(default)]
    games: Option<Vec<String>>,
    #[serde(default)]
    layout: Option<String>,
    #[serde(default)]
    cardmarket_id: Option<serde_json::Value>,
    #[serde(default)]
    image_uris: Option<ImageUris>,
    #[serde(default)]
    card_faces: Option<Vec<Face>>,
    #[serde(default)]
    prices: Option<Prices>,
}

async fn api_get<T: for<'de> Deserialize<'de>>(
    client: &reqwest::Client,
    url: url::Url,
) -> Result<T> {
    let response = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(http_err)?
        .error_for_status()
        .map_err(http_err)?;
    response.json::<T>().await.map_err(http_err)
}

fn sanitize(updated_at: &str) -> String {
    updated_at
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// The default cards file, downloaded unless the cached copy has the index's `updated_at`.
async fn bulk_file(
    client: &reqwest::Client,
    sources: &Sources,
    cache_dir: &Path,
    progress: &(dyn Fn(u64, Option<u64>) + Sync),
) -> Result<(PathBuf, String)> {
    let index_url = sources.scryfall_api.join("bulk-data").map_err(source_err)?;
    let index: BulkList = api_get(client, index_url).await?;
    let entry = index
        .data
        .into_iter()
        .find(|d| d.kind == "default_cards")
        .ok_or_else(|| source_err("bulk-data has no default_cards entry"))?;
    let updated_at = entry
        .updated_at
        .ok_or_else(|| source_err("default_cards entry has no updated_at"))?;
    let url = entry
        .jsonl_download_uri
        .ok_or_else(|| source_err("default_cards entry has no jsonl_download_uri"))?;

    let folder = cache_dir.join("scryfall");
    let path = folder.join(format!("default_cards-{}.jsonl.gz", sanitize(&updated_at)));
    if path.exists() {
        return Ok((path, updated_at));
    }
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(source_err)?;
    let tmp = folder.join(format!(
        "{}.part",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("bulk")
    ));
    let downloaded = download(client, &url, &tmp, progress).await;
    if let Err(e) = downloaded {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e);
    }
    if let Err(e) = tokio::fs::rename(&tmp, &path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(source_err(e));
    }
    // The new file is in place: drop every other version (and leftovers of an old `.part`).
    if let Ok(mut dir) = tokio::fs::read_dir(&folder).await {
        while let Ok(Some(old)) = dir.next_entry().await {
            let name = old.file_name().to_string_lossy().into_owned();
            if old.path() != path
                && (name.starts_with("default_cards-") || name.starts_with("all_cards-"))
            {
                let _ = tokio::fs::remove_file(old.path()).await;
            }
        }
    }
    Ok((path, updated_at))
}

async fn download(
    client: &reqwest::Client,
    url: &str,
    tmp: &Path,
    progress: &(dyn Fn(u64, Option<u64>) + Sync),
) -> Result<()> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(http_err)?
        .error_for_status()
        .map_err(http_err)?;
    let total = response.content_length();
    let mut out = tokio::fs::File::create(tmp).await.map_err(source_err)?;
    let mut stream = response.bytes_stream();
    let mut done = 0u64;
    progress(0, total);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(http_err)?;
        out.write_all(&chunk).await.map_err(source_err)?;
        done += chunk.len() as u64;
        progress(done, total);
    }
    out.flush().await.map_err(source_err)?;
    Ok(())
}

/// The card's (or its front face's) image: `normal`, and `large` else `png` else `normal`.
fn images(card: &Card) -> (String, String) {
    let front = card
        .card_faces
        .as_ref()
        .and_then(|f| f.first())
        .and_then(|f| f.image_uris.as_ref());
    for uris in [card.image_uris.as_ref(), front].into_iter().flatten() {
        let normal = uris.normal.clone().filter(|s| !s.is_empty());
        let large = uris
            .large
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| uris.png.clone().filter(|s| !s.is_empty()))
            .or_else(|| normal.clone());
        if normal.is_some() || large.is_some() {
            return (normal.unwrap_or_default(), large.unwrap_or_default());
        }
    }
    (String::new(), String::new())
}

/// A price in cents; an unreadable one is no price, never an error that stops the import.
fn cents(value: Option<&String>) -> Option<i64> {
    crate::money::parse(value?).ok()
}

fn positive_int(value: &Option<serde_json::Value>) -> Option<i64> {
    value.as_ref()?.as_i64().filter(|n| *n > 0)
}

fn read_rows(path: &Path, digital_sets: &HashSet<String>) -> Result<Vec<Row>> {
    let file = std::fs::File::open(path).map_err(source_err)?;
    let lines = BufReader::new(MultiGzDecoder::new(file));
    let mut rows = Vec::new();
    for line in lines.lines() {
        let line = line.map_err(source_err)?;
        if line.trim().is_empty() {
            continue;
        }
        let card: Card = serde_json::from_str(&line).map_err(source_err)?;
        let paper = card
            .games
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|g| g == "paper");
        if card.lang != "en"
            || card.digital
            || !paper
            || digital_sets.contains(&card.set)
            || card
                .layout
                .as_deref()
                .is_some_and(|l| EXCLUDED_LAYOUTS.contains(&l))
        {
            continue;
        }
        let mut finishes: Vec<String> = card.finishes.iter().flatten().map(|f| finish(f)).collect();
        finishes.sort();
        let (image_url, image_large_url) = images(&card);
        let prices = card.prices.as_ref();
        rows.push(Row {
            id: row_id(&card.set, &card.collector_number, ""),
            kind: "card".into(),
            name: card.name.clone(),
            set_code: card.set.clone(),
            number: card.collector_number.clone(),
            variant: String::new(),
            rarity: card.rarity.clone().unwrap_or_default(),
            languages: vec!["en".into()],
            finishes,
            category: String::new(),
            image_url,
            image_large_url,
            source_key: card.id.clone(),
            source_cardmarket_id: positive_int(&card.cardmarket_id),
            price_eur_cents: cents(prices.and_then(|p| p.eur.as_ref())),
            price_eur_foil_cents: cents(prices.and_then(|p| p.eur_foil.as_ref())),
        });
    }
    Ok(rows)
}

/// Fetches the sets and the English paper printings. `progress(downloaded, total)` is called while the bulk file is
/// downloaded (not when the cached copy is used).
pub async fn fetch(
    client: &reqwest::Client,
    sources: &Sources,
    cache_dir: &Path,
    progress: &(dyn Fn(u64, Option<u64>) + Sync),
) -> Result<ScryfallData> {
    let sets_url = sources.scryfall_api.join("sets").map_err(source_err)?;
    let list: SetsList = api_get(client, sets_url).await?;
    let mut sets = Vec::new();
    let mut digital_sets = HashSet::new();
    for s in list.data {
        if s.digital {
            digital_sets.insert(s.code);
            continue;
        }
        let released_at = match s.released_at.as_deref().filter(|d| !d.is_empty()) {
            Some(d) => Some(NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(source_err)?),
            None => None,
        };
        sets.push(CardSet {
            code: s.code,
            name: s.name,
            released_at,
        });
    }

    let (path, updated_at) = bulk_file(client, sources, cache_dir, progress).await?;
    let parse_path = path.clone();
    let parsed = tokio::task::spawn_blocking(move || read_rows(&parse_path, &digital_sets))
        .await
        .map_err(source_err)?;
    let rows = match parsed {
        Ok(rows) => rows,
        Err(e) => {
            // A file that does not parse is downloaded again next time.
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
    };

    let mut groups: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for row in rows {
        groups.entry(row.id.clone()).or_default().push(row);
    }
    let rows = groups.into_values().map(merge_rows).collect();
    Ok(ScryfallData {
        sets,
        rows,
        updated_at,
    })
}
