//! CardTrader through its official API: the user's token, the HTTP client and the agent the sync and ship jobs call.

use std::path::PathBuf;
use std::time::Duration;

use crate::{Error, Result};
use agent::CtApiAgent;
use client::CtClient;

pub mod agent;
pub mod client;
pub mod token;

/// Where CardTrader's API is and where the token and the cache live, for the sync and ship jobs.
#[derive(Debug, Clone)]
pub struct CtConfig {
    pub api_base: String,
    pub data_dir: PathBuf,
    /// Test only: how often a product job is polled (`None`: the agent's own pace).
    pub job_poll: Option<Duration>,
}

impl CtConfig {
    /// The agent of one run, with the saved token; none saved: [`token::CT_TOKEN_MISSING`].
    pub fn agent(&self) -> Result<CtApiAgent> {
        let token = token::load(&self.data_dir)
            .ok_or_else(|| Error::Source(token::CT_TOKEN_MISSING.into()))?;
        let agent = CtApiAgent::new(
            CtClient::new(self.api_base.clone(), token),
            self.data_dir.join("cache"),
        );
        Ok(match self.job_poll {
            Some(interval) => agent.with_job_polling(interval, agent::JOB_TIMEOUT),
            None => agent,
        })
    }
}

/// The agent of one run from the config shared by the jobs; no config: [`token::CT_TOKEN_MISSING`].
pub fn agent_of(config: Option<&CtConfig>) -> Result<CtApiAgent> {
    config
        .ok_or_else(|| Error::Source(token::CT_TOKEN_MISSING.into()))?
        .agent()
}
