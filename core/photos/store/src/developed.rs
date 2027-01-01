//! The pictures kept of a raw file, once it is developed (photos-types.md).
//! Devices keep a larger picture by its name for good, so the developed ones
//! have names of their own beside the camera's, and no device goes on showing
//! what it had.
use crate::library::{half_name, screen_name};
use crate::{Blobs, Photos, Shared};
use commonty_photos_core::library::Item;
use commonty_photos_render::Renditions;

type Id = [u8; 32];

// made of the photo's id, and told apart from every photo's
fn beside(id: &Id) -> Id { *blake3::hash(&[&b"a raw file developed"[..], id].concat()).as_bytes() }

/// The names of its larger pictures: a screen's, and half of it
pub(crate) fn shown(i: &Item) -> [String; 2] {
    let id = if i.developed() { beside(&i.id) } else { i.id };
    [screen_name(&id), half_name(&id)]
}

/// All it may have, for a photo that goes: another device may have developed
/// it meanwhile
pub(crate) fn every(id: &Id) -> [String; 4] {
    let d = beside(id);
    [screen_name(id), half_name(id), screen_name(&d), half_name(&d)]
}

impl Shared {
    /// The pictures of it developed, which it is shown by from now on. Said of
    /// the entry last: one stopped on the way is developed again.
    pub fn add_developed(&self, b: &dyn Blobs, id: &Id, r: &Renditions, now: i64) -> Result<(), String> {
        Photos::send_screens(b, &beside(id), r)?;
        self.tiled(b, id, r)?;
        self.write().change(b, id, now, |l| {
            let i = l.items.get_mut(&hex::encode(id)).ok_or("no such photo")?;
            i.set_developed();
            // (a camera may cut its own picture)
            (i.width, i.height) = (r.width, r.height);
            Ok(())
        })
    }
}
