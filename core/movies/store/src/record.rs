//! The library's records as several devices leave them: each a JSON object,
//! joined field by field from what both sides were made from, so one device's
//! rename and another's Trash are both kept.
use crate::Blobs;
use commonty_movies_core::progress::Record;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{Map, Value};

type Object = Map<String, Value>;

fn object(b: &[u8]) -> Option<Object> {
    serde_json::from_slice(b).ok()
}

/// Each field as the side that changed it left it; where both did, or there
/// is no base: not trashed over trashed, else a value over none, else the
/// greater (the later, for a time). Fields this release does not know are
/// kept
pub fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (a, b) = (object(a)?, object(b)?);
    let base = match base {
        Some(x) => Some(object(x)?),
        None => None,
    };
    let mut out = Object::new();
    for key in a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>() {
        let (x, y) = (a.get(key), b.get(key));
        let was = base.as_ref().map(|o| o.get(key));
        let v = if x == y || was == Some(y) {
            x
        } else if was == Some(x) {
            y
        } else if key == "trashed" && (x.is_none() || y.is_none()) {
            None
        } else {
            match (x, y) {
                (Some(x), Some(y)) => Some(if greater(x, y) { x } else { y }),
                (x, y) => x.or(y),
            }
        };
        if let Some(v) = v {
            out.insert(key.clone(), v.clone());
        }
    }
    serde_json::to_vec(&out).ok()
}

// numbers as numbers (10 is over 9), anything else by its text
fn greater(x: &Value, y: &Value) -> bool {
    match (x.as_i64(), y.as_i64()) {
        (Some(x), Some(y)) => x >= y,
        _ => x.to_string().cmp(&y.to_string()).is_ge(),
    }
}

/// A person's record of a title: its own merge (progress.rs)
pub fn join_progress(_base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<Record>(x).ok();
    serde_json::to_vec(&read(a)?.merge(&read(b)?)).ok()
}

/// The record at `name` read fresh, `change`d and written over what was read;
/// a new one (the default) only for a map of marks, which starts empty
pub fn change<T: Serialize + DeserializeOwned + Fresh>(b: &dyn Blobs, name: &str, mut change: impl FnMut(&mut T)) -> Result<T, String> {
    // storage reads a deleted one as it last was: written, it would be back
    if T::fresh().is_none() && !there(b, name)? {
        return Err("it is no longer in the library".into());
    }
    let bytes = b.update(name, join, &mut |now| {
        let mut v: T = match now {
            Some(x) => serde_json::from_slice(x).map_err(|e| format!("{name} cannot be read, so it is kept: {e}"))?,
            None => T::fresh().ok_or("it is no longer in the library")?,
        };
        change(&mut v);
        serde_json::to_vec(&v).map(Some).map_err(|e| e.to_string())
    })?;
    serde_json::from_slice(&bytes.ok_or("it is no longer in the library")?).map_err(|e| e.to_string())
}

/// Whether storage has the record, and not only what it was
pub fn there(b: &dyn Blobs, name: &str) -> Result<bool, String> {
    Ok(b.list(name)?.iter().any(|(n, _)| n == name))
}

/// What stands in for a record not there
pub trait Fresh: Sized {
    fn fresh() -> Option<Self> {
        None
    }
}
impl Fresh for commonty_movies_core::library::Title {}
impl Fresh for commonty_movies_core::library::Video {}
impl Fresh for std::collections::BTreeMap<String, i64> {
    fn fresh() -> Option<Self> {
        Some(Self::new())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_later_of_two_times_wins_however_long_each_is() {
        for (a, b) in [(9, 10), (10, 9)] {
            let (a, b) = (format!("{{\"added\":{a}}}"), format!("{{\"added\":{b}}}"));
            assert_eq!(super::join(None, a.as_bytes(), b.as_bytes()).unwrap(), br#"{"added":10}"#);
        }
    }
}
