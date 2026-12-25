//! The OpenCV primitives that `cardledger_vision/detect.py` uses, ported to Rust with OpenCV's own arithmetic
//! (fixed point, rounding, borders, scan orders) wherever the result decides an outline.

use image::RgbImage;

/// An 8-bit single-channel image, row-major.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Gray {
    pub fn new(w: usize, h: usize) -> Gray {
        Gray {
            w,
            h,
            data: vec![0; w * h],
        }
    }

    #[inline]
    pub fn at(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.w + x]
    }
}

/// A float single-channel image, row-major.
#[derive(Clone, Debug)]
pub struct GrayF {
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
}

/// `BORDER_REFLECT_101` index.
#[inline]
fn reflect101(i: isize, n: usize) -> usize {
    let n = n as isize;
    if n == 1 {
        return 0;
    }
    let mut i = i;
    loop {
        if i < 0 {
            i = -i;
        } else if i >= n {
            i = 2 * n - 2 - i;
        } else {
            return i as usize;
        }
    }
}

/// `BORDER_REPLICATE` index.
#[inline]
fn replicate(i: isize, n: usize) -> usize {
    i.clamp(0, n as isize - 1) as usize
}

/// `cv2.cvtColor(BGR2GRAY)` on 8 bits (OpenCV's 15-bit fixed point), from an RGB image.
pub fn to_gray(img: &RgbImage) -> Gray {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let data = img
        .as_raw()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| {
            ((p[0] as u32 * 9798 + p[1] as u32 * 19235 + p[2] as u32 * 3735 + (1 << 14)) >> 15)
                as u8
        })
        .collect();
    Gray { w, h, data }
}

/// `cv2.GaussianBlur(src, (5, 5), 0)` on 8 bits: kernel [1 4 6 4 1] / 16 both ways, reflect-101 border, OpenCV's
/// fixed point (exact sum, rounded half up).
pub fn gaussian5(src: &Gray) -> Gray {
    const K: [u32; 5] = [1, 4, 6, 4, 1];
    let (w, h) = (src.w, src.h);
    let mut tmp = vec![0u32; w * h];
    for y in 0..h {
        let row = &src.data[y * w..(y + 1) * w];
        for x in 0..w {
            let mut s = 0;
            for (k, kv) in K.iter().enumerate() {
                s += kv * row[reflect101(x as isize + k as isize - 2, w)] as u32;
            }
            tmp[y * w + x] = s;
        }
    }
    let mut out = Gray::new(w, h);
    for y in 0..h {
        let rows: [usize; 5] = std::array::from_fn(|k| reflect101(y as isize + k as isize - 2, h));
        for x in 0..w {
            let mut s = 0;
            for k in 0..5 {
                s += K[k] * tmp[rows[k] * w + x];
            }
            out.data[y * w + x] = ((s + 128) >> 8).min(255) as u8;
        }
    }
    out
}

/// 3x3 Sobel derivatives (dx, dy) as integers, with the given border.
fn sobel3(src: &Gray, border: fn(isize, usize) -> usize) -> (Vec<i32>, Vec<i32>) {
    let (w, h) = (src.w, src.h);
    let mut dx = vec![0i32; w * h];
    let mut dy = vec![0i32; w * h];
    let xs: Vec<[usize; 3]> = (0..w)
        .map(|x| [border(x as isize - 1, w), x, border(x as isize + 1, w)])
        .collect();
    for y in 0..h {
        let ym = border(y as isize - 1, h);
        let yp = border(y as isize + 1, h);
        let (r0, r1, r2) = (
            &src.data[ym * w..(ym + 1) * w],
            &src.data[y * w..(y + 1) * w],
            &src.data[yp * w..(yp + 1) * w],
        );
        for x in 0..w {
            let [xm, _, xp] = xs[x];
            let p = |r: &[u8], i: usize| r[i] as i32;
            dx[y * w + x] =
                (p(r0, xp) - p(r0, xm)) + 2 * (p(r1, xp) - p(r1, xm)) + (p(r2, xp) - p(r2, xm));
            dy[y * w + x] =
                (p(r2, xm) - p(r0, xm)) + 2 * (p(r2, x) - p(r0, x)) + (p(r2, xp) - p(r0, xp));
        }
    }
    (dx, dy)
}

/// `cv2.magnitude(cv2.Sobel(src, CV_32F, 1, 0), cv2.Sobel(src, CV_32F, 0, 1))` (reflect-101 border).
pub fn sobel_magnitude(src: &Gray) -> GrayF {
    let (dx, dy) = sobel3(src, reflect101);
    let data = dx
        .iter()
        .zip(&dy)
        .map(|(&a, &b)| {
            let (a, b) = (a as f32, b as f32);
            (a * a + b * b).sqrt()
        })
        .collect();
    GrayF {
        w: src.w,
        h: src.h,
        data,
    }
}

