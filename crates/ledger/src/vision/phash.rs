//! 256-bit perceptual hash of a straightened card, bit for bit the one of `cardledger_vision.phash`.
//!
//! Recipe: keep the inside of the card ([`INNER`]), gray = 0.299 R + 0.587 G + 0.114 B in f64 stored as f32,
//! INTER_AREA to 64x64, orthonormal DCT-II in f64, top-left 16x16 block, threshold at its median (strictly
//! greater), bits packed row-major, most significant bit first.

use image::{imageops, RgbImage};

use super::images::{resize_area_gray, GrayF32};

/// `(width, height)` of a card, 63x88 proportion.
pub const CARD_SIZE: (u32, u32) = (488, 680);
/// `(x0, y0, x1, y1)`: the part of the card that is hashed, fractions of its size.
pub const INNER: (f64, f64, f64, f64) = (0.05, 0.04, 0.95, 0.96);
const N: usize = 64;
const K: usize = 16;

/// Python's `round` (half to even) of a non-negative fraction of a size.
fn round(v: f64) -> u32 {
    v.round_ties_even() as u32
}

/// The part of a straightened card image that the hash reads (see [`INNER`]).
pub fn inner(card: &RgbImage) -> RgbImage {
    let (w, h) = card.dimensions();
    let (x0, y0, x1, y1) = INNER;
    let (cx0, cx1) = (round(x0 * w as f64), round(x1 * w as f64));
    let (cy0, cy1) = (round(y0 * h as f64), round(y1 * h as f64));
    imageops::crop_imm(
        card,
        cx0,
        cy0,
        cx1.saturating_sub(cx0),
        cy1.saturating_sub(cy0),
    )
    .to_image()
}

/// `C[k, i]` of the DCT-II matrix, as numpy computes it.
fn dct_matrix() -> Vec<f64> {
    let n = N as f64;
    let mut c = vec![0.0; N * N];
    for k in 0..N {
        for i in 0..N {
            let mut v = (std::f64::consts::PI * (2 * i + 1) as f64 * k as f64 / (2.0 * n)).cos()
                * (2.0 / n).sqrt();
            if k == 0 {
                v /= 2f64.sqrt();
            }
            c[k * N + i] = v;
        }
    }
    c
}

/// 256-bit pHash of a straightened card image of any size.
pub fn hash_card(card: &RgbImage) -> [u8; 32] {
    let crop = inner(card);
    let mut gray = GrayF32::new(crop.width().max(1), crop.height().max(1));
    for (x, y, p) in crop.enumerate_pixels() {
        let v = 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
        gray.put_pixel(x, y, image::Luma([v as f32]));
    }
    let small = resize_area_gray(&gray, N as u32, N as u32);
    let x: Vec<f64> = small.as_raw().iter().map(|&v| v as f64).collect();
    let c = dct_matrix();

    // Only the top-left KxK block of C X C^T is needed: T = C[:K] X (KxN), Y = T C[:K]^T.
    let mut t = vec![0.0; K * N];
    for k in 0..K {
        for j in 0..N {
            let mut s = 0.0;
            for i in 0..N {
                s += c[k * N + i] * x[i * N + j];
            }
            t[k * N + j] = s;
        }
    }
    let mut low = [0.0f64; K * K];
    for k in 0..K {
        for l in 0..K {
            let mut s = 0.0;
            for j in 0..N {
                s += t[k * N + j] * c[l * N + j];
            }
            low[k * K + l] = s;
        }
    }

    let mut sorted = low;
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = (sorted[K * K / 2 - 1] + sorted[K * K / 2]) / 2.0;
    let mut out = [0u8; 32];
    for (i, &v) in low.iter().enumerate() {
        if v > median {
            out[i / 8] |= 0x80 >> (i % 8);
        }
    }
    out
}

/// Hamming distance of two hashes.
pub fn hamming(a: &[u8; 32], b: &[u8; 32]) -> u32 {
    a.iter().zip(b).map(|(x, y)| (x ^ y).count_ones()).sum()
}
