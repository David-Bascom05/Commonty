//! Changes made on this device and not yet with the others: every save goes
//! through the client's log (`commit_log`), which notes it here, so one
//! sender (the app's) learns of every app's writes without any app telling it.
//! The note outlives the process (`unsent` beside the catalog): a change
//! saved just before quitting is sent after the next unlock.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// What was written and not yet sent
#[derive(Clone, Copy, Debug, Default)]
pub struct Written {
    /// counts every write of this sitting
    pub count: u64,
    /// every write up to this number is on the boxes and told
    pub done: u64,
    /// the first write not yet sent, and the latest one
    pub first: Option<Instant>,
    pub last: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Writes {
    at: Mutex<Written>,
    more: Condvar,
}

impl Writes {
    pub fn now(&self) -> Written {
        *self.at.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn note(&self) {
        let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
        at.count += 1;
        let now = Instant::now();
        at.first.get_or_insert(now);
        at.last = Some(now);
        drop(at);
        self.more.notify_all();
    }

    /// Everything up to the write numbered `count` is sent
    pub(crate) fn sent(&self, count: u64) -> bool {
        let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
        at.done = at.done.max(count);
        if at.count != count {
            // written meanwhile: the next send's burst starts with the latest
            at.first = at.last;
            return false;
        }
        at.first = None;
        true
    }

    /// Waits up to `most` for a write after the one numbered `count`
    pub fn wait(&self, count: u64, most: Duration) -> Written {
        let at = self.at.lock().unwrap_or_else(|e| e.into_inner());
        *self.more.wait_timeout_while(at, most, |at| at.count == count).unwrap_or_else(|e| e.into_inner()).0
    }
}
