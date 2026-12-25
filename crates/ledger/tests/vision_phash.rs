//! pHash and image decoding of the `vision` module, against the golden fixtures of `cardledger_vision`.

use std::io::Cursor;
use std::path::PathBuf;

use image::{ImageBuffer, ImageFormat, Luma, Rgb, RgbImage, Rgba, RgbaImage};
use ledger::vision::images::{card_hash, decode, resize_area, resize_area_gray, GrayF32};
use ledger::vision::phash::{hamming, hash_card, inner, CARD_SIZE, INNER};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vision")
}

fn expected() -> Value {
    serde_json::from_slice(&std::fs::read(dir().join("expected.json")).unwrap()).unwrap()
}

fn card_bytes(name: &str) -> Vec<u8> {
    std::fs::read(dir().join("cards").join(name)).unwrap()
}

fn card(n: u32) -> RgbImage {
    decode(&card_bytes(&format!("{n}.png"))).expect("fixture card decodes")
}

fn hex(h: &[u8; 32]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn encode(img: &RgbImage, fmt: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, fmt).unwrap();
    out.into_inner()
}

#[test]
fn constants_are_those_of_the_reference() {
    assert_eq!(CARD_SIZE, (488, 680));
    assert_eq!(INNER, (0.05, 0.04, 0.95, 0.96));
}

#[test]
fn hash_is_stable() {
    let img = card(1);
    assert_eq!(hash_card(&img), hash_card(&img.clone()));
}

#[test]
fn same_card_resized_and_jpeg_is_close() {
    let img = card(1);
    let small = resize_area(&img, 146, 204);
    let back = decode(&encode(&small, ImageFormat::Jpeg)).unwrap();
    assert!(hamming(&hash_card(&img), &hash_card(&back)) <= 20);
}

#[test]
fn different_cards_are_far() {
    assert!(hamming(&hash_card(&card(1)), &hash_card(&card(2))) >= 80);
}

#[test]
fn hamming_counts_the_differing_bits() {
    let a = [0u8; 32];
    let mut b = [0u8; 32];
    b[0] = 0b1000_0001;
    b[31] = 0xff;
    assert_eq!(hamming(&a, &b), 10);
    assert_eq!(hamming(&b, &b), 0);
}

#[test]
fn hash_equals_python_on_every_fixture_card() {
    let exp = expected();
    for n in 1..=12 {
        let want = exp["cards"][format!("{n}.png")]["hash"].as_str().unwrap();
        let img = card(n);
        assert_eq!(hex(&hash_card(&img)), want, "hash_card of card {n}");
        assert_eq!(hex(&card_hash(&img)), want, "card_hash of card {n}");
    }
}

#[test]
fn inner_crop_matches_python() {
    let exp = expected();
    for n in 1..=12 {
        let want = &exp["cards"][format!("{n}.png")];
        let crop = inner(&card(n));
        let shape = want["inner_shape_hw"].as_array().unwrap();
        assert_eq!(
            (crop.height() as u64, crop.width() as u64),
            (shape[0].as_u64().unwrap(), shape[1].as_u64().unwrap())
        );
        // Python hashes the BGR bytes.
        let bgr: Vec<u8> = crop.pixels().flat_map(|p| [p[2], p[1], p[0]]).collect();
        let sha: String = Sha256::digest(&bgr)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            sha,
            want["inner_sha256"].as_str().unwrap(),
            "inner of card {n}"
        );
    }
}

fn gray_of(img: &RgbImage) -> GrayF32 {
    let mut out = GrayF32::new(img.width(), img.height());
    for (x, y, p) in img.enumerate_pixels() {
        let v = 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
        out.put_pixel(x, y, Luma([v as f32]));
    }
    out
}

