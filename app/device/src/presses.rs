//! What mails' notices on a phone were pressed for, each kept until it is
//! done: any number can come before the app asks, and a lock can take away
//! the answer to who asks. In memory, a few minutes at most
use commonty_app_core::commands::Noted;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// a press older than this does nothing any more
const MOST: Duration = Duration::from_secs(10 * 60);
const MANY: usize = 100;

/// Pressed for the window: to open a message, archive or answer it
pub static OPENED: Presses = Presses::new();
/// Archive, pressed while the app was unlocked off the screen
pub static ARCHIVED: Presses = Presses::new();

pub struct Presses(Mutex<Vec<(Noted, Instant)>>);

impl Presses {
    pub const fn new() -> Self {
        Presses(Mutex::new(Vec::new()))
    }

    fn list(&self) -> MutexGuard<'_, Vec<(Noted, Instant)>> {
        let mut l = self.0.lock().unwrap_or_else(|e| e.into_inner());
        l.retain(|(_, at)| at.elapsed() <= MOST);
        l
    }

    /// Pressed so long ago. The same one again is one
    pub fn add(&self, note: Noted, ago: Duration) {
        let Some(at) = Instant::now().checked_sub(ago) else { return };
        let mut l = self.list();
        if l.len() < MANY && !l.iter().any(|(n, _)| *n == note) {
            l.push((note, at));
        }
    }

    /// The one that waits longest. It stays until `done`
    pub fn first(&self) -> Option<Noted> {
        self.list().first().map(|(n, _)| n.clone())
    }

    pub fn done(&self, note: &Noted) {
        self.list().retain(|(n, _)| n != note);
    }
}

impl Default for Presses {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, act: &str) -> Noted {
        Noted { id: id.repeat(16), act: act.into() }
    }

    #[test]
    fn each_press_waits_until_it_is_done() {
        let p = Presses::new();
        let (a, b, c) = (note("aa", "archive"), note("bb", "archive"), note("cc", "open"));
        for n in [&a, &b, &a] {
            p.add(n.clone(), Duration::ZERO);
        }
        assert_eq!((p.first(), p.first()), (Some(a.clone()), Some(a.clone())), "asked again, it is there still");
        // one pressed while the first is being done
        p.add(c.clone(), Duration::ZERO);
        p.done(&a);
        assert_eq!(p.first(), Some(b.clone()));
        p.done(&a);
        p.done(&note("bb", "open"));
        assert_eq!(p.first(), Some(b.clone()), "only the one that was done goes");
        p.done(&b);
        assert_eq!(p.first(), Some(c.clone()));
        p.done(&c);
        assert_eq!(p.first(), None);
    }

    #[test]
    fn an_old_press_does_nothing() {
        let p = Presses::new();
        p.add(note("aa", "archive"), MOST);
        p.add(note("bb", "archive"), Duration::from_secs(1));
        assert_eq!(p.first(), Some(note("bb", "archive")));
    }
}
