//! Pure: which CardTrader blueprints are a plan item's printing. Port of `cardtrader/lookup.ts`.

use super::format::CtBlueprint;
use crate::sync::matching::{
    certain, closest, has_variant, norm_name, number_key, number_matches, same_rarity, Certain,
};
use crate::sync::types::{Candidate, PlanItem};

/// Separators between a blueprint's card name and the rest of its display name ("Pikachu - 30th ... | 58/102").
const SEPARATORS: [&str; 2] = [" - ", " | "];

/// The rest of a blueprint's display name after the item's name: "" when the display name is the name, the text after
/// the name and " - " or " | " otherwise; `None` when the row is not that name. Names compared with `norm_name`; the
/// rest is normalized too.
pub fn ct_name_rest(display_name: &str, item_name: &str) -> Option<String> {
    let row = norm_name(display_name);
    let name = norm_name(item_name);
    if name.is_empty() {
        return None;
    }
    if row == name {
        return Some(String::new());
    }
    for sep in SEPARATORS {
        if let Some(rest) = row
            .strip_prefix(name.as_str())
            .and_then(|r| r.strip_prefix(sep))
        {
            return Some(rest.trim().to_owned());
        }
    }
    None
}

pub fn ct_name_matches(display_name: &str, item_name: &str) -> bool {
    ct_name_rest(display_name, item_name).is_some()
}

/// The display names a blueprint can be matched by: the whole name and each prefix before a separator (normalized). A
/// row matches an item's name exactly when that name is one of these.
pub fn ct_name_keys(display_name: &str) -> Vec<String> {
    let row = norm_name(display_name);
    let mut keys = vec![row.clone()];
    for (i, _) in row.char_indices() {
        if SEPARATORS.iter().any(|sep| row[i..].starts_with(sep)) {
            keys.push(row[..i].to_owned());
        }
    }
    keys
}

/// A CardTrader collector number as a plain number: the part before "/", after the last space ("065/202" -> "065",
/// "TEU 33" -> "33").
pub fn ct_number(cn: Option<&str>) -> String {
    let head = cn.unwrap_or("").split('/').next().unwrap_or("").trim();
    match head.rfind(' ') {
        Some(i) => head[i + 1..].to_owned(),
        None => head.to_owned(),
    }
}

fn segments(rest: &str) -> Vec<&str> {
    rest.split(" - ")
        .flat_map(|s| s.split(" | "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Is the row the plain printing of the item's name: nothing after the name, or only its own collector number as one
/// token ("Pikachu - 65/202"); for Yu-Gi-Oh! a segment equal to the item's rarity is allowed too. Stamps, promos and
/// other extras are variants, never plain.
pub fn is_plain_ct_row(row: &CtBlueprint, item: &PlanItem) -> bool {
    let Some(rest) = ct_name_rest(&row.n, &item.name) else {
        return false;
    };
    let extra: Vec<&str> = segments(&rest)
        .into_iter()
        .filter(|s| !(item.game == "yugioh" && same_rarity(s, &item.rarity)))
        .collect();
    let [only] = extra.as_slice() else {
        return extra.is_empty();
    };
    if only.chars().any(char::is_whitespace) {
        return false;
    }
    let own = number_key(&ct_number(row.cn.as_deref()));
    !own.is_empty() && number_key(&ct_number(Some(only))) == own
}

/// The blueprint of a plan item, only on a certain match. Cards: rows of the game's singles categories, plain, with the
/// item's number; (a) in the expansion whose code is the item's set code, (b) in the expansion named like the item's
/// set; then (c) any row of the name with the item's number, whatever follows the name, in the expansion of the item's
/// set code or its collectors' one ("c" + code) — only for Magic, never for a variant; (d) plain with the number
/// anywhere — only when no row of the name is in the item's expansion and never for Yu-Gi-Oh!. Sealed: rows outside
/// the singles categories, by name and expansion (a, b) only. A failure carries the closest rows of the name.
pub fn pick_ct_blueprint(
    item: &PlanItem,
    rows: &[CtBlueprint],
    singles: &[i64],
) -> Certain<CtBlueprint> {
    let sealed = item.kind == "sealed";
    if !sealed && singles.is_empty() {
        return Certain::Failed {
            reason: "singles category unknown".into(),
            candidates: None,
        };
    }
    let named: Vec<&CtBlueprint> = rows
        .iter()
        .filter(|r| singles.contains(&r.c) != sealed && ct_name_matches(&r.n, &item.name))
        .collect();
    let code = item.set_code.trim().to_lowercase();
    let set_name = norm_name(&item.set_name);
    let xx = |r: &CtBlueprint| r.xx.clone().unwrap_or_default().to_lowercase();
    let by_code = |r: &CtBlueprint| !code.is_empty() && xx(r) == code;
    let by_collectors = |r: &CtBlueprint| !code.is_empty() && xx(r) == format!("c{code}");
    let by_name = |r: &CtBlueprint| {
        !set_name.is_empty() && norm_name(r.x.as_deref().unwrap_or("")) == set_name
    };
    let label = |r: &CtBlueprint| r.x.clone().or_else(|| r.xx.clone()).unwrap_or_default();
    let numbered = |r: &CtBlueprint| {
        number_matches(
            &item.game,
            &item.collector_number,
            &ct_number(r.cn.as_deref()),
        )
    };
    let with_candidates = |pick: Certain<CtBlueprint>| match pick {
        Certain::Failed { reason, .. } => Certain::Failed {
            reason,
            candidates: Some(closest(
                &named,
                |r| by_code(r) || by_collectors(r) || by_name(r),
                numbered,
                |r| Candidate {
                    name: r.n.clone(),
                    expansion: label(r),
                    number: r.cn.clone().unwrap_or_default(),
                    id: Some(r.rid),
                },
            )),
        },
        found => found,
    };
    let owned = |v: Vec<&CtBlueprint>| v.into_iter().cloned().collect::<Vec<_>>();
    if sealed {
        let tiers = [
            owned(named.iter().copied().filter(|r| by_code(r)).collect()),
            owned(named.iter().copied().filter(|r| by_name(r)).collect()),
        ];
        return with_candidates(certain(&tiers, label));
    }

    let candidates: Vec<&CtBlueprint> = named
        .iter()
        .copied()
        .filter(|r| is_plain_ct_row(r, item) && numbered(r))
        .collect();
    let mut tiers = vec![
        owned(candidates.iter().copied().filter(|r| by_code(r)).collect()),
        owned(candidates.iter().copied().filter(|r| by_name(r)).collect()),
    ];
    let unique_numbers = item.game == "mtg" && !has_variant(item);
    tiers.push(if unique_numbers {
        owned(
            named
                .iter()
                .copied()
                .filter(|r| numbered(r) && (by_code(r) || by_collectors(r)))
                .collect(),
        )
    } else {
        Vec::new()
    });
    if item.game != "yugioh" && !named.iter().any(|r| by_code(r) || by_name(r)) {
        tiers.push(owned(candidates));
    }
    with_candidates(certain(&tiers, label))
}
