//! CardTrader's public blueprint list (its product catalog) for Magic, used only to link our rows to CardTrader
//! product ids. The raw answer is saved to `<cache>/cardtrader/mtg.json` (overwritten on success).

use std::path::Path;

use serde_json::Value;

use super::Sources;
use crate::{Error, Result};

/// CardTrader's game id for Magic in the manasearch URL.
const GAME_ID: u32 = 1;
/// The category (`c`) of single cards.
const SINGLES: i64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blueprint {
    pub id: i64,
    pub expansion_code: String,
    pub expansion_name: String,
    pub number: String,
    pub name: String,
}

fn source_err(e: impl std::fmt::Display) -> Error {
    Error::Source(format!("CardTrader: {e}"))
}

/// A reqwest error with its causes.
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

fn clip(item: &Value) -> String {
    item.to_string().chars().take(100).collect()
}

fn text(item: &Value, key: &str) -> String {
    match item.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn parse(items: &Value, url: &str) -> Result<Vec<Blueprint>> {
    let items = items
        .as_array()
        .ok_or_else(|| source_err(format!("{url}: the answer is not a list")))?;
    let mut result = Vec::new();
    for item in items {
        let has_keys = item
            .as_object()
            .is_some_and(|o| ["rid", "n", "c"].iter().all(|k| o.contains_key(*k)));
        if !has_keys {
            return Err(source_err(format!(
                "{url}: entry without rid, n or c: {}",
                clip(item)
            )));
        }
        let id = item["rid"].as_i64().filter(|id| *id > 0);
        let name = item["n"].as_str();
        let (Some(id), Some(name)) = (id, name) else {
            return Err(source_err(format!(
                "{url}: entry with a bad rid or n: {}",
                clip(item)
            )));
        };
        if item["c"].as_f64() != Some(SINGLES as f64) {
            continue;
        }
        result.push(Blueprint {
            id,
            expansion_code: text(item, "xx"),
            expansion_name: text(item, "x"),
            number: text(item, "cn"),
            name: name.to_owned(),
        });
    }
    Ok(result)
}

/// The single-card blueprints of Magic. An HTTP error, an answer that is not a JSON list (a Cloudflare challenge
/// page) or an entry without `rid`, `n` or `c`, with a `rid` that is not a positive integer or an `n` that is not a
/// string is an error and leaves the cached file as it was.
pub async fn fetch(
    client: &reqwest::Client,
    sources: &Sources,
    cache_dir: &Path,
) -> Result<Vec<Blueprint>> {
    let mut url = sources
        .cardtrader_web
        .join(&format!("en-EU/manasearch/{GAME_ID}/blueprints.json"))
        .map_err(source_err)?;
    url.set_query(Some("pool_items_locale=en"));
    let shown = url.to_string();
    let bytes = client
        .get(url)
        .send()
        .await
        .map_err(http_err)?
        .error_for_status()
        .map_err(http_err)?
        .bytes()
        .await
        .map_err(http_err)?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|e| source_err(format!("{shown}: the answer is not JSON: {e}")))?;
    let blueprints = parse(&value, &shown)?;

    let folder = cache_dir.join("cardtrader");
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(source_err)?;
    let tmp = folder.join("mtg.json.part");
    let path = folder.join("mtg.json");
    if let Err(e) = tokio::fs::write(&tmp, &bytes).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(source_err(e));
    }
    if let Err(e) = tokio::fs::rename(&tmp, &path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(source_err(e));
    }
    Ok(blueprints)
}
