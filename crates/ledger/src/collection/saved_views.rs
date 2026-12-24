//! Saved collection views: named collection query strings, in order (a tab each on the Collection page).

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use super::items::{fail, integer, keep, text, FieldErrors, ItemError, REQUIRED};
use super::timestamp;
use crate::Result;

/// Old `?view=` keys and the key that replaced them.
const VIEW_ALIASES: [(&str, &str); 1] = [("below_trend", "below_market")];

/// Python's `urllib.parse.quote_plus` with no safe characters.
fn quote_plus(s: &str, out: &mut String) {
    for b in s.bytes() {
        match b {
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'.' | b'-' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
}

/// A collection query string without `page` and `game` (and without a leading `?`), blank values dropped, an old
/// `view` key replaced by its current one.
pub fn clean_query(value: &str) -> String {
    let value = value.trim().trim_start_matches('?');
    let mut out = String::new();
    for (k, v) in url::form_urlencoded::parse(value.as_bytes()) {
        if v.is_empty() || k == "page" || k == "game" {
            continue;
        }
        let v = if k == "view" {
            VIEW_ALIASES
                .iter()
                .find(|(old, _)| *old == v)
                .map_or(v.as_ref(), |(_, new)| new)
        } else {
            v.as_ref()
        };
        if !out.is_empty() {
            out.push('&');
        }
        quote_plus(&k, &mut out);
        out.push('=');
        quote_plus(v, &mut out);
    }
    out
}

type Field<T> = Option<std::result::Result<T, String>>;

/// The fields of a saved view as sent: `None` for what was left out.
pub struct ViewForm {
    name: Field<String>,
    query: Field<String>,
    position: Field<Option<i64>>,
}

impl ViewForm {
    pub fn from_json(body: &Value) -> Self {
        let sent = |k: &str| body.get(k).is_some();
        ViewForm {
            name: sent("name").then(|| text(body, "name", 60)),
            query: sent("query").then(|| text(body, "query", 500)),
            position: sent("position").then(|| integer(body, "position", 1)),
        }
    }
}

fn row(id: i64, name: &str, query: &str, position: i64, created_at: &str) -> Value {
    json!({"id": id, "name": name, "query": clean_query(query), "position": position, "created_at": created_at})
}

/// The views in order: `[{id, name, query, position, created_at}]`.
pub fn list(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, query, position, created_at FROM saved_view ORDER BY position, id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(row(
                r.get(0)?,
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                r.get(3)?,
                &r.get::<_, String>(4)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Puts the view `id` at `position` (1-based, clamped; `None` = last) among the views, renumbering the others.
fn move_to(conn: &Connection, id: i64, position: Option<i64>) -> Result<()> {
    let mut ids: Vec<i64> = {
        let mut stmt =
            conn.prepare("SELECT id FROM saved_view WHERE id <> ?1 ORDER BY position, id")?;
        let ids = stmt
            .query_map([id], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        ids
    };
    let len = ids.len() as i64;
    let at = position.map_or(len + 1, |p| p.clamp(1, len + 1));
    ids.insert((at - 1) as usize, id);
    renumber(conn, &ids)
}

fn renumber(conn: &Connection, ids: &[i64]) -> Result<()> {
    for (n, id) in ids.iter().enumerate() {
        conn.execute(
            "UPDATE saved_view SET position = ?2 WHERE id = ?1 AND position <> ?2",
            params![id, n as i64 + 1],
        )?;
    }
    Ok(())
}

/// Saves a view: a new one (position default last) or, with `id`, a change (a field left out keeps its value; a
/// `position` moves it). The view as answered.
pub fn save(
    conn: &mut Connection,
    id: Option<i64>,
    form: ViewForm,
) -> std::result::Result<Value, ItemError> {
    let tx = conn.transaction()?;
    let current: Option<(String, String)> = match id {
        Some(id) => Some(
            tx.query_row(
                "SELECT name, query FROM saved_view WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(ItemError::NotFound)?,
        ),
        None => None,
    };
    let mut errors = FieldErrors::new();
    let name = match form.name {
        Some(r) => keep(&mut errors, "name", r),
        None => current.as_ref().map(|c| c.0.clone()),
    };
    match &name {
        Some(n) if n.is_empty() => fail(&mut errors, "name", REQUIRED),
        None if !errors.contains_key("name") => fail(&mut errors, "name", REQUIRED),
        _ => {}
    }
    let query = match form.query {
        Some(r) => keep(&mut errors, "query", r),
        None => current.as_ref().map(|c| c.1.clone()),
    }
    .unwrap_or_default();
    let position = match form.position {
        Some(r) => keep(&mut errors, "position", r).flatten(),
        None => None,
    };
    if !errors.is_empty() {
        return Err(ItemError::Invalid(errors));
    }
    let name = name.expect("validated");
    let query = clean_query(&query);
    let id = match id {
        Some(id) => {
            tx.execute(
                "UPDATE saved_view SET name = ?2, query = ?3 WHERE id = ?1",
                params![id, name, query],
            )?;
            if position.is_some() {
                move_to(&tx, id, position)?;
            }
            id
        }
        None => {
            tx.execute(
                "INSERT INTO saved_view(name, query, position, created_at) VALUES (?1, ?2, 1, ?3)",
                params![name, query, timestamp()],
            )?;
            let id = tx.last_insert_rowid();
            move_to(&tx, id, position)?;
            id
        }
    };
    let saved = tx.query_row(
        "SELECT id, name, query, position, created_at FROM saved_view WHERE id = ?1",
        [id],
        |r| {
            Ok(row(
                r.get(0)?,
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                r.get(3)?,
                &r.get::<_, String>(4)?,
            ))
        },
    )?;
    tx.commit()?;
    Ok(saved)
}

/// Deletes a view and renumbers the others; its name, None when there is no such view.
pub fn delete(conn: &mut Connection, id: i64) -> Result<Option<String>> {
    let tx = conn.transaction()?;
    let name: Option<String> = tx
        .query_row("SELECT name FROM saved_view WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    if name.is_some() {
        tx.execute("DELETE FROM saved_view WHERE id = ?1", [id])?;
        let ids: Vec<i64> = {
            let mut stmt = tx.prepare("SELECT id FROM saved_view ORDER BY position, id")?;
            let ids = stmt
                .query_map([], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?;
            ids
        };
        renumber(&tx, &ids)?;
    }
    tx.commit()?;
    Ok(name)
}
