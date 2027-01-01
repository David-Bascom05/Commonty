//! The system's dialog where it isn't the same everywhere: a folder is picked
//! and a dialog belongs to a window on a computer only. On an iPhone asking
//! for a folder says so, so a button never does nothing
use std::path::PathBuf;
use tauri_plugin_dialog::FileDialogBuilder;

#[cfg(not(desktop))]
const ON_A_COMPUTER: &str = "Folders are picked on a computer";

pub trait Places: Sized {
    /// The folder the person picks; none when they closed the dialog
    fn folder(self) -> Result<Option<PathBuf>, String>;
    /// The folders the person picks; none when they closed the dialog
    fn folders(self) -> Result<Vec<PathBuf>, String>;
    /// In front of the app's own window
    fn over(self, app: &tauri::AppHandle) -> Self;
}

#[cfg(desktop)]
fn path(p: tauri_plugin_dialog::FilePath) -> Result<PathBuf, String> {
    p.into_path().map_err(|e| format!("That folder cannot be used: {e}"))
}

#[cfg(desktop)]
impl Places for FileDialogBuilder<tauri::Wry> {
    fn folder(self) -> Result<Option<PathBuf>, String> {
        self.blocking_pick_folder().map(path).transpose()
    }
    fn folders(self) -> Result<Vec<PathBuf>, String> {
        self.blocking_pick_folders().unwrap_or_default().into_iter().map(path).collect()
    }
    fn over(self, app: &tauri::AppHandle) -> Self {
        use tauri::Manager;
        match app.get_webview_window("main") {
            Some(w) => self.set_parent(&w),
            None => self,
        }
    }
}

#[cfg(not(desktop))]
impl Places for FileDialogBuilder<tauri::Wry> {
    fn folder(self) -> Result<Option<PathBuf>, String> {
        Err(ON_A_COMPUTER.into())
    }
    fn folders(self) -> Result<Vec<PathBuf>, String> {
        Err(ON_A_COMPUTER.into())
    }
    fn over(self, _: &tauri::AppHandle) -> Self {
        self
    }
}
