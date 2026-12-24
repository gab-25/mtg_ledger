//! The Sync page's payload and the resolution of conflicts (`ledger/api/sync.py`, `services.resolve_conflict`).

use std::collections::HashMap;

use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use super::{log, market_states, Level};
use crate::collection::query::{enum_values, like_contains, param, text};
use crate::collection::timestamp;
use crate::domain::Market;
use crate::Result;

/// Entries of the activity log on the page.
const LOG_SIZE: i64 = 20;

/// Order of the conflicts table: the validated `ordering` (`name`, `service`), oldest first when absent.
fn order_sql(params: &HashMap<String, String>) -> String {
    let ordering = param(params, "ordering");
    let (descending, name) = match ordering.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, ordering),
    };
    let expr = match name {
        "name" => "p.name COLLATE NOCASE",
        "service" => "c.market",
        _ => return "c.created_at, c.id".to_owned(),
    };
    format!("{expr} {}, c.id", if descending { "DESC" } else { "ASC" })
}

fn conflicts(conn: &Connection, params: &HashMap<String, String>) -> Result<Vec<Value>> {
    let mut clauses = vec!["c.resolution = 'open'".to_owned()];
    let mut args: Vec<Sql> = Vec::new();
    let name = param(params, "name");
    if !name.is_empty() {
        clauses.push("p.name LIKE ? ESCAPE '\\'".into());
        args.push(text(&like_contains(name)));
    }
    for (key, column) in [("ledger", "c.local_value"), ("remote", "c.remote_value")] {
        let value = param(params, key);
        if !value.is_empty() {
            clauses.push(format!("{column} LIKE ? ESCAPE '\\'"));
            args.push(text(&like_contains(value)));
        }
    }
    let q = param(params, "q");
    if !q.is_empty() {
        clauses.push("(p.name LIKE ? ESCAPE '\\' OR p.expansion_code LIKE ? ESCAPE '\\')".into());
        let like = text(&like_contains(q));
        args.push(like.clone());
        args.push(like);
    }
    let services = enum_values(params, "service", |v| Market::from_code(v).is_some());
    if !services.is_empty() {
        clauses.push(format!(
            "c.market IN ({})",
            vec!["?"; services.len()].join(",")
        ));
        args.extend(services.iter().map(|s| text(s)));
    }
    let sql = format!(
        "SELECT c.id, p.name, p.expansion_code, ci.condition, ci.language, c.market, c.local_value, c.remote_value
         FROM sync_conflict c JOIN collection_item ci ON ci.id = c.item_id JOIN printing p ON p.id = ci.printing_id
         WHERE {} ORDER BY {}",
        clauses.join(" AND "),
        order_sql(params)
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), |r| {
            let market: String = r.get(5)?;
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "set_code": r.get::<_, String>(2)?.to_uppercase(),
                "condition": r.get::<_, String>(3)?,
                "language": r.get::<_, String>(4)?,
                "service": Market::from_code(&market).map_or("", |m| m.label()),
                "market": market,
                "local_value": r.get::<_, String>(6)?,
                "remote_value": r.get::<_, String>(7)?,
            }))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// `GET /api/sync/`: the pending and unpriced listings, the connections, the open conflicts and the last activity.
