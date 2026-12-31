//! The sync of a market as a backend job: prices phase, plan, the market's adapter, release of the window, report.
//! Cardmarket runs in a market window; CardTrader through its API (`cardtrader::agent`), without a window.
//! One job per market (the two can run together); the status is polled through [`SyncJobs::status`].

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use chrono::{SecondsFormat, Utc};
use serde::Serialize;
use tokio::sync::watch;

use super::cardmarket::adapter as cardmarket;
use super::cardtrader::adapter as cardtrader;
use super::driver::MarketDriver;
use super::lock::MarketLocks;
use super::plan::plan;
use super::price_guide::PriceGuideSource;
use super::prices::{needed_all, record};
use super::prices_phase::{read_cm_prices, read_prices, seller_name};
use super::report::apply;
use super::session::{needs_user, open_session, AgentCall, MarketSession};
use super::types::{
    ChangeResult, LookupCount, MarketCode, MarketRunOutput, Report, ReportResponse,
};
use super::{log, Level};
use crate::cardtrader::agent_of;
pub use crate::cardtrader::CtConfig;
use crate::domain::Market;
use crate::orders::ship::ShipJobs;
use crate::{Db, Error, Result};

/// Failures kept in the summary, for the UI.
const MAX_FAILURES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncState {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncPhase {
    Prices,
    Plan,
    /// The market's adapter at work.
    Apply,
    Report,
}

/// The prices phase: rows sent (read), saved, listings repriced and listings left without a price.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PricesSummary {
    pub read: i64,
    pub saved: i64,
    pub repriced: i64,
    pub unresolved: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub listing_id: i64,
    pub error: Option<String>,
}

/// `RunSummary` of `report.ts`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunSummary {
    pub run_id: String,
    pub market: MarketCode,
    pub started_at: String,
    pub finished_at: String,
    /// The run completed and its report was applied.
    pub ok: bool,
    /// What went wrong on the market, if anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The report could not be applied.
    #[serde(rename = "reportError", skip_serializing_if = "Option::is_none")]
    pub report_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    pub changes: usize,
    pub published: usize,
    pub failed: usize,
    pub stock: Option<usize>,
    pub orders: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prices: Option<PricesSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lookups: Option<LookupCount>,
    pub failures: Vec<Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<ReportResponse>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SyncStatus {
    pub market: MarketCode,
    pub state: SyncState,
    pub phase: Option<SyncPhase>,
    /// The user must act: log in or pass a check in the market's window, or fix the CardTrader token in the Settings.
    pub needs_user: bool,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub summary: Option<RunSummary>,
    pub error: Option<String>,
}

impl SyncStatus {
    fn idle(market: MarketCode) -> SyncStatus {
        SyncStatus {
            market,
            state: SyncState::Idle,
            phase: None,
            needs_user: false,
            started_at: None,
            finished_at: None,
            summary: None,
            error: None,
        }
    }
}

/// Returned by [`SyncJobs::start`] when the market has a sync or a ship job running.
pub use super::lock::Busy;

struct MarketJob {
    status: Mutex<SyncStatus>,
    running: watch::Sender<bool>,
}

impl MarketJob {
    fn new(market: MarketCode) -> MarketJob {
        MarketJob {
            status: Mutex::new(SyncStatus::idle(market)),
            running: watch::channel(false).0,
        }
    }

    fn lock(&self) -> MutexGuard<'_, SyncStatus> {
        self.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn update(&self, f: impl FnOnce(&mut SyncStatus)) {
        f(&mut self.lock());
    }

    fn set_phase(&self, phase: SyncPhase) {
        self.update(|s| s.phase = Some(phase));
    }
}

struct Inner {
    db: Db,
    driver: Arc<dyn MarketDriver + Send + Sync>,
    cm: Arc<MarketJob>,
    ct: Arc<MarketJob>,
    locks: MarketLocks,
    ship: ShipJobs,
    /// Where Cardmarket's prices come from; none: the Cardmarket prices phase is skipped.
    price_guide: OnceLock<Arc<dyn PriceGuideSource>>,
    /// CardTrader's API and token, shared with the ship job; none: CardTrader runs fail for the missing token.
    ct_config: Arc<OnceLock<CtConfig>>,
}

impl Inner {
    fn job(&self, market: MarketCode) -> &Arc<MarketJob> {
        match market {
            MarketCode::Cm => &self.cm,
            MarketCode::Ct => &self.ct,
        }
    }
}

/// The sync jobs of the two markets.
#[derive(Clone)]
pub struct SyncJobs {
    inner: Arc<Inner>,
}

impl SyncJobs {
    pub fn new(db: Db, driver: Arc<dyn MarketDriver + Send + Sync>) -> SyncJobs {
        let locks = MarketLocks::default();
        let ct_config = Arc::new(OnceLock::new());
        SyncJobs {
            inner: Arc::new(Inner {
                ship: ShipJobs::new(db.clone(), driver.clone(), locks.clone(), ct_config.clone()),
                ct_config,
                locks,
                db,
                driver,
                cm: Arc::new(MarketJob::new(MarketCode::Cm)),
                ct: Arc::new(MarketJob::new(MarketCode::Ct)),
                price_guide: OnceLock::new(),
            }),
        }
    }

