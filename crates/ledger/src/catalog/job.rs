//! The "Update catalog" job: Scryfall, CardTrader, matcher and import chained in one background task with phases
//! and progress. At most one job runs at a time; its status is polled through [`CatalogJob::status`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::Utc;
use serde::Serialize;
use tokio::sync::watch;

use super::import::{import, ImportReport};
use super::matcher::{match_rows, MatchResult};
use super::{cardtrader, scryfall, Sources};
use crate::images::{ImageCache, ImageCacheDir, ImageTarget, BULK_INTERVAL, MAX_NETWORK_ERRORS};
use crate::vision::build::{build_from_rows, read_rows, BuildReport, Problem, STORE_BATCH};
use crate::vision::index::encode;
use crate::vision::store::{index_path, vision_dir};
use crate::{Db, Error, Result};

/// Conflict lines in the report before the rest is summarized, to keep the notification readable.
const MAX_CONFLICT_LINES: usize = 20;

/// Examples of the cards behind a summarized warning.
const MAX_EXAMPLES: usize = 5;

/// Where the images and the scan index of the update live: under `data_dir` (`images/`, `vision/`).
#[derive(Clone, Debug)]
pub struct VisionConfig {
    pub data_dir: PathBuf,
    /// Minimum time between two image requests; [`BULK_INTERVAL`] outside tests.
    pub request_interval: Duration,
    /// Consecutive image requests without any answer after which the images phase gives up.
    pub max_network_errors: u32,
}

impl VisionConfig {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            request_interval: BULK_INTERVAL,
            max_network_errors: MAX_NETWORK_ERRORS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Sets,
    Download,
    Cardtrader,
    Import,
    Images,
    Index,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobStatus {
    pub state: JobState,
    pub phase: Option<Phase>,
    pub done: u64,
    pub total: Option<u64>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub report: Vec<String>,
    pub error: Option<String>,
}

impl JobStatus {
    fn idle() -> JobStatus {
        JobStatus {
            state: JobState::Idle,
            phase: None,
            done: 0,
            total: None,
            started_at: None,
            finished_at: None,
            report: Vec::new(),
            error: None,
        }
    }
}

/// Returned by [`CatalogJob::start`] when a job is already running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a catalog update is already running")
    }
}

impl std::error::Error for Busy {}

#[derive(Clone)]
pub struct CatalogJob {
    inner: Arc<Inner>,
}

struct Inner {
    db: Db,
    client: reqwest::Client,
    sources: Sources,
    cache_dir: PathBuf,
    vision: Option<VisionConfig>,
    status: Mutex<JobStatus>,
    running: watch::Sender<bool>,
    progress_hook: Mutex<Option<ProgressHook>>,
}

type ProgressHook = Arc<dyn Fn() + Send + Sync>;

impl Inner {
    fn lock(&self) -> MutexGuard<'_, JobStatus> {
        self.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn update(&self, f: impl FnOnce(&mut JobStatus)) {
        f(&mut self.lock());
    }

    fn set_phase(&self, phase: Phase) {
        self.update(|s| {
            s.phase = Some(phase);
            s.done = 0;
            s.total = None;
        });
    }
}

impl CatalogJob {
    pub fn new(
        db: Db,
        client: reqwest::Client,
        sources: Sources,
        cache_dir: PathBuf,
    ) -> CatalogJob {
        CatalogJob {
            inner: Arc::new(Inner {
                db,
                client,
                sources,
                cache_dir,
                vision: None,
                status: Mutex::new(JobStatus::idle()),
                running: watch::channel(false).0,
                progress_hook: Mutex::new(None),
            }),
        }
    }

    /// Makes the job download the card images and build the scan index after the import.
    pub fn with_vision(mut self, vision: VisionConfig) -> CatalogJob {
        Arc::get_mut(&mut self.inner)
            .expect("configured before the job is shared")
            .vision = Some(vision);
        self
    }

    /// Test hook: called on every download progress tick (used to inject a panic).
    #[doc(hidden)]
    pub fn set_progress_hook(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self
            .inner
            .progress_hook
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(hook));
    }

    pub fn status(&self) -> JobStatus {
        self.inner.lock().clone()
    }

    /// Resolves with the status once no job is running (immediately when none is).
    pub async fn wait(&self) -> JobStatus {
        let mut rx = self.inner.running.subscribe();
        let _ = rx.wait_for(|running| !*running).await;
        self.status()
    }

    /// Starts the job in a tokio task; must be called inside a tokio runtime.
    pub fn start(&self) -> std::result::Result<(), Busy> {
        {
            let mut status = self.inner.lock();
            if status.state == JobState::Running {
                return Err(Busy);
            }
            *status = JobStatus {
                state: JobState::Running,
                phase: Some(Phase::Sets),
                started_at: Some(Utc::now().to_rfc3339()),
                ..JobStatus::idle()
            };
            self.inner.running.send_replace(true);
        }
        let inner = self.inner.clone();
        tokio::spawn(async move {
            // Run in its own task so a panic becomes a failed job instead of a job stuck at `running`.
            let worker = tokio::spawn({
                let inner = inner.clone();
                async move { run(&inner).await }
            });
            let outcome = match worker.await {
                Ok(outcome) => outcome,
                Err(_) => Err(Error::Source("internal error: job panicked".into())),
            };
            inner.update(|s| {
                s.finished_at = Some(Utc::now().to_rfc3339());
                s.phase = None;
                match &outcome {
                    Ok(()) => s.state = JobState::Done,
                    Err(e) => {
                        s.state = JobState::Failed;
                        s.error = Some(e.to_string());
                    }
                }
            });
            inner.running.send_replace(false);
        });
        Ok(())
    }
}

