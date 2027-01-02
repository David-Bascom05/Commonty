//! A file the app gives a person, saved where they say in the system's own
//! dialog: one way for every app. The window learns whether it was saved and
//! under which name, never the place
use serde_json::{json, Value};
use std::io::Write;

/// Asks where a file called `name` goes, then has `make` write it there, whole
/// or not at all: what stood there stays when it fails. `saved` is false when
/// the person closed the dialog, and then nothing was made
pub fn save(app: &tauri::AppHandle, name: &str, make: impl FnOnce(&mut dyn Write) -> Result<(), String>) -> Result<Value, String> {
    let name = commonty_app_core::message::safe_file_name(name);
    #[cfg(desktop)]
    {
        use crate::places::Places;
        use tauri_plugin_dialog::DialogExt;
        let mut dialog = app.dialog().file().set_title("Save").set_file_name(&name);
        if let Some(dir) = crate::page_export::begins(app) { dialog = dialog.set_directory(dir); }
        let Some(place) = dialog.over(app).blocking_save_file() else { return Ok(json!({ "saved": false })) };
        let place = place.into_path().map_err(|e| format!("Nothing can be saved in that place: {e}"))?;
        write(&place, make)
    }
    // an iPhone's share sheet takes a file: a copy in the app's temporary
    // folder, gone when the sheet closes, whatever became of it
    #[cfg(target_os = "ios")]
    {
        let _ = app;
        // each its own, as two can be made at once
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let dir = std::env::temp_dir().join(format!("sharing-{at}"));
        let gone = || match std::fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{name} was not saved: {e}")),
            _ => Ok(()),
        };
        std::fs::create_dir_all(&dir).map_err(|e| format!("{name} was not saved: {e}"))?;
        let shared = write(&dir.join(&name), make).and_then(|_| commonty_app_device::ios::share(&dir.join(&name)));
        gone()?;
        Ok(match shared? {
            true => json!({ "saved": true, "name": name }),
            false => json!({ "saved": false }),
        })
    }
    // Android's dialog gives a place to write to once, not a path
    #[cfg(target_os = "android")]
    {
        let _ = app;
        let mut bytes = Vec::new();
        make(&mut bytes)?;
        match commonty_app_device::android::save(&name, commonty_app_core::message::mime_for(&name), &bytes) {
            Ok(()) => Ok(json!({ "saved": true, "name": name })),
            Err(e) if e == "not saved" => Ok(json!({ "saved": false })),
            Err(e) => Err(format!("{name} was not saved: {e}")),
        }
    }
}

/// The files the person picks, each with its name; none when they closed the dialog
#[cfg(not(target_os = "android"))]
pub fn pick(app: &tauri::AppHandle, title: &str) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    use crate::places::Places;
    use tauri_plugin_dialog::DialogExt;
    app.dialog().file().set_title(title).over(app).blocking_pick_files().unwrap_or_default().into_iter().map(|p| {
        let p = p.into_path().map_err(|e| format!("That file cannot be read: {e}"))?;
        let name = p.file_name().and_then(|n| n.to_str()).ok_or("That file's name cannot be read")?.to_string();
        Ok((name, p))
    }).collect()
}

/// Git only reads on a phone
#[cfg(target_os = "android")]
pub fn pick(_: &tauri::AppHandle, _: &str) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    Err("Git only reads on a phone".into())
}

/// The file at `place` itself, once it is known
pub fn write(place: &std::path::Path, make: impl FnOnce(&mut dyn Write) -> Result<(), String>) -> Result<Value, String> {
    let name = place.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    commonty_app_core::files::replace_file(place, |f| make(f)).map_err(|e| match e.strip_prefix(&format!("{}: ", place.display())) {
        Some(why) => format!("{name} was not saved: {why}"),
        None => e,
    })?;
    Ok(json!({ "saved": true, "name": name }))
}

/// All of `bytes`, with a reason a person can do something with
pub fn all(f: &mut dyn Write, bytes: &[u8]) -> Result<(), String> {
    f.write_all(bytes).map_err(|e| commonty_app_core::files::plain(&e))
}

/// What Passwords gives to be saved, and its file's name: an export, or an
/// item's attachment
pub fn of_passwords(action: &Value) -> Option<&str> {
    match action["do"].as_str()? {
        "export" => Some("commonty-passwords.json"),
        "exportZip" => Some("commonty-passwords.zip"),
        "attachmentGet" => Some(action["name"].as_str().unwrap_or("attachment")),
        _ => None,
    }
}

/// The bytes in Passwords' answer to it
pub fn bytes_of(answer: &Value) -> Result<Vec<u8>, String> {
    match answer["text"].as_str() {
        Some(t) => Ok(t.as_bytes().to_vec()),
        None => answer["zip"].as_str().or(answer["data"].as_str()).and_then(commonty_projects::zip::unb64).ok_or("There was nothing to save".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_saved_whole_or_what_stood_there_stays() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.json");
        assert_eq!(write(&to, |f| all(f, b"one")).unwrap(), json!({ "saved": true, "name": "a.json" }));
        let why = write(&to, |f| { all(f, b"half")?; Err("Passwords is closed".into()) }).unwrap_err();
        assert_eq!(why, "Passwords is closed");
        assert_eq!(std::fs::read(&to).unwrap(), b"one");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing half written is left");
        let why = write(&dir.path().join("gone/a.json"), |f| all(f, b"x")).unwrap_err();
        assert_eq!(why, "a.json was not saved: the folder is not there any more");
    }

    #[test]
    fn what_passwords_gives_to_be_saved() {
        assert_eq!(of_passwords(&json!({ "do": "attachmentGet", "name": "key.txt" })), Some("key.txt"));
        assert_eq!(of_passwords(&json!({ "do": "items" })), None);
        assert_eq!(bytes_of(&json!({ "text": "{}" })).unwrap(), b"{}");
        assert_eq!(bytes_of(&json!({ "zip": "UEs=" })).unwrap(), b"PK");
        assert_eq!(bytes_of(&json!({ "name": "x", "data": "aGk=" })).unwrap(), b"hi");
        assert!(bytes_of(&json!({})).is_err());
    }
}
