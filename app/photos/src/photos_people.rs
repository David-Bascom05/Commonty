//! Photos' People on this device (docs/design/photos-people.md): who the
//! page shows, what the person says of them, and what goes with a photo that
//! is hidden or deleted. The groups are worked out here from the numbers in
//! storage (the store's people.rs) and are kept nowhere but in memory; what
//! makes the numbers is photos_people_look.rs.
use crate::photos::{library_of, parts, Store};
use crate::photos_days as days;
use crate::photos_after::{After, Now};
use crate::photos_parts::Part;
use commonty_ai_faces::models;
use commonty_app_device::device::Device;
use commonty_photos_core::library::{entry, Item};
use commonty_photos_people::group::{measured, Limits};
use commonty_photos_people::said::{Id, People};
use commonty_photos_people::shown::{Found, Group, Looked, Shown};
use commonty_photos_people::{Photo, Spot};
use commonty_photos_store::people::{self, Model};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The switch (the store's switches.rs)
pub const KEY: &str = "people";
/// A group nobody named is shown from so many photos on: passers-by are not People
const SHOWN: usize = 3;

pub(crate) struct State {
    shown: Shown,
    said: People,
}

/// Who is on the page, while the library is open
#[derive(Default)]
pub(crate) struct Held {
    state: Mutex<Option<Arc<State>>>,
    /// counts every change: what was worked out from older words is not taken
    turn: AtomicU64,
    /// one at a time says something, or works it all out
    one: Mutex<()>,
}

impl Held {
    fn get(&self) -> Option<Arc<State>> { self.state.lock().unwrap_or_else(PoisonError::into_inner).clone() }
    fn put(&self, s: Option<State>) {
        self.turn.fetch_add(1, Ordering::SeqCst);
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = s.map(Arc::new);
    }
    // only if nothing was said or hidden since `turn`
    fn put_if(&self, turn: u64, s: State) -> bool {
        let mut held = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let same = self.turn.load(Ordering::SeqCst) == turn;
        if same { *held = Some(Arc::new(s)); }
        same
    }
}

#[cfg(test)]
impl Held {
    pub(crate) fn forget(&self) { self.put(None); }
}

impl Part for Held {
    fn locked(&self) { self.put(None); }
    // (never Hidden's)
    fn hidden_closed(&self) {}
    #[cfg(test)]
    fn holds(&self, id: &[u8; 32]) -> bool {
        let id = hex::encode(id);
        self.get().is_some_and(|s| s.shown.seen.iter().any(|f| f.spot.photo == id) || s.shown.lost.values().any(|p| p.contains(&id)))
    }
}

fn hex_of(i: &Item) -> Photo { hex::encode(i.id) }
fn now() -> i64 { commonty_app_device::device::now() as i64 }

/// At what likeness two are one person, for the model in use: of Commonty's list, said by the person's own file, or
/// measured by the library's photos
fn limits(m: &Model, faces: &BTreeMap<Photo, Vec<Found>>) -> Result<Limits, String> {
    if let Some(o) = m.own.get(&m.using) {
        if o.surely > 0.0 { return Ok(Limits { surely: o.surely, maybe: o.maybe }); }
        return Ok(measured(faces.values().map(|f| f.iter().filter(|f| f.clear >= 0.3).map(|f| f.numbers.as_slice()).collect())));
    }
    let l = models::all().into_iter().find(|x| x.file.sha256 == m.using).ok_or("the model People uses is not known to this version")?.likeness;
    Ok(Limits { surely: l.surely, maybe: l.maybe })
}

/// All worked out anew, from what storage has. None: `go` ended it
fn work(device: &Device, go: &mut dyn FnMut() -> bool) -> Result<Option<State>, String> {
    let b = Store(device);
    let said = people::read(&b)?;
    let model = people::model(&b)?;
    let (mut faces, limits) = match &model {
        Some(m) => {
            let faces = people::faces(&b, &m.using)?;
            let limits = limits(m, &faces)?;
            (faces, limits)
        }
        None => (BTreeMap::new(), Limits { surely: 1.0, maybe: 1.0 }),
    };
    let spoken: BTreeSet<&Photo> = said.0.values().flat_map(|p| p.faces.values()).map(|f| &f.spot.photo).collect();
    let lib = library_of(device)?;
    let photos: Vec<Looked> = lib.read().timeline().into_iter().filter(|i| !i.hidden).filter_map(|i| {
        let photo = hex_of(i);
        let found = faces.remove(&photo);
        // one nobody was found in by this model, of which the person said something
        (found.is_some() || spoken.contains(&photo)).then(|| Looked { taken: i.taken, at: i.place.as_ref().map(|p| (p.lat, p.lon)), faces: found.unwrap_or_default(), photo })
    }).collect();
    Ok(Shown::of(&photos, &said, limits, go).map(|shown| State { shown, said }))
}

/// Who the page shows: as last worked out, or now for the first time
pub(crate) fn state(device: &Device) -> Result<Arc<State>, String> {
    if !crate::photos_switches::on(device, KEY) { return Err("People is off in Photos' settings".into()); }
    let held = parts(device)?.of::<Held>();
    if let Some(s) = held.get() { return Ok(s); }
    let _one = held.one.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if let Some(s) = held.get() { return Ok(s); }
        let turn = held.turn.load(Ordering::SeqCst);
        let s = device.this_sitting().ok_or("locked")?;
        let made = work(device, &mut || s.now())?.ok_or("locked")?;
        held.put_if(turn, made);
    }
}

