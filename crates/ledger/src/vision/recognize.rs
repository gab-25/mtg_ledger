//! Recognition, as `cardledger_vision/match.py`: nearest search in an index, the decision rules, and the
//! recognition of a photo (every outline hashed both ways up, the nearest refined, thresholds against a photo
//! that convinces of nothing).
//!
//! Synchronous and CPU-bound: callers on an async runtime run it on a blocking thread.

use image::RgbImage;

use super::detect::{portrait, quads, warp, Quad};
use super::images::{decode_color, resize_area};
use super::index::Index;
use super::phash::{hamming, hash_card, CARD_SIZE};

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

/// The answer: `outcome` is `ok`, `ambiguous`, `not_found` or `no_card`; `product_id` is set only with `ok`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub outcome: String,
    pub product_id: Option<String>,
    pub candidates: Vec<String>,
}

impl Outcome {
    fn new(outcome: &str, product_id: Option<String>, candidates: Vec<String>) -> Outcome {
        Outcome {
            outcome: outcome.to_string(),
            product_id,
            candidates,
        }
    }

    fn no_card() -> Outcome {
        Outcome::new("no_card", None, Vec::new())
    }
}

/// Python's `str.casefold` for the cases that occur in card names (lowercase, sharp s folded).
fn casefold(s: &str) -> String {
    s.to_lowercase().replace('ß', "ss")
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

/// The normalized keys of every entry.
struct Keys {
    names: Vec<String>,
    numbers: Vec<String>,
    sets: Vec<String>,
    hashed: usize,
}

impl Keys {
    fn new(index: &Index) -> Keys {
        Keys {
            names: index.names.iter().map(|n| name_key(n)).collect(),
            numbers: index.numbers.iter().map(|n| norm_number(n)).collect(),
            sets: index.sets.iter().map(|s| set_key(s)).collect(),
            hashed: index.has_hash.iter().filter(|&&h| h).count(),
        }
    }
}

/// The Hamming distance to every entry, `None` for the entries without a hash.
pub fn distances(h: &[u8; 32], index: &Index) -> Vec<Option<u32>> {
    index
        .hashes
        .iter()
        .zip(&index.has_hash)
        .map(|(e, &has)| has.then(|| hamming(h, e)))
        .collect()
}

/// The distances as numpy holds them: infinite where there is no hash.
fn dist_f(h: &[u8; 32], index: &Index) -> Vec<f64> {
    distances(h, index)
        .into_iter()
        .map(|d| d.map_or(f64::INFINITY, f64::from))
        .collect()
}

fn min_f(d: &[f64]) -> f64 {
    d.iter().copied().fold(f64::INFINITY, f64::min)
}

/// `rows` by distance, ties by position.
fn sorted(mut rows: Vec<usize>, d: &[f64]) -> Vec<usize> {
    rows.sort_by(|&a, &b| d[a].total_cmp(&d[b]).then(a.cmp(&b)));
    rows
}

/// Up to `k` finite rows of `d`, nearest first.
fn nearest(d: &[f64], k: usize) -> Vec<usize> {
    let rows = (0..d.len()).filter(|&i| d[i].is_finite()).collect();
    let mut out = sorted(rows, d);
    out.truncate(k);
    out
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
fn next_names(d: &[f64], names: &[String], count: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for i in nearest(d, d.len()) {
        if !seen.contains(&names[i].as_str()) {
            seen.push(&names[i]);
            out.push(i);
            if out.len() == count {
                break;
            }
        }
    }
    out
}

/// Recognize a card from its hash (see `hash_card`).
pub fn recognize_hash(h: &[u8; 32], index: &Index, lock: Option<&str>) -> Outcome {
    decide(&dist_f(h, index), index, lock)
}

/// The decision rules on the distances `d` to every entry of `index` (infinite where there is no hash).
fn decide(d: &[f64], index: &Index, lock: Option<&str>) -> Outcome {
    let t = index.header.thresholds;
    let keys = Keys::new(index);

    // Rule 1: nothing close enough.
    if keys.hashed == 0 {
        return Outcome::new("not_found", None, Vec::new());
    }
    let mut best = 0;
    for i in 1..d.len() {
        if d[i] < d[best] {
            best = i;
        }
    }
    if d[best] > t.identity_max as f64 {
        return Outcome::new("not_found", None, ids(index, &nearest(d, MAX_CANDIDATES)));
    }

    // Rule 2: is the name certain?
    let name = &keys.names[best];
    let same: Vec<bool> = keys.names.iter().map(|n| n == name).collect();
    let d_others: Vec<f64> = d
        .iter()
        .zip(&same)
        .map(|(&v, &s)| if s { f64::INFINITY } else { v })
        .collect();
    let identity_sure = min_f(&d_others) - d[best] >= t.name_gap as f64;

    // Rule 3: printings of that name, narrowed by the lock if it matches any.
    let same_name: Vec<usize> = (0..d.len()).filter(|&i| same[i]).collect();
    let mut printings = sorted(same_name, d);
    let mut outside: Vec<usize> = Vec::new();
    let mut locked = false;
    if let Some(lock) = lock {
        let lock = set_key(lock);
        if keys.sets.contains(&lock) {
            let in_lock: Vec<usize> = printings
                .iter()
                .copied()
                .filter(|&i| keys.sets[i] == lock)
                .collect();
            if !in_lock.is_empty() {
                outside = printings
                    .iter()
                    .copied()
                    .filter(|&i| keys.sets[i] != lock)
                    .collect();
                printings = in_lock;
                locked = true;
            }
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
        return Outcome::new("ambiguous", None, ids(index, &rows));
    }

    if let Some(p) = pick {
        let mut rows = vec![p];
        rows.extend(printings.iter().copied().filter(|&i| i != p));
        let candidates = ids(index, &rows);
        // Rule 7: a confirm-only index never answers "ok".
        if index.header.confirm_only {
            return Outcome::new("ambiguous", None, candidates);
        }
        // Rule 8.
        return Outcome::new("ok", Some(index.ids[p].clone()), candidates);
    }
    Outcome::new("ambiguous", None, ids(index, &printings))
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
    let score = |q: &Quad| min_f(&dist_f(&hash_at(image, q, REFINE_SIZE), index));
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
            let d = min_f(&dist_f(&hash_at(&small, &q, SEARCH_SIZE), index));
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
    if min_f(&d) > limit as f64 {
        return Outcome::no_card();
    }
    decide(&d, index, lock)
}