    /// The source of Cardmarket's price guide, for the Cardmarket prices phase (set once, before the first sync).
    pub fn with_price_guide(self, source: Arc<dyn PriceGuideSource>) -> SyncJobs {
        let _ = self.inner.price_guide.set(source);
        self
    }

    /// CardTrader's API and where its token lives, for the CardTrader sync and ship (set once, before the first run).
    pub fn with_cardtrader(self, config: CtConfig) -> SyncJobs {
        let _ = self.inner.ct_config.set(config);
        self
    }

    /// The ship job, which shares the markets' locks with the syncs.
    pub fn ship(&self) -> &ShipJobs {
        &self.inner.ship
    }

    pub fn status(&self, market: MarketCode) -> SyncStatus {
        self.inner.job(market).lock().clone()
    }

    /// Resolves with the status once the market's sync is not running (immediately when it is not).
    pub async fn wait(&self, market: MarketCode) -> SyncStatus {
        let mut rx = self.inner.job(market).running.subscribe();
        let _ = rx.wait_for(|running| !*running).await;
        self.status(market)
    }

    /// Starts the market's sync in a tokio task; must be called inside a tokio runtime.
    pub fn start(&self, market: MarketCode) -> std::result::Result<(), Busy> {
        let job = self.inner.job(market).clone();
        // the market's lock decides: a sync or a ship job of the market holds it
        let guard = self.inner.locks.acquire(&[market])?;
        {
            let mut status = job.lock();
            *status = SyncStatus {
                state: SyncState::Running,
                phase: Some(SyncPhase::Prices),
                started_at: Some(Utc::now().to_rfc3339()),
                ..SyncStatus::idle(market)
            };
            job.running.send_replace(true);
        }
        let inner = self.inner.clone();
        tokio::spawn(async move {
            // Run in its own task so a panic becomes a failed job instead of a job stuck at `running`.
            let worker = tokio::spawn({
                let inner = inner.clone();
                let job = job.clone();
                async move { run(&inner, &job, market).await }
            });
            let outcome = worker.await;
            job.update(|s| {
                s.finished_at = Some(Utc::now().to_rfc3339());
                s.phase = None;
                match outcome {
                    Ok(summary) => {
                        s.state = if summary.ok {
                            SyncState::Done
                        } else {
                            SyncState::Failed
                        };
                        s.error = summary.error.clone().or(summary.report_error.clone());
                        s.needs_user = s.error.as_deref().is_some_and(needs_user);
                        s.summary = Some(summary);
                    }
                    Err(_) => {
                        s.state = SyncState::Failed;
                        s.error = Some("internal error: job panicked".into());
                    }
                }
            });
            // free the market before waking the waiters, so a woken waiter can start again
            drop(guard);
            job.running.send_replace(false);
        });
        Ok(())
    }
}

/// The rows of a blocking database call, without holding the connection across an await.
async fn on_db<T: Send + 'static>(
    db: &Db,
    f: impl FnOnce(&mut rusqlite::Connection) -> Result<T> + Send + 'static,
) -> Result<T> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || db.with(f))
        .await
        .map_err(|e| Error::Source(format!("database task: {e}")))?
}

