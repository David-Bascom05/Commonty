//! Writing a PDF back (docs/design/pdf-edit.md).
//!
//! Marks put on, and pages turned or moved, are an update after the file's own bytes, which stay
//! as they are, so what was signed stays signed. A page taken out is not in
//! the file any more: the file is written anew with what the others use.
//! Either is made in memory and read back with commonty-pdf's parser before
//! the caller gets it: nothing here touches a disk.
//!
//! A file is only changed when it reads without guessing. One that was
//! repaired or whose page tree has holes is refused. One with a password keeps it: whatever is
//! written into it is locked with its own key.
#![forbid(unsafe_code)]

mod anew;
mod append;
mod arrange;
mod contents;
mod details;
mod crop;
mod cut;
mod album;
mod attached;
mod blank;
mod flat;
mod forms;
mod join;
mod layered;
pub mod lines;
mod lighter;
mod linked;
mod lock;
mod made;
mod marks;
mod mended;
mod parted;
mod photo;
mod redact;
mod retype;
mod rewrap;
mod rewrite;
mod sheets;
mod shifted;
mod running;
mod totals;
mod write;

pub use shifted::{pictures, shift, LEAST_PICTURE};
pub use sheets::{sheets, Sheets};
pub use arrange::{may_save, save, Arrangement, Placed};
pub use contents::{contents, Entry, To, DEEPEST, MOST_LINES, MOST_TITLE};
pub use details::{bared, details, tell, Details, MOST_SAID};
pub use crop::{crop, LEAST_PAGE};
pub use album::{album, MOST_ALBUM};
pub use attached::{attach, attached, attachment, detach, Attached, MOST_ATTACHED};
pub use blank::{blanks, is_blank, seen_part, MOST_BLANK};
pub use flat::flat;
pub use forms::{fields, fill, has_form, has_sums, totals, Field, Kind};
pub use join::join;
pub use layered::keep_layers;
pub use lighter::{lighter, Detail};
pub use linked::{link, Linked, LEAST_LINK};
pub use lock::{lock, unlock, MOST_PASSWORD, SEAL_RANDOM};
pub use made::{make, Letters, Made, Making, Of, LEAST_FIELD, SIZES};
pub use marks::{laid, mark, marks, stamped, tall, unmarked, words, Answer, Bounds, Change, Figure, Found, Kept, Mark, Shape, Stamped, Stays, Word, BOLD, FRAME};
pub use mended::{is_damaged, mended, Lost};
pub use parted::{parted, Part};
pub use photo::{pictured, Photo, MOST_FILE};
pub use redact::{redact, Redacted};
pub use retype::{retype, typed, Typed};
pub use rewrite::may_delete;
pub use running::{run, running, Running, Runs, MOST_RUNNING};
pub use totals::{How, Total};

use std::fmt;

/// Why nothing was saved. The original is as it was
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// the file has a fault that adding to it could make worse: which
    Damaged(&'static str),
    /// locked in a way that what is added could not be, or a locked PDF whose pages would go into another
    Encrypted,
    /// the arrangement is the file's own
    Unchanged,
    /// the arrangement was made for a file with another number of pages
    OtherFile,
    /// more marks or words than a save takes, or a place that is no number
    TooMuch,
    /// a mark that is nowhere on its page
    OffPage,
    /// a paragraph that would be longer than there is room for
    NoRoom,
    /// a letter that text put on a page cannot have yet
    Letter(char),
    /// what is under a box cannot be taken out: why
    Cannot(&'static str),
    /// the same, on this page (from 0)
    CannotOn(usize, &'static str),
    /// what was made did not read back as it should
    ReadBack(&'static str),
    Pdf(commonty_pdf::Error),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Damaged(what) => write!(f, "the file is damaged: {what}"),
            Refused::Encrypted => write!(f, "its lock cannot be kept"),
            Refused::Unchanged => write!(f, "nothing was changed"),
            Refused::OtherFile => write!(f, "these changes are not for this file"),
            Refused::TooMuch => write!(f, "more than one save takes"),
            Refused::OffPage => write!(f, "the mark is not on the page"),
            Refused::NoRoom => write!(f, "there is no room for so many words"),
            Refused::Letter(c) => write!(f, "the font has no {c:?}"),
            Refused::Cannot(why) => write!(f, "{why}"),
            Refused::CannotOn(page, why) => write!(f, "page {}: {why}", page + 1),
            Refused::ReadBack(what) => write!(f, "the saved file did not read back: {what}"),
            Refused::Pdf(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Refused {}

impl From<commonty_pdf::Error> for Refused {
    fn from(e: commonty_pdf::Error) -> Refused {
        Refused::Pdf(e)
    }
}
