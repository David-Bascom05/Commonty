//! The pictures kept of a raw file, once it is developed (photos-types.md).
//! Devices keep a larger picture by its name for good, so the developed ones
//! have names of their own beside the camera's, and no device goes on showing
//! what it had.
use crate::library::{half_name, screen_name};
use crate::{Blobs, Photos, Shared};
use commonty_photos_core::{developed::Look, library::Item};
use commonty_photos_render::Renditions;

type Id = [u8; 32];

// made of the photo's id, and told apart from every photo's
fn beside(id: &Id, look: Look) -> Id {
    let way: &[u8] = match look { Look::Plain => b"a raw file developed", Look::Camera => b"a raw file developed, its camera's look" };
    *blake3::hash(&[way, id].concat()).as_bytes()
}

/// The names of its larger pictures: a screen's, and half of it
pub(crate) fn shown(i: &Item) -> [String; 2] {
    let id = i.developed().map_or(i.id, |look| beside(&i.id, look));
    [screen_name(&id), half_name(&id)]
}

/// All it may have, for a photo that goes: another device may have developed
/// it meanwhile, either way
pub(crate) fn every(id: &Id) -> Vec<String> {
    std::iter::once(*id).chain(Look::ALL.map(|l| beside(id, l))).flat_map(|n| [screen_name(&n), half_name(&n)]).collect()
}

impl Shared {
    /// The pictures of it developed, which it is shown by from now on. Said of
    /// the entry last: one stopped on the way is developed again.
    pub fn add_developed(&self, b: &dyn Blobs, id: &Id, r: &Renditions, look: Look, now: i64) -> Result<(), String> {
        Photos::send_screens(b, &beside(id, look), r)?;
        self.tiled(b, id, r)?;
        self.write().change(b, id, now, |l| {
            let i = l.items.get_mut(&hex::encode(id)).ok_or("no such photo")?;
            i.set_developed(look);
            // (a camera may cut its own picture)
            (i.width, i.height) = (r.width, r.height);
            Ok(())
        })
    }
}
