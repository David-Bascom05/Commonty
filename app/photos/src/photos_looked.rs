//! What is new in the shared albums since the person last looked
//! (docs/design/photos-shared-albums.md, What is new; the record is
//! commonty_photos_store::looked). One door: what is new (`fresh`), and that
//! it was looked at (`looked`).
use crate::photos_talk::{change, load, named};
use crate::prelude::*;
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_photos_store::looked;
use commonty_photos_store::news::{mark, What};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

// how much is new in each album for its card in the list: whether it was never
// looked at, photos, comments. Made anew from the albums kept here
const FRESH: &str = "shared/fresh";
type Cards = BTreeMap<String, (bool, usize, usize)>;

struct Fresh {
    first: bool,
    // each new photo, and what each new comment is on, with its mark
    photos: Vec<(String, String)>,
    comments: Vec<(String, String)>,
    there: BTreeSet<String>,
}

// from what this device keeps of the album
fn fresh(d: &Device, album: &str) -> Result<Fresh, String> {
    let kept = d.shared_cache_get(&format!("a/{album}")).unwrap_or(Value::Null);
    let of = |id: String, m: String| (id, m);
    let photos: Vec<(String, String)> = kept["entries"].as_array().into_iter().flatten().filter(|e| e["by"] != "You").filter_map(|e| e["id"].as_str())
        .map(|id| of(id.to_string(), mark(What::Photo, id))).collect();
    let comments: Vec<(String, String)> = crate::photos_talk::of_others(d, album)?.into_iter().map(|l| of(l.on, mark(What::Comment, &l.id))).collect();
    let there: BTreeSet<String> = photos.iter().chain(&comments).map(|x| x.1.clone()).collect();
    let seen = looked::read(&crate::photos::Store(d), album)?;
    let first = seen.is_none();
    let seen = seen.unwrap_or_default();
    let new = |v: Vec<(String, String)>| v.into_iter().filter(|x| !seen.contains(&x.1)).collect::<Vec<_>>();
    Ok(Fresh { first: first && !there.is_empty(), photos: new(photos), comments: new(comments), there })
}

/// An album's card counted anew (it was read, or looked at on another device)
pub(crate) fn count(d: &Device, album: &str) {
    let r = fresh(d, album).and_then(|f| {
        let now = (f.first, f.photos.len(), f.comments.len());
        if load::<Cards>(d, FRESH)?.get(album) == Some(&now) { return Ok(()); }
        change(d, FRESH, |c: &mut Cards| { c.insert(album.to_string(), now); })
    });
    if let Err(e) = r { eprintln!("photos: what is new in an album not counted: {e}"); }
}

/// After a sync: what was looked at on another device is new no more
pub(crate) fn again(d: &Device) {
    if d.photos_unlocked().is_err() || !crate::photos::used_here(d) { return; }
    for (album, (first, photos, comments)) in load::<Cards>(d, FRESH).unwrap_or_default() {
        if first || photos + comments > 0 { count(d, &album); }
    }
}

/// The list's cards, each with how much is new in it
pub(crate) fn cards(d: &Device, mut list: Value) -> Value {
    let fresh: Cards = load(d, FRESH).unwrap_or_default();
    for card in list.as_array_mut().into_iter().flatten() {
        if let Some((first, photos, comments)) = card["album"].as_str().and_then(|a| fresh.get(a)) {
            card["new"] = json!({ "first": first, "photos": photos, "comments": comments });
        }
    }
    list
}

/// What is new in one album, with the marks `looked` takes once it was shown
pub(crate) fn new(d: &Device, ns: &Namespace) -> Result<Value, String> {
    let f = fresh(d, &named(ns))?;
    let marks: Vec<&String> = f.photos.iter().chain(&f.comments).map(|x| &x.1).collect();
    Ok(json!({ "first": f.first, "marks": marks, "photos": f.photos.iter().map(|x| &x.0).collect::<Vec<_>>(), "comments": f.comments.iter().map(|x| &x.0).collect::<Vec<_>>() }))
}

/// The person has seen these marks
pub(crate) fn looked(d: &Device, ns: &Namespace, marks: &Value) -> Result<(), String> {
    let album = named(ns);
    let marks: BTreeSet<String> = marks.as_array().into_iter().flatten().filter_map(|m| m.as_str()).map(String::from).collect();
    if marks.is_empty() { return Ok(()); }
    let there = fresh(d, &album)?.there;
    // only what the album has: nothing else is remembered
    let marks: BTreeSet<String> = marks.intersection(&there).cloned().collect();
    looked::add(&crate::photos::Store(d), &album, &marks, &there)?;
    count(d, &album);
    Ok(())
}
