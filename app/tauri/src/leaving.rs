//! Closing, quitting or locking: the window hands over what was typed last.
//! A lock waits HAND_OVER for that at most, and one that comes by itself then
//! locks, whatever the window holds or answers. Closing, quitting and a lock
//! the person asks for ask first while it holds something that could not be
//! saved, or that is not done yet (a change in Files: it is waited for,
//! BEFORE_QUESTION at most). Asked for again while that question is open, it
//! goes ahead: a window that answers nothing never keeps the app open, nor
//! open to others
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};
use tauri::Manager;

/// The most a lock waits for the window
pub const HAND_OVER: Duration = Duration::from_millis(300);
#[cfg(any(desktop, test))]
const BEFORE_QUESTION: Duration = Duration::from_millis(2500);

pub struct Leaving {
    holds: AtomicBool,
    asked: AtomicBool,
    // how often the window has said that all is handed over
    sent: AtomicU64,
    // the person said yes: closed without another question
    #[cfg(desktop)]
    sure: AtomicBool,
}

pub static LEAVING: Leaving = Leaving::new();

impl Leaving {
    const fn new() -> Self {
        Self { holds: AtomicBool::new(false), asked: AtomicBool::new(false), sent: AtomicU64::new(0), #[cfg(desktop)] sure: AtomicBool::new(false) }
    }

    /// What the window says it holds, which also ends a question
    pub fn said(&self, holds: bool) {
        self.holds.store(holds, SeqCst);
        self.asked.store(false, SeqCst);
    }

    /// All that was typed is handed over, but for what it still holds
    pub fn sent(&self, holds: bool) {
        self.holds.store(holds, SeqCst);
        self.sent.fetch_add(1, SeqCst);
    }

    /// The person's yes to closing without it
    #[cfg(desktop)]
    pub fn yes(&self) {
        self.sure.store(true, SeqCst);
    }

    #[cfg(desktop)]
    pub fn holds(&self) -> bool {
        self.holds.load(SeqCst)
    }

    // `ask` asks the window, which answers with `sent`: true once it has,
    // false when `most` has passed
    fn hand_over(&self, most: Duration, ask: impl FnOnce()) -> bool {
        self.wait(|| most, ask)
    }

    // `most` as it is at each look
    fn wait(&self, most: impl Fn() -> Duration, ask: impl FnOnce()) -> bool {
        let before = self.sent.load(SeqCst);
        let began = Instant::now();
        ask();
        while self.sent.load(SeqCst) == before {
            let left = most().saturating_sub(began.elapsed());
            if left.is_zero() {
                return false;
            }
            std::thread::sleep(left.min(Duration::from_millis(5)));
        }
        true
    }

    #[cfg(any(desktop, test))]
    fn asks(&self) -> bool {
        self.holds.load(SeqCst) && !self.asked.swap(true, SeqCst)
    }

    // `ask` asks the window to hand over; then whether the person is asked. A
    // lock waits HAND_OVER, and longer only while the window has said that it
    // holds something: what it said counts, though it has not answered yet
    #[cfg(any(desktop, test))]
    fn asks_first(&self, lock: bool, ask: impl FnOnce()) -> bool {
        self.wait(|| if lock && !self.holds.load(SeqCst) { HAND_OVER } else { BEFORE_QUESTION }, ask);
        self.asks()
    }
}

/// The window saves what was typed last, `most` waited for it. A locked app
/// holds nothing. True once it has answered. Off the main thread, which the
/// window answers on
pub fn hand_over(app: &tauri::AppHandle, most: Duration) -> bool {
    if app.state::<Device>().sitting().is_none() {
        return false;
    }
    let Some(w) = app.get_webview_window("main") else { return false };
    LEAVING.hand_over(most, || ending(&w))
}

fn ending(w: &tauri::WebviewWindow) {
    let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-ending'));");
}

/// A lock that comes by itself, or that the person was asked about:
/// what was typed last is saved, HAND_OVER at most, then it locks. Off the
/// main thread
pub fn lock(app: &tauri::AppHandle, why: Why) {
    hand_over(app, HAND_OVER);
    app.state::<Device>().lock(why);
}

/// Hands over what was typed last, then whether the person is asked first;
/// `what` is "lock", "close" or "quit". Off the main thread
#[cfg(desktop)]
pub fn asks(app: &tauri::AppHandle, what: &str) -> bool {
    let open = app.state::<Device>().sitting().is_some();
    if LEAVING.sure.swap(false, SeqCst) || !open {
        return false;
    }
    let Some(w) = app.get_webview_window("main") else { return false };
    if !LEAVING.asks_first(what == "lock", || ending(&w)) {
        return false;
    }
    crate::background::show(app);
    let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-leaving', {{ detail: {what:?} }}));"));
    true
}

#[cfg(all(test, unix))]
mod tests {
    use super::{Leaving, HAND_OVER};
    use commonty_app_core::{commands::Mail, lock::Why};
    use commonty_app_device::testing::{alone, PIN};
    use commonty_app_mail::mail::MailExt;
    use std::time::{Duration, Instant};

