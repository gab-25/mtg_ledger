//! CardTrader adapter: drives the CardTrader API agent. One sync: read the inventory, create the
//! products (one bulk create, its job awaited), edit and delete products one by one (a create without a
//! blueprint finds it first, `lookup`), read the inventory again (until the imported products show up; one by one only
//! the touched products and the new ones it cannot tell apart) and verify every change against it (`plan`; an edit or a
//! removal CardTrader accepted counts as done, as the inventory can still show the old product), then read
//! the paid and sent orders and each order. All requests are sequential; the agent paces them.

use std::collections::{HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use super::format::{to_stock_row, CtBlueprints, CtStockRow, INVENTORY_REREADS};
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
use crate::{money, Error, Result};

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

/// The CardTrader blueprint of each item, keyed by `PlanItem.id`, shared by the creates and the prices phase. An item
/// carrying one keeps it (not learned); the others take the one CardTrader lists for their printing (one download of
/// Magic's blueprints, only when some item needs it), only on a certain match; else an error.
/// Cloudflare's check is returned as an error (it stops the run).
pub async fn resolve_blueprints(
    agent: &mut dyn AgentCall,
    items: &[PlanItem],
) -> Result<HashMap<i64, CtBlueprintLookup>> {
    let has_blueprint = |i: &PlanItem| i.ct_blueprint_id.is_some_and(|b| b != 0);
    let needing: Vec<&PlanItem> = items.iter().filter(|i| !has_blueprint(i)).collect();
    let mut found: Option<CtBlueprints> = None;
    let mut error = String::new();
    if !needing.is_empty() {
        let mut names: Vec<String> = Vec::new();
        for n in needing.iter().map(|i| norm_name(&i.name)) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        let req = json!({"cmd": "findBlueprints", "names": names});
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

/// What `createProducts` answers: how many products were created, the rows CardTrader rejected and what it warned
/// about the products it created.
#[derive(Deserialize)]
struct CreateAnswer {
    errors: Vec<CreateError>,
    #[serde(default)]
    warnings: Vec<CreateError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateError {
    listing_id: i64,
    message: String,
}

struct Resolved {
    creates: Vec<PlanChange>,
    failed: Vec<ChangeResult>,
    learned: HashMap<i64, Learned>,
}

/// Gives every create without a blueprint the one `resolve_blueprints` finds, only on a certain match; the
/// others fail, not imported. The blueprints found are reported.
async fn resolve_creates(agent: &mut dyn AgentCall, creates: Vec<PlanChange>) -> Result<Resolved> {
    let mut out = Resolved {
        creates: Vec::new(),
        failed: Vec::new(),
        learned: HashMap::new(),
    };
    if creates.is_empty() {
        return Ok(out);
    }
    let items: Vec<PlanItem> = creates.iter().map(|c| c.item.clone()).collect();
    let found = resolve_blueprints(agent, &items).await?;
    for mut change in creates {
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
            CtBlueprintLookup::Found { learned: false, .. } => out.creates.push(change),
            CtBlueprintLookup::Found {
                blueprint_id,
                learned: true,
            } => {
                change.item.ct_blueprint_id = Some(*blueprint_id);
                out.learned.insert(
                    change.listing_id,
                    Learned {
                        ct_blueprint_id: Some(*blueprint_id),
                    },
                );
                out.creates.push(change);
            }
        }
    }
    Ok(out)
}

/// Whether a run reads the inventory ("My items"): when the user has listings on CardTrader or the plan has changes.
pub fn reads_inventory(plan: &Plan) -> bool {
    plan.has_listings || !plan.changes.is_empty()
}

fn read_inventory(settle: bool) -> Value {
    if settle {
        json!({"cmd": "readInventory", "settle": true})
    } else {
        json!({"cmd": "readInventory"})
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

    let before: Vec<CtStockRow> = if reads_inventory(plan) {
        ask(agent, read_inventory(false)).await?
    } else {
        Vec::new()
    };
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
    let created: Vec<PlanChange> = creates.clone();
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
        // What CardTrader warned about a create or an update that went through: kept on its result, to be logged.
        let mut warnings: HashMap<i64, String> = HashMap::new();
        // The edits and removals CardTrader accepted, by product id: what an edit set (quantity, price), `None` for a
        // removal. They override the inventory read after the work, which can still show the old products.
        let mut accepted: HashMap<String, Option<(i64, String)>> = HashMap::new();
        let mut imported = 0usize;
        if !creates.is_empty() {
            let changes = &creates;
            let rows: Vec<Value> = changes
                .iter()
                .map(|c| {
                    json!({
                        "listingId": c.listing_id, "blueprintId": c.item.ct_blueprint_id,
                        "quantity": c.quantity, "price": c.price,
                        "condition": c.item.condition, "language": c.item.language,
                        "foil": c.item.foil, "comment": c.comment,
                        "isProduct": c.item.kind == "sealed",
                    })
                })
                .collect();
            match ask::<CreateAnswer>(agent, json!({"cmd": "createProducts", "rows": rows})).await {
                Ok(answer) => {
                    for rejected in &answer.errors {
                        if let Some(c) =
                            changes.iter().find(|c| c.listing_id == rejected.listing_id)
                        {
                            note(&[c], &rejected.message);
                        }
                    }
                    for warned in answer.warnings {
                        warnings.insert(warned.listing_id, warned.message);
                    }
                    imported += changes.len().saturating_sub(answer.errors.len());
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
                Ok(answer) => {
                    if let Some(w) = answer.get("warnings").and_then(Value::as_str) {
                        warnings.insert(change.listing_id, w.to_owned());
                    }
                    let set =
                        (change.quantity > 0).then(|| (change.quantity, change.price.clone()));
                    accepted.insert(current.market_listing_id.clone(), set);
                }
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
                Ok(_) => {
                    accepted.insert(current.market_listing_id.clone(), None);
                }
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
        inventory = ask(agent, read_inventory(true)).await?;
        let mut reread = 0;
        while new_count(&inventory) < imported && reread < INVENTORY_REREADS {
            inventory = ask(agent, read_inventory(true)).await?;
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
        inventory.retain(|r| !matches!(accepted.get(&r.market_listing_id), Some(None)));
        for r in &mut inventory {
            if let Some(Some((quantity, price))) = accepted.get(&r.market_listing_id) {
                r.row.quantity = Some(*quantity);
                r.row.price = money::parse(price)
                    .ok()
                    .and_then(|cents| money::to_api(Some(cents)))
                    .or_else(|| Some(price.clone()));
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
        let mut results = with_learned(reconcile(&ordered, &before, &inventory, &notes), &learned);
        for result in &mut results {
            result.warning = warnings.remove(&result.listing_id);
        }
        partial.results.extend(results);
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