#[test]
fn resize_area_matches_opencv() {
    let exp = expected();
    let c1 = &exp["card1_intermediates"];
    let crop = inner(&card(1));
    let small = resize_area_gray(&gray_of(&crop), 64, 64);
    let rows = c1["gray64"].as_array().unwrap();
    let mut max_err = 0f64;
    let mut inexact = 0;
    for (y, row) in rows.iter().enumerate() {
        for (x, v) in row.as_array().unwrap().iter().enumerate() {
            let want = v.as_f64().unwrap();
            let got = small.get_pixel(x as u32, y as u32)[0];
            // serde_json's default float parser can be 1 ulp (of f64) off: compare as the f32 it stands for.
            if got != want as f32 {
                inexact += 1;
            }
            max_err = max_err.max((got as f64 - want).abs());
        }
    }
    eprintln!("resize_area gray64: max error {max_err:e}, {inexact} inexact of 4096");
    assert_eq!(
        inexact, 0,
        "f32 values must equal OpenCV's (max error {max_err:e})"
    );
}

fn bgr_sha(img: &RgbImage) -> String {
    let bgr: Vec<u8> = img.pixels().flat_map(|p| [p[2], p[1], p[0]]).collect();
    Sha256::digest(&bgr)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn resize_u8_is_bit_exact_with_opencv() {
    let exp = expected();
    let cases = exp["resize_u8"].as_object().unwrap();
    assert!(cases.len() > 10);
    for (name, case) in cases {
        if name == "note" {
            continue;
        }
        let src =
            decode(&std::fs::read(dir().join(case["src"].as_str().unwrap())).unwrap()).unwrap();
        let c: Vec<u32> = case["crop"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u32)
            .collect();
        let d: Vec<u32> = case["dst"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u32)
            .collect();
        let crop = image::imageops::crop_imm(&src, c[0], c[1], c[2], c[3]).to_image();
        let want_sha = case["sha256"].as_str().unwrap();
        if case["kind"] == "gray_f32" {
            let out = resize_area_gray(&gray_of(&crop), d[0], d[1]);
            let bytes: Vec<u8> = out.as_raw().iter().flat_map(|v| v.to_le_bytes()).collect();
            let sha: String = Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(sha, want_sha, "{name}");
            for s in case["samples"].as_array().unwrap() {
                let (x, y) = (s[0].as_u64().unwrap() as u32, s[1].as_u64().unwrap() as u32);
                assert_eq!(
                    out.get_pixel(x, y)[0],
                    s[2][0].as_f64().unwrap() as f32,
                    "{name} sample"
                );
            }
        } else {
            let out = resize_area(&crop, d[0], d[1]);
            assert_eq!((out.width(), out.height()), (d[0], d[1]));
            for s in case["samples"].as_array().unwrap() {
                let (x, y) = (s[0].as_u64().unwrap() as u32, s[1].as_u64().unwrap() as u32);
                let p = out.get_pixel(x, y);
                let bgr: Vec<u64> = s[2]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_u64().unwrap())
                    .collect();
                assert_eq!(
                    [p[2] as u64, p[1] as u64, p[0] as u64],
                    bgr[..],
                    "{name} sample ({x},{y})"
                );
            }
            assert_eq!(bgr_sha(&out), want_sha, "{name}");
        }
    }
}

#[test]
fn resize_area_of_empty_target_is_empty() {
    let img = card(1);
    assert_eq!(resize_area(&img, 0, 10).as_raw().len(), 0);
    assert_eq!(resize_area(&img, 10, 0).as_raw().len(), 0);
}

#[test]
fn resize_area_of_uint8_rounds_and_keeps_same_size() {
    let img = card(3);
    assert_eq!(resize_area(&img, img.width(), img.height()), img);
    // OpenCV's u8 2x2 path is (sum + 2) >> 2: ties go up (sum 10 -> 3, where half to even would give 2).
    let one = |vals: [u8; 4]| {
        let src = RgbImage::from_fn(2, 2, |x, y| {
            let v = vals[(y * 2 + x) as usize];
            Rgb([v, v, v])
        });
        resize_area(&src, 1, 1).get_pixel(0, 0)[0]
    };
    assert_eq!(one([2, 2, 3, 3]), 3);
    assert_eq!(one([0, 0, 1, 1]), 1);
    assert_eq!(one([1, 1, 1, 2]), 1);
    let src = RgbImage::from_fn(2, 2, |x, y| {
        let v = [[1u8, 2], [2, 2]][y as usize][x as usize];
        Rgb([v, v, v])
    });
    assert_eq!(resize_area(&src, 1, 1).get_pixel(0, 0), &Rgb([2, 2, 2]));
    let src = RgbImage::from_fn(2, 2, |x, y| {
        let v = [[1u8, 1], [2, 2]][y as usize][x as usize];
        Rgb([v, v, v])
    });
    assert_eq!(resize_area(&src, 1, 1).get_pixel(0, 0), &Rgb([2, 2, 2]));
}

