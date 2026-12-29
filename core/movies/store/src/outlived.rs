//! What a person changed of a film while another device deleted it for good.
//! Their change brings it back as long as its file is there; what the app
//! writes by itself (a place, tracks read late, a still) brings nothing back.
//! No clocks: what they changed is seen in the record.
use crate::{original, title_name, Blobs, LAG};
use commonty_movies_core::library::{Kind, Title, Video};
use commonty_storage::merged::Outlived;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// What `settle` did
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// films and episodes a person changed here, whose file went elsewhere: to
    /// be said once
    pub gone: Vec<String>,
    /// records another device wrote and will let go: not shown meanwhile
    pub hidden: BTreeSet<String>,
}

// the fields the app fills in by itself; any other is a person's, one a newer
// release writes too
const OF_THE_APP: [&str; 6] = ["still", "tracks", "duration_ms", "copy", "subtitles", "unread"];

fn by_a_person(o: &Outlived) -> bool {
    let read = |b: &[u8]| serde_json::from_slice::<Map<String, Value>>(b).ok();
    let (Some(before), Some(now)) = (o.before.as_deref().and_then(read), read(&o.now)) else { return true };
    before.keys().chain(now.keys()).any(|k| !OF_THE_APP.contains(&k.as_str()) && before.get(k) != now.get(k))
}

fn read<T: serde::de::DeserializeOwned>(b: &[u8]) -> Option<T> {
    serde_json::from_slice(b).ok()
}

// a record deleted whole, as it last was
fn last<T: serde::de::DeserializeOwned>(b: &dyn Blobs, name: &str) -> Result<Option<T>, String> {
    Ok(b.update(name, crate::record::join, &mut |_| Ok(None))?.as_deref().and_then(read))
}

// it is there again, in or out of Trash as what it belongs to
fn back<T: serde::Serialize>(b: &dyn Blobs, name: &str, v: &T) -> Result<(), String> {
    // written whole: an update to what a deleted one said last is no change
    b.put(name, &serde_json::to_vec(v).map_err(|e| e.to_string())?)?;
    b.stands(name).map(drop)
}

// A film's file, as far as this device's view of storage tells
#[derive(Clone, Copy, PartialEq, Eq)]
enum File {
    There,
    // a device deleted it
    Gone,
    // neither listed nor known to be deleted: not all of storage was read
    Unsure,
}

