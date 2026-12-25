//! Where the recognition index lives on disk and its cached, reloading handle.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::index::Index;

/// `<data_dir>/vision`: the index and the hash cache.
pub fn vision_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("vision")
}

/// `<data_dir>/vision/mtg.bin`.
pub fn index_path(data_dir: &Path) -> PathBuf {
    vision_dir(data_dir).join("mtg.bin")
}

/// What identifies a version of the file: the index is replaced by renaming a new file over it, so the inode
/// changes with every build.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    ino: u64,
    len: u64,
    modified: Option<SystemTime>,
}

fn stamp(path: &Path) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path).ok()?;
    Some(Stamp {
        ino: m.ino(),
        len: m.len(),
        modified: m.modified().ok(),
    })
}

type Loaded = HashMap<PathBuf, (Stamp, Arc<Index>)>;

static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// The index in `<data_dir>/vision/mtg.bin`, or `None` when it does not exist (or does not parse). The loaded
/// index is kept and handed out again until the file changes, so calling this per capture costs one `stat`.
pub fn load_current(data_dir: &Path) -> Option<Arc<Index>> {
    let path = index_path(data_dir);
    let Some(now) = stamp(&path) else {
        LOADED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .remove(&path);
        return None;
    };
    let mut cache = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some((seen, index)) = cache.get(&path) {
        if *seen == now {
            return Some(index.clone());
        }
    }
    let index = Arc::new(Index::load(&std::fs::read(&path).ok()?).ok()?);
    cache.insert(path, (now, index.clone()));
    Some(index)
}
