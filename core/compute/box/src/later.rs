// Work that waits before it is done, on a thread of its own, so that nothing
// else on the box waits with it: a server's stop while its players are given
// their moment. A later order for the same server cuts the wait short.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct One {
    // (cut short, done)
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

#[derive(Default)]
pub struct Later {
    waiting: Arc<Mutex<BTreeMap<String, Arc<One>>>>,
}

impl Later {
    /// `work` done once `wait` is over, or sooner if hurried. One wait a
    /// server: the box refuses a second order for a busy one, and its
    /// caller hurries the first before it gives the next
    pub fn after(&self, id: &str, wait: Duration, work: impl FnOnce() + Send + 'static) {
        let one = Arc::new(One::default());
        self.waiting.lock().unwrap_or_else(|p| p.into_inner()).insert(id.to_string(), one.clone());
        let (waiting, id) = (self.waiting.clone(), id.to_string());
        std::thread::spawn(move || {
            let state = one.state.lock().unwrap_or_else(|p| p.into_inner());
            drop(one.changed.wait_timeout_while(state, wait, |s| !s.0));
            work();
            waiting.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
            one.state.lock().unwrap_or_else(|p| p.into_inner()).1 = true;
            one.changed.notify_all();
        });
    }

    /// The wait for `id`, if there is one, ends now; returns once its work
    /// is done
    pub fn hurry(&self, id: &str) {
        let Some(one) = self.waiting.lock().unwrap_or_else(|p| p.into_inner()).get(id).cloned() else { return };
        let mut state = one.state.lock().unwrap_or_else(|p| p.into_inner());
        state.0 = true;
        one.changed.notify_all();
        while !state.1 {
            state = one.changed.wait(state).unwrap_or_else(|p| p.into_inner());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Instant;

    // what waits holds up neither the caller nor another server's work
    #[test]
    fn a_wait_holds_up_nothing_else() {
        let later = Later::default();
        let (tx, rx) = channel();
        let began = Instant::now();
        let t = tx.clone();
        later.after("a", Duration::from_secs(600), move || t.send("a").unwrap());
        later.after("b", Duration::ZERO, move || tx.send("b").unwrap());
        later.hurry("never-waited");
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), "b");
        assert!(began.elapsed() < Duration::from_secs(10));
        assert!(rx.try_recv().is_err(), "a still waits");
        // and a next order for it cuts its wait short, its work done first
        later.hurry("a");
        assert_eq!(rx.try_recv().unwrap(), "a");
        later.hurry("a");
    }
}
