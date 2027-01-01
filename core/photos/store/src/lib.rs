//! Photos on a device (docs/design/photos.md). What is known of each photo and
//! album is in the person's records (facts.rs); the bytes are files in the
//! account's storage under "photos/". This device keeps the pictures viewed
//! lately within a cap (cache.rs, Recent), and the ones near the screen in
//! memory (Browsing). No copy of the library: what is looked at is fetched
//! then.
//!
//! In storage:
//!   photos/colours         the editor's colours (colours.rs)
//!   photos/o/<content>     an original in its kept form (kept.rs)
//!   photos/s/<id>          an entry's screen picture (JPEG, 2560 px)
//!   photos/h/<id>          the same at half the size
//!   photos/p/<size>/<month>-<n>  a pack of grid tiles (pack.rs)
//!
//! A shared album is a namespace of its own (album.rs).
// what the tests have in common names this crate, as those outside it do
#[cfg(test)]
extern crate self as commonty_photos_store;

pub mod album;
pub use commonty_storage_media::cache;
pub mod colours;
pub mod facts;
pub mod joined;
pub mod letting;
pub mod library;
mod packs;
pub mod parts;
pub mod pmtiles;
pub mod shared;
mod turns;
pub mod tv;

pub use library::{Added, Blobs, Given, Photos};
pub use shared::Shared;
