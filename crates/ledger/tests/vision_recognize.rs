//! Card detection and recognition of the `vision` module, against `cardledger_vision` (`test_detect.py`,
//! `test_match.py`) and the golden fixtures it produced.

use std::io::Cursor;
use std::path::PathBuf;

use image::{ImageFormat, Rgb, RgbImage};
use ledger::vision::detect::{detect, portrait, quads, Quad};
use ledger::vision::images::decode;
use ledger::vision::index::{encode, Entry, Header, Index, Thresholds};
use ledger::vision::phash::{hamming, hash_card};
use ledger::vision::recognize::{
    distances, min_distance, recognize, recognize_hash, Outcome, OutcomeKind,
};
use serde_json::Value;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vision")
}

fn expected() -> Value {
    serde_json::from_slice(&std::fs::read(dir().join("expected.json")).unwrap()).unwrap()
}

fn index_file(name: &str) -> Index {
    Index::load(&std::fs::read(dir().join(name)).unwrap()).unwrap()
}

fn unhex(s: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
    }
    out
}

fn png(img: &RgbImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

fn jpeg(img: &RgbImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

fn kind(o: &str) -> OutcomeKind {
    match o {
        "ok" => OutcomeKind::Ok,
        "ambiguous" => OutcomeKind::Ambiguous,
        "not_found" => OutcomeKind::NotFound,
        "no_card" => OutcomeKind::NoCard,
        other => panic!("outcome {other}"),
    }
}

fn outcome(o: &str, product_id: Option<&str>, candidates: &[&str]) -> Outcome {
    Outcome {
        outcome: kind(o),
        product_id: product_id.map(str::to_string),
        candidates: candidates.iter().map(|s| s.to_string()).collect(),
    }
}

fn json_outcome(v: &Value) -> Outcome {
    Outcome {
        outcome: kind(v["outcome"].as_str().unwrap()),
        product_id: v["product_id"].as_str().map(str::to_string),
        candidates: v["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap().to_string())
            .collect(),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The decision rules (recognize_hash), as test_match.py.

/// Hashes of six cards far from each other.
fn h(i: usize) -> [u8; 32] {
    let e = expected();
    unhex(
        e["cards"][format!("{}.png", i + 1)]["hash"]
            .as_str()
            .unwrap(),
    )
}

fn idx(entries: &[Entry], confirm_only: bool) -> Index {
    let header = Header {
        game: "mtg".into(),
        built_at: "t".into(),
        catalog_sha256: "x".into(),
        confirm_only,
        thresholds: Thresholds::default(),
    };
    Index::load(&encode(&header, entries).unwrap()).unwrap()
}

fn e(id: &str, name: &str, set: &str, number: &str, hash: Option<[u8; 32]>) -> Entry {
    Entry {
        id: id.into(),
        name: name.into(),
        set_code: set.into(),
        number: number.into(),
        hash,
    }
}

/// `h` with its first `k` bits (most significant first) flipped, as numpy's unpackbits order.
fn near(h: [u8; 32], k: usize) -> [u8; 32] {
    let mut out = h;
    for bit in 0..k {
        out[bit / 8] ^= 0x80 >> (bit % 8);
    }
    out
}

#[test]
fn unique_card_is_ok() {
    let ix = idx(
        &[
            e("1", "Bolt", "lea", "1", Some(h(0))),
            e("2", "Wrath", "lea", "2", Some(h(1))),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&near(h(0), 3), &ix, None),
        outcome("ok", Some("1"), &["1"])
    );
}

#[test]
fn far_from_everything_is_not_found() {
    let ix = idx(&[e("1", "Bolt", "lea", "1", Some(h(0)))], false);
    assert_eq!(
        recognize_hash(&h(5), &ix, None).outcome.as_str(),
        "not_found"
    );
}

#[test]
fn close_names_are_ambiguous() {
    let ix = idx(
        &[
            e("1", "Bolt", "a", "1", Some(h(0))),
            e("2", "Shock", "b", "1", Some(near(h(0), 4))),
        ],
        false,
    );
    let r = recognize_hash(&h(0), &ix, None);
    assert_eq!(r.outcome.as_str(), "ambiguous");
    let mut c = r.candidates.clone();
    c.sort();
    assert_eq!(c, ["1", "2"]);
}

#[test]
fn reprint_same_art_needs_lock() {
    let ix = idx(
        &[
            e("1", "Bolt", "m10", "146", Some(h(0))),
            e("2", "Bolt", "m11", "149", Some(near(h(0), 2))),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, None).outcome.as_str(),
        "ambiguous"
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, Some("m11")),
        outcome("ok", Some("2"), &["2", "1"])
    );
}

#[test]
fn lock_without_that_name_is_ignored() {
    let ix = idx(&[e("1", "Bolt", "lea", "1", Some(h(0)))], false);
    assert_eq!(
        recognize_hash(&h(0), &ix, Some("neo")),
        outcome("ok", Some("1"), &["1"])
    );
}

#[test]
fn promo_twin_with_same_number_is_never_certain_without_lock() {
    let ix = idx(
        &[
            e("1", "Shadow", "neo", "86", Some(h(0))),
            e("2", "Shadow", "pneo", "086", Some(near(h(0), 30))),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, None).outcome.as_str(),
        "ambiguous"
    );
}

#[test]
fn twin_without_image_blocks_certainty() {
    let ix = idx(
        &[
            e("1", "Dragon", "lob", "LOB-001", Some(h(0))),
            e("2", "Dragon", "sdk", "SDK-001", None),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, None).outcome.as_str(),
        "ambiguous"
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, Some("lob")),
        outcome("ok", Some("1"), &["1", "2"])
    );
}

#[test]
fn imageless_printing_in_the_same_set_and_number_blocks_certainty() {
    let ix = idx(
        &[
            e("1", "Dragon", "lob", "1", Some(h(0))),
            e("2", "Dragon", "lob", "1", None),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, None).outcome.as_str(),
        "ambiguous"
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, Some("lob")).outcome.as_str(),
        "ambiguous"
    );
}

#[test]
fn lock_guard_when_a_printing_outside_the_lock_is_much_nearer() {
    let ix = idx(
        &[
            e("1", "Bolt", "m10", "1", Some(h(1))),
            e("2", "Bolt", "m11", "2", Some(h(0))),
        ],
        false,
    );
    let r = recognize_hash(&h(0), &ix, Some("m10"));
    assert_eq!(r.outcome.as_str(), "ambiguous");
    assert_eq!(r.product_id, None);
    let mut c = r.candidates.clone();
    c.sort();
    assert_eq!(c, ["1", "2"]);
    assert!(r.candidates.iter().position(|c| c == "2").unwrap() <= 1);
}

#[test]
fn locked_candidates_are_in_lock_first_then_out_of_lock() {
    let ix = idx(
        &[
            e("1", "Bolt", "m10", "1", Some(near(h(0), 30))),
            e("2", "Bolt", "m11", "2", Some(near(h(0), 3))),
            e("3", "Bolt", "m10", "9", Some(near(h(0), 12))),
            e("4", "Bolt", "m12", "4", Some(near(h(0), 1))),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, Some("m10")).candidates,
        ["3", "1", "4", "2"]
    );
}

#[test]
fn lock_is_case_insensitive_and_names_are_stripped() {
    let ix = idx(
        &[
            e("1", "Bolt", "M10", "146", Some(h(0))),
            e("2", " bolt ", "m11", "149", Some(near(h(0), 2))),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, None).outcome.as_str(),
        "ambiguous"
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, Some("m10")),
        outcome("ok", Some("1"), &["1", "2"])
    );
}

#[test]
fn identical_hash_in_two_sets_is_never_certain() {
    let ix = idx(
        &[
            e("1", "Elf", "a", "1", Some(h(0))),
            e("2", "Elf", "b", "7", Some(h(0))),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, None).outcome.as_str(),
        "ambiguous"
    );
}

#[test]
fn confirm_only_never_ok() {
    let ix = idx(&[e("1", "Bolt", "lea", "1", Some(h(0)))], true);
    assert_eq!(
        recognize_hash(&h(0), &ix, None),
        outcome("ambiguous", None, &["1"])
    );
}

#[test]
fn index_without_hashes_is_not_found() {
    let ix = idx(&[e("1", "Bolt", "lea", "1", None)], false);
    assert_eq!(
        recognize_hash(&h(0), &ix, None).outcome.as_str(),
        "not_found"
    );
}

#[test]
fn empty_index_is_not_found_without_candidates() {
    assert_eq!(
        recognize_hash(&h(0), &idx(&[], false), None),
        outcome("not_found", None, &[])
    );
}

#[test]
fn not_found_lists_the_nearest_hashed_entries() {
    let mut entries: Vec<Entry> = (1..5)
        .map(|i| {
            e(
                &(i + 1).to_string(),
                &format!("C{i}"),
                "s",
                &i.to_string(),
                Some(h(i)),
            )
        })
        .collect();
    entries.push(e("9", "X", "s", "9", None));
    let r = recognize_hash(&h(0), &idx(&entries, false), None);
    assert_eq!(r.outcome.as_str(), "not_found");
    assert_eq!(r.product_id, None);
    let mut c = r.candidates.clone();
    c.sort();
    assert_eq!(c, ["2", "3", "4", "5"]);
}

#[test]
fn double_faced_name_and_number_normalization() {
    let ix = idx(
        &[
            e("1", "Fire // Ice", "apc", "007", Some(h(0))),
            e("2", "FIRE", "pap", "7 ", Some(near(h(0), 40))),
        ],
        false,
    );
    let r = recognize_hash(&h(0), &ix, None);
    assert_eq!(r.outcome.as_str(), "ambiguous");
    assert_eq!(r.candidates, ["1", "2"]);
}

#[test]
fn ok_with_several_printings_puts_pick_first() {
    let ix = idx(
        &[
            e("1", "Bolt", "a", "1", Some(near(h(0), 20))),
            e("2", "Bolt", "b", "2", Some(h(0))),
        ],
        false,
    );
    assert_eq!(
        recognize_hash(&h(0), &ix, None),
        outcome("ok", Some("2"), &["2", "1"])
    );
}

#[test]
fn distances_are_the_hamming_distances() {
    let mut entries: Vec<Entry> = (0..6)
        .map(|i| {
            e(
                &i.to_string(),
                &format!("N{i}"),
                "s",
                &i.to_string(),
                Some(h(i)),
            )
        })
        .collect();
    entries.push(e("x", "No image", "s", "x", None));
    let ix = idx(&entries, false);
    let q = near(h(2), 9);
    let d = distances(&q, &ix);
    for (i, di) in d.iter().take(6).enumerate() {
        assert_eq!(*di, Some(hamming(&q, &h(i))));
    }
    assert_eq!(d[6], None);
}

/// Every `decide` case of the fixtures: outcome, product, candidates in order, and the distances.
#[test]
fn decide_matches_python_exactly() {
    let e = expected();
    let indexes = [
        ("confirm", index_file("index.bin")),
        ("open", index_file("index_open.bin")),
        ("empty", index_file("index_empty.bin")),
    ];
    let cases = e["decide"].as_object().unwrap();
    assert!(cases.len() >= 60);
    for (name, case) in cases {
        let hash = match case.get("hash").and_then(Value::as_str) {
            Some(hx) => unhex(hx),
            None => {
                let seed: String = name
                    .trim_start_matches("card")
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                unhex(e["cards"][format!("{seed}.png")]["hash"].as_str().unwrap())
            }
        };
        let (_, ix) = indexes
            .iter()
            .find(|(key, _)| name.contains(&format!("_{key}_")) || name.starts_with(key))
            .unwrap_or_else(|| panic!("index of {name}"));
        let lock = case["lock"].as_str();
        assert_eq!(
            recognize_hash(&hash, ix, lock),
            json_outcome(case),
            "case {name}"
        );
        if let Some(expected_d) = case.get("distances") {
            let d: Vec<Value> = distances(&hash, ix)
                .into_iter()
                .map(|v| v.map_or(Value::Null, Value::from))
                .collect();
            assert_eq!(&Value::from(d), expected_d, "distances of {name}");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Detection, as test_detect.py.

fn gray_image(w: u32, h: u32, v: u8) -> RgbImage {
    RgbImage::from_pixel(w, h, Rgb([v, v, v]))
}

/// `cv2.rectangle(img, (x0, y0), (x1, y1), color, -1)`: both corners included.
fn fill_rect(img: &mut RgbImage, (x0, y0): (u32, u32), (x1, y1): (u32, u32), v: u8) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            img.put_pixel(x, y, Rgb([v, v, v]));
        }
    }
}

/// A filled polygon (pixel centres inside, even-odd rule).
fn fill_poly(img: &mut RgbImage, pts: &[(f64, f64)], v: u8) {
    for y in 0..img.height() {
        for x in 0..img.width() {
            let (px, py) = (x as f64, y as f64);
            let mut inside = false;
            for i in 0..pts.len() {
                let (ax, ay) = pts[i];
                let (bx, by) = pts[(i + 1) % pts.len()];
                if (ay > py) != (by > py) && px < ax + (py - ay) * (bx - ax) / (by - ay) {
                    inside = !inside;
                }
            }
            if inside {
                img.put_pixel(x, y, Rgb([v, v, v]));
            }
        }
    }
}

fn photo(name: &str) -> RgbImage {
    decode(&std::fs::read(dir().join("photos").join(name)).unwrap()).unwrap()
}

#[test]
fn detects_rotated_card() {
    let card = decode(&std::fs::read(dir().join("cards/3.png")).unwrap()).unwrap();
    let out = detect(&photo("c03_am25_bg3.png")).expect("a card");
    assert_eq!(out.dimensions(), (488, 680));
    assert!(hamming(&hash_card(&out), &hash_card(&card)) <= 24);
}

#[test]
fn landscape_card_is_returned_portrait() {
    let out = detect(&photo("c09_a90_bg9.png")).expect("a card");
    assert_eq!(out.dimensions(), (488, 680));
}

#[test]
fn empty_table_is_none() {
    assert!(detect(&gray_image(1500, 2000, 128)).is_none());
}

#[test]
fn small_blob_is_none() {
    let mut img = gray_image(1500, 2000, 128);
    fill_rect(&mut img, (700, 900), (800, 1000), 0);
    assert!(detect(&img).is_none());
}

#[test]
fn black_image_is_none() {
    assert!(detect(&gray_image(1500, 2000, 0)).is_none());
}

#[test]
fn long_thin_rectangle_is_none() {
    let mut img = gray_image(1500, 2000, 128);
    fill_rect(&mut img, (50, 800), (1450, 1200), 20);
    assert!(detect(&img).is_none());
}

#[test]
fn square_is_none() {
    let mut img = gray_image(1500, 2000, 128);
    fill_rect(&mut img, (150, 400), (1350, 1600), 20);
    assert!(detect(&img).is_none());
}

#[test]
fn concave_quad_is_none() {
    let mut img = gray_image(1500, 2000, 128);
    fill_poly(
        &mut img,
        &[
            (750.0, 100.0),
            (1450.0, 1950.0),
            (750.0, 1100.0),
            (50.0, 1950.0),
        ],
        20,
    );
    assert!(detect(&img).is_none());
}

#[test]
fn portrait_orders_from_a_short_side_and_rejects_non_cards() {
    // A landscape card-shaped rectangle comes back starting on a short side.
    let q: Quad = [[0.0, 0.0], [880.0, 0.0], [880.0, 630.0], [0.0, 630.0]];
    let p = portrait(&q).expect("card-shaped");
    let side = |a: [f32; 2], b: [f32; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    assert!((side(p[0], p[1]) - 630.0).abs() < 1e-3);
    assert!(portrait(&[[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]]).is_none());
    assert!(portrait(&[[0.0, 0.0], [10.0, 50.0], [0.0, 100.0], [-10.0, 50.0]]).is_none());
}

/// Python's quads for each photo (work-image coordinates): the same number, in the same order, every corner
/// within 3 px (a quad may start on either short side, a 180 degree turn).
#[test]
fn quads_match_python_within_3px() {
    let e = expected();
    let mut failures = Vec::new();
    for (name, p) in e["photos"].as_object().unwrap() {
        let file = p["file"].as_str().unwrap();
        let data = std::fs::read(dir().join(file)).unwrap();
        let img = ledger::vision::images::decode_color(&data).unwrap();
        let scale = p["work_scale"].as_f64().unwrap() as f32;
        let ours: Vec<Quad> = quads(&img)
            .into_iter()
            .map(|q| q.map(|c| c.map(|v| v * scale)))
            .collect();
        let theirs: Vec<Quad> = p["quads_work"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| {
                let c = |i: usize, j: usize| q[i][j].as_f64().unwrap() as f32;
                [0, 1, 2, 3].map(|i| [c(i, 0), c(i, 1)])
            })
            .collect();
        if ours.len() != theirs.len() {
            failures.push(format!(
                "{name}: {} quads, Python {}",
                ours.len(),
                theirs.len()
            ));
            continue;
        }
        for (k, (a, b)) in ours.iter().zip(&theirs).enumerate() {
            let off = |r: usize| {
                (0..4)
                    .flat_map(|i| (0..2).map(move |j| (a[(i + r) % 4][j] - b[i][j]).abs()))
                    .fold(0.0f32, f32::max)
            };
            let d = off(0).min(off(2));
            if d > 3.0 {
                failures.push(format!("{name}: quad {k} off by {d:.2} px"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

// ---------------------------------------------------------------------------------------------------------------
// Recognition of whole photos.

/// Outcome, product and first candidate of `recognize` on every fixture photo, for both indexes, with and without
/// the photo's set as lock.
#[test]
fn recognize_matches_python_on_every_fixture_photo() {
    let e = expected();
    let indexes = [
        ("confirm", index_file("index.bin")),
        ("open", index_file("index_open.bin")),
    ];
    let mut failures = Vec::new();
    let mut checked = 0;
    for (name, p) in e["photos"].as_object().unwrap() {
        let data = std::fs::read(dir().join(p["file"].as_str().unwrap())).unwrap();
        for (key, ix) in &indexes {
            for lock_name in ["nolock", "lock"] {
                let Some(want) = p["recognize"].get(format!("{key}_{lock_name}")) else {
                    continue;
                };
                let got = recognize(&data, ix, want["lock"].as_str());
                let want = json_outcome(want);
                checked += 1;
                if got.outcome != want.outcome
                    || got.product_id != want.product_id
                    || got.candidates.first() != want.candidates.first()
                {
                    failures.push(format!(
                        "{name} {key}_{lock_name}: {got:?}, Python {want:?}"
                    ));
                }
            }
        }
    }
    assert!(checked >= 80, "{checked} cases");
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn empty_table_is_no_card() {
    let ix = index_file("index_open.bin");
    let fixture = std::fs::read(dir().join("photos/empty_table.png")).unwrap();
    assert_eq!(
        recognize(&fixture, &ix, None),
        outcome("no_card", None, &[])
    );
    for v in [30, 128, 210] {
        let blank = gray_image(960, 1280, v);
        assert_eq!(
            recognize(&jpeg(&blank), &ix, None),
            outcome("no_card", None, &[])
        );
        assert_eq!(
            recognize(&png(&blank), &ix, Some("aaa")),
            outcome("no_card", None, &[])
        );
    }
}

#[test]
fn garbage_bytes_is_no_card() {
    let ix = index_file("index_open.bin");
    assert_eq!(
        recognize(b"not a jpeg", &ix, None),
        outcome("no_card", None, &[])
    );
    assert_eq!(recognize(b"", &ix, None), outcome("no_card", None, &[]));
}

#[test]
fn confirm_only_never_answers_ok() {
    let e = expected();
    let ix = index_file("index.bin");
    assert!(ix.header.confirm_only);
    for (name, p) in e["photos"].as_object().unwrap() {
        let data = std::fs::read(dir().join(p["file"].as_str().unwrap())).unwrap();
        for lock in [None, p["set_lock"].as_str()] {
            let r = recognize(&data, &ix, lock);
            assert_ne!(r.outcome.as_str(), "ok", "{name} {lock:?}");
            assert_eq!(r.product_id, None, "{name} {lock:?}");
        }
    }
    // The same photo with the open index is recognized with certainty.
    let open = index_file("index_open.bin");
    let data = std::fs::read(dir().join("photos/c01_a0_bg1.png")).unwrap();
    assert_eq!(recognize(&data, &open, None).outcome.as_str(), "ok");
}

#[test]
fn photo_upside_down_is_recognized() {
    let ix = index_file("index_open.bin");
    let data = std::fs::read(dir().join("photos/c05_a180_bg5.png")).unwrap();
    assert_eq!(
        recognize(&data, &ix, None),
        outcome("ok", Some("mtg:aaa:005"), &["mtg:aaa:005"])
    );
}

#[test]
fn outcome_serializes_lowercase() {
    let o = outcome("not_found", None, &["a"]);
    assert_eq!(
        serde_json::to_value(&o).unwrap(),
        serde_json::json!({"outcome": "not_found", "product_id": null, "candidates": ["a"]})
    );
    assert_eq!(
        serde_json::to_value(OutcomeKind::NoCard).unwrap(),
        "no_card"
    );
}

/// A strip (4000x3, 3x4000) is no card, and does not allocate the gigabytes its work image would take.
#[test]
fn extreme_ratios_are_no_card() {
    let ix = index_file("index_open.bin");
    for (w, h) in [(4000, 3), (3, 4000), (20000, 2), (2, 20000)] {
        let img = gray_image(w, h, 90);
        let _ = quads(&img);
        assert_eq!(
            recognize(&png(&img), &ix, None),
            outcome("no_card", None, &[]),
            "{w}x{h}"
        );
    }
}

/// Webcam-like, tiny and extreme frame sizes: a valid answer, never a panic.
#[test]
fn any_frame_size_gives_a_valid_outcome() {
    let ix = index_file("index_open.bin");
    let card = decode(&std::fs::read(dir().join("cards/4.png")).unwrap()).unwrap();
    let sizes = [
        (640, 480),
        (1280, 720),
        (1920, 1080),
        (1, 1),
        (10, 10),
        (2, 3),
        (4000, 3),
        (3, 4000),
        (488, 680),
    ];
    for (w, h) in sizes {
        // A mid-grey frame with the card pasted in its middle when it fits.
        let mut img = gray_image(w, h, 140);
        let s = (w as f64 / 488.0).min(h as f64 / 680.0) * 0.8;
        let (cw, ch) = ((488.0 * s) as u32, (680.0 * s) as u32);
        if cw >= 8 && ch >= 8 {
            let small = ledger::vision::images::resize_area(&card, cw, ch);
            image::imageops::overlay(
                &mut img,
                &small,
                ((w - cw) / 2) as i64,
                ((h - ch) / 2) as i64,
            );
        }
        for data in [png(&img), jpeg(&img)] {
            let r = recognize(&data, &ix, Some("aaa"));
            match r.outcome {
                OutcomeKind::Ok => assert_eq!(
                    r.product_id.as_deref(),
                    r.candidates.first().map(String::as_str)
                ),
                OutcomeKind::NoCard => assert!(r.candidates.is_empty()),
                _ => assert!(r.product_id.is_none()),
            }
            assert!(r.candidates.len() <= 5, "{w}x{h}");
        }
    }
}

/// `recognize_hash` on 100k entries (1 in 10 without a hash, 30k names, 400 sets): median under 40 ms, as
/// `test_recognize_hash_is_fast_on_100k_entries`.
#[test]
fn recognize_hash_is_fast_on_100k_entries() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let n = 100_000;
    let hashes: Vec<[u8; 32]> = (0..n)
        .map(|_| {
            let mut h = [0u8; 32];
            for c in h.chunks_mut(8) {
                c.copy_from_slice(&next().to_le_bytes());
            }
            h
        })
        .collect();
    let entries: Vec<Entry> = (0..n)
        .map(|i| {
            e(
                &(i + 1).to_string(),
                &format!("Card {}", i % 30_000),
                &format!("s{}", i % 400),
                &(i % 300).to_string(),
                (i % 10 != 0).then_some(hashes[i]),
            )
        })
        .collect();
    let ix = idx(&entries, false);
    recognize_hash(&hashes[1], &ix, None); // builds the cached keys
    let mut times = Vec::new();
    for k in 1..31 {
        let h = near(hashes[k * 7 + 1], 5);
        let start = std::time::Instant::now();
        let r = recognize_hash(&h, &ix, if k % 2 == 1 { Some("s8") } else { None });
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_ne!(r.outcome, OutcomeKind::NoCard);
    }
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    println!("recognize_hash median on 100k entries: {median:.2} ms");
    assert!(median < 40.0, "median {median:.2} ms");
    // The allocation-free nearest distance agrees with the full list.
    let h = near(hashes[5], 9);
    assert_eq!(
        min_distance(&h, &ix),
        distances(&h, &ix).into_iter().flatten().min()
    );
}
