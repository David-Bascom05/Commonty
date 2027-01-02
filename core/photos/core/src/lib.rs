//! Commonty Photos' rules, with no I/O and no image codec (docs/design/photos.md).
//! A device makes everything here; boxes only ever hold it sealed.
pub mod exif;
pub use commonty_storage_media::fingerprint;
pub mod found;
pub mod index;
pub mod kept;
pub mod library;
pub mod mp4;
pub mod pack;
pub mod portrait;
pub mod portrait_looks;
pub mod portrait_points;
pub mod portrait_shapes;
pub mod raw;
pub mod recipe;
pub mod takeout;
pub mod tools;
