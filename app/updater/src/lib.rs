//! The app's updates (docs/internal/releases.md): the release list asked,
//! a newer version taken only when signed by the offline key
#[cfg(any(desktop, target_os = "android"))]
pub mod updater;

#[cfg(desktop)]
struct Updater;

#[cfg(desktop)]
impl commonty_app_device::hooks::Service for Updater {
    // it holds the newest version's number, which is public
    fn forget(&self, _: &commonty_app_device::device::Device, _: u64) {}
    fn update_ready(&self) -> Option<String> {
        updater::ready()
    }
}

/// The updater, told what the device does (commonty_app_device::hooks)
pub fn register() {
    #[cfg(desktop)]
    commonty_app_device::hooks::register("updater", &Updater);
}
