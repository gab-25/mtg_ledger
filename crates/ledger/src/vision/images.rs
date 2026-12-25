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
            to_rgb8_like_opencv(other)
        }
    };
    if rgb.width() > rgb.height() {
        rgb = imageops::rotate90(&rgb);
    }
    Some(rgb)
}

/// Largest photo `decode_color` decodes (pixels); a frame from a webcam is a few megapixels.
pub const MAX_PHOTO_PIXELS: u64 = 50_000_000;

/// The photo in the image bytes as `cv2.imdecode(IMREAD_COLOR)` reads it: EXIF orientation applied, alpha
/// dropped, never turned; `None` if they don't decode or have more than [`MAX_PHOTO_PIXELS`].
pub fn decode_color(data: &[u8]) -> Option<RgbImage> {
    let mut decoder = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (w, h) = decoder.dimensions();
    if w as u64 * h as u64 > MAX_PHOTO_PIXELS {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        image.apply_orientation(o);
    }
    Some(to_rgb8_like_opencv(image))
}

/// RGB8 of an opaque image. OpenCV's `IMREAD_COLOR` keeps the high byte of 16-bit samples (`>> 8`).
fn to_rgb8_like_opencv(image: DynamicImage) -> RgbImage {
    let high = |v: u16| (v >> 8) as u8;
    match image {
        DynamicImage::ImageRgb16(i) => ImageBuffer::from_fn(i.width(), i.height(), |x, y| {
            Rgb(i.get_pixel(x, y).0.map(high))
        }),
        DynamicImage::ImageLuma16(i) => ImageBuffer::from_fn(i.width(), i.height(), |x, y| {
            let g = high(i.get_pixel(x, y)[0]);
            Rgb([g, g, g])
        }),
        DynamicImage::ImageLumaA16(i) => ImageBuffer::from_fn(i.width(), i.height(), |x, y| {
            let g = high(i.get_pixel(x, y)[0]);
            Rgb([g, g, g])
        }),
        DynamicImage::ImageRgba16(i) => ImageBuffer::from_fn(i.width(), i.height(), |x, y| {
            let p = i.get_pixel(x, y).0;
            Rgb([high(p[0]), high(p[1]), high(p[2])])
        }),
        other => other.to_rgb8(),
    }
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

/// A sample type `cv2.resize` works on.
trait Sample: Copy + Default {
    const U8: bool;
    fn to_f32(self) -> f32;
    fn from_f32(v: f32) -> Self;
    /// The resize that OpenCV runs when a dimension is enlarged (INTER_AREA turns into area-mode bilinear).
    fn enlarge(src: &[Self], size: (usize, usize), cn: usize, dsize: (usize, usize)) -> Vec<Self>;
}

impl Sample for u8 {
    const U8: bool = true;
    fn to_f32(self) -> f32 {
        self as f32
    }
    fn from_f32(v: f32) -> Self {
        v.round_ties_even().clamp(0.0, 255.0) as u8
    }
    fn enlarge(
        src: &[u8],
        (sw, sh): (usize, usize),
        cn: usize,
        (dw, dh): (usize, usize),
    ) -> Vec<u8> {
        // Fixed point, INTER_RESIZE_COEF_BITS = 11: horizontal pass in i32, then the vertical pass the way the
        // vectorised OpenCV code does it (inputs shifted by 4, products kept as their high 16 bits).
        const UNIT: f32 = 2048.0;
        let coef = |f: f32| ((1.0 - f) * UNIT).round_ties_even() as i32;
        let coef1 = |f: f32| (f * UNIT).round_ties_even() as i32;
        let (xs, xf) = linear_coefs(sw, dw);
        let (ys, yf) = linear_coefs(sh, dh);
        let row = dw * cn;
        let mut h = vec![0i32; sh * row];
        for y in 0..sh {
            let s = &src[y * sw * cn..(y + 1) * sw * cn];
            for dx in 0..dw {
                let (x0, x1) = (xs[dx], (xs[dx] + 1).min(sw - 1));
                let (a0, a1) = (coef(xf[dx]), coef1(xf[dx]));
                for c in 0..cn {
                    h[y * row + dx * cn + c] =
                        s[x0 * cn + c] as i32 * a0 + s[x1 * cn + c] as i32 * a1;
                }
            }
        }
        let mut dst = vec![0u8; dh * row];
        for dy in 0..dh {
            let (r0, r1) = (ys[dy], (ys[dy] + 1).min(sh - 1));
            let (b0, b1) = (coef(yf[dy]), coef1(yf[dy]));
            for x in 0..row {
                let v =
                    (((h[r0 * row + x] >> 4) * b0) >> 16) + (((h[r1 * row + x] >> 4) * b1) >> 16);
                dst[dy * row + x] = ((v + 2) >> 2).clamp(0, 255) as u8;
            }
        }
        dst
    }
}

impl Sample for f32 {
    const U8: bool = false;
    fn to_f32(self) -> f32 {
        self
    }
    fn from_f32(v: f32) -> Self {
        v
    }
    fn enlarge(
        src: &[f32],
        (sw, sh): (usize, usize),
        cn: usize,
        (dw, dh): (usize, usize),
    ) -> Vec<f32> {
        let (xs, xf) = linear_coefs(sw, dw);
        let (ys, yf) = linear_coefs(sh, dh);
        let row = dw * cn;
        let mut h = vec![0f32; sh * row];
        for y in 0..sh {
            let s = &src[y * sw * cn..(y + 1) * sw * cn];
            for dx in 0..dw {
                let (x0, x1) = (xs[dx], (xs[dx] + 1).min(sw - 1));
                for c in 0..cn {
                    h[y * row + dx * cn + c] =
                        s[x0 * cn + c] * (1.0 - xf[dx]) + s[x1 * cn + c] * xf[dx];
                }
            }
        }
        let mut dst = vec![0f32; dh * row];
        for dy in 0..dh {
            let (r0, r1) = (ys[dy], (ys[dy] + 1).min(sh - 1));
            for x in 0..row {
                dst[dy * row + x] = h[r0 * row + x] * (1.0 - yf[dy]) + h[r1 * row + x] * yf[dy];
            }
        }
        dst
    }
}

/// Source index and fraction of every destination index in OpenCV's area-mode bilinear (`resizeGeneric_`).
fn linear_coefs(ssize: usize, dsize: usize) -> (Vec<usize>, Vec<f32>) {
    let inv = dsize as f64 / ssize as f64;
    let scale = 1.0 / inv;
    (0..dsize)
        .map(|d| {
            let mut sx = (d as f64 * scale).floor() as usize;
            let mut fx = ((d + 1) as f64 - (sx + 1) as f64 * inv) as f32;
            fx = if fx <= 0.0 { 0.0 } else { fx - fx.floor() };
            if sx + 1 >= ssize {
                fx = 0.0;
                sx = ssize - 1;
            }
            (sx, fx)
        })
        .unzip()
}

/// `cv2.resize(src, (dw, dh), interpolation=INTER_AREA)` on interleaved samples (`cn` channels), in the f32
/// arithmetic of OpenCV.
fn resize_area_raw<T: Sample>(
    src: &[T],
    (sw, sh): (usize, usize),
    cn: usize,
    (dw, dh): (usize, usize),
) -> Vec<T> {
    if dw == 0 || dh == 0 || sw == 0 || sh == 0 {
        return vec![T::default(); dw * dh * cn];
    }
    if dw == sw && dh == sh {
        return src.to_vec();
    }
    // As cv::resize: the scale is the reciprocal of the ratio of the sizes.
    let scale_x = 1.0 / (dw as f64 / sw as f64);
    let scale_y = 1.0 / (dh as f64 / sh as f64);
    resize_area_scaled(src, (sw, sh), cn, (dw, dh), (scale_x, scale_y))
}

/// The resize with the scales given (`cv2.resize(src, None, fx, fy)` uses `1 / fx`, not the ratio of the sizes).
fn resize_area_scaled<T: Sample>(
    src: &[T],
    (sw, sh): (usize, usize),
    cn: usize,
    (dw, dh): (usize, usize),
    (scale_x, scale_y): (f64, f64),
) -> Vec<T> {
    if scale_x < 1.0 || scale_y < 1.0 {
        return T::enlarge(src, (sw, sh), cn, (dw, dh));
    }
    let (isx, isy) = (scale_x.round() as usize, scale_y.round() as usize);
    if (scale_x - isx as f64).abs() < f64::EPSILON && (scale_y - isy as f64).abs() < f64::EPSILON {
        // ResizeAreaFast: the average of the isx x isy window. u8 2x2 is (sum + 2) >> 2, the others
        // round(sum * (1 / area)) in f32.
        let k = 1.0 / (isx * isy) as f32;
        let mut dst = vec![T::default(); dw * dh * cn];
        for dy in 0..dh {
            for dx in 0..dw {
                for c in 0..cn {
                    let mut sum = 0.0f32;
                    for y in 0..isy {
                        for x in 0..isx {
                            sum += src[((dy * isy + y) * sw + dx * isx + x) * cn + c].to_f32();
                        }
                    }
                    dst[(dy * dw + dx) * cn + c] = if T::U8 && isx == 2 && isy == 2 {
                        T::from_f32(((sum as u32 + 2) >> 2) as f32)
                    } else {
                        T::from_f32(sum * k)
                    };
                }
            }
        }
        return dst;
    }
    let mut dst = vec![T::default(); dw * dh * cn];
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
                buf[a.di * cn + c] += s[a.si * cn + c].to_f32() * a.alpha;
            }
        }
        if t.di != prev_dy {
            for x in 0..row {
                dst[prev_dy * row + x] = T::from_f32(sum[x]);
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
        dst[prev_dy * row + x] = T::from_f32(sum[x]);
    }
    dst
}

