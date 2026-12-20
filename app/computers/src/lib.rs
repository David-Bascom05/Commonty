//! The app's remote computers (docs/design/compute.md): made, listed,
//! started, stopped, reached, and the images they start from
pub mod computers;
pub mod images;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::computers::ComputersExt;
    pub use crate::images::ImagesExt;
}
