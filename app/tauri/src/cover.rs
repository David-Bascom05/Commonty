//! What the window shows at a lock. The page may be busy, so the app does not
//! wait for it: the web view is hidden at the lock's first moment, whatever
//! locked it. The page is told the lock's number each second until it says
//! that what it shows was drawn after that lock (`lock_drawn`); only then is
//! the web view seen again. A page that does not say so is loaded again, and
//! after that the app starts again: both come up locked. An app that started
//! again for this a short while ago stays covered and says so. On Android the web
//! view cannot be hidden: the page is told, and loaded again
use crate::device::Device;
use std::sync::Mutex;
use std::time::Duration;
#[cfg(desktop)]
use tauri::Webview;
use tauri::{AppHandle, Manager};

/// How often the page is told, and after how many times it is loaded again,
/// and the app started again. Counted, not timed: a computer that slept
/// through it gives the page its time again
const TELL: Duration = Duration::from_secs(1);
const RELOAD: u32 = 5;
#[cfg(desktop)]
const RESTART: u32 = 20;

// the last lock's number, and whether the page still owes its word on it.
// Held while the window is told, so that hiding and showing keep their order
static LOCKS: Mutex<(u64, bool)> = Mutex::new((0, false));

fn locks() -> std::sync::MutexGuard<'static, (u64, bool)> {
    LOCKS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn start(app: &AppHandle) {
    // what is seen while covered: the lock screen's own ground (kit.css, navy)
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.as_ref().window().set_background_color(Some(tauri::window::Color(0x16, 0x30, 0x4F, 0xFF)));
    }
    let handle = app.clone();
    app.state::<Device>().on_lock(Box::new(move || cover(&handle)));
}

/// Hidden while the page still hands over what was typed last (leaving.rs): it
/// is told of the lock only once that comes. The number for `locked`
pub fn hide(app: &AppHandle) -> Option<(tauri::WebviewWindow, u64)> {
    let w = app.get_webview_window("main")?;
    let mut locks = locks();
    let lock = locks.0 + 1;
    *locks = (lock, true);
    #[cfg(desktop)]
    {
        let view: &Webview = w.as_ref();
        stays_hidden(view, true);
        if let Err(e) = view.hide() {
            eprintln!("the window is not covered: {e}");
        }
    }
    drop(locks);
    Some((w, lock))
}

/// The lock `hide` came before is through. Where another lock ended the
/// sitting just before `hide`, the page was not told since: it is now
pub fn locked(app: &AppHandle, hidden: u64) {
    if *locks() == (hidden, true) {
        cover(app);
    }
}

// only leaves word for the window's own thread: nothing is waited for
fn cover(app: &AppHandle) {
    let Some((w, lock)) = hide(app) else { return };
    #[cfg(desktop)]
    let app = app.clone();
    std::thread::spawn(move || {
        for told in 0.. {
            if *self::locks() != (lock, true) {
                return;
            }
            if told == RELOAD {
                eprintln!("the page did not draw the lock screen: loaded again");
                let _ = w.reload();
            }
            #[cfg(desktop)]
            if told == RESTART {
                let app = app.clone();
                std::thread::spawn(move || again::start(&app, lock));
            }
            let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-covered', {{ detail: {lock} }}))"));
            std::thread::sleep(TELL);
        }
    });
}

// GTK shows a window with all that is in it: while covered, the web view is
// left out of that, whoever shows the window
#[cfg(target_os = "linux")]
fn stays_hidden(view: &Webview, yes: bool) {
    unsafe extern "C" {
        fn gtk_widget_set_no_show_all(widget: *mut std::ffi::c_void, no_show_all: std::ffi::c_int);
    }
    let set = view.with_webview(move |v| {
        let view = v.inner();
        // SAFETY: on the window's own thread, with the web view held here;
        // glib's object types are transparent over the object's pointer
        unsafe { gtk_widget_set_no_show_all(*std::ptr::from_ref(&view).cast(), yes.into()) }
    });
    if let Err(e) = set {
        eprintln!("the web view may be shown with the window: {e}");
    }
}
#[cfg(all(desktop, not(target_os = "linux")))]
fn stays_hidden(_: &Webview, _: bool) {}

/// What the page shows was drawn after lock `lock`: seen again, unless
/// another lock came since
pub fn lift(app: &AppHandle, lock: u64) {
    #[cfg(mobile)]
    let _ = app;
    #[cfg(desktop)]
    let Some(w) = app.get_webview_window("main") else { return };
    let mut locks = locks();
    if *locks != (lock, true) {
        return;
    }
    locks.1 = false;
    #[cfg(desktop)]
    {
        let view: &Webview = w.as_ref();
        stays_hidden(view, false);
        if let Err(e) = view.show().and_then(|()| view.set_focus()) {
            eprintln!("the lock screen is not shown: {e}");
        }
    }
}

/// The app started again for a page that does not answer.
#[cfg(desktop)]
pub mod again {
    use super::*;
    use commonty_app_device::device::now;
    use std::path::Path;

    /// Not twice within this
    const APART: u64 = 10 * 60;
    /// After this long the person is told that it waits for what the lock
    /// writes. It goes on waiting: it never ends with a save not on the disk
    const WRITTEN: Duration = Duration::from_secs(20);
    /// A start this soon after is that start: the window as it was
    const SOON: u64 = 60;
    // when the app last started again for this, and whether its window was
    // open then: said once, to the start that follows
    const NOTE: &str = "started-again";

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Note { at: u64, open: Option<bool> }