async fn run(inner: &Arc<Inner>) -> Result<()> {
    // Sets and download: Scryfall.
    inner.set_phase(Phase::Sets);
    let downloaded = Arc::new(Mutex::new(false));
    let progress = {
        let inner = inner.clone();
        let downloaded = downloaded.clone();
        move |done: u64, total: Option<u64>| {
            *downloaded.lock().unwrap_or_else(|e| e.into_inner()) = true;
            let hook = inner
                .progress_hook
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(hook) = hook {
                hook();
            }
            inner.update(|s| {
                s.phase = Some(Phase::Download);
                s.done = done;
                s.total = total;
            });
        }
    };
    let data = scryfall::fetch(&inner.client, &inner.sources, &inner.cache_dir, &progress).await?;
    let bytes = inner.lock().done;
    let downloaded = *downloaded.lock().unwrap_or_else(|e| e.into_inner());
    let mut lines = vec![format!("Sets: {}", data.sets.len())];
    lines.push(if downloaded {
        format!(
            "Cards: {} (downloaded {} MB)",
            data.rows.len(),
            bytes / 1_000_000
        )
    } else {
        format!(
            "Cards: {} (unchanged since {})",
            data.rows.len(),
            data.updated_at
        )
    });
    inner.update(|s| s.report = lines.clone());

    // CardTrader: never fatal. Without blueprints the matcher links nothing and the import leaves the existing
    // CardTrader ids alone.
    inner.set_phase(Phase::Cardtrader);
    let mut warnings = Vec::new();
    let matched = match cardtrader::fetch(&inner.client, &inner.sources, &inner.cache_dir).await {
        Ok(blueprints) => {
            let sets = data.sets.clone();
            let rows = data.rows.clone();
            let matched =
                tokio::task::spawn_blocking(move || match_rows(&rows, &sets, &blueprints))
                    .await
                    .map_err(|e| Error::Source(format!("matcher: {e}")))?;
            Some(matched)
        }
        Err(e) => {
            warnings.push(format!("WARNING: CardTrader skipped: {e}"));
            None
        }
    };
    let linked = matched.as_ref().map(|m| m.links.len());
    let matched: MatchResult = matched.unwrap_or_default();

    // Import.
    inner.set_phase(Phase::Import);
    let report = {
        let db = inner.db.clone();
        let sets = data.sets.clone();
        let rows = data.rows.clone();
        let today = chrono::Local::now().date_naive();
        tokio::task::spawn_blocking(move || import(&db, &sets, &rows, &matched, today))
            .await
            .map_err(|e| Error::Source(format!("import: {e}")))??
    };

    lines.push(match linked {
        Some(n) => format!(
            "CardTrader: {n} linked, {} conflicts",
            report.conflicts.len()
        ),
        None => "CardTrader: skipped".to_owned(),
    });
    lines.push(import_line(&report));
    lines.extend(warnings);
    lines.extend(report_warnings(&report));

    store_report(inner, &lines, Some(&data.updated_at))?;
    inner.update(|s| s.report = lines.clone());

    // The catalog is usable from here; images and index only add recognition.
    if let Some(vision) = &inner.vision {
        lines.extend(images_and_index(inner, vision).await?);
        store_report(inner, &lines, None)?;
        inner.update(|s| s.report = lines);
    }
    Ok(())
}

/// The error of a phase that follows the import: says that the catalog itself is already imported.
fn after_import(what: &str, e: Error) -> Error {
    Error::Source(format!("Catalog imported; {what} failed: {e}"))
}

fn store_report(inner: &Inner, lines: &[String], updated_at: Option<&str>) -> Result<()> {
    let stored = serde_json::to_string(lines).map_err(|e| Error::Source(e.to_string()))?;
    inner.db.with(|conn| {
        match updated_at {
            Some(at) => conn.execute(
                "UPDATE catalog_state SET scryfall_updated_at = ?1, last_report = ?2",
                [at, &stored],
            )?,
            None => conn.execute("UPDATE catalog_state SET last_report = ?1", [&stored])?,
        };
        Ok(())
    })
}

