//! A sync's hold on the store. An app may share the store with its sync: the
//! hold is let go around every call to a box, so that the app reads and writes
//! while the network is waited for. What a sync had read before such a call may
//! have been written on since, never by another sync.
use crate::store::Store;
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard};

enum Hold<'a> {
    /// the store is the sync's alone
    Own(&'a mut Store),
    Shared(&'a Mutex<Store>, Option<MutexGuard<'a, Store>>),
}

pub(crate) struct Syncing<'a> {
    hold: Hold<'a>,
}

fn lock(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(|e| e.into_inner())
}

impl<'a> Syncing<'a> {
    pub(crate) fn own(store: &'a mut Store) -> Syncing<'a> {
        Syncing::of(Hold::Own(store))
    }

    pub(crate) fn shared(store: &'a Mutex<Store>) -> Syncing<'a> {
        Syncing::of(Hold::Shared(store, Some(lock(store))))
    }

    fn of(hold: Hold<'a>) -> Syncing<'a> {
        let mut syncing = Syncing { hold };
        syncing.syncing = true;
        syncing
    }

    /// Waits for `f`, a call to a box, without the store
    pub(crate) fn away<T>(&mut self, f: impl FnOnce() -> T) -> T {
        match &mut self.hold {
            Hold::Shared(store, held) => {
                let store = *store;
                *held = None;
                let out = f();
                *held = Some(lock(store));
                out
            }
            Hold::Own(_) => f(),
        }
    }
}

// held from the start to the end but for the call in `away`, which borrows
// all of it: nothing can reach in meanwhile
impl Deref for Syncing<'_> {
    type Target = Store;
    fn deref(&self) -> &Store {
        match &self.hold {
            Hold::Own(store) => store,
            Hold::Shared(_, held) => held.as_ref().unwrap_or_else(|| unreachable!("the store is held between calls")),
        }
    }
}

impl DerefMut for Syncing<'_> {
    fn deref_mut(&mut self) -> &mut Store {
        match &mut self.hold {
            Hold::Own(store) => store,
            Hold::Shared(_, held) => held.as_mut().unwrap_or_else(|| unreachable!("the store is held between calls")),
        }
    }
}

impl Drop for Syncing<'_> {
    fn drop(&mut self) {
        // a call that panicked left it let go of: panicking here again would
        // take the whole app down
        if let Hold::Shared(store, held @ None) = &mut self.hold {
            *held = Some(lock(store));
        }
        self.syncing = false;
    }
}
