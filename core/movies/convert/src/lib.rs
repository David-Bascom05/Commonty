//! Converting a video on the fly (docs/design/movies.md, Playing). The same
//! code runs on a permitted box and on a computer that converts for itself:
//! `plan` says what ffmpeg runs, reading the original on stdin and writing
//! fragmented MP4 on stdout; `Segments` cuts that output into the init
//! segment and media segments of about two seconds as they arrive, which
//! the player appends to a MediaSource as it does a direct file's.
pub mod audio;
pub mod bar;
pub use commonty_storage_convert as order;
#[cfg(unix)]
pub mod daemon;
pub mod hls;
pub mod plan;
pub mod segments;
pub use commonty_storage_ffmpeg::{sandbox, serve, still};
