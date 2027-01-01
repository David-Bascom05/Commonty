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

/// What stays in Trash for now
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stays {
    pub photos: BTreeSet<Id>,
    /// what the person is told where one of them stays for something that
    /// went wrong
    pub failed: Option<String>,
}

/// A part of Photos that is asked. It is asked with no library held, so it
/// may read and write. What it cannot say is an error: then nothing goes
pub trait Part: Send + Sync {
    /// Which of `leaving` stay in Trash. What the part wants to keep of the
    /// others is kept before it answers
    fn stays(&self, b: &dyn Blobs, lib: &Library, leaving: &[Id]) -> Result<Stays, String> { let _ = (b, lib, leaving); Ok(Stays::default()) }
    /// These are deleted for good now; the library before that, and as it is
    fn gone(&self, b: &dyn Blobs, was: &Library, is: &Library, ids: &[Id]) { let _ = (b, was, is, ids); }
    /// What needs an original by now
    fn needs(&self, b: &dyn Blobs) -> Result<Needs, String> { let _ = b; Ok(Needs::default()) }
}

/// Every part that is asked: a new one is a line here
pub(crate) fn all() -> Vec<Arc<dyn Part>> { vec![Arc::new(Approved), Arc::new(crate::library::collages::Collages)] }

/// Of a group of photos two approvals took whole, those on their way back
struct Approved;
impl Part for Approved {
    fn stays(&self, _: &dyn Blobs, lib: &Library, _: &[Id]) -> Result<Stays, String> { Ok(Stays { photos: commonty_photos_core::approval::lost(lib), failed: None }) }
}

pub(crate) fn stays(parts: &[Arc<dyn Part>], b: &dyn Blobs, lib: &Library, leaving: &[Id]) -> Result<Stays, String> {
    let mut out = Stays::default();
    if leaving.is_empty() { return Ok(out); }
    for p in parts {
        let mut s = p.stays(b, lib, leaving)?;
        out.photos.append(&mut s.photos);
        out.failed = out.failed.or(s.failed);
    }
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
