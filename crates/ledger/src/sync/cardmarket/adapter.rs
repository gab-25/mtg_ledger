//! Cardmarket adapter: drives the agent running in the user's Cardmarket window. One sync, per game: read the stock
//! ("My Offers"), find the products of new listings (the expansion's bulk listing pages, else a search), apply updates
//! and removals one by one (direct edit, +/- quantity), list the creates with bulk listing posts of at most 100
//! articles, read the stock again and verify every change against it (`plan`), then read the Paid and Sent sales and
//! each of their orders. All requests are sequential and paced by the agent.
//!
//! Port of `markets/cardmarket/adapter.ts`.

use std::collections::{HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use super::format::{
    bulk_fields, cm_game, CmBulkRow, CmExpansionOption, CmSearch, BULK_MAX_AMOUNT,
};
use super::lookup::{
    expansion_id_for, pick_cm_bulk_product, pick_cm_product, sibling_expansion_ids,
};
use super::plan::{
    assign_answer, bulk_row_of, no_certain_cm, plan_batches, reconcile, same_price_of, split_plan,
};
use super::NOT_LOGGED_IN;
use crate::sync::matching::{
    lookup_count, norm_name, with_candidates, with_learned, Certain, Learned,
};
use crate::sync::session::{is_challenged_error, AgentCall};
use crate::sync::types::{
    Candidate, ChangeResult, FeeRow, MarketRunOutput, OrderRow, Plan, PlanAction, PlanChange,
    PlanItem, StockRow,
};
use crate::{Error, Result};

/// The bulk listing pages of an expansion (and of its siblings) are read to find unknown products only when at least
/// this many creates of one set need finding (a box): fewer go through the name search, which reads 1-3 pages each.
/// Reading ~30 pages for 3 cards got the session challenged by Cloudflare (2026-12-04).
pub const BULK_LOOKUP_MIN: usize = 10;

/// Sends a request and reads the answer as `T`.
pub(crate) async fn ask<T: DeserializeOwned>(agent: &mut dyn AgentCall, req: Value) -> Result<T> {
    let value = agent.call(req).await?;
    serde_json::from_value(value)
        .map_err(|e| Error::Source(format!("unexpected answer of the Cardmarket agent: {e}")))
}

/// A failed lookup read falls back to the search; Cloudflare's check stops the run.
async fn ask_or_none<T: DeserializeOwned>(
    agent: &mut dyn AgentCall,
    req: Value,
) -> Result<Option<T>> {
    match ask(agent, req).await {
        Ok(v) => Ok(Some(v)),
        Err(e) if is_challenged_error(&e) => Err(e),
        Err(_) => Ok(None),
    }
}

/// What a bulk listing post answered: refusals are answers (`ok` false), not errors.
#[derive(Clone, Debug, Deserialize)]
struct BulkListAnswer {
    ok: bool,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    rows: Vec<StockRow>,
}

/// Per run, per `{game}\n{norm_name(name)}`: the product search of that name, or why it failed.
pub type SearchCache = HashMap<String, std::result::Result<CmSearch, String>>;

/// Per run: each game's expansions (bulk listing select) and each expansion's products (`{game}\n{id}`); `None`:
/// unreadable.
#[derive(Default)]
pub struct BulkCache {
    pub expansions: HashMap<String, Option<Vec<CmExpansionOption>>>,
    pub products: HashMap<String, Option<Vec<CmBulkRow>>>,
}

/// The caches of one run, shared by the creates and the prices phase.
#[derive(Default)]
pub struct CmCaches {
    pub search: SearchCache,
    pub bulk: BulkCache,
}

/// The product of an item from its expansion's bulk listing, when certain; `None` to fall back to the search.
async fn bulk_lookup(
    agent: &mut dyn AgentCall,
    game: &str,
    item: &PlanItem,
    cache: &mut BulkCache,
) -> Result<Option<(CmBulkRow, String)>> {
    if !cache.expansions.contains_key(game) {
        let read = ask_or_none(agent, json!({"cmd": "bulkExpansions", "game": game})).await?;
        cache.expansions.insert(game.to_owned(), read);
    }
    let Some(options) = cache.expansions.get(game).cloned().flatten() else {
        return Ok(None);
    };
    let Some(id) = expansion_id_for(item, &options) else {
        return Ok(None);
    };
    let key = format!("{game}\n{id}");
    if !cache.products.contains_key(&key) {
        let read = ask_or_none(
            agent,
            json!({"cmd": "readBulkExpansion", "game": game, "idExpansion": id}),
        )
        .await?;
        cache.products.insert(key.clone(), read);
    }
    let expansion = options
        .iter()
        .find(|o| o.id == id)
        .map(|o| o.name.clone())
        .unwrap_or_default();
    let Some(rows) = cache.products.get(&key).cloned().flatten() else {
        return Ok(None);
    };
    // The expansion's siblings ("<name>: Extras", promos): a card also there may be its special printing.
    let mut siblings: Vec<CmBulkRow> = Vec::new();
    for sibling in sibling_expansion_ids(&expansion, &options) {
        let s_key = format!("{game}\n{sibling}");
        if !cache.products.contains_key(&s_key) {
            let read = ask_or_none(
                agent,
                json!({"cmd": "readBulkExpansion", "game": game, "idExpansion": sibling}),
            )
            .await?;
            cache.products.insert(s_key.clone(), read);
        }
        let Some(s_rows) = cache.products.get(&s_key).cloned().flatten() else {
            return Ok(None);
        };
        siblings.extend(s_rows);
    }
    Ok(pick_cm_bulk_product(item, &rows, &siblings).map(|row| (row, expansion)))
}

/// What `resolve_products` found for one item: its product (and what to report as learned), or why there is none.
#[derive(Clone, Debug, PartialEq)]
pub enum CmProductLookup {
    Found {
        product_id: i64,
        learned: Option<Learned>,
    },
    Failed {
        error: String,
        candidates: Option<Vec<Candidate>>,
    },
}

/// The Cardmarket product of each item of one game, keyed by `PlanItem.id`, shared by the creates and the prices phase.
/// An item carrying one keeps it (nothing learned). The others: from the expansion's bulk listing pages when at least
/// `BULK_LOOKUP_MIN` items of one set need finding (never sealed products), else (or when the bulk pages can't tell)
/// the product found for certain in the search of the name (one search per name per cache); no certain match is an
/// error. Cloudflare's check is returned as an error (it stops the run).
pub async fn resolve_products(
    agent: &mut dyn AgentCall,
    game: &str,
    items: &[PlanItem],
    caches: &mut CmCaches,
) -> Result<HashMap<i64, CmProductLookup>> {
    let has_product = |i: &PlanItem| i.cm_product_id.is_some_and(|p| p != 0);
    let mut out = HashMap::new();
    // Items to find, per set: the bulk lookup only pays for its page reads with many cards of one set.
    let mut to_find: HashMap<&str, usize> = HashMap::new();
    for item in items {
        if !has_product(item) && item.kind != "sealed" {
            *to_find.entry(item.set_code.as_str()).or_default() += 1;
        }
    }
    let learned_of = |item: &PlanItem, product_id: i64, expansion: &str| Learned {
        cm_product_id: Some(product_id),
        cm_expansion_name: item
            .cm_expansion_name
            .is_none()
            .then(|| expansion.chars().take(200).collect()),
        ..Default::default()
    };
    for item in items {
        if let (true, Some(product_id)) = (has_product(item), item.cm_product_id) {
            out.insert(
                item.id,
                CmProductLookup::Found {
                    product_id,
                    learned: None,
                },
            );
            continue;
        }
        let from_bulk = if item.kind == "sealed"
            || to_find.get(item.set_code.as_str()).copied().unwrap_or(0) < BULK_LOOKUP_MIN
        {
            None
        } else {
            bulk_lookup(agent, game, item, &mut caches.bulk).await?
        };
        if let Some((row, expansion)) = from_bulk {
            out.insert(
                item.id,
                CmProductLookup::Found {
                    product_id: row.product_id,
                    learned: Some(learned_of(item, row.product_id, &expansion)),
                },
            );
            continue;
        }
        let key = format!("{game}\n{}", norm_name(&item.name));
        if !caches.search.contains_key(&key) {
            let entry = match ask::<CmSearch>(
                agent,
                json!({"cmd": "searchProducts", "game": game, "name": item.name}),
            )
            .await
            {
                Ok(search) => Ok(search),
                Err(e) if is_challenged_error(&e) => return Err(e),
                Err(e) => Err(e.to_string()),
            };
            caches.search.insert(key.clone(), entry);
        }
        let search = match &caches.search[&key] {
            Err(error) => {
                out.insert(
                    item.id,
                    CmProductLookup::Failed {
                        error: format!("Cardmarket search failed ({error})"),
                        candidates: None,
                    },
                );
                continue;
            }
            Ok(search) => search,
        };
        out.insert(
            item.id,
            match pick_cm_product(item, search) {
                Certain::Found { row, .. } => CmProductLookup::Found {
                    product_id: row.product_id,
                    learned: Some(learned_of(item, row.product_id, &row.expansion)),
                },
                Certain::Failed { reason, candidates } => CmProductLookup::Failed {
                    error: no_certain_cm(&reason),
                    candidates: with_candidates(&candidates),
                },
            },
        );
    }
    Ok(out)
}

struct Resolved {
    resolved: Vec<PlanChange>,
    failed: Vec<ChangeResult>,
    learned: HashMap<i64, Learned>,
}

/// Gives every change of one game a Cardmarket product id. A create without one gets it from `resolve_products`;
/// without a certain match it fails and is not listed. An update without one takes its stock row's (the stock row
/// teaches CardLedger: nothing is learned).
async fn resolve_creates(
    agent: &mut dyn AgentCall,
    game: &str,
    changes: &[PlanChange],
    before: &[StockRow],
    caches: &mut CmCaches,
) -> Result<Resolved> {
    let mut out = Resolved {
        resolved: Vec::new(),
        failed: Vec::new(),
        learned: HashMap::new(),
    };
    let creates: Vec<PlanItem> = changes
        .iter()
        .filter(|c| c.action == PlanAction::Create)
        .map(|c| c.item.clone())
        .collect();
    let found = resolve_products(agent, game, &creates, caches).await?;
    for change in changes {
        let item = &change.item;
        if change.action == PlanAction::Delete || item.cm_product_id.is_some_and(|p| p != 0) {
            out.resolved.push(change.clone());
            continue;
        }
        if change.action == PlanAction::Update {
            let current = before
                .iter()
                .find(|r| r.market_listing_id == change.market_listing_id);
            out.resolved.push(match current {
                Some(current) => {
                    let mut c = change.clone();
                    c.item.cm_product_id = current.cm_product_id;
                    c
                }
                None => change.clone(),
            });
            continue;
        }
        match found.get(&item.id) {
            Some(CmProductLookup::Failed { error, candidates }) => {
                out.failed.push(ChangeResult {
                    listing_id: change.listing_id,
                    ok: false,
                    error: Some(error.clone()),
                    candidates: with_candidates(candidates),
                    ..Default::default()
                });
            }
            Some(CmProductLookup::Found {
                product_id,
                learned,
            }) => {
                let mut c = change.clone();
                c.item.cm_product_id = Some(*product_id);
                out.resolved.push(c);
                if let Some(learned) = learned {
                    out.learned.insert(change.listing_id, learned.clone());
                }
            }
            None => {}
        }
    }
    Ok(out)
}

fn fields(change: &PlanChange) -> Value {
    json!({
        "price": change.price, "language": change.item.language, "condition": change.item.condition,
        "foil": change.item.foil, "comment": change.comment,
    })
}

fn with_fields(mut req: Value, change: &PlanChange) -> Value {
    if let (Some(base), Some(extra)) = (req.as_object_mut(), fields(change).as_object()) {
        base.extend(extra.clone());
    }
    req
}

/// One plan change, done with its page action (checked afterwards by `reconcile`).
async fn apply_change(
    agent: &mut dyn AgentCall,
    game: &str,
    change: &PlanChange,
    before: &[StockRow],
) -> Result<()> {
    if change.action == PlanAction::Create {
        let req = json!({
            "cmd": "listArticle", "game": game, "productId": change.item.cm_product_id,
            "quantity": change.quantity,
        });
        agent.call(with_fields(req, change)).await?;
        return Ok(());
    }
    let current = before
        .iter()
        .find(|r| r.market_listing_id == change.market_listing_id);
    if change.action == PlanAction::Delete || change.quantity <= 0 {
        if let Some(current) = current {
            agent
                .call(json!({
                    "cmd": "changeAmount", "game": game, "articleId": current.market_listing_id,
                    "delta": -current.quantity.unwrap_or(0),
                }))
                .await?;
        }
        return Ok(());
    }
    let Some(current) = current else {
        return Err(Error::Source("article not in the Cardmarket offers".into()));
    };
    let req = json!({
        "cmd": "editArticle", "game": game, "articleId": current.market_listing_id,
        "copies": current.quantity,
    });
    agent.call(with_fields(req, change)).await?;
    let delta = change.quantity - current.quantity.unwrap_or(0);
    if delta != 0 {
        agent
            .call(json!({
                "cmd": "changeAmount", "game": game, "articleId": current.market_listing_id,
                "delta": delta,
            }))
            .await?;
    }
    Ok(())
}

/// Add the copies over `BULK_MAX_AMOUNT` of each big create to its new article in `after` (the answered one, else a new
/// article of the same product, condition, language, foil and price with `BULK_MAX_AMOUNT` copies); remove the article
/// when the "+" fails. Returns whether anything was done (the stock must then be read again).
async fn top_up(
    agent: &mut dyn AgentCall,
    game: &str,
    creates: &[&PlanChange],
    before: &[StockRow],
    after: &[StockRow],
    assigned: &HashMap<i64, String>,
    notes: &mut HashMap<i64, String>,
) -> Result<bool> {
    let before_ids: HashSet<&str> = before
        .iter()
        .map(|r| r.market_listing_id.as_str())
        .collect();
    let mut taken: HashSet<String> = assigned.values().cloned().collect();
    let mut done = false;
    for c in creates.iter().filter(|x| x.quantity > BULK_MAX_AMOUNT) {
        let row = match assigned.get(&c.listing_id) {
            Some(id) => after
                .iter()
                .find(|r| &r.market_listing_id == id && !before_ids.contains(id.as_str())),
            None => after.iter().find(|r| {
                !before_ids.contains(r.market_listing_id.as_str())
                    && !taken.contains(&r.market_listing_id)
                    && r.cm_product_id == c.item.cm_product_id
                    && r.condition == c.item.condition
                    && r.language == c.item.language
                    && r.foil == c.item.foil
                    && r.quantity == Some(BULK_MAX_AMOUNT)
                    && same_price_of(r, &c.price)
            }),
        };
        let Some(row) = row else { continue };
        if row.quantity.is_some_and(|q| q >= c.quantity) {
            continue;
        }
        taken.insert(row.market_listing_id.clone());
        done = true;
        let quantity = row.quantity.unwrap_or(0);
        let added = agent
            .call(json!({
                "cmd": "changeAmount", "game": game, "articleId": row.market_listing_id,
                "delta": c.quantity - quantity,
            }))
            .await;
        if let Err(e) = added {
            if is_challenged_error(&e) {
                return Err(e);
            }
            notes.insert(c.listing_id, e.to_string());
            let removed = agent
                .call(json!({
                    "cmd": "changeAmount", "game": game, "articleId": row.market_listing_id,
                    "delta": -quantity,
                }))
                .await;
            if let Err(e) = removed {
                if is_challenged_error(&e) {
                    return Err(e);
                }
            }
        }
    }
    Ok(done)
}

/// Results when the stock could not be read after the work: a create answered by the bulk listing (with a new article,
/// at most `BULK_MAX_AMOUNT` copies) is reported listed, so the next sync doesn't list it again; anything else fails
/// unchecked (an update or a removal keeps its article and is simply done again).
fn unchecked(
    changes: &[&PlanChange],
    before: &[StockRow],
    assigned: &HashMap<i64, String>,
    error: &str,
) -> Vec<ChangeResult> {
    let before_ids: HashSet<&str> = before
        .iter()
        .map(|r| r.market_listing_id.as_str())
        .collect();
    changes
        .iter()
        .map(|c| {
            let id = if c.action == PlanAction::Create {
                assigned.get(&c.listing_id)
            } else {
                None
            };
            match id {
                Some(id) if !before_ids.contains(id.as_str()) && c.quantity <= BULK_MAX_AMOUNT => {
                    ChangeResult {
                        listing_id: c.listing_id,
                        ok: true,
                        market_listing_id: Some(id.clone()),
                        ..Default::default()
                    }
                }
                _ => ChangeResult {
                    listing_id: c.listing_id,
                    ok: false,
                    market_listing_id: Some(c.market_listing_id.clone()).filter(|m| !m.is_empty()),
                    error: Some(format!(
                        "not checked: the stock could not be read afterwards ({error})"
                    )),
                    ..Default::default()
                },
            }
        })
        .collect()
}

async fn login(agent: &mut dyn AgentCall) -> Result<String> {
    let who: Value = agent.call(json!({"cmd": "whoami"})).await?;
    match who["username"].as_str() {
        Some(username) if !username.is_empty() => Ok(username.to_owned()),
        _ => Err(Error::Source(NOT_LOGGED_IN.into())),
    }
}

/// One Cardmarket sync; what was done before a failure stays in `partial` (the caller reports it). `games`: the games
/// whose stock and orders are read even with nothing to push (the plan's `games`, decided by the backend).
pub async fn run(
    agent: &mut dyn AgentCall,
    plan: &Plan,
    games: &[String],
    partial: &mut MarketRunOutput,
) -> Result<()> {
    partial.handle = Some(login(agent).await?);

    let (work, failed) = split_plan(&plan.changes);
    partial.results = failed;
    let planned: Vec<&PlanChange> = plan
        .changes
        .iter()
        .filter(|c| c.action == PlanAction::Create)
        .collect();
    let known = planned
        .iter()
        .filter(|c| c.item.cm_product_id.is_some_and(|p| p != 0))
        .count() as i64;
    let mut found = 0i64;
    let mut all_games: Vec<&str> = Vec::new();
    for g in work
        .iter()
        .map(|w| w.game.as_str())
        .chain(games.iter().map(String::as_str))
    {
        if cm_game(g).is_some() && !all_games.contains(&g) {
            all_games.push(g);
        }
    }
    partial.stock = Some(Vec::new());
    let mut caches = CmCaches::default();

    for &game in &all_games {
        let before: Vec<StockRow> = ask(agent, json!({"cmd": "readStock", "game": game})).await?;
        let Some(todo) = work.iter().find(|w| w.game == game) else {
            partial.stock.get_or_insert_with(Vec::new).extend(before);
            continue;
        };
        let Resolved {
            resolved,
            failed: unresolved,
            learned,
        } = resolve_creates(agent, game, &todo.changes, &before, &mut caches).await?;
        partial.results.extend(unresolved);
        found += learned.len() as i64;
        partial.lookups = Some(lookup_count(planned.len() as i64, known, found));
        let mut notes: HashMap<i64, String> = HashMap::new();
        for change in resolved.iter().filter(|c| c.action != PlanAction::Create) {
            if let Err(e) = apply_change(agent, game, change, &before).await {
                if is_challenged_error(&e) {
                    return Err(e);
                }
                notes.insert(change.listing_id, e.to_string());
            }
        }
        // Creates: each row checked alone (a bad one fails only its listing); sealed products with the sell form (their
        // bulk listing is not verified), the others with bulk listing posts.
        let mut creates: Vec<PlanChange> = Vec::new();
        for c in resolved.iter().filter(|r| r.action == PlanAction::Create) {
            match bulk_fields(&[bulk_row_of(c)]) {
                Ok(_) => creates.push(c.clone()),
                Err(e) => partial.results.push(ChangeResult {
                    listing_id: c.listing_id,
                    ok: false,
                    error: Some(e.to_string()),
                    ..Default::default()
                }),
            }
        }
        for c in creates.iter().filter(|r| r.item.kind == "sealed") {
            if let Err(e) = apply_change(agent, game, c, &before).await {
                if is_challenged_error(&e) {
                    return Err(e);
                }
                notes.insert(c.listing_id, e.to_string());
            }
        }
        let singles: Vec<PlanChange> = creates
            .iter()
            .filter(|r| r.item.kind != "sealed")
            .cloned()
            .collect();
        let (batches, held) = plan_batches(&singles);
        partial.results.extend(held.clone());
        let mut assigned: HashMap<i64, String> = HashMap::new();
        for batch in &batches {
            let rows: Vec<_> = batch.iter().map(bulk_row_of).collect();
            let answer: BulkListAnswer = match ask(
                agent,
                json!({"cmd": "bulkList", "game": game, "rows": rows}),
            )
            .await
            {
                Ok(answer) => answer,
                Err(e) => {
                    if is_challenged_error(&e) {
                        return Err(e);
                    }
                    for c in batch {
                        notes.insert(c.listing_id, e.to_string());
                    }
                    continue;
                }
            };
            assigned.extend(assign_answer(batch, &answer.rows));
            if !answer.ok {
                for c in batch {
                    notes.insert(
                        c.listing_id,
                        answer
                            .message
                            .clone()
                            .filter(|m| !m.is_empty())
                            .unwrap_or_else(|| "Cardmarket refused the bulk listing".into()),
                    );
                }
            }
        }
        let listed: Vec<&PlanChange> = batches.iter().flatten().collect();
        // Cardmarket added a create's copies to an article the seller had: take them back (reported as a failure).
        for c in &listed {
            let Some(article_id) = assigned.get(&c.listing_id) else {
                continue;
            };
            if !before.iter().any(|r| &r.market_listing_id == article_id) {
                continue;
            }
            let back = agent
                .call(json!({
                    "cmd": "changeAmount", "game": game, "articleId": article_id,
                    "delta": -c.quantity.min(BULK_MAX_AMOUNT),
                }))
                .await;
            if let Err(e) = back {
                if is_challenged_error(&e) {
                    return Err(e);
                }
                notes.insert(c.listing_id, e.to_string());
            }
        }
        let posted: Vec<&PlanChange> = resolved
            .iter()
            .filter(|c| {
                !held.iter().any(|h| h.listing_id == c.listing_id)
                    && !partial.results.iter().any(|r| r.listing_id == c.listing_id)
            })
            .collect();
        let after = read_after(agent, game, &listed, &before, &assigned, &mut notes).await;
        let after = match after {
            Ok(after) => after,
            Err(e) => {
                // The answered creates are reported listed (else the next sync lists them again), then a challenge
                // stops the run.
                partial.results.extend(with_learned(
                    unchecked(&posted, &before, &assigned, &e.to_string()),
                    &learned,
                ));
                if is_challenged_error(&e) {
                    return Err(e);
                }
                continue;
            }
        };
        let posted_changes: Vec<PlanChange> = posted.into_iter().cloned().collect();
        partial.results.extend(with_learned(
            reconcile(&posted_changes, &before, &after, &notes, &assigned),
            &learned,
        ));
        partial.stock.get_or_insert_with(Vec::new).extend(after);
    }

    partial.orders = Some(Vec::new());
    for &game in &all_games {
        for (list, state) in [("Paid", "paid"), ("Sent", "sent")] {
            let ids: Vec<String> = ask(
                agent,
                json!({"cmd": "listOrders", "game": game, "state": list}),
            )
            .await?;
            for order_id in ids {
                if partial
                    .orders
                    .iter()
                    .flatten()
                    .any(|o| o.market_order_id == order_id)
                {
                    continue;
                }
                let order: OrderRow = ask(
                    agent,
                    json!({"cmd": "readOrder", "game": game, "orderId": order_id, "state": state}),
                )
                .await?;
                partial.orders.get_or_insert_with(Vec::new).push(order);
            }
        }
    }

    // The order page shows no commission: read it from the transactions of the orders the backend asks for (the
    // transactions are the account's, any game's pages show them). A failed read is skipped: asked again next sync.
    partial.fees = Some(Vec::new());
    for order_id in plan.fees_wanted.iter().flatten() {
        let read = ask::<Option<String>>(
            agent,
            json!({
                "cmd": "readCommission", "game": all_games.first().copied().unwrap_or("mtg"),
                "orderId": order_id,
            }),
        )
        .await;
        match read {
            Ok(Some(fee)) => partial.fees.get_or_insert_with(Vec::new).push(FeeRow {
                market_order_id: order_id.clone(),
                market_fee: fee,
            }),
            Ok(None) => {}
            Err(e) if is_challenged_error(&e) => return Err(e),
            Err(_) => {}
        }
    }
    Ok(())
}

/// The stock read after the work, with the copies over `BULK_MAX_AMOUNT` of the big creates added to their new article
/// (found in the stock read afterwards, also when the answer was lost). If that fails the partial article is removed:
/// the listing stays to publish and the next sync lists it whole, rather than leaving an article CardLedger doesn't
/// know.
async fn read_after(
    agent: &mut dyn AgentCall,
    game: &str,
    listed: &[&PlanChange],
    before: &[StockRow],
    assigned: &HashMap<i64, String>,
    notes: &mut HashMap<i64, String>,
) -> Result<Vec<StockRow>> {
    let mut after: Vec<StockRow> = ask(agent, json!({"cmd": "readStock", "game": game})).await?;
    if top_up(agent, game, listed, before, &after, assigned, notes).await? {
        after = ask(agent, json!({"cmd": "readStock", "game": game})).await?;
    }
    Ok(after)
}

/// Mark the order shipped, with its tracking code, on its Cardmarket page.
pub async fn ship(
    agent: &mut dyn AgentCall,
    game: &str,
    order_id: &str,
    tracking_code: &str,
) -> Result<()> {
    login(agent).await?;
    agent
        .call(json!({"cmd": "markShipped", "game": game, "orderId": order_id, "trackingCode": tracking_code}))
        .await?;
    Ok(())
}