/// `cv2.Canny(src, low, high)`: 3x3 Sobel (replicated border), L1 magnitude, OpenCV's non-maximum suppression and
/// 8-connected hysteresis. 255 on edges.
pub fn canny(src: &Gray, low: f64, high: f64) -> Gray {
    let (low, high) = if low > high { (high, low) } else { (low, high) };
    let (low, high) = (low.floor() as i32, high.floor() as i32);
    let (w, h) = (src.w, src.h);
    let (dx, dy) = sobel3(src, replicate);
    // Magnitudes with a zero frame around the image.
    let mw = w + 2;
    let mut mag = vec![0i32; mw * (h + 2)];
    for y in 0..h {
        for x in 0..w {
            mag[(y + 1) * mw + x + 1] = dx[y * w + x].abs() + dy[y * w + x].abs();
        }
    }
    const SHIFT: i32 = 15;
    let tg22: i32 = (0.414_213_562_373_095_05_f64 * (1 << SHIFT) as f64 + 0.5) as i32;
    // 0: maybe an edge, 1: not an edge, 2: an edge. A frame of 1 around.
    let pw = w + 2;
    let mut map = vec![1u8; pw * (h + 2)];
    let mut stack: Vec<usize> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let mi = (y + 1) * mw + x + 1;
            let m = mag[mi];
            let pi = (y + 1) * pw + x + 1;
            if m <= low {
                continue;
            }
            let xs = dx[y * w + x];
            let ys = dy[y * w + x];
            let ax = xs.abs();
            let ay = ys.abs() << SHIFT;
            let tg22x = ax * tg22;
            let is_max = if ay < tg22x {
                m > mag[mi - 1] && m >= mag[mi + 1]
            } else {
                let tg67x = tg22x + (ax << (SHIFT + 1));
                if ay > tg67x {
                    m > mag[mi - mw] && m >= mag[mi + mw]
                } else {
                    let s: isize = if (xs ^ ys) < 0 { -1 } else { 1 };
                    m > mag[(mi as isize - mw as isize - s) as usize]
                        && m > mag[(mi as isize + mw as isize + s) as usize]
                }
            };
            if is_max {
                if m > high {
                    map[pi] = 2;
                    stack.push(pi);
                } else {
                    map[pi] = 0;
                }
            }
        }
    }
    let offsets: [isize; 8] = [
        -(pw as isize) - 1,
        -(pw as isize),
        -(pw as isize) + 1,
        -1,
        1,
        pw as isize - 1,
        pw as isize,
        pw as isize + 1,
    ];
    while let Some(p) = stack.pop() {
        for o in offsets {
            let q = (p as isize + o) as usize;
            if map[q] == 0 {
                map[q] = 2;
                stack.push(q);
            }
        }
    }
    let mut out = Gray::new(w, h);
    for y in 0..h {
        for x in 0..w {
            if map[(y + 1) * pw + x + 1] == 2 {
                out.data[y * w + x] = 255;
            }
        }
    }
    out
}

/// Max (`dilate`) or min (`erode`) over a k x k square, the outside of the image ignored (OpenCV's default border
/// for morphology).
fn morph(src: &Gray, k: usize, max: bool) -> Gray {
    let (w, h) = (src.w, src.h);
    let r = (k / 2) as isize;
    let pick = |a: u8, b: u8| if max { a.max(b) } else { a.min(b) };
    let init = if max { 0u8 } else { 255u8 };
    let mut tmp = vec![0u8; w * h];
    for y in 0..h {
        let row = &src.data[y * w..(y + 1) * w];
        for x in 0..w {
            let lo = (x as isize - r).max(0) as usize;
            let hi = ((x as isize + r) as usize).min(w - 1);
            tmp[y * w + x] = row[lo..=hi].iter().fold(init, |a, &b| pick(a, b));
        }
    }
    let mut out = Gray::new(w, h);
    for y in 0..h {
        let lo = (y as isize - r).max(0) as usize;
        let hi = ((y as isize + r) as usize).min(h - 1);
        for x in 0..w {
            let mut v = init;
            for yy in lo..=hi {
                v = pick(v, tmp[yy * w + x]);
            }
            out.data[y * w + x] = v;
        }
    }
    out
}

/// `cv2.dilate(src, np.ones((k, k), np.uint8))`.
pub fn dilate(src: &Gray, k: usize) -> Gray {
    morph(src, k, true)
}

/// `cv2.erode(src, np.ones((k, k), np.uint8))`.
pub fn erode(src: &Gray, k: usize) -> Gray {
    morph(src, k, false)
}

/// `cv2.morphologyEx(src, MORPH_CLOSE, np.ones((k, k), np.uint8))`.
pub fn close(src: &Gray, k: usize) -> Gray {
    erode(&dilate(src, k), k)
}

/// `cv2.HoughLines(edges, 1, np.pi / 180, threshold)`: (rho, theta) strongest first.
pub fn hough_lines(edges: &Gray, threshold: i32) -> Vec<(f32, f32)> {
    let (w, h) = (edges.w, edges.h);
    let theta = std::f64::consts::PI / 180.0;
    let irho = 1.0f32;
    let mut numangle = ((std::f64::consts::PI) / theta).floor() as usize + 1;
    if numangle > 1 && (std::f64::consts::PI - (numangle - 1) as f64 * theta).abs() < theta / 2.0 {
        numangle -= 1;
    }
    let numrho = (((w + h) * 2 + 1) as f64).round() as usize;
    let mut tab_sin = vec![0f32; numangle];
    let mut tab_cos = vec![0f32; numangle];
    let mut ang = 0.0f32;
    for n in 0..numangle {
        tab_sin[n] = ((ang as f64).sin() * irho as f64) as f32;
        tab_cos[n] = ((ang as f64).cos() * irho as f64) as f32;
        ang += theta as f32;
    }
    let stride = numrho + 2;
    let mut accum = vec![0i32; (numangle + 2) * stride];
    for i in 0..h {
        for j in 0..w {
            if edges.data[i * w + j] == 0 {
                continue;
            }
            let (fj, fi) = (j as f32, i as f32);
            for n in 0..numangle {
                let r = (fj * tab_cos[n] + fi * tab_sin[n]).round_ties_even() as i64;
                let r = r + (numrho as i64 - 1) / 2;
                accum[(n + 1) * stride + (r + 1) as usize] += 1;
            }
        }
    }
    let mut found = Vec::new();
    for r in 0..numrho {
        for n in 0..numangle {
            let base = (n + 1) * stride + r + 1;
            let a = accum[base];
            if a > threshold
                && a > accum[base - 1]
                && a >= accum[base + 1]
                && a > accum[base - stride]
                && a >= accum[base + stride]
            {
                found.push(base);
            }
        }
    }
    found.sort_by(|&l1, &l2| accum[l2].cmp(&accum[l1]).then(l1.cmp(&l2)));
    found
        .into_iter()
        .map(|idx| {
            let n = idx / stride - 1;
            let r = idx - (n + 1) * stride - 1;
            let rho = (r as f32 - (numrho as f32 - 1.0) * 0.5) as f64 * 1.0;
            let angle = n as f32 * theta as f32;
            (rho as f32, angle)
        })
        .collect()
}

