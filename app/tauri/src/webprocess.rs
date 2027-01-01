//! The page's own process (WebKitGTK's web process) ending under the window.
//!
//! WebKit tells the app when the process of a page ends without the page
//! closing it (`web-process-terminated`, with why); wry, which makes the
//! window, does nothing with it, so the window stayed as it was left, blank
//! or frozen, until the app was closed. Here the reason goes to the log and
//! the page is loaded again: it asks the app for its status as at any start,
//! so a locked app shows its lock and an open one its home, never a dead
//! window. A page that keeps dying (a build or a film that kills it every
//! time) is loaded again only so often, then left, and said.
//!
//! A page can also stop answering with its process alive (a film's player
//! waiting for good), of which WebKit says nothing. So it is asked for a word
//! every few seconds while the window is shown; one that gave none for
//! `SILENT` is ended and loaded again the same way. Not while the page holds
//! something it could not save, and not in the walk, which has to see a hang.
//!
//! An iPhone ends the page's process too, most often when the app is behind
//! others: loaded again the same way (`ended`, from tauri's own event). A page
//! that hangs is not asked for there. The other engines name their own events
//! (WebView2's process failure), not built here.

#[cfg(any(target_os = "linux", target_os = "ios"))]
use std::sync::Mutex;
#[cfg(any(target_os = "linux", target_os = "ios"))]
use std::time::{Duration, Instant};

/// Loaded again at most this many times in `WINDOW`
#[cfg(any(target_os = "linux", target_os = "ios"))]
const MOST: usize = 3;
#[cfg(any(target_os = "linux", target_os = "ios"))]
const WINDOW: Duration = Duration::from_secs(60);

#[cfg(any(target_os = "linux", target_os = "ios"))]
static ENDS: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

/// Whether the page may be loaded again after an end at `now`; remembers it
#[cfg(any(target_os = "linux", target_os = "ios"))]
fn may_reload(ends: &mut Vec<Instant>, now: Instant) -> bool {
    ends.retain(|t| now.duration_since(*t) < WINDOW);
    if ends.len() >= MOST {
        return false;
    }
    ends.push(now);
    true
}

/// Asked for a word this often, and taken for hung after this long without one
#[cfg(target_os = "linux")]
const ASK: Duration = Duration::from_secs(5);
#[cfg(target_os = "linux")]
const SILENT: Duration = Duration::from_secs(20);

/// The page's answers: how long it has owed one, and whether it asks the
/// person something itself (`confirm`), which holds it until they answer
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Answers {
    owed: Option<Instant>,
    asks: bool,
}

#[cfg(target_os = "linux")]
impl Answers {
    /// Time to ask: whether the page is to be asked now (never again before
    /// it answered), and whether it has been silent too long
    fn ask(&mut self, now: Instant) -> (bool, bool) {
        match self.owed {
            None => {
                self.owed = Some(now);
                (true, false)
            }
            Some(since) => (false, !self.asks && now.duration_since(since) >= SILENT),
        }
    }
    /// It answered, or it is another page now
    fn answered(&mut self) {
        *self = Self::default();
    }
}

/// Asks the page of `view` for a word from now on
#[cfg(target_os = "linux")]
fn ask(view: &webkit2gtk::WebView) {
    use std::{cell::RefCell, rc::Rc};
    use webkit2gtk::{gio, glib, glib::prelude::*, WebViewExt};
    let answers = Rc::new(RefCell::new(Answers::default()));
    let asking = answers.clone();
    view.connect_script_dialog(move |_, _| {
        asking.borrow_mut().asks = true;
        // shown as it always is
        false
    });
    let view = view.downgrade();
    glib::timeout_add_local(ASK, move || {
        let Some(view) = view.upgrade() else { return glib::ControlFlow::Break };
        let (now, silent) = answers.borrow_mut().ask(Instant::now());
        if now {
            let answers = answers.clone();
            view.evaluate_javascript("1", None, None, None::<&gio::Cancellable>, move |_| answers.borrow_mut().answered());
        } else if silent && !crate::leaving::LEAVING.holds() {
            answers.borrow_mut().answered();
            eprintln!("web process: the page has not answered for {} s", SILENT.as_secs());
            HUNG.store(true, std::sync::atomic::Ordering::SeqCst);
            view.terminate_web_process();
        }
        glib::ControlFlow::Continue
    });
}