#[test]
fn fallback_row_hash_is_that_of_the_valid_image() {
    let exp = expected();
    let want = exp["fallback_row"]["hash"].as_str().unwrap();
    assert!(decode(&card_bytes("13_corrupt.png")).is_none());
    assert_eq!(
        hex(&card_hash(&decode(&card_bytes("13.png")).unwrap())),
        want
    );
}

#[test]
fn jpeg_decoder_stays_within_a_few_bits() {
    // Python: images.card_hash(images.decode(jpeg_q70.jpg)); the whole photo, resized to CARD_SIZE first.
    let python = expected()["photos"]["jpeg_q70"]["card_hash"]
        .as_str()
        .unwrap()
        .to_string();
    let want: Vec<u8> = (0..32)
        .map(|i| u8::from_str_radix(&python[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    let want: [u8; 32] = want.try_into().unwrap();
    let data = std::fs::read(dir().join("photos/jpeg_q70.jpg")).unwrap();
    let img = decode(&data).unwrap();
    assert_eq!((img.width(), img.height()), (750, 1000));
    let d = hamming(&card_hash(&img), &want);
    eprintln!("jpeg_q70 distance from the Python hash: {d} bits");
    assert!(d <= 4);
}

#[test]
fn png_photo_decodes_to_the_pixels_encoded() {
    let img = RgbImage::from_fn(30, 40, |x, y| {
        Rgb([x as u8 * 7, y as u8 * 5, (x * y) as u8])
    });
    assert_eq!(decode(&encode(&img, ImageFormat::Png)).unwrap(), img);
}

#[test]
fn landscape_image_is_turned_portrait() {
    let portrait = RgbImage::from_fn(30, 40, |x, y| Rgb([x as u8 * 7, y as u8 * 5, 9]));
    let landscape = image::imageops::rotate270(&portrait); // 90 degrees counter-clockwise
    assert_eq!(
        decode(&encode(&landscape, ImageFormat::Png)).unwrap(),
        portrait
    );
}

#[test]
fn transparent_png_is_composited_on_grey() {
    let rgba = RgbaImage::from_fn(10, 20, |x, y| {
        if y < 8 {
            Rgba([0, 0, 0, 0])
        } else if x < 5 {
            Rgba([200, 100, 50, 255])
        } else {
            Rgba([200, 100, 50, 128])
        }
    });
    let mut out = Cursor::new(Vec::new());
    rgba.write_to(&mut out, ImageFormat::Png).unwrap();
    let img = decode(&out.into_inner()).unwrap();
    assert_eq!(img.get_pixel(0, 0), &Rgb([128, 128, 128]));
    assert_eq!(img.get_pixel(0, 10), &Rgb([200, 100, 50]));
    // 200*128/255 + 128*127/255 = 164.2 ; 100*.50196 + 128*.49804 = 113.96 ; 50*.50196 + 64.0 = 89.1
    assert_eq!(img.get_pixel(7, 10), &Rgb([164, 114, 89]));
}

#[test]
fn grey_image_gets_three_channels() {
    let grey: ImageBuffer<Luma<u8>, Vec<u8>> =
        ImageBuffer::from_fn(12, 16, |x, y| Luma([(x * 10 + y) as u8]));
    let mut out = Cursor::new(Vec::new());
    grey.write_to(&mut out, ImageFormat::Png).unwrap();
    let img = decode(&out.into_inner()).unwrap();
    assert_eq!(img.get_pixel(3, 2), &Rgb([32, 32, 32]));
}

#[test]
fn undecodable_bytes_are_none() {
    assert!(decode(b"").is_none());
    assert!(decode(b"not an image").is_none());
    assert!(decode(b"\x89PNG\r\n\x1a\nbroken").is_none());
}
