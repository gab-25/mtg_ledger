//! The `CLVI` index format and the index build (hash cache included), against the golden fixtures of
//! `cardledger_vision`.

mod common;

use std::path::{Path, PathBuf};

use ledger::images::ImageCacheDir;
use ledger::vision::build::{build_from_rows, build_index, read_rows, HASH_STORE};
use ledger::vision::images::{card_hash, decode};
use ledger::vision::index::{encode, Entry, Header, Index, Thresholds};
use ledger::Db;
use rusqlite::params;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vision")
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(dir().join(name)).unwrap()
}

fn json(name: &str) -> Value {
    serde_json::from_slice(&fixture(name)).unwrap()
}

fn hex(h: &[u8; 32]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn header() -> Header {
    Header {
        game: "mtg".into(),
        built_at: "t".into(),
        catalog_sha256: "x".into(),
        confirm_only: false,
        thresholds: Thresholds::default(),
    }
}

fn entry(i: usize, hash: Option<[u8; 32]>) -> Entry {
    Entry {
        id: format!("m:s:{i}"),
        name: "A".into(),
        set_code: "s".into(),
        number: "1".into(),
        hash,
    }
}

// ---- format ----

#[test]
fn roundtrip() {
    let entries = vec![
        Entry {
            id: "mtg:lea:161".into(),
            name: "Bolt".into(),
            set_code: "lea".into(),
            number: "161".into(),
            hash: Some(std::array::from_fn(|i| i as u8)),
        },
        Entry {
            id: "mtg:plst:LEA-161".into(),
            name: "Bolt".into(),
            set_code: "plst".into(),
            number: "LEA-161".into(),
            hash: None,
        },
    ];
    let h = Header {
        game: "mtg".into(),
        built_at: "2026-11-23T10:00:00Z".into(),
        catalog_sha256: "ab".repeat(32),
        confirm_only: true,
        thresholds: Thresholds {
            identity_max: 90,
            name_gap: 5,
            printing_gap: 7,
        },
    };
    let idx = Index::load(&encode(&h, &entries).unwrap()).unwrap();
    assert_eq!(idx.header, h);
    assert_eq!(idx.len(), 2);
    assert_eq!(idx.has_hash, vec![true, false]);
    assert_eq!(idx.hashes[0], std::array::from_fn::<u8, 32, _>(|i| i as u8));
    assert_eq!(idx.hashes[1], [0u8; 32]);
    assert_eq!(idx.numbers, ["161", "LEA-161"]);
    assert_eq!(idx.entries(), entries);
}

#[test]
fn empty_index_and_determinism() {
    let data = encode(&header(), &[]).unwrap();
    let idx = Index::load(&data).unwrap();
    assert!(idx.is_empty() && idx.hashes.is_empty());
    let e = [entry(1, Some([0; 32]))];
    assert_eq!(
        encode(&header(), &e).unwrap(),
        encode(&header(), &e).unwrap()
    );
}

#[test]
fn unicode_strings() {
    let entries: Vec<Entry> = (1..6)
        .map(|i| Entry {
            name: format!("Limûl{i}"),
            ..entry(i, Some([i as u8; 32]))
        })
        .collect();
    let idx = Index::load(&encode(&header(), &entries).unwrap()).unwrap();
    assert_eq!(idx.names[0], "Limûl1");
    assert_eq!(idx.hashes[4], [5u8; 32]);
}

#[test]
fn rejects_bad_data() {
    for data in [
        &b""[..],
        &[b"XXXX".as_slice(), &[0; 20]].concat(),
        &[b"CLVI\x02\x00".as_slice(), &[0; 20]].concat(),
    ] {
        assert!(Index::load(data).is_err());
    }
}

#[test]
fn rejects_truncated_and_trailing() {
    let data = encode(&header(), &[entry(1, Some([0; 32]))]).unwrap();
    for cut in 0..data.len() {
        assert!(Index::load(&data[..cut]).is_err(), "cut {cut}");
    }
    let mut longer = data.clone();
    longer.push(0);
    assert!(Index::load(&longer).is_err());
    assert!(Index::load(&data).is_ok());
}

fn with_strings(strings: &str) -> Vec<u8> {
    let data = encode(&header(), &[entry(1, Some([0; 32]))]).unwrap();
    let good = br#"{"ids":["m:s:1"],"names":["A"],"numbers":["1"],"sets":["s"]}"#;
    let at = data.windows(good.len()).position(|w| w == good).unwrap() - 4;
    let mut out = data[..at].to_vec();
    out.extend((strings.len() as u32).to_le_bytes());
    out.extend(strings.as_bytes());
    out
}

#[test]
fn rejects_bad_string_arrays() {
    let ok = r#"{"ids":["m:s:1"],"names":["A"],"numbers":["1"],"sets":["s"]}"#;
    assert!(Index::load(&with_strings(ok)).is_ok());
    for bad in [
        r#"{"ids":["m:s:1"],"names":["A","B"],"numbers":["1"],"sets":["s"]}"#,
        r#"{"ids":["m:s:1","m:s:2"],"names":["A"],"numbers":["1"],"sets":["s"]}"#,
        r#"{"ids":[1],"names":["A"],"numbers":["1"],"sets":["s"]}"#,
        r#"{"ids":null,"names":["A"],"numbers":["1"],"sets":["s"]}"#,
        r#"{"names":["A"],"numbers":["1"],"sets":["s"]}"#,
        "not json",
    ] {
        assert!(Index::load(&with_strings(bad)).is_err(), "{bad}");
    }
}

#[test]
fn blocks_are_8_aligned() {
    for n in [0usize, 1, 3, 1000] {
        for built_at in ["t", "tttttt", "ttttttttttt"] {
            let entries: Vec<Entry> = (0..n).map(|i| entry(i, Some([0; 32]))).collect();
            let h = Header {
                built_at: built_at.into(),
                ..header()
            };
            let data = encode(&h, &entries).unwrap();
            let header_len = u32::from_le_bytes(data[6..10].try_into().unwrap()) as usize;
            let has_hash_at = 10 + header_len + 4;
            let hashes_at = has_hash_at + n + (8 - n % 8) % 8;
            assert_eq!(has_hash_at % 8, 0);
            assert_eq!(hashes_at % 8, 0);
            assert!(data[has_hash_at..has_hash_at + n].iter().all(|&b| b == 1));
            assert_eq!(Index::load(&data).unwrap().len(), n);
        }
    }
}

fn with_header(raw: &str) -> Vec<u8> {
    let data = encode(&header(), &[entry(1, Some([0; 32]))]).unwrap();
    let old = u32::from_le_bytes(data[6..10].try_into().unwrap()) as usize;
    let mut head = raw.as_bytes().to_vec();
    head.extend(vec![b' '; (8 - (14 + head.len()) % 8) % 8]);
    let mut out = data[..6].to_vec();
    out.extend((head.len() as u32).to_le_bytes());
    out.extend(head);
    out.extend(&data[10 + old..]);
    out
}

#[test]
fn unknown_header_keys_are_ignored_and_defaults_fill_missing_ones() {
    let raw = r#"{"game":"mtg","built_at":"t","catalog_sha256":"x","future":1,"thresholds":{"identity_max":90,"later":true}}"#;
    let h = Index::load(&with_header(raw)).unwrap().header;
    assert_eq!(
        h,
        Header {
            thresholds: Thresholds {
                identity_max: 90,
                ..Thresholds::default()
            },
            ..header()
        }
    );
    let minimal = r#"{"game":"mtg","built_at":"t","catalog_sha256":"x"}"#;
    assert_eq!(Index::load(&with_header(minimal)).unwrap().header, header());
    assert!(Index::load(&with_header(r#"{"game":"mtg","built_at":"t"}"#)).is_err());
    let bad = r#"{"game":"mtg","built_at":"t","catalog_sha256":"x","thresholds":3}"#;
    assert!(Index::load(&with_header(bad)).is_err());
}

#[test]
fn encode_defaults_are_the_reference_thresholds() {
    let t = Thresholds::default();
    assert_eq!((t.identity_max, t.name_gap, t.printing_gap), (60, 6, 8));
}

#[test]
fn reads_the_python_index() {
    let exp = json("expected.json");
    let idx = Index::load(&fixture("index.bin")).unwrap();
    assert_eq!(idx.header.game, "mtg");
    assert!(idx.header.confirm_only);
    assert_eq!(
        idx.header.catalog_sha256,
        exp["catalog_sha256"].as_str().unwrap()
    );
    let rows = exp["entries"].as_array().unwrap();
    assert_eq!(idx.len(), rows.len());
    for (i, r) in rows.iter().enumerate() {
        assert_eq!(idx.ids[i], r["id"].as_str().unwrap());
        assert_eq!(idx.names[i], r["name"].as_str().unwrap());
        assert_eq!(idx.sets[i], r["set"].as_str().unwrap());
        assert_eq!(idx.numbers[i], r["number"].as_str().unwrap());
        match r["hash"].as_str() {
            Some(h) => assert!(idx.has_hash[i] && hex(&idx.hashes[i]) == h),
            None => assert!(!idx.has_hash[i] && idx.hashes[i] == [0; 32]),
        }
    }
    assert!(
        !Index::load(&fixture("index_open.bin"))
            .unwrap()
            .header
            .confirm_only
    );
    let empty = Index::load(&fixture("index_empty.bin")).unwrap();
    assert!(!empty.is_empty() && empty.has_hash.iter().all(|h| !h));
}

#[test]
fn writes_the_same_bytes_as_python() {
    for name in ["index.bin", "index_open.bin", "index_empty.bin"] {
        let data = fixture(name);
        let idx = Index::load(&data).unwrap();
        assert_eq!(encode(&idx.header, &idx.entries()).unwrap(), data, "{name}");
    }
}

// ---- build ----

struct Env {
    db: Db,
    dir: tempfile::TempDir,
    images: ImageCacheDir,
}

fn normal_url(file: &str) -> String {
    format!("https://img.test/normal/{file}")
}

fn large_url(file: &str) -> String {
    format!("https://img.test/large/{file}")
}

impl Env {
    fn new() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_in_memory().unwrap();
        db.with(|c| {
            common::expansion(c, "aaa", "Set A", None);
            common::expansion(c, "bbb", "Set B", None);
            Ok(())
        })
        .unwrap();
        let images = ImageCacheDir::new(dir.path().join("images"));
        Env { db, dir, images }
    }

    fn cache_dir(&self) -> PathBuf {
        self.dir.path().join("vision")
    }

    fn add(&self, id: &str, kind: &str, normal: &str, large: &str) {
        self.db
            .with(|c| {
                c.execute(
                    "INSERT INTO printing(id, expansion_code, kind, name, search_text, number, number_key, \
                     image_url, image_large_url) VALUES (?1, 'aaa', ?2, ?3, ?3, ?4, ?4, ?5, ?6)",
                    params![id, kind, format!("Name {id}"), id.len().to_string(), normal, large],
                )?;
                Ok(())
            })
            .unwrap();
    }

    /// Puts `bytes` in the image cache as the file of `url`.
    fn cache(&self, url: &str, bytes: &[u8]) {
        let path = self.images.path_of(url);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn build(&self) -> (Index, Vec<String>) {
        self.build_with(|_, _| {})
    }

    fn build_with(&self, progress: impl FnMut(u64, u64)) -> (Index, Vec<String>) {
        self.db
            .with(|c| build_index(c, &self.images, &self.cache_dir(), progress))
            .unwrap()
    }

    fn store(&self) -> PathBuf {
        self.cache_dir().join(HASH_STORE)
    }
}

fn card_file(n: &str) -> Vec<u8> {
    fixture(&format!("cards/{n}.png"))
}

fn hash_of(n: &str) -> [u8; 32] {
    card_hash(&decode(&card_file(n)).unwrap())
}

/// The records of a hash store: `(file name, hash)`, in the Python layout (u16 LE name length, name, 32 bytes).
fn read_store(path: &Path) -> Vec<(String, [u8; 32])> {
    let data = std::fs::read(path).unwrap_or_default();
    let mut out = vec![];
    let mut pos = 0;
    while pos + 2 <= data.len() {
        let n = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        let end = pos + 2 + n + 32;
        assert!(end <= data.len(), "store has a partial record");
        let name = String::from_utf8(data[pos + 2..pos + 2 + n].to_vec()).unwrap();
        out.push((name, data[pos + 2 + n..end].try_into().unwrap()));
        pos = end;
    }
    out
}

fn record(name: &str, hash: &[u8; 32]) -> Vec<u8> {
    let mut r = (name.len() as u16).to_le_bytes().to_vec();
    r.extend(name.as_bytes());
    r.extend(hash);
    r
}

fn file_name(env: &Env, url: &str) -> String {
    env.images
        .path_of(url)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into()
}

#[test]
fn path_of_names_files_as_the_image_cache() {
    let dir = ImageCacheDir::new(PathBuf::from("/x/images"));
    let url = "https://cards.scryfall.io/normal/front/a/b/ab.jpg?1234";
    let digest: String = Sha256::digest(url.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        dir.path_of(url),
        PathBuf::from(format!("/x/images/{digest}.jpg"))
    );
    let png = "https://cards.scryfall.io/png/front/a/b/ab.png";
    assert!(dir.path_of(png).to_string_lossy().ends_with(".png"));
    assert!(dir
        .path_of("https://x.test/noext")
        .to_string_lossy()
        .ends_with(".jpg"));
}

#[tokio::test]
async fn image_cache_reads_the_files_of_path_of() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = ledger::images::ImageCache::new(tmp.path().to_path_buf(), reqwest::Client::new());
    let url = "https://img.test/normal/1.png";
    let path = ImageCacheDir::new(tmp.path().to_path_buf()).path_of(url);
    std::fs::write(&path, b"cached bytes").unwrap();
    let (bytes, content_type) = cache.get(url).await.unwrap().unwrap();
    assert_eq!(&bytes[..], b"cached bytes");
    assert_eq!(content_type, "image/png");
}

#[test]
fn build_matches_the_golden_entries() {
    let env = Env::new();
    let catalog = json("catalog.json");
    for r in catalog["rows"].as_array().unwrap() {
        let url = |k: &str| r[k].as_str().map(|p| format!("https://img.test/{p}"));
        let (normal, large) = (url("image"), url("image_large"));
        env.add(
            r["id"].as_str().unwrap(),
            r["kind"].as_str().unwrap(),
            normal.as_deref().unwrap_or(""),
            large.as_deref().unwrap_or(""),
        );
        for u in [normal, large].into_iter().flatten() {
            let file = dir().join(u.strip_prefix("https://img.test/").unwrap());
            env.cache(&u, &std::fs::read(file).unwrap());
        }
    }
    // the printings of the fixture have their own names, numbers and set
    env.db
        .with(|c| {
            for r in catalog["rows"].as_array().unwrap() {
                c.execute(
                    "UPDATE printing SET name = ?2, number = ?3, expansion_code = ?4 WHERE id = ?1",
                    params![
                        r["id"].as_str().unwrap(),
                        r["name"].as_str().unwrap(),
                        r["number"].as_str().unwrap(),
                        r["set_code"].as_str().unwrap()
                    ],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let (idx, warnings) = env.build();
    let rows = json("expected.json")["entries"].as_array().unwrap().clone();
    assert_eq!(idx.len(), rows.len());
    for (i, r) in rows.iter().enumerate() {
        assert_eq!(idx.ids[i], r["id"].as_str().unwrap());
        assert_eq!(idx.names[i], r["name"].as_str().unwrap());
        assert_eq!(idx.sets[i], r["set"].as_str().unwrap());
        assert_eq!(idx.numbers[i], r["number"].as_str().unwrap());
        match r["hash"].as_str() {
            Some(h) => assert!(
                idx.has_hash[i] && hex(&idx.hashes[i]) == h,
                "{}",
                idx.ids[i]
            ),
            None => assert!(!idx.has_hash[i]),
        }
    }
    // only the row without any image warns
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("mtg:bbb:200"));
    // the sealed product is not an entry
    assert!(!idx.ids.iter().any(|i| i.contains("sealed")));
}

#[test]
fn header_is_the_apps() {
    let env = Env::new();
    env.add("mtg:aaa:1", "card", "", "");
    let (a, _) = env.build();
    assert_eq!(a.header.game, "mtg");
    assert!(a.header.confirm_only);
    assert_eq!(a.header.thresholds, Thresholds::default());
    assert_eq!(a.header.catalog_sha256.len(), 64);
    assert!(a.header.built_at.ends_with('Z') && a.header.built_at.len() == 20);
    let (b, _) = env.build();
    assert_eq!(a.header.catalog_sha256, b.header.catalog_sha256);
    env.add("mtg:aaa:2", "card", "", "");
    let (c, _) = env.build();
    assert_ne!(a.header.catalog_sha256, c.header.catalog_sha256);
}

#[test]
fn only_card_rows_in_the_catalog_enter_sorted_by_id() {
    let env = Env::new();
    env.add("mtg:b:2", "card", "", "");
    env.add("mtg:a:10", "card", "", "");
    env.add("mtg:s:3", "sealed", "", "");
    env.add("mtg:c:4", "card", "", "");
    env.db
        .with(|c| {
            c.execute(
                "UPDATE printing SET in_catalog = 0 WHERE id = 'mtg:c:4'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let (idx, _) = env.build();
    assert_eq!(idx.ids, ["mtg:a:10", "mtg:b:2"]);
}

#[test]
fn normal_image_is_hashed_first_then_large() {
    let env = Env::new();
    let (n1, l1) = (normal_url("1.png"), large_url("2.png"));
    env.add("mtg:aaa:1", "card", &n1, &l1);
    env.cache(&n1, &card_file("1"));
    env.cache(&l1, &card_file("2"));
    // normal missing from the cache -> large
    let (n2, l2) = (normal_url("3.png"), large_url("4.png"));
    env.add("mtg:aaa:2", "card", &n2, &l2);
    env.cache(&l2, &card_file("4"));
    // no normal url at all -> large
    env.add("mtg:aaa:3", "card", "", &large_url("5.png"));
    env.cache(&large_url("5.png"), &card_file("5"));
    // only normal
    env.add("mtg:aaa:4", "card", &normal_url("6.png"), "");
    env.cache(&normal_url("6.png"), &card_file("6"));
    let (idx, warnings) = env.build();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        idx.hashes,
        vec![hash_of("1"), hash_of("4"), hash_of("5"), hash_of("6")]
    );
}

#[test]
fn corrupt_image_enters_without_hash_and_warns() {
    let env = Env::new();
    let corrupt = std::fs::read(dir().join("cards/13_corrupt.png")).unwrap();
    assert!(decode(&corrupt).is_none());
    let (bad, good) = (normal_url("bad.png"), normal_url("good.png"));
    env.add("mtg:aaa:1", "card", &bad, "");
    env.add("mtg:aaa:2", "card", &good, "");
    env.cache(&bad, &corrupt);
    env.cache(&good, &card_file("1"));
    let (idx, warnings) = env.build();
    assert_eq!(idx.has_hash, vec![false, true]);
    assert_eq!(idx.hashes[0], [0; 32]);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("mtg:aaa:1"));
    // the cache never keeps a hash for the undecodable file
    let store = read_store(&env.store());
    assert_eq!(store, vec![(file_name(&env, &good), hash_of("1"))]);
    // and a rebuild still warns instead of finding a stored hash
    let (again, warnings) = env.build();
    assert_eq!(again.has_hash, vec![false, true]);
    assert_eq!(warnings.len(), 1);
}

#[test]
fn corrupt_normal_falls_back_to_large() {
    let env = Env::new();
    let (n, l) = (normal_url("13_corrupt.png"), large_url("13.png"));
    env.add("mtg:bbb:201", "card", &n, &l);
    env.cache(
        &n,
        &std::fs::read(dir().join("cards/13_corrupt.png")).unwrap(),
    );
    env.cache(&l, &card_file("13"));
    let (idx, warnings) = env.build();
    assert!(warnings.is_empty(), "{warnings:?}");
    let want = json("expected.json")["fallback_row"]["hash"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(hex(&idx.hashes[0]), want);
}

#[test]
fn row_without_any_image_warns() {
    let env = Env::new();
    env.add("mtg:aaa:1", "card", "", "");
    env.add("mtg:aaa:2", "card", &normal_url("gone.png"), "");
    let (idx, warnings) = env.build();
    assert_eq!(idx.has_hash, vec![false, false]);
    assert_eq!(warnings.len(), 2);
}

#[test]
fn hash_store_is_shared_with_python_format() {
    let env = Env::new();
    let (a, b) = (normal_url("a.png"), normal_url("b.png"));
    env.add("mtg:aaa:1", "card", &a, "");
    env.add("mtg:aaa:2", "card", &b, "");
    env.cache(&a, &card_file("1"));
    env.cache(&b, &card_file("2"));
    env.build();
    let mut store = read_store(&env.store());
    store.sort();
    let mut want = vec![
        (file_name(&env, &a), hash_of("1")),
        (file_name(&env, &b), hash_of("2")),
    ];
    want.sort();
    assert_eq!(store, want);
    // a second build adds nothing
    let before = std::fs::read(env.store()).unwrap();
    env.build();
    assert_eq!(std::fs::read(env.store()).unwrap(), before);
}

#[test]
fn cached_hash_is_used_without_the_file() {
    let env = Env::new();
    let url = normal_url("never-downloaded.png");
    env.add("mtg:aaa:1", "card", &url, "");
    let fake = [7u8; 32];
    std::fs::create_dir_all(env.cache_dir()).unwrap();
    // records written the way Python does, an unrelated one first
    let mut data = record("other.jpg", &[1; 32]);
    data.extend(record(&file_name(&env, &url), &fake));
    std::fs::write(env.store(), data).unwrap();
    let (idx, warnings) = env.build();
    assert!(warnings.is_empty());
    assert_eq!(idx.hashes[0], fake);
    assert!(idx.has_hash[0]);
}

#[test]
fn a_partial_trailing_record_is_cut_and_the_store_stays_valid() {
    let env = Env::new();
    let url = normal_url("a.png");
    env.add("mtg:aaa:1", "card", &url, "");
    env.cache(&url, &card_file("3"));
    std::fs::create_dir_all(env.cache_dir()).unwrap();
    let mut data = record("kept.jpg", &[9; 32]);
    data.extend(&record("cut.jpg", &[8; 32])[..20]);
    std::fs::write(env.store(), data).unwrap();
    let (idx, _) = env.build();
    assert_eq!(idx.hashes[0], hash_of("3"));
    let store = read_store(&env.store()); // panics on a partial record
    assert_eq!(store.len(), 2);
    assert_eq!(store[0], ("kept.jpg".to_string(), [9; 32]));
    assert_eq!(store[1], (file_name(&env, &url), hash_of("3")));
}

#[test]
fn progress_counts_the_cards() {
    let env = Env::new();
    for i in 0..30 {
        let url = normal_url(&format!("{i}.png"));
        env.add(&format!("mtg:aaa:{i:02}"), "card", &url, "");
        env.cache(&url, &card_file(&(i % 12 + 1).to_string()));
    }
    let mut calls = vec![];
    let (idx, _) = env.build_with(|done, total| calls.push((done, total)));
    assert!(idx.has_hash.iter().all(|&h| h));
    assert!(calls.iter().all(|&(d, t)| t == 30 && d <= 30));
    assert!(calls.windows(2).all(|w| w[0].0 <= w[1].0));
    assert_eq!(calls.last(), Some(&(30, 30)));
}

#[test]
fn hashes_are_stored_in_batches_so_an_interrupted_build_keeps_them() {
    let env = Env::new();
    for n in 1..=8 {
        let url = normal_url(&format!("c{n}.png"));
        env.add(&format!("mtg:aaa:{n:02}"), "card", &url, "");
        env.cache(&url, &card_file(&(n % 4 + 1).to_string()));
    }
    let rows = env.db.with(|c| read_rows(c)).unwrap();
    // The app is closed after 6 of the 8 cards: batches of 2 are already on disk.
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        build_from_rows(rows, &env.images, &env.cache_dir(), 2, |done, _| {
            assert!(done < 6, "app closed");
        })
    }));
    assert!(crashed.is_err());
    let kept = read_store(&env.store());
    assert!(kept.len() >= 4, "only {} hashes survived", kept.len());
    // The next build reuses them and completes the store.
    let (idx, warnings) = env.build();
    assert!(warnings.is_empty() && idx.has_hash.iter().all(|h| *h));
    assert_eq!(read_store(&env.store()).len(), 8);
}

#[test]
fn warnings_tell_a_missing_image_from_a_corrupt_one() {
    let env = Env::new();
    let (bad, absent) = (normal_url("bad.png"), normal_url("absent.png"));
    env.add("mtg:aaa:1", "card", &bad, "");
    env.add("mtg:aaa:2", "card", &absent, "");
    env.cache(&bad, b"garbage");
    let (_, warnings) = env.build();
    assert!(warnings[0].contains("mtg:aaa:1") && warnings[0].contains("not decodable"));
    assert!(warnings[1].contains("mtg:aaa:2") && warnings[1].contains("not downloaded"));
}

#[test]
fn a_corrupt_cached_image_is_deleted_so_the_next_update_downloads_it_again() {
    let env = Env::new();
    let bad = normal_url("bad.png");
    env.add("mtg:aaa:1", "card", &bad, "");
    env.cache(&bad, b"garbage");
    let path = env.images.path_of(&bad);
    assert!(path.exists());
    let (_, warnings) = env.build();
    assert!(warnings[0].contains("not decodable"));
    assert!(!path.exists(), "the undecodable file is still in the cache");
}

#[test]
fn load_current_caches_the_index_and_reloads_when_the_file_changes() {
    use ledger::vision::store::{index_path, load_current};
    let data = tempfile::tempdir().unwrap();
    assert!(load_current(data.path()).is_none());
    let path = index_path(data.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, fixture("index.bin")).unwrap();
    let first = load_current(data.path()).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &first,
        &load_current(data.path()).unwrap()
    ));

    // A new build renames a new file over it.
    let part = path.with_extension("bin.part");
    std::fs::write(&part, fixture("index_empty.bin")).unwrap();
    std::fs::rename(&part, &path).unwrap();
    let second = load_current(data.path()).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    assert_ne!(first.ids.len(), 0);
    assert!(second.has_hash.iter().all(|h| !h));

    // Not an index: nothing to recognize with.
    std::fs::write(&path, b"junk").unwrap();
    assert!(load_current(data.path()).is_none());
}