/// An integer contour point.
pub type Pt = (i32, i32);

/// `cv2.findContours(src, RETR_EXTERNAL or RETR_LIST, CHAIN_APPROX_SIMPLE)`: Suzuki's border following as
/// OpenCV implements it, contours in OpenCV's output order.
pub fn find_contours(src: &Gray, external: bool) -> Vec<Vec<Pt>> {
    let (w, h) = (src.w, src.h);
    let pw = w + 2;
    let ph = h + 2;
    let mut img = vec![0i8; pw * ph];
    for y in 0..h {
        for x in 0..w {
            if src.data[y * w + x] != 0 {
                img[(y + 1) * pw + x + 1] = 1;
            }
        }
    }
    let mut found = Vec::new();
    let width = pw - 1;
    for y in 1..ph - 1 {
        let mut lnbd = y * pw; // (0, y)
        let mut prev: i8 = 0;
        let mut x = 1;
        while x < width {
            let mut p = img[y * pw + x];
            while x < width && p == prev {
                x += 1;
                p = img[y * pw + x];
            }
            if x >= width {
                break;
            }
            let mut traced = false;
            let outer = prev == 0 && p == 1;
            let hole = !outer && p == 0 && prev >= 1;
            if outer || hole {
                if hole && (prev & -2) != 0 {
                    lnbd = y * pw + x - 1;
                }
                let skip = external && (hole || img[lnbd] > 0);
                if !skip {
                    let start = y * pw + x - hole as usize;
                    let origin = ((x - hole as usize) as i32 - 1, y as i32 - 1);
                    found.push(fetch_contour(&mut img, pw, start, origin, hole));
                    traced = true;
                }
            }
            if traced {
                x += 1;
                prev = img[y * pw + x - 1];
            } else {
                prev = p;
                if (prev & -2) != 0 {
                    lnbd = y * pw + x;
                }
                x += 1;
            }
        }
    }
    found.reverse();
    found
}

/// OpenCV's `icvFetchContour` with `CHAIN_APPROX_SIMPLE`: follows the border from `start`, marks it, returns the
/// points where the direction changes.
fn fetch_contour(img: &mut [i8], step: usize, start: usize, origin: Pt, hole: bool) -> Vec<Pt> {
    const NBD: i8 = 2;
    const RIGHT: i8 = (2i32 | -128) as i8;
    const CODE: [Pt; 8] = [
        (1, 0),
        (1, -1),
        (0, -1),
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ];
    let st = step as isize;
    let base: [isize; 8] = [1, -st + 1, -st, -st - 1, -1, st - 1, st, st + 1];
    let delta = |s: usize| base[s & 7];
    let at = |i: usize, s: usize| (i as isize + delta(s)) as usize;
    let mut out = Vec::new();
    let i0 = start;
    let s_end0: usize = if hole { 0 } else { 4 };
    let mut s = s_end0;
    let mut i1;
    loop {
        s = (s + 7) & 7;
        i1 = at(i0, s);
        if img[i1] != 0 || s == s_end0 {
            break;
        }
    }
    if s == s_end0 {
        img[i0] = RIGHT;
        out.push(origin);
        return out;
    }
    let mut i3 = i0;
    let mut prev_s = s ^ 4;
    let mut pt = origin;
    loop {
        let s_end = s;
        let mut ss = s.min(15);
        let mut i4 = i3;
        while ss < 15 {
            ss += 1;
            i4 = at(i3, ss);
            if img[i4] != 0 {
                break;
            }
        }
        s = ss & 7;
        if s >= 1 && s - 1 < s_end {
            img[i3] = RIGHT;
        } else if img[i3] == 1 {
            img[i3] = NBD;
        }
        if s != prev_s {
            out.push(pt);
            prev_s = s;
        }
        pt = (pt.0 + CODE[s].0, pt.1 + CODE[s].1);
        if i4 == i0 && i3 == i1 {
            break;
        }
        i3 = i4;
        s = (s + 4) & 7;
    }
    out
}

/// `cv2.drawContours(zeros, findContours(src, RETR_EXTERNAL, ...), -1, 255, FILLED)`: every outer contour
/// filled, i.e. everything but the background that reaches the image's border (4-connected).
pub fn fill_outer(src: &Gray) -> Gray {
    let (w, h) = (src.w, src.h);
    if w == 0 || h == 0 {
        return src.clone();
    }
    let mut outside = vec![false; w * h];
    let mut stack = Vec::new();
    let seed = |x: usize, y: usize, outside: &mut Vec<bool>, stack: &mut Vec<usize>| {
        let i = y * w + x;
        if src.data[i] == 0 && !outside[i] {
            outside[i] = true;
            stack.push(i);
        }
    };
    for x in 0..w {
        seed(x, 0, &mut outside, &mut stack);
        seed(x, h - 1, &mut outside, &mut stack);
    }
    for y in 0..h {
        seed(0, y, &mut outside, &mut stack);
        seed(w - 1, y, &mut outside, &mut stack);
    }
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        let mut visit = |j: usize| {
            if src.data[j] == 0 && !outside[j] {
                outside[j] = true;
                stack.push(j);
            }
        };
        if x > 0 {
            visit(i - 1);
        }
        if x + 1 < w {
            visit(i + 1);
        }
        if y > 0 {
            visit(i - w);
        }
        if y + 1 < h {
            visit(i + w);
        }
    }
    Gray {
        w,
        h,
        data: outside.iter().map(|&o| if o { 0 } else { 255 }).collect(),
    }
}

/// `cv2.contourArea` of an integer contour.
pub fn contour_area(pts: &[Pt]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut a = 0.0f64;
    let mut prev = pts[pts.len() - 1];
    for &p in pts {
        a += prev.0 as f64 * p.1 as f64 - prev.1 as f64 * p.0 as f64;
        prev = p;
    }
    (a * 0.5).abs()
}

