//! What an app does and holds within one sitting, from an unlock to a lock
//! (docs/design/layers.md). An app starts work of its own only by
//! `Device::behind`, and keeps what it holds of a sitting in the device's
//! memory, `Sitting::memory` (.github/layers.py refuses other threads and
//! other memory): then nothing begun before a lock puts anything back after
//! it, and nobody has to remember to forget
use crate::device::Device;
pub use commonty_held::Held;
use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// One kind of thing an app holds of a sitting. The device keeps one for
/// each app that asks for it, made when it is first asked for, and drops it
/// at the lock
pub trait OfSitting: Default + Send + 'static {
    /// The app, by the name it is registered under
    const APP: &'static str;
}

/// What an app read or worked out, in its memory until it is no longer so:
/// `Sitting::kept` fills it, `clear` empties it
pub struct Kept<V> {
    v: Option<V>,
    // since when it is empty, a number no other has: what a read begun before
    // that gives is not kept, though the app put a new `Kept` in its place
    since: u64,
}

impl<V> Default for Kept<V> {
    fn default() -> Kept<V> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Kept { v: None, since: NEXT.fetch_add(1, Ordering::Relaxed) }
    }
}

impl<V> Kept<V> {
    pub fn get(&self) -> Option<&V> {
        self.v.as_ref()
    }

    pub fn clear(&mut self) {
        *self = Kept::default();
    }
}

trait Kind: Any + Send + Sync {
    fn forget(&self, ended: u64);
}

impl<T: Default + Send + 'static> Kind for Held<T> {
    fn forget(&self, ended: u64) {
        Held::forget(self, ended);
    }
}

/// The sitting a piece of work belongs to
#[derive(Clone)]
pub struct Sitting {
    device: Device,
    number: u64,
}

impl Sitting {
    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Whether it still is the sitting: work asks before each step
    pub fn now(&self) -> bool {
        self.stands().is_some()
    }

    /// Its number while it stands: what `Held` asks for
    pub fn stands(&self) -> Option<u64> {
        self.device.sitting().filter(|n| *n == self.number)
    }

    pub(crate) fn of(device: &Device, number: u64) -> Sitting {
        Sitting { device: device.clone(), number }
    }

    /// `f` with what the app holds of this sitting; None once it is over
    pub fn memory<T: OfSitting, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.memory_of(T::APP, f)
    }

    // the same for what the device itself holds for `app`
    pub(crate) fn memory_of<T: Default + Send + 'static, R>(&self, app: &'static str, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.device.memory.with(app, || self.stands(), f)
    }

    /// What is kept in `slot`, or what `read` gives, then kept. `read` runs
    /// with no memory held. Cleared while it ran: its answer is given, and
    /// not kept, so the next one asks again. Each caller gets a copy: an
    /// `Arc` for what is large
    pub fn kept<T: OfSitting, V: Clone>(&self, slot: impl Fn(&mut T) -> &mut Kept<V>, read: impl FnOnce() -> Result<V, String>) -> Result<V, String> {
        let of = |t: &mut T| (slot(t).v.clone(), slot(t).since);
        let (kept, since) = self.memory(of).ok_or("locked")?;
        if let Some(v) = kept {
            return Ok(v);
        }
        let v = read()?;
        let keep = |t: &mut T| {
            let k = slot(t);
            if k.since == since {
                k.v = Some(v.clone());
            }
        };
        self.memory(keep).ok_or("locked")?;
        Ok(v)
    }
}

/// What the apps hold of a sitting, by app and kind
#[derive(Default)]
pub(crate) struct Memory(Mutex<Kinds>);
type Kinds = BTreeMap<(&'static str, TypeId), Arc<dyn Kind>>;

impl Memory {
    fn kinds(&self) -> std::sync::MutexGuard<'_, Kinds> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with<T: Default + Send + 'static, R>(&self, app: &'static str, still: impl Fn() -> Option<u64>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        // not even made for one whose sitting is over
        still()?;
        let kind = self.kinds().entry((app, TypeId::of::<T>())).or_insert_with(|| Arc::new(Held::<T>::default())).clone();
        let Ok(kind) = (kind as Arc<dyn Any + Send + Sync>).downcast::<Held<T>>() else { unreachable!("kept by its type") };
        kind.with(still, f)
    }

    pub(crate) fn apps(&self) -> std::collections::BTreeSet<&'static str> {
        self.kinds().keys().map(|(a, _)| *a).collect()
    }

    /// All that `app` held of the sitting `ended`, and of those before, is
    /// dropped when this returns
    pub(crate) fn forget(&self, app: &str, ended: u64) {
        let of: Vec<_> = self.kinds().iter().filter(|((a, _), _)| *a == app).map(|(_, k)| k.clone()).collect();
        for k in of {
            k.forget(ended);
        }
    }
}

impl Device {
    /// The sitting now; None while locked
    pub fn this_sitting(&self) -> Option<Sitting> {
        Some(Sitting { number: self.sitting()?, device: self.clone() })
    }

    /// What `call` answers, if it began and ends in one sitting: a lock
    /// while it ran (and an unlock after) takes the answer away. What it
    /// already did stays done
    pub fn in_one_sitting<T>(&self, call: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let began = self.sitting();
        let answer = call();
        if began.is_none() || self.sitting() != began {
            return Err("locked".into());
        }
        answer
    }

