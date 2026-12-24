//! Turning a CardLedger plan into Cardmarket work, and checking the outcome: pure functions, no page access. Port of
//! `cardmarket/plan.ts`.
//!
//! Every change is done with its own page action, then verified against the stock read again from "My Offers": a
//! create is done when a NEW article (absent before) of the same product, condition, language and foil appears; an
//! update when the article shows the planned amount and price (or, should Cardmarket replace the article on edit, when a
//! new matching one appears); a delete when the article is gone.

use std::collections::{HashMap, HashSet};

use super::format::{game_path, BulkRow, BULK_MAX_AMOUNT, BULK_MAX_ROWS};
use super::lookup::cm_refusal;
use crate::sync::cardtrader::plan::same_price as same_price_opt;
use crate::sync::types::{ChangeResult, PlanAction, PlanChange, StockRow};

/// The failure of a change whose Cardmarket product could not be found for certain (not listed).
pub fn no_certain_cm(reason: &str) -> String {
    format!("no certain Cardmarket product ({reason})")
}

/// A create left out of this sync's bulk listing: one Cardmarket article can't back two listings.
pub const HELD_IDENTICAL: &str =
    "identical to another listing of this sync: listed by a later sync";
pub const MERGED: &str = "merged into an existing Cardmarket article";

#[derive(Clone, Debug, PartialEq)]
pub struct GameWork {
    pub game: String,
    pub changes: Vec<PlanChange>,
}

fn failed(listing_id: i64, error: &str) -> ChangeResult {
    ChangeResult {
        listing_id,
        ok: false,
        error: Some(error.to_owned()),
        ..Default::default()
    }
}

fn has_product(change: &PlanChange) -> bool {
    change.item.cm_product_id.is_some_and(|p| p != 0)
}

/// Changes grouped by game; the ones Cardmarket can't take fail right away. A change without a Cardmarket product id
/// stays when its item has a name and a set code (the adapter finds the product of a create, or takes an update's from
/// its stock row), except a create of a variant, never matched automatically.
pub fn split_plan(changes: &[PlanChange]) -> (Vec<GameWork>, Vec<ChangeResult>) {
    let mut work: Vec<GameWork> = Vec::new();
    let mut out_failed: Vec<ChangeResult> = Vec::new();
    for change in changes {
        if let Err(e) = game_path(&change.item.game) {
            out_failed.push(failed(change.listing_id, &e.to_string()));
            continue;
        }
        if change.action != PlanAction::Delete && !has_product(change) {
            if change.item.name.is_empty() || change.item.set_code.is_empty() {
                out_failed.push(failed(
                    change.listing_id,
                    "no Cardmarket product for this item",
                ));
                continue;
            }
            let refusal = if change.action == PlanAction::Create {
                cm_refusal(&change.item)
            } else {
                None
            };
            if let Some(refusal) = refusal {
                out_failed.push(failed(change.listing_id, &no_certain_cm(refusal)));
                continue;
            }
        }
        if change.action == PlanAction::Delete && change.market_listing_id.is_empty() {
            // never published: nothing to remove
            out_failed.push(ChangeResult {
                listing_id: change.listing_id,
                ok: true,
                ..Default::default()
            });
            continue;
        }
        match work.iter_mut().find(|w| w.game == change.item.game) {
            Some(w) => w.changes.push(change.clone()),
            None => work.push(GameWork {
                game: change.item.game.clone(),
                changes: vec![change.clone()],
            }),
        }
    }
    (work, out_failed)
}

fn same_price(a: &str, b: &str) -> bool {
    same_price_opt(Some(a), Some(b))
}

pub(crate) fn same_price_of(row: &StockRow, price: &str) -> bool {
    same_price_opt(row.price.as_deref(), Some(price))
}

fn matches(row: &StockRow, change: &PlanChange) -> bool {
    let item = &change.item;
    row.cm_product_id == item.cm_product_id
        && row.condition == item.condition
        && row.language == item.language
        && row.foil == item.foil
}

fn same_article(a: &PlanChange, b: &PlanChange) -> bool {
    a.item.cm_product_id == b.item.cm_product_id
        && a.item.condition == b.item.condition
        && a.item.language == b.item.language
        && a.item.foil == b.item.foil
        && a.comment == b.comment
        && same_price(&a.price, &b.price)
}

/// The creates of one game (each with its Cardmarket product) cut in bulk listing batches of at most `BULK_MAX_ROWS`, in
/// plan order; a create identical to an earlier one of the run is held for a later sync.
pub fn plan_batches(creates: &[PlanChange]) -> (Vec<Vec<PlanChange>>, Vec<ChangeResult>) {
    let mut kept: Vec<PlanChange> = Vec::new();
    let mut held: Vec<ChangeResult> = Vec::new();
    for c in creates {
        if kept.iter().any(|k| same_article(k, c)) {
            held.push(failed(c.listing_id, HELD_IDENTICAL));
        } else {
            kept.push(c.clone());
        }
    }
    let batches = kept.chunks(BULK_MAX_ROWS).map(<[_]>::to_vec).collect();
    (batches, held)
}

/// The bulk listing row of a create: at most `BULK_MAX_AMOUNT` copies (the adapter adds the rest afterwards).
pub fn bulk_row_of(change: &PlanChange) -> BulkRow {
    BulkRow {
        product_id: change.item.cm_product_id.unwrap_or(0),
        quantity: change.quantity.min(BULK_MAX_AMOUNT),
        price: change.price.clone(),
        language: change.item.language.clone(),
        condition: change.item.condition.clone(),
        foil: change.item.foil,
        comment: change.comment.clone(),
    }
}

