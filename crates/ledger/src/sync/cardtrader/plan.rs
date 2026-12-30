//! Turning a CardLedger plan into CardTrader work, and checking the outcome: pure functions, no page access. Port of
//! `cardtrader/plan.ts`; see there for why a created product is recognised the way it is (tag, then a new product of
//! the same card, then an existing one the import grew).

use std::collections::{HashMap, HashSet};

use super::format::{ct_game, user_data_tag, CtStockRow, USER_DATA_PREFIX};
use crate::sync::matching::has_variant;
use crate::sync::types::{ChangeResult, PlanAction, PlanChange};
use crate::text::normalize_number;

pub fn no_certain_ct(reason: &str) -> String {
    format!("no certain CardTrader blueprint ({reason})")
}

pub const GAME_UNKNOWN: &str = "game not known on CardTrader (CT_GAMES in cardtrader/format.ts)";

/// The changes CardTrader can take.
#[derive(Debug, Default)]
pub struct CtWork {
    /// Creates, by CardTrader game id, in the order the games first appear (one import per game).
    pub creates: Vec<(i64, Vec<PlanChange>)>,
    pub updates: Vec<PlanChange>,
    pub deletes: Vec<PlanChange>,
    /// What fails (or is trivially done) right away.
    pub failed: Vec<ChangeResult>,
}

fn failed(listing_id: i64, error: &str) -> ChangeResult {
    ChangeResult {
        listing_id,
        ok: false,
        error: Some(error.to_owned()),
        ..Default::default()
    }
}

pub fn split_plan(changes: &[PlanChange]) -> CtWork {
    let mut out = CtWork::default();
    for change in changes {
        let item = &change.item;
        if change.action == PlanAction::Delete {
            if change.market_listing_id.is_empty() {
                // never published
                out.failed.push(ChangeResult {
                    listing_id: change.listing_id,
                    ok: true,
                    ..Default::default()
                });
            } else {
                out.deletes.push(change.clone());
            }
            continue;
        }
        if change.action == PlanAction::Update && !change.market_listing_id.is_empty() {
            out.updates.push(change.clone());
            continue;
        }
        let Some(game_id) = ct_game(&item.game) else {
            out.failed.push(failed(change.listing_id, GAME_UNKNOWN));
            continue;
        };
        if item.ct_blueprint_id.is_none_or(|b| b == 0) && has_variant(item) {
            out.failed
                .push(failed(change.listing_id, &no_certain_ct("variant")));
            continue;
        }
        match out.creates.iter_mut().find(|(g, _)| *g == game_id) {
            Some((_, list)) => list.push(change.clone()),
            None => out.creates.push((game_id, vec![change.clone()])),
        }
    }
    out
}

/// `Number(x)` of a decimal text: none is 0, unparseable is NaN.
fn number(s: Option<&str>) -> f64 {
    match s.map(str::trim) {
        None | Some("") => 0.0,
        Some(s) => s.parse().unwrap_or(f64::NAN),
    }
}

pub(crate) fn same_price(a: Option<&str>, b: Option<&str>) -> bool {
    (number(a) * 100.0).round() == (number(b) * 100.0).round()
}

