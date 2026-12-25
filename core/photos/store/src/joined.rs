//! An entry or an album as two devices left it, joined field by field from
//! what both were made from, so a favourite on the phone and a caption typed
//! on the computer are both kept. Fields this version does not know are kept.
use commonty_photos_core::library::{Album, Details, Item};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

type Fields = Map<String, Value>;

// every field, with what an older version left out filled in; none if the
// bytes are not a `T`
fn fields<T: Serialize + DeserializeOwned>(bytes: &[u8]) -> Option<Fields> {
    let raw: Fields = serde_json::from_slice(bytes).ok()?;
    let Value::Object(mut all) = serde_json::to_value(serde_json::from_slice::<T>(bytes).ok()?).ok()? else { return None };
    for (k, v) in raw {
        all.entry(k).or_insert(v);
    }
    Some(all)
}

// each field as the side that changed it left it; `both` chooses where both did
fn join<T: Serialize + DeserializeOwned>(base: Option<&[u8]>, a: &[u8], b: &[u8], both: impl Fn(&str, Option<&Value>, Option<&Value>, Option<&Value>) -> Option<Value>) -> Option<Vec<u8>> {
    let (a, b) = (fields::<T>(a)?, fields::<T>(b)?);
    let base = match base {
        Some(x) => Some(fields::<T>(x)?),
        None => None,
    };
    let mut out = Fields::new();
    for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        let (x, y) = (a.get(key), b.get(key));
        let was = base.as_ref().map(|o| o.get(key));
        let v = if x == y || was == Some(y) {
            x.cloned()
        } else if was == Some(x) {
            y.cloned()
        } else {
            both(key, was.flatten(), x, y)
        };
        if let Some(v) = v {
            out.insert(key.clone(), v);
        }
    }
    serde_json::to_vec(&out).ok()
}

// the same whichever way round: by its text
fn greater(x: Option<&Value>, y: Option<&Value>) -> Option<Value> {
    let text = |v: Option<&Value>| v.map(Value::to_string);
    if text(x) >= text(y) { x.cloned() } else { y.cloned() }
}

/// Two copies of an entry. A field both changed is the later device's; one
/// both changed whether it is in Trash stays out of it.
pub fn entry(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let changed = |x: &[u8]| serde_json::from_slice::<Item>(x).ok().map(|i| i.changed);
    let (at, bt) = (changed(a)?, changed(b)?);
    join::<Item>(base, a, b, |key, _, x, y| match () {
        _ if key == "trashed" && [x, y].contains(&Some(&Value::Null)) => Some(Value::Null),
        _ if at > bt => x.cloned(),
        _ if bt > at => y.cloned(),
        _ => greater(x, y),
    })
}

/// Two copies of an album's details: a field one changed is its value. Of
/// two descriptions written at once the later is it, and the other is kept
pub fn details(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    // with nothing both were made from, an empty field is one nobody set
    let none = serde_json::to_vec(&Details::default()).ok()?;
    let base = base.unwrap_or(&none);
    let read = |x: &[u8]| serde_json::from_slice::<Details>(x).ok();
    let (was, x, y) = (read(base)?, read(a)?, read(b)?);
    let mut out: Fields = serde_json::from_slice(&join::<Details>(Some(base), a, b, |_, _, x, y| greater(x, y))?).ok()?;
    let mut aside: BTreeSet<String> = x.about_was.iter().chain(&y.about_was).cloned().collect();
    let mut about = out.get("about").and_then(Value::as_str).unwrap_or_default().to_string();
    if x.about != y.about && x.about != was.about && y.about != was.about {
        let (later, earlier) = if (x.about_at, &x.about) >= (y.about_at, &y.about) { (&x, &y) } else { (&y, &x) };
        about.clone_from(&later.about);
        out.insert("about".into(), Value::String(about.clone()));
        out.insert("about_at".into(), later.about_at.into());
        aside.insert(earlier.about.clone());
    } else if x.about == y.about {
        out.insert("about_at".into(), x.about_at.max(y.about_at).into());
    }
    aside.remove(&about);
    aside.remove("");
    out.remove("about_was");
    if !aside.is_empty() {
        out.insert("about_was".into(), aside.into_iter().map(Value::String).collect());
    }
    if out.get("about_at").and_then(Value::as_i64) == Some(0) {
        out.remove("about_at");
    }
    serde_json::to_vec(&out).ok()
}