    /// Work of the service `name` behind the window, on a thread of its own,
    /// for this sitting: not begun while locked. If the sitting ended while
    /// it ran, the service forgets once more after it. Whether it began
    pub fn behind(&self, name: &'static str, f: impl FnOnce(&Sitting) + Send + 'static) -> bool {
        match self.this_sitting() {
            Some(s) => crate::hooks::behind(name, s, f),
            None => false,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::{alone, PIN};
    use commonty_app_core::lock::Why;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn an_answer_is_given_only_in_the_sitting_it_was_asked_in() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        let ask = |meanwhile: &dyn Fn()| d.in_one_sitting(|| {
            meanwhile();
            Ok("content")
        });
        assert_eq!(ask(&|| ()), Err("locked".into()), "never unlocked");
        d.unlock(Some(PIN)).unwrap();
        assert_eq!(ask(&|| ()), Ok("content"));
        assert_eq!(ask(&|| d.lock(Why::Asked)), Err("locked".into()), "locked while it ran");
        d.unlock(Some(PIN)).unwrap();
        let again = || {
            d.lock(Why::Asked);
            d.unlock(Some(PIN)).unwrap();
        };
        assert_eq!(ask(&again), Err("locked".into()), "another sitting by the time it answers");
        assert_eq!(d.in_one_sitting(|| Err::<(), _>("no such thing".into())), Err("no such thing".into()));
    }

    // an app that never told the device anything of itself
    #[derive(Default)]
    struct Words(Vec<u8>, Option<Arc<()>>);
    impl OfSitting for Words {
        const APP: &'static str = "tells-nothing";
    }
    #[test]
    fn what_an_app_holds_is_dropped_by_the_lock_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        assert!(d.this_sitting().is_none());
        d.unlock(Some(PIN)).unwrap();
        let (s, held) = (d.this_sitting().unwrap(), Arc::new(()));
        s.memory(|w: &mut Words| w.1 = Some(held.clone())).unwrap();
        assert_eq!(Arc::strong_count(&held), 2);
        d.lock(Why::Asked);
        assert_eq!(Arc::strong_count(&held), 1, "still in memory after the lock");
        assert!(s.memory(|_: &mut Words| ()).is_none());
        // the last sitting's work writes nothing into this one
        d.unlock(Some(PIN)).unwrap();
        assert!(s.memory(|w: &mut Words| w.0.push(1)).is_none());
        let now = d.this_sitting().unwrap();
        assert_eq!(now.memory(|w: &mut Words| (w.0.len(), w.1.is_some())), Some((0, false)));
        d.lock(Why::Asked);
    }

    // what was read before a clear is never kept after it
    #[test]
    fn what_was_cleared_while_it_was_read_is_read_again() {
        #[derive(Default)]
        struct Shown(Kept<u32>, BTreeMap<u8, Kept<u32>>);
        impl OfSitting for Shown {
            const APP: &'static str = "keeps-what-it-read";
        }
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let s = d.this_sitting().unwrap();
        let ask = |read: &dyn Fn() -> Result<u32, String>| s.kept(|t: &mut Shown| &mut t.0, read);
        assert_eq!(ask(&|| Err("no box".into())), Err("no box".into()));
        let old = ask(&|| {
            s.memory(|t: &mut Shown| t.0.clear()).unwrap();
            Ok(1)
        });
        assert_eq!(old, Ok(1));
        assert_eq!(ask(&|| Ok(2)), Ok(2), "the one from before the clear was kept");
        assert_eq!(ask(&|| panic!("read again")), Ok(2));
        // one of many, all of them let go by the app's own map
        let one = |read: &dyn Fn() -> Result<u32, String>| s.kept(|t: &mut Shown| t.1.entry(7).or_default(), read);
        let old = one(&|| {
            s.memory(|t: &mut Shown| t.1.clear()).unwrap();
            Ok(1)
        });
        assert_eq!((old, one(&|| Ok(2)), one(&|| Ok(3))), (Ok(1), Ok(2), Ok(2)));
        // locked while it was read
        s.memory(|t: &mut Shown| t.0.clear()).unwrap();
        let locked = ask(&|| {
            d.lock(Why::Asked);
            Ok(3)
        });
        assert_eq!(locked, Err("locked".into()));
        d.unlock(Some(PIN)).unwrap();
        let now = d.this_sitting().unwrap();
        assert_eq!(now.memory(|t: &mut Shown| t.0.get().copied()), Some(None));
        d.lock(Why::Asked);
    }

    // what takes long to drop is waited for
    #[test]
    fn the_lock_waits_until_it_is_dropped() {
        #[derive(Default)]
        struct Slow(Option<Arc<AtomicBool>>);
        impl OfSitting for Slow {
            const APP: &'static str = "slow-to-drop";
        }
        impl Drop for Slow {
            fn drop(&mut self) {
                if let Some(gone) = &self.0 {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    gone.store(true, Ordering::SeqCst);
                }
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let gone = Arc::new(AtomicBool::new(false));
        d.this_sitting().unwrap().memory(|s: &mut Slow| s.0 = Some(gone.clone())).unwrap();
        d.lock(Why::Asked);
        assert!(gone.load(Ordering::SeqCst));
    }
}
