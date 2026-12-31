//! The CardTrader sync: one run of the plan against the CardTrader API agent (`adapter`, the agent is
//! `crate::cardtrader::agent`), turning the plan into work and checking its outcome (`plan`), finding a printing's
//! blueprint (`lookup`) and the formats it uses (`format`).

pub mod adapter;
pub mod format;
pub mod lookup;
pub mod plan;

pub use adapter::{reads_inventory, resolve_blueprints, run, ship, CtBlueprintLookup};

pub const NOT_LOGGED_IN: &str =
    "Not logged in to CardTrader: check the API token in Settings and try again.";