fn lower(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Is this exported product the card of the change (identity, then the copy's attributes)?
pub fn same_card(row: &CtStockRow, change: &PlanChange) -> bool {
    let item = &change.item;
    let nonzero = |v: Option<i64>| v.filter(|v| *v != 0);
    let card = if let (Some(a), Some(b)) =
        (nonzero(item.ct_blueprint_id), nonzero(row.ct_blueprint_id))
    {
        a == b
    } else if let (Some(a), Some(b)) = (nonzero(item.cm_product_id), nonzero(row.cm_product_id)) {
        a == b
    } else if row.set_code != item.set_code.to_uppercase() {
        false
    } else if !item.collector_number.is_empty() && !row.collector_number.is_empty() {
        row.collector_number == normalize_number(&item.collector_number)
    } else {
        lower(&row.name) == lower(&item.name)
    };
    if !card {
        return false;
    }
    if row.language != item.language {
        return false;
    }
    item.kind == "sealed" || (row.condition == item.condition && row.foil == item.foil)
}

fn same_copy(a: &PlanChange, b: &PlanChange) -> bool {
    a.item.ct_blueprint_id == b.item.ct_blueprint_id
        && a.item.cm_product_id == b.item.cm_product_id
        && a.item.set_code == b.item.set_code
        && a.item.collector_number == b.item.collector_number
        && a.item.name == b.item.name
        && a.item.condition == b.item.condition
        && a.item.language == b.item.language
        && a.item.foil == b.item.foil
}

fn ids(rows: &[CtStockRow]) -> HashSet<&str> {
    rows.iter().map(|r| r.market_listing_id.as_str()).collect()
}

/// The new products (absent before) of the inventory that could be this create's.
fn candidates<'a>(
    change: &PlanChange,
    before: &[CtStockRow],
    inventory: &'a [CtStockRow],
) -> Vec<&'a CtStockRow> {
    let before_ids = ids(before);
    inventory
        .iter()
        .filter(|r| !before_ids.contains(r.market_listing_id.as_str()) && same_card(r, change))
        .collect()
}

/// Listing ids of the creates one inventory read cannot tell apart: another create of the run is the same copy (card,
/// condition, language, foil), or more than one new product fits it. Their products are read one by one (for the tag).
pub fn ambiguous_creates(
    creates: &[PlanChange],
    before: &[CtStockRow],
    inventory: &[CtStockRow],
) -> HashSet<i64> {
    creates
        .iter()
        .enumerate()
        .filter(|(i, c)| {
            creates
                .iter()
                .enumerate()
                .any(|(j, o)| j != *i && same_copy(o, c))
                || candidates(c, before, inventory).len() > 1
        })
        .map(|(_, c)| c.listing_id)
        .collect()
}

