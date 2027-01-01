//! Photos' People in storage (docs/design/photos-people.md), all sealed as
//! every record is, and with the person's own devices alone.
//!
//!   photos/people/<id>            what the person said of one person (said.rs)
//!   photos/faces/<model>/<month>  faces of that month's photos, with the
//!                                 numbers one model made of them
//!   photos/faces/model            which model is in use, and which comes next
//!
//! Numbers can be made again and are dropped with their photo, their model or
//! the switch. What was said stays until the photo it was said of is gone.
use crate::Blobs;
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};
use commonty_photos_people::said::{People, Person, Said};
use commonty_photos_people::shown::Found;
use commonty_photos_people::{Photo, Place};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const PEOPLE: &str = "photos/people/";
const FACES: &str = "photos/faces/";
const MODEL: &str = "photos/faces/model";

fn of<T: for<'a> Deserialize<'a>>(x: &[u8]) -> Result<T, String> {
    serde_json::from_slice(x).map_err(|_| "a record of Photos' People does not read, so it is left as it is".into())
}
fn bytes<T: Serialize>(x: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec(x).map_err(|e| e.to_string())
}
/// A person's id is part of a file's name
fn good(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn join_person(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let was: Option<Person> = base.and_then(|x| of(x).ok());
    bytes(&Person::join(was.as_ref(), of(a).ok()?, of(b).ok()?)).ok()
}

/// All that was said. An error where a record cannot be read now: a name must not seem never to have been given
pub fn read(b: &dyn Blobs) -> Result<People, String> {
    let mut out = People::default();
    for (name, _) in b.list(PEOPLE)? {
        let Some(id) = name.strip_prefix(PEOPLE).filter(|id| good(id)) else { continue };
        if let Some(x) = b.update(&name, join_person, &mut |_| Ok(None))? {
            out.0.insert(id.into(), of(&x)?);
        }
    }
    Ok(out)
}

/// `f` says something; what it changed is saved, each person's record joined with what stands there meanwhile
pub fn say<T>(b: &dyn Blobs, f: impl FnOnce(&mut People) -> Result<T, String>) -> Result<(People, T), String> {
    let was = read(b)?;
    let mut now = was.clone();
    let out = f(&mut now)?;
    for (id, p) in &now.0 {
        let before = was.0.get(id);
        if before == Some(p) {
            continue;
        }
        if !good(id) {
            return Err("not a person's id".into());
        }
        b.update(&format!("{PEOPLE}{id}"), join_person, &mut |there| {
            let there: Option<Person> = there.map(of).transpose()?;
            bytes(&there.map_or_else(|| p.clone(), |t| Person::join(before, t, p.clone()))).map(Some)
        })?;
    }
    Ok((now, out))
}

/// These photos are gone for good: nothing that was said of them stays
pub fn forget(b: &dyn Blobs, gone: &BTreeSet<Photo>) -> Result<(), String> {
    say(b, |p| { p.forget(&|x| gone.contains(x)); Ok(()) }).map(|_| ())
}

/// The model in use, by the hash its numbers are kept under, and the one the person has chosen since, until it has
/// looked at every photo
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub using: String,
    #[serde(default)]
    pub next: Option<String>,
    /// what is known of a file of the person's own, by its hash: Commonty's list has the others
    #[serde(default)]
    pub own: BTreeMap<String, Own>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Own {
    /// the file's name
    pub name: String,
    /// at what likeness two faces are one person, and may be (group.rs); 0: the file does not say, and it is measured
    pub surely: f32,
    pub maybe: f32,
}

impl Model {
    fn only_known(mut self) -> Model {
        let Model { using, next, own } = &mut self;
        own.retain(|id, _| id == using || next.as_ref() == Some(id));
        self
    }
}

fn join_model(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (x, y): (Said<Model>, Said<Model>) = (of(a).ok()?, of(b).ok()?);
    if base == Some(a) { return Some(b.to_vec()) }
    if base == Some(b) { return Some(a.to_vec()) }
    let weight = |s: &Said<Model>| (s.at, bytes(&s.is).unwrap_or_default());
    bytes(if weight(&y) > weight(&x) { &y } else { &x }).ok()
}

pub fn model(b: &dyn Blobs) -> Result<Option<Model>, String> {
    b.update(MODEL, join_model, &mut |_| Ok(None))?.map(|x| of::<Said<Model>>(&x).map(|s| s.is)).transpose()
}

fn set(b: &dyn Blobs, now: i64, to: &dyn Fn(Option<Model>) -> Option<Model>) -> Result<(), String> {
    b.update(MODEL, join_model, &mut |was| {
        let was: Option<Said<Model>> = was.map(of).transpose()?;
        let at = was.as_ref().map_or(now, |w| now.max(w.at.saturating_add(1)));
        to(was.map(|w| w.is)).map(|is| bytes(&Said { is, at })).transpose()
    }).map(|_| ())
}

/// The person chose this one. What another has made stays in use until this has looked at every photo
pub fn choose(b: &dyn Blobs, model: &str, own: Option<&Own>, now: i64) -> Result<(), String> {
    commonty_photos_core::fingerprint::parse(model).ok_or("a model is told by its hash")?;
    set(b, now, &|was| {
        let mut m = match was {
            Some(w) if w.using == model => Model { next: None, ..w },
            Some(w) => Model { next: Some(model.into()), ..w },
            None => Model { using: model.into(), ..Model::default() },
        };
        if let Some(o) = own { m.own.insert(model.into(), o.clone()); }
        Some(m.only_known())
    })
}

/// `next` has looked at every photo: it is the one in use, and the other's numbers go
pub fn take_over(b: &dyn Blobs, next: &str, now: i64) -> Result<(), String> {
    set(b, now, &|was| was.filter(|w| w.next.as_deref() == Some(next)).map(|w| Model { using: next.into(), next: None, own: w.own }.only_known()))?;
    tidy(b)
}

/// Numbers of a model that is neither in use nor next go
pub fn tidy(b: &dyn Blobs) -> Result<(), String> {
    let m = model(b)?;
    let keep = |id: &str| m.as_ref().is_some_and(|m| m.using == id || m.next.as_deref() == Some(id));
    drop_all(b, &|name| name != MODEL && !name.strip_prefix(FACES).and_then(|r| r.split('/').next()).is_some_and(keep))
}

/// The switch is off: every number goes. What the person said, and the model chosen, stay
pub fn clear(b: &dyn Blobs) -> Result<(), String> {
    drop_all(b, &|name| name != MODEL)
}

/// Two that tidy at once: what the other has deleted is deleted
fn delete(b: &dyn Blobs, name: &str) -> Result<(), String> {
    b.delete(name).or_else(|e| if b.list(name)?.iter().any(|(n, _)| n == name) { Err(e) } else { Ok(()) })
}

fn drop_all(b: &dyn Blobs, which: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let mut failed = None;
    for (name, _) in b.list(FACES)?.iter().filter(|(n, _)| which(n)) {
        // emptied first: a record that is deleted reads as the last there was of it, and would come back with the next
        // photo kept in it. One that fails keeps no other
        if let Err(e) = b.update(name, join_month, &mut |_| bytes(&Month::new()).map(Some)).and_then(|_| delete(b, name)) { failed = Some(e); }
    }
    failed.map_or(Ok(()), Err)
}

/// A face as it is kept: one byte a number, and the place to a thousandth
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Kept {
    at: [i16; 4],
    clear: u8,
    n: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    c: String,
}
type Month = BTreeMap<Photo, Vec<Kept>>;

fn small(v: &[f32]) -> String {
    let most = v.iter().fold(0f32, |m, x| m.max(x.abs()));
    if most <= 0.0 || !most.is_finite() { return String::new(); }
    STANDARD_NO_PAD.encode(v.iter().map(|x| (x / most * 127.0).round() as i8 as u8).collect::<Vec<_>>())
}
/// Of length one again, so the largest need not be kept
fn large(s: &str) -> Option<Vec<f32>> {
    let v: Vec<f32> = STANDARD_NO_PAD.decode(s).ok()?.into_iter().map(|x| f32::from(x as i8)).collect();
    let long = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (long > 0.0).then(|| v.iter().map(|x| x / long).collect())
}

impl Kept {
    fn of(f: &Found) -> Kept {
        let n = |v: f32| (v.clamp(-8.0, 8.0) * 1000.0).round() as i16;
        Kept { at: [n(f.place.x), n(f.place.y), n(f.place.w), n(f.place.h)], clear: (f.clear.clamp(0.0, 1.0) * 255.0).round() as u8, n: small(&f.numbers), c: small(&f.clothes) }
    }
    /// None: not whole, and so no face to go by
    fn found(&self) -> Option<Found> {
        let n = |i: usize| f32::from(self.at[i]) / 1000.0;
        Some(Found { place: Place { x: n(0), y: n(1), w: n(2), h: n(3) }, clear: f32::from(self.clear) / 255.0, numbers: large(&self.n)?, clothes: large(&self.c).unwrap_or_default() })
    }
}

fn month_name(model: &str, month: u32) -> Result<String, String> {
    commonty_photos_core::fingerprint::parse(model).ok_or("a model is told by its hash")?;
    Ok(format!("{FACES}{model}/{month}"))
}

// (Numbers can be made again: a month that does not read is an empty one, and stops nothing.)
// Both devices' photos; one that either took out since is out. Of a photo both looked at, either will do: it is one model
fn join_month(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let was: Month = base.and_then(|x| of(x).ok()).unwrap_or_default();
    let (a, b): (Month, Month) = (of(a).unwrap_or_default(), of(b).unwrap_or_default());
    let out = a.keys().chain(b.keys()).filter(|k| !was.contains_key(*k) || (a.contains_key(*k) && b.contains_key(*k)));
    let pick = |k: &Photo| match (a.get(k), b.get(k)) {
        (Some(x), Some(y)) => Some(if bytes(x).ok() >= bytes(y).ok() { x } else { y }.clone()),
        (x, y) => x.or(y).cloned(),
    };
    bytes(&out.filter_map(|k| Some((k.clone(), pick(k)?))).collect::<Month>()).ok()
}

/// What `model` found in the photos of a month: a photo with nobody in it is kept too, as one that was looked at
pub fn keep(b: &dyn Blobs, model: &str, month: u32, photos: &[(Photo, Vec<Found>)]) -> Result<(), String> {
    b.update(&month_name(model, month)?, join_month, &mut |was| {
        let mut all: Month = was.and_then(|x| of(x).ok()).unwrap_or_default();
        all.extend(photos.iter().map(|(p, f)| (p.clone(), f.iter().map(Kept::of).collect())));
        bytes(&all).map(Some)
    }).map(|_| ())
}

/// Every photo this model has looked at, with the faces in it
pub fn faces(b: &dyn Blobs, model: &str) -> Result<BTreeMap<Photo, Vec<Found>>, String> {
    let mut out = BTreeMap::new();
    for (_, m) in months(b, model)? {
        out.extend(m.into_iter().map(|(p, f)| (p, f.iter().filter_map(Kept::found).collect())));
    }
    Ok(out)
}

/// The photos this model has looked at
pub fn looked(b: &dyn Blobs, model: &str) -> Result<BTreeSet<Photo>, String> {
    Ok(months(b, model)?.into_iter().flat_map(|(_, m)| m.into_keys()).collect())
}

fn months(b: &dyn Blobs, model: &str) -> Result<Vec<(String, Month)>, String> {
    commonty_photos_core::fingerprint::parse(model).ok_or("a model is told by its hash")?;
    let mut out = Vec::new();
    for (name, _) in b.list(&format!("{FACES}{model}/"))? {
        let Some(x) = b.update(&name, join_month, &mut |_| Ok(None))? else { continue };
        // one that does not read is made again: nobody said any of it
        out.push((name, of(&x).unwrap_or_default()));
    }
    Ok(out)
}

/// Numbers of photos that are not `there` any more (hidden, in Trash, gone) go, of every model
pub fn sweep(b: &dyn Blobs, there: &dyn Fn(&Photo) -> bool) -> Result<(), String> {
    for (name, _) in b.list(FACES)?.into_iter().filter(|(n, _)| n != MODEL) {
        let some = |x: &[u8]| of::<Month>(x).map_or(true, |m| m.keys().any(|k| !there(k)));
        let has = b.update(&name, join_month, &mut |_| Ok(None))?;
        if !has.as_deref().is_some_and(some) {
            continue;
        }
        let left = b.update(&name, join_month, &mut |was| {
            let Some(mut m) = was.and_then(|x| of::<Month>(x).ok()) else { return bytes(&Month::new()).map(Some) };
            m.retain(|k, _| there(k));
            bytes(&m).map(Some)
        })?;
        // (empty as it is deleted: `drop_all`)
        if left.as_deref() == Some(b"{}") {
            delete(b, &name)?;
        }
    }
    Ok(())
}
