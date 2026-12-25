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
use crate::{Error, Result};

/// Cache file of the image hashes; rename it if the hash recipe changes.
pub const HASH_STORE: &str = "hashes-inner.bin";

struct Row {
    id: String,
    name: String,
    set_code: String,
    number: String,
    normal: String,
    large: String,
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

struct Hasher<'a> {
    images: &'a ImageCacheDir,
    pool: Mutex<HashMap<String, [u8; 32]>>,
    new: Mutex<Vec<(String, [u8; 32])>>,
}

impl Hasher<'_> {
    /// The hash of the image cached for `url`: from the store by file name, otherwise decoded from the file
    /// (and added to the new records). `None` when the file is missing or does not decode.
    fn hash_url(&self, url: &str) -> Option<[u8; 32]> {
        if url.is_empty() {
            return None;
        }
        let path = self.images.path_of(url);
        let name = path.file_name()?.to_str()?.to_owned();
        if let Some(h) = self.pool.lock().ok()?.get(&name) {
            return Some(*h);
        }
        let image = decode(&std::fs::read(&path).ok()?)?;
        let h = card_hash(&image);
        let mut pool = self.pool.lock().ok()?;
        if !pool.contains_key(&name) {
            pool.insert(name.clone(), h);
            self.new.lock().ok()?.push((name, h));
        }
        Some(h)
    }

    /// The `normal` image first, then `large` when normal is missing or does not decode.
    fn hash_row(&self, row: &Row) -> Option<[u8; 32]> {
        self.hash_url(&row.normal)
            .or_else(|| self.hash_url(&row.large))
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

fn read_rows(conn: &Connection) -> Result<Vec<Row>> {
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

/// The index of the catalog's cards (`kind = 'card'`, `in_catalog = 1`, sorted by id), hashed on every core from
/// the images in `images`; `cache_dir` holds the hash store. A card without a usable image enters without a
/// hash and adds a warning. `progress(done, total)` is called as cards are hashed.
pub fn build_index(
    conn: &Connection,
    images: &ImageCacheDir,
    cache_dir: &Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<(Index, Vec<String>)> {
    let rows = read_rows(conn)?;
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
    let mut hashes: Vec<Option<[u8; 32]>> = vec![None; total];
    let (tx, rx) = mpsc::channel::<(usize, Option<[u8; 32]>)>();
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
            progress(done, total as u64);
        }
    });

    let new = hasher.new.into_inner().map_err(|_| Error::Poisoned)?;
    if !new.is_empty() {
        append_store(&store, &new);
    }

    let mut warnings = Vec::new();
    for (row, hash) in rows.iter().zip(&hashes) {
        if hash.is_none() {
            let why = match (row.normal.is_empty(), row.large.is_empty()) {
                (true, true) => "no image URL",
                _ => "image missing from the cache or not decodable",
            };
            warnings.push(format!(
                "{} ({}): {why}, entered without hash",
                row.id, row.name
            ));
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
            hash,
        })
        .collect();
    let index = Index::load(&encode(&header, &entries)?)?;
    Ok((index, warnings))
}
