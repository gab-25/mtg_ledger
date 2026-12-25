//! On-disk cache of the card images, filled from the Scryfall URLs on first view.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::{Error, Result};

const MAX_CONCURRENT_DOWNLOADS: usize = 4;

/// Makes the temporary file name of every download unique within the process.
static DOWNLOADS: AtomicU64 = AtomicU64::new(0);

/// The folder of the cached images and the naming of its files: `sha256(url)` in hex plus `.jpg` or `.png`
/// (from the URL's path). Lets other code find a cached file without downloading.
#[derive(Clone, Debug)]
pub struct ImageCacheDir {
    dir: PathBuf,
}

impl ImageCacheDir {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file that holds (or will hold) the image at `url`.
    pub fn path_of(&self, url: &str) -> PathBuf {
        let ext = match url::Url::parse(url) {
            Ok(parsed) => kind_of(&parsed).0,
            Err(_) => "jpg",
        };
        let digest = Sha256::digest(url.as_bytes());
        let name: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join(format!("{name}.{ext}"))
    }
}

#[derive(Clone)]
pub struct ImageCache {
    files: ImageCacheDir,
    client: reqwest::Client,
    slots: Arc<Semaphore>,
}

/// `(file extension, content type)` taken from the path of the URL; `.jpg` when it says nothing usable.
fn kind_of(url: &url::Url) -> (&'static str, &'static str) {
    let ext = Path::new(url.path())
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("png") => ("png", "image/png"),
        _ => ("jpg", "image/jpeg"),
    }
}

fn io(e: std::io::Error) -> Error {
    Error::Source(format!("image cache: {e}"))
}

impl ImageCache {
    pub fn new(dir: PathBuf, client: reqwest::Client) -> Self {
        Self {
            files: ImageCacheDir::new(dir),
            client,
            slots: Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS)),
        }
    }

    /// The image at `url` with its content type: from disk when cached, otherwise downloaded and stored.
    /// `None` when the URL is not http(s), the source answers with an error or the network is unreachable;
    /// nothing is written in that case.
    pub async fn get(&self, url: &str) -> Result<Option<(Bytes, &'static str)>> {
        let Ok(parsed) = url::Url::parse(url) else {
            return Ok(None);
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            return Ok(None);
        }
        let (_, content_type) = kind_of(&parsed);
        let path = self.files.path_of(url);

        match tokio::fs::read(&path).await {
            Ok(bytes) => return Ok(Some((bytes.into(), content_type))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(e)),
        }

        let _slot = self
            .slots
            .acquire()
            .await
            .map_err(|e| Error::Source(e.to_string()))?;
        let Ok(res) = self.client.get(parsed).send().await else {
            return Ok(None);
        };
        if !res.status().is_success() {
            return Ok(None);
        }
        let is_image = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("image/"));
        if !is_image {
            return Ok(None);
        }
        let Ok(body) = res.bytes().await else {
            return Ok(None);
        };

        tokio::fs::create_dir_all(self.files.dir())
            .await
            .map_err(io)?;
        let part = path.with_file_name(format!(
            "{}.{}-{}.part",
            path.file_name().unwrap_or_default().to_string_lossy(),
            std::process::id(),
            DOWNLOADS.fetch_add(1, Ordering::Relaxed)
        ));
        let stored = match tokio::fs::write(&part, &body).await {
            Ok(()) => tokio::fs::rename(&part, &path).await,
            Err(e) => Err(e),
        };
        if let Err(e) = stored {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(io(e));
        }
        Ok(Some((body, content_type)))
    }
}
