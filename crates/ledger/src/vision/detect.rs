//! Where the card is in a photo, as `cardledger_vision/detect.py`: card-shaped quadrilaterals, best first, and the
//! card straightened from one.
//!
//! Several edge maps and contour readings each propose quadrilaterals (straight lines, with the fourth side
//! inferred when only three are seen; closed outlines; every closed line); those with a card's proportions, a fair
//! share of the photo and an edge along most of every side are kept. The best ones are also grown by a black
//! border's width and snapped onto the strongest edges near their sides. The recognition hashes each of them.
//!
//! Arithmetic follows numpy's types: float32 where the Python works on float32 arrays (Python scalars are weak),
//! float64 where it mixes them with float64 arrays or Python floats.

use std::f64::consts::PI;

use image::RgbImage;

use super::cv::{self, Gray, GrayF, Pt};
use super::images::{resize_area, resize_area_u8_by};
use super::phash::CARD_SIZE;

/// Four corners `(x, y)`.
pub type Quad = [[f32; 2]; 4];

const WORK_HEIGHT: f64 = 1000.0;
/// Widest work image looked at (4 times its height); a wider photo is a strip with no card in it.
const MAX_WORK_WIDTH: f64 = 4.0 * WORK_HEIGHT;
const MIN_AREA_RATIO: f64 = 0.12;
const MAX_AREA_RATIO: f64 = 0.995;
const CARD_RATIO: f64 = 63.0 / 88.0;
const RATIO_TOLERANCE: f64 = 0.2;
const MIN_SUPPORT: f64 = 0.35;
const SUPPORT_SAMPLES: usize = 64;
const MAX_QUADS: usize = 5;
const MAX_INFERRED: usize = 3;
const GROWTH: [f64; 2] = [1.03, 1.06];
const GROWN: usize = 3;
const LINE_SCALE: f64 = 0.4;
const LINES_PER_FAMILY: usize = 6;
const LINE_TILT_DEG: f64 = 30.0;
const SNAP_SAMPLES: usize = 32;
const SNAP_REACH: f64 = 0.03;

/// `np.linspace(start, stop, num)`.
fn linspace(start: f64, stop: f64, num: usize) -> Vec<f64> {
    let step = (stop - start) / (num - 1) as f64;
    let mut out: Vec<f64> = (0..num).map(|i| i as f64 * step + start).collect();
    out[num - 1] = stop;
    out
}

/// `quad.mean(axis=0)` in float32.
fn mean(q: &Quad) -> [f32; 2] {
    let mut s = q[0];
    for p in &q[1..] {
        s[0] += p[0];
        s[1] += p[1];
    }
    [s[0] / 4.0, s[1] / 4.0]
}

fn norm32(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dy * dy).sqrt()
}

/// `centre + (quad - centre) * g`, float32.
fn scaled(q: &Quad, g: f64) -> Quad {
    let c = mean(q);
    let g = g as f32;
    q.map(|p| [c[0] + (p[0] - c[0]) * g, c[1] + (p[1] - c[1]) * g])
}

/// Four points clockwise (image coordinates) around their centre.
fn order_corners(q: &Quad) -> Quad {
    let c = mean(q);
    let mut idx = [0usize, 1, 2, 3];
    let ang = q.map(|p| (p[1] - c[1]).atan2(p[0] - c[0]));
    idx.sort_by(|&a, &b| ang[a].total_cmp(&ang[b]));
    idx.map(|i| q[i])
}

/// The ratio test of `portrait`, in float32 as numpy does it.
fn card_ratio_ok(width: f32, height: f32) -> bool {
    let ratio = width.min(height) / width.max(height);
    (ratio - CARD_RATIO as f32).abs() <= (RATIO_TOLERANCE * CARD_RATIO) as f32
}

/// `quad` ordered clockwise from a corner of a short side, or `None` when it is not convex or not card-shaped.
pub fn portrait(quad: &Quad) -> Option<Quad> {
    let q = order_corners(quad);
    if !cv::is_convex(&q) {
        return None;
    }
    let sides: [f32; 4] = std::array::from_fn(|i| norm32(q[i], q[(i + 1) % 4]));
    let width = (sides[0] + sides[2]) / 2.0;
    let height = (sides[1] + sides[3]) / 2.0;
    if width.min(height) <= 0.0 || !card_ratio_ok(width, height) {
        return None;
    }
    Some(if width > height {
        [q[1], q[2], q[3], q[0]]
    } else {
        q
    })
}

