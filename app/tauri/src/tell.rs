//! The window told what the device saw: services whose things changed
//! (the live change feed) and services that stopped or started answering
use commonty_app_device::feed::Pending;
use tauri::Manager;

/// The window told which services changed: each screen showing one of
/// them reads it again (app.js, `commonty-changed`)
pub fn feed(app: &tauri::AppHandle, p: &Pending) {
    let services = p.services();
    if services.is_empty() {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let list = services.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(",");
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-changed', {{ detail: {{ services: [{list}] }} }}));"));
    }
}

/// The page told: offline or back
pub fn online(app: &tauri::AppHandle, offline: bool) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval(format!(
            "window.dispatchEvent(new CustomEvent('commonty-reach', {{ detail: {{ offline: {offline} }} }}));"
        ));
    }
}

/// The users service answered after an unlock it had not: the window reads
/// the account again (app.js, `commonty-account`)
pub fn account(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-account'));");
    }
}

/// The window told which services changed (app.js, `commonty-changed`)
pub fn changed(app: &tauri::AppHandle, services: &[&str]) {
    if let Some(w) = app.get_webview_window("main") {
        let list = services.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(",");
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-changed', {{ detail: {{ services: [{list}] }} }}));"));
    }
}
