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
use std::sync::{Arc, Mutex};

/// One kind of thing an app holds of a sitting. The device keeps one for
/// each app that asks for it, made when it is first asked for, and drops it
/// at the lock
pub trait OfSitting: Default + Send + 'static {
    /// The app, by the name it is registered under
    const APP: &'static str;
}

trait Kind: Any + Send + Sync {
    fn forget(&self, ended: u64);
}

impl<T: OfSitting> Kind for Held<T> {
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
        self.device.memory.with(|| self.stands(), f)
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

    fn with<T: OfSitting, R>(&self, still: impl Fn() -> Option<u64>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        // not even made for one whose sitting is over
        still()?;
        let kind = self.kinds().entry((T::APP, TypeId::of::<T>())).or_insert_with(|| Arc::new(Held::<T>::default())).clone();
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
    use std::sync::atomic::{AtomicBool, Ordering};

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
