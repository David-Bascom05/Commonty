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

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct One(Mutex<Vec<[u8; 32]>>);
    #[derive(Default)]
    struct Other(Mutex<Vec<[u8; 32]>>);
    impl Part for One {
        fn locked(&self) { self.0.lock().unwrap().clear(); }
        fn hidden_closed(&self) {}
        fn holds(&self, id: &[u8; 32]) -> bool { self.0.lock().unwrap().contains(id) }
    }
    impl Part for Other {
        fn locked(&self) { self.0.lock().unwrap().clear(); }
        fn hidden_closed(&self) { self.locked(); }
        fn holds(&self, id: &[u8; 32]) -> bool { self.0.lock().unwrap().contains(id) }
    }

    #[test]
    fn each_part_has_its_own_and_lets_it_go_when_it_says() {
        let p = OfParts::default();
        p.of::<One>().0.lock().unwrap().push([1; 32]);
        p.of::<Other>().0.lock().unwrap().push([2; 32]);
        assert!(p.holds(&[1; 32]) && p.holds(&[2; 32]) && !p.holds(&[3; 32]));
        p.hidden_closed();
        assert!(p.holds(&[1; 32]) && !p.holds(&[2; 32]));
        p.locked();
        assert!(!p.holds(&[1; 32]));
    }
}
