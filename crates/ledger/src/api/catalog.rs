//! `GET /api/catalog/` and `GET /api/catalog/categories/`: search the printings of the catalog.

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::Json;
use rusqlite::Connection;
use serde_json::{json, Value};

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

use super::{ApiError, AppState};
use crate::search::{self, CatalogFilter};
use crate::Result;

/// Everything but unreserved characters (and `:`, which ids use) is escaped in a path segment.
const PATH_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~')
    .remove(b':');

pub(super) fn image(id: &str, stored: &str, size: &str) -> String {
    if stored.is_empty() {
        String::new()
    } else {
        let id = utf8_percent_encode(id, PATH_SEGMENT);
        format!("/api/images/{id}/{size}")
    }
}

/// The rows for `ids`, in that order, with the fields every API response that shows a printing carries.
pub fn printing_rows(conn: &Connection, ids: &[String]) -> Result<Vec<Value>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let marks = vec!["?"; ids.len()].join(",");
    let mut stmt = conn.prepare(&format!(
        "SELECT p.id, p.kind, p.name, p.expansion_code, e.name, p.number, p.variant, p.rarity, p.finishes, \
         p.category, p.image_url, p.image_large_url, p.in_catalog, e.released_at, p.price_eur_cents, \
         p.price_eur_foil_cents \
         FROM printing p JOIN expansion e ON e.code = p.expansion_code WHERE p.id IN ({marks})"
    ))?;
    let mut by_id: HashMap<String, Value> = HashMap::new();
    let rows = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
        let id: String = r.get(0)?;
        let finishes: String = r.get(8)?;
        let (small, large): (String, String) = (r.get(10)?, r.get(11)?);
        let released: Option<String> = r.get(13)?;
        let year = released.and_then(|d| d.get(..4).and_then(|y| y.parse::<i64>().ok()));
        let row = json!({
            "id": id,
            "kind": r.get::<_, String>(1)?,
            "name": r.get::<_, String>(2)?,
            "expansion_code": r.get::<_, String>(3)?,
            "expansion_name": r.get::<_, String>(4)?,
            "number": r.get::<_, String>(5)?,
            "variant": r.get::<_, String>(6)?,
            "rarity": r.get::<_, String>(7)?,
            "finishes": serde_json::from_str::<Value>(&finishes).unwrap_or_else(|_| json!([])),
            "category": r.get::<_, String>(9)?,
            "image_url": image(&id, &small, "normal"),
            "image_large_url": image(&id, &large, "large"),
            "in_catalog": r.get::<_, i64>(12)? != 0,
            "year": year,
            "owned_qty": Value::Null,
            "sold_30d": 0,
            "owned_locations": [],
            "price_eur": crate::money::to_api(r.get(14)?),
            "price_eur_foil": crate::money::to_api(r.get(15)?),
        });
        Ok((id, row))
    })?;
    for row in rows {
        let (id, row) = row?;
        by_id.insert(id, row);
    }
    add_owned(conn, ids, &mut by_id)?;
    add_sold(conn, ids, &mut by_id)?;
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

/// Fills `owned_qty` (the copies owned, null without any) and `owned_locations` (distinct non-empty, sorted).
fn add_owned(conn: &Connection, ids: &[String], rows: &mut HashMap<String, Value>) -> Result<()> {
    let marks = vec!["?"; ids.len()].join(",");
    let mut stmt = conn.prepare(&format!(
        "SELECT printing_id, SUM(quantity) FROM collection_item WHERE printing_id IN ({marks}) \
         GROUP BY printing_id HAVING SUM(quantity) > 0"
    ))?;
    let owned = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    for row in owned {
        let (id, qty) = row?;
        if let Some(row) = rows.get_mut(&id) {
            row["owned_qty"] = json!(qty);
        }
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT DISTINCT printing_id, location FROM collection_item \
         WHERE printing_id IN ({marks}) AND location != '' ORDER BY printing_id, location"
    ))?;
    let places = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in places {
        let (id, location) = row?;
        if let Some(Value::Array(list)) = rows.get_mut(&id).map(|r| &mut r["owned_locations"]) {
            list.push(json!(location));
        }
    }
    Ok(())
}

