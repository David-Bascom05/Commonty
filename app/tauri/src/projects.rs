//! Saving a CSV or an export of Projects' (app/projects) through the system's
//! own dialog
use commonty_app_device::device::Device;
use serde_json::{json, Value};

/// A file an action made (a CSV's text, or an export's base64): its name
/// and bytes
pub fn file_of(ans: &Value) -> Result<(String, Vec<u8>), String> {
    let name = ans["name"].as_str().ok_or("nothing to save")?;
    let name: String = name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '-' } else { c }).collect();
    if let Some(t) = ans["text"].as_str() {
        return Ok((name, t.as_bytes().to_vec()));
    }
    let b = ans["base64"].as_str().and_then(commonty_projects::zip::unb64).ok_or("nothing to save")?;
    Ok((name, b))
}

/// Saved where the person picks, in the system's dialog
pub fn save(app: &tauri::AppHandle, device: &Device, inner: &Value) -> Result<Value, String> {
    let ans = commonty_app_projects::handle(device, inner)?;
    let (name, bytes) = file_of(&ans)?;
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_dialog::DialogExt;
        let Some(place) = app.dialog().file().set_title("Save").set_file_name(&name).blocking_save_file() else {
            return Ok(json!({ "saved": false }));
        };
        let path = place.into_path().map_err(|e| format!("saving here is not built on this system: {e}"))?;
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "android")]
    {
        let _ = app;
        let mime = if name.ends_with(".zip") { "application/zip" } else { "text/csv" };
        match crate::android::save(&name, mime, &bytes) {
            Ok(()) => {}
            Err(e) if e == "not saved" => return Ok(json!({ "saved": false })),
            Err(e) => return Err(e),
        }
    }
    Ok(json!({ "saved": true, "name": name }))
}
