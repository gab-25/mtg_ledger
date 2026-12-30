//! Market prices of listings: the live price on the market, read by the agents.
//!
//! Rules of `ledger/market_prices.py` and the `prices` view of `ledger/api/extension.py`. Each sync of a market
//! starts with its prices phase: [`needed`] lists the listings to read (never read first, then the oldest past
//! [`MARKET_PRICE_TTL`], at most [`PRICES_CAP`]) and [`record`] stores what the agent read, then prices the
//! listings still waiting for a price. A listing whose product the agent could not find (or whose offers it could
//! not read) comes back as an issue: its reason and the market's closest products are kept on the listing
//! (`market_issue*`) until a later reading or a successful push clears them.

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use super::links::{learn, plan_item, Reported};
use super::types::{Candidate, PriceIssue, PriceItem, PriceRow, PricesNeeded, PricesResult};
use super::{log, Level};
use crate::collection::timestamp;
use crate::domain::{Market, RunTrigger};
use crate::money;
use crate::repricing::repricer;
use crate::{Error, Result};

/// Older than this, a market price is stale.
pub const MARKET_PRICE_TTL_HOURS: i64 = 24;
/// Listings whose price one prices phase reads at most.
pub const PRICES_CAP: i64 = 500;
/// Closest market products kept per issue.
pub const ISSUE_CANDIDATES: usize = 5;
/// Statuses of an active listing (not sold, not removed): priced by the sync.
const PRICED: &str = "('to_publish','published','paused')";

/// The active listings on `market` whose market price was never read or is older than 24 hours at `now`: never
/// read first, then the oldest; at most [`PRICES_CAP`].
pub fn needed_at(conn: &Connection, market: Market, now: DateTime<Utc>) -> Result<PricesNeeded> {
    let cutoff = (now - Duration::hours(MARKET_PRICE_TTL_HOURS))
        .to_rfc3339_opts(SecondsFormat::Micros, false);
    select_needed(conn, market, Some((&cutoff, PRICES_CAP)))
}

/// Every active listing on `market`, read or not, never read first then the oldest: for a source that prices them all
/// at once (Cardmarket's price guide).
pub fn needed_all(conn: &Connection, market: Market) -> Result<PricesNeeded> {
    select_needed(conn, market, None)
}

/// The active listings on `market`; with `stale`, only those never read or read before its cutoff, at most its cap.
fn select_needed(
    conn: &Connection,
    market: Market,
    stale: Option<(&str, i64)>,
) -> Result<PricesNeeded> {
    let (filter, limit) = match stale {
        Some(_) => (
            "AND (l.market_price_at IS NULL OR datetime(l.market_price_at) < datetime(?2)) ",
            "LIMIT ?3",
        ),
        None => ("", ""),
    };
    let sql = format!(
        "SELECT l.id, l.item_id, ci.condition, ci.language, ci.foil FROM listing l \
         JOIN collection_item ci ON ci.id = l.item_id \
         WHERE l.market = ?1 AND l.status IN {PRICED} AND l.pending_delete = 0 \
           {filter}ORDER BY l.market_price_at ASC, l.id {limit}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let map = |r: &rusqlite::Row| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, bool>(4)?,
        ))
    };
    let rows = match stale {
        Some((cutoff, cap)) => stmt
            .query_map(params![market.code(), cutoff, cap], map)?
            .collect::<std::result::Result<Vec<_>, _>>()?,
        None => stmt
            .query_map(params![market.code()], map)?
            .collect::<std::result::Result<Vec<_>, _>>()?,
    };
    let mut items = Vec::with_capacity(rows.len());
    for (listing_id, item_id, condition, language, foil) in rows {
        let Some(item) = plan_item(conn, item_id)? else {
            continue;
        };
        items.push(PriceItem {
            listing_id,
            condition,
            language,
            foil,
            item,
        });
    }
    Ok(PricesNeeded {
        market: market.into(),
        items,
    })
}

/// [`needed_at`] now.
pub fn needed(conn: &Connection, market: Market) -> Result<PricesNeeded> {
    needed_at(conn, market, Utc::now())
}

fn invalid(message: String) -> Error {
    Error::Source(message)
}

/// A row's price in cents: a non-negative decimal with at most two places.
fn price_cents(row: &PriceRow) -> Result<Option<i64>> {
    row.price
        .as_deref()
        .map(|p| {
            money::parse(p).map_err(|e| {
                invalid(format!(
                    "Invalid price {p:?} for listing {}: {e}",
                    row.listing_id
                ))
            })
        })
        .transpose()
}

/// The ids of the rows' listings that are on `market`.
fn listing_exists(conn: &Connection, market: Market, id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM listing WHERE id = ?1 AND market = ?2)",
        params![id, market.code()],
        |r| r.get(0),
    )?)
}

