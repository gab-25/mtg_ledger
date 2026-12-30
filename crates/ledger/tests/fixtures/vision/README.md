# Vision golden fixtures

Produced once by the Python reference `cardledger_vision` (v0.4.0), which no longer exists. They are the ground truth
of the tests of the Rust `vision` module (pHash, index, detection, `recognize`).

Versions used: Python 3.15.2, OpenCV (opencv-python-headless) 5.1.0, numpy 2.5.5 (pinned by its `uv.lock`; also
written in `expected.json`, key `versions`).

## Files

- `cards/{1..12}.png`: synthetic cards `card_image(seed)` (488x680) from `tests/conftest.py`.
- `photos/*.png`, `photos/jpeg_q70.jpg`: test photos (height 1000 px, `photo_of` halved with INTER_AREA): one card at
  various angles and backgrounds (`cNN_aANGLE_bgSEED`, `am` = negative angle; 180 = upside down), a card spilling over
  the guide (`spill_*`), the card alone as the whole photo (`frame_card5`, `frame_margin_card6`), a blurred and a noisy
  photo, a card not in the catalog (`unknown_card99`), an empty table, a hand (smooth shape), a crowded playmat.
- `photos/jpeg_q70.jpg` is a JPEG re-encoding (quality 70) of `c02_a15_bg2.png`.
- `catalog.json`: `{"sets": [...], "rows": [...]}` as `cardledger_vision` read it; image paths relative to this
  folder. 12 cards (set `aaa` = 1-6, `bbb` = 7-12), a reprint of card 7 (`mtg:aaa:107`, same image, same name, set
  `aaa`), a card without `image_large` (card 10), one without any image (`mtg:bbb:200`, indexed without a hash), a
  `kind: "sealed"` product (ignored), and `mtg:bbb:201` (card 13): `image` = `cards/13_corrupt.png` (truncated PNG,
  does not decode) and `image_large` = a valid `cards/13.png`; its hash is in `expected.json` (`fallback_row`).
  WARNING: `catalog.json`, `index.bin` and `index_open.bin` follow the reference's order (`image_large` first, then
  `image` as the fallback), so row 201 is hashed from the large image and the other rows have `image` = `image_large`
  (card 10 only `image`). The app instead hashes `image` (normal) first and falls back to `image_large`: tests must not
  use these files to prove the normal-first rule, only row 201 to prove the fallback (corrupt normal -> large, same
  hash as `fallback_row`).
- `index_empty.bin`: an index without any hashed row (two rows without an image, one with a missing file),
  `confirm_only`.
- `index.bin`: `build_index("mtg", ..., confirm_only=True)` (as the app does). `index_open.bin`: `confirm_only=False`.
  The two differ in the flag and in the build time (`built_at`, seconds).
- `expected.json`:
  - `entries`: id/name/set/number/hash of every index row (sorted by id);
  - `cards`: hex hash of every card, shape (h, w) and sha256 of the `inner`;
  - `card1_intermediates`: for card 1, the inner's shape, the 64x64 array after INTER_AREA (`gray64`, float64 in JSON
    with an exact round-trip, and `gray64_hex` with `float.hex`), the 16x16 DCT block (`dct16`, `dct16_hex`) and the
    median;
  - `photos.{name}`: `size_wh`, `shows_card`, `set_lock` (set of the card shown), `work_size_wh` and `work_scale`
    (the working photo of `detect`: height 1000, width round(w*scale)), `quads_photo` (output of `detect.quads`, photo
    coordinates) and `quads_work` (the same times `work_scale`, i.e. in the working photo's coordinates, where corners
    must be within 3 px), hash and distances of the first quad, and `recognize` for `confirm`/`open` x `nolock`/`lock`
    (`outcome`, `product_id`, `candidates`);
  - `resize_u8`: `cv2.resize(INTER_AREA)` (u8 BGR, plus two float32 gray cases) of crops of fixture files: 2x2, 3x3, 2x4,
    non integer, one axis enlarged, enlargements; destination size, sha256 of the output and a few sample pixels;
  - `photos.jpeg_q70.card_hash`: `card_hash(decode(jpeg_q70.jpg))`;
  - `decide`: `recognize_hash` on every card's hash (distances to every row included), for both indexes, with and
    without a lock.
  - `decide` also holds the `not_found` cases: `far_card1_flip100_*` (card 1's hash with 100 bits flipped, seed 51)
    and `far_card99_*` (a card not in the catalog) on both indexes, with and without lock `aaa` (candidates: the 5
    nearest, minimum distances 100 and 106), and `empty_*` on `index_empty.bin` (no candidate). The hashes used are in
    `far_hashes` and in each case.
  Distances are `null` for rows without a hash.

## Regenerating

Not possible: the Python reference no longer exists, the fixtures are frozen. An intended change of `vision`'s
behaviour updates the expected values in `expected.json` by hand.
