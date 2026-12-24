//! The "Update catalog" job: Scryfall, CardTrader, matcher and import chained in one background task with phases
//! and progress. At most one job runs at a time; its status is polled through [`CatalogJob::status`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::Utc;
use serde::Serialize;
use tokio::sync::watch;

use super::import::{import, ImportReport};
use super::matcher::{match_rows, MatchResult};
use super::{cardtrader, scryfall, Sources};
use crate::{Db, Error, Result};

/// Conflict lines in the report before the rest is summarized, to keep the notification readable.
const MAX_CONFLICT_LINES: usize = 20;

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
                status: Mutex::new(JobStatus::idle()),
                running: watch::channel(false).0,
                progress_hook: Mutex::new(None),
            }),
        }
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

    let stored = serde_json::to_string(&lines).map_err(|e| Error::Source(e.to_string()))?;
    let updated_at = data.updated_at.clone();
    inner.db.with(|conn| {
        conn.execute(
            "UPDATE catalog_state SET scryfall_updated_at = ?1, last_report = ?2",
            [&updated_at, &stored],
        )?;
        Ok(())
    })?;
    inner.update(|s| s.report = lines);
    Ok(())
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
