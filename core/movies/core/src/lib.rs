//! Commonty Movies' rules, with no I/O (docs/design/movies.md). A device
//! makes everything here; boxes only ever hold it sealed.
pub mod access;
pub mod find;
pub mod keyframes;
pub mod library;
pub mod meta;
pub mod name;
pub mod placement;
pub mod probe;
pub mod progress;
pub mod subtitles;
