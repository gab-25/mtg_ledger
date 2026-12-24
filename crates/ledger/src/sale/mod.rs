//! Selling: the listings of the collection items on the markets (one per item and market).
//!
//! Listings reach their market only through the sync; here they are created, edited, paused and removed, and
//! the market prices the sync reads are cleared when the copy they describe changes.

pub mod listings;