pub fn page(conn: &Connection, params: &HashMap<String, String>) -> Result<Value> {
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0));
    let mut connections = market_states(conn)?;
    for c in &mut connections {
        let code = c["code"].as_str().unwrap_or("").to_owned();
        let orders: Option<String> = conn
            .query_row(
                "SELECT orders_synced_at FROM market_connection WHERE market = ?1",
                [&code],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let open: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sync_conflict WHERE market = ?1 AND resolution = 'open'",
            [&code],
            |r| r.get(0),
        )?;
        c["orders_synced_at"] = json!(orders);
        c["open_conflicts"] = json!(open);
    }
    let mut stmt = conn.prepare(
        "SELECT created_at, level, message FROM sync_log ORDER BY created_at DESC, id DESC LIMIT ?1",
    )?;
    let entries = stmt
        .query_map([LOG_SIZE], |r| {
            let level: String = r.get(1)?;
            Ok(json!({
                "created_at": r.get::<_, String>(0)?, "level_label": Level::label(&level), "level": level,
                "message": r.get::<_, String>(2)?,
            }))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(json!({
        "pending_changes": count("SELECT COUNT(*) FROM listing WHERE status = 'to_publish' AND price_cents IS NOT NULL")?,
        "unpriced": count("SELECT COUNT(*) FROM listing WHERE status = 'to_publish' AND price_cents IS NULL")?,
        "connections": connections,
        "conflicts": conflicts(conn, params)?,
        "log": entries,
    }))
}

/// What a resolution did.
pub enum Resolved {
    /// The conflict is resolved; the card's name.
    Done(String),
    /// No such open conflict.
    Missing,
}

/// Resolves an open conflict keeping `ledger` or `remote`; "remote" applies the market's value to the listing.
pub fn resolve(conn: &mut Connection, id: i64, keep: &str) -> Result<Resolved> {
    let tx = conn.transaction()?;
    type Row = (i64, String, String, Option<i64>, String);
    let row: Option<Row> = tx
        .query_row(
            "SELECT c.item_id, c.market, c.field, c.remote_amount, p.name
             FROM sync_conflict c JOIN collection_item ci ON ci.id = c.item_id
             JOIN printing p ON p.id = ci.printing_id WHERE c.id = ?1 AND c.resolution = 'open'",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((item_id, market, field, amount, name)) = row else {
        return Ok(Resolved::Missing);
    };
    let now = timestamp();
    let listing: Option<i64> = tx
        .query_row(
            "SELECT id FROM listing WHERE item_id = ?1 AND market = ?2",
            params![item_id, market],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(listing) = listing {
        if keep == "remote" {
            match (field.as_str(), amount) {
                // remote_amount: cents for a price, units for a quantity
                ("price", Some(cents)) => {
                    tx.execute(
                        "UPDATE listing SET price_cents = ?2, updated_at = ?3 WHERE id = ?1",
                        params![listing, cents, now],
                    )?;
                }
                ("quantity", Some(units)) => {
                    tx.execute(
                        "UPDATE listing SET quantity = ?2, updated_at = ?3 WHERE id = ?1",
                        params![listing, units.max(0), now],
                    )?;
                }
                // gone from the market: no longer listed
                ("status", _) => {
                    tx.execute(
                        "UPDATE listing SET market_listing_id = '', status = 'sold', sold_at = COALESCE(sold_at, ?2), updated_at = ?2 WHERE id = ?1",
                        params![listing, now],
                    )?;
                }
                _ => {
                    tx.execute(
                        "UPDATE listing SET updated_at = ?2 WHERE id = ?1",
                        params![listing, now],
                    )?;
                }
            }
        } else if field == "status" {
            // the Ledger wins: the product is created again on the next publish
            tx.execute(
                "UPDATE listing SET market_listing_id = '', status = 'to_publish', updated_at = ?2 WHERE id = ?1",
                params![listing, now],
            )?;
        } else {
            tx.execute(
                "UPDATE listing SET status = 'to_publish', updated_at = ?2 WHERE id = ?1",
                params![listing, now],
            )?;
        }
    }
    tx.execute(
        "UPDATE sync_conflict SET resolution = ?2 WHERE id = ?1",
        params![id, keep],
    )?;
    let label = Market::from_code(&market).map_or("", |m| m.label());
    let kept = if keep == "remote" {
        "kept remote"
    } else {
        "kept ledger"
    };
    log(
        &tx,
        Level::Ok,
        &format!("{label}: conflict on {name} resolved ({kept})"),
    )?;
    tx.commit()?;
    Ok(Resolved::Done(name))
}

/// Opens or refreshes the conflicts between the published listings on `market` and `remote` (the market's stock:
/// `market listing id -> (price in cents, quantity)`), and closes the open ones no longer found. Returns the
/// number of open conflicts (`services.diff_listings`). `remote_amount` is cents for a price, units for a quantity.
pub fn diff_listings(
    conn: &Connection,
    market: Market,
    remote: &HashMap<String, (Option<i64>, Option<i64>)>,
) -> Result<i64> {
    let label = market.label();
    let mut stmt = conn.prepare(
        "SELECT item_id, market_listing_id, price_cents, quantity FROM listing \
         WHERE market = ?1 AND status = 'published' AND pending_delete = 0 AND market_listing_id != '' ORDER BY id",
    )?;
    let listings = stmt
        .query_map([market.code()], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut seen: Vec<i64> = Vec::new();
    for (item_id, market_id, price, quantity) in listings {
        // (field, local text, remote text, remote amount)
        let mut diffs: Vec<(&str, String, String, Option<i64>)> = Vec::new();
        match remote.get(&market_id) {
            None => diffs.push((
                "status",
                "Published".into(),
                format!("Not on {label}"),
                None,
            )),
            Some((remote_price, remote_qty)) => {
                if let (Some(rp), Some(lp)) = (remote_price, price) {
                    if *rp != lp {
                        let text =
                            |c| format!("€{}", crate::money::to_api(Some(c)).unwrap_or_default());
                        diffs.push(("price", text(lp), text(*rp), Some(*rp)));
                    }
                }
                if let Some(rq) = remote_qty {
                    if *rq != quantity {
                        diffs.push((
                            "quantity",
                            format!("{quantity} for sale"),
                            format!("{rq} for sale"),
                            Some(*rq),
                        ));
                    }
                }
            }
        }
        for (field, local, remote_value, amount) in diffs {
            let open: Option<i64> = conn
                .query_row(
                    "SELECT id FROM sync_conflict WHERE market = ?1 AND item_id = ?2 AND field = ?3 \
                     AND resolution = 'open' ORDER BY id LIMIT 1",
                    params![market.code(), item_id, field],
                    |r| r.get(0),
                )
                .optional()?;
            let id = match open {
                Some(id) => {
                    conn.execute(
                        "UPDATE sync_conflict SET local_value = ?2, remote_value = ?3, remote_amount = ?4 WHERE id = ?1",
                        params![id, local, remote_value, amount],
                    )?;
                    id
                }
                None => {
                    conn.execute(
                        "INSERT INTO sync_conflict(market, item_id, field, local_value, remote_value, remote_amount, created_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![market.code(), item_id, field, local, remote_value, amount, timestamp()],
                    )?;
                    conn.last_insert_rowid()
                }
            };
            seen.push(id);
        }
    }
    let open: Vec<i64> = conn
        .prepare("SELECT id FROM sync_conflict WHERE market = ?1 AND resolution = 'open'")?
        .query_map([market.code()], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    for id in open.into_iter().filter(|id| !seen.contains(id)) {
        conn.execute("DELETE FROM sync_conflict WHERE id = ?1", [id])?;
    }
    Ok(seen.len() as i64)
}
