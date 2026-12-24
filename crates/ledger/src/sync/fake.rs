//! A scripted `MarketDriver` for tests: a fake set of windows whose loading and Cloudflare check follow the options,
//! and agent answers programmed per request.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use serde_json::Value;

use super::driver::{MarketDriver, TabId, TabState};
use super::session::AgentCall;
use super::types::MarketCode;
use crate::{Error, Result};

/// How the fake windows behave. Counts are polls (calls of `get` / `is_challenge`).
#[derive(Clone, Debug, Default)]
pub struct FakeOptions {
    /// A new window completes after this many `get` polls.
    pub load_polls: u32,
    /// The check passes after this many `is_challenge` polls.
    pub challenge_polls: u32,
    /// The check after a `navigate` passes after this many polls.
    pub refresh_challenge_polls: u32,
    pub remove_fails: bool,
    /// `is_challenge` answers `None` (an error page).
    pub unscriptable: bool,
    /// The window disappears after this many `get` calls.
    pub closed_after: Option<i64>,
}

type Handler = Box<dyn FnMut(TabId, Value) -> Result<Value> + Send>;

struct State {
    opts: FakeOptions,
    tabs: HashMap<u64, bool>, // id -> loading
    next_id: u64,
    load_left: i64,
    challenge_left: i64,
    log: Vec<String>,
    injects: Vec<(TabId, MarketCode)>,
    requests: Vec<Value>,
    handler: Option<Handler>,
}

/// Cloning shares the same state, so a test keeps a handle while the code under test owns an `Arc<dyn MarketDriver>`.
#[derive(Clone)]
pub struct FakeDriver(Arc<Mutex<State>>);

