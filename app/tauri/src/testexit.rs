//! How a UI test ends the app (--walk, --agent-test): on the event loop,
//! through the AppHandle, so the window closes and the app's own threads
//! are told to stop before the process goes. A worker thread calling
//! process::exit while the GTK loop and the app's background threads still
//! run can crash at teardown, and the test then fails after its verdict.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
static STOPPING: AtomicBool = AtomicBool::new(false);

/// The app to end, once it runs
pub fn set(app: &tauri::AppHandle) {
    let _ = APP.set(app.clone());
}

/// Whether the app is ending: background loops stop taking new work
pub fn stopping() -> bool {
    STOPPING.load(Ordering::SeqCst)
}

/// Ends the app with `code` from any thread, and never returns. If the
/// event loop does not end it within half a minute, the process is ended
/// directly, so a stuck loop still gives the verdict's code.
pub fn end(code: i32) -> ! {
    use std::io::Write;
    STOPPING.store(true, Ordering::SeqCst);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    if let Some(app) = APP.get() {
        app.exit(code);
    }
    std::thread::sleep(Duration::from_secs(30));
    std::process::exit(code);
}
