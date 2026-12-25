//! A way to stop work that is under way: the one who asks keeps a clone, the
//! worker looks at it every few thousand steps. A clone can also carry a deadline.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>, Option<Instant>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    /// Stop it, from any thread
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    /// A clone of this that is also stopped once `ms` milliseconds have passed (the earlier of two deadlines)
    pub fn within(&self, ms: u64) -> Cancel {
        let at = Instant::now() + Duration::from_millis(ms);
        Cancel(self.0.clone(), Some(self.1.map_or(at, |d| d.min(at))))
    }
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed) || self.1.is_some_and(|d| Instant::now() >= d)
    }
    /// `Err(Cancelled)` once stopped, `Err(Limit)` past the deadline: what a worker asks with `?`
    pub fn check(&self) -> crate::error::Result<()> {
        if self.0.load(Ordering::Relaxed) {
            Err(crate::Error::Cancelled)
        } else if self.1.is_some_and(|d| Instant::now() >= d) {
            Err(crate::Error::Limit("the time one page may take"))
        } else {
            Ok(())
        }
    }
}