/// The card inside `quad` (as `portrait` orders it), straightened to `size` (width, height).
pub fn warp(photo: &RgbImage, quad: &Quad, size: (u32, u32)) -> RgbImage {
    let (w, h) = size;
    let dst: Quad = [
        [0.0, 0.0],
        [(w - 1) as f32, 0.0],
        [(w - 1) as f32, (h - 1) as f32],
        [0.0, (h - 1) as f32],
    ];
    match cv::perspective_transform(quad, &dst) {
        Some(m) => cv::warp_perspective(photo, &m, w, h),
        None => RgbImage::new(w, h),
    }
}

/// The smallest share, over the four sides, of points that lie on an edge (over the three best sides for an
/// inferred quad).
fn support(edges: &Gray, quad: &Quad, inferred: bool, t: &[f64]) -> f64 {
    let (w, h) = (edges.w as i64, edges.h as i64);
    let mut shares = [0f64; 4];
    for (i, share) in shares.iter_mut().enumerate() {
        let a = quad[i];
        let b = quad[(i + 1) % 4];
        let d = [(b[0] - a[0]) as f64, (b[1] - a[1]) as f64];
        let mut hits = 0;
        for &tv in t {
            let x = (a[0] as f64 + d[0] * tv).round_ties_even() as i64;
            let y = (a[1] as f64 + d[1] * tv).round_ties_even() as i64;
            if x >= 0 && x < w && y >= 0 && y < h && edges.at(x as usize, y as usize) > 0 {
                hits += 1;
            }
        }
        *share = hits as f64 / t.len() as f64;
    }
    shares.sort_by(f64::total_cmp);
    if inferred {
        shares[1]
    } else {
        shares[0]
    }
}

/// The quadrilaterals a contour suggests: its hull simplified to 4 vertices, and its minimum-area rectangle.
fn from_contour(contour: &[Pt]) -> Vec<Quad> {
    let mut out = Vec::new();
    let hull = cv::convex_hull(contour);
    let length = cv::arc_length_closed(&hull);
    for eps in [0.01, 0.02, 0.035, 0.05, 0.08] {
        let approx = cv::approx_poly_dp_closed(&hull, eps * length);
        if approx.len() == 4 {
            out.push(std::array::from_fn(|i| {
                [approx[i].0 as f32, approx[i].1 as f32]
            }));
            break;
        }
        if approx.len() < 4 {
            break;
        }
    }
    out.push(cv::min_area_box(contour));
    out
}

type Line = (f64, f64);
type P = (f64, f64);

/// Where two (rho, theta) lines cross, or `None` when they are parallel.
fn intersection(a: Line, b: Line) -> Option<P> {
    let ((r1, t1), (r2, t2)) = (a, b);
    let (c1, s1, c2, s2) = (t1.cos(), t1.sin(), t2.cos(), t2.sin());
    let det = c1 * s2 - s1 * c2;
    if det.abs() < 1e-6 {
        return None;
    }
    Some(((r1 * s2 - s1 * r2) / det, (c1 * r2 - r1 * c2) / det))
}

fn dist(a: P, b: P) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Four corners inside the image (give or take), with a card's proportions and share of the image.
fn plausible(c: &[P; 4], w: f64, h: f64, min_area: f64) -> bool {
    for &(x, y) in c {
        if !(-0.05 * w <= x && x <= 1.05 * w && -0.05 * h <= y && y <= 1.05 * h) {
            return false;
        }
    }
    let s: [f64; 4] = std::array::from_fn(|i| dist(c[i], c[(i + 1) % 4]));
    let (a, b) = ((s[0] + s[2]) / 2.0, (s[1] + s[3]) / 2.0);
    if a.min(b) <= 0.0 || (a.min(b) / a.max(b) - CARD_RATIO).abs() > RATIO_TOLERANCE * CARD_RATIO {
        return false;
    }
    let mut area = 0.0;
    for i in 0..4 {
        let (p, q) = (c[i], c[(i + 1) % 4]);
        area += p.0 * q.1 - q.0 * p.1;
    }
    area.abs() / 2.0 >= min_area
}

