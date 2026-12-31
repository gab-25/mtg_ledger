//! The prices phase of a sync, before the plan: the market price of each listing the backend asks about (`prices::needed`),
//! read on the market as the lowest comparable offer of the other sellers, then recorded (`prices::record`).
//! Reads are grouped: on Cardmarket one product page per (product, condition, language, foil, sealed) (the page is
//! filtered); on CardTrader one offers download per blueprint (unfiltered: it serves every condition, language and
//! foil). An item whose product/blueprint can't be found, or whose group can't be read, gets no row: it comes back as
//! an issue (`unresolved`: the reason and, for a failed lookup, the market's closest products), which is kept on the
//! listing for the seller. Some failures stop the phase instead: Cloudflare's check, "not logged in", or the first 3
//! group reads all failing (something systematic); `read_prices` then hands back the rows and issues already found
//! with the stop error, and the sync records them before stopping.

use std::collections::HashMap;
use std::hash::Hash;

use serde_json::{json, Value};

use super::cardmarket::{
    resolve_products, CmCaches, CmProductLookup, NOT_LOGGED_IN as CM_NOT_LOGGED_IN,
};
use super::cardtrader::adapter::{ask, resolve_blueprints, CtBlueprintLookup};
use super::cardtrader::NOT_LOGGED_IN as CT_NOT_LOGGED_IN;
use super::matching::{lookup_count, lowest_offer, with_candidates, Offer, OfferWant};
use super::price_guide::{GuideTrend, PriceGuide};
use super::session::{is_challenged_error, AgentCall};
use super::types::{
    Candidate, LookupCount, MarketCode, PlanItem, PriceIssue, PriceItem, PriceRow, PricesNeeded,
};
use crate::{Error, Result};

/// The user's seller name on the market (Cardmarket username, CardTrader user id): offers of it are not compared.
pub async fn seller_name(market: MarketCode, agent: &mut dyn AgentCall) -> Result<String> {
    // Both agents answer whoami with {username} (CardTrader's is the user id, what Offer.seller holds there).
    let who: Value = agent.call(json!({"cmd": "whoami"})).await?;
    match who["username"].as_str() {
        Some(username) if !username.is_empty() => Ok(username.to_owned()),
        _ => Err(Error::Source(
            match market {
                MarketCode::Cm => CM_NOT_LOGGED_IN,
                MarketCode::Ct => CT_NOT_LOGGED_IN,
            }
            .into(),
        )),
    }
}

/// A price item whose market id is known: `learned` when it was found now (reported with the row).
struct Located<'a> {
    entry: &'a PriceItem,
    id: i64,
    learned: bool,
}

/// Groups in the order their key first appears.
fn group_by<T, K: Eq + Hash + Clone>(items: Vec<T>, key: impl Fn(&T) -> K) -> Vec<(K, Vec<T>)> {
    let mut index: HashMap<K, usize> = HashMap::new();
    let mut out: Vec<(K, Vec<T>)> = Vec::new();
    for item in items {
        let k = key(&item);
        match index.get(&k) {
            Some(i) => out[*i].1.push(item),
            None => {
                index.insert(k.clone(), out.len());
                out.push((k, vec![item]));
            }
        }
    }
    out
}

/// The distinct items of the entries by `PlanItem.id`, in their first order (the last one seen wins).
fn unique_items(entries: &[&PriceItem]) -> Vec<PlanItem> {
    let mut out: Vec<PlanItem> = Vec::new();
    for e in entries {
        match out.iter_mut().find(|i| i.id == e.item.id) {
            Some(slot) => *slot = e.item.clone(),
            None => out.push(e.item.clone()),
        }
    }
    out
}

/// The items located on the market, and an issue for each one that is not.
struct Location<'a> {
    located: Vec<Located<'a>>,
    issues: Vec<PriceIssue>,
}

fn issue_of(
    entry: &PriceItem,
    error: Option<&str>,
    candidates: &Option<Vec<Candidate>>,
) -> PriceIssue {
    PriceIssue {
        listing_id: entry.listing_id,
        reason: error.unwrap_or("not looked up").to_owned(),
        candidates: with_candidates(candidates),
    }
}

async fn locate_ct<'a>(agent: &mut dyn AgentCall, items: &'a [PriceItem]) -> Result<Location<'a>> {
    let mut out = Location {
        located: Vec::new(),
        issues: Vec::new(),
    };
    let entries: Vec<&PriceItem> = items.iter().collect();
    let found = resolve_blueprints(agent, &unique_items(&entries)).await?;
    for entry in entries {
        match found.get(&entry.item.id) {
            Some(CtBlueprintLookup::Found {
                blueprint_id,
                learned,
            }) => out.located.push(Located {
                entry,
                id: *blueprint_id,
                learned: *learned,
            }),
            Some(CtBlueprintLookup::Failed { error, candidates }) => {
                out.issues.push(issue_of(entry, Some(error), candidates))
            }
            None => out.issues.push(issue_of(entry, None, &None)),
        }
    }
    Ok(out)
}

