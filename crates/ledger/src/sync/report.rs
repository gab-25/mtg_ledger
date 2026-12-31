//! Applying a run's report: results onto their listings, the market's stock against ours (conflicts, listings not
//! known here), the market ids learned, the connection state and the log (`extension.apply_report`,
//! `_apply_result`, `_reconcile`, `_suggest_item`).
//!
//! The report no longer travels over the network, so there is no idempotency per `run_id`.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use super::conflicts::diff_listings;
use super::links::{learn, Reported};
use super::plan::action_of;
use super::prices::set_issue;
use super::types::{
    ChangeResult, OrderRow, OrderState, PlanAction, Report, ReportResponse, StockRow,
};
use super::{log, mark_synced, Level};
use crate::collection::timestamp;
use crate::domain::Market;
use crate::money;
use crate::orders::{self, OrderFields, OrderLine};
use crate::Result;

/// The listing a result applies to.
struct Listing {
    id: i64,
    printing_id: String,
    status: String,
    quantity: i64,
    market_listing_id: String,
    pending_delete: bool,
}

fn load_listing(conn: &Connection, market: Market, id: i64) -> Result<Option<Listing>> {
    Ok(conn
        .query_row(
            "SELECT l.id, ci.printing_id, l.status, l.quantity, l.market_listing_id, l.pending_delete \
             FROM listing l JOIN collection_item ci ON ci.id = l.item_id WHERE l.id = ?1 AND l.market = ?2",
            params![id, market.code()],
            |r| {
                Ok(Listing {
                    id: r.get(0)?,
                    printing_id: r.get(1)?,
                    status: r.get(2)?,
                    quantity: r.get(3)?,
                    market_listing_id: r.get(4)?,
                    pending_delete: r.get(5)?,
                })
            },
        )
        .optional()?)
}

