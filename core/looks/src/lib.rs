//! What a picture shows, for the one search every app shares (docs/design/photos.md,
//! Search by what is in a photo; docs/design/search.md, One search). A
//! picture and a line of words each become a vector by one model (SigLIP 2),
//! and the nearest win. Nothing here knows of an app, an account or a disk.
//!
//! - `pieces`: a line of words as the model reads it
//! - `picture`: a picture as the model sees it
//! - `vectors`: one byte a number, and the nearest of many
//! - `model`: the two networks together
//! - `models`: its two files, by their hashes
//! - `index`: the vectors of an app's pictures, in its storage
pub mod index;
#[cfg(any(test, feature = "testing"))]
pub mod made_up;
pub mod model;
pub mod models;
pub mod picture;
pub mod pieces;
pub mod vectors;
