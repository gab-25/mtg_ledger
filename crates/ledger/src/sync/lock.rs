//! The lock sync jobs and ship jobs share: one job at a time on the market (CardTrader's API and token).
//!
//! Taking the lock is one atomic compare-and-set (no check-then-set), so two requests can never both get it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The lock is held by a sync or a ship job already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a sync or a shipment is already running")
    }
}

impl std::error::Error for Busy {}

/// The sync lock; cloning shares it.
#[derive(Clone, Default)]
pub struct SyncLock(Arc<AtomicBool>);

impl SyncLock {
    /// Takes the lock, or fails when it is held. Released when the guard drops.
    pub fn acquire(&self) -> Result<SyncGuard, Busy> {
        self.0
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| Busy)?;
        Ok(SyncGuard(self.clone()))
    }
}

/// The lock taken by [`SyncLock::acquire`]; dropping it (also when the job panics) frees it.
pub struct SyncGuard(SyncLock);

impl Drop for SyncGuard {
    fn drop(&mut self) {
        (self.0).0.store(false, Ordering::Release);
    }
}
