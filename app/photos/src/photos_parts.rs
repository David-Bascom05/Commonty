//! What a part of Photos holds in memory while the library is open
//! (docs/design/photos-after-change.md): one place, each part's by its own
//! type, so that a part needs no field in `Opened` and none outlives a lock.
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// A part's own. Nothing here has a default: each says what goes and when.
pub(crate) trait Part: Any + Send + Sync {
    /// The device locked: all of it goes, whoever still holds this
    fn locked(&self);
    /// Hidden was closed: what may be of a hidden photo goes
    fn hidden_closed(&self);
    /// Whether it holds anything of this photo: asked, with Hidden closed, by
    /// the test of every way to hide one (photos_after_tests.rs)
    #[cfg(test)]
    fn holds(&self, id: &[u8; 32]) -> bool;
}

#[derive(Default)]
pub(crate) struct OfParts(Mutex<HashMap<TypeId, Arc<dyn Part>>>);

impl OfParts {
    /// This part's, made when it is first asked for.
    pub fn of<T: Part + Default>(&self) -> Arc<T> {
        let one = self.0.lock().unwrap_or_else(PoisonError::into_inner).entry(TypeId::of::<T>()).or_insert_with(|| Arc::new(T::default())).clone();
        let any: Arc<dyn Any + Send + Sync> = one;
        any.downcast().unwrap_or_else(|_| unreachable!("kept by its type"))
    }
    // (let go first: a part may ask for another's)
    fn all(&self) -> Vec<Arc<dyn Part>> { self.0.lock().unwrap_or_else(PoisonError::into_inner).values().cloned().collect() }
    pub fn locked(&self) { for p in self.all() { p.locked(); } }
    pub fn hidden_closed(&self) { for p in self.all() { p.hidden_closed(); } }
    #[cfg(test)]
    pub fn holds(&self, id: &[u8; 32]) -> bool { self.all().iter().any(|p| p.holds(id)) }
}
