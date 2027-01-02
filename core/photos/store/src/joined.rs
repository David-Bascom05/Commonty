//! An entry or an album as two devices left it, joined field by field from
//! what both were made from, so a favourite on the phone and a caption typed
//! on the computer are both kept. Fields this version does not know are kept.
use commonty_photos_core::copies;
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

fn dates(was: Option<&Value>, x: Option<&Value>, y: Option<&Value>) -> Option<Value> {
    use commonty_photos_core::dates::{join, Dates};
    let read = |v: Option<&Value>| v.and_then(|v| serde_json::from_value::<Dates>(v.clone()).ok());
    match (read(x), read(y)) {
        (Some(a), Some(b)) => serde_json::to_value(join(read(was).as_ref(), &a, &b)).ok(),
        _ => greater(x, y),
    }
}

/// Two copies of an entry. A field both changed is the later device's; one
/// both changed whether it is in Trash stays out of it. Where they hold
/// different files, the file and its edit are one field: an edit belongs to
/// the file it was drawn on.
pub fn entry(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let changed = |x: &[u8]| serde_json::from_slice::<Item>(x).ok().map(|i| i.changed);
    let (at, bt) = (changed(a)?, changed(b)?);
    let all = join::<Item>(base, a, b, |key, was, x, y| match () {
        // what each device said of when and where: none of it is lost
        _ if key == "dates" => dates(was, x, y),
        _ if key == "trashed" && [x, y].contains(&Some(&Value::Null)) => Some(Value::Null),
        _ if at > bt => x.cloned(),
        _ if bt > at => y.cloned(),
        _ => greater(x, y),
    })?;
    let (fa, fb) = (fields::<Item>(a)?, fields::<Item>(b)?);
    if fa.get("content") == fb.get("content") { return Some(all); }
    let was = match base { Some(x) => Some(copies::file_of(&fields::<Item>(x)?)), None => None };
    let (x, y) = (copies::file_of(&fa), copies::file_of(&fb));
    let (won, lost) = if was.as_ref() == Some(&y) { (x, None) } else if was.as_ref() == Some(&x) { (y, None) }
        else if (at, x.to_string()) >= (bt, y.to_string()) { (x, Some(y)) } else { (y, Some(x)) };
    let mut out: Fields = serde_json::from_slice(&all).ok()?;
    copies::with_file(&mut out, &won, lost.as_ref(), [&fa, &fb]);
    serde_json::to_vec(&out).ok()
}

/// Two copies of an album's details: a field one changed is its value
pub fn details(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    join::<Details>(base, a, b, |_, _, x, y| greater(x, y))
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
        // one order, whichever way round
        let text = [&x, &y].map(|v| Value::Array(v.clone()).to_string());
        let (first, second) = if text[0] >= text[1] { (x, y) } else { (y, x) };
        let ids = |l: &[Value]| l.iter().filter_map(|i| i.as_str().map(str::to_string)).collect::<BTreeSet<String>>();
        let (was, in_first, in_second) = (ids(&was), ids(&first), ids(&second));
        let new = |i: &Value| i.as_str().is_some_and(|i| !was.contains(i));
        let held = |l: &BTreeSet<String>, i: &Value| i.as_str().is_some_and(|i| l.contains(i));
        let mut out: Vec<Value> = first.iter().filter(|i| held(&in_second, i) || new(i)).cloned().collect();
        out.extend(second.iter().filter(|i| !held(&in_first, i) && new(i)).cloned());
        Some(Value::Array(out))
    })
}

/// Two copies of a pack of grid pictures: those either device added are in
/// it, and one either took out is not
pub fn pack(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    use commonty_photos_core::pack::{build, ids, table, tiles};
    let was: BTreeSet<[u8; 32]> = match base { Some(p) => ids(p).ok()?.into_iter().collect(), None => BTreeSet::new() };
    let held = |p: &[u8]| table(p).ok().map(|t| t.into_iter().map(|(id, _)| id).collect::<BTreeSet<_>>());
    let (in_a, in_b) = (held(a)?, held(b)?);
    // by id, and of two pictures of one photo the greater: one result,
    // whichever way round
    let mut all: std::collections::BTreeMap<[u8; 32], Vec<u8>> = Default::default();
    for (id, t) in tiles(a).ok()?.into_iter().chain(tiles(b).ok()?) {
        if was.contains(&id) && !(in_a.contains(&id) && in_b.contains(&id)) { continue; }
        let there = all.entry(id).or_default();
        if t > *there { *there = t; }
    }
    Some(build(&all.iter().map(|(id, t)| (*id, t.as_slice())).collect::<Vec<_>>()))
}
