//! Image decoding as `cardledger_vision.images.decode`, and OpenCV's `resize(INTER_AREA)`.

use std::io::Cursor;

use image::{imageops, DynamicImage, ImageBuffer, ImageDecoder, ImageReader, Luma, Rgb, RgbImage};

use super::phash::{hash_card, CARD_SIZE};

/// Grey under the transparent pixels of a PNG.
pub const BACKGROUND: f32 = 128.0;

/// One channel of f32, the gray image the hash resizes.
pub type GrayF32 = ImageBuffer<Luma<f32>, Vec<f32>>;

/// The upright RGB card in the image bytes, or `None` if they don't decode.
///
/// Transparent pixels are laid on mid-grey; the EXIF orientation of an opaque image is applied (OpenCV does it
/// for `IMREAD_COLOR` and not for the alpha path); a landscape image is turned 90 degrees clockwise, so it
/// compares with the portrait output of the detection.
pub fn decode(data: &[u8]) -> Option<RgbImage> {
    let mut decoder = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().ok();
    let image = DynamicImage::from_decoder(decoder).ok()?;
    let mut rgb = match image {
        DynamicImage::ImageRgba8(_)
        | DynamicImage::ImageRgba16(_)
        | DynamicImage::ImageRgba32F(_) => composite(image)?,
        other => {
            let mut other = other;
            if let Some(o) = orientation {
                other.apply_orientation(o);
            }
            other.to_rgb8()
        }
    };
    if rgb.width() > rgb.height() {
        rgb = imageops::rotate90(&rgb);
    }
    Some(rgb)
}

/// RGBA over [`BACKGROUND`], as the Python does it: `round(c * a + 128 * (1 - a))` with `a = alpha / 255` in f32.
fn composite(image: DynamicImage) -> Option<RgbImage> {
    let rgba8 = match image {
        DynamicImage::ImageRgba8(i) => i,
        DynamicImage::ImageRgba16(i) => ImageBuffer::from_fn(i.width(), i.height(), |x, y| {
            let p = i.get_pixel(x, y);
            image::Rgba(p.0.map(|v| (v as f32 / 257.0).round_ties_even() as u8))
        }),
        _ => return None,
    };
    Some(ImageBuffer::from_fn(
        rgba8.width(),
        rgba8.height(),
        |x, y| {
            let p = rgba8.get_pixel(x, y);
            let a = p[3] as f32 / 255.0;
            Rgb([0, 1, 2]
                .map(|i| (p[i] as f32 * a + BACKGROUND * (1.0 - a)).round_ties_even() as u8))
        },
    ))
}

/// The hash of a decoded catalog image (see [`decode`]), as the index stores it: resized to [`CARD_SIZE`] first.
pub fn card_hash(image: &RgbImage) -> [u8; 32] {
    let (w, h) = CARD_SIZE;
    if image.dimensions() == (w, h) {
        hash_card(image)
    } else {
        hash_card(&resize_area(image, w, h))
    }
}

/// One entry of OpenCV's `computeResizeAreaTab`.
struct Alpha {
    di: usize,
    si: usize,
    alpha: f32,
}

fn area_tab(ssize: usize, dsize: usize, scale: f64) -> Vec<Alpha> {
    let mut tab = Vec::new();
    for dx in 0..dsize {
        let fsx1 = dx as f64 * scale;
        let fsx2 = fsx1 + scale;
        let cell = scale.min(ssize as f64 - fsx1);
        let sx2 = (fsx2.floor() as usize).min(ssize - 1);
        let sx1 = (fsx1.ceil() as usize).min(sx2);
        if sx1 as f64 - fsx1 > 1e-3 {
            tab.push(Alpha {
                di: dx,
                si: sx1 - 1,
                alpha: ((sx1 as f64 - fsx1) / cell) as f32,
            });
        }
        for sx in sx1..sx2 {
            tab.push(Alpha {
                di: dx,
                si: sx,
                alpha: (1.0 / cell) as f32,
            });
        }
        if fsx2 - sx2 as f64 > 1e-3 {
            tab.push(Alpha {
                di: dx,
                si: sx2,
                alpha: ((fsx2 - sx2 as f64).min(1.0).min(cell) / cell) as f32,
            });
        }
    }
    tab
}

