//! Waking a device that follows no box (docs/design/feed.md, Away and push):
//! the hub hands wakes to a `Batcher`, which sends them on at most every
//! two seconds, one batch a box, and at most one a device every 30 seconds.
//! What sends a batch (the storage Worker's `/v1/wake`) is a `Wake`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

pub const BATCH_EVERY: Duration = Duration::from_secs(2);
pub const DEVICE_EVERY: Duration = Duration::from_secs(30);
/// a batch is never larger than this; the rest wait for the next
pub const MOST_BATCH: usize = 500;

/// One device to wake: its push handle (empty: none, the fallback socket
/// only), the signal sealed to its seal key and, for a shared space's
/// preview, the preview as a member's app sealed it (notify.rs; empty: none)
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct WakeItem {
    pub device: [u8; 32],
    pub push: Vec<u8>,
    pub sealed: Vec<u8>,
    pub note: Vec<u8>,
}

pub trait Wake: Send + Sync {
    /// one batch; a failure is not retried (the device's hourly resync and
    /// its next unlock cover it)
    fn wake(&self, items: Vec<WakeItem>);
}

#[derive(Default)]
struct Queue {
    items: Vec<WakeItem>,
    last: HashMap<[u8; 32], Instant>,
}

pub struct Batcher {
    queue: Mutex<Queue>,
    wake: Arc<dyn Wake>,
    notify: tokio::sync::Notify,
}

impl Batcher {
    pub fn new(wake: Arc<dyn Wake>) -> Arc<Batcher> {
        Arc::new(Batcher { queue: Mutex::new(Queue::default()), wake, notify: tokio::sync::Notify::new() })
    }

    /// queued unless the device was woken in the last 30 seconds
    pub fn add(&self, item: WakeItem) -> bool {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if q.last.get(&item.device).is_some_and(|t| now.duration_since(*t) < DEVICE_EVERY) {
            return false;
        }
        q.last.insert(item.device, now);
        if q.last.len() > 100_000 {
            q.last.retain(|_, t| now.duration_since(*t) < DEVICE_EVERY);
        }
        q.items.push(item);
        drop(q);
        self.notify.notify_one();
        true
    }

    /// a device that follows again may be woken at once next time
    pub fn forget(&self, device: &[u8; 32]) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.last.remove(device);
        q.items.retain(|i| &i.device != device);
    }

    /// sends what is queued, every two seconds while there is any; nothing
    /// runs while nothing is queued
    pub async fn run(self: Arc<Self>) {
        loop {
            self.notify.notified().await;
            loop {
                let batch: Vec<WakeItem> = {
                    let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                    let n = q.items.len().min(MOST_BATCH);
                    q.items.drain(..n).collect()
                };
                if batch.is_empty() {
                    break;
                }
                let wake = self.wake.clone();
                let _ = tokio::task::spawn_blocking(move || wake.wake(batch)).await;
                tokio::time::sleep(BATCH_EVERY).await;
            }
        }
    }
}

/// A `Wake` that only counts, for tests and for a box with no Worker
#[derive(Default)]
pub struct Counted {
    pub batches: Mutex<Vec<Vec<WakeItem>>>,
}

impl Wake for Counted {
    fn wake(&self, items: Vec<WakeItem>) {
        self.batches.lock().unwrap_or_else(|e| e.into_inner()).push(items);
    }
}

impl Counted {
    pub fn devices(&self) -> Vec<[u8; 32]> {
        self.batches.lock().unwrap_or_else(|e| e.into_inner()).iter().flatten().map(|i| i.device).collect()
    }
    pub fn requests(&self) -> usize {
        self.batches.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn wakes_go_in_batches_and_a_device_at_most_every_30_seconds() {
        let counted = Arc::new(Counted::default());
        let b = Batcher::new(counted.clone());
        tokio::spawn(b.clone().run());
        let item = |d: u8| WakeItem { device: [d; 32], push: vec![d], ..Default::default() };
        for d in 0..50 {
            assert!(b.add(item(d)));
        }
        assert!(!b.add(item(3)), "woken just now");
        tokio::time::sleep(Duration::from_millis(100)).await;
        for d in 50..60 {
            b.add(item(d));
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(counted.requests(), 2, "one batch, then the rest two seconds on");
        assert_eq!(counted.devices().len(), 60);
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert!(b.add(item(3)), "30 seconds on");
        b.forget(&[4; 32]);
        assert!(b.add(item(4)), "followed again since");
    }
}