impl FakeDriver {
    pub fn new(opts: FakeOptions) -> Self {
        FakeDriver(Arc::new(Mutex::new(State {
            load_left: opts.load_polls as i64,
            challenge_left: opts.challenge_polls as i64,
            opts,
            tabs: HashMap::new(),
            next_id: 99,
            log: Vec::new(),
            injects: Vec::new(),
            requests: Vec::new(),
            handler: None,
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    /// Programs the agent: called with every `call` request.
    pub fn on_call(&self, f: impl FnMut(TabId, Value) -> Result<Value> + Send + 'static) {
        self.state().handler = Some(Box::new(f));
    }

    /// The window commands so far: `create <url>`, `navigate <id> <url>`, `focus <id>`, `remove <id>`.
    pub fn calls(&self) -> Vec<String> {
        self.state().log.clone()
    }

    /// The `inject` calls so far.
    pub fn injects(&self) -> Vec<(TabId, MarketCode)> {
        self.state().injects.clone()
    }

    /// The requests sent to the agent so far.
    pub fn requests(&self) -> Vec<Value> {
        self.state().requests.clone()
    }

    /// The user closes the window.
    pub fn close_window(&self, tab: TabId) {
        self.state().tabs.remove(&tab.0);
    }
}

fn countdown(left: &mut i64) -> bool {
    let was = *left;
    *left -= 1;
    was <= 0
}

#[async_trait]
impl MarketDriver for FakeDriver {
    async fn create(&self, _market: MarketCode, url: &str) -> Result<TabId> {
        let mut s = self.state();
        s.log.push(format!("create {url}"));
        let id = s.next_id;
        s.next_id += 1;
        s.tabs.insert(id, true);
        Ok(TabId(id))
    }

    async fn navigate(&self, tab: TabId, url: &str) -> Result<()> {
        let mut s = self.state();
        s.log.push(format!("navigate {tab} {url}"));
        if let Some(loading) = s.tabs.get_mut(&tab.0) {
            *loading = true;
        }
        s.load_left = s.opts.load_polls as i64;
        s.challenge_left = s.opts.refresh_challenge_polls as i64;
        Ok(())
    }

    async fn get(&self, tab: TabId) -> Result<Option<TabState>> {
        let mut s = self.state();
        if let Some(left) = s.opts.closed_after.as_mut() {
            let close = *left <= 0;
            *left -= 1;
            if close {
                s.tabs.remove(&tab.0);
            }
        }
        let Some(&loading) = s.tabs.get(&tab.0) else {
            return Ok(None);
        };
        let mut loading = loading;
        if loading && countdown(&mut s.load_left) {
            loading = false;
            s.tabs.insert(tab.0, false);
        }
        Ok(Some(TabState { loading }))
    }

    async fn focus(&self, tab: TabId) -> Result<()> {
        self.state().log.push(format!("focus {tab}"));
        Ok(())
    }

    async fn remove(&self, tab: TabId) -> Result<()> {
        let mut s = self.state();
        s.log.push(format!("remove {tab}"));
        if s.opts.remove_fails {
            return Err(Error::Source("No tab with id".into()));
        }
        s.tabs.remove(&tab.0);
        Ok(())
    }

    async fn is_challenge(&self, _tab: TabId) -> Result<Option<bool>> {
        let mut s = self.state();
        if s.opts.unscriptable {
            return Ok(None);
        }
        let was = s.challenge_left;
        s.challenge_left -= 1;
        Ok(Some(was > 0))
    }

    async fn inject(&self, tab: TabId, market: MarketCode) -> Result<()> {
        self.state().injects.push((tab, market));
        Ok(())
    }

    async fn call(&self, tab: TabId, req: Value) -> Result<Value> {
        let mut s = self.state();
        s.requests.push(req.clone());
        match s.handler.as_mut() {
            Some(h) => h(tab, req),
            None => Ok(req),
        }
    }
}

/// One scripted answer of a `FakeAgent`: the agent's value, or its error text.
pub type Reply = std::result::Result<Value, String>;

pub fn ok(value: Value) -> Reply {
    Ok(value)
}

pub fn fail(message: &str) -> Reply {
    Err(message.to_owned())
}

enum Answers {
    Queue(VecDeque<Reply>),
    Func(Box<dyn FnMut(&Value) -> Reply + Send>),
}

/// A scripted agent (the `AgentCall` of the adapters) for tests: answers per `cmd`, from a queue (one answer per
/// request; `null` once it is empty, like an agent that answers nothing) or from a function, recording every request.
#[derive(Default)]
pub struct FakeAgent {
    answers: HashMap<String, Answers>,
    pub seen: Vec<Value>,
}

impl FakeAgent {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn queue(mut self, cmd: &str, replies: impl IntoIterator<Item = Reply>) -> Self {
        self.answers.insert(
            cmd.to_owned(),
            Answers::Queue(replies.into_iter().collect()),
        );
        self
    }

    pub fn func(mut self, cmd: &str, f: impl FnMut(&Value) -> Reply + Send + 'static) -> Self {
        self.answers
            .insert(cmd.to_owned(), Answers::Func(Box::new(f)));
        self
    }

    /// The `cmd` of every request so far.
    pub fn cmds(&self) -> Vec<String> {
        self.seen
            .iter()
            .map(|r| r["cmd"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

#[async_trait]
impl AgentCall for FakeAgent {
    async fn call(&mut self, req: Value) -> Result<Value> {
        self.seen.push(req.clone());
        let cmd = req["cmd"].as_str().unwrap_or_default();
        let reply = match self.answers.get_mut(cmd) {
            Some(Answers::Queue(q)) => q.pop_front().unwrap_or(Ok(Value::Null)),
            Some(Answers::Func(f)) => f(&req),
            None => Ok(Value::Null),
        };
        reply.map_err(Error::Source)
    }
}

/// Sync jobs over a default `FakeDriver` (for the API harnesses that don't run a sync).
pub fn idle_jobs(db: crate::Db) -> super::job::SyncJobs {
    super::job::SyncJobs::new(db, Arc::new(FakeDriver::new(FakeOptions::default())))
}
