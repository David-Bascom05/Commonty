//! The one place where a part of Photos says which photos it still needs: a
//! group two approvals took whole, a collage that shows a photo. Asked before
//! a photo leaves Trash for good, and before an original goes.
use crate::Blobs;
use commonty_photos_core::library::Library;
use std::collections::BTreeSet;
use std::sync::Arc;

type Id = [u8; 32];

/// What must keep its original
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// the original of each of these photos, one deleted for good too
    pub photos: BTreeSet<Id>,
    /// originals by their name in storage, without the folder
    pub contents: BTreeSet<String>,
}

/// A part of Photos that is asked. It is asked with no library held, so it
/// may read and write. What it cannot say is an error: then nothing goes
pub trait Part: Send + Sync {
    /// Which of `leaving` stay in Trash. What the part wants to keep of the
    /// others is kept before it answers
    fn stays(&self, b: &dyn Blobs, lib: &Library, leaving: &[Id]) -> Result<BTreeSet<Id>, String> { let _ = (b, lib, leaving); Ok(BTreeSet::new()) }
    /// These are deleted for good now
    fn gone(&self, b: &dyn Blobs, ids: &[Id]) { let _ = (b, ids); }
    /// What needs an original by now
    fn needs(&self, b: &dyn Blobs) -> Result<Needs, String> { let _ = b; Ok(Needs::default()) }
}

/// Every part that is asked: a new one is a line here
pub(crate) fn all() -> Vec<Arc<dyn Part>> { vec![Arc::new(Approved)] }

/// Of a group of photos two approvals took whole, those on their way back
struct Approved;
impl Part for Approved {
    fn stays(&self, _: &dyn Blobs, lib: &Library, _: &[Id]) -> Result<BTreeSet<Id>, String> { Ok(commonty_photos_core::approval::lost(lib)) }
}

pub(crate) fn stays(parts: &[Arc<dyn Part>], b: &dyn Blobs, lib: &Library, leaving: &[Id]) -> Result<BTreeSet<Id>, String> {
    let mut out = BTreeSet::new();
    if leaving.is_empty() { return Ok(out); }
    for p in parts { out.append(&mut p.stays(b, lib, leaving)?); }
    Ok(out)
}

pub(crate) fn needs(parts: &[Arc<dyn Part>], b: &dyn Blobs, mut of: Needs) -> Result<Needs, String> {
    for p in parts {
        let mut n = p.needs(b)?;
        of.photos.append(&mut n.photos);
        of.contents.append(&mut n.contents);
    }
    Ok(of)
}
