//! Pure: picks the Cardmarket product of a plan item from a product search or an expansion's bulk listing, only on a
//! certain match. Port of `cardmarket/lookup.ts`.

use super::format::{is_singles_path, CmBulkRow, CmExpansionOption, CmSearch, CmSearchRow};
use crate::sync::matching::{
    certain, closest, has_variant, norm_name, number_matches, same_rarity, Certain,
};
use crate::sync::types::{Candidate, PlanItem};

/// The displayed name without one trailing parenthetical: "Pikachu (JU 60)" -> "Pikachu".
// Only a trailing, un-nested "( ... )" is stripped; any other shape is kept and simply fails the name match (safe).
pub fn cm_base_name(displayed: &str) -> String {
    let t = displayed.trim_end();
    let stripped = match t.strip_suffix(')') {
        Some(inner) => match inner.rfind(['(', ')']) {
            Some(i) if inner[i..].starts_with('(') => &t[..i],
            _ => t,
        },
        None => t,
    };
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Why an item is never matched automatically on Cardmarket, or `None`.
pub fn cm_refusal(item: &PlanItem) -> Option<&'static str> {
    has_variant(item).then_some("variant")
}

/// The product of a plan item in a product search, only on a certain match: rows of the item's name (a version suffix
/// stripped), singles for cards and the rest for sealed; (1) in the learned expansion, (2) in the expansion named like
/// the set, (3) in an expansion whose name is the set's with more words after it, with the item's number, when no row is
/// in the expansion of the set's own name, (4) with the number anywhere when every row of the name has one (never sealed
/// or Yu-Gi-Oh!). A failure carries the closest rows.
pub fn pick_cm_product(item: &PlanItem, search: &CmSearch) -> Certain<CmSearchRow> {
    if let Some(refusal) = cm_refusal(item) {
        return Certain::Failed {
            reason: refusal.into(),
            candidates: None,
        };
    }
    if !search.complete {
        return Certain::Failed {
            reason: "too many results".into(),
            candidates: None,
        };
    }
    let sealed = item.kind == "sealed";
    let ygo = item.game == "yugioh";
    let name = norm_name(&item.name);
    let candidates: Vec<&CmSearchRow> = search
        .rows
        .iter()
        .filter(|r| {
            norm_name(&cm_base_name(&r.name)) == name
                && is_singles_path(&r.path) != sealed
                && (sealed || !ygo || same_rarity(&r.rarity, &item.rarity))
        })
        .collect();

    let numbered = |r: &CmSearchRow| number_matches(&item.game, &item.collector_number, &r.number);
    let tier = |in_expansion: &dyn Fn(&CmSearchRow) -> bool| -> Vec<CmSearchRow> {
        let rows: Vec<&CmSearchRow> = candidates
            .iter()
            .copied()
            .filter(|r| in_expansion(r))
            .collect();
        if sealed {
            return rows.into_iter().cloned().collect();
        }
        let matching: Vec<&CmSearchRow> = rows.iter().copied().filter(|r| numbered(r)).collect();
        if !matching.is_empty() {
            return matching.into_iter().cloned().collect();
        }
        match rows.as_slice() {
            [only] if only.number.is_empty() => vec![(*only).clone()],
            _ => Vec::new(),
        }
    };

    let learned = item.cm_expansion_name.as_deref();
    let set_name = norm_name(&item.set_name);
    // An expansion Cardmarket names with more words after the set's name ("Stardates" -> "Stardates Cards").
    let longer_name = |r: &CmSearchRow| {
        !set_name.is_empty() && norm_name(&r.expansion).starts_with(&format!("{set_name} "))
    };
    let mut tiers: Vec<Vec<CmSearchRow>> = vec![
        match learned.filter(|l| !l.is_empty()) {
            Some(l) => tier(&|r| r.expansion == l),
            None => Vec::new(),
        },
        if set_name.is_empty() {
            Vec::new()
        } else {
            tier(&|r| norm_name(&r.expansion) == set_name)
        },
        // Only when no row is in the expansion of the set's own name: "Dominaria" #215 never falls to "Dominaria United".
        if sealed
            || candidates
                .iter()
                .any(|r| norm_name(&r.expansion) == set_name)
        {
            Vec::new()
        } else {
            candidates
                .iter()
                .copied()
                .filter(|r| longer_name(r) && numbered(r))
                .cloned()
                .collect()
        },
    ];
    // Rule 4 only when every candidate has a number: the item could be a number-less row of another expansion.
    if !sealed && !ygo && candidates.iter().all(|r| !r.number.is_empty()) {
        tiers.push(
            candidates
                .iter()
                .copied()
                .filter(|r| numbered(r))
                .cloned()
                .collect(),
        );
    }
    let pick = certain(&tiers, |r| r.expansion.clone());
    let Certain::Failed { reason, .. } = pick else {
        return pick;
    };
    let in_expansion = |r: &CmSearchRow| {
        learned == Some(r.expansion.as_str())
            || norm_name(&r.expansion) == set_name
            || longer_name(r)
    };
    Certain::Failed {
        reason,
        candidates: Some(closest(&candidates, in_expansion, numbered, |r| {
            Candidate {
                name: r.name.clone(),
                expansion: r.expansion.clone(),
                number: r.number.clone(),
                id: Some(r.product_id),
            }
        })),
    }
}

