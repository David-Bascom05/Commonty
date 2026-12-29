//! The app's organisations (docs/design/shared-content.md): spaces founded,
//! joined, shared with and left, on the device of commonty-app-device
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e_org;
pub mod org;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::org::OrgExt;
}
#[cfg(all(test, unix))]
mod e2e_saves;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
