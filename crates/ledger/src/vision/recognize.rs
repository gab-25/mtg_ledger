//! Recognition, as `cardledger_vision/match.py`: nearest search in an index, the decision rules, and the
//! recognition of a photo (every outline hashed both ways up, the nearest refined, thresholds against a photo
//! that convinces of nothing).
//!
//! Synchronous and CPU-bound: callers on an async runtime run it on a blocking thread.

use std::collections::HashMap;

use image::RgbImage;
use serde::Serialize;

use super::detect::{portrait, quads, warp, Quad};
use super::images::{decode_color, resize_area};
use super::index::Index;
use super::phash::{hash_card, CARD_SIZE};

pub const MAX_CANDIDATES: usize = 5;
const REFINE_STEPS: [f64; 5] = [-0.03, -0.015, 0.015, 0.03, 0.05];
const REFINE_PASSES: usize = 2;
const REFINE_SIZE: (u32, u32) = (122, 170);
const SEARCH_SIZE: (u32, u32) = (183, 255);
const SEARCH_HEIGHT: f64 = 480.0;
const SURE_DISTANCE: f64 = 40.0;
const REFINED_OUTLINES: usize = 4;
const FRAME_GROWTH: [f64; 4] = [1.04, 1.08, 1.12, 1.16];
const NO_OUTLINE_MAX: u32 = 56;

/// What the recognition answers, serialised in lowercase as `cardledger_vision` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeKind {
    Ok,
    Ambiguous,
    NotFound,
    NoCard,
}

impl OutcomeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OutcomeKind::Ok => "ok",
            OutcomeKind::Ambiguous => "ambiguous",
            OutcomeKind::NotFound => "not_found",
            OutcomeKind::NoCard => "no_card",
        }
    }
}

/// The answer: `product_id` is set only with `Ok`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub outcome: OutcomeKind,
    pub product_id: Option<String>,
    pub candidates: Vec<String>,
}

impl Outcome {
    fn new(outcome: OutcomeKind, product_id: Option<String>, candidates: Vec<String>) -> Outcome {
        Outcome {
            outcome,
            product_id,
            candidates,
        }
    }

    fn no_card() -> Outcome {
        Outcome::new(OutcomeKind::NoCard, None, Vec::new())
    }
}

/// Python's `str.casefold` for the cases that occur in card names (lowercase, sharp s folded).
fn casefold(s: &str) -> String {
    s.to_lowercase().replace('\u{df}', "ss")
}

fn name_key(name: &str) -> String {
    let first = name.trim().split(" // ").next().unwrap_or("");
    casefold(first.trim())
}

fn norm_number(number: &str) -> String {
    let n = number.trim();
    let stripped = n.trim_start_matches('0').to_uppercase();
    if !stripped.is_empty() {
        stripped
    } else if n.is_empty() {
        String::new()
    } else {
        "0".to_string()
    }
}

fn set_key(set_code: &str) -> String {
    casefold(set_code.trim())
}

/// An integer id per distinct value, and the value -> id map.
fn codes(values: impl Iterator<Item = String>) -> (Vec<u32>, HashMap<String, u32>) {
    let mut ids: HashMap<String, u32> = HashMap::new();
    let out = values
        .map(|v| {
            let next = ids.len() as u32;
            *ids.entry(v).or_insert(next)
        })
        .collect();
    (out, ids)
}

/// The normalized keys of every entry, as integer codes; built once per loaded index (see `Index::match_keys`).
#[derive(Clone, Debug)]
pub struct MatchKeys {
    names: Vec<u32>,
    numbers: Vec<u32>,
    sets: Vec<u32>,
    set_ids: HashMap<String, u32>,
    hashed: usize,
}

impl MatchKeys {
    fn new(index: &Index) -> MatchKeys {
        let (names, _) = codes(index.names.iter().map(|n| name_key(n)));
        let (numbers, _) = codes(index.numbers.iter().map(|n| norm_number(n)));
        let (sets, set_ids) = codes(index.sets.iter().map(|s| set_key(s)));
        MatchKeys {
            names,
            numbers,
            sets,
            set_ids,
            hashed: index.has_hash.iter().filter(|&&h| h).count(),
        }
    }
}

fn keys(index: &Index) -> &MatchKeys {
    index.match_keys.get_or_init(|| MatchKeys::new(index))
}

/// Hamming distance of two hashes, a 64-bit word at a time.
#[inline]
fn ham(a: &[u8; 32], b: &[u8; 32]) -> u32 {
    let (a, b) = (a.as_chunks::<8>().0, b.as_chunks::<8>().0);
    (0..4)
        .map(|i| (u64::from_ne_bytes(a[i]) ^ u64::from_ne_bytes(b[i])).count_ones())
        .sum()
}

