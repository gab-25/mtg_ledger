//! The collection: the user's copies of printings, read (and, in later tasks, written) in SQLite.

pub mod csv;
pub mod items;
pub mod locations;
pub mod query;
pub mod saved_views;

use chrono::{SecondsFormat, Utc};

/// The timestamp format of `created_at`/`updated_at`: UTC, fixed microsecond precision, so that the strings sort
/// in time order.
pub fn timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Micros, false)
}
