//! Selling: the listing of a collection item on CardTrader (one per item).
//!
//! Listings reach CardTrader only through the sync; here they are created, edited, paused and removed, and
//! the market prices the sync reads are cleared when the copy they describe changes.

pub mod listings;