/// Applies one result of the plan to its listing. True when something changed.
fn apply_result(conn: &Connection, listing: &Listing, result: &ChangeResult) -> Result<bool> {
    let action = action_of(
        &listing.status,
        listing.pending_delete,
        listing.quantity,
        &listing.market_listing_id,
    );
    let now = timestamp();
    let remote_id = result.market_listing_id.as_deref().unwrap_or("");
    if !result.ok {
        let message: String = result
            .error
            .as_deref()
            .filter(|e| !e.is_empty())
            .unwrap_or("Unknown error")
            .chars()
            .take(300)
            .collect();
        let failed_push = matches!(action, Some(PlanAction::Create | PlanAction::Update));
        conn.execute(
            "UPDATE listing SET status = ?2, error_message = ?3, updated_at = ?4 WHERE id = ?1",
            params![
                listing.id,
                if failed_push {
                    "error"
                } else {
                    &listing.status
                },
                message,
                now
            ],
        )?;
        // the product was not found on the market: an issue the seller can act on
        if let Some(candidates) = &result.candidates {
            set_issue(conn, listing.id, &message, candidates)?;
        }
        return Ok(true);
    }
    match action {
        Some(PlanAction::Delete) => {
            if listing.pending_delete || listing.quantity < 1 && listing.status != "paused" {
                conn.execute("DELETE FROM listing WHERE id = ?1", [listing.id])?;
            } else {
                // paused: off the market, kept here
                conn.execute(
                    "UPDATE listing SET market_listing_id = '', error_message = '', updated_at = ?2 WHERE id = ?1",
                    params![listing.id, now],
                )?;
            }
            Ok(true)
        }
        Some(PlanAction::Create | PlanAction::Update) => {
            conn.execute(
                "UPDATE listing SET market_listing_id = CASE WHEN ?2 != '' THEN ?2 ELSE market_listing_id END, \
                 status = 'published', error_message = '', listed_at = COALESCE(listed_at, ?3), updated_at = ?3, \
                 market_issue = '', market_issue_candidates = '[]', market_issue_at = NULL WHERE id = ?1",
                params![listing.id, remote_id, now],
            )?;
            Ok(true)
        }
        None if !remote_id.is_empty() && listing.market_listing_id.is_empty() => {
            // changed since the plan: only learn its id
            conn.execute(
                "UPDATE listing SET market_listing_id = ?2, updated_at = ?3 WHERE id = ?1",
                params![listing.id, remote_id, now],
            )?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Sort key of the items a shared product id may be (the catalog gives one id to several printings): for a foil
/// copy the foil-only printing first (MTG 101★ before 101), for a non-foil one a printing with a non-foil finish;
/// then an English printing (-EN), then the oldest item.
fn preference(finishes: &str, number: &str, id: i64, foil: bool) -> (bool, bool, i64) {
    let finishes: Vec<String> = serde_json::from_str(finishes).unwrap_or_default();
    let finish = if foil {
        finishes == ["foil"]
    } else {
        finishes.iter().any(|f| f == "nonfoil")
    };
    (!finish, !number.to_uppercase().contains("-EN"), id)
}

/// The collection item a market listing not known here probably is (its product: the catalog's id of the printing,
/// else the learned one; same copies), or None. An id several printings share picks by foil, then the English
/// printing.
fn suggest_item(conn: &Connection, row: &StockRow) -> Result<Option<i64>> {
    let (market, id) = if let Some(id) = row.cm_product_id.filter(|i| *i != 0) {
        (Market::Cardmarket, id)
    } else if let Some(id) = row.ct_blueprint_id.filter(|i| *i != 0) {
        (Market::CardTrader, id)
    } else {
        return Ok(None);
    };
    let column = match market {
        Market::Cardmarket => "cm_product_id",
        Market::CardTrader => "ct_blueprint_id",
    };
    let sql = format!(
        "SELECT ci.id, p.finishes, p.number FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
         WHERE (p.{column} = ?1 OR (p.{column} IS NULL AND EXISTS( \
             SELECT 1 FROM market_link ml WHERE ml.printing_id = p.id AND ml.{column} = ?1))) \
           AND (?2 = '' OR ci.condition = ?2) AND (?3 = '' OR ci.language = ?3) AND ci.foil = ?4 \
         ORDER BY ci.id LIMIT 50"
    );
    let mut stmt = conn.prepare(&sql)?;
    let items = stmt
        .query_map(params![id, row.condition, row.language, row.foil], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(items
        .into_iter()
        .min_by_key(|(item, finishes, number)| preference(finishes, number, *item, row.foil))
        .map(|i| i.0))
}

/// Conflicts for the known listings that differ from the market's stock, and the stock rows not known here. A
/// known listing's row teaches its printing the market's ids (ids only, no expansion name).
fn reconcile(
    conn: &Connection,
    market: Market,
    stock: &[StockRow],
    prices: &[Option<i64>],
    unreadable: &[String],
) -> Result<(i64, Vec<Value>)> {
    let mut known: HashMap<String, String> = HashMap::new(); // market listing id -> printing id
    let mut stmt = conn.prepare(
        "SELECT l.market_listing_id, ci.printing_id FROM listing l JOIN collection_item ci ON ci.id = l.item_id \
         WHERE l.market = ?1 AND l.market_listing_id != '' ORDER BY l.id",
    )?;
    for row in stmt.query_map([market.code()], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (id, printing) = row?;
        known.insert(id, printing);
    }
    let mut remote = HashMap::new();
    let mut unmatched = Vec::new();
    for (row, price) in stock.iter().zip(prices) {
        if let Some(printing) = known.get(&row.market_listing_id) {
            remote.insert(row.market_listing_id.clone(), (*price, row.quantity));
            learn(
                conn,
                printing,
                market,
                Reported {
                    cm_product_id: row.cm_product_id,
                    ct_blueprint_id: row.ct_blueprint_id,
                    cm_expansion_name: None,
                },
            )?;
        } else {
            let mut value = serde_json::to_value(row).expect("stock row serializes");
            value["price"] = json!(money::to_api(*price));
            value["item_id"] = json!(suggest_item(conn, row)?);
            unmatched.push(value);
        }
    }
    // a skipped row is on the market all the same: present, with nothing to compare
    for id in unreadable {
        remote.entry(id.clone()).or_insert((None, None));
    }
    let conflicts = diff_listings(conn, market, &remote)?;
    Ok((conflicts, unmatched))
}

/// A stock price in cents: a non-negative decimal with at most two places.
fn stock_price(row: &StockRow) -> std::result::Result<Option<i64>, String> {
    row.price
        .as_deref()
        .map(|p| money::parse(p).map_err(|e| format!("invalid price {p:?}: {e}")))
        .transpose()
}

/// An amount of an order: a decimal with at most two places, possibly negative (a net can be), in cents.
fn order_amount(value: &Option<String>) -> std::result::Result<Option<i64>, String> {
    let Some(text) = value.as_deref().map(str::trim) else {
        return Ok(None);
    };
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let cents = money::parse(digits).map_err(|e| format!("invalid amount {text:?}: {e}"))?;
    Ok(Some(if negative { -cents } else { cents }))
}

/// A market date as stored by the app (UTC, `collection::timestamp()` format); None when absent or blank.
fn order_date(value: &Option<String>) -> std::result::Result<Option<String>, String> {
    let Some(text) = value.as_deref().map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    let parsed = chrono::DateTime::parse_from_rfc3339(text)
        .map(|d| d.with_timezone(&chrono::Utc))
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").map(|d| d.and_utc())
        })
        .map_err(|_| format!("invalid date {text:?}"))?;
    Ok(Some(
        parsed.to_rfc3339_opts(chrono::SecondsFormat::Micros, false),
    ))
}

type PreparedOrder = (String, OrderFields, Vec<OrderLine>);

/// An order row as the fields and lines to save (`extension._save_order`), or why it cannot be saved.
fn prepare_order(order: &OrderRow) -> std::result::Result<PreparedOrder, String> {
    if order.market_order_id.trim().is_empty() {
        return Err("no order id".into());
    }
    let mut lines = Vec::new();
    for item in &order.items {
        if item.quantity < 1 {
            return Err(format!(
                "invalid quantity {} of {}",
                item.quantity, item.name
            ));
        }
        lines.push(OrderLine {
            market_item_id: item.market_item_id.clone(),
            market_listing_id: item.market_listing_id.clone().unwrap_or_default(),
            name: item.name.clone(),
            expansion: item.expansion.clone(),
            quantity: Some(item.quantity),
            price_cents: order_amount(&item.price)?,
            condition: item.condition.clone(),
            language: item.language.clone(),
            foil: item.foil,
        });
    }
    let total = order_amount(&order.total)?;
    let fee = order_amount(&order.market_fee)?;
    let mut net = order_amount(&order.net)?;
    // never clears a fee or net learned elsewhere: None leaves them as stored
    if net.is_none() {
        if let (Some(total), Some(fee)) = (total, fee) {
            net = Some(total - fee);
        }
    }
    let paid_at = order_date(&order.paid_at)?;
    let state = match order.state {
        OrderState::Paid => "paid",
        OrderState::Sent => "sent",
        OrderState::Arrived => "arrived",
        OrderState::Canceled => "canceled",
    };
    let fields = OrderFields {
        code: order.market_order_id.chars().take(40).collect(),
        state: state.into(),
        buyer_username: order.buyer_username.clone(),
        buyer_name: order.buyer_name.clone(),
        ship_name: order.ship_name.clone(),
        ship_street: order.ship_street.clone(),
        ship_zip: order.ship_zip.clone(),
        ship_city: order.ship_city.clone(),
        ship_province: order.ship_province.clone(),
        ship_country: order.ship_country.clone(),
        ship_country_code: order.ship_country_code.clone(),
        ship_note: order.ship_note.clone(),
        shipping_method: order.shipping_method.clone(),
        tracked: order.tracked,
        tracking_code: order.tracking_code.clone(),
        size: order.items.iter().map(|i| i.quantity).sum(),
        created_at: paid_at.clone(),
        paid_at,
        sent_at: order_date(&order.sent_at)?,
        items_total_cents: order_amount(&order.items_total)?,
        shipping_cost_cents: order_amount(&order.shipping_cost)?,
        market_fee_cents: fee,
        total_cents: total,
        net_cents: net,
        currency: order.currency.clone(),
        raw: serde_json::to_string(order).expect("order row serializes"),
        ..OrderFields::default()
    };
    Ok((order.market_order_id.clone(), fields, lines))
}

type ValidStock = (Vec<StockRow>, Vec<Option<i64>>, Vec<String>, Vec<String>);

/// The stock rows that can be compared with ours, with their prices, and a warning for each one that cannot (an
/// unparsable price, a negative quantity): a bad row never costs the results of the run.
fn valid_stock(stock: &[StockRow]) -> ValidStock {
    let (mut rows, mut prices, mut skipped, mut unreadable) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for row in stock {
        let name = if row.name.is_empty() {
            row.market_listing_id.as_str()
        } else {
            row.name.as_str()
        };
        let price = if row.quantity.is_some_and(|q| q < 0) {
            Err("negative quantity".to_owned())
        } else {
            stock_price(row)
        };
        match price {
            Ok(price) => {
                rows.push(row.clone());
                prices.push(price);
            }
            Err(reason) => {
                skipped.push(format!("stock row {name} skipped ({reason})"));
                unreadable.push(row.market_listing_id.clone());
            }
        }
    }
    (rows, prices, skipped, unreadable)
}

/// Applies one run (a report): the results, the stock, the market ids learned, the connection state and the log.
/// Returns `{applied, conflicts, orders_new, unmatched}`. The results are always applied: a malformed stock row or
/// fee is skipped with a warning in the log; the rest happens in one transaction.
pub fn apply(conn: &Connection, report: &Report) -> Result<ReportResponse> {
    let market: Market = report.market.into();
    let label = market.label();
    let (stock, stock_prices, mut skipped, unreadable) = match report.stock.as_deref() {
        Some(stock) => {
            let (rows, prices, skipped, unreadable) = valid_stock(stock);
            (Some(rows), prices, skipped, unreadable)
        }
        None => (None, Vec::new(), Vec::new(), Vec::new()),
    };
    let mut fees = Vec::new();
    for fee in report.fees.iter().flatten() {
        match money::parse(&fee.market_fee) {
            Ok(cents) => fees.push((fee.market_order_id.clone(), cents)),
            Err(e) => skipped.push(format!(
                "fee of order {} skipped (invalid fee {:?}: {e})",
                fee.market_order_id, fee.market_fee
            )),
        }
    }
    let mut orders_to_save = Vec::new();
    for order in report.orders.iter().flatten() {
        match prepare_order(order) {
            Ok(prepared) => orders_to_save.push(prepared),
            Err(reason) => skipped.push(format!(
                "order {} skipped ({reason})",
                order.market_order_id
            )),
        }
    }
    let tx = conn.unchecked_transaction()?;
    let mut applied = 0;
    let mut failed: Vec<(String, String)> = Vec::new();
    let mut warned: Vec<(i64, String, String)> = Vec::new();
    for result in &report.results {
        // another market's listing, or a gone one: ignored
        let Some(listing) = load_listing(&tx, market, result.listing_id)? else {
            continue;
        };
        let name = || -> rusqlite::Result<String> {
            tx.query_row(
                "SELECT name FROM printing WHERE id = ?1",
                [&listing.printing_id],
                |r| r.get(0),
            )
        };
        if let Some(warning) = result.warning.as_deref().filter(|w| !w.is_empty()) {
            warned.push((result.listing_id, name()?, warning.to_owned()));
        }
        if !result.ok {
            let name = name()?;
            let reason = result
                .error
                .as_deref()
                .filter(|e| !e.is_empty())
                .unwrap_or("unknown error");
            failed.push((name, reason.to_owned()));
        }
        learn(
            &tx,
            &listing.printing_id,
            market,
            Reported {
                cm_product_id: result.cm_product_id,
                cm_expansion_name: result.cm_expansion_name.as_deref(),
                ct_blueprint_id: result.ct_blueprint_id,
            },
        )?;
        if apply_result(&tx, &listing, result)? {
            applied += 1;
        }
    }

    let mut orders_new = 0;
    for (market_order_id, fields, lines) in &orders_to_save {
        let (_, created) = orders::save_order(&tx, market, market_order_id, fields, lines)?;
        orders_new += i64::from(created);
    }
    orders::save_fees(&tx, market, &fees)?;

    let (conflicts, unmatched) = match &stock {
        Some(stock) => reconcile(&tx, market, stock, &stock_prices, &unreadable)?,
        None => (0, Vec::new()),
    };

    let error = report.error.as_deref().unwrap_or("").trim();
    let handle: Option<String> = report
        .handle
        .as_deref()
        .filter(|h| !h.is_empty())
        .map(|h| h.chars().take(120).collect());
    mark_synced(
        &tx,
        market,
        Some(error).filter(|e| !e.is_empty()),
        handle.as_deref(),
    )?;
    if report.orders.is_some() {
        tx.execute(
            "UPDATE market_connection SET orders_synced_at = ?2 WHERE market = ?1",
            params![market.code(), timestamp()],
        )?;
    }

    for note in &skipped {
        log(&tx, Level::Warn, &format!("{label}: {note}"))?;
    }
    for (listing_id, name, warning) in &warned {
        log(
            &tx,
            Level::Warn,
            &format!("{label}: {label} changed listing {listing_id} ({name}): {warning}"),
        )?;
    }
    for (name, reason) in &failed {
        log(
            &tx,
            Level::Warn,
            &format!("{label}: {name} not synced ({reason})"),
        )?;
    }
    if error.is_empty() {
        let level = if failed.is_empty() && conflicts == 0 {
            Level::Ok
        } else {
            Level::Warn
        };
        log(
            &tx,
            level,
            &format!(
                "{label}: sync, {applied} changes applied, {orders_new} new orders, {conflicts} conflicts, {} unmatched listings",
                unmatched.len()
            ),
        )?;
    } else {
        log(
            &tx,
            Level::Error,
            &format!("{label}: sync failed ({error})"),
        )?;
    }
    tx.commit()?;
    Ok(ReportResponse {
        applied,
        conflicts,
        orders_new,
        unmatched,
    })
}
