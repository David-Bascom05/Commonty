//! Files in the system's file manager (docs/design/files-drive.md): on Linux
//! the person's own files as a folder, ~/Commonty, to open, play and copy
//! from. It is mounted read-only, so the system itself refuses every change.
//! Off until it is turned on in Files' own settings. And the search inside
//! them (docs/design/search.md), and Excel files changed (docs/design/sheets-edit.md)
#[cfg(target_os = "linux")]
mod fs;
#[cfg(target_os = "linux")]
mod mount;
#[cfg(all(test, unix))]
mod here_test;
mod kept;
mod search;
mod sheets;
#[cfg(all(test, target_os = "linux"))]
mod folder_test;
#[cfg(target_os = "linux")]
mod tree;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use serde_json::Value;

pub use search::search;
pub use sheets::{back, new_sheet, of_book, sheet};

pub(crate) const APP: &str = "files";

struct Files;

impl Service for Files {
    // names and plans are in the device's memory, which the lock empties; what
    // the system still has of the files' bytes is taken back here
    fn forget(&self, _: &Device, _: u64) {
        #[cfg(target_os = "linux")]
        mount::forget();
    }

    fn kept_files(&self, device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
        commonty_app_device::files::stored(device, id)
    }
    fn texts(&self, device: &Device, wanted: Option<&std::collections::HashSet<String>>, take: &mut dyn FnMut(hooks::Said<'_>) -> bool) -> Result<(), String> {
        search::texts(device, wanted, take)
    }

    // what the search reads follows the files: behind the window, never here
    fn after_unlock(&self, device: &Device) {
        look(device);
        search::look(device);
    }

    fn after_sync(&self, device: &Device) {
        search::look(device);
    }

    fn synced(&self, device: &Device, services: &std::collections::BTreeSet<&'static str>) {
        if services.contains(APP) {
            search::look(device);
        }
    }
}

/// Files, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register(APP, &Files);
}

/// This computer's folders whose new files come into Files are looked through
/// (from_folders.rs), but for Files' own folder here
pub fn look(device: &Device) {
    device.folders_look(&own());
}

/// Such folders, picked by the person
pub fn watch(device: &Device, folders: Vec<std::path::PathBuf>) -> Result<Value, String> {
    device.folders_add(folders, &own())
}

fn own() -> Vec<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    return mount::at().into_iter().collect();
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

/// The app started: the folder is there when its switch is on
pub fn start(device: &Device) {
    #[cfg(target_os = "linux")]
    mount::start(device);
    #[cfg(not(target_os = "linux"))]
    let _ = device;
}

/// The same in the app's own tests: the switch, and no folder
pub fn start_nowhere(device: &Device) {
    #[cfg(target_os = "linux")]
    mount::start_at(device, None);
    #[cfg(not(target_os = "linux"))]
    let _ = device;
}

/// The app ends: no folder is left that nobody answers for
pub fn stop() {
    #[cfg(target_os = "linux")]
    mount::stop();
}

/// The switch moved
pub fn switched(device: &Device) {
    #[cfg(target_os = "linux")]
    mount::switched(device);
    #[cfg(not(target_os = "linux"))]
    let _ = device;
}

/// Whether the folder is there, where, and why not
pub fn status() -> Value {
    #[cfg(target_os = "linux")]
    return mount::status();
    #[cfg(not(target_os = "linux"))]
    Value::Null
}
