//! What a run needs of the market it talks to: the agent that answers its requests (CardTrader's API, `CtApiAgent`)
//! and the errors that stop the run or that the user fixes.

use async_trait::async_trait;
use serde_json::Value;

use crate::{Error, Result};

/// Is this error the one of a challenged request (the run must stop, not go on with the next change)?
pub fn is_challenged_error(err: &Error) -> bool {
    err.to_string().contains("confirm you're human")
}

/// The errors the user fixes ("not logged in", a check that needs a human, a missing or rejected CardTrader API token
/// in the Settings).
pub fn needs_user(error: &str) -> bool {
    let e = error.to_lowercase();
    e.contains("not logged in")
        || e.contains("confirm you're human")
        || error.contains(crate::cardtrader::client::TOKEN_REJECTED)
        || error.contains(crate::cardtrader::token::CT_TOKEN_MISSING)
}

/// What the adapters and the prices phase need of an agent: send a request, get its `value` (an agent's error is an
/// `Err` with its exact text). `CtApiAgent` is the production one; tests use `fake::FakeAgent`.
#[async_trait]
pub trait AgentCall: Send {
    async fn call(&mut self, req: Value) -> Result<Value>;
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
