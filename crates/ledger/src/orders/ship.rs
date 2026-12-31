//! Marking orders shipped on their markets from the app: one session per market (a Cardmarket window, CardTrader's
//! API), the market's own page or API call for each order, then the order is marked shipped here (`runShip` of the
//! extension, `extension.mark_shipped` of CardLedger).
//!
//! The job takes the markets' locks it needs together with the syncs (`sync::lock`): while a market's sync runs the
//! ship is refused as busy, and the other way round.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::atomically;
use crate::cardtrader::{agent_of, CtConfig};
use crate::collection::timestamp;
use crate::domain::{Market, OrderState};
use crate::sync::driver::MarketDriver;
use crate::sync::lock::{Busy, MarketGuard, MarketLocks};
use crate::sync::session::{needs_user, open_session, AgentCall, MarketSession};
use crate::sync::types::MarketCode;
use crate::sync::{cardmarket, cardtrader, log, Level};
use crate::{Db, Error, Result};

/// Longest tracking code stored on an order.
const TRACKING_MAX: usize = 120;

/// Records that the order `market_order_id` of `market` was marked shipped on its market: its tracking code (when
/// given) and, if it was still to ship (`paid`, `hub_pending`), the state `sent` with `sent_at`; then the shipment.
/// A shipped order only takes a tracking code that changed (the shipment follows it). The order's id, None when
/// there is no such order.
pub fn mark_shipped(
    conn: &Connection,
    market: Market,
    market_order_id: &str,
    tracking_code: &str,
) -> Result<Option<i64>> {
    atomically(conn, || {
        let row: Option<(i64, String, String, String)> = conn
            .query_row(
                "SELECT id, code, state, tracking_code FROM \"order\" WHERE market = ?1 AND market_order_id = ?2",
                params![market.code(), market_order_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((id, code, state, current)) = row else {
            return Ok(None);
        };
        let tracking: String = tracking_code.trim().chars().take(TRACKING_MAX).collect();
        let to_ship = OrderState::from_code(&state).is_some_and(OrderState::is_open);
        let tracking_changed = !tracking.is_empty() && tracking != current;
        if to_ship || tracking_changed {
            let now = timestamp();
            if tracking_changed {
                conn.execute(
                    "UPDATE \"order\" SET tracking_code = ?2 WHERE id = ?1",
                    params![id, tracking],
                )?;
                conn.execute(
                    "UPDATE shipment SET tracking_code = ?2 WHERE order_id = ?1",
                    params![id, tracking],
                )?;
            }
            if to_ship {
                conn.execute(
                    "UPDATE \"order\" SET state = 'sent', sent_at = ?2 WHERE id = ?1",
                    params![id, now],
                )?;
            }
            conn.execute(
                "UPDATE \"order\" SET updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            log(
                conn,
                Level::Ok,
                &format!("{}: order #{code} shipped", market.label()),
            )?;
        }
        super::shipments::record_shipment(conn, id)?;
        Ok(Some(id))
    })
}

/// One order of the request.
#[derive(Debug, Clone, Deserialize)]
pub struct ShipRequest {
    pub id: i64,
    #[serde(default)]
    pub tracking_code: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ShipState {
    Idle,
    Running,
    Done,
    /// The job itself broke (a panic); the orders' own failures are in their results.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShipResult {
    pub id: i64,
    pub market: Option<MarketCode>,
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShipStatus {
    pub state: ShipState,
    pub done: usize,
    pub total: usize,
    pub results: Vec<ShipResult>,
    /// The user must act: log in or pass a check in a market's window, or fix the CardTrader token in the Settings.
    pub needs_user: bool,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub error: Option<String>,
}

impl ShipStatus {
    fn idle() -> ShipStatus {
        ShipStatus {
            state: ShipState::Idle,
            done: 0,
            total: 0,
            results: Vec::new(),
            needs_user: false,
            started_at: None,
            finished_at: None,
            error: None,
        }
    }
}

#[derive(Debug)]
pub enum ShipStartError {
    /// A market of the orders has a sync running (nothing was started, nothing is held).
    Busy,
    /// Another ship job is running (there is one at a time).
    Running,
    Db(Error),
}

impl From<Busy> for ShipStartError {
    fn from(_: Busy) -> Self {
        ShipStartError::Busy
    }
}

enum Action {
    /// Still to ship: the market's page, then here.
    Ship,
    /// Shipped already: only a changed tracking code, here.
    TrackingOnly,
    Fail(String),
}

struct Target {
    id: i64,
    market: Option<Market>,
    market_order_id: String,
    tracking_code: String,
    action: Action,
}

fn targets(conn: &Connection, requests: &[ShipRequest]) -> Result<Vec<Target>> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for r in requests {
        if seen.contains(&r.id) {
            continue;
        }
        seen.push(r.id);
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT market, market_order_id, state FROM \"order\" WHERE id = ?1",
                [r.id],
                |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)),
            )
            .optional()?;
        let tracking_code = r.tracking_code.trim().to_owned();
        out.push(match row {
            None => Target {
                id: r.id,
                market: None,
                market_order_id: String::new(),
                tracking_code,
                action: Action::Fail("Order not found.".into()),
            },
            Some((market, market_order_id, state)) => {
                let market = Market::from_code(&market);
                let state = OrderState::from_code(&state);
                let action = match state {
                    _ if market.is_none() => Action::Fail("Unknown market.".into()),
                    Some(s) if s.is_open() => Action::Ship,
                    Some(s) if s.is_shipped() => Action::TrackingOnly,
                    Some(s) => Action::Fail(format!(
                        "This order cannot be shipped (it is {}).",
                        s.label()
                    )),
                    None => Action::Fail("This order cannot be shipped.".into()),
                };
                Target {
                    id: r.id,
                    market,
                    market_order_id,
                    tracking_code,
                    action,
                }
            }
        });
    }
    Ok(out)
}

