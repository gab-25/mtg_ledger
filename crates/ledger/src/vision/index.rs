//! The `CLVI` v1 index format, as `cardledger_vision/index.py` (little-endian, hashes 8-aligned).
//!
//! Layout: magic `CLVI`, u16 version, u32 header_len, header JSON padded with spaces so that the `has_hash` bytes
//! start 8-aligned, u32 n, n `has_hash` bytes, zero padding to a multiple of 8, n x 32 bytes of hashes, u32
//! strings_len, strings JSON `{"ids","names","numbers","sets"}`. The JSON is written as Python's
//! `json.dumps(sort_keys=True, separators=(",", ":"), ensure_ascii=False)`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{Error, Result};

pub const MAGIC: &[u8; 4] = b"CLVI";
pub const FORMAT_VERSION: u16 = 1;
pub const HASH_BYTES: usize = 32;
const PREFIX: usize = 10;

fn invalid(what: &str) -> Error {
    Error::Source(format!("invalid index: {what}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    pub identity_max: u32,
    pub name_gap: u32,
    pub printing_gap: u32,
}

impl Default for Thresholds {
    /// The defaults of `cardledger_vision` v0.4.0.
    fn default() -> Self {
        Self {
            identity_max: 60,
            name_gap: 6,
            printing_gap: 8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    /// Always `"mtg"`: a required key of the `CLVI` header, kept so the file format stays the one of the
    /// existing `mtg.bin` files (and of the golden fixtures).
    pub game: String,
    pub built_at: String,
    pub catalog_sha256: String,
    #[serde(default)]
    pub confirm_only: bool,
    #[serde(default)]
    pub thresholds: Thresholds,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub number: String,
    pub hash: Option<[u8; 32]>,
}

/// A loaded index in column form; `hashes[i]` is all zeros when `has_hash[i]` is false.
#[derive(Clone, Debug)]
pub struct Index {
    pub header: Header,
    pub ids: Vec<String>,
    pub names: Vec<String>,
    pub sets: Vec<String>,
    pub numbers: Vec<String>,
    pub has_hash: Vec<bool>,
    pub hashes: Vec<[u8; 32]>,
    /// The recognition's normalized keys, built on first use (the rows are not expected to change after `load`).
    pub(crate) match_keys: std::sync::OnceLock<crate::vision::recognize::MatchKeys>,
}

/// Python's `_json`: keys sorted (serde_json's map is a BTreeMap), compact, UTF-8 as is.
fn to_json(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("a JSON value serializes")
}

pub fn encode(header: &Header, entries: &[Entry]) -> Result<Vec<u8>> {
    let n = entries.len();
    let mut head =
        to_json(&serde_json::to_value(header).map_err(|e| Error::Source(e.to_string()))?);
    let pad = (8 - (PREFIX + head.len() + 4) % 8) % 8;
    head.extend(std::iter::repeat_n(b' ', pad));
    let strings = to_json(&json!({
        "ids": entries.iter().map(|e| &e.id).collect::<Vec<_>>(),
        "names": entries.iter().map(|e| &e.name).collect::<Vec<_>>(),
        "sets": entries.iter().map(|e| &e.set_code).collect::<Vec<_>>(),
        "numbers": entries.iter().map(|e| &e.number).collect::<Vec<_>>(),
    }));

    let mut out = Vec::with_capacity(PREFIX + head.len() + 4 + n * 33 + 8 + strings.len() + 4);
    out.extend(MAGIC);
    out.extend(FORMAT_VERSION.to_le_bytes());
    out.extend((head.len() as u32).to_le_bytes());
    out.extend(head);
    out.extend((n as u32).to_le_bytes());
    out.extend(entries.iter().map(|e| u8::from(e.hash.is_some())));
    out.extend(std::iter::repeat_n(0u8, (8 - n % 8) % 8));
    for e in entries {
        out.extend(e.hash.unwrap_or([0; HASH_BYTES]));
    }
    out.extend((strings.len() as u32).to_le_bytes());
    out.extend(strings);
    Ok(out)
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(size)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| invalid("truncated index"))?;
        let chunk = &self.data[self.pos..end];
        self.pos = end;
        Ok(chunk)
    }

    fn u32(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")) as usize)
    }
}

fn strings_of(strings: &Value, key: &str, n: usize) -> Result<Vec<String>> {
    let bad = || invalid("string arrays do not match the entry count");
    let arr = strings.get(key).and_then(Value::as_array).ok_or_else(bad)?;
    if arr.len() != n {
        return Err(bad());
    }
    arr.iter()
        .map(|s| s.as_str().map(str::to_owned).ok_or_else(bad))
        .collect()
}

impl Index {
    pub fn load(data: &[u8]) -> Result<Index> {
        let mut r = Reader { data, pos: 0 };
        if r.take(4)? != MAGIC {
            return Err(invalid("bad magic"));
        }
        let version = u16::from_le_bytes(r.take(2)?.try_into().expect("2 bytes"));
        if version != FORMAT_VERSION {
            return Err(invalid(&format!("unsupported format version {version}")));
        }
        let header_len = r.u32()?;
        let header: Header =
            serde_json::from_slice(r.take(header_len)?).map_err(|_| invalid("invalid header"))?;

        let n = r.u32()?;
        let has_hash: Vec<bool> = r.take(n)?.iter().map(|&b| b != 0).collect();
        r.take((8 - n % 8) % 8)?;
        let raw = r.take(
            n.checked_mul(HASH_BYTES)
                .ok_or_else(|| invalid("truncated index"))?,
        )?;
        let hashes: Vec<[u8; 32]> = raw.as_chunks::<HASH_BYTES>().0.to_vec();
        let strings_len = r.u32()?;
        let strings: Value = serde_json::from_slice(r.take(strings_len)?)
            .map_err(|_| invalid("invalid strings JSON"))?;
        if r.pos != data.len() {
            return Err(invalid("trailing data"));
        }
        Ok(Index {
            header,
            ids: strings_of(&strings, "ids", n)?,
            names: strings_of(&strings, "names", n)?,
            sets: strings_of(&strings, "sets", n)?,
            numbers: strings_of(&strings, "numbers", n)?,
            has_hash,
            hashes,
            match_keys: std::sync::OnceLock::new(),
        })
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The rows as `Entry` values (to encode the index again).
    pub fn entries(&self) -> Vec<Entry> {
        (0..self.len())
            .map(|i| Entry {
                id: self.ids[i].clone(),
                name: self.names[i].clone(),
                set_code: self.sets[i].clone(),
                number: self.numbers[i].clone(),
                hash: self.has_hash[i].then_some(self.hashes[i]),
            })
            .collect()
    }
}