/// The bulk listing's id of the item's expansion: the option named exactly as the learned Cardmarket expansion name,
/// else the one whose name is the set name; `None` when none, or several, match.
pub fn expansion_id_for(item: &PlanItem, options: &[CmExpansionOption]) -> Option<i64> {
    let learned: Vec<&CmExpansionOption> = match item.cm_expansion_name.as_deref() {
        Some(l) if !l.is_empty() => options.iter().filter(|o| o.name == l).collect(),
        _ => Vec::new(),
    };
    if let [only] = learned.as_slice() {
        return Some(only.id);
    }
    let set_name = norm_name(&item.set_name);
    let named: Vec<&CmExpansionOption> = if set_name.is_empty() {
        Vec::new()
    } else {
        options
            .iter()
            .filter(|o| norm_name(&o.name) == set_name)
            .collect()
    };
    match named.as_slice() {
        [only] => Some(only.id),
        _ => None,
    }
}

/// The name without Cardmarket's " (V.2)" suffix (for a name the expansion has several versions of), when it has one.
fn without_version(name: &str) -> Option<&str> {
    let t = name.trim_end().strip_suffix(')')?;
    let open = t.rfind('(')?;
    let digits = t[open + 1..].strip_prefix(['v', 'V'])?.strip_prefix('.')?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
        .then(|| name[..open].trim_end())
}

/// The expansions Cardmarket keeps beside an expansion ("<name>: Extras", "<name>: Promos", ...), by id.
pub fn sibling_expansion_ids(expansion_name: &str, options: &[CmExpansionOption]) -> Vec<i64> {
    let prefix = format!("{expansion_name}: ");
    options
        .iter()
        .filter(|o| o.name.starts_with(&prefix))
        .map(|o| o.id)
        .collect()
}

/// The product of a card in its expansion's bulk listing rows, only when certain: exactly one row has the card's name,
/// the expansion has no versions of it ("Name (V.n)" rows), its rarity is the card's (when both are known), and no
/// sibling expansion (Extras, Promos: `sibling_rows`) has that name: a borderless or showcase printing without a
/// variant lives there under the same name. Never for a sealed product or a variant (those go through the search,
/// which shows the collector number).
pub fn pick_cm_bulk_product(
    item: &PlanItem,
    rows: &[CmBulkRow],
    sibling_rows: &[CmBulkRow],
) -> Option<CmBulkRow> {
    if item.kind == "sealed" || cm_refusal(item).is_some() {
        return None;
    }
    let name = norm_name(&item.name);
    let base_name = |r: &CmBulkRow| norm_name(without_version(&r.name).unwrap_or(&r.name));
    if rows
        .iter()
        .any(|r| without_version(&r.name).is_some() && base_name(r) == name)
    {
        return None;
    }
    if sibling_rows.iter().any(|r| base_name(r) == name) {
        return None;
    }
    let same: Vec<&CmBulkRow> = rows.iter().filter(|r| norm_name(&r.name) == name).collect();
    let [only] = same.as_slice() else {
        return None;
    };
    if !item.rarity.is_empty()
        && !only.rarity.is_empty()
        && norm_name(&item.rarity) != norm_name(&only.rarity)
    {
        return None;
    }
    Some((*only).clone())
}