/// `cv2.contourArea` of a float quadrilateral.
pub fn quad_area(q: &[[f32; 2]; 4]) -> f64 {
    let mut a = 0.0f64;
    let mut prev = q[3];
    for &p in q {
        a += prev[0] as f64 * p[1] as f64 - prev[1] as f64 * p[0] as f64;
        prev = p;
    }
    (a * 0.5).abs()
}

/// `cv2.arcLength(pts, True)`.
pub fn arc_length_closed(pts: &[Pt]) -> f64 {
    if pts.len() <= 1 {
        return 0.0;
    }
    let mut perimeter = 0.0f64;
    let last = pts[pts.len() - 1];
    let mut prev = (last.0 as f32, last.1 as f32);
    for &p in pts {
        let p = (p.0 as f32, p.1 as f32);
        let (dx, dy) = (p.0 - prev.0, p.1 - prev.1);
        perimeter += (dx * dx + dy * dy).sqrt() as f64;
        prev = p;
    }
    perimeter
}

/// One half of OpenCV's Sklansky scan over the x-sorted points (`array` holds indices into `pts`).
fn sklansky(
    pts: &[Pt],
    array: &[usize],
    start: isize,
    end: isize,
    stack: &mut [isize],
    nsign: i64,
    sign2: i64,
) -> usize {
    let incr: isize = if end > start { 1 } else { -1 };
    let p = |i: isize| pts[array[i as usize]];
    let mut pprev = start;
    let mut pcur = pprev + incr;
    let mut pnext = pcur + incr;
    let mut stacksize: usize = 3;
    if start == end || p(start) == p(end) {
        stack[0] = start;
        return 1;
    }
    stack[0] = pprev;
    stack[1] = pcur;
    stack[2] = pnext;
    let end = end + incr;
    while pnext != end {
        let cury = p(pcur).1 as i64;
        let nexty = p(pnext).1 as i64;
        let by = nexty - cury;
        if by.signum() != nsign {
            let ax = (p(pcur).0 - p(pprev).0) as i64;
            let bx = (p(pnext).0 - p(pcur).0) as i64;
            let ay = cury - p(pprev).1 as i64;
            let convexity = ay * bx - ax * by;
            if convexity.signum() == sign2 && (ax != 0 || ay != 0) {
                pprev = pcur;
                pcur = pnext;
                pnext += incr;
                stack[stacksize] = pnext;
                stacksize += 1;
            } else if pprev == start {
                pcur = pnext;
                stack[1] = pcur;
                pnext += incr;
                stack[2] = pnext;
            } else {
                stack[stacksize - 2] = pnext;
                pcur = pprev;
                pprev = stack[stacksize - 4];
                stacksize -= 1;
            }
        } else {
            pnext += incr;
            stack[stacksize - 1] = pnext;
        }
    }
    stacksize - 1
}

/// `cv2.convexHull(pts)` (counter-clockwise flag false, points returned), in OpenCV's order.
pub fn convex_hull(pts: &[Pt]) -> Vec<Pt> {
    let total = pts.len();
    if total == 0 {
        return Vec::new();
    }
    let mut pointer: Vec<usize> = (0..total).collect();
    pointer.sort_by(|&a, &b| pts[a].0.cmp(&pts[b].0).then(pts[a].1.cmp(&pts[b].1)));
    let (mut miny_ind, mut maxy_ind) = (0usize, 0usize);
    for i in 1..total {
        let y = pts[pointer[i]].1;
        if pts[pointer[miny_ind]].1 > y {
            miny_ind = i;
        }
        if pts[pointer[maxy_ind]].1 < y {
            maxy_ind = i;
        }
    }
    let mut hullbuf: Vec<usize> = Vec::new();
    let mut stack = vec![0isize; total + 2];
    if pts[pointer[0]] == pts[pointer[total - 1]] {
        hullbuf.push(pointer[0]);
    } else {
        let last = total as isize - 1;
        // upper half
        let tl_count = sklansky(pts, &pointer, 0, maxy_ind as isize, &mut stack, -1, 1);
        let mut tl: Vec<isize> = stack[..tl_count].to_vec();
        let tr_count = sklansky(
            pts,
            &pointer,
            last,
            maxy_ind as isize,
            &mut stack[tl_count..],
            -1,
            -1,
        );
        let mut tr: Vec<isize> = stack[tl_count..tl_count + tr_count].to_vec();
        // counter-clockwise (clockwise = false)
        std::mem::swap(&mut tl, &mut tr);
        for &i in &tl[..tl.len().saturating_sub(1)] {
            hullbuf.push(pointer[i as usize]);
        }
        for i in (1..tr.len()).rev() {
            hullbuf.push(pointer[tr[i] as usize]);
        }
        let stop_idx: isize = if tr.len() > 2 {
            tr[1]
        } else if tl.len() > 2 {
            tl[tl.len() - 2]
        } else {
            -1
        };
        // lower half
        let bl_count = sklansky(pts, &pointer, 0, miny_ind as isize, &mut stack, 1, -1);
        let mut bl: Vec<isize> = stack[..bl_count].to_vec();
        let br_count = sklansky(
            pts,
            &pointer,
            last,
            miny_ind as isize,
            &mut stack[bl_count..],
            1,
            1,
        );
        let mut br: Vec<isize> = stack[bl_count..bl_count + br_count].to_vec();
        if stop_idx >= 0 {
            let check_idx: isize = if bl.len() > 2 {
                bl[1]
            } else if bl.len() + br.len() > 2 {
                br[2 - bl.len()]
            } else {
                -1
            };
            if check_idx == stop_idx
                || (check_idx >= 0
                    && pts[pointer[check_idx as usize]] == pts[pointer[stop_idx as usize]])
            {
                bl.truncate(2);
                br.truncate(2);
            }
        }
        for &i in &bl[..bl.len().saturating_sub(1)] {
            hullbuf.push(pointer[i as usize]);
        }
        for i in (1..br.len()).rev() {
            hullbuf.push(pointer[br[i] as usize]);
        }
        // Cyclic shift so the contour indices ascend (from the smallest) or descend (from the largest), when a
        // rotation makes them monotonic.
        let nout = hullbuf.len();
        if nout >= 3 {
            let descents = (0..nout)
                .filter(|&i| hullbuf[i] > hullbuf[(i + 1) % nout])
                .count();
            let ascents = (0..nout)
                .filter(|&i| hullbuf[i] < hullbuf[(i + 1) % nout])
                .count();
            let start = if descents == 1 {
                (0..nout).min_by_key(|&i| hullbuf[i])
            } else if ascents == 1 {
                (0..nout).max_by_key(|&i| hullbuf[i])
            } else {
                None
            };
            if let Some(start) = start {
                hullbuf.rotate_left(start);
            }
        }
    }
    hullbuf.into_iter().map(|i| pts[i]).collect()
}

