//! An entry made like another's: a video drawn anew from one that stays as it
//! is, saved beside it. (A video cut shorter asks for the same, trimmed.rs.)
use super::{make, Made, Ready, Upload};
use crate::Given;
use commonty_photos_core::library::Item;

/// The file made ready to be stored, and the picture it is seen by.
pub fn made(fp_key: &[u8; 32], of: &Item, bytes: Vec<u8>, picture: &[u8]) -> Made<'static> {
    let mut m = make(fp_key, Upload { name: of.name.clone(), bytes, from: of.from.clone(), modified: of.taken, given: Given::default() });
    if let Ok(r) = commonty_photos_render::picture(picture, 1) { m.renditions = Some(r); }
    m
}

impl Ready {
    /// With what is known of the other: its date, place, caption and the
    /// rest, and hidden where that is, from its first moment.
    pub fn beside(self, of: &Item) -> Ready {
        let n = self.item;
        Ready { item: Item { id: n.id, fp: n.fp, content: n.content, bytes: n.bytes, width: n.width, height: n.height, kind: n.kind, media: n.media, duration_ms: n.duration_ms, trashed: None, edits: None, changed: n.changed, other: n.other, ..of.clone() }, ..self }
    }
}