/// The Hamming distance to every entry, `None` for the entries without a hash.
pub fn distances(h: &[u8; 32], index: &Index) -> Vec<Option<u32>> {
    index
        .hashes
        .iter()
        .zip(&index.has_hash)
        .map(|(e, &has)| has.then(|| ham(h, e)))
        .collect()
}

/// The distance to the nearest entry with a hash, `None` when there is none; no allocation.
pub fn min_distance(h: &[u8; 32], index: &Index) -> Option<u32> {
    index
        .hashes
        .iter()
        .zip(&index.has_hash)
        .filter(|(_, &has)| has)
        .map(|(e, _)| ham(h, e))
        .min()
}

/// The distances as numpy holds them: infinite where there is no hash.
fn dist_f(h: &[u8; 32], index: &Index) -> Vec<f64> {
    index
        .hashes
        .iter()
        .zip(&index.has_hash)
        .map(|(e, &has)| if has { ham(h, e) as f64 } else { f64::INFINITY })
        .collect()
}

/// `min_distance` as numpy's `d.min()`: infinite when no entry has a hash.
fn min_f(h: &[u8; 32], index: &Index) -> f64 {
    min_distance(h, index).map_or(f64::INFINITY, f64::from)
}

/// `rows` by distance, ties by position.
fn sorted(mut rows: Vec<usize>, d: &[f64]) -> Vec<usize> {
    rows.sort_by(|&a, &b| d[a].total_cmp(&d[b]).then(a.cmp(&b)));
    rows
}

/// Up to `k` finite rows of `d`, nearest first (ties by position).
fn nearest(d: &[f64], k: usize) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..d.len()).filter(|&i| d[i].is_finite()).collect();
    let cmp = |a: &usize, b: &usize| d[*a].total_cmp(&d[*b]).then(a.cmp(b));
    if k < rows.len() {
        if k == 0 {
            return Vec::new();
        }
        rows.select_nth_unstable_by(k - 1, cmp);
        rows.truncate(k);
    }
    rows.sort_by(cmp);
    rows
}

/// The ids of `rows`, each once, at most `MAX_CANDIDATES`.
fn ids(index: &Index, rows: &[usize]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for &i in rows {
        let pid = &index.ids[i];
        if !out.contains(pid) {
            out.push(pid.clone());
        }
        if out.len() == MAX_CANDIDATES {
            break;
        }
    }
    out
}

/// The nearest row of each of the `count` nearest names in `d`.
fn next_names(d: &[f64], names: &[u32], count: usize) -> Vec<usize> {
    let mut k = 64;
    loop {
        let rows = nearest(d, k);
        let mut out = Vec::new();
        let mut seen: Vec<u32> = Vec::new();
        for &i in &rows {
            if !seen.contains(&names[i]) {
                seen.push(names[i]);
                out.push(i);
                if out.len() == count {
                    return out;
                }
            }
        }
        if rows.len() < k {
            return out;
        }
        k *= 4;
    }
}

/// Recognize a card from its hash (see `hash_card`).
pub fn recognize_hash(h: &[u8; 32], index: &Index, lock: Option<&str>) -> Outcome {
    decide(&dist_f(h, index), index, lock)
}