/// `cv2.approxPolyDP(pts, eps, True)` on an integer closed curve, OpenCV's Douglas-Peucker.
pub fn approx_poly_dp_closed(src: &[Pt], eps: f64) -> Vec<Pt> {
    let count = src.len();
    if count == 0 {
        return Vec::new();
    }
    let eps = eps * eps;
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut dst: Vec<Pt> = Vec::new();
    let mut pos = 0usize;
    let mut right_start = 0usize;
    let mut start_pt = src[0];
    let mut le_eps = false;
    let read = |pos: &mut usize| {
        let p = src[*pos];
        *pos += 1;
        if *pos >= count {
            *pos = 0;
        }
        p
    };
    for _ in 0..3 {
        let mut max_dist = 0.0f64;
        pos = (pos + right_start) % count;
        start_pt = read(&mut pos);
        for j in 1..count {
            let pt = read(&mut pos);
            let dx = (pt.0 - start_pt.0) as f64;
            let dy = (pt.1 - start_pt.1) as f64;
            let dist = dx * dx + dy * dy;
            if dist > max_dist {
                max_dist = dist;
                right_start = j;
            }
        }
        le_eps = max_dist <= eps;
    }
    if !le_eps {
        let slice_start = pos % count;
        let right_end = slice_start;
        let slice_end = (right_start + slice_start) % count;
        right_start = slice_end;
        stack.push((right_start, right_end));
        stack.push((slice_start, slice_end));
    } else {
        dst.push(start_pt);
    }
    while let Some((s_start, s_end)) = stack.pop() {
        let end_pt = src[s_end];
        pos = s_start;
        start_pt = read(&mut pos);
        if pos != s_end {
            let dx = (end_pt.0 - start_pt.0) as f64;
            let dy = (end_pt.1 - start_pt.1) as f64;
            let mut max_dist = 0.0f64;
            while pos != s_end {
                let pt = read(&mut pos);
                let dist =
                    ((pt.1 - start_pt.1) as f64 * dx - (pt.0 - start_pt.0) as f64 * dy).abs();
                if dist > max_dist {
                    max_dist = dist;
                    right_start = (pos + count - 1) % count;
                }
            }
            le_eps = max_dist * max_dist <= eps * (dx * dx + dy * dy);
        } else {
            le_eps = true;
            start_pt = src[s_start];
        }
        if le_eps {
            dst.push(start_pt);
        } else {
            stack.push((right_start, s_end));
            stack.push((s_start, right_start));
        }
    }
    // Clean-up: drop points on (almost) straight lines.
    let count = dst.len();
    let mut new_count = count;
    let mut pos = count - 1;
    let rd = |dst: &Vec<Pt>, pos: &mut usize| {
        let p = dst[*pos];
        *pos += 1;
        if *pos >= count {
            *pos = 0;
        }
        p
    };
    let mut start_pt = rd(&dst, &mut pos);
    let mut wpos = pos;
    let mut pt = rd(&dst, &mut pos);
    let mut i = 0;
    while i < count && new_count > 2 {
        let end_pt = rd(&dst, &mut pos);
        let dx = (end_pt.0 - start_pt.0) as f64;
        let dy = (end_pt.1 - start_pt.1) as f64;
        let dist = ((pt.0 - start_pt.0) as f64 * dy - (pt.1 - start_pt.1) as f64 * dx).abs();
        let inner = (pt.0 - start_pt.0) as f64 * (end_pt.0 - pt.0) as f64
            + (pt.1 - start_pt.1) as f64 * (end_pt.1 - pt.1) as f64;
        if dist * dist <= 0.5 * eps * (dx * dx + dy * dy) && dx != 0.0 && dy != 0.0 && inner >= 0.0
        {
            new_count -= 1;
            start_pt = end_pt;
            dst[wpos] = end_pt;
            wpos += 1;
            if wpos >= count {
                wpos = 0;
            }
            pt = rd(&dst, &mut pos);
            i += 2;
            continue;
        }
        start_pt = pt;
        dst[wpos] = pt;
        wpos += 1;
        if wpos >= count {
            wpos = 0;
        }
        pt = end_pt;
        i += 1;
    }
    dst.truncate(new_count);
    dst
}

