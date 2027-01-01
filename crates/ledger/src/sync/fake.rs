//! A scripted agent for tests: answers programmed per request.

use std::collections::{HashMap, VecDeque};

use async_trait::async_trait;
use serde_json::Value;

use super::session::AgentCall;
use crate::{Error, Result};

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