/// `cv2.resize(INTER_AREA)` of an 8-bit RGB image, bit-exact with OpenCV (reductions and enlargements).
pub fn resize_area(image: &RgbImage, w: u32, h: u32) -> RgbImage {
    let data = resize_area_raw(
        image.as_raw(),
        (image.width() as usize, image.height() as usize),
        3,
        (w as usize, h as usize),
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
    );
    GrayF32::from_raw(w, h, data).expect("sized buffer")
}

/// `cv2.resize(src, None, fx=f, fy=f, interpolation=INTER_AREA)` of 8-bit samples (`cn` channels) for `f` < 1:
/// the output and its size.
pub fn resize_area_u8_by(
    src: &[u8],
    (sw, sh): (usize, usize),
    cn: usize,
    f: f64,
) -> (Vec<u8>, (usize, usize)) {
    let dw = (sw as f64 * f).round_ties_even() as usize;
    let dh = (sh as f64 * f).round_ties_even() as usize;
    if dw == 0 || dh == 0 || sw == 0 || sh == 0 {
        return (vec![0; dw * dh * cn], (dw, dh));
    }
    let scale = 1.0 / f;
    (
        resize_area_scaled(src, (sw, sh), cn, (dw, dh), (scale, scale)),
        (dw, dh),
    )
}
