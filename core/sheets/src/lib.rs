//! Excel's files changed cell by cell (docs/design/sheets-edit.md). A `Book`
//! is one open: `set` puts what a person typed into its cells, `undo` takes it
//! back, `save` writes the file anew, in which only the changed cells differ.
//! No network, no other file, no macro run; nothing is written here either: a
//! caller gets bytes, already read back and compared
#![forbid(unsafe_code)]
mod book;
mod charts;
#[cfg(test)]
mod charts_tests;
#[cfg(test)]
mod edges_tests;
mod eval;
mod filter;
#[cfg(test)]
mod filter_tests;
mod find;
#[cfg(test)]
mod find_tests;
mod follow;
mod formula;
mod functions;
mod graph;
mod load;
mod made;
#[cfg(test)]
mod made_tests;
mod merge;
#[cfg(test)]
mod merge_tests;
mod package;
mod note;
#[cfg(test)]
mod note_tests;
mod recast;
#[cfg(test)]
mod recast_tests;
mod save;
mod series;
#[cfg(test)]
mod series_tests;
mod shift;
mod size;
#[cfg(test)]
mod size_tests;
mod sort;
mod styles;
mod tabs;
#[cfg(test)]
mod tabs_tests;
mod tree;
mod typed;
mod work;
mod written;
mod xml;

pub use book::{Book, Changed, Said, Shown};
pub use charts::{Chart, Corner, Kind, Place};
pub use formula::Area;
pub use merge::Merge;
pub use find::Seek;
pub use made::empty;
pub use filter::{Filter, Keep};
pub use shift::Lines;
pub use size::Size;
pub use tabs::Tab;
pub use styles::{Across, Borders, Colour, Edges, Line, Look, Made, Numbers};
use std::sync::Arc;

/// Why a file, a cell or a change is refused, in words for a person
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused(pub &'static str);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Refused {}

pub(crate) const DAMAGED: Refused = Refused("This file is damaged, or of a kind that can't be changed here.");

/// What a cell holds
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Value {
    #[default]
    Empty,
    Number(f64),
    Text(Arc<str>),
    Bool(bool),
    Error(Arc<str>),
}

/// What a file's bytes come to, to tell whether two hold the same: a mistake
/// is found so, no forger
pub fn sum(bytes: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(bytes);
    c.sum()
}

/// The order this person's region writes a day in
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Mdy,
    Dmy,
    Ymd,
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod shift_tests;
#[cfg(test)]
mod sort_tests;
