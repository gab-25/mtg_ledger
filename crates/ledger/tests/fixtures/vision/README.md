# Fixture golden della visione

Prodotte una volta dal riferimento Python `reference/cardledger_vision` (v0.4.0) con `generate.py`. Sono la verità di
confronto dei test del modulo `vision` in Rust (pHash, indice, rilevamento, `recognize`).

Versioni usate: Python 3.15.2, OpenCV (opencv-python-headless) 5.1.0, numpy 2.5.5 (pinnate da
`reference/cardledger_vision/uv.lock`; sono anche scritte in `expected.json`, chiave `versions`).

## File

- `cards/{1..12}.png`: carte sintetiche `card_image(seed)` (488x680) di `tests/conftest.py`.
- `photos/*.png`, `photos/jpeg_q70.jpg`: foto di prova (altezza 1000 px, `photo_of` dimezzata con INTER_AREA): una
  carta a vari angoli e sfondi (`cNN_aANGOLO_bgSEED`, `am` = angolo negativo; 180 = capovolta), una carta che sborda
  dalla guida (`spill_*`), la sola carta come foto intera (`frame_card5`, `frame_margin_card6`), foto sfocata e
  rumorosa, una carta non in catalogo (`unknown_card99`), tavolo vuoto, mano (forma liscia), tappetino affollato.
- `photos/jpeg_q70.jpg` e' una ricodifica JPEG (qualita' 70) di `c02_a15_bg2.png`.
- `catalog.json`: `{"sets": [...], "rows": [...]}` come lo legge `cardledger_vision`; percorsi immagine relativi a
  questa cartella. 12 carte (set `aaa` = 1-6, `bbb` = 7-12), una ristampa della carta 7 (`mtg:aaa:107`, stessa
  immagine, stesso nome, set `aaa`), una carta senza `image_large` (la 10), una senza immagine (`mtg:bbb:200`, entra
  senza hash), un prodotto `kind: "sealed"` (ignorato), e `mtg:bbb:201` (carta 13): `image` = `cards/13_corrupt.png` (PNG
  troncato, non si decodifica) e `image_large` = `cards/13.png` valida; il suo hash e' in `expected.json` (`fallback_row`).
  ATTENZIONE: `catalog.json`, `index.bin` e `index_open.bin` seguono l'ordine del riferimento (prima `image_large`, poi
  `image` come ripiego), quindi la riga 201 e' hashata dalla large e le altre righe hanno `image` = `image_large`
  (la carta 10 solo `image`). L'app invece hasha prima `image` (normal) e ripiega su `image_large`: i Task 5/7 non
  devono usare questi file per provare la regola normal-first, ma solo la riga 201 per provare il ripiego
  (normal corrotta -> large, stesso hash di `fallback_row`).
- `index_empty.bin`: indice senza alcuna riga con hash (due righe senza immagine, una col file mancante), `confirm_only`.
- `index.bin`: `build_index("mtg", ..., confirm_only=True)` (come l'app). `index_open.bin`: `confirm_only=False`.
  Le due si differenziano per il flag e per l'ora di costruzione (`built_at`, secondi).
- `expected.json`:
  - `entries`: id/nome/set/numero/hash di ogni riga dell'indice (ordinata per id);
  - `cards`: hash esadecimale di ogni carta, forma (h, w) e sha256 dell'`inner`;
  - `card1_intermediates`: per la carta 1, forma dell'inner, array 64x64 dopo INTER_AREA (`gray64`, float64 in JSON
    a round-trip esatto, e `gray64_hex` con `float.hex`), blocco DCT 16x16 (`dct16`, `dct16_hex`) e mediana;
  - `photos.{nome}`: `size_wh`, `shows_card`, `set_lock` (set della carta mostrata), `work_size_wh` e `work_scale`
    (la foto di lavoro di `detect`: altezza 1000, larghezza round(w*scala)), `quads_photo` (uscita di
    `detect.quads`, coordinate della foto) e `quads_work` (le stesse per `work_scale`, cioe' nelle coordinate della
    foto di lavoro, dove il piano chiede angoli entro 3 px), hash e distanze del primo quad, e `recognize` per
    `confirm`/`open` x `nolock`/`lock` (`outcome`, `product_id`, `candidates`);
  - `resize_u8`: `cv2.resize(INTER_AREA)` (u8 BGR, plus two float32 gray cases) of crops of fixture files: 2x2, 3x3, 2x4,
    non integer, one axis enlarged, enlargements; destination size, sha256 of the output and a few sample pixels;
  - `photos.jpeg_q70.card_hash`: `card_hash(decode(jpeg_q70.jpg))`;
  - `decide`: `recognize_hash` sull'hash di ogni carta (distanze a tutte le righe incluse), per i due indici, con e
    senza lock.
  - `decide` contiene anche i casi `not_found`: `far_card1_flip100_*` (hash della carta 1 con 100 bit invertiti, seed 51)
    e `far_card99_*` (carta non in catalogo) sui due indici, con e senza lock `aaa` (candidati i 5 piu' vicini, distanze
    minime 100 e 106), e `empty_*` su `index_empty.bin` (nessun candidato). Gli hash usati sono in `far_hashes` e nel caso.
  Le distanze sono `null` per le righe senza hash.

## Rigenerare

Da `reference/cardledger_vision` (uv scarica Python e le ruote; le cartelle di cache restano in `.superpowers/`,
ignorata da git):

    cd reference/cardledger_vision
    UV_CACHE_DIR=../../.superpowers/uv-cache UV_PYTHON_INSTALL_DIR=../../.superpowers/uv-python \
      uv run python ../../crates/ledger/tests/fixtures/vision/generate.py

Tutto e' con seed fissi: due esecuzioni producono file identici, tranne `built_at` negli header di `index.bin` e
`index_open.bin`. Rigenerare solo se cambia il riferimento; i test Rust non devono richiederlo.