/// The `images` and `index` phases; returns their report lines.
async fn images_and_index(inner: &Arc<Inner>, vision: &VisionConfig) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    let images_dir = vision.data_dir.join("images");
    let cache = ImageCache::new(images_dir.clone(), inner.client.clone())
        .with_max_network_errors(vision.max_network_errors);

    inner.set_phase(Phase::Images);
    let rows = inner
        .db
        .with(|conn| read_rows(conn))
        .map_err(|e| after_import("card images", e))?;
    let mut seen = std::collections::HashSet::new();
    let targets: Vec<ImageTarget> = rows
        .iter()
        .filter(|r| !r.normal.is_empty() || !r.large.is_empty())
        .map(|r| {
            // `normal` is what is hashed; `large` only when normal is not available.
            if r.normal.is_empty() {
                ImageTarget {
                    url: r.large.clone(),
                    fallback: None,
                }
            } else {
                ImageTarget {
                    url: r.normal.clone(),
                    fallback: (!r.large.is_empty()).then(|| r.large.clone()),
                }
            }
        })
        .filter(|t| seen.insert(t.url.clone()))
        .collect();
    let report = {
        let progress_inner = inner.clone();
        cache
            .download_missing(targets, vision.request_interval, move |done, total| {
                progress_inner.update(|s| {
                    s.done = done;
                    s.total = Some(total);
                });
            })
            .await
            .map_err(|e| after_import("card images", e))?
    };
    lines.push(format!(
        "Images: {} downloaded, {} already cached, {} missing",
        report.downloaded,
        report.already_cached,
        report.missing.len()
    ));
    if report.aborted {
        lines.push(
            "WARNING: the image download stopped because the network did not answer; run the update again to resume"
                .to_owned(),
        );
    }
    if !report.missing.is_empty() {
        lines.push(format!(
            "WARNING: {} card images could not be downloaded (e.g. {})",
            report.missing.len(),
            report.missing[..report.missing.len().min(MAX_EXAMPLES)].join(", ")
        ));
    }

    inner.set_phase(Phase::Index);
    let index_report = {
        let inner = inner.clone();
        let data_dir = vision.data_dir.clone();
        tokio::task::spawn_blocking(move || {
            build_and_write(&inner, rows, &ImageCacheDir::new(images_dir), &data_dir)
        })
        .await
        .map_err(|e| Error::Source(format!("index: {e}")))
        .and_then(|built| built)
        .map_err(|e| after_import("scan index", e))?
    };
    lines.push(format!(
        "Index: {} entries, {} with hash, {} without hash",
        index_report.entries,
        index_report.with_hash,
        index_report.without_hash()
    ));
    for (problem, what) in [
        (Problem::NotDownloaded, "have no downloaded image"),
        (Problem::Corrupt, "have an image that cannot be read"),
        (Problem::NoUrl, "have no image URL"),
    ] {
        let n = index_report.count(problem);
        if n > 0 {
            lines.push(format!(
                "WARNING: {n} cards {what} and cannot be recognized (e.g. {})",
                index_report.examples(problem, MAX_EXAMPLES).join(", ")
            ));
        }
    }
    Ok(lines)
}

/// Hashes the rows and writes `vision/mtg.bin` atomically (a temporary file renamed over it).
fn build_and_write(
    inner: &Inner,
    rows: Vec<crate::vision::build::Row>,
    images: &ImageCacheDir,
    data_dir: &Path,
) -> Result<BuildReport> {
    let (index, report) = build_from_rows(
        rows,
        images,
        &vision_dir(data_dir),
        STORE_BATCH,
        |done, total| {
            inner.update(|s| {
                s.done = done;
                s.total = Some(total);
            })
        },
    )?;
    let bytes = encode(&index.header, &index.entries())?;
    let path = index_path(data_dir);
    let io = |e: std::io::Error| Error::Source(format!("scan index: {e}"));
    std::fs::create_dir_all(path.parent().expect("a file path")).map_err(io)?;
    let part = path.with_extension("bin.part");
    std::fs::write(&part, &bytes).map_err(io)?;
    std::fs::rename(&part, &path).map_err(io)?;
    Ok(report)
}

fn import_line(r: &ImportReport) -> String {
    format!(
        "Import: {} printings, {} removed, {} kept out of the catalog",
        r.printings, r.pruned, r.retired
    )
}

fn report_warnings(r: &ImportReport) -> Vec<String> {
    let mut out: Vec<String> = r.warnings.iter().map(|w| format!("WARNING: {w}")).collect();
    out.extend(
        r.conflicts
            .iter()
            .take(MAX_CONFLICT_LINES)
            .map(|c| format!("WARNING: {c}")),
    );
    if r.conflicts.len() > MAX_CONFLICT_LINES {
        out.push(format!(
            "WARNING: ... and {} more conflicts",
            r.conflicts.len() - MAX_CONFLICT_LINES
        ));
    }
    out
}