    // None: it never started again. What cannot be read says no more than
    // that it may have, and that is not known to be long ago
    fn read(dir: &Path) -> Result<Option<Note>, String> {
        let kept = commonty_storage::kept::read(&dir.join(NOTE)).map_err(|e| e.to_string())?;
        kept.map(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())).transpose()
    }

    fn write(dir: &Path, note: &Note) -> Result<(), String> {
        let bytes = serde_json::to_vec(note).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(dir, NOTE, &bytes, None).map_err(|e| e.to_string())
    }

    fn may(dir: &Path, now: u64) -> bool {
        read(dir).is_ok_and(|n| n.is_none_or(|n| now.abs_diff(n.at) >= APART))
    }

    /// Noted before it starts again. Not where it cannot be: then nothing
    /// would stop the next one
    fn noted(dir: &Path, now: u64, open: bool) -> bool {
        write(dir, &Note { at: now, open: Some(open) }).map_err(|e| eprintln!("starting again is not noted: {e}")).is_ok()
    }

    /// Asked once as the app starts: whether the window was open when the app
    /// started again for its page; None for any other start
    pub fn was_open(dir: &Path, now: u64) -> Option<bool> {
        let n = read(dir).ok()??;
        let open = n.open?;
        let _ = write(dir, &Note { at: n.at, open: None });
        (now.abs_diff(n.at) < SOON).then_some(open)
    }

    pub(super) fn start(app: &AppHandle, lock: u64) {
        let device = app.state::<Device>();
        let open = app.get_webview_window("main").is_none_or(|w| w.is_visible().unwrap_or(true));
        if !may(&device.dir, now()) {
            return stay(app);
        }
        let late = || {
            eprintln!("the lock's writes did not end within {} s: waited for", WRITTEN.as_secs());
            say(app, "Commonty is still saving your last changes. It opens again by itself when they are saved.");
        };
        // drawn meanwhile, or another lock: nothing to do for this one
        if !written(|| device.written_after_lock(WRITTEN), || *locks() == (lock, true), late) {
            return;
        }
        if !noted(&device.dir, now(), open) {
            return stay(app);
        }
        // a save may have come meanwhile, or the page answered
        if !written(|| device.written_after_lock(WRITTEN), || *locks() == (lock, true), late) {
            return;
        }
        eprintln!("the page does not answer: the app starts again");
        if crate::agenttest::restarts() {
            return;
        }
        commonty_app_device::instance::release();
        app.restart();
    }

    // true once `ended` says so, false when it is `owed` no more; `late` is
    // told once, after the first time it had not
    fn written(ended: impl Fn() -> bool, owed: impl Fn() -> bool, late: impl Fn()) -> bool {
        let mut told = false;
        loop {
            let ended = ended();
            if !owed() || ended {
                return owed();
            }
            if !told {
                late();
            }
            told = true;
        }
    }

    // covered for good, unless the page answers after all
    fn stay(app: &AppHandle) {
        eprintln!("the page does not answer: the window stays covered");
        say(app, "Commonty is locked, but its window cannot be shown. Quit Commonty and open it again.");
    }

    fn say(app: &AppHandle, what: &str) {
        use tauri_plugin_dialog::DialogExt;
        app.dialog().message(what).title("Commonty").show(|_| {});
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn not_twice_within_ten_minutes() {
            let dir = tempfile::tempdir().unwrap();
            assert!(may(dir.path(), 10_000));
            assert!(noted(dir.path(), 10_000, true));
            assert!(!may(dir.path(), 10_000 + APART - 1));
            assert!(!may(dir.path(), 10_000 - 5), "the clock went back");
            assert!(may(dir.path(), 10_000 + APART));
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir(dir.path().join(NOTE)).unwrap();
            assert!(!noted(dir.path(), 10_000, true), "it cannot be written");
            assert!(!may(dir.path(), 10_000) && was_open(dir.path(), 10_000).is_none(), "nor read");
        }

        #[test]
        fn never_before_the_writes_have_ended() {
            use std::cell::Cell;
            let (asked, late) = (Cell::new(0), Cell::new(0));
            let ended = |after: u32| { asked.set(asked.get() + 1); asked.get() > after };
            assert!(written(|| ended(3), || true, || late.set(late.get() + 1)));
            assert_eq!((asked.get(), late.get()), (4, 1), "waited on, and said once");
            assert!(!written(|| false, || late.get() < 2, || late.set(late.get() + 1)), "the page answered meanwhile");
            assert!(!written(|| true, || false, || late.set(9)));
            assert_eq!(late.get(), 2);
        }

        #[test]
        fn the_window_comes_back_as_it_was_once() {
            let dir = tempfile::tempdir().unwrap();
            assert_eq!(was_open(dir.path(), 10), None);
            for open in [true, false] {
                let at = if open { 10_000 } else { 20_000 };
                assert!(noted(dir.path(), at, open));
                assert_eq!(was_open(dir.path(), at + 2), Some(open));
                assert_eq!(was_open(dir.path(), at + 3), None, "a later start is the person's");
                assert!(!may(dir.path(), at + 60), "still noted");
            }
            assert!(noted(dir.path(), 30_000, false));
            assert_eq!(was_open(dir.path(), 30_000 + SOON), None);
        }
    }
}
