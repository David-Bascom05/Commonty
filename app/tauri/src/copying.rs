//! A password copied, by the app's own Copy or by the browser extension, and
//! gone from the clipboard after a while (docs/design/passwords.md, Copying)
use crate::clipboard;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::sync_channel;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use zeroize::Zeroizing;

/// How long a copied password stays, if nothing else is copied before
pub const STAYS: Duration = Duration::from_secs(90);

// the newest copy: an older one's time does not end it
static TURN: AtomicU64 = AtomicU64::new(0);

fn on_window<T: Send + 'static>(app: &AppHandle, f: impl FnOnce(bool) -> T + Send + 'static) -> Result<T, String> {
    let (to, from) = sync_channel(1);
    let a = app.clone();
    app.run_on_main_thread(move || {
        let front = a.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false));
        let _ = to.send(f(front));
    })
    .map_err(|e| e.to_string())?;
    from.recv_timeout(Duration::from_secs(5)).map_err(|_| "the clipboard is not reached".into())
}

/// Before a password is looked up for it: whether it could be copied now
pub fn can(app: &AppHandle) -> Result<(), String> {
    on_window(app, clipboard::can)?.then_some(()).ok_or_else(|| clipboard::BEHIND.into())
}

/// `text` on the clipboard for `stays`
pub fn copy(app: &AppHandle, text: Zeroizing<String>, stays: Duration) -> Result<(), String> {
    let turn = on_window(app, move |front| clipboard::put(text, front).map(|()| TURN.fetch_add(1, Ordering::SeqCst) + 1))??;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(stays);
        let _ = app.run_on_main_thread(move || {
            if TURN.load(Ordering::SeqCst) == turn {
                clipboard::take();
            }
        });
    });
    Ok(())
}

/// The walk's look at the clipboard (walk.rs), on Xvfb alone: another
/// program's text put there, or what is there now
#[cfg(target_os = "linux")]
pub fn walk_clipboard(app: &AppHandle, put: Option<&str>) -> Result<serde_json::Value, String> {
    let put = put.map(str::to_string);
    on_window(app, move |_| {
        let c = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
        match put {
            Some(t) => c.set_text(&t),
            None => return c.wait_for_text().map(|t| t.to_string()),
        }
        None
    })
    .map(|t| serde_json::json!(t))
}
#[cfg(not(target_os = "linux"))]
pub fn walk_clipboard(_: &AppHandle, _: Option<&str>) -> Result<serde_json::Value, String> {
    Err("the walk is on Linux".into())
}
