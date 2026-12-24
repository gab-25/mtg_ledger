//! The Cardmarket sync: one run of the plan against the agent in a Cardmarket window (`adapter`), turning the plan into
//! work and checking its outcome (`plan`), finding a printing's product (`lookup`) and the formats it uses (`format`).
//! Port of `markets/cardmarket/` of the extension, the page work staying in the TypeScript agent.

pub mod adapter;
pub mod format;
pub mod lookup;
pub mod plan;

pub use adapter::{resolve_products, run, ship, BulkCache, CmCaches, CmProductLookup, SearchCache};

pub const NOT_LOGGED_IN: &str =
    "Not logged in to Cardmarket: log in on cardmarket.com in this browser and sync again.";