/// Stores (inside the caller's transaction) the market prices the agent read on `market`: price (None when the market has no offer), offers, and
/// the product id it matched (learned for the printing as in a report). Rows of another market's listing (or a
/// gone one) are skipped. An invalid row fails the whole call before anything is stored.
fn record_rows(conn: &Connection, market: Market, rows: &[PriceRow]) -> Result<(i64, i64)> {
    let prices = rows.iter().map(price_cents).collect::<Result<Vec<_>>>()?;
    for row in rows {
        if let Some(offers) = row.offers.filter(|o| *o < 0) {
            return Err(invalid(format!(
                "Invalid offers {offers} for listing {}.",
                row.listing_id
            )));
        }
    }
    let tx = conn;
    let (mut saved, mut skipped) = (0, 0);
    for (row, price) in rows.iter().zip(prices) {
        if !listing_exists(tx, market, row.listing_id)? {
            skipped += 1;
            continue;
        }
        tx.execute(
            "UPDATE listing SET market_price_cents = ?2, market_offers = ?3, market_price_at = ?4, \
             market_issue = '', market_issue_candidates = '[]', market_issue_at = NULL WHERE id = ?1",
            params![row.listing_id, price, row.offers, timestamp()],
        )?;
        let printing: String = tx.query_row(
            "SELECT ci.printing_id FROM listing l JOIN collection_item ci ON ci.id = l.item_id WHERE l.id = ?1",
            [row.listing_id],
            |r| r.get(0),
        )?;
        learn(
            tx,
            &printing,
            market,
            Reported {
                cm_product_id: row.cm_product_id,
                ct_blueprint_id: row.ct_blueprint_id,
                cm_expansion_name: None,
            },
        )?;
        saved += 1;
    }
    Ok((saved, skipped))
}

/// Keeps an issue on a listing: its reason (cut to 300 characters, "unknown reason" when blank) and the first
/// [`ISSUE_CANDIDATES`] closest market products. Returns the reason stored.
pub(crate) fn set_issue(
    conn: &Connection,
    listing_id: i64,
    reason: &str,
    candidates: &[Candidate],
) -> Result<String> {
    let reason: String = if reason.is_empty() {
        "unknown reason".to_owned()
    } else {
        reason.chars().take(300).collect()
    };
    let candidates: Vec<&Candidate> = candidates.iter().take(ISSUE_CANDIDATES).collect();
    conn.execute(
        "UPDATE listing SET market_issue = ?2, market_issue_candidates = ?3, market_issue_at = ?4 WHERE id = ?1",
        params![
            listing_id,
            reason,
            serde_json::to_string(&candidates).expect("candidates serialize"),
            timestamp()
        ],
    )?;
    Ok(reason)
}

/// Stores why the agent found no price for some listings on `market` (reason and closest products); the listing
/// keeps waiting (`market_price_at` untouched, so the next sync asks again). Rows of another market's listing are
/// skipped. Returns the listings updated, in the rows' order: `(listing id, printing name, reason kept)`.
fn record_issues(
    conn: &Connection,
    market: Market,
    rows: &[PriceIssue],
) -> Result<Vec<(i64, String, String)>> {
    let mut updated: Vec<(i64, String, String)> = Vec::new();
    for row in rows {
        if updated.iter().any(|u| u.0 == row.listing_id) {
            continue;
        }
        let name: Option<String> = conn
            .query_row(
                "SELECT p.name FROM listing l JOIN collection_item ci ON ci.id = l.item_id \
                 JOIN printing p ON p.id = ci.printing_id WHERE l.id = ?1 AND l.market = ?2",
                params![row.listing_id, market.code()],
                |r| r.get(0),
            )
            .optional()?;
        let Some(name) = name else { continue };
        let reason = set_issue(
            conn,
            row.listing_id,
            &row.reason,
            row.candidates.as_deref().unwrap_or(&[]),
        )?;
        updated.push((row.listing_id, name, reason));
    }
    Ok(updated)
}

/// One warning in the sync log for the listings the agent found no market price for: how many, then as many
/// "name (reason)" as fit.
fn log_price_issues(
    conn: &Connection,
    market: Market,
    issues: &[(i64, String, String)],
) -> Result<()> {
    let n = issues.len();
    let parts: Vec<String> = issues
        .iter()
        .map(|(_, name, reason)| format!("{name} ({reason})"))
        .collect();
    let message = format!(
        "{}: {n} listing{} without a market price: {}",
        market.label(),
        if n == 1 { "" } else { "s" },
        parts.join("; ")
    );
    let message = if message.chars().count() > 300 {
        format!("{}…", message.chars().take(299).collect::<String>())
    } else {
        message
    };
    log(conn, Level::Warn, &message)
}

/// Stores what the agent read in the prices phase of a sync on `market`: the prices (`rows`), then the issues
/// (`unresolved`: the listings asked about that got no price row, kept and logged as one warning), then prices
/// the listings still waiting for one (`repriced`).
pub fn record(
    conn: &Connection,
    market: Market,
    rows: &[PriceRow],
    unresolved: &[PriceIssue],
) -> Result<PricesResult> {
    let tx = conn.unchecked_transaction()?;
    let (saved, skipped) = record_rows(&tx, market, rows)?;
    let issues = record_issues(&tx, market, unresolved)?;
    if !issues.is_empty() {
        log_price_issues(&tx, market, &issues)?;
    }
    let repriced = repricer::run(&tx, RunTrigger::Sync, Some(market))?.changes;
    tx.commit()?;
    Ok(PricesResult {
        saved,
        skipped,
        repriced,
        unresolved: issues.len() as i64,
    })
}