struct Inner {
    db: Db,
    driver: Arc<dyn MarketDriver + Send + Sync>,
    locks: MarketLocks,
    /// CardTrader's API and token, shared with the syncs.
    ct_config: Arc<OnceLock<CtConfig>>,
    status: Mutex<ShipStatus>,
    running: watch::Sender<bool>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, ShipStatus> {
        self.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, target: &Target, outcome: std::result::Result<(), String>) {
        let mut s = self.lock();
        s.results.push(ShipResult {
            id: target.id,
            market: target.market.map(MarketCode::from),
            ok: outcome.is_ok(),
            error: outcome.err(),
        });
        s.done = s.results.len();
    }

    async fn on_db<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || db.with(f))
            .await
            .map_err(|e| Error::Source(format!("database task: {e}")))?
    }

    /// The order is shipped here: its row, shipment and log line.
    async fn record(&self, t: &Target) -> std::result::Result<(), String> {
        let (market, moid, tracking) = (
            t.market.expect("a target with an action has a market"),
            t.market_order_id.clone(),
            t.tracking_code.clone(),
        );
        match self
            .on_db(move |c| mark_shipped(c, market, &moid, &tracking))
            .await
        {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err("Order not found.".into()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// The orders of one market through one agent (a Cardmarket window, CardTrader's API); a failing order leaves the
    /// others going, except an error that needs the user (not logged in, Cloudflare's check, the CardTrader token):
    /// the rest of the market's orders fail with its message and a window stays in front.
    async fn ship_market(&self, market: MarketCode, orders: &[&Target]) {
        let fail_all = |message: &str| {
            for t in orders {
                self.push(t, Err(message.to_owned()));
            }
            if needs_user(message) {
                self.lock().needs_user = true;
            }
        };
        let mut session: Option<MarketSession> = None;
        let mut agent: Box<dyn AgentCall> = match market {
            // CardTrader through its API: no window
            MarketCode::Ct => match agent_of(self.ct_config.get()) {
                Ok(a) => Box::new(a),
                Err(e) => return fail_all(&e.to_string()),
            },
            MarketCode::Cm => {
                let opened = match open_session(self.driver.clone(), market).await {
                    Ok(s) => s,
                    Err(e) => return fail_all(&e.to_string()),
                };
                match opened.with_recovery().await {
                    Ok(a) => {
                        session = Some(opened);
                        Box::new(a)
                    }
                    Err(e) => {
                        let message = e.to_string();
                        fail_all(&message);
                        opened.release(Some(&message)).await;
                        return;
                    }
                }
            }
        };
        let mut stop: Option<String> = None;
        for t in orders {
            if let Some(message) = &stop {
                self.push(t, Err(message.clone()));
                continue;
            }
            // the state may have changed since the request was read (a sync of another window, an earlier job):
            // an order shipped meanwhile is not shipped on the market again, only its tracking is kept
            let id = t.id;
            let current = self
                .on_db(move |c| {
                    let state: Option<String> = c
                        .query_row("SELECT state FROM \"order\" WHERE id = ?1", [id], |r| {
                            r.get(0)
                        })
                        .optional()?;
                    Ok(state)
                })
                .await;
            match current {
                Ok(state) => match state.as_deref().and_then(OrderState::from_code) {
                    Some(s) if s.is_open() => {}
                    Some(s) if s.is_shipped() => {
                        let outcome = self.record(t).await;
                        self.push(t, outcome);
                        continue;
                    }
                    Some(s) => {
                        let message =
                            format!("This order cannot be shipped (it is {}).", s.label());
                        self.push(t, Err(message));
                        continue;
                    }
                    None => {
                        self.push(t, Err("This order cannot be shipped.".into()));
                        continue;
                    }
                },
                Err(e) => {
                    self.push(t, Err(e.to_string()));
                    continue;
                }
            }
            let on_market = match market {
                MarketCode::Ct => {
                    cardtrader::ship(agent.as_mut(), &t.market_order_id, &t.tracking_code).await
                }
                MarketCode::Cm => {
                    cardmarket::ship(agent.as_mut(), &t.market_order_id, &t.tracking_code).await
                }
            };
            match on_market {
                Ok(()) => {
                    let recorded = self.record(t).await.map_err(|e| {
                        format!("Marked shipped on the market, but not saved here: {e}")
                    });
                    self.push(t, recorded);
                }
                Err(e) => {
                    let message = e.to_string();
                    let message = if message.is_empty() {
                        "Unknown error".to_owned()
                    } else {
                        message
                    };
                    if needs_user(&message) {
                        self.lock().needs_user = true;
                        stop = Some(message.clone());
                    }
                    self.push(t, Err(message));
                }
            }
        }
        if let Some(session) = session {
            session.release(stop.as_deref()).await;
        }
    }

    async fn run(&self, targets: &[Target]) {
        for t in targets {
            match &t.action {
                Action::Fail(message) => self.push(t, Err(message.clone())),
                Action::TrackingOnly => {
                    let outcome = self.record(t).await;
                    self.push(t, outcome);
                }
                Action::Ship => {}
            }
        }
        for market in [MarketCode::Cm, MarketCode::Ct] {
            let orders: Vec<&Target> = targets
                .iter()
                .filter(|t| {
                    matches!(t.action, Action::Ship)
                        && t.market.map(MarketCode::from) == Some(market)
                })
                .collect();
            if !orders.is_empty() {
                self.ship_market(market, &orders).await;
            }
        }
    }
}

/// The ship job: one at a time, over the markets' locks shared with the syncs.
#[derive(Clone)]
pub struct ShipJobs {
    inner: Arc<Inner>,
}

impl ShipJobs {
    pub fn new(
        db: Db,
        driver: Arc<dyn MarketDriver + Send + Sync>,
        locks: MarketLocks,
        ct_config: Arc<OnceLock<CtConfig>>,
    ) -> ShipJobs {
        ShipJobs {
            inner: Arc::new(Inner {
                db,
                driver,
                locks,
                ct_config,
                status: Mutex::new(ShipStatus::idle()),
                running: watch::channel(false).0,
            }),
        }
    }

    pub fn status(&self) -> ShipStatus {
        self.inner.lock().clone()
    }

    /// Resolves with the status once no ship job is running.
    pub async fn wait(&self) -> ShipStatus {
        let mut rx = self.inner.running.subscribe();
        let _ = rx.wait_for(|running| !*running).await;
        self.status()
    }

    /// Starts shipping `requests` in a tokio task (inside a tokio runtime). Busy, holding nothing, when a ship is
    /// running or a market of an order still to ship has a sync or ship running.
    pub fn start(&self, requests: Vec<ShipRequest>) -> std::result::Result<(), ShipStartError> {
        let inner = self.inner.clone();
        let targets = inner
            .db
            .with(|c| targets(c, &requests))
            .map_err(ShipStartError::Db)?;
        let mut markets: Vec<MarketCode> = Vec::new();
        for t in &targets {
            if let (Action::Ship, Some(m)) = (&t.action, t.market) {
                let m = MarketCode::from(m);
                if !markets.contains(&m) {
                    markets.push(m);
                }
            }
        }
        let guard: MarketGuard;
        {
            let mut status = inner.lock();
            if status.state == ShipState::Running {
                return Err(ShipStartError::Running);
            }
            guard = inner.locks.acquire(&markets)?;
            *status = ShipStatus {
                state: ShipState::Running,
                total: targets.len(),
                started_at: Some(Utc::now().to_rfc3339()),
                ..ShipStatus::idle()
            };
            inner.running.send_replace(true);
        }
        tokio::spawn(async move {
            // its own task, so a panic becomes a failed job instead of one stuck at `running`
            let worker = tokio::spawn({
                let inner = inner.clone();
                async move { inner.run(&targets).await }
            });
            let outcome = worker.await;
            {
                let mut s = inner.lock();
                s.finished_at = Some(Utc::now().to_rfc3339());
                match outcome {
                    Ok(()) => s.state = ShipState::Done,
                    Err(_) => {
                        s.state = ShipState::Failed;
                        s.error = Some("internal error: job panicked".into());
                    }
                }
            }
            // free the markets before waking the waiters
            drop(guard);
            inner.running.send_replace(false);
        });
        Ok(())
    }
}