/// The corners of `cv2.boxPoints(cv2.minAreaRect(pts))`: the smallest rectangle around the points (rotating
/// calipers over the hull's edges). The corner order does not matter to the callers (`portrait` reorders).
pub fn min_area_box(pts: &[Pt]) -> [[f32; 2]; 4] {
    let hull: Vec<(f64, f64)> = convex_hull(pts)
        .into_iter()
        .map(|p| (p.0 as f32 as f64, p.1 as f32 as f64))
        .collect();
    let n = hull.len();
    if n == 0 {
        return [[0.0; 2]; 4];
    }
    if n == 1 {
        let p = [hull[0].0 as f32, hull[0].1 as f32];
        return [p; 4];
    }
    if n == 2 {
        let a = [hull[0].0 as f32, hull[0].1 as f32];
        let b = [hull[1].0 as f32, hull[1].1 as f32];
        return [a, b, b, a];
    }
    let mut best: Option<(f64, [[f64; 2]; 4])> = None;
    for i in 0..n {
        let a = hull[i];
        let b = hull[(i + 1) % n];
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let len = (ex * ex + ey * ey).sqrt();
        if len == 0.0 {
            continue;
        }
        let (ux, uy) = (ex / len, ey / len);
        let (vx, vy) = (-uy, ux);
        let (mut umin, mut umax, mut vmin, mut vmax) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for &(px, py) in &hull {
            let (rx, ry) = (px - a.0, py - a.1);
            let u = rx * ux + ry * uy;
            let v = rx * vx + ry * vy;
            umin = umin.min(u);
            umax = umax.max(u);
            vmin = vmin.min(v);
            vmax = vmax.max(v);
        }
        let area = (umax - umin) * (vmax - vmin);
        if best.as_ref().is_none_or(|(b, _)| area < *b) {
            let corner = |u: f64, v: f64| [a.0 + u * ux + v * vx, a.1 + u * uy + v * vy];
            best = Some((
                area,
                [
                    corner(umin, vmin),
                    corner(umax, vmin),
                    corner(umax, vmax),
                    corner(umin, vmax),
                ],
            ));
        }
    }
    let (_, c) = best.expect("a hull with an edge");
    c.map(|p| [p[0] as f32, p[1] as f32])
}

/// `cv2.isContourConvex` of a float quadrilateral (float arithmetic, collinear points are not convex).
pub fn is_convex(q: &[[f32; 2]; 4]) -> bool {
    let n = 4;
    let mut prev = q[(n - 2 + n) % n];
    let mut cur = q[n - 1];
    let mut dx0 = cur[0] - prev[0];
    let mut dy0 = cur[1] - prev[1];
    let mut orientation = 0;
    for &p in q.iter() {
        prev = cur;
        cur = p;
        let dx = cur[0] - prev[0];
        let dy = cur[1] - prev[1];
        let dxdy0 = dx * dy0;
        let dydx0 = dy * dx0;
        orientation |= if dydx0 > dxdy0 {
            1
        } else if dydx0 < dxdy0 {
            2
        } else {
            3
        };
        if orientation == 3 {
            return false;
        }
        dx0 = dx;
        dy0 = dy;
    }
    true
}

/// OpenCV's `RNG` (multiply-with-carry), seeded as `fitLine` seeds it.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = (self.0 as u32 as u64)
            .wrapping_mul(4_164_903_690)
            .wrapping_add(self.0 >> 32);
        self.0 as u32
    }

    fn uniform(&mut self, a: i32, b: i32) -> i32 {
        if a == b {
            a
        } else {
            (self.next() % (b - a) as u32) as i32 + a
        }
    }
}

fn fit_line_wods(points: &[[f32; 2]], weights: &[f32]) -> [f32; 4] {
    let (mut x, mut y, mut x2, mut y2, mut xy, mut w) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
    for (p, &wi) in points.iter().zip(weights) {
        x += (wi * p[0]) as f64;
        y += (wi * p[1]) as f64;
        x2 += (wi * p[0] * p[0]) as f64;
        y2 += (wi * p[1] * p[1]) as f64;
        xy += (wi * p[0] * p[1]) as f64;
        w += wi as f64;
    }
    x /= w;
    y /= w;
    x2 /= w;
    y2 /= w;
    xy /= w;
    let dx2 = x2 - x * x;
    let dy2 = y2 - y * y;
    let dxy = xy - x * y;
    let t = ((2.0 * dxy).atan2(dx2 - dy2) as f32) / 2.0;
    [
        (t as f64).cos() as f32,
        (t as f64).sin() as f32,
        x as f32,
        y as f32,
    ]
}

fn calc_dist(points: &[[f32; 2]], line: &[f32; 4], dist: &mut [f32]) -> f64 {
    let (px, py) = (line[2], line[3]);
    let (nx, ny) = (line[1], -line[0]);
    let mut sum = 0.0f64;
    for (p, d) in points.iter().zip(dist.iter_mut()) {
        let (x, y) = (p[0] - px, p[1] - py);
        *d = (nx * x + ny * y).abs();
        sum += *d as f64;
    }
    sum
}

/// `cv2.fitLine(points, DIST_HUBER, 0, 0.01, 0.01)`: (vx, vy, x0, y0), OpenCV's iteratively reweighted fit
/// with its random restarts.
pub fn fit_line_huber(points: &[[f32; 2]]) -> [f32; 4] {
    let count = points.len();
    let eps = count as f64 * f32::EPSILON as f64;
    let (rdelta, adelta) = (0.01f32, 0.01f32);
    let c = 1.345f32;
    let mut min_err = f64::MAX;
    let mut err = 0.0f64;
    let mut rng = Rng(u64::MAX);
    let mut line = [0f32; 4];
    let mut w = vec![0f32; count];
    let mut r = vec![0f32; count];
    let mut line_prev = [0f32; 4];
    for _ in 0..20 {
        let mut first = true;
        w.iter_mut().for_each(|v| *v = 0.0);
        let mut i = 0;
        while i < count.min(10) {
            let j = rng.uniform(0, count as i32) as usize;
            if w[j] < f32::EPSILON {
                w[j] = 1.0;
                i += 1;
            }
        }
        let mut line_k = fit_line_wods(points, &w);
        for _ in 0..30 {
            if first {
                first = false;
            } else {
                let t = (line_k[0] * line_prev[0] + line_k[1] * line_prev[1]) as f64;
                let t = t.clamp(-1.0, 1.0);
                if t.acos().abs() < adelta as f64 {
                    let x = (line_k[2] - line_prev[2]).abs();
                    let y = (line_k[3] - line_prev[3]).abs();
                    let d = if x > y { x } else { y };
                    if d < rdelta {
                        break;
                    }
                }
            }
            err = calc_dist(points, &line_k, &mut r);
            if err < min_err {
                min_err = err;
                line = line_k;
                if err < eps {
                    break;
                }
            }
            for (wi, &d) in w.iter_mut().zip(&r) {
                *wi = if d < c { 1.0 } else { c / d };
            }
            let sum_w: f64 = w.iter().map(|&v| v as f64).sum();
            if sum_w.abs() > f32::EPSILON as f64 {
                let inv = 1.0 / sum_w;
                w.iter_mut().for_each(|v| *v = (*v as f64 * inv) as f32);
            } else {
                w.iter_mut().for_each(|v| *v = 1.0);
            }
            line_prev = line_k;
            line_k = fit_line_wods(points, &w);
        }
        if err < min_err {
            min_err = err;
            line = line_k;
            if err < eps {
                break;
            }
        }
    }
    line
}

