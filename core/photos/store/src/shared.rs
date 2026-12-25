//! The open library, read by the window and changed by everything else. A
//! read is the library as it stands, held by nobody: a picture coming from a
//! slow box keeps no change waiting. A change is made on a copy of the
//! records (the caches are shared), storage's answers and all, and put in
//! place once it is made: until then every read has the library before it,
//! so a refresh from a slow box keeps no picture waiting either.
use crate::Photos;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

pub struct Shared {
    // held only to copy or replace the Arc
    now: RwLock<Arc<Photos>>,
    changing: Mutex<()>,
}

/// One change under way: the only one, put in place as it is let go.
pub struct Change<'a> {
    of: &'a Shared,
    // there until it is let go
    next: Option<Photos>,
    _one: MutexGuard<'a, ()>,
}

impl Shared {
    pub fn new(p: Photos) -> Shared { Shared { now: RwLock::new(Arc::new(p)), changing: Mutex::new(()) } }

    pub fn read(&self) -> Arc<Photos> { self.now.read().unwrap_or_else(|e| e.into_inner()).clone() }

    /// Waits for the change under way, never for a read.
    pub fn write(&self) -> Change<'_> {
        let one = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = self.read().as_ref().clone();
        next.turn += 1;
        Change { of: self, next: Some(next), _one: one }
    }
}

impl Deref for Change<'_> {
    type Target = Photos;
    fn deref(&self) -> &Photos { self.next.as_ref().expect("a change is held until it is let go") }
}
impl DerefMut for Change<'_> {
    fn deref_mut(&mut self) -> &mut Photos { self.next.as_mut().expect("a change is held until it is let go") }
}
impl Drop for Change<'_> {
    fn drop(&mut self) {
        // one that failed halfway in a panic is nobody's library
        if std::thread::panicking() { return; }
        if let Some(next) = self.next.take() { *self.of.now.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(next); }
    }
}