/// The strongest distinct near-vertical and near-horizontal straight lines of an edge map.
fn families(edges: &Gray) -> (Vec<Line>, Vec<Line>) {
    let (h, w) = (edges.h as f64, edges.w as f64);
    let threshold = 20.max((0.15 * h.min(w)) as i32);
    let tilt = LINE_TILT_DEG.to_radians();
    let mut vertical: Vec<Line> = Vec::new();
    let mut horizontal: Vec<Line> = Vec::new();
    for (rho, theta) in cv::hough_lines(edges, threshold) {
        let (mut rho, mut theta) = (rho as f64, theta as f64);
        if rho < 0.0 {
            rho = -rho;
            theta -= PI;
        }
        let is_vertical = theta.abs().min((theta - PI).abs()).min((theta + PI).abs()) <= tilt;
        let family = if is_vertical {
            &mut vertical
        } else if (theta.abs() - PI / 2.0).abs() <= tilt {
            &mut horizontal
        } else {
            continue;
        };
        if family.len() >= LINES_PER_FAMILY {
            if vertical.len() >= LINES_PER_FAMILY && horizontal.len() >= LINES_PER_FAMILY {
                break;
            }
            continue;
        }
        let same = family.iter().any(|&(r, t)| {
            (rho - r).abs() < 0.04 * h.max(w) && (theta - t).abs() < 6f64.to_radians()
        });
        if !same {
            family.push((rho, theta));
        }
    }
    (vertical, horizontal)
}

/// The share of edge points on the line through start and end between t0 and t1; `None` when too little of it is
/// inside the image.
fn share(edges: &Gray, s: P, e: P, t0: f64, t1: f64) -> Option<f64> {
    let (w, h) = (edges.w as i64, edges.h as i64);
    let (mut inside, mut hits) = (0, 0);
    for t in linspace(t0, t1, 12) {
        let x = (s.0 + (e.0 - s.0) * t).round_ties_even();
        let y = (s.1 + (e.1 - s.1) * t).round_ties_even();
        if x >= 0.0 && (x as i64) < w && y >= 0.0 && (y as i64) < h {
            inside += 1;
            if edges.at(x as usize, y as usize) > 0 {
                hits += 1;
            }
        }
    }
    (inside >= 6).then_some(hits as f64 / inside as f64)
}

/// Whether the edge from `start` is still there in the last 15% before `end`.
fn reaches(edges: &Gray, start: P, end: P) -> bool {
    share(edges, start, end, 0.85, 0.98).is_some_and(|s| s >= 0.5)
}

/// Whether the edge from `start` to `end` goes on past `end`.
fn continues(edges: &Gray, start: P, end: P) -> bool {
    share(edges, start, end, 1.03, 1.12).is_some_and(|s| s > 0.5)
}

/// Quadrilaterals made of the strongest straight lines (`_line_proposals`).
fn line_proposals(gray: &Gray) -> Vec<(Quad, bool)> {
    let (data, (w, h)) = resize_area_u8_by(&gray.data, (gray.w, gray.h), 1, LINE_SCALE);
    let small = Gray { w, h, data };
    let (wf, hf) = (w as f64, h as f64);
    let min_area = MIN_AREA_RATIO * wf * hf;
    let edges = cv::canny(&small, 20.0, 60.0);
    let (vertical, horizontal) = families(&edges);
    let near_edges = cv::dilate(&edges, 3);
    let cross = |i: usize, j: usize| intersection(vertical[i], horizontal[j]);
    let mut out = Vec::new();
    let add = |corners: [Option<P>; 4], inferred: bool, out: &mut Vec<(Quad, bool)>| {
        if corners.iter().all(Option::is_some) {
            let c = corners.map(|c| c.unwrap());
            if plausible(&c, wf, hf, min_area) {
                let s = LINE_SCALE as f32;
                out.push((c.map(|(x, y)| [x as f32 / s, y as f32 / s]), inferred));
            }
        }
    };
    for i in 0..vertical.len() {
        for k in i + 1..vertical.len() {
            for j in 0..horizontal.len() {
                for m in j + 1..horizontal.len() {
                    add(
                        [cross(i, j), cross(k, j), cross(k, m), cross(i, m)],
                        false,
                        &mut out,
                    );
                }
            }
        }
    }
    for vertical_pair in [true, false] {
        let (pair, others) = if vertical_pair {
            (&vertical, &horizontal)
        } else {
            (&horizontal, &vertical)
        };
        let key = |a: usize, b: usize| {
            if vertical_pair {
                cross(a, b)
            } else {
                cross(b, a)
            }
        };
        for i in 0..pair.len() {
            for k in i + 1..pair.len() {
                let da = (-pair[i].1.sin(), pair[i].1.cos());
                let mut db = (-pair[k].1.sin(), pair[k].1.cos());
                if da.0 * db.0 + da.1 * db.1 < 0.0 {
                    db = (-db.0, -db.1);
                }
                for j in 0..others.len() {
                    let (Some(a), Some(b)) = (key(i, j), key(k, j)) else {
                        continue;
                    };
                    let length = dist(a, b);
                    for ratio in [88.0 / 63.0, 63.0 / 88.0] {
                        for sign in [1.0, -1.0] {
                            let f = sign * length * ratio;
                            let c = (b.0 + db.0 * f, b.1 + db.1 * f);
                            let d = (a.0 + da.0 * f, a.1 + da.1 * f);
                            if !(reaches(&near_edges, a, d) && reaches(&near_edges, b, c)) {
                                continue;
                            }
                            if continues(&near_edges, a, d) && continues(&near_edges, b, c) {
                                continue;
                            }
                            add([Some(a), Some(b), Some(c), Some(d)], true, &mut out);
                        }
                    }
                }
            }
        }
    }
    out
}

