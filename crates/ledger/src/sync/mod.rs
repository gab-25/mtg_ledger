//! Sync state kept by the backend: the market connection, the activity log and the conflicts to resolve.
//!
//! Rules of `services.connection`, `mark_synced`, `market_states` (now one connection) and `_log` of CardLedger.

pub mod cardtrader;
pub mod conflicts;
#[cfg(any(test, feature = "fake-driver"))]
pub mod fake;
pub mod job;
pub mod links;
pub mod lock;
pub mod matching;
pub mod plan;
pub mod prices;
pub mod prices_phase;
pub mod report;
pub mod session;
pub mod types;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::collection::timestamp;
use crate::Result;

/// The one row of `market_connection` (the schema keeps the column).
const MARKET: &str = "ct";

/// Longest log message and sync error stored.
const LOG_MESSAGE: usize = 300;
const ERROR_MESSAGE: usize = 300;

/// The log levels of `sync_log`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Error,
}

impl Level {
    pub fn code(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }

    pub fn label(code: &str) -> &'static str {
        match code {
            "warn" => "Warning",
            "error" => "Error",
            _ => "OK",
        }
    }
}

fn truncate(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Appends an entry to the activity log (the message is cut to 300 characters).
pub fn log(conn: &Connection, level: Level, message: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_log(created_at, level, message) VALUES (?1, ?2, ?3)",
        params![timestamp(), level.code(), truncate(message, LOG_MESSAGE)],
    )?;
    Ok(())
}

/// Makes sure the connection row exists (never synced when missing).
pub fn connection(conn: &Connection) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO market_connection(market, created_at) VALUES (?1, ?2)",
        params![MARKET, timestamp()],
    )?;
    Ok(())
}

/// Records a sync: ok, or error with its message; `handle` (the seller name) replaces the stored one.
pub fn mark_synced(conn: &Connection, error: Option<&str>, handle: Option<&str>) -> Result<()> {
    connection(conn)?;
    let error = error.filter(|e| !e.is_empty());
    conn.execute(
        "UPDATE market_connection SET last_sync = ?2, status = ?3, last_error = ?4,
         handle = COALESCE(?5, handle) WHERE market = ?1",
        params![
            MARKET,
            timestamp(),
            if error.is_some() { "error" } else { "ok" },
            truncate(error.unwrap_or(""), ERROR_MESSAGE),
            handle,
        ],
    )?;
    Ok(())
}

/// `{connected, status, last_sync, handle}` of the connection (the sidebar, Settings and the CardTrader page).
pub fn connection_state(conn: &Connection) -> Result<Value> {
    let row: Option<(String, Option<String>, String)> = conn
        .query_row(
            "SELECT status, last_sync, handle FROM market_connection WHERE market = ?1",
            [MARKET],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (status, last_sync, handle) = row.unwrap_or_else(|| ("off".into(), None, String::new()));
    Ok(json!({
        "connected": status != "off", "status": status, "last_sync": last_sync, "handle": handle,
    }))
}

/// The most recent sync, if there has been one.
pub fn last_sync(conn: &Connection) -> Result<Option<String>> {
    Ok(
        conn.query_row("SELECT MAX(last_sync) FROM market_connection", [], |r| {
            r.get(0)
        })?,
    )
}