/// OpenCV's `LUImpl` (partial pivoting) solving `a x = b` in place; false when singular.
fn lu_solve(a: &mut [[f64; 8]; 8], b: &mut [f64; 8]) -> bool {
    let m = 8;
    for i in 0..m {
        let mut k = i;
        for j in i + 1..m {
            if a[j][i].abs() > a[k][i].abs() {
                k = j;
            }
        }
        if a[k][i].abs() < f64::EPSILON * 10.0 {
            return false;
        }
        if k != i {
            a.swap(i, k);
            b.swap(i, k);
        }
        let d = -1.0 / a[i][i];
        for j in i + 1..m {
            let alpha = a[j][i] * d;
            for k in i + 1..m {
                a[j][k] += alpha * a[i][k];
            }
            b[j] += alpha * b[i];
        }
    }
    for i in (0..m).rev() {
        let mut s = b[i];
        for k in i + 1..m {
            s -= a[i][k] * b[k];
        }
        b[i] = s / a[i][i];
    }
    true
}

/// `cv2.getPerspectiveTransform(src, dst)`: the 3x3 matrix, row-major.
pub fn perspective_transform(src: &[[f32; 2]; 4], dst: &[[f32; 2]; 4]) -> Option<[f64; 9]> {
    let mut a = [[0f64; 8]; 8];
    let mut b = [0f64; 8];
    for i in 0..4 {
        let (sx, sy) = (src[i][0], src[i][1]);
        let (dx, dy) = (dst[i][0], dst[i][1]);
        a[i][0] = sx as f64;
        a[i + 4][3] = sx as f64;
        a[i][1] = sy as f64;
        a[i + 4][4] = sy as f64;
        a[i][2] = 1.0;
        a[i + 4][5] = 1.0;
        a[i][6] = (-sx * dx) as f64;
        a[i][7] = (-sy * dx) as f64;
        a[i + 4][6] = (-sx * dy) as f64;
        a[i + 4][7] = (-sy * dy) as f64;
        b[i] = dx as f64;
        b[i + 4] = dy as f64;
    }
    if !lu_solve(&mut a, &mut b) {
        return None;
    }
    Some([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], 1.0])
}

/// `cv2.invert` of a 3x3 matrix (OpenCV's closed form); `None` when singular.
fn invert3(m: &[f64; 9]) -> Option<[f64; 9]> {
    let s = |y: usize, x: usize| m[y * 3 + x];
    let d = s(0, 0) * (s(1, 1) * s(2, 2) - s(1, 2) * s(2, 1))
        - s(0, 1) * (s(1, 0) * s(2, 2) - s(1, 2) * s(2, 0))
        + s(0, 2) * (s(1, 0) * s(2, 1) - s(1, 1) * s(2, 0));
    if d == 0.0 {
        return None;
    }
    let d = 1.0 / d;
    Some([
        (s(1, 1) * s(2, 2) - s(1, 2) * s(2, 1)) * d,
        (s(0, 2) * s(2, 1) - s(0, 1) * s(2, 2)) * d,
        (s(0, 1) * s(1, 2) - s(0, 2) * s(1, 1)) * d,
        (s(1, 2) * s(2, 0) - s(1, 0) * s(2, 2)) * d,
        (s(0, 0) * s(2, 2) - s(0, 2) * s(2, 0)) * d,
        (s(0, 2) * s(1, 0) - s(0, 0) * s(1, 2)) * d,
        (s(1, 0) * s(2, 1) - s(1, 1) * s(2, 0)) * d,
        (s(0, 1) * s(2, 0) - s(0, 0) * s(2, 1)) * d,
        (s(0, 0) * s(1, 1) - s(0, 1) * s(1, 0)) * d,
    ])
}

