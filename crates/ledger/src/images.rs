//! On-disk cache of the card images, filled from the Scryfall URLs on first view.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use tokio::time::Instant;

use crate::{Error, Result};

const MAX_CONCURRENT_DOWNLOADS: usize = 4;

/// Minimum time between two requests of a bulk download: at most 10 requests per second overall, whatever
/// the number of workers (Scryfall's courtesy limit).
pub const BULK_INTERVAL: Duration = Duration::from_millis(100);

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
    max_network_errors: u32,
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
            max_network_errors: MAX_NETWORK_ERRORS,
        }
    }

    /// A bulk download gives up after `n` consecutive requests without any answer ([`MAX_NETWORK_ERRORS`] by
    /// default).
    pub fn with_max_network_errors(mut self, n: u32) -> Self {
        self.max_network_errors = n;
        self
    }

    /// The image at `url` with its content type: from disk when cached, otherwise downloaded and stored.
    /// `None` when the URL is not http(s), the source answers with an error or the network is unreachable;
    /// nothing is written in that case.
    pub async fn get(&self, url: &str) -> Result<Option<(Bytes, &'static str)>> {
        Ok(match self.fetch(url, None).await? {
            Fetched::Got(bytes, content_type) => Some((bytes, content_type)),
            _ => None,
        })
    }

    /// [`get`](Self::get), waiting for `pacer` before every network request. On 429/503 the pacer is paused
    /// for the `Retry-After` of the answer and the URL is requested once more.
    async fn fetch(&self, url: &str, pacer: Option<&Pacer>) -> Result<Fetched> {
        let Ok(parsed) = url::Url::parse(url) else {
            return Ok(Fetched::Absent);
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            return Ok(Fetched::Absent);
        }
        let (_, content_type) = kind_of(&parsed);
        let path = self.files.path_of(url);

        match tokio::fs::read(&path).await {
            Ok(bytes) => return Ok(Fetched::Got(bytes.into(), content_type)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(e)),
        }

        let _slot = self
            .slots
            .acquire()
            .await
            .map_err(|e| Error::Source(e.to_string()))?;
        let mut attempts = 0;
        let res = loop {
            if let Some(pacer) = pacer {
                pacer.wait().await;
            }
            let Ok(res) = self.client.get(parsed.clone()).send().await else {
                return Ok(Fetched::NoResponse);
            };
            let throttled = matches!(res.status().as_u16(), 429 | 503);
            if !throttled || attempts > 0 {
                break res;
            }
            attempts += 1;
            let wait = retry_after(&res);
            match pacer {
                Some(pacer) => pacer.pause(wait),
                None => tokio::time::sleep(wait).await,
            }
        };
        if !res.status().is_success() {
            return Ok(Fetched::Absent);
        }
        let is_image = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("image/"));
        if !is_image {
            return Ok(Fetched::Absent);
        }
        let Ok(body) = res.bytes().await else {
            return Ok(Fetched::NoResponse);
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
        Ok(Fetched::Got(body, content_type))
    }
}

/// How a request for an image ended.
enum Fetched {
    Got(Bytes, &'static str),
    /// Not usable: not http(s), an error status, not an image.
    Absent,
    /// The network failed or timed out: no answer at all.
    NoResponse,
}

/// The longest pause a `Retry-After` can ask for.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
/// Pause when a throttled answer does not say how long.
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(5);
/// Consecutive requests without any answer after which a bulk download gives up.
pub const MAX_NETWORK_ERRORS: u32 = 20;

/// The `Retry-After` of a throttled answer (seconds), capped.
fn retry_after(res: &reqwest::Response) -> Duration {
    res.headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(DEFAULT_RETRY_AFTER, Duration::from_secs)
        .min(MAX_RETRY_AFTER)
}

/// Hands out request slots at least `interval` apart, however many tasks wait on it.
pub struct Pacer {
    interval: Duration,
    next: std::sync::Mutex<Option<Instant>>,
}

impl Pacer {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            next: std::sync::Mutex::new(None),
        }
    }

    /// Returns when this caller's slot comes; the first caller does not wait.
    pub async fn wait(&self) {
        let slot = {
            let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
            let slot = next.map_or_else(Instant::now, |n| n.max(Instant::now()));
            *next = Some(slot + self.interval);
            slot
        };
        tokio::time::sleep_until(slot).await;
    }

    /// No slot comes before `by` from now (the source asked to slow down), for every waiting task.
    pub fn pause(&self, by: Duration) {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let until = Instant::now() + by;
        *next = Some(next.map_or(until, |n| n.max(until)));
    }
}

