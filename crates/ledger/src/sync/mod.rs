//! Sync state kept by the backend: the markets' connections, the activity log and the conflicts to resolve.
//!
//! Rules of `services.connection`, `mark_synced`, `market_states` and `_log` of CardLedger.

pub mod cardmarket;
pub mod cardtrader;
pub mod conflicts;
pub mod driver;
#[cfg(any(test, feature = "fake-driver"))]
pub mod fake;
pub mod job;
pub mod links;
pub mod lock;
pub mod matching;
pub mod plan;
pub mod price_guide;
pub mod prices;
pub mod prices_phase;
pub mod report;
pub mod session;
pub mod types;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::collection::timestamp;
use crate::domain::Market;
use crate::Result;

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

/// Makes sure the market has a connection row (never synced when missing).
pub fn connection(conn: &Connection, market: Market) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO market_connection(market, created_at) VALUES (?1, ?2)",
        params![market.code(), timestamp()],
    )?;
    Ok(())
}

/// Records a sync of the market: ok, or error with its message; `handle` (the seller name) replaces the stored one.
pub fn mark_synced(
    conn: &Connection,
    market: Market,
    error: Option<&str>,
    handle: Option<&str>,
) -> Result<()> {
    connection(conn, market)?;
    let error = error.filter(|e| !e.is_empty());
    conn.execute(
        "UPDATE market_connection SET last_sync = ?2, status = ?3, last_error = ?4,
         handle = COALESCE(?5, handle) WHERE market = ?1",
        params![
            market.code(),
            timestamp(),
            if error.is_some() { "error" } else { "ok" },
            truncate(error.unwrap_or(""), ERROR_MESSAGE),
            handle,
        ],
    )?;
    Ok(())
}

/// `[{code, name, connected, status, last_sync, handle}]` for Cardmarket and CardTrader (the sidebar and the Sync page).
pub fn market_states(conn: &Connection) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for market in Market::ALL {
        let row: Option<(String, Option<String>, String)> = conn
            .query_row(
                "SELECT status, last_sync, handle FROM market_connection WHERE market = ?1",
                [market.code()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (status, last_sync, handle) =
            row.unwrap_or_else(|| ("off".into(), None, String::new()));
        out.push(json!({
            "code": market.code(), "name": market.label(), "connected": status != "off",
            "status": status, "last_sync": last_sync, "handle": handle,
        }));
    }
    Ok(out)
}

/// The most recent sync of any market, if there has been one.
pub fn last_sync(conn: &Connection) -> Result<Option<String>> {
    Ok(
        conn.query_row("SELECT MAX(last_sync) FROM market_connection", [], |r| {
            r.get(0)
        })?,
    )
}
