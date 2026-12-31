//! The market window a run works in: always one the app opens for the run (the user's focus untouched) and closes
//! after it. A freshly loaded page carries a fresh Cloudflare clearance; a request challenged mid-run gets the window
//! reloaded and is repeated once (`RecoveringAgent`). When the user must act (log in, a check that needs a human, a
//! page that doesn't load) the window is kept and brought to the front.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::time::sleep;

use super::driver::{MarketDriver, TabId};
use super::types::MarketCode;
use crate::{Error, Result};

pub const LOAD_TIMEOUT_MS: u64 = 30_000;
pub const CHALLENGE_TIMEOUT_MS: u64 = 30_000;
pub const POLL_MS: u64 = 500;
/// After an opened page is ready, before the agent's first request (the agents' own pace: 1.5 s between pages).
pub const READY_PAUSE_MS: u64 = 1500;

/// A market as the messages name it, and the page opened for a run.
pub struct MarketSite {
    pub name: &'static str,
    pub home: &'static str,
}

pub const CARDMARKET_SITE: MarketSite = MarketSite {
    name: "Cardmarket",
    home: "https://www.cardmarket.com/en/Magic",
};

/// CardTrader goes through its API and never opens a window: only its `name` is used.
pub const CARDTRADER_SITE: MarketSite = MarketSite {
    name: "CardTrader",
    home: "https://www.cardtrader.com/en-EU",
};

pub fn site(market: MarketCode) -> &'static MarketSite {
    match market {
        MarketCode::Cm => &CARDMARKET_SITE,
        MarketCode::Ct => &CARDTRADER_SITE,
    }
}

pub fn challenge_message(site: &MarketSite) -> String {
    format!(
        "{} asks you to confirm you're human in the tab just opened: do it, then sync again.",
        site.name
    )
}

pub fn not_loaded_message(site: &MarketSite) -> String {
    format!(
        "{} did not load in the tab just opened: check it, then sync again.",
        site.name
    )
}

pub fn closed_message(site: &MarketSite) -> String {
    format!("The {} tab just opened was closed: sync again.", site.name)
}

/// The run's error when the market's site is challenged mid-run.
pub fn challenged_message(site: &str) -> String {
    format!("{site} asks you to confirm you're human: complete the check in the {site} tab, then sync again.")
}

/// Is this error the one of a challenged request (the run must stop, not go on with the next change)?
pub fn is_challenged_error(err: &Error) -> bool {
    err.to_string().contains("confirm you're human")
}

/// The errors the user fixes ("not logged in", Cloudflare's check mid-run in the window, which is kept; a missing or
/// rejected CardTrader API token, in the Settings).
pub fn needs_user(error: &str) -> bool {
    let e = error.to_lowercase();
    e.contains("not logged in")
        || e.contains("confirm you're human")
        || error.contains(crate::cardtrader::client::TOKEN_REJECTED)
        || error.contains(crate::cardtrader::token::CT_TOKEN_MISSING)
}

/// Polls until `done()` says so or the timeout; returns whether it got done and the last probe it saw.
async fn wait_for<T, F, Fut>(timeout_ms: u64, mut done: F) -> Result<(bool, T)>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<(bool, T)>>,
{
    let mut waited = 0;
    loop {
        let (finished, probe) = done().await?;
        if finished {
            return Ok((true, probe));
        }
        if waited >= timeout_ms {
            return Ok((false, probe));
        }
        sleep(Duration::from_millis(POLL_MS)).await;
        waited += POLL_MS;
    }
}

/// Waits until the window's page is loaded and past Cloudflare's check, then a human pause; else keeps it in front
/// and fails.
async fn ready(driver: &dyn MarketDriver, site: &MarketSite, tab: TabId) -> Result<()> {
    async fn stop(driver: &dyn MarketDriver, tab: TabId, message: String) -> Result<()> {
        let _ = driver.focus(tab).await;
        Err(Error::Source(message))
    }
    let (loaded, gone) = wait_for(LOAD_TIMEOUT_MS, || async {
        let now = driver.get(tab).await?;
        let gone = now.is_none();
        Ok((gone || now.is_some_and(|s| !s.loading), gone))
    })
    .await?;
    if gone {
        return Err(Error::Source(closed_message(site)));
    }
    if !loaded {
        return stop(driver, tab, not_loaded_message(site)).await;
    }
    let (passed, probe) = wait_for(CHALLENGE_TIMEOUT_MS, || async {
        let probe = driver.is_challenge(tab).await?;
        Ok((probe == Some(false), probe))
    })
    .await?;
    if !passed {
        let message = if probe.is_none() {
            not_loaded_message(site)
        } else {
            challenge_message(site)
        };
        return stop(driver, tab, message).await;
    }
    sleep(Duration::from_millis(READY_PAUSE_MS)).await;
    Ok(())
}

