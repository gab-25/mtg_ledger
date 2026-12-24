//! CardTrader adapter: drives the agent running in a CardTrader window. One sync: read the inventory, import the
//! creates (one "Sell via spreadsheet" import per game), edit and delete products one by one (a create without a
//! blueprint finds it first, `lookup`), read the inventory again (until the imported products show up; one by one only
//! the touched products and the new ones it cannot tell apart) and verify every change against it (`plan`), then read
//! the paid and sent orders and each order page. All requests are sequential; the agent paces them.
//!
//! Port of `markets/cardtrader/adapter.ts`.

use std::collections::{HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use super::format::{
    build_import_csv, ct_game, to_stock_row, CtBlueprints, CtStockRow, IMPORT_COLUMNS,
    INVENTORY_REREADS,
};
use super::lookup::pick_ct_blueprint;
use super::plan::{no_certain_ct, products_to_read, reconcile, split_plan};
use super::NOT_LOGGED_IN;
use crate::sync::matching::{
    lookup_count, norm_name, with_candidates, with_learned, Certain, Learned,
};
use crate::sync::session::{is_challenged_error, AgentCall};
use crate::sync::types::{
    Candidate, ChangeResult, MarketRunOutput, OrderRow, Plan, PlanAction, PlanChange, PlanItem,
};
use crate::{Error, Result};

/// Sends a request and reads the answer as `T`.
pub(crate) async fn ask<T: DeserializeOwned>(agent: &mut dyn AgentCall, req: Value) -> Result<T> {
    let value = agent.call(req).await?;
    serde_json::from_value(value)
        .map_err(|e| Error::Source(format!("unexpected answer of the CardTrader agent: {e}")))
}

async fn login(agent: &mut dyn AgentCall) -> Result<String> {
    let who: Value = agent.call(json!({"cmd": "whoami"})).await?;
    match who["username"].as_str() {
        Some(username) if !username.is_empty() => Ok(username.to_owned()),
        _ => Err(Error::Source(NOT_LOGGED_IN.into())),
    }
}

/// What `resolve_blueprints` found for one item: its blueprint (`learned`: found now, to report), or why there is none.
#[derive(Clone, Debug, PartialEq)]
pub enum CtBlueprintLookup {
    Found {
        blueprint_id: i64,
        learned: bool,
    },
    Failed {
        error: String,
        candidates: Option<Vec<Candidate>>,
    },
}

/// The CardTrader blueprint of each item of one game, keyed by `PlanItem.id`, shared by the creates and the prices
/// phase. An item carrying one keeps it (not learned); the others take the one CardTrader lists for their printing (one
/// download of the game's blueprints, only when some item needs it), only on a certain match; else an error.
/// Cloudflare's check is returned as an error (it stops the run).
pub async fn resolve_blueprints(
    agent: &mut dyn AgentCall,
    game_id: i64,
    items: &[PlanItem],
) -> Result<HashMap<i64, CtBlueprintLookup>> {
    let has_blueprint = |i: &PlanItem| i.ct_blueprint_id.is_some_and(|b| b != 0);
    let needing: Vec<&PlanItem> = items.iter().filter(|i| !has_blueprint(i)).collect();
    let mut found: Option<CtBlueprints> = None;
    let mut error = String::new();
    if let Some(first) = needing.first() {
        let mut names: Vec<String> = Vec::new();
        for n in needing.iter().map(|i| norm_name(&i.name)) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        let req =
            json!({"cmd": "findBlueprints", "gameId": game_id, "game": first.game, "names": names});
        match ask::<CtBlueprints>(agent, req).await {
            Ok(f) => found = Some(f),
            Err(e) if is_challenged_error(&e) => return Err(e),
            Err(e) => error = e.to_string(),
        }
    }
    let mut out = HashMap::new();
    for item in items {
        if let (true, Some(blueprint_id)) = (has_blueprint(item), item.ct_blueprint_id) {
            out.insert(
                item.id,
                CtBlueprintLookup::Found {
                    blueprint_id,
                    learned: false,
                },
            );
            continue;
        }
        let Some(found) = &found else {
            out.insert(
                item.id,
                CtBlueprintLookup::Failed {
                    error: format!("CardTrader blueprints unavailable ({error})"),
                    candidates: None,
                },
            );
            continue;
        };
        out.insert(
            item.id,
            match pick_ct_blueprint(item, &found.rows, &found.singles) {
                Certain::Found { row, .. } => CtBlueprintLookup::Found {
                    blueprint_id: row.rid,
                    learned: true,
                },
                Certain::Failed { reason, candidates } => CtBlueprintLookup::Failed {
                    error: no_certain_ct(&reason),
                    candidates: with_candidates(&candidates),
                },
            },
        );
    }
    Ok(out)
}

struct Resolved {
    creates: Vec<(i64, Vec<PlanChange>)>,
    failed: Vec<ChangeResult>,
    learned: HashMap<i64, Learned>,
}

/// Gives every create without a blueprint the one `resolve_blueprints` finds (per game), only on a certain match; the
/// others fail, not imported. The blueprints found are reported.
async fn resolve_creates(
    agent: &mut dyn AgentCall,
    creates: Vec<(i64, Vec<PlanChange>)>,
) -> Result<Resolved> {
    let mut out = Resolved {
        creates: Vec::new(),
        failed: Vec::new(),
        learned: HashMap::new(),
    };
    for (game_id, changes) in creates {
        let items: Vec<PlanItem> = changes.iter().map(|c| c.item.clone()).collect();
        let found = resolve_blueprints(agent, game_id, &items).await?;
        let mut kept = Vec::new();
        for mut change in changes {
            match &found[&change.item.id] {
                CtBlueprintLookup::Failed { error, candidates } => {
                    out.failed.push(ChangeResult {
                        listing_id: change.listing_id,
                        ok: false,
                        error: Some(error.clone()),
                        candidates: with_candidates(candidates),
                        ..Default::default()
                    });
                }
                CtBlueprintLookup::Found { learned: false, .. } => kept.push(change),
                CtBlueprintLookup::Found {
                    blueprint_id,
                    learned: true,
                } => {
                    change.item.ct_blueprint_id = Some(*blueprint_id);
                    out.learned.insert(
                        change.listing_id,
                        Learned {
                            ct_blueprint_id: Some(*blueprint_id),
                            ..Default::default()
                        },
                    );
                    kept.push(change);
                }
            }
        }
        if !kept.is_empty() {
            out.creates.push((game_id, kept));
        }
    }
    Ok(out)
}

/// The CardTrader game ids whose inventory a run reads: the plan's games (those the user has listings of there) and
/// those of its changes. "My items" answers one game per request, so a game left out would look emptied.
pub fn inventory_games(plan: &Plan) -> Vec<i64> {
    let mut ids: Vec<i64> = plan
        .games
        .iter()
        .flatten()
        .map(String::as_str)
        .chain(plan.changes.iter().map(|c| c.item.game.as_str()))
        .filter_map(ct_game)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    ids.sort_unstable();
    ids
}

fn read_inventory(game_ids: &[i64], settle: bool) -> Value {
    if settle {
        json!({"cmd": "readInventory", "gameIds": game_ids, "settle": true})
    } else {
        json!({"cmd": "readInventory", "gameIds": game_ids})
    }
}

/// One CardTrader sync; what was done before a failure stays in `partial` (the caller reports it).
pub async fn run(
    agent: &mut dyn AgentCall,
    plan: &Plan,
    partial: &mut MarketRunOutput,
) -> Result<()> {
    partial.handle = Some(login(agent).await?);
    let split = split_plan(&plan.changes);
    let (updates, deletes) = (split.updates, split.deletes);
    partial.results = split.failed;

    let game_ids = inventory_games(plan);
    let before: Vec<CtStockRow> = ask(agent, read_inventory(&game_ids, false)).await?;
    let mut inventory = before.clone();
    let resolved = resolve_creates(agent, split.creates).await?;
    let (creates, failed, learned) = (resolved.creates, resolved.failed, resolved.learned);
    partial.results.extend(failed);
    let planned: Vec<&PlanChange> = plan
        .changes
        .iter()
        .filter(|c| c.action == PlanAction::Create)
        .collect();
    partial.lookups = Some(lookup_count(
        planned.len() as i64,
        planned
            .iter()
            .filter(|c| c.item.ct_blueprint_id.is_some_and(|b| b != 0))
            .count() as i64,
        learned.len() as i64,
    ));
    let created: Vec<PlanChange> = creates.iter().flat_map(|(_, c)| c.clone()).collect();
    let work: Vec<PlanChange> = created
        .iter()
        .chain(&updates)
        .chain(&deletes)
        .cloned()
        .collect();
    if !work.is_empty() {
        let mut notes: HashMap<i64, String> = HashMap::new();
        let mut note = |changes: &[&PlanChange], message: &str| {
            for c in changes {
                notes
                    .entry(c.listing_id)
                    .and_modify(|n| {
                        *n = if n.is_empty() {
                            message.to_owned()
                        } else {
                            format!("{n}; {message}")
                        }
                    })
                    .or_insert_with(|| message.to_owned());
            }
        };
        let mut imported = 0usize;
        for (game_id, changes) in &creates {
            let sent = match build_import_csv(changes) {
                Ok(csv) => {
                    let req = json!({
                        "cmd": "importProducts", "gameId": game_id,
                        "columns": IMPORT_COLUMNS, "csv": csv,
                    });
                    ask::<Value>(agent, req).await
                }
                Err(e) => Err(e),
            };
            match sent {
                Ok(answer) => {
                    if answer["errors"].as_f64().unwrap_or(0.0) != 0.0 {
                        let message = answer["message"].as_str().unwrap_or_default();
                        note(
                            &changes.iter().collect::<Vec<_>>(),
                            &format!("CardTrader import: {message}"),
                        );
                    }
                    imported += changes.len();
                }
                Err(e) if is_challenged_error(&e) => return Err(e),
                Err(e) => note(&changes.iter().collect::<Vec<_>>(), &e.to_string()),
            }
        }
        for change in &updates {
            let Some(current) = before
                .iter()
                .find(|r| r.market_listing_id == change.market_listing_id)
            else {
                continue; // reconcile reports it gone
            };
            let result = if change.quantity <= 0 {
                agent
                    .call(json!({
                        "cmd": "deleteProduct", "productId": current.market_listing_id,
                        "blueprintId": current.ct_blueprint_id,
                    }))
                    .await
            } else {
                let mut req = json!({
                    "cmd": "updateProduct", "productId": current.market_listing_id,
                    "blueprintId": current.ct_blueprint_id, "quantity": change.quantity,
                    "price": change.price, "condition": change.item.condition,
                    "language": change.item.language, "foil": change.item.foil,
                    "comment": change.comment, "isProduct": change.item.kind == "sealed",
                });
                if let Some(edit) = &current.edit {
                    req["current"] = serde_json::to_value(edit).unwrap_or(Value::Null);
                }
                agent.call(req).await
            };
            match result {
                Ok(_) => {}
                Err(e) if is_challenged_error(&e) => return Err(e),
                Err(e) => note(&[change], &e.to_string()),
            }
        }
        for change in &deletes {
            let Some(current) = before
                .iter()
                .find(|r| r.market_listing_id == change.market_listing_id)
            else {
                continue; // already gone
            };
            let result = agent
                .call(json!({
                    "cmd": "deleteProduct", "productId": current.market_listing_id,
                    "blueprintId": current.ct_blueprint_id,
                }))
                .await;
            match result {
                Ok(_) => {}
                Err(e) if is_challenged_error(&e) => return Err(e),
                Err(e) => note(&[change], &e.to_string()),
            }
        }
        // The inventory index lags behind: read it again until the imported products show up (a bounded number of
        // times), then read one by one the products touched and the new ones that one read cannot tell apart.
        let known: HashSet<&str> = before
            .iter()
            .map(|r| r.market_listing_id.as_str())
            .collect();
        let new_count = |inventory: &[CtStockRow]| {
            inventory
                .iter()
                .filter(|r| !known.contains(r.market_listing_id.as_str()))
                .count()
        };
        inventory = ask(agent, read_inventory(&game_ids, true)).await?;
        let mut reread = 0;
        while new_count(&inventory) < imported && reread < INVENTORY_REREADS {
            inventory = ask(agent, read_inventory(&game_ids, true)).await?;
            reread += 1;
        }
        let touched: Vec<String> = updates
            .iter()
            .chain(&deletes)
            .map(|c| c.market_listing_id.clone())
            .filter(|id| known.contains(id.as_str()))
            .collect();
        let ids = products_to_read(&created, &touched, &before, &inventory);
        if !ids.is_empty() {
            let now: HashMap<String, Option<CtStockRow>> =
                ask(agent, json!({"cmd": "readProducts", "productIds": ids})).await?;
            inventory = inventory
                .into_iter()
                .filter(|r| !matches!(now.get(&r.market_listing_id), Some(None)))
                .map(|r| match now.get(&r.market_listing_id) {
                    Some(Some(fresh)) => fresh.clone(),
                    _ => r,
                })
                .collect();
            for id in &ids {
                if let Some(Some(row)) = now.get(id) {
                    if !inventory.iter().any(|r| &r.market_listing_id == id) {
                        inventory.push(row.clone());
                    }
                }
            }
        }
        let order: HashMap<i64, usize> = plan
            .changes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.listing_id, i))
            .collect();
        let mut ordered = work.clone();
        ordered.sort_by_key(|c| order.get(&c.listing_id).copied().unwrap_or(0));
        partial.results.extend(with_learned(
            reconcile(&ordered, &before, &inventory, &notes),
            &learned,
        ));
    }
    partial.stock = Some(inventory.iter().map(to_stock_row).collect());

    partial.orders = Some(Vec::new());
    for state in ["paid", "sent"] {
        let listed: Vec<String> = ask(agent, json!({"cmd": "listOrders", "state": state})).await?;
        for order_id in listed {
            let orders = partial.orders.get_or_insert_with(Vec::new);
            if orders.iter().any(|o| o.market_order_id == order_id) {
                continue;
            }
            let order: OrderRow = ask(
                agent,
                json!({"cmd": "readOrder", "orderId": order_id, "state": state}),
            )
            .await?;
            partial.orders.get_or_insert_with(Vec::new).push(order);
        }
    }
    Ok(())
}

/// Set the tracking code (if any) and mark the order shipped, on its CardTrader page.
pub async fn ship(agent: &mut dyn AgentCall, order_id: &str, tracking_code: &str) -> Result<()> {
    login(agent).await?;
    agent
        .call(json!({"cmd": "markShipped", "orderId": order_id, "trackingCode": tracking_code}))
        .await?;
    Ok(())
}
