//! Photo files as light (photos.md, Photo types: the spec): every file is
//! read into linear light in one wide colour space, by the colour profile it
//! carries, and written with the profile its colours are in.
//!
//! The space is Rec. 2020's primaries with white at D65, linear, three floats
//! a pixel: 1 is the white of a paper in the photo, 0 no light. Nothing is cut
//! off: a colour outside the space is below 0, light brighter than white (HDR,
//! a raw file) is above 1. Only `write` cuts, at the end.
//!
//! Libraries read and write the formats and parse profiles. They are behind
//! `Photo` and `write`: no type of theirs is in what this crate offers. A file
//! is hostile: see `open`.
mod av1;
mod avif;
mod avif_write;
mod gain;
mod heic;
mod heif;
mod jxl;
mod open;
mod profile;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;
mod raw;
mod apple;
mod system;
pub use system::{needs_hevc, WRITES_HEIC};
mod tiff;
mod write;

pub use gain::{carried, gain, Gain};
pub use open::{open, can_develop, open_inside, open_or_inside, Photo};
pub use profile::{Said, Space};
pub use write::{write, Format};

/// The most pixels read: a crafted file cannot ask for gigabytes
pub const MOST_PIXELS: u64 = 200_000_000;

/// A picture in linear light: red, green and blue a pixel, row by row
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<f32>,
}

/// How much each of the space's primaries adds to how bright a pixel is
pub const LUMINANCE: [f32; 3] = [0.262_700_2, 0.677_998_1, 0.059_301_7];

// the rows of `out`, each `row` long, made by a few threads
fn by_rows<T: Send>(out: &mut [T], row: usize, make: impl Fn(u32, &mut [T]) + Sync) {
    if out.is_empty() || row == 0 { return; }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4);
    let each = (out.len() / row).div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (n, part) in out.chunks_mut(each * row).enumerate() {
            let make = &make;
            s.spawn(move || for (y, line) in part.chunks_mut(row).enumerate() { make((n * each + y) as u32, line); });
        }
    });
}
