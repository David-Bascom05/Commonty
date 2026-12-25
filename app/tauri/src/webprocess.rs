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
//! Linux only (WebKitGTK): the other engines name their own events
//! (WKWebView's content process, WebView2's process failure), not built here.

#[cfg(target_os = "linux")]
use std::sync::Mutex;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

/// Loaded again at most this many times in `WINDOW`
#[cfg(target_os = "linux")]
const MOST: usize = 3;
#[cfg(target_os = "linux")]
const WINDOW: Duration = Duration::from_secs(60);

#[cfg(target_os = "linux")]
static ENDS: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

/// Whether the page may be loaded again after an end at `now`; remembers it
#[cfg(target_os = "linux")]
fn may_reload(ends: &mut Vec<Instant>, now: Instant) -> bool {
    ends.retain(|t| now.duration_since(*t) < WINDOW);
    if ends.len() >= MOST {
        return false;
    }
    ends.push(now);
    true
}

/// Watches the main window's web process from now on
#[cfg(target_os = "linux")]
pub(crate) fn watch(app: &tauri::AppHandle) {
    use tauri::Manager;
    use webkit2gtk::WebViewExt;
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.with_webview(|platform| {
        platform.inner().connect_web_process_terminated(|view, why| {
            eprintln!("web process terminated: {why:?}");
            // asked for by the app itself (WebKit's own call): not an end to mend
            if matches!(why, webkit2gtk::WebProcessTerminationReason::TerminatedByApi) {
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
pub(crate) fn end_it() -> String {
    let mut said = String::from("none found");
    for pid in web_processes() {
        let ok = std::process::Command::new("kill").args(["-KILL", &pid.to_string()]).status().is_ok_and(|s| s.success());
        said = format!("{pid} killed: {ok}");
    }
    said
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
