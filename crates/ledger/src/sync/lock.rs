//! The per-market lock sync jobs and ship jobs share: one job at a time on a market's window and session.
//!
//! Taking the lock is one acquisition under a single mutex (no check-then-set), and a job that needs several
//! markets takes them all or none, so a refused request never holds a market.

use std::sync::{Arc, Mutex, MutexGuard};

use super::types::MarketCode;

/// A market's lock is held by a sync or a ship job already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a job of this market is already running")
    }
}

impl std::error::Error for Busy {}

fn slot(market: MarketCode) -> usize {
    match market {
        MarketCode::Cm => 0,
        MarketCode::Ct => 1,
    }
}

/// The two markets' locks; cloning shares them.
#[derive(Clone, Default)]
pub struct MarketLocks(Arc<Mutex<[bool; 2]>>);

impl MarketLocks {
    fn held(&self) -> MutexGuard<'_, [bool; 2]> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the locks of all `markets` at once, or none of them when one is held. Released when the guard drops.
    pub fn acquire(&self, markets: &[MarketCode]) -> Result<MarketGuard, Busy> {
        let mut held = self.held();
        if markets.iter().any(|m| held[slot(*m)]) {
            return Err(Busy);
        }
        for m in markets {
            held[slot(*m)] = true;
        }
        Ok(MarketGuard {
            locks: self.clone(),
            markets: markets.to_vec(),
        })
    }

    pub fn is_held(&self, market: MarketCode) -> bool {
        self.held()[slot(market)]
    }
}

/// The locks taken by [`MarketLocks::acquire`]; dropping it (also when the job panics) frees them.
pub struct MarketGuard {
    locks: MarketLocks,
    markets: Vec<MarketCode>,
}

impl Drop for MarketGuard {
    fn drop(&mut self) {
        let mut held = self.locks.held();
        for m in &self.markets {
            held[slot(*m)] = false;
        }
    }
}
