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

/// The photo library now: {allowed: "all" | "some" | "none", charging, mark}
pub fn gallery_now() -> Result<Value, String> {
    serde_json::from_slice(&call("photos.now", &[])?).map_err(|e| e.to_string())
}

/// Every file of it (app/ios/Sources/Library.swift, `list`)
pub fn gallery() -> Result<Value, String> {
    serde_json::from_slice(&call("photos.list", &[])?).map_err(|e| e.to_string())
}

/// The person is asked to let the library be read, or which photos of it;
/// `settings`: in the phone's own settings, as iOS asks once
pub fn gallery_ask(settings: bool) -> Result<(), String> {
    if settings {
        return lock_settings();
    }
    Ok(call("photos.ask", &[]).map(|_| ())?)
}

/// The file `uri` (`[id, kind]`) names, written to `to`
pub fn gallery_export(uri: &str, to: &Path) -> Result<(), String> {
    let mut asked: Value = serde_json::from_str(uri).map_err(|e| e.to_string())?;
    asked.as_array_mut().ok_or("an odd photo")?.push(to.to_string_lossy().into());
    Ok(call("photos.export", asked.to_string().as_bytes()).map(|_| ())?)
}

/// iOS's background task for Photos (app/ios/Sources/Job.swift): iOS is told
/// there is one. On the window's own thread, before the app has started
pub fn job_ready() {
    if let Err(e) = call("job.ready", &[]) {
        eprintln!("phone: {e}");
    }
}

/// Returns once iOS has started it: a thread of its own waits here
pub fn job_wait() -> Result<(), String> {
    Ok(call("job.wait", &[]).map(|_| ())?)
}

/// Whether iOS still lets it go on
pub fn job_goes() -> bool {
    call("job.goes", &[]).is_ok_and(|b| b == b"yes")
}

pub fn job_done(well: bool) {
    let _ = call("job.done", if well { b"well" } else { b"" });
}

/// The next one, in `after` seconds at the earliest, in place of any asked for
/// before; none: none
pub fn job_plan(after: Option<u64>) -> Result<(), String> {
    Ok(call("job.plan", after.map(|s| s.to_string()).unwrap_or_default().as_bytes()).map(|_| ())?)
}

/// As if iOS had started it: a simulator starts none by itself
#[cfg(target_abi = "sim")]
pub fn job_begin() -> Result<(), String> {
    Ok(call("job.begin", &[]).map(|_| ())?)
}

/// Settings, at the app's own page: no app may open the one for the passcode
pub fn lock_settings() -> Result<(), String> {
    Ok(call("phone.settings", &[]).map(|_| ())?)
}

/// The file at `path` in Apple's share sheet; false where the person closed it
pub fn share(path: &Path) -> Result<bool, String> {
    match call("share", path.to_string_lossy().as_bytes()) {
        Ok(_) => Ok(true),
        Err(commonty_app_ios::Refusal::Person) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Where iOS puts a copy of what another app's share sheet gives this one
pub fn inbox() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join("Documents/Inbox"))
}

/// What the app and its window keep on this phone goes into no backup,
/// iCloud's or a computer's: another phone is set up by signing in. `dir` is
/// the app's own folder. Refused: nothing may be kept
pub fn no_backup(dir: &Path) -> Result<(), String> {
    // iOS gives each app a home of its own, a simulator's too; Phone.swift refuses what is outside it
    let home = std::path::PathBuf::from(std::env::var_os("HOME").ok_or("the phone names no folder for the app")?);
    let library = home.join("Library");
    for kept in [dir, &library.join("Application Support"), &library.join("WebKit"), &library.join("HTTPStorages"), &home.join("Documents")] {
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
