//! Pairs our Magic rows with CardTrader blueprints, strictly: a row is linked only when its set has one confident
//! CardTrader expansion and exactly one blueprint of that expansion has its number and its name (and, among several,
//! its variant). CardTrader splits a Scryfall set in several expansions (`places`), and a lone candidate is taken
//! whatever its treatment words, a Scryfall number being one printing. A wrong link is worse than none: anything
//! else stays unlinked, with the reason.

use std::collections::{HashMap, HashSet};

use super::cardtrader::Blueprint;
use super::{CardSet, Row};
use crate::text::{norm, normalize_number, words};

pub const NO_EXPANSION: &str = "no expansion";
pub const NO_NUMBER: &str = "no number";
pub const NAME_MISMATCH: &str = "name mismatch";
pub const AMBIGUOUS: &str = "ambiguous";
pub const SHARED: &str = "shared blueprint";
pub const TWIN: &str = "foil twin";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchResult {
    /// Row id -> blueprint id.
    pub links: HashMap<String, i64>,
    /// Row id -> the reason it has no link.
    pub unmatched: HashMap<String, &'static str>,
    /// Foil twin row id -> the row whose blueprint it shares.
    pub twins: HashMap<String, String>,
}

/// The collector number both sides are compared on: "218/165" -> "218", "TG01" -> "TG1", "LAVD-ENS23" -> "S23".
pub fn number_key(value: &str) -> String {
    let mut value = value.split('/').next().unwrap_or("");
    if let Some((_, last)) = value.rsplit_once('-') {
        value = strip_region(last);
    }
    strip_section_zeros(&normalize_number(value))
}

/// Removes a region code ("EN" of "ENS23", "E" of "E062") that is not a section: one or two letters followed by
/// an optional letter and a digit.
fn strip_region(s: &str) -> &str {
    let b = s.as_bytes();
    let letters = b.iter().take_while(|c| c.is_ascii_alphabetic()).count();
    for k in (1..=letters.min(2)).rev() {
        let rest = &b[k..];
        let digit_next = rest.first().is_some_and(u8::is_ascii_digit);
        let letter_digit = rest.first().is_some_and(u8::is_ascii_alphabetic)
            && rest.get(1).is_some_and(u8::is_ascii_digit);
        if digit_next || letter_digit {
            return &s[k..];
        }
    }
    s
}

/// "SV001" -> "SV1": zeros after the upper case letters, as long as a digit follows.
fn strip_section_zeros(s: &str) -> String {
    let b = s.as_bytes();
    let letters = b.iter().take_while(|c| c.is_ascii_uppercase()).count();
    if letters == 0 {
        return s.to_owned();
    }
    let zeros = b[letters..].iter().take_while(|c| **c == b'0').count();
    let followed = b.get(letters + zeros).is_some_and(u8::is_ascii_digit);
    let strip = if followed {
        zeros
    } else {
        zeros.saturating_sub(1)
    };
    format!("{}{}", &s[..letters], &s[letters + strip..])
}

/// Our set code -> CardTrader expansion code: the one expansion with the same normalized name, else the same code
/// (case-insensitive). The name goes before the code because a code can name another set. Several expansions with
/// the name: the code decides, else none.
fn expansions(sets: &[CardSet], blueprints: &[Blueprint]) -> HashMap<String, String> {
    let mut codes: HashMap<String, &str> = HashMap::new();
    let mut by_name: HashMap<String, HashSet<&str>> = HashMap::new();
    for bp in blueprints.iter().filter(|bp| !bp.expansion_code.is_empty()) {
        codes.insert(bp.expansion_code.to_lowercase(), &bp.expansion_code);
        by_name
            .entry(norm(&bp.expansion_name))
            .or_default()
            .insert(&bp.expansion_code);
    }
    let mut result = HashMap::new();
    for set in sets {
        let key = norm(&set.name);
        let named = if key.is_empty() {
            None
        } else {
            by_name.get(&key)
        };
        match named {
            Some(n) if n.len() == 1 => {
                result.insert(set.code.clone(), (*n.iter().next().unwrap()).to_owned());
            }
            _ => {
                if let Some(code) = codes.get(&set.code.to_lowercase()) {
                    result.insert(set.code.clone(), (*code).to_owned());
                }
            }
        }
    }
    result
}

/// Our variant words, the ones CardTrader spells out in words included.
fn variant_words(row: &Row) -> HashSet<String> {
    let mut out = HashSet::new();
    for word in row.variant.split('-').filter(|w| !w.is_empty()) {
        match word {
            "altart" => out.extend(["alternate".to_owned(), "art".to_owned()]),
            "collectors" => out.extend(["collector".to_owned(), "s".to_owned()]),
            _ => {
                out.insert(word.to_owned());
            }
        }
    }
    out
}

