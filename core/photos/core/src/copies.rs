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
/// of a copy is of the same original. Not a favourite, in no album, and not
/// where the other stood among the shots it was taken with.
pub fn copy(of: &Item, id: [u8; 32]) -> Item {
    let mut i = Item { id, favourite: false, trashed: None, edits: None, ..of.clone() };
    i.other.insert(KEY.into(), hex::encode(original_of(of).unwrap_or(of.id)).into());
    i.other.remove("series");
    i
}

/// A new entry for another file made of `of`'s, such as a part of a video: all
/// that is known of that one, and nothing of where its file is.
pub fn apart(of: &Item, id: [u8; 32]) -> Item {
    let mut i = copy(of, id);
    i.other.remove(KEY);
    i
}

/// It stands by itself from now on: its original is a file of its own.
pub fn alone(i: &mut Item) { i.other.remove(KEY); }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_of_the_first_and_stands_nowhere_among_its_shots() {
        let mut of = Item { favourite: true, ..crate::library::item(1, 0) };
        of.other.insert("series".into(), serde_json::json!({ "out": true }));
        of.other.insert("kept".into(), 1.into());
        let c = copy(&copy(&of, [2; 32]), [3; 32]);
        assert!(original_of(&c) == Some([1; 32]) && c.id == [3; 32] && !c.favourite);
        assert!(!c.other.contains_key("series") && c.other["kept"] == 1);
    }
}