/// The web process is being ended because its page did not answer
#[cfg(target_os = "linux")]
static HUNG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Watches the main window's web process from now on
#[cfg(target_os = "linux")]
pub(crate) fn watch(app: &tauri::AppHandle) {
    use tauri::Manager;
    use webkit2gtk::WebViewExt;
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.with_webview(|platform| {
        platform.inner().connect_web_process_terminated(|view, why| {
            eprintln!("web process terminated: {why:?}");
            // asked for by the app itself (WebKit's own call): not an end to
            // mend, but for a page that did not answer
            let hung = HUNG.swap(false, std::sync::atomic::Ordering::SeqCst);
            if !hung && matches!(why, webkit2gtk::WebProcessTerminationReason::TerminatedByApi) {
                return;
            }
            let more = may_reload(&mut ENDS.lock().unwrap_or_else(|e| e.into_inner()), Instant::now());
            if more {
                eprintln!("web process terminated: the page is loaded again");
                view.reload();
            } else {
                eprintln!("web process terminated {MOST} times in {} s: the page is left as it is", WINDOW.as_secs());
            }
        });
        if !crate::walk::on() {
            ask(&platform.inner());
        }
    });
}

/// The name and the parent of a process, from its /proc/<pid>/stat: "pid
/// (name) state ppid ...", the name holding spaces or brackets at times, so
/// read from the last ")"
#[cfg(target_os = "linux")]
fn name_and_parent(stat: &str) -> Option<(&str, u32)> {
    let (before, after) = stat.rsplit_once(')')?;
    let name = before.split_once('(')?.1;
    let parent = after.split_whitespace().nth(1)?.parse().ok()?;
    Some((name, parent))
}

/// This app's web processes (its children called WebKitWebProces: the name
/// is the system's, 15 letters)
#[cfg(target_os = "linux")]
fn web_processes() -> Vec<u32> {
    let me = std::process::id();
    let Ok(dir) = std::fs::read_dir("/proc/") else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().is_some_and(|stat| name_and_parent(&stat) == Some(("WebKitWebProces", me)))
        })
        .collect()
}

/// For the smoke check: ends the web process of this app with a kill it
/// cannot catch (as when the system's memory ends it), and says which
#[cfg(target_os = "linux")]
pub(crate) fn end_it() -> String { signal("-KILL") }

/// For the smoke check: stops it where it is, alive and answering nothing
#[cfg(target_os = "linux")]
pub(crate) fn hang_it() -> String { signal("-STOP") }

#[cfg(target_os = "linux")]
fn signal(what: &str) -> String {
    let mut said = String::from("none found");
    for pid in web_processes() {
        let ok = std::process::Command::new("kill").args([what, &pid.to_string()]).status().is_ok_and(|s| s.success());
        said = format!("{pid} kill {what}: {ok}");
    }
    said
}

/// iOS ended the page's process
#[cfg(target_os = "ios")]
pub(crate) fn ended(page: &tauri::Webview) {
    eprintln!("web process terminated");
    if !may_reload(&mut ENDS.lock().unwrap_or_else(|e| e.into_inner()), Instant::now()) {
        return eprintln!("web process terminated {MOST} times in {} s: the page is left as it is", WINDOW.as_secs());
    }
    match page.reload() {
        Ok(()) => eprintln!("web process terminated: the page is loaded again"),
        Err(e) => eprintln!("web process terminated: the page is not loaded again: {e}"),
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn watch(_app: &tauri::AppHandle) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_named_and_placed_from_its_stat_line() {
        assert_eq!(name_and_parent("123 (WebKitWebProces) S 45 123 123 0 -1"), Some(("WebKitWebProces", 45)));
        assert_eq!(name_and_parent("9 (a b) c) R 7 9 9"), Some(("a b) c", 7)));
        assert_eq!(name_and_parent("garbage"), None);
    }

    #[test]
    fn a_page_is_hung_only_after_it_owed_a_word_for_long() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut a = Answers::default();
        assert_eq!(a.ask(at(0)), (true, false));
        assert_eq!(a.ask(at(5)), (false, false), "not asked twice");
        a.answered();
        assert_eq!(a.ask(at(300)), (true, false), "long since the last word, but it owes none");
        assert_eq!(a.ask(at(319)), (false, false));
        assert_eq!(a.ask(at(320)), (false, true));
        a.asks = true;
        assert_eq!(a.ask(at(900)), (false, false), "a question of its own is open");
        a.answered();
        assert_eq!(a.ask(at(905)), (true, false));
        assert_eq!(a.ask(at(925)), (false, true));
    }

    #[test]
    fn a_page_that_keeps_dying_is_loaded_again_only_so_often() {
        let t0 = Instant::now();
        let mut ends = Vec::new();
        for i in 0..MOST {
            assert!(may_reload(&mut ends, t0 + Duration::from_secs(i as u64)), "end {i}");
        }
        assert!(!may_reload(&mut ends, t0 + Duration::from_secs(10)), "a fourth end in a minute is left");
        assert!(may_reload(&mut ends, t0 + WINDOW + Duration::from_secs(3)), "a minute on it is loaded again");
    }
}
