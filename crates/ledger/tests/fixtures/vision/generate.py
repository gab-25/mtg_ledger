"""Generates the golden fixtures of the vision module from the Python reference (reference/cardledger_vision).

Run from reference/cardledger_vision (see README.md next to this file). Everything is seeded: two runs give identical
files, except the build time in the headers of index.bin / index_open.bin.
"""

import hashlib
import importlib
import json
import shutil
import sys
import tempfile
import types
from pathlib import Path

import cv2
import numpy as np

import cardledger_vision
from cardledger_vision import Index, build_index, recognize, recognize_hash
from cardledger_vision import phash
from cardledger_vision.detect import quads, warp
from cardledger_vision.images import card_hash, decode
from cardledger_vision.match import _distances

OUT = Path(__file__).resolve().parent
REF = Path(cardledger_vision.__file__).resolve().parents[1]


def load_conftest():
    """card_image / photo_of from the reference tests, exactly as written there (pytest.fixture made a no-op)."""
    src = (REF / "tests" / "conftest.py").read_text().replace("import pytest\n", "")
    stub = types.SimpleNamespace(fixture=lambda f: f)
    ns = {"pytest": stub, "__name__": "conftest_ref"}
    exec(compile(src, "conftest.py", "exec"), ns)
    return ns["card_image"](), ns["photo_of"]()


detect_mod = importlib.import_module("cardledger_vision.detect")  # the package's `detect` is the function
card_image, photo_of = load_conftest()

PHOTO_HEIGHT = 1000  # photo_of makes 2000x1500; the fixtures are halved (INTER_AREA) to keep the repo small
SEEDS = range(1, 13)
SETS = {"aaa": range(1, 7), "bbb": range(7, 13)}


def set_of(seed):
    return next(s for s, r in SETS.items() if seed in r)


def png(path: Path, img):
    path.parent.mkdir(parents=True, exist_ok=True)
    ok, data = cv2.imencode(".png", img, [cv2.IMWRITE_PNG_COMPRESSION, 9])
    assert ok
    path.write_bytes(data.tobytes())