/// Worked out again behind the window: after something was said, new photos were looked at, or another device wrote.
/// What is shown stays until then
pub(crate) fn again(device: &Device) {
    use commonty_app_device::sitting::Sitting;
    device.behind("photos", |s: &Sitting| {
        let device = s.device();
        let run = || -> Result<(), String> {
            if !crate::photos_switches::on(device, KEY) { return Ok(()); }
            let held = parts(device)?.of::<Held>();
            // nobody has looked at it: made when somebody does
            if held.get().is_none() { return Ok(()); }
            let _one = held.one.lock().unwrap_or_else(PoisonError::into_inner);
            let turn = held.turn.load(Ordering::SeqCst);
            let same = || s.now() && held.turn.load(Ordering::SeqCst) == turn;
            if let Some(made) = work(device, &mut || same())? { held.put_if(turn, made); }
            Ok(())
        };
        if let Err(e) = run() { eprintln!("photos: people are not worked out again: {e}"); }
    });
}

/// Something is said: saved, shown at once, and what follows from it worked out behind
fn say<T>(device: &Device, f: impl FnOnce(&Shown, &mut People) -> Result<T, String>) -> Result<T, String> {
    let state = state(device)?;
    let held = parts(device)?.of::<Held>();
    let out = {
        let _one = held.one.lock().unwrap_or_else(PoisonError::into_inner);
        let state = held.get().unwrap_or(state);
        let (said, out) = people::say(&Store(device), |p| f(&state.shown, p))?;
        let mut shown = state.shown.clone();
        shown.follow(&said);
        held.put(Some(State { shown, said }));
        out
    };
    again(device);
    Ok(out)
}

/// The person a group is, made one of if nobody had spoken of it
fn person(shown: &Shown, said: &mut People, key: &str) -> Result<Id, String> {
    if said.0.contains_key(key) { return Ok(said.root(key)); }
    let g = shown.group(key).ok_or("these photos were put together anew: look again")?;
    let mut id = [0u8; 16];
    getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
    let id = hex::encode(id);
    said.is(&id, &shown.tied(g), now());
    Ok(id)
}

/// Whether a circle may show a face out of this photo. Circles are cut from it as it was taken, so never from one with
/// something drawn or blurred on it: that may be to cover the face. An edit this version does not read shows as an empty one,
/// and may too
fn open(lib: &commonty_photos_store::Photos, photo: &str) -> bool {
    commonty_photos_core::fingerprint::parse(photo).and_then(|i| lib.get(&i, false)).is_some_and(|i| i.edits.as_ref().is_none_or(|e| !e.is_empty() && e.markup.is_empty()))
}

// the picture of a person: the face the user chose, or the clearest
fn cover(s: &State, lib: &commonty_photos_store::Photos, g: &Group) -> Option<Spot> {
    let chosen = g.who.as_ref().and_then(|w| s.said.cover(w)).filter(|c| s.shown.photos(g).contains(&c.photo) && open(lib, &c.photo));
    chosen.or_else(|| g.faces.iter().map(|f| &s.shown.seen[*f].spot).find(|f| open(lib, &f.photo)).cloned())
}

