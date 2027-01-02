//! A photo saved with an edit is an entry of its own beside the one it was
//! made from (photos.md, Saving an edit): which one that is, is said in the
//! entry, and only read and written here.
use crate::fingerprint;
use crate::library::Item;
use serde_json::{Map, Value};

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
    for k in [KEY, INSTEAD] { i.other.remove(k); }
    i
}

/// It stands by itself from now on: its original is a file of its own.
pub fn alone(i: &mut Item) { i.other.remove(KEY); }

/// What of an entry says which file it is and how that is shown. A copy that
/// becomes a file of its own changes them together, so two devices' entries
/// are joined with all of them from one (the store's joined.rs).
const FILE: [&str; 10] = ["content", "fp", "bytes", "width", "height", "media", "name", "kind", "edits", KEY];
const INSTEAD: &str = "fileInstead";

/// That part of an entry's fields.
pub fn file_of(i: &Map<String, Value>) -> Value { Value::Object(FILE.iter().filter_map(|k| Some(((*k).into(), i.get(*k)?.clone()))).collect()) }

/// The fields with the file `won`; the one it took the place of is kept beside
/// it until it is known that `won` is stored (the store's copies.rs).
pub fn with_file(i: &mut Map<String, Value>, won: &Value, lost: Option<&Value>, before: [&Map<String, Value>; 2]) {
    for k in FILE { match won.get(k) { Some(v) => i.insert(k.into(), v.clone()), None => i.remove(k) }; }
    let mut beside: Vec<Value> = before.iter().filter_map(|b| b.get(INSTEAD)?.as_array()).flatten().chain(lost).cloned().collect();
    beside.sort_by_key(Value::to_string);
    beside.dedup();
    beside.retain(|f| f["content"] != won["content"]);
    if beside.is_empty() { i.remove(INSTEAD); } else { i.insert(INSTEAD.into(), beside.into()); }
}

/// The stored originals kept beside this entry's own.
pub fn beside(i: &Item) -> Vec<&str> { i.other.get(INSTEAD).and_then(Value::as_array).into_iter().flatten().filter_map(|f| f["content"].as_str()).collect() }
/// Every stored original an entry may need.
pub fn contents(i: &Item) -> impl Iterator<Item = &str> { std::iter::once(i.content.as_str()).chain(beside(i)) }

/// Its own file is the one with this key, and none is beside it.
pub fn settled(i: &Item, content: &str) -> Option<Item> {
    let Value::Object(mut f) = serde_json::to_value(i).ok()? else { return None };
    let all = f.remove(INSTEAD)?;
    if content != i.content {
        let won = all.as_array()?.iter().find(|x| x["content"] == content)?;
        for k in FILE { match won.get(k) { Some(v) => f.insert(k.into(), v.clone()), None => f.remove(k) }; }
    }
    serde_json::from_value(Value::Object(f)).ok()
}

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