    // typing, and the app locks itself before the pause that saves: the
    // window's last words are there after the unlock
    #[test]
    fn the_last_words_before_a_lock_are_there_after_the_unlock() {
        commonty_app_mail::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let id = "d".repeat(32);
        let save = |body: &str, on: Option<String>| d.mail(&Mail::DraftSave { id: id.clone(), text: serde_json::from_value(serde_json::json!({ "to": "", "subject": "", "body": body, "files": [] })).unwrap(), on });
        let stamp = save("half a", None).unwrap()["stamp"].as_str().map(String::from);
        let (l, answered) = (Leaving::new(), std::sync::atomic::AtomicBool::new(false));
        std::thread::scope(|s| {
            let got = l.hand_over(HAND_OVER, || {
                s.spawn(|| {
                    save("half a sentence", stamp).unwrap();
                    answered.store(true, std::sync::atomic::Ordering::SeqCst);
                    l.sent(false);
                });
            });
            assert!(got && answered.load(std::sync::atomic::Ordering::SeqCst));
        });
        d.lock(Why::SystemLocked);
        // the window's gate (lib.rs, `gated`): nothing is written while locked
        assert!(d.unlocked_here().is_err() && !commonty_app_core::commands::WHILE_LOCKED.contains(&"mail"));
        d.unlock(Some(PIN)).unwrap();
        let kept = d.saves("mail");
        let texts: Vec<String> = kept.names("mail/drafts/").unwrap().iter().filter_map(|n| kept.read(n).unwrap()).map(|t| String::from_utf8_lossy(&t.bytes).into_owned()).collect();
        assert!(texts.len() == 1 && texts[0].contains("half a sentence"), "{texts:?}");
    }

    #[test]
    fn a_window_that_does_not_answer_holds_a_lock_up_no_longer() {
        let l = Leaving::new();
        // it answered an earlier time, and holds something: neither counts
        l.sent(true);
        let began = Instant::now();
        assert!(!l.hand_over(HAND_OVER, || {}));
        let took = began.elapsed();
        assert!(took >= HAND_OVER && took < HAND_OVER + Duration::from_millis(200), "{took:?}");
        // nor does the tray's, while it holds nothing
        l.said(false);
        let began = Instant::now();
        assert!(!l.asks_first(true, || {}) && began.elapsed() < HAND_OVER + Duration::from_millis(200));
        // what it said it holds is asked about once: asked for again, it locks
        l.said(true);
        assert!(l.asks_first(true, || {}) && !l.asks_first(true, || {}));
    }

    // A delete in Files that takes `takes`, and Lock in the tray meanwhile: the
    // window answers once Files is done, 2 s at most (app.js, `sent`). Whether
    // the person is asked, and how long the lock waited
    fn a_lock_from_the_tray(takes: Duration) -> (bool, Duration) {
        let l = Leaving::new();
        l.said(true);
        let began = Instant::now();
        std::thread::scope(|s| {
            let asked = l.asks_first(true, || {
                s.spawn(|| {
                    std::thread::sleep(takes.min(Duration::from_secs(2)));
                    l.sent(takes > Duration::from_secs(2));
                });
            });
            (asked, began.elapsed())
        })
    }

    #[test]
    fn a_lock_from_the_tray_drops_no_change_in_files() {
        let (asked, waited) = a_lock_from_the_tray(Duration::from_millis(700));
        assert!(!asked && waited >= Duration::from_millis(700), "locked after {waited:?}, the change not done");
        let (asked, _) = a_lock_from_the_tray(Duration::from_secs(9));
        assert!(asked, "locked without a word, the change not done");
    }

    #[test]
    fn it_is_asked_once_and_only_while_something_is_held() {
        let l = Leaving::new();
        assert!(!l.asks());
        l.said(true);
        assert!(l.asks());
        assert!(!l.asks(), "asked for again, it goes ahead");
        l.said(true);
        assert!(l.asks(), "the person stayed: the next time asks again");
        l.said(false);
        assert!(!l.asks());
        l.sent(true);
        assert!(l.asks());
        l.sent(true);
        assert!(!l.asks(), "handing over is no answer to the question");
    }

    // something held, then the idle lock: the window's word still reaches
    // the flag (`leave` is in WHILE_LOCKED, which lib.rs's gate lets through
    // a lock), so the close goes through and asks nothing
    #[test]
    fn held_then_locked_by_itself_then_let_go_closes_without_asking() {
        assert!(commonty_app_core::commands::WHILE_LOCKED.contains(&"leave"), "a locked app refuses the window's word on what it holds");
        let l = Leaving::new();
        l.said(true);
        // locked here, by itself: only WHILE_LOCKED reaches the app
        l.said(false);
        #[cfg(desktop)]
        assert!(!l.holds(), "the close would keep the window up for a question");
        assert!(!l.asks(), "the closed app asks nothing");
        #[cfg(desktop)]
        {
            l.yes();
            assert!(l.sure.load(std::sync::atomic::Ordering::SeqCst), "the person's yes to closing is taken while locked");
        }
    }
}
