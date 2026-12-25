//! Builds the recognition index from the catalog and the on-disk image cache (no downloads here), with the
//! cache of the hashes of `cardledger_vision/images.py`.
//!
//! The hash store `hashes-inner.bin` keeps `{image file name: hash}` as records of a u16 LE name length, the
//! name and 32 hash bytes, so Python and Rust can share it. A name found in the store is trusted without
//! touching the file; a hash is stored only when the file decoded.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::images::{card_hash, decode};
use super::index::{encode, Entry, Header, Index, Thresholds};
use crate::images::ImageCacheDir;
use crate::Result;

/// Cache file of the image hashes; rename it if the hash recipe changes.
pub const HASH_STORE: &str = "hashes-inner.bin";

/// A catalog card as the index needs it.
pub struct Row {
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub number: String,
    pub normal: String,
    pub large: String,
}

/// `{file name: hash}` from the store. A trailing incomplete record (an interrupted write) is dropped and the
/// file cut after the last whole one, so the next appends continue a valid file.
fn load_store(store: &Path) -> HashMap<String, [u8; 32]> {
    let Ok(data) = std::fs::read(store) else {
        return HashMap::new();
    };
    let mut hashes = HashMap::new();
    let mut pos = 0;
    while pos + 2 <= data.len() {
        let n = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        let end = pos + 2 + n + 32;
        if end > data.len() {
            break;
        }
        let Ok(name) = std::str::from_utf8(&data[pos + 2..pos + 2 + n]) else {
            break;
        };
        hashes.insert(
            name.to_owned(),
            data[pos + 2 + n..end].try_into().expect("32 bytes"),
        );
        pos = end;
    }
    if pos < data.len() {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(store) {
            let _ = f.set_len(pos as u64);
        }
    }
    hashes
}

/// Appends the records; a failure only means the hashes are not kept.
fn append_store(store: &Path, records: &[(String, [u8; 32])]) {
    let mut blob = Vec::new();
    for (name, hash) in records {
        blob.extend((name.len() as u16).to_le_bytes());
        blob.extend(name.as_bytes());
        blob.extend(hash);
    }
    if let Some(parent) = store.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(store)
    {
        let _ = f.write_all(&blob);
    }
}

type Hashed = std::result::Result<[u8; 32], Why>;

/// Why a card has no hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    NoUrl,
    /// The image file is not in the cache (not downloaded yet, or the download failed).
    Missing,
    /// The file exists but does not decode.
    Corrupt,
}

struct Hasher<'a> {
    images: &'a ImageCacheDir,
    pool: Mutex<HashMap<String, [u8; 32]>>,
    new: Mutex<Vec<(String, [u8; 32])>>,
}

impl Hasher<'_> {
    /// The hash of the image cached for `url`: from the store by file name, otherwise decoded from the file
    /// (and added to the new records).
    fn hash_url(&self, url: &str) -> Hashed {
        if url.is_empty() {
            return Err(Why::NoUrl);
        }
        let path = self.images.path_of(url);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(Why::Missing)?
            .to_owned();
        if let Some(h) = self.pool.lock().map_err(|_| Why::Missing)?.get(&name) {
            return Ok(*h);
        }
        let bytes = std::fs::read(&path).map_err(|_| Why::Missing)?;
        let Some(image) = decode(&bytes) else {
            // the cache only checks that a file exists: drop it so the next update downloads it again
            let _ = std::fs::remove_file(&path);
            return Err(Why::Corrupt);
        };
        let h = card_hash(&image);
        let mut pool = self.pool.lock().map_err(|_| Why::Missing)?;
        if !pool.contains_key(&name) {
            pool.insert(name.clone(), h);
            self.new.lock().map_err(|_| Why::Missing)?.push((name, h));
        }
        Ok(h)
    }

    /// The `normal` image first, then `large` when normal is missing or does not decode. The failure reports
    /// the worst problem seen: a corrupt file over a missing one over no URL.
    fn hash_row(&self, row: &Row) -> Hashed {
        let first = self.hash_url(&row.normal);
        let Err(a) = first else { return first };
        let second = self.hash_url(&row.large);
        let Err(b) = second else { return second };
        Err(if a == Why::Corrupt || b == Why::Corrupt {
            Why::Corrupt
        } else if a == Why::Missing || b == Why::Missing {
            Why::Missing
        } else {
            Why::NoUrl
        })
    }

    /// Takes the new records out when at least `limit` are waiting (all of them with `limit` 1).
    fn take_new(&self, limit: usize) -> Vec<(String, [u8; 32])> {
        let mut new = self.new.lock().unwrap_or_else(|e| e.into_inner());
        if new.len() >= limit {
            std::mem::take(&mut *new)
        } else {
            Vec::new()
        }
    }
}

