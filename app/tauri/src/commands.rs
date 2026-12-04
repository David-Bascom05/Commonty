//! The window's commands: core::commands::COMMANDS, each a thin call into
//! the device. Whatever the window sends is checked here
use crate::device::Device;
use commonty_app_core::commands::{Mail, Manage, SignIn, Status, Step, Thing, View};
use commonty_app_core::lock::Why;
use commonty_app_core::settings::Settings;
use tauri::State;
use zeroize::Zeroizing;

#[tauri::command]
pub fn status(device: State<'_, Device>) -> Status {
    crate::smoke::seen_status();
    device.status()
}

#[tauri::command]
pub fn list_things(device: State<'_, Device>) -> Result<Vec<Thing>, String> {
    device.things()
}

#[tauri::command]
pub fn open_thing(device: State<'_, Device>, name: String) -> Result<View, String> {
    device.view(&name)
}

/// The PIN is taken into memory that is wiped when the call ends
/// (app/NOTES.md, The device PIN)
#[tauri::command(async)]
pub fn unlock(device: State<'_, Device>, pin: Option<Zeroizing<String>>) -> Result<(), String> {
    device.unlock(pin.as_ref().map(|p| p.as_str()))
}

#[tauri::command]
pub fn lock(device: State<'_, Device>) {
    device.lock(Why::Asked)
}

#[tauri::command]
pub fn activity(device: State<'_, Device>) {
    device.activity()
}

/// Signing in or up; what is typed (PINs, a password, the recovery key)
/// arrives in memory that is wiped when the call ends
#[tauri::command(async)]
pub fn sign_in(device: State<'_, Device>, way: SignIn) -> Result<Step, String> {
    device.sign_in(&way)
}

#[tauri::command(async)]
pub fn manage(device: State<'_, Device>, action: Manage) -> Result<Step, String> {
    device.activity();
    device.manage(&action)
}

#[tauri::command]
pub fn set_setting(
    app: tauri::AppHandle,
    device: State<'_, Device>,
    name: String,
    value: serde_json::Value,
) -> Result<Settings, String> {
    let settings = device.set_setting(&name, &value)?;
    crate::background::apply(&app, &settings);
    Ok(settings)
}

/// The inbox: listing (after taking in what the boxes hold), opening,
/// marking, labels, member mail, aliases
#[tauri::command(async)]
pub fn mail(device: State<'_, Device>, action: Mail) -> Result<serde_json::Value, String> {
    device.activity();
    device.mail(&action)
}