/// The decision rules on the distances `d` to every entry of `index` (infinite where there is no hash).
fn decide(d: &[f64], index: &Index, lock: Option<&str>) -> Outcome {
    let t = index.header.thresholds;
    let keys = keys(index);

    // Rule 1: nothing close enough.
    if keys.hashed == 0 {
        return Outcome::new(OutcomeKind::NotFound, None, Vec::new());
    }
    let mut best = 0;
    for i in 1..d.len() {
        if d[i] < d[best] {
            best = i;
        }
    }
    if d[best] > t.identity_max as f64 {
        return Outcome::new(
            OutcomeKind::NotFound,
            None,
            ids(index, &nearest(d, MAX_CANDIDATES)),
        );
    }

    // Rule 2: is the name certain?
    let name = keys.names[best];
    let same: Vec<bool> = keys.names.iter().map(|&n| n == name).collect();
    let d_others: Vec<f64> = d
        .iter()
        .zip(&same)
        .map(|(&v, &s)| if s { f64::INFINITY } else { v })
        .collect();
    let min_others = d_others.iter().copied().fold(f64::INFINITY, f64::min);
    let identity_sure = min_others - d[best] >= t.name_gap as f64;

    // Rule 3: printings of that name, narrowed by the lock if it matches any.
    let same_name: Vec<usize> = (0..d.len()).filter(|&i| same[i]).collect();
    let mut printings = sorted(same_name, d);
    let mut outside: Vec<usize> = Vec::new();
    let mut locked = false;
    if let Some(&lock_id) = lock.and_then(|l| keys.set_ids.get(&set_key(l))) {
        let in_lock: Vec<usize> = printings
            .iter()
            .copied()
            .filter(|&i| keys.sets[i] == lock_id)
            .collect();
        if !in_lock.is_empty() {
            outside = printings
                .iter()
                .copied()
                .filter(|&i| keys.sets[i] != lock_id)
                .collect();
            printings = in_lock;
            locked = true;
        }
    }

    // Rule 4: one printing clearly nearer than every other, all of which have an image.
    let mut pick = None;
    let (first, rest) = (printings[0], &printings[1..]);
    if d[first].is_finite()
        && rest.iter().all(|&i| index.has_hash[i])
        && (rest.is_empty() || d[rest[0]] - d[first] >= t.printing_gap as f64)
    {
        pick = Some(first);
    }

    // Lock guard: a printing outside the lock clearly nearer than the pick.
    if let Some(p) = pick {
        if locked && !outside.is_empty() && d[p] - d[outside[0]] >= t.printing_gap as f64 {
            pick = None;
        }
    }
    printings.extend(outside);

    // Rule 5: a twin (same number in another set, or the same image) blocks certainty.
    if let (Some(p), false) = (pick, locked) {
        for &i in &printings {
            if i == p {
                continue;
            }
            let same_number = keys.numbers[i] == keys.numbers[p] && keys.sets[i] != keys.sets[p];
            let same_image = index.has_hash[i] && index.hashes[i] == index.hashes[p];
            if same_number || same_image {
                pick = None;
                break;
            }
        }
    }

    // Rule 6: name not certain.
    if !identity_sure {
        let mut rows: Vec<usize> = printings.iter().copied().take(3).collect();
        rows.extend(next_names(&d_others, &keys.names, 2));
        return Outcome::new(OutcomeKind::Ambiguous, None, ids(index, &rows));
    }

    if let Some(p) = pick {
        let mut rows = vec![p];
        rows.extend(printings.iter().copied().filter(|&i| i != p));
        let candidates = ids(index, &rows);
        // Rule 7: a confirm-only index never answers "ok".
        if index.header.confirm_only {
            return Outcome::new(OutcomeKind::Ambiguous, None, candidates);
        }
        // Rule 8.
        return Outcome::new(OutcomeKind::Ok, Some(index.ids[p].clone()), candidates);
    }
    Outcome::new(OutcomeKind::Ambiguous, None, ids(index, &printings))
}

fn mul(q: &Quad, s: f32) -> Quad {
    q.map(|p| [p[0] * s, p[1] * s])
}

fn div(q: &Quad, s: f32) -> Quad {
    q.map(|p| [p[0] / s, p[1] / s])
}

/// The quad upside down (`np.roll(quad, 2, axis=0)`).
fn flipped(q: &Quad) -> Quad {
    [q[2], q[3], q[0], q[1]]
}

fn mean(q: &Quad) -> [f32; 2] {
    let mut s = q[0];
    for p in &q[1..] {
        s[0] += p[0];
        s[1] += p[1];
    }
    [s[0] / 4.0, s[1] / 4.0]
}

fn norm(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

/// The whole photo as an outline, when it has a card's proportions.
fn frame_quad(image: &RgbImage) -> Option<Quad> {
    let (w, h) = ((image.width() - 1) as f32, (image.height() - 1) as f32);
    portrait(&[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]])
}

/// The whole photo, and the photo grown around its centre.
fn frame_outlines(frame: &Quad) -> Vec<Quad> {
    let c = mean(frame);
    let mut out = vec![*frame];
    for g in FRAME_GROWTH {
        let g = g as f32;
        out.push(frame.map(|p| [c[0] + (p[0] - c[0]) * g, c[1] + (p[1] - c[1]) * g]));
    }
    out
}

fn hash_at(image: &RgbImage, quad: &Quad, size: (u32, u32)) -> [u8; 32] {
    hash_card(&warp(image, quad, size))
}

