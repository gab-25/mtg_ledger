//! A printing's market ids, and learning them from the markets' reports (`ledger/market_links.py`).
//!
//! The catalog's id (`printing.ct_blueprint_id`) wins; only where the catalog has none is the id
//! learned in `market_link` used; else there is none and the agent looks the product up. `market_link` only stores
//! learned ids: one stays when the catalog later gets its own.

use rusqlite::{params, Connection, OptionalExtension};

use super::types::PlanItem;
use super::{log, Level};
use crate::collection::timestamp;
use crate::domain::Market;
use crate::Result;

/// Where a printing's product id on a market comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Catalog,
    Learned,
}

/// `(id, source)` of a printing's product: the catalog's, else the learned one, else none.
pub fn resolve(catalog: Option<i64>, learned: Option<i64>) -> Option<(i64, Source)> {
    match (catalog, learned) {
        (Some(id), _) => Some((id, Source::Catalog)),
        (None, Some(id)) => Some((id, Source::Learned)),
        _ => None,
    }
}

/// The item as the agent finds it on a market: printing, set, its market ids (the catalog's, else the learned
/// ones, else None: the agent looks the product up) and the copy. None when there is no such item.
pub fn plan_item(conn: &Connection, item_id: i64) -> Result<Option<PlanItem>> {
    Ok(conn
        .query_row(
            "SELECT ci.id, p.id, p.name, e.code, e.name, p.number, p.variant, p.rarity, \
               p.kind, p.ct_blueprint_id, ml.ct_blueprint_id, ci.condition, ci.language, ci.foil \
             FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
             JOIN expansion e ON e.code = p.expansion_code \
             LEFT JOIN market_link ml ON ml.printing_id = p.id \
             WHERE ci.id = ?1",
            [item_id],
            |r| {
                Ok(PlanItem {
                    id: r.get(0)?,
                    printing_id: r.get(1)?,
                    name: r.get(2)?,
                    set_code: r.get(3)?,
                    set_name: r.get(4)?,
                    collector_number: r.get(5)?,
                    variant: r.get(6)?,
                    rarity: r.get(7)?,
                    kind: r.get(8)?,
                    ct_blueprint_id: resolve(r.get(9)?, r.get(10)?).map(|x| x.0),
                    condition: r.get(11)?,
                    language: r.get(12)?,
                    foil: r.get(13)?,
                })
            },
        )
        .optional()?)
}

/// What a run on a market reported for a printing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reported {
    pub ct_blueprint_id: Option<i64>,
}

fn warn(conn: &Connection, message: String) -> Result<()> {
    log(conn, Level::Warn, &message)
}

/// Sets the printing's learned blueprint when it holds none yet (the row is created when missing), with a
/// conditional UPDATE: returns whether it was stored.
fn set_once(conn: &Connection, printing_id: &str, value: i64, learned_at: &str) -> Result<bool> {
    conn.execute(
        "INSERT OR IGNORE INTO market_link(printing_id) VALUES (?1)",
        [printing_id],
    )?;
    Ok(conn.execute(
        "UPDATE market_link SET ct_blueprint_id = ?2, ct_learned_at = ?3 \
         WHERE printing_id = ?1 AND ct_blueprint_id IS NULL",
        params![printing_id, value, learned_at],
    )? > 0)
}

/// Stores the market id a run on `market` reported for a printing: a CardTrader run teaches `ct_blueprint_id`. An id
/// is learned only where the catalog has none for the printing (the catalog's wins: a different one is only warned
/// about) and none is learned yet: a different one is never overwritten (a warning in the log), nor is a
/// blueprint another printing holds (as learned; the catalog's ids may be shared) moved. Returns the names of the
/// fields stored.
pub fn learn(
    conn: &Connection,
    printing_id: &str,
    market: Market,
    reported: Reported,
) -> Result<Vec<&'static str>> {
    type Printing = (String, String, String, Option<i64>);
    let printing: Option<Printing> = conn
        .query_row(
            "SELECT name, expansion_code, number, ct_blueprint_id FROM printing WHERE id = ?1",
            [printing_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((name, set, number, ct_catalog)) = printing else {
        return Ok(Vec::new());
    };
    let label = format!(
        "{name} ({}{})",
        set.to_uppercase(),
        if number.is_empty() {
            String::new()
        } else {
            format!(" #{number}")
        }
    );
    let now = timestamp();
    let mut stored = Vec::new();
    // whether the catalog has an id (it wins: nothing is learned); a different reported one is warned about
    let catalog_differs = |conn: &Connection,
                           market_label: &str,
                           what: &str,
                           reported: i64,
                           catalog: Option<i64>|
     -> Result<bool> {
        let Some(catalog) = catalog else {
            return Ok(false);
        };
        if reported != catalog {
            warn(
                conn,
                format!(
                    "{market_label}: {what} {reported} reported for {label} differs from the catalog's {catalog}: kept the catalog's"
                ),
            )?;
        }
        Ok(true)
    };
    match market {
        Market::CardTrader => {
            if let Some(id) = reported.ct_blueprint_id.filter(|id| *id > 0) {
                if !catalog_differs(conn, "CardTrader", "blueprint", id, ct_catalog)? {
                    let held: Option<i64> = conn
                        .query_row(
                            "SELECT ct_blueprint_id FROM market_link WHERE printing_id = ?1",
                            [printing_id],
                            |r| r.get(0),
                        )
                        .optional()?
                        .flatten();
                    if held.is_none() {
                        let taken: bool = conn.query_row(
                            "SELECT EXISTS(SELECT 1 FROM market_link WHERE ct_blueprint_id = ?1 AND printing_id != ?2)",
                            params![id, printing_id],
                            |r| r.get(0),
                        )?;
                        if taken {
                            warn(
                                conn,
                                format!(
                                    "CardTrader: blueprint {id} reported for {label} is already learned for another printing: not learned"
                                ),
                            )?;
                            return Ok(stored);
                        }
                        if set_once(conn, printing_id, id, &now)? {
                            stored.push("ct_blueprint_id");
                        }
                    } else if let Some(held) = held.filter(|h| *h != id) {
                        warn(
                            conn,
                            format!(
                                "CardTrader: blueprint {id} reported for {label} differs from the learned {}: kept the learned one",
                                held
                            ),
                        )?;
                    }
                }
            }
        }
    }
    Ok(stored)
}
