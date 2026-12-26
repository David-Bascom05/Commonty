//! The one photo the window is zoomed into or picks a colour from, its
//! original decoded once (render's Deep: 200 MB for 50 megapixels) however
//! many ask for it at the same time
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

type Id = [u8; 32];

pub struct Zoomed<T>(Mutex<At<T>>);
// never held while an original is read, so leaving it never waits for a box
struct At<T> { id: Option<Id>, held: Option<Arc<T>>, making: HashMap<Id, Arc<Mutex<()>>> }

impl<T> Default for Zoomed<T> {
    fn default() -> Self { Zoomed(Mutex::new(At { id: None, held: None, making: HashMap::new() })) }
}

impl<T> Zoomed<T> {
    fn at(&self) -> MutexGuard<'_, At<T>> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }

    /// This photo's, made now if it is not here; it is the one shown from now
    /// on. Asked for while it is being made, the same one is waited for.
    pub fn of(&self, id: &Id, make: impl FnOnce() -> Result<T, String>) -> Result<Arc<T>, String> {
        let gate = {
            let mut at = self.at();
            // the last one's memory goes before this one's is taken
            if at.id != Some(*id) { at.id = Some(*id); at.held = None; }
            if let Some(t) = &at.held { return Ok(t.clone()); }
            at.making.entry(*id).or_default().clone()
        };
        let made = {
            let _one = gate.lock().unwrap_or_else(|e| e.into_inner());
            self.made(id, make)
        };
        // the last one out takes the gate away (the map's and this one's)
        let mut at = self.at();
        if Arc::strong_count(&gate) == 2 { at.making.remove(id); }
        made
    }

    fn made(&self, id: &Id, make: impl FnOnce() -> Result<T, String>) -> Result<Arc<T>, String> {
        let left = || Err("no longer shown".to_string());
        {
            let at = self.at();
            if at.id != Some(*id) { return left(); }
            if let Some(t) = &at.held { return Ok(t.clone()); }
        }
        let made = Arc::new(make()?);
        let mut at = self.at();
        // left meanwhile, or Hidden closed: nothing is kept
        if at.id != Some(*id) { return left(); }
        at.held = Some(made.clone());
        Ok(made)
    }

    /// What is here of this photo
    pub fn held(&self, id: &Id) -> Option<Arc<T>> {
        let at = self.at();
        at.held.clone().filter(|_| at.id == Some(*id))
    }

    /// Left, or another photo shown: its memory is let go
    pub fn leave(&self, id: &Id) {
        let mut at = self.at();
        if at.id == Some(*id) { at.id = None; at.held = None; }
    }

    /// Whichever it is, let go
    pub fn clear(&self) {
        let mut at = self.at();
        at.id = None;
        at.held = None;
    }
}

#[cfg(test)]
mod tests {
    use super::Zoomed;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    // how many are being made now, the most there ever were, and all of them
    #[derive(Default)]
    struct Makes { now: AtomicUsize, most: AtomicUsize, all: AtomicUsize }
    impl Makes {
        fn one(&self) -> Result<u32, String> {
            self.most.fetch_max(self.now.fetch_add(1, SeqCst) + 1, SeqCst);
            self.all.fetch_add(1, SeqCst);
            std::thread::sleep(Duration::from_millis(100));
            self.now.fetch_sub(1, SeqCst);
            Ok(7)
        }
    }

    #[test]
    fn zoomed_and_picking_a_colour_at_once_decode_the_photo_once() {
        let (z, m) = (Zoomed::default(), Makes::default());
        std::thread::scope(|s| for _ in 0..3 { s.spawn(|| assert_eq!(*z.of(&[1; 32], || m.one()).unwrap(), 7)); });
        assert_eq!(m.all.load(SeqCst), 1, "decoded more than once");
        assert!(z.at().making.is_empty(), "a gate left behind");
        assert!(z.held(&[1; 32]).is_some() && z.held(&[2; 32]).is_none());
        z.leave(&[2; 32]);
        assert!(z.held(&[1; 32]).is_some());
        z.leave(&[1; 32]);
        assert!(z.held(&[1; 32]).is_none());
    }

    // by what has happened, never by the clock: a busy machine may give a
    // thread its turn much later
    #[test]
    fn left_and_opened_again_before_it_is_there_is_one_decode_still() {
        let (z, makes) = (Zoomed::default(), Makes::default());
        let m = &makes;
        let (began, begun) = channel();
        let (go, wait) = channel::<()>();
        std::thread::scope(|s| {
            s.spawn(|| { let _ = z.of(&[1; 32], move || { began.send(()).unwrap(); wait.recv().unwrap(); m.one() }); });
            begun.recv().unwrap();
            z.leave(&[1; 32]);
            let again = s.spawn(|| *z.of(&[1; 32], || m.one()).unwrap());
            while z.at().id != Some([1; 32]) { std::thread::yield_now(); }
            go.send(()).unwrap();
            assert_eq!(again.join().unwrap(), 7);
        });
        assert_eq!(m.most.load(SeqCst), 1, "two at a time");
        assert_eq!(m.all.load(SeqCst), 1, "decoded more than once");
        // left and not opened again: not kept
        let (began, begun) = channel();
        let (go, wait) = channel::<()>();
        std::thread::scope(|s| {
            z.clear();
            let left = s.spawn(|| z.of(&[3; 32], move || { began.send(()).unwrap(); wait.recv().unwrap(); m.one() }).is_err());
            begun.recv().unwrap();
            z.clear();
            go.send(()).unwrap();
            assert!(left.join().unwrap());
        });
        assert!(z.held(&[3; 32]).is_none());
        // one that failed is tried again
        assert!(z.of(&[4; 32], || Err("no box".into())).is_err());
        assert_eq!(*z.of(&[4; 32], || m.one()).unwrap(), 7);
    }
}
