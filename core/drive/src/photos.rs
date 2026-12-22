//! The Photos folder's edits (files-drive.md, Edits and how Photos follows):
//! each thing done in the folder is exactly one change to the library,
//! which the app makes through the library's own writer on the drive's
//! worker. None deletes bytes (photos.md, Duplicates): a delete is Trash,
//! a rewrite keeps the old original as the entry's earlier version.
use crate::store::{Spot, StageId};
use commonty_storage_core::index::VersionId;

/// What the Photos folder takes: photos and videos, by their extension
/// (as the app's backup of a device's folders does)
pub const KINDS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "avif", "tif", "tiff", "dng", "nef", "cr2", "cr3", "arw", "raf", "orf", "rw2",
    "mp4", "mov", "m4v", "3gp", "avi", "mkv", "webm",
];

pub fn is_media(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| KINDS.iter().any(|k| k.eq_ignore_ascii_case(ext)))
}

/// Something done in the Photos folder, or across its edge
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Rename { entry: [u8; 32], name: String },
    Delete { entry: [u8; 32] },
    /// moved out of the drive: the system downloaded it first
    MoveOut { entry: [u8; 32] },
    /// moved from Photos into Files
    ToFiles { entry: [u8; 32], to: Spot },
    /// moved or copied from Files into Photos
    FromFiles { from: Spot, version: Option<VersionId> },
    /// a new file dropped in
    DropIn { name: String, stage: StageId },
    /// another program rewrote a photo's bytes
    Rewrite { entry: [u8; 32], stage: StageId },
    /// a folder dropped in: every file in it, at any depth, by its path in it
    DropFolder { files: Vec<(String, StageId)> },
}

/// The one library change an action is
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// the entry's name changes; nothing else
    Rename { entry: [u8; 32], name: String },
    /// to Trash, kept for Trash's time and restorable
    Trash { entry: [u8; 32] },
    /// downloaded by the system first, then to Trash
    TrashAfterDownload { entry: [u8; 32] },
    /// "Save to Files" (a reference to the same chunks, no bytes copied),
    /// then the entry to Trash
    SaveToFilesThenTrash { entry: [u8; 32], to: Spot },
    /// an import from storage's copy, as "Add to Photos"
    ImportFromFiles { from: Spot, version: Option<VersionId> },
    /// an import, as the app's: deduplicated by Photos' rules, sent from
    /// the dropped file straight to the boxes
    Import { name: String, stage: StageId },
    /// the same entry gets the new bytes as its original, the old one kept
    /// as its earlier version; albums, favourite and edits kept, and its
    /// date, place and camera read again
    NewOriginal { entry: [u8; 32], stage: StageId },
    /// the photos and videos imported flat; anything else left where it
    /// was, named in the app's notice
    ImportFlat { imports: Vec<(String, StageId)>, left: Vec<String> },
    /// not a photo or video: refused where the system lets the drive
    /// refuse, else kept on this device with an error mark
    NotMedia { name: String },
}

/// The library change for an action in the Photos folder
pub fn change(a: Action) -> Change {
    match a {
        Action::Rename { entry, name } => Change::Rename { entry, name },
        Action::Delete { entry } => Change::Trash { entry },
        Action::MoveOut { entry } => Change::TrashAfterDownload { entry },
        Action::ToFiles { entry, to } => Change::SaveToFilesThenTrash { entry, to },
        Action::FromFiles { from, .. } if !is_media(&from.path) => Change::NotMedia { name: from.name().to_string() },
        Action::FromFiles { from, version } => Change::ImportFromFiles { from, version },
        Action::DropIn { name, .. } if !is_media(&name) => Change::NotMedia { name },
        Action::DropIn { name, stage } => Change::Import { name, stage },
        Action::Rewrite { entry, stage } => Change::NewOriginal { entry, stage },
        Action::DropFolder { files } => {
            let (media, other): (Vec<_>, Vec<_>) = files.into_iter().partition(|(p, _)| is_media(p));
            Change::ImportFlat {
                imports: media.into_iter().map(|(p, s)| (p.rsplit('/').next().unwrap_or(&p).to_string(), s)).collect(),
                left: other.into_iter().map(|(p, _)| p).collect(),
            }
        }
    }
}