/// The window a run of a market works in.
#[derive(Clone)]
pub struct MarketSession {
    pub tab: TabId,
    pub market: MarketCode,
    driver: Arc<dyn MarketDriver>,
}

/// The window a run of the market works in: always a new one, opened in the background and ready.
pub async fn open_session(
    driver: Arc<dyn MarketDriver>,
    market: MarketCode,
) -> Result<MarketSession> {
    let site = site(market);
    let tab = driver.create(market, site.home).await?;
    ready(driver.as_ref(), site, tab).await?;
    Ok(MarketSession {
        tab,
        market,
        driver,
    })
}

impl MarketSession {
    /// After the run (`error`: its error text, or `None`): closes the window, or keeps it in front when the user
    /// must act.
    pub async fn release(&self, error: Option<&str>) {
        // the user closed the window already, or the driver refused: nothing to clean up
        let _ = match error {
            Some(e) if needs_user(e) => self.driver.focus(self.tab).await,
            _ => self.driver.remove(self.tab).await,
        };
    }

    /// Loads the site's home again in the window and waits until it is ready (a fresh Cloudflare clearance).
    pub async fn refresh(&self) -> Result<()> {
        let site = site(self.market);
        self.driver.navigate(self.tab, site.home).await?;
        ready(self.driver.as_ref(), site, self.tab).await
    }

    /// Injects the market's agent in the window and returns the way to call it.
    pub async fn agent(&self) -> Result<Agent> {
        self.driver.inject(self.tab, self.market).await?;
        Ok(Agent {
            driver: self.driver.clone(),
            tab: self.tab,
        })
    }

    /// The agent of the window, which survives Cloudflare's check mid-run.
    pub async fn with_recovery(&self) -> Result<RecoveringAgent> {
        with_recovery(self).await
    }
}

/// Sends requests to the agent injected in a window.
#[derive(Clone)]
pub struct Agent {
    driver: Arc<dyn MarketDriver>,
    tab: TabId,
}

impl Agent {
    pub async fn call(&self, req: Value) -> Result<Value> {
        self.driver.call(self.tab, req).await
    }
}

/// An agent that, when a request is answered with Cloudflare's check (the agents answer `challenged_message`,
/// nothing was done on the market), reloads the window, injects the agent again and sends the same request once
/// more. A second challenge, or a check that needs a human, stops the run.
pub struct RecoveringAgent {
    session: MarketSession,
    agent: Agent,
}

pub async fn with_recovery(session: &MarketSession) -> Result<RecoveringAgent> {
    Ok(RecoveringAgent {
        agent: session.agent().await?,
        session: session.clone(),
    })
}

impl RecoveringAgent {
    pub async fn call(&mut self, req: Value) -> Result<Value> {
        match self.agent.call(req.clone()).await {
            Err(e) if is_challenged_error(&e) => {
                self.session.refresh().await?;
                self.agent = self.session.agent().await?;
                self.agent.call(req).await
            }
            other => other,
        }
    }
}

/// What the adapters and the prices phase need of an agent: send a request, get its `value` (an agent's error is an
/// `Err` with its exact text). `RecoveringAgent` is the production one; tests use `fake::FakeAgent`.
#[async_trait]
pub trait AgentCall: Send {
    async fn call(&mut self, req: Value) -> Result<Value>;
}

#[async_trait]
impl AgentCall for Agent {
    async fn call(&mut self, req: Value) -> Result<Value> {
        Agent::call(self, req).await
    }
}

#[async_trait]
impl AgentCall for RecoveringAgent {
    async fn call(&mut self, req: Value) -> Result<Value> {
        RecoveringAgent::call(self, req).await
    }
}

#[cfg(test)]
mod tests {
    use super::needs_user;
    use crate::cardtrader::client::TOKEN_REJECTED;
    use crate::cardtrader::token::CT_TOKEN_MISSING;

    #[test]
    fn the_cardtrader_token_errors_need_the_user() {
        assert!(needs_user(CT_TOKEN_MISSING));
        assert!(needs_user(TOKEN_REJECTED));
        assert!(needs_user(&format!("CardTrader: {CT_TOKEN_MISSING}")));
        assert!(!needs_user(
            "CardTrader answered 500 Internal Server Error: oops"
        ));
    }
}