/// Fills `sold_30d`: the copies sold in the last `SOLD_DAYS` days (the page's printings only).
fn add_sold(conn: &Connection, ids: &[String], rows: &mut HashMap<String, Value>) -> Result<()> {
    let marks = vec!["?"; ids.len()].join(",");
    let since = (chrono::Utc::now() - chrono::Duration::days(crate::search::SOLD_DAYS))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    let mut stmt = conn.prepare(&format!(
        "SELECT ci.printing_id, SUM(oi.quantity) FROM collection_item ci \
           JOIN listing l ON l.item_id = ci.id JOIN order_item oi ON oi.listing_id = l.id \
           JOIN \"order\" o ON o.id = oi.order_id \
          WHERE ci.printing_id IN ({marks}) AND o.state NOT IN ('canceled', 'closed') \
            AND datetime(COALESCE(o.paid_at, o.created_at)) >= ? \
          GROUP BY ci.printing_id"
    ))?;
    let params = ids.iter().cloned().chain(std::iter::once(since));
    let sold = stmt.query_map(rusqlite::params_from_iter(params), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    for row in sold {
        let (id, qty) = row?;
        if let Some(row) = rows.get_mut(&id) {
            row["sold_30d"] = json!(qty);
        }
    }
    Ok(())
}

fn distinct_column(conn: &Connection, sql: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub async fn catalog(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> std::result::Result<Json<Value>, ApiError> {
    let db = state.db.clone();
    let body = tokio::task::spawn_blocking(move || {
        let q = params.get("q").map(|q| q.trim()).unwrap_or("").to_owned();
        let filter = CatalogFilter::from_query(&params);
        let searched = !q.is_empty() || !filter.is_empty();
        db.with(|conn| {
            let found =
                search::search_page(conn, &q, &filter, params.get("page").map(String::as_str))?;
            let results = printing_rows(conn, &found.ids)?;
            let suggestion = if !q.is_empty() && found.count == 0 {
                search::suggestion(conn, &q)?
            } else {
                None
            };
            let rarities = distinct_column(
                conn,
                "SELECT DISTINCT rarity FROM printing WHERE rarity != '' ORDER BY rarity",
            )?;
            let prices_updated_at: Option<String> =
                conn.query_row("SELECT scryfall_updated_at FROM catalog_state", [], |r| {
                    r.get(0)
                })?;
            Ok(json!({
                "searched": searched,
                "filters": {
                    "q": q, "set": filter.set, "number": filter.number, "kind": filter.kind,
                    "category": filter.category, "owned": filter.owned, "rarity": filter.rarity,
                    "ordering": filter.ordering,
                },
                "results": results,
                "count": found.count,
                "page": found.page,
                "num_pages": found.num_pages,
                "rarities": rarities,
                "suggestion": suggestion,
                "prices_updated_at": prices_updated_at,
            }))
        })
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))??;
    Ok(Json(body))
}

pub async fn categories(
    State(state): State<AppState>,
) -> std::result::Result<Json<Vec<String>>, ApiError> {
    let db = state.db.clone();
    let rows = tokio::task::spawn_blocking(move || {
        db.with(|conn| {
            distinct_column(
                conn,
                "SELECT DISTINCT category FROM printing WHERE kind = 'sealed' AND category != '' ORDER BY category",
            )
        })
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))??;
    Ok(Json(rows))
}

#[cfg(test)]
mod tests {
    use super::image;

    #[test]
    fn image_url_escapes_the_id_segment() {
        assert_eq!(
            image("mtg:star:12#★/?%", "x", "normal"),
            "/api/images/mtg:star:12%23%E2%98%85%2F%3F%25/normal"
        );
    }
}