def half(img):
    return cv2.resize(img, (img.shape[1] // 2, img.shape[0] // 2), interpolation=cv2.INTER_AREA)


def background(bg_seed):
    """The background of photo_of, alone (same code as conftest's)."""
    rng = np.random.default_rng(bg_seed)
    h, w = 2000, 1500
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    bg = np.zeros((h, w, 3), np.float32)
    for c in range(3):
        gx, gy = rng.uniform(-1, 1, 2)
        bg[..., c] = rng.uniform(90, 150) + gx * xx / w * 40 + gy * yy / h * 40
    return np.clip(bg, 0, 255).astype(np.uint8)


def hand_photo():
    """A smooth skin-coloured palm and fingers on a background: smooth shapes, no card."""
    img = background(21)
    skin = (120, 150, 205)
    cv2.ellipse(img, (750, 1200), (330, 400), 0, 0, 360, skin, -1)
    for i, (dx, dy, a) in enumerate([(-300, -300, -12), (-130, -430, -4), (50, -450, 3), (220, -380, 12), (380, -120, 55)]):
        cv2.ellipse(img, (750 + dx, 1100 + dy), (70, 250 if i < 4 else 200), a, 0, 360, skin, -1)
    return cv2.GaussianBlur(img, (0, 0), 4)


def busy_mat_photo():
    """Many small random shapes: a busy playmat."""
    rng = np.random.default_rng(31)
    img = background(22)
    for _ in range(150):
        color = tuple(int(v) for v in rng.integers(0, 256, 3))
        x, y = int(rng.integers(0, 1500)), int(rng.integers(0, 2000))
        if rng.random() < 0.5:
            cv2.rectangle(img, (x, y), (x + int(rng.integers(20, 120)), y + int(rng.integers(20, 120))), color, -1)
        else:
            cv2.circle(img, (x, y), int(rng.integers(10, 60)), color, -1)
    return img


def make_photos(cards):
    """{name: BGR image or encoded bytes} in the order they are written."""
    photos = {}
    # name: (card seed, angle, bg seed)
    plan = {
        "c01_a0_bg1": (1, 0, 1), "c02_a15_bg2": (2, 15, 2), "c03_am25_bg3": (3, -25, 3), "c04_a40_bg4": (4, 40, 4),
        "c05_a180_bg5": (5, 180, 5), "c06_a8_bg6": (6, 8, 6), "c07_am10_bg7": (7, -10, 7), "c08_a30_bg8": (8, 30, 8),
        "c09_a90_bg9": (9, 90, 9), "c10_am60_bg10": (10, -60, 10), "c11_a5_bg11": (11, 5, 11),
        "c12_am15_bg12": (12, -15, 12),
        "unknown_card99": (99, 12, 13),  # a card the catalog lacks
    }
    for name, (seed, angle, bg) in plan.items():
        photos[name] = half(photo_of(cards[seed], angle, bg))
    base = photo_of(cards[3], 0, 14)  # 2000x1500, the card centred and 1400 px tall
    photos["spill_card3"] = half(base[250:1750, 175:1325])  # the guide cuts a few px of the card's sides and ends
    photos["spill_tight_card4"] = half(photo_of(cards[4], 3, 15)[290:1710, 235:1265])
    photos["frame_card5"] = cards[5].copy()  # the whole photo is the card (the app sends the part under its guide)
    # The card with a margin of table all around (the guide a little wider than the card).
    margin = cv2.copyMakeBorder(cards[6], 20, 20, 14, 14, cv2.BORDER_REPLICATE)
    photos["frame_margin_card6"] = margin
    # Degraded versions of a photo.
    rng = np.random.default_rng(41)
    base2 = photos["c02_a15_bg2"]
    blurred = cv2.GaussianBlur(base2, (0, 0), 3)
    photos["blur_card2"] = blurred
    noisy = np.clip(photos["c08_a30_bg8"].astype(np.float32) + rng.normal(0, 12, base2.shape), 0, 255).astype(np.uint8)
    photos["noise_card8"] = noisy
    photos["empty_table"] = half(background(16))
    photos["hand"] = half(hand_photo())
    photos["busy_mat"] = half(busy_mat_photo())
    return photos


def jpeg_bytes(img, quality):
    ok, data = cv2.imencode(".jpg", img, [cv2.IMWRITE_JPEG_QUALITY, quality])
    assert ok
    return data.tobytes()


def hexs(b):
    return b.hex()


def result_json(r):
    return {"outcome": r.outcome, "product_id": r.product_id, "candidates": list(r.candidates)}


def card_row(row_id, name, set_code, number, image, image_large):
    return {"id": row_id, "kind": "card", "name": name, "set_code": set_code, "number": number,
            "rarity": "common", "image": image, "image_large": image_large}


def main():
    for d in ("cards", "photos"):
        shutil.rmtree(OUT / d, ignore_errors=True)
    for f in ("catalog.json", "index.bin", "index_open.bin", "index_empty.bin", "expected.json"):
        (OUT / f).unlink(missing_ok=True)

    cards = {s: card_image(s) for s in list(SEEDS) + [13, 99]}
    for s in list(SEEDS) + [13]:
        png(OUT / "cards" / f"{s}.png", cards[s])
    # A truncated PNG: does not decode (the `image` of the fallback row below).
    (OUT / "cards" / "13_corrupt.png").write_bytes((OUT / "cards" / "13.png").read_bytes()[:300])

    # ---- catalog -------------------------------------------------------------------------------------------
    rows = []
    for s in SEEDS:
        rel = f"cards/{s}.png"
        rows.append(card_row(f"mtg:{set_of(s)}:{s:03d}", f"Card {s:02d}", set_of(s), str(s), rel, rel))
    # A reprint of card 7 (same image, same name, set aaa, other number): ambiguous without a lock.
    rows.append(card_row("mtg:aaa:107", "Card 07", "aaa", "107", "cards/7.png", "cards/7.png"))
    # A card whose normal image is the only one (no image_large), hashed through `image`.
    rows[9]["image_large"] = None
    # Normal image corrupt, large one valid (the app, which hashes the normal first, must fall back to the large).
    rows.append(card_row("mtg:bbb:201", "Card Fallback", "bbb", "201", "cards/13_corrupt.png", "cards/13.png"))
    # A card with no image at all: enters the index without a hash.
    rows.append(card_row("mtg:bbb:200", "Card Without Image", "bbb", "200", None, None))
    # A sealed product, which is ignored.
    rows.append({"id": "mtg:aaa:sealed-1", "kind": "sealed", "name": "Box", "set_code": "aaa", "number": "",
                 "rarity": None, "image": "cards/1.png", "image_large": "cards/1.png"})
    sets = [{"code": "aaa", "name": "Set A", "released_at": "2020-01-01"},
            {"code": "bbb", "name": "Set B", "released_at": "2021-01-01"}]
    catalog_bytes = json.dumps({"sets": sets, "rows": rows}, sort_keys=True, indent=2, ensure_ascii=False).encode() + b"\n"
    (OUT / "catalog.json").write_bytes(catalog_bytes)
    sha = hashlib.sha256(catalog_bytes).hexdigest()

    # ---- indexes -------------------------------------------------------------------------------------------
    with tempfile.TemporaryDirectory() as tmp:
        empty_rows = [card_row("mtg:aaa:300", "No Image A", "aaa", "300", None, None),
                      card_row("mtg:bbb:301", "No Image B", "bbb", "301", "cards/missing.png", None)]
        empty_bytes = json.dumps({"sets": sets, "rows": empty_rows}, sort_keys=True, indent=2).encode() + b"\n"
        empty = build_index("mtg", empty_bytes, hashlib.sha256(empty_bytes).hexdigest(), OUT,
                            Path(tmp) / "cache3", confirm_only=True)
        confirm = build_index("mtg", catalog_bytes, sha, OUT, Path(tmp) / "cache", confirm_only=True)
        open_ = build_index("mtg", catalog_bytes, sha, OUT, Path(tmp) / "cache2", confirm_only=False)
    (OUT / "index_empty.bin").write_bytes(empty)
    (OUT / "index.bin").write_bytes(confirm)
    (OUT / "index_open.bin").write_bytes(open_)
    indexes = {"confirm": Index.load(confirm), "open": Index.load(open_)}
    empty_index = Index.load(empty)
    assert not empty_index.has_hash.any() and len(empty_index) == 2

    # ---- photos --------------------------------------------------------------------------------------------
    photos = make_photos(cards)
    for name, img in photos.items():
        png(OUT / "photos" / f"{name}.png", img)
    (OUT / "photos" / "jpeg_q70.jpg").write_bytes(jpeg_bytes(photos["c02_a15_bg2"], 70))
    # Which card each photo shows (None: no card or a card of the catalog's lacking) and its set.
    shows = {n: None for n in photos}
    for n in photos:
        if n[0] == "c" and n[1:3].isdigit():
            shows[n] = int(n[1:3])
    shows.update({"spill_card3": 3, "spill_tight_card4": 4, "frame_card5": 5, "frame_margin_card6": 6,
                  "blur_card2": 2, "noise_card8": 8, "jpeg_q70": 2})
    photo_files = sorted(p.name for p in (OUT / "photos").iterdir())

    # ---- expected ------------------------------------------------------------------------------------------
    exp = {"versions": {"cardledger_vision": "0.4.0", "opencv": cv2.__version__, "numpy": np.__version__,
                        "python": sys.version.split()[0]}}
    exp["catalog_sha256"] = sha
    exp["constants"] = {"CARD_SIZE": list(phash.CARD_SIZE), "INNER": list(phash.INNER),
                        "WORK_HEIGHT": detect_mod._WORK_HEIGHT}

    exp["entries"] = [{"id": i, "name": n, "set": s, "number": nu, "hash": hexs(bytes(h)) if hs else None}
                      for i, n, s, nu, h, hs in zip(indexes["confirm"].ids, indexes["confirm"].names,
                                                    indexes["confirm"].sets, indexes["confirm"].numbers,
                                                    indexes["confirm"].hashes, indexes["confirm"].has_hash)]

    exp["cards"] = {}
    for s in SEEDS:
        c = cards[s]
        inner = phash.inner(c)
        exp["cards"][f"{s}.png"] = {
            "hash": hexs(phash.hash_card(c)),
            "hash_via_card_hash": hexs(card_hash(c)),
            "inner_shape_hw": list(inner.shape[:2]),
            "inner_sha256": hashlib.sha256(np.ascontiguousarray(inner).tobytes()).hexdigest(),
        }
    # card 99 is only a photo subject; its hash is useful to test not_found / no_card
    exp["cards"]["99 (not in catalog)"] = {"hash": hexs(phash.hash_card(cards[99]))}

    # Intermediate values of card 1 (Task 4: exact parity).
    c1 = cards[1]
    inner1 = phash.inner(c1)
    b, g, r = inner1[..., 0], inner1[..., 1], inner1[..., 2]
    gray = (0.299 * r + 0.587 * g + 0.114 * b).astype(np.float32)
    small = cv2.resize(gray, (64, 64), interpolation=cv2.INTER_AREA).astype(np.float64)
    low = (phash._C @ small @ phash._C.T)[:16, :16]
    median = float(np.median(low))
    exp["card1_intermediates"] = {
        "inner_shape_hw": list(inner1.shape[:2]),
        "gray_full_note": "gray = (0.299*R + 0.587*G + 0.114*B) in float (numpy promotion), cast to float32; "
                          "then cv2.resize INTER_AREA to 64x64 (float32), then cast to float64",
        "gray64": small.tolist(),  # JSON floats: repr, round-trip exact
        "gray64_hex": [[v.hex() for v in row] for row in small.tolist()],
        "dct16": low.tolist(),
        "dct16_hex": [[v.hex() for v in row] for row in low.tolist()],
        "median": median,
        "median_hex": median.hex(),
        "bits_hash": hexs(phash.hash_card(c1)),
    }
    assert bytes.fromhex(exp["card1_intermediates"]["bits_hash"]) == phash.hash_card(c1)

    exp["photos"] = {}
    for fname in photo_files:
        stem = Path(fname).stem
        data = (OUT / "photos" / fname).read_bytes()
        image = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
        h, w = image.shape[:2]
        scale = detect_mod._WORK_HEIGHT / h
        work_size = [max(1, round(w * scale)), detect_mod._WORK_HEIGHT]  # (width, height)
        found = quads(image)
        shown = shows.get(stem)
        entry = {
            "file": f"photos/{fname}",
            "size_wh": [w, h],
            "shows_card": shown,
            "set_lock": set_of(shown) if shown else None,
            "work_size_wh": work_size,
            "work_scale": scale,
            "quads_note": "quads_photo: detect.quads output, photo coordinates (x, y), ordered as detect.portrait; "
                          "quads_work: the same multiplied by work_scale, i.e. in the work image of "
                          "work_size_wh (height 1000)",
            "quads_photo": [q.tolist() for q in found],
            "quads_work": [(q * scale).tolist() for q in found],
            "recognize": {},
        }
        if stem == "jpeg_q70":
            # What the Rust JPEG decoder is compared to: the hash of the decoded photo, resized to CARD_SIZE.
            entry["card_hash"] = hexs(card_hash(decode(data)))
        if found:
            best = warp(image, found[0])
            hb = phash.hash_card(best)
            entry["best_quad_hash"] = hexs(hb)
            entry["best_quad_distances"] = {
                k: [None if not np.isfinite(d) else int(d) for d in _distances(hb, ix)] for k, ix in indexes.items()}
        for key, ix in indexes.items():
            for lock_name, lock in (("nolock", None), ("lock", entry["set_lock"])):
                if lock_name == "lock" and lock is None:
                    continue
                entry["recognize"][f"{key}_{lock_name}"] = {"lock": lock, **result_json(recognize(data, ix, lock))}
        exp["photos"][stem] = entry

    # recognize_hash on the hash of each card (the decision rules alone).
    exp["decide"] = {}
    for s in SEEDS:
        hc = phash.hash_card(cards[s])
        for key, ix in indexes.items():
            for lock_name, lock in (("nolock", None), ("lock", set_of(s))):
                exp["decide"][f"card{s}_{key}_{lock_name}"] = {
                    "lock": lock, "distances": [None if not np.isfinite(d) else int(d) for d in _distances(hc, ix)],
                    **result_json(recognize_hash(hc, ix, lock))}

    # not_found: hashes far from every entry, and an index without any hash.
    rng = np.random.default_rng(51)
    bits = np.unpackbits(np.frombuffer(phash.hash_card(cards[1]), np.uint8))
    flip = rng.choice(256, 100, replace=False)
    bits[flip] ^= 1
    far = np.packbits(bits).tobytes()
    exp["far_hashes"] = {"card1_flip100": hexs(far), "card99": hexs(phash.hash_card(cards[99]))}
    for hname, hv in (("card1_flip100", far), ("card99", phash.hash_card(cards[99]))):
        for key, ix in indexes.items():
            for lock_name, lock in (("nolock", None), ("lock", "aaa")):
                r = recognize_hash(hv, ix, lock)
                exp["decide"][f"far_{hname}_{key}_{lock_name}"] = {
                    "lock": lock, "hash": hexs(hv), "distances": [None if not np.isfinite(d) else int(d) for d in _distances(hv, ix)],
                    **result_json(r)}
                assert r.outcome == "not_found", (hname, key, lock_name, r)
    for hname, hv in (("card1", phash.hash_card(cards[1])), ("card1_flip100", far)):
        for lock_name, lock in (("nolock", None), ("lock", "aaa")):
            r = recognize_hash(hv, empty_index, lock)
            exp["decide"][f"empty_{hname}_{lock_name}"] = {"lock": lock, "hash": hexs(hv), **result_json(r)}
            assert r.outcome == "not_found" and r.candidates == []
    exp["fallback_row"] = {"id": "mtg:bbb:201", "image_corrupt": "cards/13_corrupt.png", "image_large": "cards/13.png",
                           "hash": hexs(phash.hash_card(cards[13])),
                           "note": "Python hashes image_large first; the app hashes image first, falls back to image_large"}
    # cv2.resize(INTER_AREA) on 8-bit BGR and float32 gray: reductions (2x2 fast path, other integer, non integer,
    # one axis enlarged) and enlargements. `crop` is (x, y, w, h) of the decoded source file.
    def resize_case(src, crop, dst, kind="u8"):
        img = decode((OUT / src).read_bytes())
        x, y, w, h = crop
        img = np.ascontiguousarray(img[y:y + h, x:x + w])
        if kind == "gray_f32":
            b, g, r = img[..., 0], img[..., 1], img[..., 2]
            img = (0.299 * r + 0.587 * g + 0.114 * b).astype(np.float32)
        out = cv2.resize(img, tuple(dst), interpolation=cv2.INTER_AREA)
        probes = [(0, 0), (dst[0] - 1, 0), (0, dst[1] - 1), (dst[0] - 1, dst[1] - 1), (dst[0] // 2, dst[1] // 2),
                  (dst[0] // 3, dst[1] // 5)]
        return {"src": src, "crop": list(crop), "dst": list(dst), "kind": kind,
                "sha256": hashlib.sha256(np.ascontiguousarray(out).tobytes()).hexdigest(),
                "samples": [[px, py, np.atleast_1d(out[py, px]).astype(float).tolist() if kind == "gray_f32"
                             else out[py, px].tolist()] for px, py in probes]}

    exp["resize_u8"] = {
        "note": "cv2.resize(INTER_AREA); u8 samples are BGR, sha256 over the BGR bytes (float32 little-endian "
                "for gray_f32)",
        "reduce_2x2": resize_case("cards/1.png", (0, 0, 488, 680), (244, 340)),
        "reduce_3x3": resize_case("cards/1.png", (0, 0, 486, 678), (162, 226)),
        "reduce_2x4": resize_case("cards/2.png", (0, 0, 488, 680), (244, 170)),
        "reduce_non_integer_photo": resize_case("photos/c01_a0_bg1.png", (0, 0, 750, 1000), (488, 680)),
        "reduce_non_integer_card": resize_case("cards/3.png", (0, 0, 488, 680), (146, 204)),
        "reduce_x_enlarge_y": resize_case("cards/4.png", (0, 100, 488, 100), (244, 200)),
        "enlarge_webcam_frame": resize_case("photos/c02_a15_bg2.png", (50, 100, 640, 480), (1333, 1000)),
        "enlarge_small_card": resize_case("cards/5.png", (0, 0, 146, 204), (488, 680)),
        "enlarge_odd": resize_case("cards/6.png", (10, 20, 37, 29), (100, 77)),
        "enlarge_gray_f32": resize_case("cards/7.png", (0, 0, 100, 80), (160, 200), "gray_f32"),
        "reduce_gray_f32": resize_case("cards/7.png", (0, 0, 488, 680), (64, 64), "gray_f32"),
    }
    (OUT / "expected.json").write_text(json.dumps(exp, indent=1, sort_keys=True) + "\n")

    # ---- summary ---------------------------------------------------------------------------------------------
    print(f"cards: {len(list(SEEDS))}, photos: {len(photo_files)}, catalog rows: {len(rows)}")
    for stem, e in exp["photos"].items():
        r = e["recognize"]
        print(f"{stem:24s} quads={len(e['quads_photo']):2d} " + " ".join(
            f"{k}={v['outcome']}:{v['product_id'] or '-'}/{(v['candidates'] or ['-'])[0]}" for k, v in r.items()
            if k.endswith("nolock")))
    total = sum(p.stat().st_size for p in OUT.rglob("*") if p.is_file())
    print(f"total bytes: {total}")


if __name__ == "__main__":
    main()
