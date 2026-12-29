//! A page saved as a file (docs/design/pages.md, Export): the person says
//! where first, in the system's own dialog, then the file is made and written
//! there, and can be opened or shown in its folder. The window learns the
//! file's name and never its place, and can name none: it asks with the number
//! the place was given
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// What the app knows of the exports of one sitting: a lock drops it
#[derive(Default)]
pub struct Export {
    // the places chosen so far
    n: u64,
    // the place chosen last, until something is written there
    chosen: Option<PathBuf>,
    // the file written last
    saved: Option<PathBuf>,
}

impl commonty_app_device::sitting::OfSitting for Export {
    const APP: &'static str = "pages";
}

impl Export {
    /// The person chose a place, or none
    pub fn choose(&mut self, place: Option<PathBuf>) -> Value {
        self.n += 1;
        self.chosen = place;
        match &self.chosen {
            Some(p) => json!({ "ok": true, "at": self.n, "name": file_name(p) }),
            None => json!({ "ok": false }),
        }
    }

    /// The place that was given the number `at`, for one file
    pub fn take(&mut self, at: &Value) -> Result<PathBuf, String> {
        if at.as_u64() == Some(self.n) { self.chosen.take() } else { None }.ok_or("Choose where to save it first".into())
    }

    pub fn wrote(&mut self, place: PathBuf) -> Value {
        let name = file_name(&place);
        self.saved = Some(place);
        json!({ "ok": true, "name": name, "folder": cfg!(not(target_os = "android")) })
    }

    /// The file written last, or why there is none to open
    pub fn saved(&self) -> Result<PathBuf, String> {
        let p = self.saved.clone().ok_or("Nothing was exported yet")?;
        if p.exists() { Ok(p) } else { Err(format!("{} is not there any more", file_name(&p))) }
    }