/// `cv2.resize(src, (dw, dh), interpolation=INTER_AREA)` on interleaved samples (`cn` channels), in f32 arithmetic
/// like OpenCV. `from` and `to` convert a sample to f32 and back (with OpenCV's rounding for integers).
fn resize_area_raw<T: Copy + Default>(
    src: &[T],
    (sw, sh): (usize, usize),
    cn: usize,
    (dw, dh): (usize, usize),
    from: impl Fn(T) -> f32,
    to: impl Fn(f32) -> T,
) -> Vec<T> {
    let mut dst = vec![T::default(); dw * dh * cn];
    if dw == sw && dh == sh {
        dst.copy_from_slice(src);
        return dst;
    }
    let scale_x = sw as f64 / dw as f64;
    let scale_y = sh as f64 / dh as f64;
    if scale_x < 1.0 || scale_y < 1.0 {
        // OpenCV falls back to INTER_LINEAR when it would enlarge.
        return resize_linear(src, (sw, sh), cn, (dw, dh), from, to);
    }
    let (isx, isy) = (scale_x as usize, scale_y as usize);
    if isx as f64 == scale_x && isy as f64 == scale_y {
        // ResizeAreaFast: the plain average of the isx x isy window.
        let k = 1.0 / (isx * isy) as f32;
        for dy in 0..dh {
            for dx in 0..dw {
                for c in 0..cn {
                    let mut sum = 0.0f32;
                    for y in 0..isy {
                        for x in 0..isx {
                            sum += from(src[((dy * isy + y) * sw + dx * isx + x) * cn + c]);
                        }
                    }
                    dst[(dy * dw + dx) * cn + c] = to(sum * k);
                }
            }
        }
        return dst;
    }
    let xtab = area_tab(sw, dw, scale_x);
    let ytab = area_tab(sh, dh, scale_y);
    let row = dw * cn;
    let mut buf = vec![0.0f32; row];
    let mut sum = vec![0.0f32; row];
    let mut prev_dy = ytab[0].di;
    for t in &ytab {
        buf.iter_mut().for_each(|v| *v = 0.0);
        let s = &src[t.si * sw * cn..(t.si + 1) * sw * cn];
        for a in &xtab {
            for c in 0..cn {
                buf[a.di * cn + c] += from(s[a.si * cn + c]) * a.alpha;
            }
        }
        if t.di != prev_dy {
            for x in 0..row {
                dst[prev_dy * row + x] = to(sum[x]);
                sum[x] = t.alpha * buf[x];
            }
            prev_dy = t.di;
        } else {
            for x in 0..row {
                sum[x] += t.alpha * buf[x];
            }
        }
    }
    for x in 0..row {
        dst[prev_dy * row + x] = to(sum[x]);
    }
    dst
}

/// Bilinear with half-pixel centres, what OpenCV does when INTER_AREA would enlarge. Not bit-exact for u8
/// (OpenCV uses 11-bit fixed point there); the catalog images are never enlarged.
fn resize_linear<T: Copy + Default>(
    src: &[T],
    (sw, sh): (usize, usize),
    cn: usize,
    (dw, dh): (usize, usize),
    from: impl Fn(T) -> f32,
    to: impl Fn(f32) -> T,
) -> Vec<T> {
    let mut dst = vec![T::default(); dw * dh * cn];
    let (fx, fy) = (sw as f32 / dw as f32, sh as f32 / dh as f32);
    for dy in 0..dh {
        let sy = ((dy as f32 + 0.5) * fy - 0.5).max(0.0);
        let y0 = (sy.floor() as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let wy = sy - y0 as f32;
        for dx in 0..dw {
            let sx = ((dx as f32 + 0.5) * fx - 0.5).max(0.0);
            let x0 = (sx.floor() as usize).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let wx = sx - x0 as f32;
            for c in 0..cn {
                let p = |y: usize, x: usize| from(src[(y * sw + x) * cn + c]);
                let top = p(y0, x0) * (1.0 - wx) + p(y0, x1) * wx;
                let bottom = p(y1, x0) * (1.0 - wx) + p(y1, x1) * wx;
                dst[(dy * dw + dx) * cn + c] = to(top * (1.0 - wy) + bottom * wy);
            }
        }
    }
    dst
}

/// `cv2.resize(INTER_AREA)` of an 8-bit RGB image (results rounded and saturated like `saturate_cast<uchar>`).
pub fn resize_area(image: &RgbImage, w: u32, h: u32) -> RgbImage {
    let data = resize_area_raw(
        image.as_raw(),
        (image.width() as usize, image.height() as usize),
        3,
        (w as usize, h as usize),
        |v: u8| v as f32,
        |v| v.round_ties_even().clamp(0.0, 255.0) as u8,
    );
    RgbImage::from_raw(w, h, data).expect("sized buffer")
}

/// `cv2.resize(INTER_AREA)` of a float32 gray image.
pub fn resize_area_gray(image: &GrayF32, w: u32, h: u32) -> GrayF32 {
    let data = resize_area_raw(
        image.as_raw(),
        (image.width() as usize, image.height() as usize),
        1,
        (w as usize, h as usize),
        |v: f32| v,
        |v| v,
    );
    GrayF32::from_raw(w, h, data).expect("sized buffer")
}
