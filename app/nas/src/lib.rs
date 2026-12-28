//! The app's NASes (docs/design/nas.md): one is added by a text pasted into
//! it, its folders are read by the owner's devices, and it is taken away
pub mod nas;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::nas::NasExt;
}

/// The NASes, told what the device does (commonty_app_device::hooks)
pub fn register() {
    use nas::Nas;
    commonty_app_device::hooks::register("nas", &Nas);
}
