//! Matching helpers shared by both markets' lookups, the offers a price is read from and the lookup counts.
//!
//! Port of `markets/match.ts`, `markets/offers.ts` and `lookups.ts` of the extension. The folding is the extension's
//! (NFKD without marks, apostrophes unified, lower case), not `text::fold`'s: names must compare as they did there.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

use super::types::{Candidate, ChangeResult, LookupCount, PlanItem};

fn fold(value: &str) -> String {
    value
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| {
            if matches!(c, '’' | '‘' | 'ʼ' | '`') {
                '\''
            } else {
                c
            }
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Folded name with its whitespace collapsed.
pub fn norm_name(value: &str) -> String {
    fold(value).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Core's number_key: spaces dropped, upper case, leading zeros dropped (keeping at least one character).
pub fn number_key(value: &str) -> String {
    let v: String = value.trim().replace(' ', "").to_uppercase();
    let zeros = v.chars().take_while(|c| *c == '0').count();
    let keep = zeros.min(v.chars().count().saturating_sub(1));
    v.chars().skip(keep).collect()
}

/// Region letters of a Yu-Gi-Oh! code ("LOB-EN001"), dropped when a digit (after an optional letter) follows.
const REGIONS: [&str; 15] = [
    "EN", "FR", "DE", "IT", "SP", "PT", "JP", "JA", "KR", "AE", "E", "F", "G", "I", "S",
];

fn strip_region(tail: &str) -> String {
    let region_then_digit = |rest: &str| {
        let mut it = rest.chars();
        match it.next() {
            Some(c) if c.is_ascii_digit() => true,
            Some(c) if c.is_ascii_uppercase() => it.next().is_some_and(|d| d.is_ascii_digit()),
            _ => false,
        }
    };
    // the regex alternation is ordered (EN before E ... P last): the first alternative that fits wins
    for region in REGIONS.iter().chain(std::iter::once(&"P")) {
        if let Some(rest) = tail.strip_prefix(region) {
            if region_then_digit(rest) {
                return rest.to_owned();
            }
        }
    }
    tail.to_owned()
}

pub fn ygo_number_keys(value: &str) -> Vec<String> {
    let mut keys = vec![number_key(value)];
    if let Some(dash) = value.rfind('-') {
        let tail: String = value[dash + 1..].trim().replace(' ', "").to_uppercase();
        keys.push(number_key(&strip_region(&tail)));
    }
    let mut out: Vec<String> = Vec::new();
    for k in keys {
        if !k.is_empty() && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

pub fn number_matches(game: &str, item_number: &str, row_number: &str) -> bool {
    if game == "yugioh" {
        let row = ygo_number_keys(row_number);
        return ygo_number_keys(item_number).iter().any(|k| row.contains(k));
    }
    let a = number_key(item_number);
    let b = number_key(row_number);
    !a.is_empty() && !b.is_empty() && a == b
}

fn squash(value: &str) -> String {
    value.to_lowercase().split_whitespace().collect()
}

pub fn same_rarity(a: &str, b: &str) -> bool {
    let x = squash(a);
    !x.is_empty() && x == squash(b)
}

fn words(value: &str) -> Vec<String> {
    let mut out: Vec<String> = fold(value)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Same set of words, ignoring order, case, accents and punctuation.
pub fn same_words(a: &str, b: &str) -> bool {
    let x = words(a);
    !x.is_empty() && x == words(b)
}

pub fn has_variant(item: &PlanItem) -> bool {
    !item.variant.trim().is_empty() && item.game != "yugioh"
}

/// A lookup that found one row for certain (`rule`: the tier, from 1), or why not (with the closest rows, if any).
#[derive(Clone, Debug, PartialEq)]
pub enum Certain<T> {
    Found {
        row: T,
        rule: usize,
    },
    Failed {
        reason: String,
        candidates: Option<Vec<Candidate>>,
    },
}

/// At most this many candidates go with a failed lookup.
pub const MAX_CANDIDATES: usize = 5;

/// The rows to show for a failed lookup, closest first: in the item's expansion, then with its number, then the rest
/// (stable within each group); at most `MAX_CANDIDATES`.
pub fn closest<T>(
    rows: &[&T],
    in_expansion: impl Fn(&T) -> bool,
    same_number: impl Fn(&T) -> bool,
    to_candidate: impl Fn(&T) -> Candidate,
) -> Vec<Candidate> {
    let score =
        |r: &T| (if in_expansion(r) { 2 } else { 0 }) + (if same_number(r) { 1 } else { 0 });
    let mut scored: Vec<(usize, usize, &T)> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (score(r), i, *r))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(MAX_CANDIDATES)
        .map(|(_, _, r)| to_candidate(r))
        .collect()
}

/// The only row of the first tier that has exactly one; else "several: ..." (the first tier with more) or "none found".
pub fn certain<T: Clone>(tiers: &[Vec<T>], expansion_of: impl Fn(&T) -> String) -> Certain<T> {
    for (i, tier) in tiers.iter().enumerate() {
        if let [only] = tier.as_slice() {
            return Certain::Found {
                row: only.clone(),
                rule: i + 1,
            };
        }
    }
    if let Some(several) = tiers.iter().find(|t| t.len() > 1) {
        let mut names: Vec<String> = Vec::new();
        for e in several.iter().map(&expansion_of) {
            if !names.contains(&e) {
                names.push(e);
            }
        }
        return Certain::Failed {
            reason: format!("several: {}", names.join(", ")),
            candidates: None,
        };
    }
    Certain::Failed {
        reason: "none found".into(),
        candidates: None,
    }
}

/// The ids a lookup learned for a listing, reported with its result (`Partial<ChangeResult>` of the extension).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Learned {
    pub cm_product_id: Option<i64>,
    pub ct_blueprint_id: Option<i64>,
    pub cm_expansion_name: Option<String>,
}

/// Adds what was learned to the ok results, never overwriting a field the result has.
pub fn with_learned(
    results: Vec<ChangeResult>,
    learned: &HashMap<i64, Learned>,
) -> Vec<ChangeResult> {
    results
        .into_iter()
        .map(|mut r| {
            if let (true, Some(extra)) = (r.ok, learned.get(&r.listing_id)) {
                if r.cm_product_id.is_none() {
                    r.cm_product_id = extra.cm_product_id;
                }
                if r.ct_blueprint_id.is_none() {
                    r.ct_blueprint_id = extra.ct_blueprint_id;
                }
                if r.cm_expansion_name.is_none() {
                    r.cm_expansion_name = extra.cm_expansion_name.clone();
                }
            }
            r
        })
        .collect()
}

/// The candidates of a failed lookup that has any (put into a failed result or a price issue), else `None`.
pub fn with_candidates(candidates: &Option<Vec<Candidate>>) -> Option<Vec<Candidate>> {
    candidates.clone().filter(|c| !c.is_empty())
}

/// One offer of a product on a market: condition and language are Ledger codes, price a decimal string ("1.50").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub seller: String,
    pub price: String,
    pub condition: String,
    pub language: String,
    pub foil: bool,
    /// Unused by `lowest_offer`; an agent may leave it out.
    #[serde(default)]
    pub quantity: i64,
}

/// What a listing is compared with: the same condition (not for sealed products), language and foil.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferWant {
    pub condition: String,
    pub language: String,
    pub foil: bool,
    pub sealed: bool,
}

/// The lowest price among the matching offers of the other sellers (seller names compared without letter case), and
/// how many such offers (rows, not copies) there are; none: no price, 0 offers.
pub fn lowest_offer(offers: &[Offer], want: &OfferWant, own_seller: &str) -> (Option<String>, i64) {
    let own = own_seller.trim().to_lowercase();
    let matches: Vec<&Offer> = offers
        .iter()
        .filter(|o| {
            o.seller.trim().to_lowercase() != own
                && (want.sealed || o.condition == want.condition)
                && o.language == want.language
                && o.foil == want.foil
        })
        .collect();
    let number = |s: &str| s.trim().parse::<f64>().unwrap_or(f64::NAN);
    let mut price: Option<&str> = None;
    for o in &matches {
        if price.is_none_or(|p| number(&o.price) < number(p)) {
            price = Some(&o.price);
        }
    }
    (price.map(str::to_owned), matches.len() as i64)
}

/// The count of `total` items, `known` of which came with their id and `found` were looked up now.
pub fn lookup_count(total: i64, known: i64, found: i64) -> LookupCount {
    LookupCount {
        known,
        found,
        missing: (total - known - found).max(0),
    }
}

pub fn add_lookups(a: Option<LookupCount>, b: Option<LookupCount>) -> Option<LookupCount> {
    match (a, b) {
        (None, b) => b,
        (a, None) => a,
        (Some(a), Some(b)) => Some(LookupCount {
            known: a.known + b.known,
            found: a.found + b.found,
            missing: a.missing + b.missing,
        }),
    }
}
