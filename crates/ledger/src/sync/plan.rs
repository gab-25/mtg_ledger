//! What the next sync of a market must push: the plan, and the counts the Sync page shows
//! (`extension.plan`, `plan_item`, `_unpriced`, `plan_games`, `pending_counts`, `status`).

use rusqlite::Connection;
use serde_json::{json, Value};

use super::links::plan_item;
use super::market_states;
use super::types::{Plan, PlanAction, PlanChange};
use crate::domain::Market;
use crate::money;
use crate::Result;

/// What the next sync must do with a listing on its market: create, update, delete or nothing.
pub fn action_of(
    status: &str,
    pending_delete: bool,
    quantity: i64,
    market_listing_id: &str,
) -> Option<PlanAction> {
    let on_market = !market_listing_id.is_empty();
    if pending_delete || status == "paused" {
        return on_market.then_some(PlanAction::Delete);
    }
    if status == "to_publish" || status == "error" {
        if quantity < 1 {
            return on_market.then_some(PlanAction::Delete);
        }
        return Some(if on_market {
            PlanAction::Update
        } else {
            PlanAction::Create
        });
    }
    None
}

/// Whether the plan leaves out a listing's action as it waits for a price (to create or update, none yet).
fn unpriced(action: PlanAction, price: Option<i64>) -> bool {
    matches!(action, PlanAction::Create | PlanAction::Update) && price.is_none()
}

/// A listing that may need a push: id, market, item id, status, pending delete, quantity, market listing id, price.
type Candidate = (i64, String, i64, String, bool, i64, String, Option<i64>);

/// The listings that may need a push (not published or sold, or removed ones), of `market` or of both.
fn candidates(conn: &Connection, market: Option<Market>) -> Result<Vec<Candidate>> {
    let mut stmt = conn.prepare(
        "SELECT id, market, item_id, status, pending_delete, quantity, market_listing_id, price_cents FROM listing \
         WHERE (?1 IS NULL OR market = ?1) AND NOT (status IN ('published','sold') AND pending_delete = 0) \
         ORDER BY id",
    )?;
    let rows = stmt
        .query_map([market.map(|m| m.code())], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Every listing to create, update or delete on `market`, and the games whose stock and orders the agent must
/// read there. A listing to create or update is left out of the changes while it waits for its price (none yet: its
/// market price not read, or no offer there; listed in `unpriced`).
pub fn plan(conn: &Connection, market: Market) -> Result<Plan> {
    let mut changes = Vec::new();
    let mut waiting = Vec::new();
    for (id, _, item_id, status, pending_delete, quantity, market_id, price) in
        candidates(conn, Some(market))?
    {
        let Some(action) = action_of(&status, pending_delete, quantity, &market_id) else {
            continue;
        };
        if unpriced(action, price) {
            waiting.push(id);
            continue;
        }
        let Some(item) = plan_item(conn, item_id)? else {
            continue;
        };
        changes.push(PlanChange {
            listing_id: id,
            action,
            market_listing_id: market_id,
            item,
            quantity,
            // a delete of a listing that never had a price carries none
            price: money::to_api(price).unwrap_or_default(),
            comment: String::new(),
        });
    }
    let has_listings: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM listing WHERE market = ?1)",
        [market.code()],
        |r| r.get(0),
    )?;
    Ok(Plan {
        market: market.into(),
        games: Some(if has_listings {
            vec!["mtg".to_owned()]
        } else {
            Vec::new()
        }),
        changes,
        unpriced: Some(waiting),
        // TODO(plan 4): the shipped Cardmarket orders still without a commission (there are no orders yet)
        fees_wanted: Some(Vec::new()),
    })
}

/// `({market: changes the next sync would push}, {market: listings to create or update left out as they wait for
/// a price})`.
pub fn pending_counts(conn: &Connection) -> Result<(Value, Value)> {
    let (mut pending, mut waiting) = (json!({}), json!({}));
    for m in Market::ALL {
        pending[m.code()] = json!(0);
        waiting[m.code()] = json!(0);
    }
    for (_, market, _, status, pending_delete, quantity, market_id, price) in
        candidates(conn, None)?
    {
        let Some(action) = action_of(&status, pending_delete, quantity, &market_id) else {
            continue;
        };
        let counts = if unpriced(action, price) {
            &mut waiting
        } else {
            &mut pending
        };
        counts[market.as_str()] = json!(counts[market.as_str()].as_i64().unwrap_or(0) + 1);
    }
    Ok((pending, waiting))
}

/// The old `/api/extension/status/`: the markets' state and the pending and unpriced counts of each.
pub fn status(conn: &Connection) -> Result<Value> {
    let (pending, unpriced) = pending_counts(conn)?;
    Ok(json!({"markets": market_states(conn)?, "pending": pending, "unpriced": unpriced}))
}