fn card(s: &State, lib: &commonty_photos_store::Photos, g: &Group) -> Value {
    json!({ "key": s.shown.key(g), "name": g.who.as_ref().map(|w| s.said.name(w)).unwrap_or_default(), "count": s.shown.photos(g).len(), "cover": cover(s, lib, g) })
}

fn hidden(s: &State, g: &Group) -> bool { g.who.as_ref().is_some_and(|w| s.said.hidden(w)) }
fn is_named(s: &State, g: &Group) -> bool { g.who.as_ref().is_some_and(|w| !s.said.name(w).is_empty()) }
/// Those on the page
fn on_page(s: &State, hide: bool) -> impl Iterator<Item = &Group> {
    s.shown.groups.iter().filter(move |g| hidden(s, g) == hide && (hide || is_named(s, g) || s.shown.photos(g).len() >= SHOWN))
}

/// The questions that are open: neither is hidden
fn questions(s: &State) -> Vec<(&Group, &Group)> {
    let of = |k: &str| s.shown.group(k).filter(|g| !hidden(s, g));
    s.shown.questions.iter().filter_map(|(a, b)| Some((of(a)?, of(b)?))).collect()
}

/// The names in each photo, for search: nobody's who is hidden
pub(crate) fn names(device: &Device) -> HashMap<Photo, Vec<String>> {
    let mut out: HashMap<Photo, Vec<String>> = HashMap::new();
    let Ok(s) = state(device) else { return out };
    for g in s.shown.groups.iter().filter(|g| !hidden(&s, g) && is_named(&s, g)) {
        let name = g.who.as_ref().map(|w| s.said.name(w)).unwrap_or_default();
        for p in s.shown.photos(g) { out.entry(p.clone()).or_default().push(name.clone()); }
    }
    out
}

const VIEW: &str = "person/";
/// A person's photos are a view of the timeline, "person/<key>"
pub(crate) fn viewed(view: &str) -> Option<&str> { view.strip_prefix(VIEW) }

/// Those photos in the grid's order, each with its month
pub(crate) fn found(device: &Device, key: &str) -> Result<crate::photos_search::Found, String> {
    let s = state(device)?;
    let key = if s.said.0.contains_key(key) { s.said.root(key) } else { key.to_string() };
    let photos: BTreeSet<&Photo> = s.shown.group(&key).map(|g| s.shown.photos(g)).unwrap_or_default();
    let lib = library_of(device)?;
    let lib = lib.read();
    let mut all: Vec<_> = photos.into_iter().filter_map(|p| lib.get(&commonty_photos_core::fingerprint::parse(p)?, false)).filter(|i| !i.hidden && i.trashed.is_none()).map(entry).collect();
    all.sort_by(days::order);
    Ok(Arc::new(all.iter().map(|e| (days::stands(e), e.id)).collect()))
}

