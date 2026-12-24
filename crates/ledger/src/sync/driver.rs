//! The market windows the sync drives, behind a trait: the Tauri app implements it with webview windows, the tests
//! with `FakeDriver`. Port of `TabApi` (`markets/session.ts`) and `connectAgent` (`markets/tab.ts`).

use std::fmt;

use async_trait::async_trait;
use serde_json::Value;

use super::types::MarketCode;
use crate::Result;

/// A window of a market, as the driver numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(pub u64);

impl fmt::Display for TabId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// What the session needs to know of a window that exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabState {
    pub loading: bool,
}

#[async_trait]
pub trait MarketDriver: Send + Sync {
    /// Opens a window of the market on the URL without taking the user's focus.
    async fn create(&self, market: MarketCode, url: &str) -> Result<TabId>;
    /// Loads the URL in the window (a real page load: Cloudflare's check runs and, unless it needs a human, passes).
    /// Navigating a window that is gone must be `Ok(())`: the session then finds it missing and reports
    /// `closed_message`.
    async fn navigate(&self, tab: TabId, url: &str) -> Result<()>;
    /// The window now; `Ok(None)` when it is gone or unreachable (like `is_challenge`), never an error for that.
    async fn get(&self, tab: TabId) -> Result<Option<TabState>>;
    /// Brings the window to the front.
    async fn focus(&self, tab: TabId) -> Result<()>;
    async fn remove(&self, tab: TabId) -> Result<()>;
    /// Is the window's page Cloudflare's "confirm you're human" check? `None`: the page can't be scripted.
    async fn is_challenge(&self, tab: TabId) -> Result<Option<bool>>;
    /// Injects the market's agent (it installs itself once per page).
    async fn inject(&self, tab: TabId, market: MarketCode) -> Result<()>;
    /// Calls the agent of the window's market (`window.__cardledgerAgent` for Cardmarket,
    /// `window.__cardledgerCtAgent` for CardTrader) and returns its `value`; an agent `{ok: false, error}` is an
    /// `Err` with that exact text, no answer is "The <market> tab did not answer (was it closed or reloaded?).".
    async fn call(&self, tab: TabId, req: Value) -> Result<Value>;
}

/// A driver for builds without market windows: every command fails with "Market windows are not available".
pub struct UnavailableDriver;

fn unavailable<T>() -> Result<T> {
    Err(crate::Error::Source(
        "Market windows are not available".into(),
    ))
}

#[async_trait]
impl MarketDriver for UnavailableDriver {
    async fn create(&self, _: MarketCode, _: &str) -> Result<TabId> {
        unavailable()
    }
    async fn navigate(&self, _: TabId, _: &str) -> Result<()> {
        unavailable()
    }
    async fn get(&self, _: TabId) -> Result<Option<TabState>> {
        unavailable()
    }
    async fn focus(&self, _: TabId) -> Result<()> {
        unavailable()
    }
    async fn remove(&self, _: TabId) -> Result<()> {
        unavailable()
    }
    async fn is_challenge(&self, _: TabId) -> Result<Option<bool>> {
        unavailable()
    }
    async fn inject(&self, _: TabId, _: MarketCode) -> Result<()> {
        unavailable()
    }
    async fn call(&self, _: TabId, _: Value) -> Result<Value> {
        unavailable()
    }
}
