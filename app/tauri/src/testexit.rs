//! How a UI test ends the app (--walk, --agent-test): on the event loop,
//! through the AppHandle, so the window closes and the app's own threads
//! are told to stop before the process goes. A worker thread calling
//! process::exit while the GTK loop and the app's background threads still
//! run can crash at teardown, and the test then fails after its verdict.
#[allow(unused_imports)]
use crate::services::prelude::*;
use std::sync::OnceLock;
use std::time::Duration;

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

/// The app to end, once it runs
pub fn set(app: &tauri::AppHandle) {
    let _ = APP.set(app.clone());
}

/// Whether the app is ending: background loops stop taking new work
pub fn stopping() -> bool {
    commonty_app_device::hooks::stopping()
}

/// Ends the app with `code` from any thread, and never returns. If the
/// event loop does not end it within half a minute, the process is ended
/// directly, so a stuck loop still gives the verdict's code.
pub fn end(code: i32) -> ! {
    use std::io::Write;
    commonty_app_device::hooks::stop();
    // a test that asked another host is red, whatever else it saw
    let asked = commonty_app_device::outside::asked();
    let code = if code == 0 && !asked.is_empty() {
        eprintln!("asked for {} addresses outside, the first {}", asked.len(), asked[0]);
        1
    } else {
        code
    };
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    if let Some(app) = APP.get() {
        app.exit(code);
    }
    std::thread::sleep(Duration::from_secs(30));
    std::process::exit(code);
}
