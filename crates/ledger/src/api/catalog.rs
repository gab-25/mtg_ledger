//! `GET /api/catalog/` and `GET /api/catalog/categories/`: search the printings of the catalog.

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::Json;
use rusqlite::Connection;
use serde_json::{json, Value};

use super::game::GameParam;
use super::{ApiError, AppState};
use crate::search::{self, CatalogFilter, PAGE_SIZE};
use crate::Result;

/// One page of `total` items with `Paginator.get_page` semantics: a page that is not a number gives the first, one
/// out of range (below 1 included) the last. Returns (page, num_pages).
pub fn page_of(param: Option<&str>, total: usize, per_page: usize) -> (usize, usize) {
    let num_pages = total.div_ceil(per_page).max(1);
    let page = match param.map(str::trim).map(str::parse::<i64>) {
        Some(Ok(n)) if n >= 1 && n as u64 <= num_pages as u64 => n as usize,
        Some(Ok(_)) => num_pages,
        _ => 1,
    };
    (page, num_pages)
}

fn image(id: &str, stored: &str, size: &str) -> String {
    if stored.is_empty() {
        String::new()
    } else {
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
         p.category, p.image_url, p.image_large_url, p.in_catalog, e.released_at \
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
        });
        Ok((id, row))
    })?;
    for row in rows {
        let (id, row) = row?;
        by_id.insert(id, row);
    }
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

fn distinct_column(conn: &Connection, sql: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub async fn catalog(
    _: GameParam,
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> std::result::Result<Json<Value>, ApiError> {
    let db = state.db.clone();
    let body = tokio::task::spawn_blocking(move || {
        let q = params.get("q").map(|q| q.trim()).unwrap_or("").to_owned();
        let filter = CatalogFilter::from_query(&params);
        let searched = !q.is_empty() || !filter.is_empty();
        db.with(|conn| {
            let ids = search::search(conn, &q, &filter)?;
            let (page, num_pages) =
                page_of(params.get("page").map(String::as_str), ids.len(), PAGE_SIZE);
            let start = (page - 1) * PAGE_SIZE;
            let slice = &ids[start.min(ids.len())..(start + PAGE_SIZE).min(ids.len())];
            let results = printing_rows(conn, slice)?;
            let suggestion = if !q.is_empty() && ids.is_empty() {
                search::suggestion(conn, &q)?
            } else {
                None
            };
            let rarities = distinct_column(
                conn,
                "SELECT DISTINCT rarity FROM printing WHERE rarity != '' ORDER BY rarity",
            )?;
            Ok(json!({
                "searched": searched,
                "filters": {
                    "q": q, "set": filter.set, "number": filter.number, "kind": filter.kind,
                    "category": filter.category, "owned": filter.owned, "rarity": filter.rarity,
                    "ordering": filter.ordering,
                },
                "results": results,
                "count": ids.len(),
                "page": page,
                "num_pages": num_pages,
                "rarities": rarities,
                "suggestion": suggestion,
            }))
        })
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))??;
    Ok(Json(body))
}

pub async fn categories(
    _: GameParam,
    State(state): State<AppState>,
) -> std::result::Result<Json<Vec<String>>, ApiError> {
    let rows = state.db.with(|conn| {
        distinct_column(
            conn,
            "SELECT DISTINCT category FROM printing WHERE kind = 'sealed' AND category != '' ORDER BY category",
        )
    })?;
    Ok(Json(rows))
}