/// Whether the blueprint's base name (before " | ") starts with the normalized row name `name` and that name ends
/// on one of its word boundaries: "Nami" names "Nami - Parallel" but not "Namiko".
fn names_it(name: &str, blueprint: &Blueprint) -> bool {
    let base = blueprint.name.split(" | ").next().unwrap_or("");
    let mut taken = String::new();
    for word in words(base) {
        taken.push_str(&word);
        if taken == name {
            return true;
        }
        if !name.starts_with(&taken) {
            return false;
        }
    }
    false
}

/// The blueprint's words beyond the row's name: the rest of the name before " | " and all after it, without
/// digit-only words, without the words of its expansion code and without the row's rarity words (a rarity is not a
/// variant); the row's variant words are always kept.
fn suffix_words(row: &Row, blueprint: &Blueprint) -> HashSet<String> {
    let (base, extra) = match blueprint.name.split_once(" | ") {
        Some((b, e)) => (b, e),
        None => (blueprint.name.as_str(), ""),
    };
    let mut base_words = words(base);
    let length = norm(&row.name).len();
    let mut taken = 0;
    while !base_words.is_empty() && taken < length {
        let first = base_words.remove(0);
        taken += first.len();
        if taken > length {
            // The row's name ends inside this word: its rest is a suffix word.
            base_words.insert(0, first[first.len() - (taken - length)..].to_owned());
        }
    }
    let variant = variant_words(row);
    let drop: HashSet<String> = words(&row.rarity)
        .into_iter()
        .chain(words(&blueprint.expansion_code))
        .filter(|w| !variant.contains(w))
        .collect();
    base_words
        .into_iter()
        .chain(words(extra))
        .filter(|w| !w.bytes().all(|c| c.is_ascii_digit()) && !drop.contains(w))
        .collect()
}

/// `(\d+)([sp])` as a whole: the digits and the letter.
fn lettered(number: &str) -> Option<(&str, char)> {
    let digits = number.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &number[digits..];
    if digits > 0 && (rest == "s" || rest == "p") {
        Some((&number[..digits], rest.chars().next().unwrap()))
    } else {
        None
    }
}

/// The (expansion, number key) pairs where the row's blueprint can be, in order: the first one with blueprints is
/// used. CardTrader splits a Scryfall set; its showcase/borderless numbers are in "c<code>" (Collectors), its deck
/// cards in "d<code>"; a Scryfall promo number "172s" (prerelease) is "172" in "pre<code>" (of the main set: "psnc"
/// -> "presnc"), "172p" (promo pack) is "172" in the same expansion, unless that expansion has "172s"/"172p"
/// itself or our set has a row "172" too (that blueprint is the row's). `numbers`: our (set code, number) pairs.
fn places(
    row: &Row,
    expansion: &str,
    codes: &HashSet<&str>,
    numbers: &HashSet<(&str, &str)>,
) -> Vec<(String, String)> {
    let key = number_key(&row.number);
    if key.is_empty() {
        return vec![(expansion.to_owned(), key)];
    }
    if let Some((number, letter)) = lettered(&row.number) {
        let main = match expansion.strip_prefix('p') {
            Some(rest) if codes.contains(rest) => rest,
            _ => expansion,
        };
        if letter == 's' {
            return vec![
                (expansion.to_owned(), key),
                (format!("pre{main}"), number_key(number)),
            ];
        }
        if numbers.contains(&(row.set_code.as_str(), number)) {
            return vec![(expansion.to_owned(), key)];
        }
        return vec![
            (expansion.to_owned(), key),
            (expansion.to_owned(), number_key(number)),
        ];
    }
    vec![
        (expansion.to_owned(), key.clone()),
        (format!("c{expansion}"), key.clone()),
        (format!("d{expansion}"), key),
    ]
}

