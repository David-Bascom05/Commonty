//! Commonty Photos' rules, with no I/O and no image codec (docs/design/photos.md).
//! A device makes everything here; boxes only ever hold it sealed.
pub mod adjust;
pub mod alike;
pub mod approval;
pub mod auto;
pub mod copies;
pub mod dates;
pub mod exif;
pub mod export;
pub use commonty_storage_media::fingerprint;
pub mod facts;
pub mod found;
pub mod frame;
pub mod guides;
pub mod index;
pub mod kept;
pub mod library;
pub mod memories;
pub mod mp4;
pub mod over;
pub mod pack;
pub mod raw;
pub mod recipe;
pub mod similar;
pub mod takeout;
pub mod tools;