/// The library's records that outlived a deletion, each to stay or to go: to
/// go only on a new view of storage that knows its file was deleted. One that
/// is only not listed keeps the record as it is. What
/// cannot be done now is done at the next call. `known`: a video's title and
/// original as this device's library has them, where it does
pub fn settle(b: &dyn Blobs, known: &dyn Fn(&str) -> Option<(String, String)>) -> Result<Settled, String> {
    let mut out = Settled::default();
    if b.age().is_none_or(|a| a > LAG) { return Ok(out); }
    let titles: BTreeMap<String, (Outlived, Title)> = b.outlived("movies/t/")?.into_iter().filter_map(|o| Some((o.name.clone(), (read(&o.now)?, o)))).map(|(n, (t, o))| (n, (o, t))).collect();
    let videos: BTreeMap<String, (Outlived, Video)> = b.outlived("movies/v/")?.into_iter().filter_map(|o| Some((o.name.clone(), (read(&o.now)?, o)))).map(|(n, (v, o))| (n, (o, v))).collect();
    if titles.is_empty() && videos.is_empty() { return Ok(out); }
    let originals: BTreeSet<String> = b.list("movies/o/")?.into_iter().map(|(n, _)| n).collect();
    let freed: BTreeSet<String> = b.deleted("movies/o/")?.into_iter().collect();
    let file = |content: &str| match original(content) {
        n if originals.contains(&n) => File::There,
        n if freed.contains(&n) => File::Gone,
        _ => File::Unsure,
    };
    let mut let_go: Vec<&Outlived> = Vec::new();
    let mut stay: BTreeSet<&str> = BTreeSet::new();
    let mut unsure: BTreeSet<&str> = BTreeSet::new();

    // a title they changed is there with every file it has left
    let live = if titles.is_empty() { vec![] } else { b.list("movies/v/")? };
    let deleted = if titles.is_empty() { vec![] } else { b.deleted("movies/v/")? };
    for (name, (o, t)) in titles.iter().filter(|(_, (o, _))| by_a_person(o)) {
        // the files of its videos, and those to be there again
        let (mut files, mut return_) = (Vec::new(), Vec::new());
        for (n, _) in &live {
            let v = match (videos.get(n), known(&n["movies/v/".len()..])) {
                (Some((_, v)), _) => Some((v.title.clone(), v.content.clone())),
                (None, Some(v)) => Some(v),
                (None, None) => read::<Video>(&b.get(n)?).map(|v| (v.title, v.content)),
            };
            if let Some((_, content)) = v.filter(|(title, _)| *title == t.id) {
                files.push(file(&content));
                if files.last() == Some(&File::There) { stay.insert(n); }
            }
        }
        for n in &deleted {
            if let Some(v) = last::<Video>(b, n)?.filter(|v| v.title == t.id) {
                files.push(file(&v.content));
                if files.last() == Some(&File::There) { return_.push((n, v)); }
            }
        }
        if files.contains(&File::There) {
            stay.insert(name);
            if !o.own { continue; }
            for (n, mut v) in return_ {
                v.trashed = t.trashed;
                back(b, n, &v)?;
            }
        } else if files.is_empty() || files.contains(&File::Unsure) {
            unsure.insert(name);
        } else {
            if o.own { out.gone.push(t.name.clone()); }
            let_go.push(o);
        }
    }
    // a file they changed, with its title
    for (name, (o, v)) in &videos {
        if stay.contains(name.as_str()) { continue; }
        let (mine, file) = (by_a_person(o), file(&v.content));
        let title = title_name(&v.title);
        // not known: it stays, and so does what it belongs to
        if !mine && unsure.contains(title.as_str()) { continue; }
        if mine && file == File::Unsure {
            if let Some((o, _)) = titles.get(&title) { unsure.insert(&o.name); }
            continue;
        }
        let of = match titles.get(&title) { Some((_, t)) => Some(t.clone()), None => match b.list(&title)?.iter().any(|(n, _)| *n == title) { true => read(&b.get(&title)?), false => None } };
        if mine && file == File::There {
            stay.insert(name);
            if let Some((o, _)) = titles.get(&title) { stay.insert(&o.name); }
            if of.is_none() && o.own {
                if let Some(mut t) = last::<Title>(b, &title)? {
                    t.trashed = v.trashed;
                    back(b, &title, &t)?;
                }
            }
            continue;
        }
        if mine && o.own {
            let of = match of { Some(t) => Some(t), None => last::<Title>(b, &title)? };
            if let Some(t) = of { out.gone.push(match (t.kind, v.season, v.episode) { (Kind::Show, Some(s), Some(e)) => format!("{} S{s} E{e}", t.name), _ => t.name }); }
        }
        // what the app alone changed goes as it went elsewhere: out of Trash
        if mine || o.was.as_deref().and_then(read::<Video>).is_some_and(|w| w.trashed.is_some()) { let_go.push(o); }
    }
    for (name, (o, _)) in &titles {
        if stay.contains(name.as_str()) || unsure.contains(name.as_str()) || let_go.iter().any(|l| l.name == *name) { continue; }
        if o.was.as_deref().and_then(read::<Title>).is_some_and(|w| w.trashed.is_some()) { let_go.push(o); }
    }
    for o in let_go {
        if o.own { b.delete(&o.name)?; } else { out.hidden.insert(o.name.clone()); }
    }
    // last: cut off before this, all of it is looked at again
    for (o, _) in videos.values().map(|(o, v)| (o, &v.title)).chain(titles.values().map(|(o, t)| (o, &t.id))) {
        if o.own && stay.contains(o.name.as_str()) { b.stands(&o.name)?; }
    }
    out.gone.sort();
    out.gone.dedup();
    Ok(out)
}
