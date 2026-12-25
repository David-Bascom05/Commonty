//! A way to stop work that is under way: the one who asks keeps a clone, the
//! worker looks at it every few thousand steps.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    /// Stop it, from any thread
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    /// `Err(Cancelled)` once stopped: what a worker asks with `?`
    pub fn check(&self) -> crate::error::Result<()> {
        if self.stopped() { Err(crate::Error::Cancelled) } else { Ok(()) }
    }
}
