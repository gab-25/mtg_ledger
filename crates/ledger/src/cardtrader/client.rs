//! The CardTrader API client: bearer token, a sliding-window rate limiter, retries on 429 and 503, and errors that never
//! carry the token.

use std::collections::VecDeque;
use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::{sleep, Instant};

use crate::{Error, Result};

pub const API_BASE: &str = "https://api.cardtrader.com/api/v2";

/// The message of a 401: the token is missing from the user's reach, they fix it in the Settings.
pub const TOKEN_REJECTED: &str = "CardTrader rejected the API token: update it in Settings.";

/// The start of the error when CardTrader stays busy through every attempt.
pub const GAVE_UP: &str = "CardTrader: too many requests or unavailable, gave up after";

/// The longest wait before a retry, whatever `Retry-After` asks.
const MAX_RETRY_WAIT: Duration = Duration::from_secs(60);

/// How long to wait before retry `attempt` (0-based): `Retry-After` when given, else 1, 2, 4... seconds; at most
/// `MAX_RETRY_WAIT`.
pub fn retry_wait(attempt: u32, retry_after: Option<u64>) -> Duration {
    let secs = retry_after.unwrap_or_else(|| 1u64.checked_shl(attempt).unwrap_or(u64::MAX));
    Duration::from_secs(secs).min(MAX_RETRY_WAIT)
}

/// `GET /products/export` is slow on big inventories.
const READ_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_ATTEMPTS: u32 = 5;
const OVERALL_LIMIT: usize = 200;
const OVERALL_WINDOW: Duration = Duration::from_secs(10);
const MARKETPLACE_LIMIT: usize = 10;
const MARKETPLACE_WINDOW: Duration = Duration::from_secs(1);
const MARKETPLACE_PREFIX: &str = "/marketplace/";
/// How much of an error body goes in a message.
const BODY_LIMIT: usize = 200;

/// Sliding windows of request times: all calls, and the marketplace ones.
#[derive(Default)]
struct Limiter {
    all: VecDeque<Instant>,
    marketplace: VecDeque<Instant>,
}

impl Limiter {
    fn prune(q: &mut VecDeque<Instant>, now: Instant, window: Duration) {
        while q.front().is_some_and(|t| now.duration_since(*t) >= window) {
            q.pop_front();
        }
    }

    /// `None` when the request may go now (and is recorded), else how long to wait.
    fn admit(&mut self, marketplace: bool, now: Instant) -> Option<Duration> {
        Self::prune(&mut self.all, now, OVERALL_WINDOW);
        Self::prune(&mut self.marketplace, now, MARKETPLACE_WINDOW);
        let mut wait = Duration::ZERO;
        if self.all.len() >= OVERALL_LIMIT {
            wait = wait.max(OVERALL_WINDOW - now.duration_since(self.all[0]));
        }
        if marketplace && self.marketplace.len() >= MARKETPLACE_LIMIT {
            wait = wait.max(MARKETPLACE_WINDOW - now.duration_since(self.marketplace[0]));
        }
        if !wait.is_zero() {
            return Some(wait);
        }
        self.all.push_back(now);
        if marketplace {
            self.marketplace.push_back(now);
        }
        None
    }
}

pub struct CtClient {
    http: reqwest::Client,
    base: String,
    token: String,
    limiter: Mutex<Limiter>,
}

impl CtClient {
    pub fn new(base: String, token: String) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("mtg-ledger/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(READ_TIMEOUT)
            .build()
            .expect("http client");
        CtClient {
            http,
            base: base.trim_end_matches('/').to_string(),
            token,
            limiter: Mutex::new(Limiter::default()),
        }
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        self.request(Method::GET, path, query, None).await
    }

    pub async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        self.request(method, path, &[], body).await
    }

    /// The seller's numeric user id (decimal string), from `GET /info`.
    pub async fn whoami(&self) -> Result<String> {
        user_id_of(&self.get("/info", &[]).await?)
    }

    /// The text with the token masked.
    fn redact(&self, text: &str) -> String {
        if self.token.is_empty() {
            text.to_string()
        } else {
            text.replace(&self.token, "***")
        }
    }

    fn error(&self, text: String) -> Error {
        Error::Source(self.redact(&text))
    }

    async fn wait_turn(&self, path: &str) {
        let marketplace = path.starts_with(MARKETPLACE_PREFIX);
        loop {
            let wait = self.limiter.lock().await.admit(marketplace, Instant::now());
            match wait {
                None => return,
                Some(w) => sleep(w).await,
            }
        }
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<Value> {
        let mut url = url::Url::parse(&format!("{}{}", self.base, path))
            .map_err(|_| self.error(format!("invalid CardTrader URL for {path}")))?;
        if !query.is_empty() {
            url.query_pairs_mut()
                .extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        for attempt in 0..MAX_ATTEMPTS {
            self.wait_turn(path).await;
            let mut req = self
                .http
                .request(method.clone(), url.clone())
                .bearer_auth(&self.token);
            if let Some(b) = &body {
                req = req.json(b);
            }
            let resp = req.send().await.map_err(|e| {
                self.error(format!("CardTrader request failed: {}", e.without_url()))
            })?;
            let status = resp.status();
            // Rate limited or briefly unavailable: wait and try again.
            if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE
            {
                if attempt + 1 < MAX_ATTEMPTS {
                    let retry_after = resp
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.trim().parse::<u64>().ok());
                    sleep(retry_wait(attempt, retry_after)).await;
                    continue;
                }
                break;
            }
            if status == StatusCode::UNAUTHORIZED {
                return Err(Error::Source(TOKEN_REJECTED.to_string()));
            }
            let text = resp.text().await.map_err(|e| {
                self.error(format!("CardTrader response failed: {}", e.without_url()))
            })?;
            if !status.is_success() {
                let snippet: String = text.chars().take(BODY_LIMIT).collect();
                return Err(self.error(format!("CardTrader answered {status}: {snippet}")));
            }
            if status == StatusCode::NO_CONTENT || text.trim().is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&text)
                .map_err(|_| self.error("CardTrader answered with invalid JSON".to_string()));
        }
        Err(Error::Source(format!("{GAVE_UP} {MAX_ATTEMPTS} attempts")))
    }
}

/// The seller's numeric user id in the `/info` answer, as a decimal string.
fn user_id_of(info: &Value) -> Result<String> {
    info.get("user_id")
        .and_then(Value::as_i64)
        .map(|id| id.to_string())
        .ok_or_else(|| {
            Error::Source("CardTrader /info does not tell the seller's user id".to_string())
        })
}
