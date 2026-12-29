//! Files saved and picked in the walk: by save.rs, in a folder of the walk's own. On
//! Linux in the system's real dialog, answered as a person would
//! (walk_dialog.rs); nobody presses anything in another system's
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

// (the next dialog is closed, the dialogs so far, the file written last)
static HOW: Mutex<(bool, u32, Option<PathBuf>)> = Mutex::new((false, 0, None));
fn how<R>(f: impl FnOnce(&mut (bool, u32, Option<PathBuf>)) -> R) -> R { f(&mut HOW.lock().unwrap_or_else(|e| e.into_inner())) }

/// What the dialogs after this are answered: `cancel`, or the walk's folder.
/// They are counted from here
pub fn next(action: &Value) -> Result<Value, String> {
    how(|h| *h = (action["cancel"] == true, 0, None));
    Ok(json!({}))
}

/// The file saved last, read back
pub fn saved() -> Result<Value, String> {
    let (_, dialogs, file) = how(|h| h.clone());
    let bytes = file.map(std::fs::read).transpose().map_err(|e| e.to_string())?;
    Ok(json!({ "dialogs": dialogs, "text": bytes.map(|b| String::from_utf8_lossy(&b).into_owned()) }))
}

/// `bytes` saved as `name`; `picture`: the dialog's own
pub fn save(name: &str, bytes: &[u8], picture: &'static str) -> Result<Value, String> {
    let dir = std::env::temp_dir().join("walk-saves");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let cancel = how(|h| { h.1 += 1; h.0 });
    #[cfg(target_os = "linux")]
    let r = {
        crate::walk_dialog::answer((!cancel).then(|| dir.clone()), picture);
        crate::save::save(crate::walk::APP.get().ok_or("no window")?, name, |f| crate::save::all(f, bytes))?
    };
    #[cfg(not(target_os = "linux"))]
    let r = { let _ = picture; if cancel { json!({ "saved": false }) } else { crate::save::write(&dir.join(name), |f| crate::save::all(f, bytes))? } };
    if let Some(n) = r["name"].as_str() { how(|h| h.2 = Some(dir.join(n))); }
    Ok(r)
}

/// A file `name` of `bytes` in the walk's folder, picked there; `picture`: the dialog's own
pub fn pick(name: &str, bytes: &[u8], picture: &'static str) -> Result<Vec<(String, PathBuf)>, String> {
    let dir = std::env::temp_dir().join("walk-picks");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(name);
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    {
        crate::walk_dialog::answer(Some(file), picture);
        crate::save::pick(crate::walk::APP.get().ok_or("no window")?, "Add files to the release")
    }
    #[cfg(not(target_os = "linux"))]
    { let _ = picture; Ok(vec![(name.into(), file)]) }
}
