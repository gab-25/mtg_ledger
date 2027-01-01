//! The copies an order sells: taken out of the collection once (`services._decrements_stock`, `_apply_stock`).

use rusqlite::{params, Connection, OptionalExtension};

use crate::collection::timestamp;
use crate::Result;

/// CardTrader's rule: CT Zero orders count while `hub_pending` (later merged/`closed`); the weekly merged CT Zero
/// order and regular orders follow the normal paid flow.
pub fn decrements_stock(state: &str, via_cardtrader_zero: bool) -> bool {
    if via_cardtrader_zero {
        matches!(state, "hub_pending" | "closed")
    } else {
        matches!(state, "paid" | "sent" | "arrived" | "done")
    }
}

/// Takes the sold copies out of the listings and items of the order's lines (never below 0; a line whose listing is
/// gone touches nothing), marks a listing left with no copies sold, and flags the
/// order as applied: it is done once per order.
pub fn apply_stock(conn: &Connection, order_id: i64) -> Result<()> {
    let paid_at: Option<String> = conn.query_row(
        "SELECT paid_at FROM \"order\" WHERE id = ?1",
        [order_id],
        |r| r.get(0),
    )?;
    let mut stmt =
        conn.prepare("SELECT listing_id, quantity FROM order_item WHERE order_id = ?1 AND listing_id IS NOT NULL ORDER BY id")?;
    let lines = stmt
        .query_map([order_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let now = timestamp();
    for (listing_id, sold) in lines {
        // read per line: two lines of the same listing both count
        let row: Option<(i64, i64)> = conn
            .query_row(
                "SELECT item_id, quantity FROM listing WHERE id = ?1",
                [listing_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((item_id, listing_quantity)) = row else {
            continue;
        };
        let left = (listing_quantity - sold).max(0);
        if left == 0 {
            conn.execute(
                "UPDATE listing SET quantity = 0, status = 'sold', sold_at = ?2, updated_at = ?3 WHERE id = ?1",
                params![listing_id, paid_at.as_deref().unwrap_or(&now), now],
            )?;
        } else {
            conn.execute(
                "UPDATE listing SET quantity = ?2, updated_at = ?3 WHERE id = ?1",
                params![listing_id, left, now],
            )?;
        }
        conn.execute(
            "UPDATE collection_item SET quantity = MAX(quantity - ?2, 0), updated_at = ?3 WHERE id = ?1",
            params![item_id, sold, now],
        )?;
    }
    conn.execute(
        "UPDATE \"order\" SET stock_applied = 1 WHERE id = ?1",
        [order_id],
    )?;
    Ok(())
}
