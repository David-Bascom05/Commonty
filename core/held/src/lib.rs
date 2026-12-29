//! What an app holds in memory of a sitting, from an unlock to a lock
//! (docs/design/layers.md). A crate of its own, so that every app's library
//! can use it, those that boxes and the command line use too
#![forbid(unsafe_code)]
use std::sync::Mutex;

/// What an app holds in memory of a sitting. Sittings are numbered, each
/// higher than the one before. It is read and written only while the asker's
/// sitting stands, which is asked with the lock held that `forget` takes:
/// once a lock has made the app forget, nothing comes back. And a sitting's
/// `forget`, however late it comes, ends nothing of a later sitting's
pub struct Held<T>(Mutex<Inner<T>>);

struct Inner<T> {
    // the newest sitting that has used it
    of: u64,
    v: T,
}

impl<T> Held<T> {
    pub const fn new(v: T) -> Held<T> {
        Held(Mutex::new(Inner { of: 0, v }))
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Inner<T>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<T: Default> Held<T> {
    /// `f` with what is held, `still` giving the number of the asker's
    /// sitting while it stands; None once it is over
    pub fn with<R>(&self, still: impl Fn() -> Option<u64>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut held = self.held();
        let of = still()?;
        if of > held.of {
            // an earlier sitting's, not forgotten yet
            *held = Inner { of, v: T::default() };
        }
        Some(f(&mut held.v))
    }

    /// The app's part of the lock that ended sitting `ended`
    pub fn forget(&self, ended: u64) {
        let mut held = self.held();
        if held.of <= ended {
            held.v = T::default();
        }
    }
}

impl<T: Default> Default for Held<T> {
    fn default() -> Held<T> {
        Held::new(T::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Barrier};

    fn while_it_stands(now: &Arc<AtomicU64>, n: u64) -> impl Fn() -> Option<u64> {
        let now = now.clone();
        move || (now.load(Ordering::SeqCst) == n).then_some(n)
    }

    // Work that keeps what it learned, locked at every point of it: once so
    // many of its 20 entries are made, or without waiting for any
    #[test]
    fn nothing_comes_back_into_what_was_forgotten() {
        let held: Arc<Held<Vec<u64>>> = Arc::default();
        let now = Arc::new(AtomicU64::new(0));
        for round in 1..=3000u64 {
            now.store(round, Ordering::SeqCst);
            let (h, still) = (held.clone(), while_it_stands(&now, round));
            let (at, made) = (round % 21, Arc::new(AtomicU64::new(0)));
            let m = made.clone();
            let work = std::thread::spawn(move || {
                for i in 0..20 {
                    if h.with(&still, |v| v.push(i)).is_some() {
                        m.fetch_add(1, Ordering::SeqCst);
                    }
                }
            });
            while made.load(Ordering::SeqCst) < at && !work.is_finished() {
                std::thread::yield_now();
            }
            for _ in 0..round % 97 {
                std::hint::spin_loop();
            }
            // as a lock: the sitting is over first, then the app forgets
            now.store(0, Ordering::SeqCst);
            held.forget(round);
            assert!(held.held().v.is_empty(), "round {round}");
            work.join().unwrap();
            assert!(made.load(Ordering::SeqCst) >= at, "round {round}: locked before its point");
            assert!(held.held().v.is_empty(), "round {round}: put back after the lock");
        }
    }

    // Locked and unlocked again at once, the old sitting's forget coming
    // at every point of the new one's entries: the new sitting keeps all it
    // was given, and has nothing of the old one's
    #[test]
    fn a_late_forget_takes_nothing_from_the_next_sitting() {
        let held: Arc<Held<Vec<u64>>> = Arc::default();
        let now = Arc::new(AtomicU64::new(0));
        for round in 1..=3000u64 {
            let (old, new) = (round * 2, round * 2 + 1);
            now.store(old, Ordering::SeqCst);
            held.with(while_it_stands(&now, old), |v| v.push(old)).unwrap();
            now.store(0, Ordering::SeqCst);
            now.store(new, Ordering::SeqCst);
            let (h, point) = (held.clone(), Arc::new(Barrier::new(2)));
            let p = point.clone();
            let late = std::thread::spawn(move || {
                p.wait();
                for _ in 0..round % 89 {
                    std::hint::spin_loop();
                }
                h.forget(old);
            });
            for i in 0..6 {
                if i == round % 6 {
                    point.wait();
                }
                if i < 5 {
                    held.with(while_it_stands(&now, new), |v| v.push(new * 10 + i)).unwrap();
                }
            }
            late.join().unwrap();
            // and once more, last of all
            held.forget(old);
            let has = held.with(while_it_stands(&now, new), |v| v.clone()).unwrap();
            assert_eq!(has, (0..5).map(|i| new * 10 + i).collect::<Vec<_>>(), "round {round}");
        }
    }
}