fn error_text(e: &Error) -> String {
    let text = e.to_string();
    if text.is_empty() {
        "Unknown error".into()
    } else {
        text
    }
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn new_run_id() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// `addLookups` of `lookups.ts`.
pub fn add_lookups(a: Option<LookupCount>, b: Option<LookupCount>) -> Option<LookupCount> {
    match (a, b) {
        (None, b) => b,
        (a, None) => a,
        (Some(a), Some(b)) => Some(LookupCount {
            known: a.known + b.known,
            found: a.found + b.found,
            missing: a.missing + b.missing,
        }),
    }
}

#[derive(Default)]
struct PricesPhase {
    prices: Option<PricesSummary>,
    lookups: Option<LookupCount>,
}

/// The prices phase (before the plan): the listings the backend asks about are read on the market and recorded. When
/// the reads stopped early (Cloudflare's check, not logged in, every first read failing), the prices already read are
/// recorded (if any) and the stop error is returned, so the run stops with it.
async fn prices_phase(
    inner: &Inner,
    market: MarketCode,
    agent: &mut dyn AgentCall,
) -> Result<PricesPhase> {
    let db = &inner.db;
    let m: Market = market.into();
    let read = match market {
        MarketCode::Ct => {
            let asked = on_db(db, move |c| needed_all(c, m)).await?;
            if asked.items.is_empty() {
                return Ok(PricesPhase::default());
            }
            let seller = seller_name(market, agent).await?;
            read_prices(market, agent, &asked, Some(&seller)).await?
        }
        MarketCode::Cm => {
            let Some(source) = inner.price_guide.get() else {
                return Ok(PricesPhase::default());
            };
            let asked = on_db(db, move |c| needed_all(c, m)).await?;
            if asked.items.is_empty() {
                return Ok(PricesPhase::default());
            }
            let guide = match source.load().await {
                Ok(guide) => guide,
                Err(e) => {
                    // the prices stay as they were; orders and listings still sync
                    let message =
                        format!("Cardmarket: price guide not available ({e}), prices not updated");
                    on_db(db, move |c| log(c, Level::Warn, &message)).await?;
                    return Ok(PricesPhase::default());
                }
            };
            read_cm_prices(agent, &asked, &guide).await?
        }
    };
    let (rows, unresolved) = (read.rows, read.unresolved);
    if let Some(stop) = read.stop {
        // the stop error is the one the user acts on (log in, confirm you're human): a failed record never replaces it
        if !rows.is_empty() || !unresolved.is_empty() {
            let _ = on_db(db, move |c| record(c, m, &rows, &unresolved)).await;
        }
        return Err(stop);
    }
    let n_rows = rows.len() as i64;
    let n_unresolved = unresolved.len() as i64;
    let result = on_db(db, move |c| record(c, m, &rows, &unresolved)).await?;
    Ok(PricesPhase {
        prices: Some(PricesSummary {
            read: n_rows,
            saved: result.saved,
            repriced: result.repriced,
            unresolved: n_unresolved,
        }),
        lookups: Some(read.lookups),
    })
}

/// The market's steps once its agent is ready (a Cardmarket window, CardTrader's API); what the adapter did before a
/// failure stays in `output`.
async fn work(
    inner: &Inner,
    job: &MarketJob,
    agent: &mut dyn AgentCall,
    market: MarketCode,
    output: &mut MarketRunOutput,
    phase: &mut PricesPhase,
) -> Result<()> {
    let m: Market = market.into();
    *phase = prices_phase(inner, market, agent).await?;
    job.set_phase(SyncPhase::Plan);
    let the_plan = on_db(&inner.db, move |c| plan(c, m)).await?;
    job.set_phase(SyncPhase::Apply);
    match market {
        MarketCode::Ct => cardtrader::run(agent, &the_plan, output).await,
        MarketCode::Cm => cardmarket::run(agent, &the_plan, output).await,
    }
}

async fn run(inner: &Inner, job: &MarketJob, market: MarketCode) -> RunSummary {
    let run_id = new_run_id();
    let started_at = now();
    let mut output = MarketRunOutput::default();
    let mut phase = PricesPhase::default();
    let mut session: Option<MarketSession> = None;
    let outcome: Result<()> = async {
        match market {
            // CardTrader through its API: no window
            MarketCode::Ct => {
                let mut agent = agent_of(inner.ct_config.get())?;
                work(inner, job, &mut agent, market, &mut output, &mut phase).await
            }
            MarketCode::Cm => {
                let opened = open_session(inner.driver.clone(), market).await?;
                let session = session.insert(opened);
                let mut agent = session.with_recovery().await?;
                work(inner, job, &mut agent, market, &mut output, &mut phase).await
            }
        }
    }
    .await;
    let error = outcome.err().map(|e| error_text(&e));
    if let Some(s) = &session {
        s.release(error.as_deref()).await;
    }

    job.set_phase(SyncPhase::Report);
    let report = Report {
        run_id,
        market,
        started_at,
        finished_at: now(),
        results: output.results.clone(),
        stock: output.stock.clone(),
        orders: output.orders.clone(),
        fees: output.fees.clone(),
        error: error.clone(),
        handle: output.handle.clone(),
    };
    let to_apply = report.clone();
    let applied = on_db(&inner.db, move |c| apply(c, &to_apply)).await;
    let (response, report_error) = match applied {
        Ok(r) => (Some(r), None),
        Err(e) => (None, Some(error_text(&e))),
    };
    let mut summary = summarize(&report, response, report_error);
    summary.prices = phase.prices;
    summary.lookups = add_lookups(phase.lookups, output.lookups);
    summary
}

fn summarize(
    report: &Report,
    response: Option<ReportResponse>,
    report_error: Option<String>,
) -> RunSummary {
    let failed: Vec<&ChangeResult> = report.results.iter().filter(|r| !r.ok).collect();
    RunSummary {
        run_id: report.run_id.clone(),
        market: report.market,
        started_at: report.started_at.clone(),
        finished_at: report.finished_at.clone(),
        ok: report.error.is_none() && report_error.is_none(),
        error: report.error.clone(),
        report_error,
        handle: report.handle.clone().filter(|h| !h.is_empty()),
        changes: report.results.len(),
        published: report.results.len() - failed.len(),
        failed: failed.len(),
        stock: report.stock.as_ref().map(Vec::len),
        orders: report.orders.as_ref().map(Vec::len),
        prices: None,
        lookups: None,
        failures: failed
            .iter()
            .take(MAX_FAILURES)
            .map(|r| Failure {
                listing_id: r.listing_id,
                error: r.error.clone(),
            })
            .collect(),
        response,
    }
}
