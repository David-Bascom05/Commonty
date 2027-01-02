//! Photos on a device (docs/design/photos.md). What is known of each photo and
//! album is in the person's records (facts.rs); the bytes are files in the
//! account's storage under "photos/". This device keeps the pictures viewed
//! lately within a cap (cache.rs, Recent), and the ones near the screen in
//! memory (Browsing). No copy of the library: what is looked at is fetched
//! then.
//!
//! In storage:
//!   photos/colours         the editor's colours (colours.rs)
//!   photos/memories-away   days and places never to be in memories (memories.rs)
//!   photos/memories-seen   the memories seen lately
//!   photos/switches        what Photos does by itself, on or off (switches.rs)
//!   photos/looked/<album>  what was seen of a shared album (looked.rs)
//!   photos/giving/<library>, photos/given/<library>/<n>  what goes into a family library by itself (giving.rs)
//!   photos/looks           the person's own looks (looks.rs)
//!   photos/collages/...    collages, and pictures of photos gone (library/collages.rs)
//!   photos/words/<month>   the text read in that month's photos (words.rs)
//!   photos/people/, photos/faces/  who is in them (people.rs)
//!   photos/o/<content>     an original in its kept form (kept.rs)
//!   photos/s/<id>          an entry's screen picture (JPEG, 2560 px)
//!   photos/h/<id>          the same at half the size
//!   photos/stickers        the person's own stickers and text styles (stickers.rs)
//!   photos/p/<size>/<month>-<n>  a pack of grid tiles (pack.rs)
//!
//! A shared album is a namespace of its own (album.rs).
// what the tests have in common names this crate, as those outside it do
#[cfg(test)]
extern crate self as commonty_photos_store;

pub mod album;
pub mod album_collages;
pub use commonty_storage_media::cache;
mod closed;
pub mod colours;
pub mod copies;
pub mod drawn;
pub mod facts;
pub mod looks;
pub mod joined;
pub mod letting;
pub mod library;
pub mod giving;
pub mod looked;
pub mod memories;
pub mod news;
mod packs;
pub mod parts;
pub mod people;
pub mod pmtiles;
pub mod shared;
pub mod stickers;
pub mod switches;
pub mod talk;
pub mod trimmed;
mod turns;
pub mod tv;
pub mod words;

pub use library::{Added, Blobs, Given, Photos};
pub use shared::Shared;