/// A stable digest of the catalog as imported: sha256 of the ordered `id`, `image_url`, `image_large_url` lines
/// of the rows that enter the index. It changes when the catalog (or an image URL) changes.
fn catalog_digest(rows: &[Row]) -> String {
    let mut h = Sha256::new();
    for r in rows {
        for part in [&r.id, &r.normal, &r.large] {
            h.update(part.as_bytes());
            h.update([0]);
        }
        h.update(b"\n");
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The cards that enter the index (`kind = 'card'`, `in_catalog = 1`, sorted by id).
pub fn read_rows(conn: &Connection) -> Result<Vec<Row>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, expansion_code, number, image_url, image_large_url FROM printing \
         WHERE kind = 'card' AND in_catalog = 1 ORDER BY id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Row {
                id: r.get(0)?,
                name: r.get(1)?,
                set_code: r.get(2)?,
                number: r.get(3)?,
                normal: r.get(4)?,
                large: r.get(5)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Hashes are appended to the store every this many new ones, so an interrupted first build keeps its work.
pub const STORE_BATCH: usize = 2000;

/// Why a card entered the index without a hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The card has no image URL.
    NoUrl,
    /// The image is not in the cache (not downloaded yet, or its download failed).
    NotDownloaded,
    /// The cached file does not decode.
    Corrupt,
}

/// What a build found: the entry counts and one `(card label, problem)` per hashless entry, in index order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildReport {
    pub entries: usize,
    pub with_hash: usize,
    pub problems: Vec<(String, Problem)>,
}

impl BuildReport {
    pub fn without_hash(&self) -> usize {
        self.entries - self.with_hash
    }

    pub fn count(&self, problem: Problem) -> usize {
        self.problems.iter().filter(|(_, p)| *p == problem).count()
    }

    /// The first `n` cards with `problem`.
    pub fn examples(&self, problem: Problem, n: usize) -> Vec<&str> {
        self.problems
            .iter()
            .filter(|(_, p)| *p == problem)
            .take(n)
            .map(|(l, _)| l.as_str())
            .collect()
    }
}

/// The index of the catalog's cards, hashed on every core from the images in `images`; `cache_dir` holds the
/// hash store. A card without a usable image enters without a hash and adds a warning (one per card).
/// `progress(done, total)` is called as cards are hashed.
pub fn build_index(
    conn: &Connection,
    images: &ImageCacheDir,
    cache_dir: &Path,
    progress: impl FnMut(u64, u64),
) -> Result<(Index, Vec<String>)> {
    let rows = read_rows(conn)?;
    let (index, report) = build_from_rows(rows, images, cache_dir, STORE_BATCH, progress)?;
    let warnings = report
        .problems
        .iter()
        .map(|(label, problem)| {
            let why = match problem {
                Problem::NoUrl => "no image URL",
                Problem::NotDownloaded => "image not downloaded",
                Problem::Corrupt => "image not decodable",
            };
            format!("{label}: {why}, entered without hash")
        })
        .collect();
    Ok((index, warnings))
}

/// [`build_index`] over rows already read (so the database need not stay locked while hashing), appending the
/// new hashes to the store every `store_batch` of them and returning the counts instead of warning lines.
pub fn build_from_rows(
    rows: Vec<Row>,
    images: &ImageCacheDir,
    cache_dir: &Path,
    store_batch: usize,
    mut progress: impl FnMut(u64, u64),
) -> Result<(Index, BuildReport)> {
    let total = rows.len();
    let store = cache_dir.join(HASH_STORE);
    let hasher = Hasher {
        images,
        pool: Mutex::new(load_store(&store)),
        new: Mutex::new(Vec::new()),
    };

    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(total.max(1));
    let next = AtomicUsize::new(0);
    let mut hashes: Vec<Hashed> = vec![Err(Why::NoUrl); total];
    let (tx, rx) = mpsc::channel::<(usize, Hashed)>();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let tx = tx.clone();
            let (rows, next, hasher) = (&rows, &next, &hasher);
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(row) = rows.get(i) else { break };
                if tx.send((i, hasher.hash_row(row))).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        let mut done = 0u64;
        for (i, h) in rx {
            hashes[i] = h;
            done += 1;
            let batch = hasher.take_new(store_batch.max(1));
            if !batch.is_empty() {
                append_store(&store, &batch);
            }
            progress(done, total as u64);
        }
    });

    let rest = hasher.take_new(1);
    if !rest.is_empty() {
        append_store(&store, &rest);
    }

    let mut report = BuildReport {
        entries: total,
        ..BuildReport::default()
    };
    for (row, hash) in rows.iter().zip(&hashes) {
        match hash {
            Ok(_) => report.with_hash += 1,
            Err(why) => report.problems.push((
                format!("{} ({})", row.id, row.name),
                match why {
                    Why::NoUrl => Problem::NoUrl,
                    Why::Missing => Problem::NotDownloaded,
                    Why::Corrupt => Problem::Corrupt,
                },
            )),
        }
    }

    let header = Header {
        game: "mtg".into(),
        built_at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        catalog_sha256: catalog_digest(&rows),
        confirm_only: true,
        thresholds: Thresholds::default(),
    };
    let entries: Vec<Entry> = rows
        .into_iter()
        .zip(hashes)
        .map(|(r, hash)| Entry {
            id: r.id,
            name: r.name,
            set_code: r.set_code,
            number: r.number,
            hash: hash.ok(),
        })
        .collect();
    let index = Index::load(&encode(&header, &entries)?)?;
    Ok((index, report))
}