    /// Where the last one went: the next dialog begins there (a phone's begins where it likes)
    #[cfg(any(test, not(target_os = "android")))]
    pub fn folder(&self) -> Option<PathBuf> {
        self.saved.as_ref().and_then(|p| p.parent().map(Path::to_path_buf))
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// the ending the kind of file has, where the person took it away: never onto
// a file that is there already, which the dialog has not asked about
#[cfg(any(test, not(target_os = "android")))]
fn whole(place: PathBuf, ending: &str) -> PathBuf {
    if place.extension().is_some() { return place; }
    let with = place.with_extension(ending);
    if with.exists() { place } else { with }
}

/// Where a dialog that saves begins: the person's documents, or their home. Left
/// to the system it can be the folder the app was started from
#[cfg(not(target_os = "android"))]
pub fn begins(app: &tauri::AppHandle) -> Option<PathBuf> {
    use tauri::Manager;
    [app.path().document_dir(), app.path().home_dir()].into_iter().flatten().find(|d| d.is_dir())
}

/// Asks where a file called `name` goes; None when the person closes the dialog.
/// It begins in `folder`, or in the person's documents, or at home
#[cfg(not(target_os = "android"))]
pub fn ask(app: &tauri::AppHandle, name: &str, folder: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    use tauri::Manager;
    use tauri_plugin_dialog::DialogExt;
    let ending = Path::new(name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = match ending.as_str() { "pdf" => "PDF", "html" => "Web page", "zip" => "Zip file", _ => "Markdown" };
    let mut dialog = app.dialog().file().set_title("Export").set_file_name(name).add_filter(kind, &[&ending]);
    if let Some(dir) = folder.filter(|d| d.is_dir()).or_else(|| begins(app)) {
        dialog = dialog.set_directory(dir);
    }
    if let Some(w) = app.get_webview_window("main") { dialog = dialog.set_parent(&w); }
    let Some(place) = dialog.blocking_save_file() else { return Ok(None) };
    let place = place.into_path().map_err(|e| format!("Nothing can be saved in that place: {e}"))?;
    Ok(Some(whole(place, &ending)))
}

/// The file's bytes at `place`, whole or not at all. What went wrong names the
/// file, not its place
pub fn write(place: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    commonty_app_core::files::replace_file(place, |f| f.write_all(bytes).map_err(|e| commonty_app_core::files::plain(&e))).map_err(|e| not_saved(place, &e))
}
fn not_saved(place: &Path, e: &str) -> String {
    let why = e.strip_prefix(&format!("{}: ", place.display())).unwrap_or(e);
    format!("{} was not saved: {why}", file_name(place))
}

/// What `with` writes at `place`, as it comes: a file too large for the memory
#[cfg(not(target_os = "android"))]
pub fn fill(place: &Path, with: impl FnOnce(&mut std::fs::File) -> Result<Value, String>) -> Result<Value, String> {
    commonty_app_core::files::replace_file(place, with).map_err(|e| not_saved(place, &e))
}

/// What was written, with what else is to be said of it
pub fn with(mut wrote: Value, said: Value) -> Value {
    if let (Some(w), Value::Object(s)) = (wrote.as_object_mut(), said) { w.extend(s); }
    wrote
}

/// `file` in the program the system opens such files with, or in its folder
#[cfg(not(target_os = "android"))]
pub fn open(app: &tauri::AppHandle, file: &Path, in_folder: bool) -> Result<Value, String> {
    use tauri_plugin_opener::OpenerExt;
    let open = |p: &Path| app.opener().open_path(p.to_string_lossy(), None::<&str>).map_err(|e| e.to_string());
    if !in_folder {
        open(file).map_err(|e| format!("No program opened {}: {e}", file_name(file)))?;
    } else if app.opener().reveal_item_in_dir(file).is_err() {
        // a desktop that cannot point at a file still opens its folder
        open(file.parent().unwrap_or(file)).map_err(|e| format!("The folder did not open: {e}"))?;
    }
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_written_where_the_person_said_and_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut x = Export::default();
        assert!(x.take(&json!(0)).is_err() && x.take(&json!(null)).is_err() && x.saved().is_err(), "no place was chosen");
        let first = x.choose(Some(dir.path().join("Trip.pdf")));
        let second = x.choose(Some(dir.path().join("Trip.md")));
        assert_eq!(second["name"], "Trip.md");
        assert!(x.take(&first["at"]).is_err(), "that place was given up");
        let place = x.take(&second["at"]).unwrap();
        write(&place, b"# Trip").unwrap();
        assert_eq!(x.wrote(place), json!({ "ok": true, "name": "Trip.md", "folder": true }));
        assert_eq!(std::fs::read(x.saved().unwrap()).unwrap(), b"# Trip");
        assert_eq!(x.folder().as_deref(), Some(dir.path()));
        assert!(x.take(&second["at"]).is_err(), "a place is for one file");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing else is left there");
        // the dialog closed: what was saved before can still be opened
        assert_eq!(x.choose(None), json!({ "ok": false }));
        assert!(x.saved().is_ok());
        std::fs::remove_file(dir.path().join("Trip.md")).unwrap();
        assert_eq!(x.saved().unwrap_err(), "Trip.md is not there any more");
    }

    // what stands there already stays whole when the new one cannot be written
    #[test]
    fn a_place_that_takes_nothing_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let why = write(&dir.path().join("gone/Trip.html"), b"x").unwrap_err();
        assert_eq!(why, "Trip.html was not saved: the folder is not there any more");
    }

    #[test]
    fn a_name_without_its_ending_gets_it() {
        let dir = tempfile::tempdir().unwrap();
        let (bare, with) = (dir.path().join("Trip"), dir.path().join("Trip.pdf"));
        assert_eq!(whole(bare.clone(), "pdf"), with);
        assert_eq!(whole(dir.path().join("Trip.PDF"), "pdf"), dir.path().join("Trip.PDF"));
        std::fs::write(&with, b"mine").unwrap();
        assert_eq!(whole(bare.clone(), "pdf"), bare, "a file that is there is not written over unasked");
    }
}