fn text<'a>(a: &'a Value, k: &str) -> Result<&'a str, String> { a[k].as_str().ok_or_else(|| format!("say the {k}")) }
fn chosen(a: &Value) -> Result<BTreeSet<Photo>, String> {
    let ids: BTreeSet<Photo> = a["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    if ids.is_empty() { Err("say which photos".into()) } else { Ok(ids) }
}

/// What the page asks and says
pub fn ask(device: &Device, what: &str, a: &Value) -> Result<Value, String> {
    match what {
        "people" => {
            let s = state(device)?;
            let lib = library_of(device)?;
            let lib = lib.read();
            let hide = a["hidden"].as_bool().unwrap_or(false);
            // who has a name stands first, each by how many photos they are in
            let (mut all, rest): (Vec<&Group>, Vec<&Group>) = on_page(&s, hide).partition(|g| is_named(&s, g));
            all.sort_by_cached_key(|g| (std::cmp::Reverse(s.shown.photos(g).len()), g.who.as_ref().map(|w| s.said.name(w).to_lowercase())));
            all.extend(rest);
            Ok(json!({ "people": all.into_iter().map(|g| card(&s, &lib, g)).collect::<Vec<_>>(), "questions": questions(&s).len(),
                "hidden": s.shown.groups.iter().filter(|g| hidden(&s, g)).count() }))
        }
        "person" => {
            let s = state(device)?;
            let lib = library_of(device)?;
            let lib = lib.read();
            let key = text(a, "key")?;
            let key = if s.said.0.contains_key(key) { s.said.root(key) } else { key.to_string() };
            let g = s.shown.group(&key).ok_or("nobody is here any more")?;
            let mut c = card(&s, &lib, g);
            c["hidden"] = json!(hidden(&s, g));
            Ok(c)
        }
        // who is in one photo, for its details
        "peopleIn" => {
            let s = state(device)?;
            let lib = library_of(device)?;
            let lib = lib.read();
            let p = text(a, "id")?;
            let all = s.shown.groups.iter().filter(|g| !hidden(&s, g) && (is_named(&s, g) || s.shown.photos(g).len() >= SHOWN));
            Ok(json!(all.filter_map(|g| {
                let f = g.faces.iter().map(|f| &s.shown.seen[*f]).find(|f| f.spot.photo == p);
                if f.is_none() && !s.shown.photos(g).iter().any(|x| *x == p) { return None; }
                let mut c = card(&s, &lib, g);
                if let Some(f) = f.filter(|f| open(&lib, &f.spot.photo)) { c["cover"] = json!(f.spot); }
                Some(c)
            }).collect::<Vec<_>>()))
        }
        "peopleSame" => {
            let s = state(device)?;
            let lib = library_of(device)?;
            let lib = lib.read();
            Ok(json!(questions(&s).into_iter().map(|(x, y)| json!({ "one": card(&s, &lib, x), "two": card(&s, &lib, y) })).collect::<Vec<_>>()))
        }
        "personName" => {
            let (key, name) = (text(a, "key")?, commonty_photos_people::said::named(text(a, "name")?));
            say(device, |shown, said| {
                // somebody else has that name: the page asks if they are one
                let root = if said.0.contains_key(key) { said.root(key) } else { key.to_string() };
                let other = said.all().into_keys().find(|i| *i != root && !name.is_empty() && said.name(i).to_lowercase() == name.to_lowercase());
                if let Some(o) = other.filter(|_| a["other"] != true) { return Ok(json!({ "same": o })); }
                let id = person(shown, said, key)?;
                said.rename(&id, &name, now())?;
                Ok(json!({ "key": id }))
            })
        }
        "personHide" => {
            let on = a["on"].as_bool().ok_or("say on or off")?;
            say(device, |shown, said| {
                let id = person(shown, said, text(a, "key")?)?;
                said.hide_person(&id, on, now())?;
                Ok(json!({ "key": id }))
            })
        }
        "personCover" if !open(&library_of(device)?.read(), text(a, "id")?) => Err("something is drawn on that photo: choose another".into()),
        "personCover" => say(device, |shown, said| {
            let id = person(shown, said, text(a, "key")?)?;
            let photo = BTreeSet::from([text(a, "id")?.to_string()]);
            let face = shown.group(text(a, "key")?).and_then(|g| shown.faces_in(g, &photo).into_iter().next()).ok_or("no face of theirs is found in that photo")?;
            said.show_as(&id, face, now())?;
            Ok(json!({ "key": id }))
        }),
        // these photos are not of this person; `to` or `name`: but of that one
        "personNot" => {
            let photos = chosen(a)?;
            say(device, |shown, said| {
                let key = text(a, "key")?;
                let faces = shown.faces_in(shown.group(key).ok_or("these photos were put together anew: look again")?, &photos);
                // where this model finds no face, the word said of that photo is what is taken back
                let id = person(shown, said, key)?;
                let root = said.root(&id);
                let lost: Vec<Spot> = said.0.iter().filter(|(i, _)| said.root(i) == root).flat_map(|(_, p)| p.faces.values()).filter(|f| f.is && photos.contains(&f.spot.photo) && !faces.iter().any(|s| s.photo == f.spot.photo)).map(|f| f.spot.clone()).collect();
                let all: Vec<Spot> = faces.into_iter().chain(lost).collect();
                if all.is_empty() { return Err("they are not in those photos".into()); }
                said.is_not(&id, &all, now());
                let to = match (a["to"].as_str(), a["name"].as_str()) {
                    (Some(to), _) => Some(person(shown, said, to)?),
                    (None, Some(name)) => {
                        let mut new = [0u8; 16];
                        getrandom::getrandom(&mut new).map_err(|e| e.to_string())?;
                        let new = hex::encode(new);
                        said.is(&new, &all, now());
                        said.rename(&new, name, now())?;
                        said.part(&id, &new, now())?;
                        return Ok(json!({ "key": id, "to": new }));
                    }
                    _ => None,
                };
                if let Some(to) = &to { said.is(to, &all, now()); }
                Ok(json!({ "key": id, "to": to }))
            })
        }
        // one pair, or a page of them at once
        "personSame" => {
            let same = a["same"].as_bool().ok_or("say whether they are the same")?;
            let pairs: Vec<(String, String)> = serde_json::from_value(a["pairs"].clone()).map_err(|_| "say which two")?;
            say(device, |shown, said| {
                let mut ids: HashMap<String, Id> = HashMap::new();
                let mut joined = Vec::new();
                for (x, y) in &pairs {
                    for k in [x, y] {
                        if !ids.contains_key(k) { ids.insert(k.clone(), person(shown, said, k)?); }
                    }
                    let (x, y) = (said.root(&ids[x]), said.root(&ids[y]));
                    if x == y { continue; }
                    if !same { said.part(&x, &y, now())?; continue; }
                    // who has a name stays, and else the first
                    let (stays, goes) = if said.name(&x).is_empty() && !said.name(&y).is_empty() { (y, x) } else { (x, y) };
                    said.join(&stays, &goes, now())?;
                    joined.push(json!({ "key": stays, "was": goes }));
                }
                Ok(json!({ "joined": joined }))
            })
        }
        "personUnjoin" => say(device, |_, said| {
            for id in a["was"].as_array().into_iter().flatten().filter_map(Value::as_str) { said.unjoin(id, now())?; }
            Ok(json!({ "ok": true }))
        }),
        _ => crate::photos_people_model::ask(device, what, a),
    }
}

/// The people named and not hidden, for programs the person gave their names to: key, name and photos
pub(crate) fn all_names(device: &Device) -> Result<Vec<(String, String, Vec<Photo>)>, String> {
    let s = state(device)?;
    Ok(on_page(&s, false).filter(|g| is_named(&s, g)).map(|g| (s.shown.key(g), g.who.as_ref().map(|w| s.said.name(w)).unwrap_or_default().to_string(), s.shown.photos(g).into_iter().cloned().collect())).collect())
}

/// One of them
pub(crate) fn photos_of(device: &Device, key: &str) -> Result<BTreeSet<Photo>, String> {
    all_names(device)?.into_iter().find(|(k, _, _)| k == key).map(|(_, _, p)| p.into_iter().collect()).ok_or_else(|| "no such person".into())
}

/// What follows a change to photos (photos_after.rs): one that is hidden, in Trash or gone is in no group at once, and
/// its numbers go behind the window
pub(crate) fn after(a: &After) -> Result<(), String> {
    let held = parts(a.device)?.of::<Held>();
    if matches!(a.now, Now::Shown | Now::Restored) { again(a.device); return Ok(()); }
    let ids: BTreeSet<Photo> = a.ids.iter().map(hex::encode).collect();
    if let Some(s) = held.get() {
        let mut shown = s.shown.clone();
        shown.without(&|p| ids.contains(p));
        held.put(Some(State { shown, said: s.said.clone() }));
        // what was being worked out meanwhile was ended by this
        again(a.device);
    }
    let gone = (a.now == Now::Gone).then(|| ids.clone());
    a.device.behind("photos", move |s: &commonty_app_device::sitting::Sitting| {
        let b = Store(s.device());
        let done = sweep(s.device()).and_then(|()| gone.map_or(Ok(()), |g| people::forget(&b, &g)));
        if let Err(e) = done { eprintln!("photos: what People kept of photos that are gone is not all deleted: {e}"); }
    });
    Ok(())
}

/// Numbers are kept of the timeline's photos alone. Nothing is taken away while some of the library is not read
pub(crate) fn sweep(device: &Device) -> Result<(), String> {
    let there: BTreeSet<Photo> = {
        let lib = library_of(device)?;
        let lib = lib.read();
        if lib.unread() > 0 { return Ok(()); }
        lib.timeline().into_iter().filter(|i| !i.hidden).map(hex_of).collect()
    };
    people::sweep(&Store(device), &|p| there.contains(p))
}

/// The switch is off (photos_switches.rs): every number goes, here and in storage. What the person said stays
pub(crate) fn forget(device: &Device) -> Result<(), String> {
    crate::photos_people_model::forget(device)?;
    parts(device)?.of::<Held>().put(None);
    people::clear(&Store(device))
}
