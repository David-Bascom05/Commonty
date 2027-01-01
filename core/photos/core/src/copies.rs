//! A photo saved with an edit is an entry of its own beside the one it was
//! made from (photos.md, Saving an edit): which one that is, is said in the
//! entry, and only read and written here.
use crate::fingerprint;
use crate::library::Item;

const KEY: &str = "copyOf";

/// The entry this one is an edited copy of; none for a photo that is none.
pub fn original_of(i: &Item) -> Option<[u8; 32]> { i.other.get(KEY)?.as_str().and_then(fingerprint::parse) }

/// A new entry for a copy of `of`: its date, place, caption and all else that
/// is known of it, hidden where it is, over the same stored original. A copy
/// of a copy is of the same original. Not a favourite, and in no album.
pub fn copy(of: &Item, id: [u8; 32]) -> Item {
    let mut i = Item { id, favourite: false, trashed: None, edits: None, ..of.clone() };
    i.other.insert(KEY.into(), hex::encode(original_of(of).unwrap_or(of.id)).into());
    i
}

/// It stands by itself from now on: its original is a file of its own.
pub fn alone(i: &mut Item) { i.other.remove(KEY); }
