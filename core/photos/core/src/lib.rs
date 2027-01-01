//! Commonty Photos' rules, with no I/O and no image codec (docs/design/photos.md).
//! A device makes everything here; boxes only ever hold it sealed.
pub mod adjust;
pub mod auto;
pub mod copies;
pub mod given;
pub mod masks;
pub mod exif;
pub use commonty_storage_media::fingerprint;
pub mod frame;
pub mod guides;
pub mod index;
pub mod kept;
pub mod library;
pub mod looks;
pub mod mp4;
pub mod over;
pub mod pack;
pub mod preset;
pub mod raw;
pub mod recipe;
pub mod takeout;
pub mod tools;
pub mod trim;