/// Two copies of an album: photos either device put in are in it, and one
/// either took out is not
pub fn album(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    join::<Album>(base, a, b, |key, was, x, y| {
        let list = |v: Option<&Value>| v.and_then(Value::as_array).cloned();
        let (Some(x), Some(y)) = (list(x), list(y)) else { return greater(x, y) };
        if key != "items" {
            return greater(Some(&Value::Array(x)), Some(&Value::Array(y)));
        }
        let was = list(was).unwrap_or_default();
        let ids = |l: &[Value]| l.iter().filter_map(|i| i.as_str().map(str::to_string)).collect::<BTreeSet<String>>();
        let held = |l: &BTreeSet<String>, i: &Value| i.as_str().is_some_and(|i| l.contains(i));
        // whether this side put what it was made from into another order
        let reordered = |l: &[Value]| {
            let (mine, before) = (ids(l), ids(&was));
            !l.iter().filter(|i| held(&before, i)).eq(was.iter().filter(|i| held(&mine, i)))
        };
        // the order of the side that made one; else one order, whichever way round
        let text = [&x, &y].map(|v| Value::Array(v.clone()).to_string());
        let (first, second) = match (reordered(&x), reordered(&y)) {
            (true, false) => (x, y),
            (false, true) => (y, x),
            _ if text[0] >= text[1] => (x, y),
            _ => (y, x),
        };
        let (was, in_first, in_second) = (ids(&was), ids(&first), ids(&second));
        let new = |i: &Value| i.as_str().is_some_and(|i| !was.contains(i));
        let mut out: Vec<Value> = first.iter().filter(|i| held(&in_second, i) || new(i)).cloned().collect();
        out.extend(second.iter().filter(|i| !held(&in_first, i) && new(i)).cloned());
        Some(Value::Array(out))
    })
}

#[cfg(test)]
mod album_tests {
    use super::*;
    use serde_json::json;

    fn text(v: &Value) -> Vec<u8> { serde_json::to_vec(v).unwrap() }
    fn read(b: Option<Vec<u8>>) -> Value { serde_json::from_slice(&b.unwrap()).unwrap() }
    // both ways round: two devices must end with the same
    fn both(f: commonty_storage::merged::Join, base: Option<&Value>, a: &Value, b: &Value) -> Value {
        let base = base.map(text);
        let one = read(f(base.as_deref(), &text(a), &text(b)));
        assert_eq!(one, read(f(base.as_deref(), &text(b), &text(a))), "the order they are joined in matters");
        one
    }

    #[test]
    fn a_first_description_and_a_first_cover_both_stay() {
        let cover = "ab".repeat(32);
        let a = json!({ "about": "Cabin", "cover": null, "by_hand": false });
        let b = json!({ "about": "", "cover": cover, "by_hand": false });
        let j = both(details, None, &a, &b);
        assert_eq!((&j["about"], &j["cover"]), (&json!("Cabin"), &json!(cover)));
    }

    #[test]
    fn of_two_descriptions_the_later_is_shown_and_the_other_is_kept() {
        let at = |about: &str, at: i64| json!({ "about": about, "about_at": at, "cover": null, "by_hand": false });
        // whichever text sorts first, and with or without what both were made from
        for (old, new) in [("Aaa", "Zzz"), ("Zzz", "Aaa")] {
            for base in [None, Some(at("Start", 1))] {
                let j = both(details, base.as_ref(), &at(old, 5), &at(new, 9));
                assert_eq!((&j["about"], &j["about_was"]), (&json!(new), &json!([old])), "{base:?}");
                // joined again with the older copy, it is still so
                let again = both(details, base.as_ref(), &j, &at(old, 5));
                assert_eq!((&again["about"], &again["about_was"]), (&json!(new), &json!([old])), "{base:?} again");
            }
        }
        // one device alone changing it keeps nothing aside
        let j = both(details, Some(&at("Start", 1)), &at("Start", 1), &at("Later", 9));
        assert_eq!((&j["about"], j.get("about_was")), (&json!("Later"), None));
    }

    #[test]
    fn an_order_made_by_hand_stays_when_the_other_device_adds_a_photo() {
        let of = |items: &[u8]| json!({ "name": "A", "created": 1, "items": items.iter().map(|i| format!("{i:02x}").repeat(32)).collect::<Vec<_>>() });
        // every order of three into every other, against a fourth added elsewhere
        let all = [[1, 2, 3], [1, 3, 2], [2, 1, 3], [2, 3, 1], [3, 1, 2], [3, 2, 1]];
        for base in all {
            for order in all.into_iter().filter(|o| *o != base) {
                let mut added = base.to_vec();
                added.push(4);
                let j = both(album, Some(&of(&base)), &of(&order), &of(&added));
                assert_eq!(j["items"], of(&[order[0], order[1], order[2], 4])["items"], "{base:?} {order:?}");
            }
        }
    }
}