/// CardTrader sells a plain foil under the blueprint of the card, so Scryfall's foil-only "101★" or "365z" without a
/// blueprint of its own shares the one of "101" of its set and name.
fn foil_twins(rows: &[Row], unmatched: &HashMap<String, &'static str>) -> HashMap<String, String> {
    let plain: HashMap<(&str, &str, &str), &str> = rows
        .iter()
        .filter(|r| r.kind == "card")
        .map(|r| {
            (
                (r.set_code.as_str(), r.number.as_str(), r.name.as_str()),
                r.id.as_str(),
            )
        })
        .collect();
    let mut twins = HashMap::new();
    for row in rows {
        let Some(base_number) = row
            .number
            .strip_suffix(['★', 'z'])
            .filter(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        else {
            continue;
        };
        if unmatched.get(&row.id) == Some(&NO_NUMBER)
            && !row.finishes.iter().any(|f| f == "nonfoil")
        {
            if let Some(base) = plain.get(&(row.set_code.as_str(), base_number, row.name.as_str()))
            {
                twins.insert(row.id.clone(), (*base).to_owned());
            }
        }
    }
    twins
}

/// The one blueprint of `candidates` that is the row's printing, or None. A lone candidate of a row without variant
/// is taken whatever its words; a row with a variant needs a blueprint naming it, even a single one.
fn pick<'a>(row: &Row, candidates: &[&'a Blueprint]) -> Option<&'a Blueprint> {
    if row.variant.is_empty() && candidates.len() == 1 {
        return Some(candidates[0]);
    }
    let fits: Vec<&Blueprint> = if row.variant.is_empty() {
        candidates
            .iter()
            .copied()
            .filter(|bp| suffix_words(row, bp).is_empty())
            .collect()
    } else {
        let wanted = variant_words(row);
        let fits: Vec<&Blueprint> = candidates
            .iter()
            .copied()
            .filter(|bp| wanted.is_subset(&suffix_words(row, bp)))
            .collect();
        let exact: Vec<&Blueprint> = fits
            .iter()
            .copied()
            .filter(|bp| suffix_words(row, bp) == wanted)
            .collect();
        let plain: Vec<&Blueprint> = fits
            .iter()
            .copied()
            .filter(|bp| !bp.number.is_empty() && bp.number.bytes().all(|c| c.is_ascii_digit()))
            .collect();
        if exact.len() == 1 {
            exact
        } else if plain.len() == 1 {
            plain
        } else {
            fits
        }
    };
    if fits.len() == 1 {
        Some(fits[0])
    } else {
        None
    }
}

/// Links each card row (sealed rows are ignored) to its blueprint, or records why not. A blueprint chosen by two or
/// more rows is linked to none of them. A foil twin is recorded in `twins` (and as unmatched "foil twin").
pub fn match_rows(rows: &[Row], sets: &[CardSet], blueprints: &[Blueprint]) -> MatchResult {
    let expansions = expansions(sets, blueprints);
    let mut by_number: HashMap<(String, String), Vec<&Blueprint>> = HashMap::new();
    for bp in blueprints {
        let key = number_key(&bp.number);
        if !bp.expansion_code.is_empty() && !key.is_empty() {
            by_number
                .entry((bp.expansion_code.clone(), key))
                .or_default()
                .push(bp);
        }
    }
    let codes: HashSet<&str> = blueprints
        .iter()
        .map(|bp| bp.expansion_code.as_str())
        .filter(|c| !c.is_empty())
        .collect();
    let numbers: HashSet<(&str, &str)> = rows
        .iter()
        .map(|r| (r.set_code.as_str(), r.number.as_str()))
        .collect();
    let mut chosen: Vec<(&str, i64)> = Vec::new();
    let mut unmatched: HashMap<String, &'static str> = HashMap::new();
    for row in rows.iter().filter(|r| r.kind == "card") {
        let Some(expansion) = expansions.get(&row.set_code) else {
            unmatched.insert(row.id.clone(), NO_EXPANSION);
            continue;
        };
        let same_number = places(row, expansion, &codes, &numbers)
            .into_iter()
            .filter(|(_, key)| !key.is_empty())
            .find_map(|place| by_number.get(&place));
        let Some(same_number) = same_number else {
            unmatched.insert(row.id.clone(), NO_NUMBER);
            continue;
        };
        // A double-faced card ("A // B") is named by its front face on CardTrader.
        let front = row.name.split(" // ").next().unwrap_or("");
        let names: Vec<String> = [norm(&row.name), norm(front)]
            .into_iter()
            .filter(|n| !n.is_empty())
            .collect();
        let candidates: Vec<&Blueprint> = same_number
            .iter()
            .copied()
            .filter(|bp| names.iter().any(|n| names_it(n, bp)))
            .collect();
        if candidates.is_empty() {
            unmatched.insert(row.id.clone(), NAME_MISMATCH);
            continue;
        }
        match pick(row, &candidates) {
            Some(bp) => chosen.push((row.id.as_str(), bp.id)),
            None => {
                unmatched.insert(row.id.clone(), AMBIGUOUS);
            }
        }
    }
    let mut claims: HashMap<i64, Vec<&str>> = HashMap::new();
    for (row_id, blueprint_id) in chosen {
        claims.entry(blueprint_id).or_default().push(row_id);
    }
    let mut links = HashMap::new();
    for (blueprint_id, row_ids) in claims {
        if let [only] = row_ids[..] {
            links.insert(only.to_owned(), blueprint_id);
        } else {
            for id in row_ids {
                unmatched.insert(id.to_owned(), SHARED);
            }
        }
    }
    let twins = foil_twins(rows, &unmatched);
    for id in twins.keys() {
        unmatched.insert(id.clone(), TWIN);
    }
    MatchResult {
        links,
        unmatched,
        twins,
    }
}