/// One image to have in the cache: `url`, or `fallback` when `url` cannot be had.
#[derive(Clone, Debug)]
pub struct ImageTarget {
    pub url: String,
    pub fallback: Option<String>,
}

/// The outcome of [`ImageCache::download_missing`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadReport {
    pub downloaded: usize,
    pub already_cached: usize,
    /// The URLs of the targets that could not be downloaded (404, network error, not an image).
    pub missing: Vec<String>,
    /// The download stopped early: too many consecutive requests got no answer at all (the network is down).
    /// The targets not tried are neither downloaded nor in `missing`.
    pub aborted: bool,
}

impl ImageCache {
    /// Downloads into the cache the targets that are not on disk yet, 4 at a time and at most one request per
    /// `interval` overall. A file already cached (the target's or its fallback's) is never downloaded again, so
    /// a run interrupted midway resumes with what is left. `progress(done, total)` is called after each target.
    pub async fn download_missing(
        &self,
        targets: Vec<ImageTarget>,
        interval: Duration,
        progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> Result<DownloadReport> {
        let total = targets.len() as u64;
        let targets = Arc::new(targets);
        let next = Arc::new(AtomicU64::new(0));
        let done = Arc::new(AtomicU64::new(0));
        let pacer = Arc::new(Pacer::new(interval));
        let net = Arc::new(NetErrors::new(self.max_network_errors));
        let progress = Arc::new(progress);
        let mut workers = tokio::task::JoinSet::new();
        for _ in 0..MAX_CONCURRENT_DOWNLOADS {
            let (this, targets, next, done, pacer, progress, net) = (
                self.clone(),
                targets.clone(),
                next.clone(),
                done.clone(),
                pacer.clone(),
                progress.clone(),
                net.clone(),
            );
            workers.spawn(async move {
                let mut report = DownloadReport::default();
                loop {
                    if net.aborted() {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                    let Some(target) = targets.get(i) else { break };
                    match this.ensure(target, &pacer, &net).await? {
                        Ensured::Cached => report.already_cached += 1,
                        Ensured::Downloaded => report.downloaded += 1,
                        Ensured::Missing => report.missing.push(target.url.clone()),
                    }
                    progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                }
                Ok::<_, Error>(report)
            });
        }
        let mut all = DownloadReport::default();
        while let Some(joined) = workers.join_next().await {
            let part = joined.map_err(|e| Error::Source(format!("image download: {e}")))??;
            all.downloaded += part.downloaded;
            all.already_cached += part.already_cached;
            all.missing.extend(part.missing);
        }
        all.missing.sort();
        all.aborted = net.aborted();
        Ok(all)
    }

    async fn ensure(
        &self,
        target: &ImageTarget,
        pacer: &Pacer,
        net: &NetErrors,
    ) -> Result<Ensured> {
        let urls: Vec<&str> = std::iter::once(target.url.as_str())
            .chain(target.fallback.as_deref())
            .filter(|u| !u.is_empty())
            .collect();
        for url in &urls {
            if tokio::fs::try_exists(self.files.path_of(url))
                .await
                .map_err(io)?
            {
                return Ok(Ensured::Cached);
            }
        }
        for url in urls {
            match self.fetch(url, Some(pacer)).await? {
                Fetched::Got(..) => {
                    net.answered();
                    return Ok(Ensured::Downloaded);
                }
                Fetched::Absent => net.answered(),
                Fetched::NoResponse => net.failed(),
            }
            if net.aborted() {
                return Ok(Ensured::Missing);
            }
        }
        Ok(Ensured::Missing)
    }
}

enum Ensured {
    Cached,
    Downloaded,
    Missing,
}

/// The run of consecutive requests that got no answer; shared by the workers of a bulk download.
struct NetErrors {
    run: std::sync::atomic::AtomicU32,
    limit: u32,
}

impl NetErrors {
    fn new(limit: u32) -> Self {
        Self {
            run: std::sync::atomic::AtomicU32::new(0),
            limit,
        }
    }

    fn failed(&self) {
        self.run.fetch_add(1, Ordering::Relaxed);
    }

    /// Any answer, even a 404, shows the network works.
    fn answered(&self) {
        let _ = self
            .run
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < self.limit).then_some(0)
            });
    }

    fn aborted(&self) -> bool {
        self.run.load(Ordering::Relaxed) >= self.limit
    }
}
