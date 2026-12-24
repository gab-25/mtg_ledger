//! Storage locations: the boxes and binders of the stock, their capacity and how full they are.
//!
//! A location is a code; the copies in it are the items whose `location` text equals the code. A code written on
//! items without a `location` row is listed too (id and capacity null).

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;
use serde_json::{json, Value};

use super::items::{fail, integer, keep, text, FieldErrors, ItemError, REQUIRED};
use super::timestamp;
use crate::Result;

/// The columns that can be sorted on (`note` can only be filtered).
const SORTABLE: [&str; 4] = ["code", "capacity", "used", "free"];

/// The locations then the codes written on items without a row, by code unless `ordering` (`"used"`, `"-free"`, …)
/// names a column; rows without a value in it come last either way.
pub fn rows(conn: &Connection, ordering: &str) -> Result<Vec<Value>> {
    let mut used: HashMap<String, i64> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT location, SUM(quantity) FROM collection_item WHERE location <> '' GROUP BY location",
    )?;
    for r in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (code, n) = r?;
        used.insert(code, n);
    }
    let mut out = Vec::new();
    let mut stmt = conn.prepare("SELECT id, code, capacity, note FROM location")?;
    for r in stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, String>(3)?,
        ))
    })? {
        let (id, code, capacity, note) = r?;
        let n = used.remove(&code).unwrap_or(0);
        out.push(json!({
            "id": id, "code": code, "capacity": capacity, "used": n,
            "free": capacity.map(|c| c - n), "note": note,
        }));
    }
    for (code, n) in used {
        out.push(json!({
            "id": null, "code": code, "capacity": null, "used": n, "free": null, "note": "",
        }));
    }
    out.sort_by(|a, b| a["code"].as_str().cmp(&b["code"].as_str()));
    let (descending, name) = match ordering.strip_prefix('-') {
        Some(n) => (true, n),
        None => (false, ordering),
    };
    if SORTABLE.contains(&name) {
        let (mut present, missing): (Vec<Value>, Vec<Value>) =
            out.into_iter().partition(|r| !r[name].is_null());
        present.sort_by(|a, b| {
            let o = match (a[name].as_str(), b[name].as_str()) {
                (Some(x), Some(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
                _ => a[name].as_i64().cmp(&b[name].as_i64()),
            };
            if descending {
                o.reverse()
            } else {
                o
            }
        });
        present.extend(missing);
        out = present;
    }
    Ok(out)
}

fn number(params: &HashMap<String, String>, name: &str) -> Option<Decimal> {
    let s = params.get(name)?.trim();
    s.parse::<Decimal>()
        .ok()
        .or_else(|| Decimal::from_scientific(s).ok())
}

/// The rows of `rows(conn, ordering)` that pass the column filters of the page: `code`/`note` contain a text,
/// `capacity`/`used`/`free` `_min`/`_max` bound a number. A value that does not parse is ignored.
pub fn list(conn: &Connection, params: &HashMap<String, String>) -> Result<Vec<Value>> {
    let ordering = params.get("ordering").map_or("", |s| s.trim());
    let mut rows = rows(conn, ordering)?;
    for name in ["code", "note"] {
        let needle = params
            .get(name)
            .map_or(String::new(), |s| s.trim().to_lowercase());
        if !needle.is_empty() {
            rows.retain(|r| {
                r[name]
                    .as_str()
                    .is_some_and(|v| v.to_lowercase().contains(&needle))
            });
        }
    }
    for name in ["capacity", "used", "free"] {
        for (suffix, upper) in [("min", false), ("max", true)] {
            if let Some(bound) = number(params, &format!("{name}_{suffix}")) {
                rows.retain(|r| {
                    r[name].as_i64().is_some_and(|v| {
                        if upper {
                            Decimal::from(v) <= bound
                        } else {
                            Decimal::from(v) >= bound
                        }
                    })
                });
            }
        }
    }
    Ok(rows)
}

/// The fields of a location as sent: `None` for what was left out.
pub struct LocationForm {
    code: Option<std::result::Result<String, String>>,
    capacity: Option<std::result::Result<Option<i64>, String>>,
    note: Option<std::result::Result<String, String>>,
}

impl LocationForm {
    pub fn from_json(body: &Value) -> Self {
        let sent = |k: &str| body.get(k).is_some();
        LocationForm {
            code: sent("code").then(|| text(body, "code", 40)),
            capacity: sent("capacity").then(|| integer(body, "capacity", 0)),
            note: sent("note").then(|| text(body, "note", 200)),
        }
    }
}

/// Adds a location; its id and code.
pub fn create(
    conn: &mut Connection,
    form: LocationForm,
) -> std::result::Result<(i64, String), ItemError> {
    save(conn, None, form)
}

/// Changes a location (a field left out keeps its value); a new code moves the items written with the old one.
/// Its code; `NotFound` when there is no such location.
pub fn update(
    conn: &mut Connection,
    id: i64,
    form: LocationForm,
) -> std::result::Result<String, ItemError> {
    save(conn, Some(id), form).map(|(_, code)| code)
}

fn save(
    conn: &mut Connection,
    id: Option<i64>,
    form: LocationForm,
) -> std::result::Result<(i64, String), ItemError> {
    let tx = conn.transaction()?;
    let current: Option<(String, Option<i64>, String)> = match id {
        Some(id) => Some(
            tx.query_row(
                "SELECT code, capacity, note FROM location WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or(ItemError::NotFound)?,
        ),
        None => None,
    };
    let mut errors = FieldErrors::new();
    let code = match form.code {
        Some(r) => keep(&mut errors, "code", r),
        None => current.as_ref().map(|c| c.0.clone()),
    };
    let capacity = match form.capacity {
        Some(r) => keep(&mut errors, "capacity", r).flatten(),
        None => current.as_ref().and_then(|c| c.1),
    };
    let note = match form.note {
        Some(r) => keep(&mut errors, "note", r),
        None => current.as_ref().map(|c| c.2.clone()),
    }
    .unwrap_or_default();
    match &code {
        None if !errors.contains_key("code") => fail(&mut errors, "code", REQUIRED),
        Some(c) if c.is_empty() => fail(&mut errors, "code", REQUIRED),
        Some(c) => {
            let clash: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM location WHERE code = ?1 AND id IS NOT ?2)",
                params![c, id],
                |r| r.get(0),
            )?;
            if clash {
                fail(
                    &mut errors,
                    "code",
                    format!("You already have a location {c}."),
                );
            }
        }
        None => {}
    }
    if !errors.is_empty() {
        return Err(ItemError::Invalid(errors));
    }
    let code = code.expect("validated");
    let id = match (id, current) {
        (Some(id), Some((old, ..))) => {
            tx.execute(
                "UPDATE location SET code = ?2, capacity = ?3, note = ?4 WHERE id = ?1",
                params![id, code, capacity, note],
            )?;
            if old != code {
                tx.execute(
                    "UPDATE collection_item SET location = ?2, updated_at = ?3 WHERE location = ?1",
                    params![old, code, timestamp()],
                )?;
            }
            id
        }
        _ => {
            tx.execute(
                "INSERT INTO location(code, capacity, note) VALUES (?1, ?2, ?3)",
                params![code, capacity, note],
            )?;
            tx.last_insert_rowid()
        }
    };
    tx.commit()?;
    Ok((id, code))
}

/// Deletes a location (the items keep their location text); its code, None when there is no such location.
pub fn delete(conn: &Connection, id: i64) -> Result<Option<String>> {
    let code: Option<String> = conn
        .query_row("SELECT code FROM location WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    if code.is_some() {
        conn.execute("DELETE FROM location WHERE id = ?1", [id])?;
    }
    Ok(code)
}

/// The location with a capacity and the most free slots, at least `copies`; ties by code. None when none has room.
pub fn suggest(conn: &Connection, copies: i64) -> Result<Option<String>> {
    Ok(rows(conn, "")?
        .into_iter()
        .filter_map(|r| Some((r["free"].as_i64()?, r["code"].as_str()?.to_owned())))
        .filter(|(free, _)| *free >= copies)
        .min_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, code)| code))
}
