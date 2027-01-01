//! The iPhone's side of the device (app/ios, Swift): what the phone says of
//! the app on it, as `android.rs` has it from Kotlin. What is done about it is
//! decided here and in `commonty_app_core::lock`
use commonty_app_ios::call;
use serde_json::Value;
use std::path::Path;

/// The page between the phone's bars and above the keyboard, from now on.
/// Once, at the start
pub fn place_page() {
    if let Err(e) = call("page.place", &[]) {
        eprintln!("phone: {e}");
    }
}

/// The phone's news are kept from now on (`state`). Once, at the start, off
/// the window's own thread
pub fn watch() {
    if let Err(e) = call("phone.watch", &[]) {
        eprintln!("phone: {e}");
    }
}

fn state() -> Result<Value, String> {
    serde_json::from_slice(&call("phone.state", &[])?).map_err(|e| e.to_string())
}

fn says(what: &str) -> Option<bool> {
    state().ok().and_then(|s| s[what].as_bool())
}

/// Whether the app is on the screen; not, when the phone cannot say
pub fn in_front() -> bool {
    commonty_app_core::lock::in_front(state().as_ref().map_err(String::as_str))
}

/// Whether the phone is locked, or gives the app no time off the screen, in
/// which it could still lock itself; locked, when the phone cannot say
pub fn phone_locked() -> bool {
    commonty_app_core::lock::phone_locked(state().as_ref().map_err(String::as_str)) || says("granted") != Some(true)
}

/// A network that counts what is used (mobile data, a hotspot), or one in Low
/// Data Mode; so, when the phone cannot say
pub fn metered() -> bool {
    says("metered") != Some(false)
}

/// The same: an iPhone does not tell mobile data from a hotspot's
pub fn on_mobile_data() -> bool {
    metered()
}

/// Where this phone's key lives, in words: a test says which it used
pub fn key_place() -> String {
    call("enclave.where", &[]).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// An answer of the person's from before opens nothing more
pub fn forget() {
    let _ = call("enclave.forget", &[]);
}

/// The app is locked and off the screen: the phone may stop it
pub fn rest() {
    forget();
    let _ = call("phone.rest", &[]);
}

pub fn model() -> Result<String, String> {
    String::from_utf8(call("phone.model", &[])?).map_err(|e| e.to_string())
}

/// A code read with the camera
pub fn scan(prompt: &str) -> Result<String, String> {
    String::from_utf8(call("scan", prompt.as_bytes())?).map_err(|e| e.to_string())
}

/// Settings, at the app's own page: no app may open the one for the passcode
pub fn lock_settings() -> Result<(), String> {
    Ok(call("phone.settings", &[]).map(|_| ())?)
}

/// What the app and its window keep on this phone goes into no backup,
/// iCloud's or a computer's: another phone is set up by signing in. `dir` is
/// the app's own folder. Refused: nothing may be kept
pub fn no_backup(dir: &Path) -> Result<(), String> {
    // iOS gives each app a home of its own, a simulator's too; Phone.swift refuses what is outside it
    let home = std::path::PathBuf::from(std::env::var_os("HOME").ok_or("the phone names no folder for the app")?);
    let library = home.join("Library");
    for kept in [dir, &library.join("Application Support"), &library.join("WebKit"), &library.join("HTTPStorages")] {
        call("phone.noBackup", kept.to_string_lossy().as_bytes())?;
    }
    Ok(())
}

/// The services a made-up fleet of a test's names, for a simulator's build
/// alone: a build for an iPhone has no such way in
#[cfg(target_abi = "sim")]
pub fn test_fleet() -> Option<String> {
    let text = std::env::var("COMMONTY_TEST_FLEET").ok()?;
    eprintln!("test fleet: the services the test names are used");
    Some(text)
}
#[cfg(not(target_abi = "sim"))]
pub fn test_fleet() -> Option<String> {
    None
}
