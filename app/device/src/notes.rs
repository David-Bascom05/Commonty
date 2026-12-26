//! Notifications (docs/design/notifications.md): the one way an app says
//! something to the person outside its own screens. Said here, shown by the
//! shell's board (app/shared/notify)
use crate::device::Device;
use commonty_shared_notify::Note;
use serde_json::Value;
use std::sync::atomic::Ordering;

impl Device {
    /// Says `notes`, from any thread, never waiting. One that is turned off
    /// (its app, or its kind), or whose app the person is looking at, is not
    /// said; nor is any while the app is locked
    pub fn say(&self, notes: Vec<Note>) {
        let Some(sitting) = self.sitting() else { return };
        let Some(board) = self.notes.get() else { return };
        let looked_at = self.looked_at();
        let settings = self.settings();
        let said: Vec<Note> =
            notes.into_iter().filter(|n| self.app_on(n.app) && settings.says(n.app, n.kind) && looked_at.as_deref() != Some(n.app)).collect();
        if said.is_empty() {
            return;
        }
        board.say(said, self.locks_with_computer.load(Ordering::SeqCst));
        // locked meanwhile: what was shown after the lock took them away goes too
        if self.sitting() != Some(sitting) {
            self.notes_at_lock();
        }
    }

    /// The time on the person's own clock, in seconds: which day it is for
    /// them. None before the window has said how far it is from UTC
    pub fn local_now(&self) -> Option<i64> {
        let ahead = self.clock_ahead.load(Ordering::SeqCst);
        (ahead != i32::MIN).then(|| crate::device::now() as i64 + i64::from(ahead))
    }

    /// Takes away what was said of `ids`: answered elsewhere, or taken back
    pub fn unsay(&self, app: &str, ids: &[String]) {
        if let Some(board) = self.notes.get() {
            board.unsay(app, ids);
        }
    }

    // the app on the screen, while the window is in front
    fn looked_at(&self) -> Option<String> {
        #[cfg(target_os = "android")]
        let front = crate::android::in_front();
        #[cfg(not(target_os = "android"))]
        let front = self.in_front.load(Ordering::SeqCst);
        front.then(|| self.on_screen.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// A computer's notifications go when the app locks: its list would say
    /// their words to whoever sits there. A phone's stay, their words behind
    /// the phone's own lock, as a preview's are
    pub(crate) fn notes_at_lock(&self) {
        if !cfg!(target_os = "android") {
            if let Some(board) = self.notes.get() {
                board.clear();
            }
        }
    }

    /// The window's side: which app it shows, and what a press opens
    pub fn notices(&self, action: &Value) -> Result<Value, String> {
        self.unlocked_here()?;
        match action["do"].as_str() {
            Some("screen") => {
                let app = action["app"].as_str().filter(|a| a.len() <= 40).ok_or("which app?")?;
                if let Some(m) = action["ahead"].as_i64().filter(|m| m.abs() <= 24 * 60) {
                    self.clock_ahead.store(m as i32 * 60, Ordering::SeqCst);
                }
                *self.on_screen.lock().unwrap_or_else(|e| e.into_inner()) = app.into();
                if let Some(board) = self.notes.get() {
                    board.seen(app);
                }
                Ok(Value::Null)
            }
            Some("pressed") => {
                let Some(board) = self.notes.get() else { return Ok(Value::Null) };
                #[cfg(target_os = "android")]
                if let Some(key) = crate::android::note_pressed() {
                    board.press(&key);
                }
                Ok(board.take_pressed().unwrap_or(Value::Null))
            }
            _ => Err("screen or pressed".into()),
        }
    }
}

/// A phone's notifications, through its bridge (Phone.kt)
#[cfg(target_os = "android")]
pub struct Phone;

#[cfg(target_os = "android")]
impl commonty_shared_notify::System for Phone {
    fn show(&mut self, n: &commonty_shared_notify::Shown) {
        crate::android::note(&serde_json::json!({ "key": n.key, "app": n.app, "name": n.name, "title": n.title, "text": n.text }));
    }
    fn take(&mut self, keys: &[String]) {
        crate::android::notes_taken(&serde_json::json!(keys));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_shared_notify::{Board, Shown, System};
    use serde_json::json;
    use std::sync::mpsc;
    use std::time::Duration;

    struct Screen(mpsc::Sender<Result<Shown, Vec<String>>>);
    impl System for Screen {
        fn show(&mut self, n: &Shown) {
            self.0.send(Ok(n.clone())).unwrap();
        }
        fn take(&mut self, keys: &[String]) {
            self.0.send(Err(keys.to_vec())).unwrap();
        }
    }

    fn note(app: &'static str, kind: &'static str) -> Note {
        Note { app, kind, id: kind.into(), title: "Ann".into(), text: "Fix the gate".into(), place: json!({ "place": { "kind": "issue" } }) }
    }

    #[test]
    fn a_note_is_said_when_wanted_and_not_looked_at_and_none_outlives_a_lock() {
        let dir = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(dir.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let (tx, rx) = mpsc::channel();
        assert!(d.notes.set(Board::new(move || Some(Box::new(Screen(tx))))).is_ok());
        d.locks_with_computer.store(true, Ordering::SeqCst);
        let none = || rx.recv_timeout(Duration::from_millis(60)).is_err();
        let shown = || rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();

        d.in_front.store(true, Ordering::SeqCst);
        d.notices(&json!({ "do": "screen", "app": "projects" })).unwrap();
        d.say(vec![note("projects", "assigned"), note("git", "review")]);
        assert_eq!(shown().app, "git");
        assert!(none(), "said over its own page");

        // the same page, behind another window
        d.in_front.store(false, Ordering::SeqCst);
        d.say(vec![note("projects", "assigned")]);
        let s = shown();
        assert_eq!((s.app, s.text.as_str()), ("projects", "Fix the gate"));

        d.set_setting("notes", &json!({ "projects:assigned": false })).unwrap();
        d.say(vec![note("projects", "assigned"), note("projects", "due")]);
        shown();
        assert!(none(), "a kind turned off is said");
        d.set_setting("notes", &json!({ "projects": false })).unwrap();
        d.say(vec![note("projects", "due")]);
        assert!(none(), "an app turned off says something");

        assert!(d.notes.get().unwrap().press(&s.key));
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap_err().contains(&s.key), "still shown after the lock");
        d.say(vec![note("git", "review")]);
        assert!(none(), "said while locked");
        assert!(d.notices(&json!({ "do": "pressed" })).is_err(), "answered while locked");
    }

    #[test]
    fn a_computer_that_does_not_lock_the_app_is_shown_no_words() {
        let dir = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(dir.path());
        d.unlock(Some(crate::testing::PIN)).unwrap();
        let (tx, rx) = mpsc::channel();
        assert!(d.notes.set(Board::new(move || Some(Box::new(Screen(tx))))).is_ok());
        d.in_front.store(false, Ordering::SeqCst);
        d.say(vec![note("projects", "assigned")]);
        let s = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        assert_eq!((s.title.as_str(), s.text.as_str()), ("Projects", "Something new"));
    }
}
