//! The CardTrader sync: one run of the plan against the agent in a CardTrader window (`adapter`), turning the plan into
//! work and checking its outcome (`plan`), finding a printing's blueprint (`lookup`) and the formats it uses
//! (`format`). The page work stays in the TypeScript agent.

pub mod adapter;
pub mod format;
pub mod lookup;
pub mod plan;

pub use adapter::{inventory_games, resolve_blueprints, run, ship, CtBlueprintLookup};

pub const NOT_LOGGED_IN: &str =
    "Not logged in to CardTrader: log in in the CardTrader window and try again.";
