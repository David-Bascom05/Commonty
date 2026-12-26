//! Closing, quitting or locking: the window hands over what was typed last.
//! While it holds something that could not be saved, it asks first. Asked for again while that
//! question is open, it goes ahead: a window that answers nothing never
//! keeps the app open. Nobody is there to be asked when the computer or the
//! phone locks: that hands over too, and then locks whatever was answered
use commonty_app_device::device::Device;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use tauri::Manager;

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

// The window is asked for what was typed last; `covered`: and shows nothing
// from here on. What says that it is handed over; None: locked already, or no
// window. Waited for off the main thread, which the window needs
fn ending(app: &tauri::AppHandle, covered: bool) -> Option<(tauri::WebviewWindow, impl Fn() -> bool)> {
    app.state::<Device>().sitting()?;
    let w = app.get_webview_window("main")?;
    let before = LEAVING.sent.load(SeqCst);
    let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-ending', {{ detail: {{ covered: {covered} }} }}));"));
    Some((w, move || LEAVING.sent.load(SeqCst) != before))
}

/// The computer or the phone locks: so does the app, once what was typed last
/// is on this device's disk, and after 2 s in any case. Locked when it
/// returns: what holds the computer awake for it lets go then
#[cfg(not(target_os = "ios"))]
pub fn lock(app: &tauri::AppHandle, why: commonty_app_core::lock::Why) {
    let device = app.state::<Device>();
    let sitting = device.sitting();
    // by the app itself, at once: a page that hangs cannot cover itself
    let hidden = sitting.and_then(|_| crate::cover::hide(app)).map(|(_, lock)| lock);
    match (sitting, ending(app, true)) {
        (Some(s), Some((_, handed))) => device.lock_after(s, why, handed),
        // another call is at it: this one waits for the keys to be gone too
        (Some(s), None) => device.lock_after(s, why, || true),
        (None, _) => device.lock(why),
    }
    if let Some(lock) = hidden {
        crate::cover::locked(app, lock);
    }
}

/// Hands over what was typed last, then whether the person is asked first;
/// `what` is "lock", "close" or "quit". A locked app holds nothing. Off the
/// main thread: it waits for the window, 2.5 s at most
#[cfg(desktop)]
pub fn asks(app: &tauri::AppHandle, what: &str) -> bool {
    if LEAVING.sure.swap(false, SeqCst) {
        return false;
    }
    let Some((w, handed)) = ending(app, false) else { return false };
    for _ in 0..250 {
        if handed() {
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
