//! Closing, quitting or locking: the window hands over what was typed last.
//! While it holds something that could not be saved, it asks first. Asked for again while that
//! question is open, it goes ahead: a window that answers nothing never
//! keeps the app open
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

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

    #[cfg(any(desktop, test))]
    fn asks(&self) -> bool {
        self.holds.load(SeqCst) && !self.asked.swap(true, SeqCst)
    }
}

/// Hands over what was typed last, then whether the person is asked first;
/// `what` is "lock", "close" or "quit". A locked app holds nothing. Off the
/// main thread: it waits for the window, 2.5 s at most
#[cfg(desktop)]
pub fn asks(app: &tauri::AppHandle, what: &str) -> bool {
    use tauri::Manager;
    let open = app.state::<commonty_app_device::device::Device>().sitting().is_some();
    if LEAVING.sure.swap(false, SeqCst) || !open {
        return false;
    }
    let Some(w) = app.get_webview_window("main") else { return false };
    let before = LEAVING.sent.load(SeqCst);
    let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-ending'));");
    for _ in 0..250 {
        if LEAVING.sent.load(SeqCst) != before {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if !LEAVING.asks() {
        return false;
    }
    crate::background::show(app);
    let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-leaving', {{ detail: {what:?} }}));"));
    true
}

#[cfg(test)]
mod tests {
    use super::Leaving;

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
}
