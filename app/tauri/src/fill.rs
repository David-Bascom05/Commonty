//! The phone's autofill, answered (docs/design/passwords.md, Filling on a
//! phone): what app/android's Fill.kt asks, by commonty-app-passwords'
//! phone.rs, with the phone's own check of the person
use commonty_app_device::android;
use commonty_app_device::device::Device;
use commonty_app_passwords::{passwords::PasswordsExt, phone};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

pub fn start(app: AppHandle) {
    if let Err(e) = android::answer_fills(Box::new(move |ask| answer(&app, &ask))) {
        eprintln!("filling in other apps: {e}");
    }
}

fn answer(app: &AppHandle, ask: &Value) -> Result<Value, String> {
    let device = app.state::<Device>();
    if !device.is_unlocked() {
        return Ok(json!({ "closed": true }));
    }
    let mut serve = |a: &Value| device.passwords(a);
    match ask["do"].as_str() {
        Some("offer") => phone::offer(&ask["seen"], &mut serve),
        Some("give") => phone::give(&ask["site"], ask["id"].as_str().ok_or("which login")?, ask["boxes"].as_u64().map(|n| n as usize), ask["sure"] == true, ask["shown"].as_str().unwrap_or_default(), &mut serve, &mut android::confirm_fill),
        Some("keep") => {
            let s = |k: &str| ask[k].as_str().unwrap_or_default();
            phone::keep(&ask["site"], s("user"), s("password"), s("name"), ask["as"].as_str(), &mut serve)
        }
        // Passwords has an unlock of its own: the app shows it when it comes forward
        Some("open") => {
            let closed = serve(&json!({ "do": "status" }))?["open"] != true;
            if let (true, Some(w)) = (closed, app.get_webview_window("main")) {
                let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-open', { detail: 'passwords' }));");
            }
            Ok(json!({ "closed": closed }))
        }
        _ => Err("not a question".into()),
    }
}