/// `quad` with one side moved outward (frac > 0) or inward, by frac of the card's size across that side.
fn moved(quad: &Quad, side: usize, frac: f64) -> Quad {
    let (a, b) = (side, (side + 1) % 4);
    let centre = mean(quad);
    let dir = [quad[b][0] - quad[a][0], quad[b][1] - quad[a][1]];
    let len = norm(dir).max(1e-6);
    let mut normal = [-dir[1] / len, dir[0] / len];
    let mid = [
        (quad[a][0] + quad[b][0]) / 2.0 - centre[0],
        (quad[a][1] + quad[b][1]) / 2.0 - centre[1],
    ];
    if mid[0] * normal[0] + mid[1] * normal[1] < 0.0 {
        normal = [-normal[0], -normal[1]];
    }
    let c = quad[(side + 3) % 4];
    let e = quad[(side + 2) % 4];
    let across = (norm([c[0] - quad[a][0], c[1] - quad[a][1]])
        + norm([e[0] - quad[b][0], e[1] - quad[b][1]]))
        / 2.0;
    let f = frac as f32;
    let mut out = *quad;
    for i in [a, b] {
        out[i] = [
            quad[i][0] + normal[0] * f * across,
            quad[i][1] + normal[1] * f * across,
        ];
    }
    out
}

/// `quad` with its sides moved, one at a time, wherever that brings the card nearer to the index, and its
/// distance to the nearest entry.
fn refine(image: &RgbImage, quad: &Quad, index: &Index) -> (Quad, f64) {
    let score = |q: &Quad| min_f(&hash_at(image, q, REFINE_SIZE), index);
    let mut quad = *quad;
    let mut best = score(&quad);
    for p in 0..REFINE_PASSES {
        for side in 0..4 {
            for step in REFINE_STEPS {
                let q = moved(&quad, side, step / (p + 1) as f64);
                if portrait(&q).is_none() {
                    continue;
                }
                let s = score(&q);
                if s < best {
                    quad = q;
                    best = s;
                }
            }
        }
    }
    (quad, best)
}

/// The photo at most `SEARCH_HEIGHT` high (area-averaged), and the scale applied.
fn shrunk(image: &RgbImage) -> (RgbImage, f64) {
    let scale = (SEARCH_HEIGHT / image.height() as f64).min(1.0);
    if scale == 1.0 {
        return (image.clone(), 1.0);
    }
    let w = 1.max((image.width() as f64 * scale).round_ties_even() as u32);
    let h = 1.max((image.height() as f64 * scale).round_ties_even() as u32);
    (resize_area(image, w, h), scale)
}

/// Recognize the card in a JPEG/PNG photo.
///
/// Every card-shaped outline of the photo (and the photo itself, when it has a card's shape) is hashed both ways
/// up; the one nearest to the index wins, and its sides are then moved a little wherever that brings it nearer
/// still. No outline at all, or only the photo itself far from everything: `no_card`.
pub fn recognize(photo: &[u8], index: &Index, lock: Option<&str>) -> Outcome {
    let Some(image) = decode_color(photo) else {
        return Outcome::no_card();
    };
    let found = quads(&image);
    let mut outlines = found.clone();
    if let Some(frame) = frame_quad(&image) {
        outlines.extend(frame_outlines(&frame));
    }
    if outlines.is_empty() {
        return Outcome::no_card();
    }
    if !index.has_hash.iter().any(|&h| h) {
        return decide(
            &dist_f(&hash_at(&image, &outlines[0], CARD_SIZE), index),
            index,
            lock,
        );
    }
    let (small, scale) = shrunk(&image);
    let s = scale as f32;
    let mut ranked: Vec<(f64, Quad)> = Vec::with_capacity(outlines.len() * 2);
    for quad in &outlines {
        let quad = mul(quad, s);
        for q in [quad, flipped(&quad)] {
            let d = min_f(&hash_at(&small, &q, SEARCH_SIZE), index);
            ranked.push((d, q));
        }
    }
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (d_best, mut quad) = ranked[0];
    if d_best > SURE_DISTANCE {
        let mut best: Option<(Quad, f64)> = None;
        for (_, q) in ranked.iter().take(REFINED_OUTLINES) {
            let (refined, score) = refine(&small, q, index);
            if best.is_none_or(|(_, b)| score < b) {
                best = Some((refined, score));
            }
        }
        quad = best.expect("at least one outline").0;
    }
    let d = dist_f(&hash_at(&image, &div(&quad, s), CARD_SIZE), index);
    let mut limit = index.header.thresholds.identity_max;
    if found.is_empty() {
        limit = limit.min(NO_OUTLINE_MAX);
    }
    if d.iter().copied().fold(f64::INFINITY, f64::min) > limit as f64 {
        return Outcome::no_card();
    }
    decide(&d, index, lock)
}