/// `cv2.warpPerspective(img, m, (w, h), INTER_LINEAR, BORDER_REPLICATE)` (INTER_AREA is the same there), as
/// OpenCV 5 computes it: source coordinates in double through the inverse matrix, divided and rounded to float,
/// bilinear interpolation in float, rounded half to even.
pub fn warp_perspective(img: &RgbImage, m: &[f64; 9], w: u32, h: u32) -> RgbImage {
    let mut out = RgbImage::new(w, h);
    let Some(inv) = invert3(m) else {
        return out;
    };
    let (sw, sh) = (img.width() as i64, img.height() as i64);
    let src = img.as_raw();
    let dst: &mut [u8] = &mut out;
    for y in 0..h as usize {
        let fy = y as f64;
        for x in 0..w as usize {
            let fx = x as f64;
            let xn = inv[0] * fx + inv[1] * fy + inv[2];
            let yn = inv[3] * fx + inv[4] * fy + inv[5];
            let wn = inv[6] * fx + inv[7] * fy + inv[8];
            let sx = (xn / wn) as f32;
            let sy = (yn / wn) as f32;
            let (fx0, fy0) = (sx.floor(), sy.floor());
            let (ax, ay) = (sx - fx0, sy - fy0);
            // Clamped first: only the border pixel matters outside, and +1 cannot overflow.
            let ix = (fx0 as i64).clamp(-1, sw);
            let iy = (fy0 as i64).clamp(-1, sh);
            let cx = [ix.clamp(0, sw - 1), (ix + 1).clamp(0, sw - 1)];
            let cy = [iy.clamp(0, sh - 1), (iy + 1).clamp(0, sh - 1)];
            let o = (y * w as usize + x) * 3;
            for c in 0..3 {
                let p = |yy: i64, xx: i64| src[((yy * sw + xx) * 3) as usize + c] as f32;
                let (p00, p01) = (p(cy[0], cx[0]), p(cy[0], cx[1]));
                let (p10, p11) = (p(cy[1], cx[0]), p(cy[1], cx[1]));
                let v0 = p00 + ax * (p01 - p00);
                let v1 = p10 + ax * (p11 - p10);
                let v = v0 + ay * (v1 - v0);
                dst[o + c] = v.round_ties_even().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(w: usize, h: usize, on: impl Fn(usize, usize) -> bool) -> Gray {
        let mut g = Gray::new(w, h);
        for y in 0..h {
            for x in 0..w {
                if on(x, y) {
                    g.data[y * w + x] = 255;
                }
            }
        }
        g
    }

    // Expected values below are cv2 5.1.0's on the same inputs.

    #[test]
    fn contours_of_a_rectangle_and_a_ring() {
        let rect = gray(10, 8, |x, y| (2..6).contains(&x) && (1..5).contains(&y));
        assert_eq!(
            find_contours(&rect, true),
            vec![vec![(2, 1), (2, 4), (5, 4), (5, 1)]]
        );
        let ring = gray(10, 8, |x, y| {
            (1..9).contains(&x)
                && (1..7).contains(&y)
                && !((4..6).contains(&x) && (3..5).contains(&y))
        });
        assert_eq!(
            find_contours(&ring, false),
            vec![
                vec![
                    (3, 3),
                    (4, 2),
                    (5, 2),
                    (6, 3),
                    (6, 4),
                    (5, 5),
                    (4, 5),
                    (3, 4)
                ],
                vec![(1, 1), (1, 6), (8, 6), (8, 1)],
            ]
        );
        assert_eq!(
            find_contours(&ring, true),
            vec![vec![(1, 1), (1, 6), (8, 6), (8, 1)]]
        );
    }

    #[test]
    fn hull_and_polygon_approximation() {
        let pts = [(0, 0), (0, 10), (3, 10), (6, 10), (6, 0), (3, 1)];
        assert_eq!(convex_hull(&pts), vec![(6, 0), (6, 10), (0, 10), (0, 0)]);
        let poly = [
            (0, 0),
            (5, 1),
            (10, 0),
            (11, 5),
            (10, 10),
            (5, 9),
            (0, 10),
            (-1, 5),
        ];
        assert_eq!(
            approx_poly_dp_closed(&poly, 1.5),
            vec![(0, 0), (10, 0), (10, 10), (0, 10)]
        );
        assert_eq!(arc_length_closed(&[(0, 0), (3, 0), (3, 4)]), 12.0);
        assert_eq!(contour_area(&[(0, 0), (4, 0), (4, 3), (0, 3)]), 12.0);
    }

    #[test]
    fn min_area_box_of_a_rotated_square() {
        let b = min_area_box(&[(5, 0), (10, 5), (5, 10), (0, 5)]);
        for p in [[5.0, 0.0], [10.0, 5.0], [5.0, 10.0], [0.0, 5.0]] {
            assert!(b
                .iter()
                .any(|q| (q[0] - p[0]).abs() < 1e-4 && (q[1] - p[1]).abs() < 1e-4));
        }
    }

    #[test]
    fn perspective_transform_of_collinear_points_is_none() {
        let line = [[0.0, 0.0], [1.0, 1.0], [2.0, 2.0], [3.0, 3.0]];
        let dst = [[0.0, 0.0], [9.0, 0.0], [9.0, 9.0], [0.0, 9.0]];
        assert!(perspective_transform(&line, &dst).is_none());
        let m = perspective_transform(&dst, &dst).unwrap();
        for (a, b) in m.iter().zip([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]) {
            assert!((a - b).abs() < 1e-9);
        }
    }

    #[test]
    fn fit_line_ignores_an_outlier() {
        let mut pts: Vec<[f32; 2]> = (0..20).map(|i| [i as f32, 2.0 * i as f32 + 1.0]).collect();
        pts.push([10.0, 80.0]);
        let [vx, vy, x0, y0] = fit_line_huber(&pts);
        assert!((vy / vx - 2.0).abs() < 0.05, "slope {}", vy / vx);
        assert!((y0 - (2.0 * x0 + 1.0)).abs() < 0.5);
    }

    #[test]
    fn degenerate_images_do_not_panic() {
        for (w, h) in [(1, 1), (1, 9), (9, 1), (0, 5), (5, 0)] {
            let g = gray(w, h, |x, y| (x + y) % 2 == 0);
            let e = canny(&gaussian5(&g), 20.0, 60.0);
            let d = dilate(&e, 5);
            let f = fill_outer(&close(&d, 15));
            assert_eq!((f.w, f.h), (w, h));
            let _ = erode(&f, 13);
            let _ = find_contours(&g, false);
            let _ = hough_lines(&e, 20);
            let _ = sobel_magnitude(&g);
        }
    }

    #[test]
    fn warp_with_far_or_degenerate_points_does_not_panic() {
        let img = RgbImage::from_pixel(4, 4, image::Rgb([9, 9, 9]));
        let far = [[-1e30, -1e30], [1e30, -1e30], [1e30, 1e30], [-1e30, 1e30]];
        let dst = [[0.0, 0.0], [7.0, 0.0], [7.0, 9.0], [0.0, 9.0]];
        if let Some(m) = perspective_transform(&far, &dst) {
            let _ = warp_perspective(&img, &m, 8, 10);
        }
        let m = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1e-300, 0.0, 0.0];
        let _ = warp_perspective(&img, &m, 8, 10);
    }
}