async fn locate_cm<'a>(agent: &mut dyn AgentCall, items: &'a [PriceItem]) -> Result<Location<'a>> {
    let mut caches = CmCaches::default();
    let mut out = Location {
        located: Vec::new(),
        issues: Vec::new(),
    };
    let entries: Vec<&PriceItem> = items.iter().collect();
    let found = resolve_products(agent, &unique_items(&entries), &mut caches).await?;
    for entry in entries {
        match found.get(&entry.item.id) {
            Some(CmProductLookup::Found {
                product_id,
                learned,
            }) => out.located.push(Located {
                entry,
                id: *product_id,
                learned: learned.is_some(),
            }),
            Some(CmProductLookup::Failed { error, candidates }) => {
                out.issues.push(issue_of(entry, Some(error), candidates))
            }
            None => out.issues.push(issue_of(entry, None, &None)),
        }
    }
    Ok(out)
}

/// The phase stops when this many group reads, from the first one, all failed.
const FAILURES_BEFORE_STOP: usize = 3;

/// Whether a failed read stops the phase: Cloudflare's check, the market saying the user is not logged in, CardTrader
/// rejecting the API token or staying busy through every retry (the next reads would fail the same way).
fn stops_phase(err: &Error) -> bool {
    let text = err.to_string();
    is_challenged_error(err)
        || text.to_lowercase().contains("not logged in")
        || text.contains(crate::cardtrader::client::TOKEN_REJECTED)
        || text.contains(crate::cardtrader::client::GAVE_UP)
}

/// The prices read, the listings left without one (`unresolved`, and why), and the error that stopped the phase early
/// (then `rows` and `unresolved` are those found before it).
#[derive(Debug, Default)]
pub struct PricesRead {
    pub rows: Vec<PriceRow>,
    pub unresolved: Vec<PriceIssue>,
    /// How the listings asked about got their market id (came with it, looked up now, not found).
    pub lookups: LookupCount,
    pub stop: Option<Error>,
}

fn is_sealed(l: &Located) -> bool {
    l.entry.item.kind == "sealed"
}

/// The distinct copies (condition, language, foil) a group of listings compares with, in their order.
fn wants_of(members: &[Located]) -> Vec<OfferWant> {
    let mut wants: Vec<OfferWant> = Vec::new();
    for l in members {
        let want = OfferWant {
            condition: l.entry.condition.clone(),
            language: l.entry.language.clone(),
            foil: l.entry.foil,
            sealed: is_sealed(l),
        };
        if !wants.contains(&want) {
            wants.push(want);
        }
    }
    wants
}

/// A CardTrader blueprint's offers request: one per blueprint, every copy the group's listings compare with.
fn offers_request(members: &[Located], own_seller: &str) -> Value {
    json!({
        "cmd": "readOffers", "blueprintId": members[0].id, "wants": wants_of(members), "seller": own_seller,
    })
}

const NOT_IN_GUIDE: &str = "not in Cardmarket's price guide";
const NO_TREND: &str = "no trend in Cardmarket's price guide";

fn guide_issue(listing_id: i64, reason: &str) -> PriceIssue {
    PriceIssue {
        listing_id,
        reason: reason.to_owned(),
        candidates: None,
    }
}

/// The price rows of the Cardmarket listings the backend asked about (`needed`), from Cardmarket's price guide: the
/// product's trend (`trend-foil` for a foil card), whatever the condition and language. Only a listing without a
/// product id goes through `agent` (the product lookup); the offers are never read on the market.
pub async fn read_cm_prices(
    agent: &mut dyn AgentCall,
    needed: &PricesNeeded,
    guide: &PriceGuide,
) -> Result<PricesRead> {
    let Location { located, issues } = locate_cm(agent, &needed.items).await?;
    let known = needed
        .items
        .iter()
        .filter(|e| e.item.cm_product_id.is_some_and(|id| id != 0))
        .count();
    let lookups = lookup_count(
        needed.items.len() as i64,
        known as i64,
        located.iter().filter(|l| l.learned).count() as i64,
    );
    let mut unresolved: HashMap<i64, PriceIssue> =
        issues.into_iter().map(|i| (i.listing_id, i)).collect();
    let mut rows: HashMap<i64, PriceRow> = HashMap::new();
    for l in &located {
        let listing_id = l.entry.listing_id;
        match guide.trend(l.id, l.entry.foil, is_sealed(l)) {
            GuideTrend::Price(price) => {
                rows.insert(
                    listing_id,
                    PriceRow {
                        listing_id,
                        price: Some(price),
                        offers: None,
                        cm_product_id: l.learned.then_some(l.id),
                        ct_blueprint_id: None,
                    },
                );
            }
            GuideTrend::NoTrend => {
                unresolved.insert(listing_id, guide_issue(listing_id, NO_TREND));
            }
            GuideTrend::Missing => {
                unresolved.insert(listing_id, guide_issue(listing_id, NOT_IN_GUIDE));
            }
        }
    }
    Ok(in_asked_order(needed, &rows, &unresolved, lookups, None))
}