/// Listing id -> article id: each create of a batch takes the first unclaimed article of the answer that is its row.
pub fn assign_answer(batch: &[PlanChange], answer_rows: &[StockRow]) -> HashMap<i64, String> {
    let mut out = HashMap::new();
    let mut claimed: HashSet<&str> = HashSet::new();
    for change in batch {
        let row = answer_rows.iter().find(|r| {
            !claimed.contains(r.market_listing_id.as_str())
                && matches(r, change)
                && r.quantity == Some(change.quantity.min(BULK_MAX_AMOUNT))
                && same_price_of(r, &change.price)
        });
        if let Some(row) = row {
            claimed.insert(&row.market_listing_id);
            out.insert(change.listing_id, row.market_listing_id.clone());
        }
    }
    out
}

fn shows(row: &StockRow) -> String {
    format!(
        "Cardmarket shows {} at {} after the edit",
        row.quantity.map_or("null".to_owned(), |q| q.to_string()),
        row.price.as_deref().unwrap_or("null")
    )
}

/// Results of the changes of one game, comparing the stock before and after the work. `notes`: per listing id, a message
/// to add to its failure (e.g. what Cardmarket answered to its action). `assigned`: the articles the bulk answers
/// named, per create.
pub fn reconcile(
    changes: &[PlanChange],
    before: &[StockRow],
    after: &[StockRow],
    notes: &HashMap<i64, String>,
    assigned: &HashMap<i64, String>,
) -> Vec<ChangeResult> {
    let before_ids: HashSet<&str> = before
        .iter()
        .map(|r| r.market_listing_id.as_str())
        .collect();
    // The last row of an id wins, as the extension's Map does.
    let after_by_id: HashMap<&str, &StockRow> = after
        .iter()
        .map(|r| (r.market_listing_id.as_str(), r))
        .collect();
    // answered articles go only to the create they were answered for
    let mut claimed: HashSet<String> = assigned.values().cloned().collect();
    let fresh = |change: &PlanChange, claimed: &HashSet<String>| -> Option<StockRow> {
        let rows: Vec<&StockRow> = after
            .iter()
            .filter(|r| {
                !before_ids.contains(r.market_listing_id.as_str())
                    && !claimed.contains(&r.market_listing_id)
                    && matches(r, change)
            })
            .collect();
        // a row with the planned quantity and price first: two creates of one card at different prices get their own
        rows.iter()
            .find(|r| r.quantity == Some(change.quantity) && same_price_of(r, &change.price))
            .or_else(|| rows.first())
            .map(|r| (*r).clone())
    };
    let failure = |change: &PlanChange, error: &str| ChangeResult {
        listing_id: change.listing_id,
        ok: false,
        market_listing_id: Some(change.market_listing_id.clone()).filter(|m| !m.is_empty()),
        error: Some(
            match notes.get(&change.listing_id).filter(|n| !n.is_empty()) {
                Some(note) => format!("{error} ({note})"),
                None => error.to_owned(),
            },
        ),
        ..Default::default()
    };
    let done = |change: &PlanChange, article_id: &str| ChangeResult {
        listing_id: change.listing_id,
        ok: true,
        market_listing_id: Some(article_id.to_owned()),
        ..Default::default()
    };

    let mut results: Vec<ChangeResult> = Vec::new();
    // Updates first: they claim the articles they still own before creates look for new ones.
    let mut ordered: Vec<&PlanChange> = changes.iter().collect();
    ordered.sort_by_key(|c| c.action == PlanAction::Create);
    for change in ordered {
        if change.action == PlanAction::Delete {
            results.push(
                if after_by_id.contains_key(change.market_listing_id.as_str()) {
                    failure(change, "still on Cardmarket after the removal")
                } else {
                    done(change, &change.market_listing_id)
                },
            );
            continue;
        }
        if change.action == PlanAction::Update {
            if let Some(row) = after_by_id.get(change.market_listing_id.as_str()) {
                claimed.insert(row.market_listing_id.clone());
                results.push(
                    if row.quantity == Some(change.quantity) && same_price_of(row, &change.price) {
                        done(change, &row.market_listing_id)
                    } else {
                        failure(change, &shows(row))
                    },
                );
                continue;
            }
        }
        let article_id = if change.action == PlanAction::Create {
            assigned.get(&change.listing_id)
        } else {
            None
        };
        if article_id.is_some_and(|id| before_ids.contains(id.as_str())) {
            results.push(failure(change, MERGED));
            continue;
        }
        if let Some(answered) = article_id.and_then(|id| after_by_id.get(id.as_str())) {
            claimed.insert(answered.market_listing_id.clone());
            results.push(
                if answered.quantity == Some(change.quantity)
                    && same_price_of(answered, &change.price)
                {
                    done(change, &answered.market_listing_id)
                } else {
                    failure(change, &shows(answered))
                },
            );
            continue;
        }
        match fresh(change, &claimed) {
            Some(row)
                if row.quantity == Some(change.quantity) && same_price_of(&row, &change.price) =>
            {
                claimed.insert(row.market_listing_id.clone());
                results.push(done(change, &row.market_listing_id));
            }
            _ => results.push(failure(
                change,
                if change.action == PlanAction::Create {
                    "not found on Cardmarket after listing it"
                } else {
                    "article not on Cardmarket anymore"
                },
            )),
        }
    }
    // Back in plan order.
    let order: HashMap<i64, usize> = changes
        .iter()
        .enumerate()
        .map(|(i, c)| (c.listing_id, i))
        .collect();
    results.sort_by_key(|r| order.get(&r.listing_id).copied().unwrap_or(0));
    results
}
