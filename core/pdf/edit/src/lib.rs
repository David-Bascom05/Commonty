//! Writing a PDF back (docs/design/pdf-edit.md).
//!
//! A save adds an update after the file's own bytes and changes none of
//! them, so what was signed stays signed and a save cut short leaves the
//! original whole. It is made in memory and read back with commonty-pdf's
//! parser before the caller gets it: nothing here touches a disk.
//!
//! A file is only added to when it reads without guessing. One that was
//! repaired, whose page tree has holes, or that is encrypted is refused.
//!
//! Deleting a page takes it out of the document, not out of the file: its
//! bytes are still there. It is no way to remove a secret.
#![forbid(unsafe_code)]

mod append;
mod arrange;
mod write;

pub use arrange::{may_save, save, Arrangement, Placed};

use std::fmt;

/// Why nothing was saved. The original is as it was
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// the file has a fault that adding to it could make worse: which
    Damaged(&'static str),
    /// encrypted: what is added would have to be too
    Encrypted,
    /// the arrangement is the file's own
    Unchanged,
    /// the arrangement was made for a file with another number of pages
    OtherFile,
    /// what was made did not read back as it should
    ReadBack(&'static str),
    Pdf(commonty_pdf::Error),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Damaged(what) => write!(f, "the file is damaged: {what}"),
            Refused::Encrypted => write!(f, "the file is encrypted"),
            Refused::Unchanged => write!(f, "nothing was changed"),
            Refused::OtherFile => write!(f, "these changes are not for this file"),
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
