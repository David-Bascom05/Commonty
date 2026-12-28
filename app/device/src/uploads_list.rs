//! The uploads' queue on this device's disk (docs/design/files.md, Uploads):
//! what the person gave and how far it is, so that a crash, a power cut, a
//! lock or a restart loses none of it. One file of notes, each sealed to the
//! device's key, written one after another; the bytes themselves stay where
//! they are on the computer. Whatever of its end is cut off costs nothing: a
//! file is looked for in storage before it goes in again.
use crate::uploads::How;
use crate::uploads_folder::Known;
use commonty_storage::boxes::atomic_write;
use commonty_storage::kept;
use commonty_storage::keys::{seal_to, DeviceKey, Key};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use zeroize::Zeroizing;

/// Its name in the device's folder
pub(crate) const LIST: &str = "uploads";

/// What stays out of an upload, and is named at its end
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Out {
    Link,
    /// an empty folder, where Files makes none (files.rs, ARRANGES)
    Empty,
    /// a pipe, a socket or a device
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Note {
    /// given, and not looked through yet
    Root { n: u64, at: OsString, name: String, #[serde(default)] space: Option<String> },
    Looked { n: u64 },
    /// one file, of a root or by itself, on the computer (`at`) or the
    /// person's own in storage (`own`); neither: its bytes were in memory
    File { id: u64, root: Option<u64>, at: Option<OsString>, #[serde(default)] own: Option<String>, name: String, #[serde(default)] space: Option<String>, size: u64 },
    Answered { id: u64, how: How },
    /// a folder things go into, and what it is known by (uploads_folder.rs)
    Folder { name: String, known: Known },
    /// it is called this now, for all that is still to come of the roots up
    /// to the number `upto`
    Went { from: String, to: String, upto: u64 },
    /// about to go in under this name, beside the one that has its own
    As { id: u64, name: String },
    In { id: u64 },
    /// not to go in after all
    Off { id: u64 },
    Paused(bool),
    Out { name: String, what: Out },
    Seen,
    /// counted anew: so many are in, of so many bytes
    Counts { done: u64, sent: u64 },
    /// nothing of what was before
    Stopped,
}

fn record(to: &Key, notes: &[Note]) -> Result<Vec<u8>, String> {
    let plain = Zeroizing::new(serde_json::to_vec(notes).map_err(|e| e.to_string())?);
    let sealed = seal_to(to, &plain).map_err(|e| e.to_string())?;
    let mut out = (sealed.len() as u32).to_le_bytes().to_vec();
    out.extend(sealed);
    Ok(out)
}

/// The notes there are, up to the first that is not whole. When one is whole
/// and does not open, or not even the first is whole, the list is set aside. An error: it
/// cannot be read now, and nothing is to be written over it
pub(crate) fn read(dir: &Path, key: &dyn DeviceKey) -> Result<Vec<Note>, String> {
    let path = dir.join(LIST);
    let bytes = kept::read(&path).map_err(|e| e.to_string())?.unwrap_or_default();
    let (mut left, mut notes) = (&bytes[..], Vec::new());
    while let Some((len, rest)) = left.split_first_chunk::<4>() {
        let len = u32::from_le_bytes(*len) as usize;
        let Some(sealed) = rest.get(..len) else { break };
        let Some(some) = key.unseal(sealed).ok().map(Zeroizing::new).and_then(|p| serde_json::from_slice::<Vec<Note>>(&p).ok()) else {
            kept::set_aside(&path, &bytes).map_err(|e| e.to_string())?;
            break;
        };
        notes.extend(some);
        left = &rest[len..];
    }
    if notes.is_empty() && !bytes.is_empty() {
        kept::set_aside(&path, &bytes).map_err(|e| e.to_string())?;
    }
    Ok(notes)
}

/// The whole list anew; none for no notes
pub(crate) fn write(dir: &Path, to: &Key, notes: &[Note]) -> Result<(), String> {
    if notes.is_empty() {
        return match std::fs::remove_file(dir.join(LIST)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let mut all = Vec::new();
    for some in notes.chunks(500) {
        all.extend(record(to, some)?);
    }
    atomic_write(dir, LIST, &all, None).map_err(|e| e.to_string())
}

/// More at its end; what does not go in whole is taken off again, as nothing
/// after it would be read
pub(crate) fn add(dir: &Path, to: &Key, notes: &[Note]) -> Result<(), String> {
    let new = record(to, notes)?;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(LIST)).map_err(|e| e.to_string())?;
    let had = f.metadata().map_err(|e| e.to_string())?.len();
    f.write_all(&new).and_then(|()| f.sync_data()).map_err(|e| {
        let _ = f.set_len(had);
        e.to_string()
    })
}
