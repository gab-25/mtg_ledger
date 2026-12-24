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

#[derive(Clone)]
pub struct ImageCache {
    dir: PathBuf,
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
            dir,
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
        let (ext, content_type) = kind_of(&parsed);
        let digest = Sha256::digest(url.as_bytes());
        let name: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let path = self.dir.join(format!("{name}.{ext}"));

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

        tokio::fs::create_dir_all(&self.dir).await.map_err(io)?;
        let part = self.dir.join(format!(
            "{name}.{ext}.{}-{}.part",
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