/// The line (point, direction) through the strongest gradient near the side a-b, or `None` when the side has no
/// clear edge along most of its length.
fn fit_side(
    mag: &GrayF,
    a: [f32; 2],
    b: [f32; 2],
    normal: [f32; 2],
    reach: i64,
) -> Option<([f32; 2], [f32; 2])> {
    let (w, h) = (mag.w as i64, mag.h as i64);
    let d = [(b[0] - a[0]) as f64, (b[1] - a[1]) as f64];
    let mut strength = Vec::with_capacity(SNAP_SAMPLES);
    let mut best_pts = Vec::with_capacity(SNAP_SAMPLES);
    for t in linspace(0.08, 0.92, SNAP_SAMPLES) {
        let base = [a[0] as f64 + d[0] * t, a[1] as f64 + d[1] * t];
        let mut best: Option<(f32, [f64; 2])> = None;
        for off in -reach..=reach {
            let p = [
                base[0] + off as f64 * normal[0] as f64,
                base[1] + off as f64 * normal[1] as f64,
            ];
            let xi = (p[0].round_ties_even() as i64).clamp(0, w - 1) as usize;
            let yi = (p[1].round_ties_even() as i64).clamp(0, h - 1) as usize;
            let v = mag.data[yi * mag.w + xi];
            if best.is_none_or(|(bv, _)| v > bv) {
                best = Some((v, p));
            }
        }
        let (v, p) = best.expect("at least one offset");
        strength.push(v);
        best_pts.push(p);
    }
    let mut sorted = strength.clone();
    sorted.sort_by(f32::total_cmp);
    let n = sorted.len();
    let median = (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0;
    let keep: Vec<[f32; 2]> = strength
        .iter()
        .zip(&best_pts)
        .filter(|(&s, _)| s > 0.5 * median)
        .map(|(_, p)| [p[0] as f32, p[1] as f32])
        .collect();
    if (keep.len() as f64) < 0.4 * SNAP_SAMPLES as f64 {
        return None;
    }
    let [vx, vy, x0, y0] = cv::fit_line_huber(&keep);
    Some(([x0, y0], [vx, vy]))
}

/// Where the lines (p1, d1) and (p2, d2) cross.
fn cross_lines(l1: ([f32; 2], [f32; 2]), l2: ([f32; 2], [f32; 2])) -> Option<[f32; 2]> {
    let ((p1, d1), (p2, d2)) = (l1, l2);
    let m = [[d1[0] as f64, -d2[0] as f64], [d1[1] as f64, -d2[1] as f64]];
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    if det.abs() < 1e-6 {
        return None;
    }
    let r = [(p2[0] - p1[0]) as f64, (p2[1] - p1[1]) as f64];
    let s0 = (r[0] * m[1][1] - m[0][1] * r[1]) / det;
    let s0 = s0 as f32;
    Some([p1[0] + d1[0] * s0, p1[1] + d1[1] * s0])
}

/// `quad` with each side moved onto the strongest edge near it (a side with no clear edge stays), or `None`.
fn snap(mag: &GrayF, quad: &Quad) -> Option<Quad> {
    let centre = mean(quad);
    let short = norm32(quad[1], quad[0]).min(norm32(quad[2], quad[1]));
    let reach = 3.max((SNAP_REACH as f32 * short) as i64);
    let mut lines = Vec::with_capacity(4);
    for i in 0..4 {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        let len = norm32(b, a).max(1e-6);
        let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let mut normal = [-d[1], d[0]];
        let mid = [
            (a[0] + b[0]) / 2.0 - centre[0],
            (a[1] + b[1]) / 2.0 - centre[1],
        ];
        if mid[0] * normal[0] + mid[1] * normal[1] < 0.0 {
            normal = [-normal[0], -normal[1]];
        }
        lines.push(fit_side(mag, a, b, normal, reach).unwrap_or((a, d)));
    }
    let mut out = [[0f32; 2]; 4];
    for (i, corner) in out.iter_mut().enumerate() {
        *corner = cross_lines(lines[(i + 3) % 4], lines[i])?;
    }
    Some(out)
}

/// Raw (quadrilateral, inferred) pairs, work-image coordinates.
fn proposals(gray: &Gray) -> Vec<(Quad, bool)> {
    let min_area = MIN_AREA_RATIO * gray.h as f64 * gray.w as f64;
    let mut out = line_proposals(gray);
    for (lo, hi) in [(30.0, 100.0), (15.0, 45.0), (60.0, 180.0)] {
        let edges = cv::dilate(&cv::canny(gray, lo, hi), 5);
        let closed = cv::close(&edges, 15);
        let filled = cv::erode(&cv::fill_outer(&closed), 13);
        let shapes = cv::find_contours(&filled, true);
        let lines = cv::find_contours(&edges, false);
        for c in shapes.iter().chain(&lines) {
            if cv::contour_area(c) >= min_area {
                out.extend(from_contour(c).into_iter().map(|q| (q, false)));
            }
        }
    }
    out
}

/// Card-shaped quadrilaterals in a photo (photo coordinates, ordered as `portrait` does), best first.
pub fn quads(photo: &RgbImage) -> Vec<Quad> {
    let (pw, ph) = (photo.width(), photo.height());
    if pw < 2 || ph < 2 {
        return Vec::new();
    }
    let scale = WORK_HEIGHT / ph as f64;
    let ww = (pw as f64 * scale).round_ties_even().max(1.0);
    if ww > MAX_WORK_WIDTH {
        // A strip (say 4000x3) would be gigabytes once scaled to the work height, and holds no card.
        return Vec::new();
    }
    let small = resize_area(photo, ww as u32, WORK_HEIGHT as u32);
    let gray = cv::gaussian5(&cv::to_gray(&small));
    let support_map = cv::dilate(&cv::canny(&gray, 20.0, 60.0), 7);
    let mag = cv::sobel_magnitude(&gray);
    let area = (gray.w * gray.h) as f64;
    let t = linspace(0.05, 0.95, SUPPORT_SAMPLES);
    let mut scored: Vec<(f64, bool, Quad)> = Vec::new();
    for (raw, inferred) in proposals(&gray) {
        let Some(quad) = portrait(&raw) else {
            continue;
        };
        let share = cv::quad_area(&quad) / area;
        if !(MIN_AREA_RATIO..=MAX_AREA_RATIO).contains(&share) {
            continue;
        }
        let support = support(&support_map, &quad, inferred, &t);
        if support < MIN_SUPPORT {
            continue;
        }
        scored.push((support * share * share, inferred, quad));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let near = (0.02 * gray.h.max(gray.w) as f64) as f32;
    let mut kept: Vec<Quad> = Vec::new();
    let mut counts = [0usize; 2];
    let limits = [MAX_QUADS, MAX_INFERRED];
    for (_, inferred, quad) in scored {
        let kind = inferred as usize;
        if counts[kind] == limits[kind] {
            continue;
        }
        let same = kept.iter().any(|k| {
            [0usize, 2]
                .iter()
                .map(|&r| {
                    (0..4)
                        .flat_map(|i| {
                            (0..2).map(move |j| (k[(i + 4 - r) % 4][j] - quad[i][j]).abs())
                        })
                        .fold(0f32, f32::max)
                })
                .fold(f32::INFINITY, f32::min)
                <= near
        });
        if same {
            continue;
        }
        kept.push(quad);
        counts[kind] += 1;
    }
    let mut out = Vec::new();
    for (n, quad) in kept.iter().enumerate() {
        out.push(*quad);
        if n < GROWN {
            out.extend(GROWTH.iter().map(|&g| scaled(quad, g)));
        }
        if let Some(snapped) = snap(&mag, quad).and_then(|s| portrait(&s)) {
            let moved = (0..4)
                .flat_map(|i| (0..2).map(move |j| (snapped[i][j] - quad[i][j]).abs()))
                .fold(0f32, f32::max);
            if moved > 1.0 {
                out.push(snapped);
            }
        }
    }
    let s = scale as f32;
    out.into_iter()
        .map(|q| q.map(|p| [p[0] / s, p[1] / s]))
        .collect()
}

/// The best card-like shape in a photo, straightened to `CARD_SIZE`, portrait; `None` when there is none.
pub fn detect(photo: &RgbImage) -> Option<RgbImage> {
    quads(photo).first().map(|q| warp(photo, q, CARD_SIZE))
}
