//! Notifications shown (docs/design/notifications.md): the board of
//! app/shared/notify, on this system's own notifications, and a press of one
//! brings the window to what it is about
#[cfg(not(target_os = "ios"))]
use commonty_app_device::device::Device;
#[cfg(not(target_os = "ios"))]
use commonty_shared_notify::Board;
#[cfg(not(target_os = "ios"))]
use tauri::Manager;

/// An iPhone shows none yet: what came is on the screens
#[cfg(target_os = "ios")]
pub fn begin(_: &tauri::AppHandle) {}

#[cfg(not(target_os = "ios"))]
pub fn begin(app: &tauri::AppHandle) {
    let device = app.state::<Device>();
    #[cfg(target_os = "android")]
    {
        // the phone itself keeps the words off its lock screen (Phone.kt)
        device.locks_with_computer.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = device.notes.set(Board::new(|| Some(Box::new(commonty_app_device::notes::Phone))));
    }
    #[cfg(desktop)]
    {
        let handle = app.clone();
        let pressed: commonty_shared_notify::Pressed = std::sync::Arc::new(move |key: &str| {
            let device = handle.state::<Device>();
            if device.notes.get().is_some_and(|b| b.press(key)) {
                crate::background::show(&handle);
                // unlocked: opened now; locked: after the unlock (app.js)
                if let Some(w) = handle.get_webview_window("main") {
                    let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-note'));");
                }
            }
        });
        let _ = device.notes.set(Board::new(move || commonty_shared_notify::computer(pressed)));
    }
}