/// The rows and issues in the order the backend asked.
fn in_asked_order(
    needed: &PricesNeeded,
    rows: &HashMap<i64, PriceRow>,
    unresolved: &HashMap<i64, PriceIssue>,
    lookups: LookupCount,
    stop: Option<Error>,
) -> PricesRead {
    PricesRead {
        rows: needed
            .items
            .iter()
            .filter_map(|e| rows.get(&e.listing_id).cloned())
            .collect(),
        unresolved: needed
            .items
            .iter()
            .filter_map(|e| unresolved.get(&e.listing_id).cloned())
            .collect(),
        lookups,
        stop,
    }
}

/// The price rows of the CardTrader listings the backend asked about (`needed`), read on the market with `agent`.
/// `seller` is the user's seller name; `None` reads it from the market first (`seller_name`). Cardmarket's prices come
/// from its price guide (`read_cm_prices`).
pub async fn read_prices(
    market: MarketCode,
    agent: &mut dyn AgentCall,
    needed: &PricesNeeded,
    seller: Option<&str>,
) -> Result<PricesRead> {
    if market == MarketCode::Cm {
        return Err(Error::Source(
            "Cardmarket prices come from the price guide: use read_cm_prices".into(),
        ));
    }
    let own_seller = match seller {
        Some(s) => s.to_owned(),
        None => seller_name(market, agent).await?,
    };
    let Location { located, issues } = locate_ct(agent, &needed.items).await?;
    let known = needed
        .items
        .iter()
        .filter(|e| e.item.ct_blueprint_id.is_some_and(|id| id != 0))
        .count();
    let lookups = lookup_count(
        needed.items.len() as i64,
        known as i64,
        located.iter().filter(|l| l.learned).count() as i64,
    );
    let mut unresolved: HashMap<i64, PriceIssue> =
        issues.into_iter().map(|i| (i.listing_id, i)).collect();
    let groups = group_by(located, |l| l.id);
    let mut rows: HashMap<i64, PriceRow> = HashMap::new();
    let result =
        |rows: &HashMap<i64, PriceRow>,
         unresolved: &HashMap<i64, PriceIssue>,
         stop: Option<Error>| { in_asked_order(needed, rows, unresolved, lookups, stop) };
    let mut succeeded = false;
    let mut failures = 0;
    for (_, members) in &groups {
        let read: Result<Vec<Offer>> = ask(agent, offers_request(members, &own_seller)).await;
        let offers = match read {
            Ok(offers) => offers,
            Err(e) => {
                if stops_phase(&e) {
                    return Ok(result(&rows, &unresolved, Some(e)));
                }
                // A group that can't be read is left out, unless every read so far failed: then something is systematic.
                for l in members {
                    unresolved.insert(
                        l.entry.listing_id,
                        PriceIssue {
                            listing_id: l.entry.listing_id,
                            reason: format!("offers unreadable ({e})"),
                            candidates: None,
                        },
                    );
                }
                failures += 1;
                if !succeeded && failures >= FAILURES_BEFORE_STOP {
                    return Ok(result(&rows, &unresolved, Some(e)));
                }
                continue;
            }
        };
        succeeded = true;
        for l in members {
            let want = OfferWant {
                condition: l.entry.condition.clone(),
                language: l.entry.language.clone(),
                foil: l.entry.foil,
                sealed: is_sealed(l),
            };
            let (price, count) = lowest_offer(&offers, &want, &own_seller);
            let mut row = PriceRow {
                listing_id: l.entry.listing_id,
                price,
                offers: Some(count),
                cm_product_id: None,
                ct_blueprint_id: None,
            };
            if l.learned {
                row.ct_blueprint_id = Some(l.id);
            }
            rows.insert(l.entry.listing_id, row);
        }
    }
    Ok(result(&rows, &unresolved, None))
}
