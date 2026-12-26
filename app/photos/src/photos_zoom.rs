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
    /// `still` says whether it may be shown, and is asked once it is here:
    /// what forbids it (Hidden closing) may have come, and cleared, before
    /// this began. Forbidden after that, `clear` finds it here.
    pub fn of(&self, id: &Id, make: impl FnOnce() -> Result<T, String>, still: impl FnOnce() -> bool) -> Result<Arc<T>, String> {
        let t = self.one(id, make)?;
        if still() { return Ok(t); }
        self.leave(id);
        Err("no longer shown".into())
    }

    // held already, or made by one of those asking
    fn one(&self, id: &Id, make: impl FnOnce() -> Result<T, String>) -> Result<Arc<T>, String> {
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
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    // Decodes that end only when told to: how many have begun, and how many
    // may end. Nothing here goes by the clock: a wait ends with what it waits
    // for, and one that never comes fails the test instead of hanging it
    const NEVER: Duration = Duration::from_secs(60);
    #[derive(Default)]
    struct Makes { n: Mutex<(usize, usize)>, moved: Condvar }
    impl Makes {
        fn until(&self, what: &str, ready: impl Fn(&(usize, usize)) -> bool) {
            let (n, out) = self.moved.wait_timeout_while(self.n.lock().unwrap(), NEVER, |n| !ready(n)).unwrap();
            drop(n);
            assert!(!out.timed_out(), "never came: {what}");
        }
        fn one(&self) -> Result<u32, String> {
            let mine = { let mut n = self.n.lock().unwrap(); n.0 += 1; n.0 };
            self.moved.notify_all();
            self.until("the word to end", |n| n.1 >= mine);
            Ok(7)
        }
        fn begun(&self, many: usize) { self.until("a decode's beginning", |n| n.0 >= many); }
        fn end(&self, many: usize) { self.n.lock().unwrap().1 = many; self.moved.notify_all(); }
        fn all(&self) -> usize { self.n.lock().unwrap().0 }
    }

    // `many` have asked for this one and not been answered yet
    fn asked<T>(z: &Zoomed<T>, id: u8, many: usize) {
        let start = std::time::Instant::now();
        while z.at().making.get(&[id; 32]).map_or(0, |g| Arc::strong_count(g) - 1) < many {
            assert!(start.elapsed() < NEVER, "never came: {many} asking at once");
            std::thread::yield_now();
        }
    }
    fn yes() -> bool { true }

    #[test]
    fn zoomed_and_picking_a_colour_at_once_decode_the_photo_once() {
        let (z, m) = (Zoomed::default(), Makes::default());
        std::thread::scope(|s| {
            for _ in 0..3 { s.spawn(|| assert_eq!(*z.of(&[1; 32], || m.one(), yes).unwrap(), 7)); }
            asked(&z, 1, 3);
            m.end(9);
        });
        assert_eq!(m.all(), 1, "decoded more than once");
        assert!(z.at().making.is_empty(), "a gate left behind");
        assert!(z.held(&[1; 32]).is_some() && z.held(&[2; 32]).is_none());
        z.leave(&[2; 32]);
        assert!(z.held(&[1; 32]).is_some());
        z.leave(&[1; 32]);
        assert!(z.held(&[1; 32]).is_none());
    }

    #[test]
    fn left_and_opened_again_before_it_is_there_is_one_decode_still() {
        let (z, m) = (Zoomed::default(), Makes::default());
        std::thread::scope(|s| {
            s.spawn(|| { let _ = z.of(&[1; 32], || m.one(), yes); });
            m.begun(1);
            z.leave(&[1; 32]);
            s.spawn(|| assert_eq!(*z.of(&[1; 32], || m.one(), yes).unwrap(), 7));
            asked(&z, 1, 2);
            m.end(9);
        });
        assert_eq!(m.all(), 1, "decoded more than once");
        assert!(z.held(&[1; 32]).is_some());
        // one that failed is tried again
        assert!(z.of(&[4; 32], || Err("no box".into()), yes).is_err());
        assert_eq!(*z.of(&[4; 32], || m.one(), yes).unwrap(), 7);
    }

    #[test]
    fn left_while_it_is_made_it_is_not_kept() {
        let (z, m) = (Zoomed::default(), Makes::default());
        // everything let go, and nobody comes back
        std::thread::scope(|s| {
            s.spawn(|| assert!(z.of(&[3; 32], || m.one(), yes).is_err()));
            m.begun(1);
            z.clear();
            m.end(1);
        });
        assert!(z.held(&[3; 32]).is_none());
        // left, opened again and left again: neither keeps it, nor begins another
        std::thread::scope(|s| {
            s.spawn(|| assert!(z.of(&[3; 32], || m.one(), yes).is_err()));
            m.begun(2);
            z.leave(&[3; 32]);
            s.spawn(|| assert!(z.of(&[3; 32], || m.one(), yes).is_err()));
            asked(&z, 3, 2);
            z.leave(&[3; 32]);
            m.end(2);
        });
        assert!(z.held(&[3; 32]).is_none() && m.all() == 2);
        // another photo shown meanwhile, there first: it stays, alone
        std::thread::scope(|s| {
            s.spawn(|| assert!(z.of(&[3; 32], || m.one(), yes).is_err()));
            m.begun(3);
            assert_eq!(*z.of(&[5; 32], || Ok(8), yes).unwrap(), 8);
            m.end(3);
        });
        assert!(z.held(&[3; 32]).is_none() && z.held(&[5; 32]).is_some());
        assert!(z.at().making.is_empty(), "a gate left behind");
    }

    #[test]
    fn forbidden_before_it_began_it_is_not_kept() {
        let z = Zoomed::default();
        z.clear();
        assert!(z.of(&[1; 32], || Ok(7), || false).is_err());
        assert!(z.held(&[1; 32]).is_none());
        // asked only once it is here, so that a clear after the answer finds it
        assert!(z.of(&[1; 32], || Ok(7), || z.held(&[1; 32]).is_some()).is_ok());
        // here already, and forbidden now
        assert!(z.of(&[1; 32], || Ok(7), || false).is_err());
        assert!(z.held(&[1; 32]).is_none());
    }
}