/// The products to read one by one after the work: the touched ones, and the new products of the ambiguous creates.
pub fn products_to_read(
    creates: &[PlanChange],
    touched: &[String],
    before: &[CtStockRow],
    inventory: &[CtStockRow],
) -> Vec<String> {
    let ambiguous = ambiguous_creates(creates, before, inventory);
    let mut out: Vec<String> = Vec::new();
    let fresh = creates
        .iter()
        .filter(|c| ambiguous.contains(&c.listing_id))
        .flat_map(|c| candidates(c, before, inventory))
        .map(|r| r.market_listing_id.clone());
    for id in touched.iter().cloned().chain(fresh) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn shows(row: &CtStockRow) -> String {
    format!(
        "CardTrader shows {} at {} after the edit",
        row.quantity.map_or("null".to_owned(), |q| q.to_string()),
        row.price.as_deref().unwrap_or("null")
    )
}

/// Results of the changes, comparing the inventory before and after the work. `notes`: per listing id, a message to
/// add to its failure (e.g. what CardTrader answered to its action).
pub fn reconcile(
    changes: &[PlanChange],
    before: &[CtStockRow],
    after: &[CtStockRow],
    notes: &HashMap<i64, String>,
) -> Vec<ChangeResult> {
    let before_ids = ids(before);
    let after_by_id: HashMap<&str, &CtStockRow> = after
        .iter()
        .map(|r| (r.market_listing_id.as_str(), r))
        .collect();
    let before_by_id: HashMap<&str, &CtStockRow> = before
        .iter()
        .map(|r| (r.market_listing_id.as_str(), r))
        .collect();
    let mut claimed: HashSet<String> = HashSet::new();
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
    let success = |change: &PlanChange, row: &CtStockRow| {
        let mut result = ChangeResult {
            listing_id: change.listing_id,
            ok: true,
            market_listing_id: Some(row.market_listing_id.clone()),
            ..Default::default()
        };
        // Learned only where CardLedger had none: an id that came in the plan (the catalog's) is never reported back.
        if let (Some(b), None | Some(0)) = (
            row.ct_blueprint_id.filter(|b| *b != 0),
            change.item.ct_blueprint_id,
        ) {
            result.ct_blueprint_id = Some(b);
        }
        result
    };
    let matches_plan = |row: &CtStockRow, change: &PlanChange| {
        row.quantity == Some(change.quantity)
            && same_price(row.price.as_deref(), Some(&change.price))
    };

    let mut results: Vec<ChangeResult> = Vec::new();
    // Updates first: they claim the products they still own before creates look for new ones.
    let mut ordered: Vec<&PlanChange> = changes.iter().collect();
    ordered.sort_by_key(|c| c.action == PlanAction::Create);
    for change in ordered {
        if change.action == PlanAction::Delete
            || (change.action == PlanAction::Update && change.quantity <= 0)
        {
            results.push(
                if after_by_id.contains_key(change.market_listing_id.as_str()) {
                    failure(change, "still on CardTrader after the removal")
                } else {
                    ChangeResult {
                        listing_id: change.listing_id,
                        ok: true,
                        market_listing_id: Some(change.market_listing_id.clone()),
                        ..Default::default()
                    }
                },
            );
            continue;
        }
        if change.action == PlanAction::Update && !change.market_listing_id.is_empty() {
            if let Some(row) = after_by_id.get(change.market_listing_id.as_str()) {
                claimed.insert(row.market_listing_id.clone());
                results.push(if matches_plan(row, change) {
                    success(change, row)
                } else {
                    failure(change, &shows(row))
                });
                continue;
            }
        }
        // a new product: by tag, else untagged of the same card, else any of the same card
        let unclaimed: Vec<&CtStockRow> = after
            .iter()
            .filter(|r| !claimed.contains(&r.market_listing_id))
            .collect();
        let tag = user_data_tag(change.listing_id);
        let is_new = |r: &&CtStockRow| !before_ids.contains(r.market_listing_id.as_str());
        let row = unclaimed
            .iter()
            .find(|r| r.tag == tag)
            .or_else(|| {
                unclaimed.iter().find(|r| {
                    is_new(r) && !r.tag.starts_with(USER_DATA_PREFIX) && same_card(r, change)
                })
            })
            .or_else(|| unclaimed.iter().find(|r| is_new(r) && same_card(r, change)))
            .copied();
        // An existing product the import added this create's copies to (CardTrader merges an identical row into it).
        let merged = if row.is_none() && change.action == PlanAction::Create {
            after.iter().find(|r| {
                let was = before_by_id.get(r.market_listing_id.as_str());
                !claimed.contains(&r.market_listing_id)
                    && was.is_some_and(|w| {
                        same_card(r, change)
                            && same_price(r.price.as_deref(), Some(&change.price))
                            && r.quantity.is_some()
                            && r.quantity == Some(w.quantity.unwrap_or(0) + change.quantity)
                    })
            })
        } else {
            None
        };
        if let Some(m) = merged {
            claimed.insert(m.market_listing_id.clone());
            results.push(success(change, m));
        } else if let Some(r) = row {
            if matches_plan(r, change) {
                claimed.insert(r.market_listing_id.clone());
                results.push(success(change, r));
            } else {
                results.push(failure(change, &shows(r)));
            }
        } else {
            results.push(failure(
                change,
                if change.action == PlanAction::Create {
                    "not found on CardTrader after the import"
                } else {
                    "product not on CardTrader anymore"
                },
            ));
        }
    }
    let order: HashMap<i64, usize> = changes
        .iter()
        .enumerate()
        .map(|(i, c)| (c.listing_id, i))
        .collect();
    results.sort_by_key(|r| order.get(&r.listing_id).copied().unwrap_or(0));
    results
}
