//! Photos' facts in the person's records (docs/design/photos-records.md):
//! the tables, how a fact is written, and the library read from them. Each
//! fact is a field of its own, so what two devices changed apart is joined by
//! the records and by nothing here.
use commonty_photos_core::library::{Album, Details, Item, Library, Place};
use commonty_photos_core::recipe::Recipe;
use commonty_records::codec::{Reader, Writer};
use commonty_records::RecordId;
use commonty_records_store::app::{position, Bytes, Db, Edit, Indexes, Kept, Set, Table, Text};
use commonty_records_store::home::App;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// The name Photos has among the apps that keep records
pub const APP: &str = "photos";

pub(crate) const ENTRIES: Table = Table::new("photos.entries", 1);
const FILE: Bytes = Bytes::new("file");
const TAKEN: Bytes = Bytes::new("taken");
const CAPTION: Text = Text::new("caption");
const FAVOURITE: Text = Text::new("favourite");
const HIDDEN: Text = Text::new("hidden");
const TRASHED: Bytes = Bytes::new("trashed");
const EDITS: Kept = Kept::new("edits");
const GONE: Kept = Kept::new("gone");
// where a photo or an album is (State); of an album, whether it is there
const IN: Set = Set::new("in");
const LIBRARY: &str = "library";
const KEPT: &str = "kept";

const ALBUMS: Table = Table::new("photos.albums", 1);
const NAME: Text = Text::new("name");
const ABOUT: Text = Text::new("about");
const COVER: Text = Text::new("cover");
const BY_HAND: Text = Text::new("by_hand");
const CREATED: Bytes = Bytes::new("created");

// one for a photo in an album, its id made from both
const MEMBERS: Table = Table::new("photos.in", 1);
const ALBUM: Bytes = Bytes::new("album");
const PHOTO: Bytes = Bytes::new("photo");
const PLACE: Bytes = Bytes::new("place");

// an edit another took the place of, its id made from the photo and the edit
const ASIDE: Table = Table::new("photos.aside", 1);
const RECIPE: Text = Text::new("recipe");

const SETTINGS: Table = Table::new("photos.settings", 1);
const SETTING: RecordId = [1; 16];
const TRASH_DAYS: Text = Text::new("trash_days");

const YES: &str = "1";
type Id = [u8; 32];

/// What Photos asks of the store for its lists
pub fn indexes(indexes: Indexes) -> Indexes { indexes.by_value(&ASIDE, PHOTO) }

/// The person's records as the device lends them to Photos: asked for each
/// time, for the store is opened anew when the account's keys change
#[derive(Clone)]
pub struct Facts(Arc<dyn Fn() -> Result<App, String> + Send + Sync>);

impl Facts {
    pub fn new(of: impl Fn() -> Result<App, String> + Send + Sync + 'static) -> Facts { Facts(Arc::new(of)) }

    pub(crate) fn read<T>(&self, f: impl FnOnce(&Db) -> T) -> Result<T, String> { (self.0)()?.read(f).map_err(|e| e.to_string()) }

    fn edit<T>(&self, table: &Table, f: impl FnOnce(&mut Edit) -> T) -> Result<T, String> { (self.0)()?.edit(table, f).map_err(|e| e.to_string()) }
}

/// An entry's record: the first half of its id, the other half is in `file`
pub(crate) fn record(id: &Id) -> RecordId { id[..16].try_into().expect("half of an id") }

fn number(n: i64) -> [u8; 8] { n.to_le_bytes() }
fn to_number(b: &[u8]) -> Option<i64> { b.try_into().ok().map(i64::from_le_bytes) }

/// Where a photo is, by what `in` holds and whether `gone` holds anything. A
/// doubt never hides or deletes one
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State { Library, Trash, Gone }

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Holds { library: bool, kept: bool, other: bool }

impl Holds {
    fn of(members: &mut dyn Iterator<Item = &[u8]>) -> Holds {
        let mut h = Holds::default();
        for m in members {
            if m == LIBRARY.as_bytes() { h.library = true } else if m == KEPT.as_bytes() { h.kept = true } else { h.other = true }
        }
        h
    }
    fn state(self, gone: bool) -> State {
        match self {
            Holds { library: false, kept: true, other: false } => State::Trash,
            Holds { library: false, kept: false, other: false } if gone => State::Gone,
            _ => State::Library,
        }
    }
}

fn state_in(e: &Edit, r: RecordId) -> State {
    Holds { library: e.holds(r, IN, LIBRARY), kept: e.holds(r, IN, KEPT), other: false }.state(!e.kept(r, GONE).is_empty())
}

// what a later version writes after these is passed over, and then this one
// does not write the field: it would leave that out
const FORM: u8 = 1;
const SCREENSHOT: u8 = 1;
const DATED: u8 = 2;
const PLACED: u8 = 4;
const CAMERA: u8 = 8;
const FROM: u8 = 16;
// the original's name is its fingerprint's text and what follows
const BY_PRINT: u8 = 32;

fn file(i: &Item) -> Vec<u8> {
    let print = hex::encode(i.fp);
    let rest = i.content.strip_prefix(&print);
    let mut w = Writer::default();
    w.u8(FORM);
    let flag = |on: bool, f: u8| if on { f } else { 0 };
    w.u8(flag(i.screenshot, SCREENSHOT) | flag(i.dated, DATED) | flag(i.place.is_some(), PLACED) | flag(i.camera.is_some(), CAMERA) | flag(i.from.is_some(), FROM) | flag(rest.is_some(), BY_PRINT));
    w.raw(&i.id[16..]);
    w.raw(&i.fp);
    w.bytes(rest.unwrap_or(&i.content).as_bytes());
    for n in [i.bytes, u64::from(i.width), u64::from(i.height), u64::from(i.media), u64::from(i.duration_ms)] { w.varint(n); }
    w.bytes(i.name.as_bytes());
    w.bytes(i.kind.as_bytes());
    if let Some(p) = &i.place { w.raw(&p.lat.to_le_bytes()); w.raw(&p.lon.to_le_bytes()); }
    for t in [&i.camera, &i.from].into_iter().flatten() { w.bytes(t.as_bytes()); }
    w.0
}

fn item(r: &RecordId, b: &[u8]) -> Option<Item> {
    let mut c = Reader(b);
    if c.u8()? < FORM { return None; }
    let flags = c.u8()?;
    let on = |f: u8| flags & f != 0;
    let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
    let mut id = [0; 32];
    id[..16].copy_from_slice(r);
    id[16..].copy_from_slice(c.raw(16)?);
    let fp: Id = c.array()?;
    let mut content = if on(BY_PRINT) { hex::encode(fp) } else { String::new() };
    content.push_str(std::str::from_utf8(c.bytes()?).ok()?);
    let small = |n: u64| u32::try_from(n).ok();
    let (bytes, width, height) = (c.varint()?, small(c.varint()?)?, small(c.varint()?)?);
    let (media, duration_ms) = (u8::try_from(c.varint()?).ok()?, small(c.varint()?)?);
    let (name, kind) = (text(c.bytes()?)?, text(c.bytes()?)?);
    let mut degrees = || c.array().map(f64::from_le_bytes);
    let place = if on(PLACED) { Some(Place { lat: degrees()?, lon: degrees()? }) } else { None };
    let camera = if on(CAMERA) { Some(text(c.bytes()?)?) } else { None };
    let from = if on(FROM) { Some(text(c.bytes()?)?) } else { None };
    if content.is_empty() { return None; }
    Some(Item { id, fp, content, taken: 0, offset_minutes: 0, bytes, width, height, media, duration_ms, name, kind, camera, place, caption: None,
        screenshot: on(SCREENSHOT), favourite: false, hidden: false, trashed: None, edits: None, from, changed: 0, dated: on(DATED), other: Default::default() })
}

fn taken(i: &Item) -> Vec<u8> { [&number(i.taken)[..], &i.offset_minutes.to_le_bytes()].concat() }
fn to_taken(b: &[u8]) -> Option<(i64, i16)> { Some((to_number(b.get(..8)?)?, i16::from_le_bytes(b.get(8..10)?.try_into().ok()?))) }

/// Another number with another edit, one a page can hold: the picture with
/// these edits is known by it
fn edit_number(text: &[u8]) -> i64 {
    let n = u64::from_le_bytes(blake3::hash(text).as_bytes()[..8].try_into().expect("8 bytes"));
    i64::try_from(n & ((1 << 53) - 1)).unwrap_or(1).max(1)
}

/// An edit this version does not read shows as one with nothing in it: it is
/// never opened, drawn or saved over (`edits`)
fn recipe(text: &[u8]) -> Recipe { serde_json::from_slice(text).unwrap_or_default() }
fn text_of(r: &Recipe) -> Result<String, String> { serde_json::to_string(r).map_err(|e| e.to_string()) }

/// The library as the store on this device has it
pub(crate) struct Read {
    pub lib: Library,
    /// another number whenever it may differ
    pub turn: u64,
    /// entries that are there and do not read
    pub unread: BTreeSet<String>,
}

// what one column gives to each entry, both in the records' order
fn give<T>(items: &mut [(RecordId, Arc<Item>)], column: Vec<(RecordId, T)>, mut set: impl FnMut(&mut Item, T)) {
    let mut at = items.iter_mut().peekable();
    for (id, v) in column {
        while at.next_if(|i| i.0 < id).is_some() {}
        if let Some(i) = at.next_if(|i| i.0 == id) { if let Some(item) = Arc::get_mut(&mut i.1) { set(item, v); } }
    }
}

pub(crate) fn library(db: &Db) -> Read {
    let turn = db.turn();
    let mut unread = BTreeSet::new();
    let mut items: Vec<(RecordId, Arc<Item>)> = Vec::new();
    for (r, i) in db.column_by(&ENTRIES, FILE, |r, b| Some(item(r, b).map(Arc::new))) {
        match i { Some(i) => items.push((r, i)), None => { unread.insert(hex::encode(r)); } }
    }
    give(&mut items, db.column(&ENTRIES, TAKEN, to_taken), |i, (t, o)| (i.taken, i.offset_minutes) = (t, o));
    give(&mut items, db.column(&ENTRIES, CAPTION, |b| String::from_utf8(b.to_vec()).ok()), |i, t| i.caption = Some(t));
    give(&mut items, db.column(&ENTRIES, FAVOURITE, |_| Some(())), |i, ()| i.favourite = true);
    give(&mut items, db.column(&ENTRIES, HIDDEN, |_| Some(())), |i, ()| i.hidden = true);
    give(&mut items, db.column(&ENTRIES, EDITS, |b| Some((recipe(b), edit_number(b)))), |i, (r, n)| (i.edits, i.changed) = (Some(r), n));
    // where each is: in the library unless these say otherwise
    let gone: BTreeSet<RecordId> = db.column(&ENTRIES, GONE, |_| Some(())).into_iter().map(|(r, ())| r).collect();
    let there: HashMap<RecordId, ()> = if gone.is_empty() { HashMap::new() } else { db.column_of(&ENTRIES, IN, |_| Some(())).into_iter().collect() };
    items.retain(|(r, _)| !gone.contains(r) || there.contains_key(r));
    let trash = db.column_of(&ENTRIES, IN, |m| (Holds::of(m).state(false) == State::Trash).then_some(()));
    give(&mut items, trash, |i, ()| i.trashed = Some(0));
    give(&mut items, db.column(&ENTRIES, TRASHED, to_number), |i, t| if i.trashed.is_some() { i.trashed = Some(t); });

    let mut lib = Library::default();
    let albums: BTreeSet<RecordId> = db.column_of(&ALBUMS, IN, |m| Holds::of(m).kept.then_some(())).into_iter().map(|(r, ())| r).collect();
    if !albums.is_empty() {
        for r in &albums { album(db, *r, &mut lib); }
        // who is in each, by place
        let members = db.column_of(&MEMBERS, IN, |m| Holds::of(m).kept.then_some(()));
        let of: HashMap<RecordId, RecordId> = db.column(&MEMBERS, ALBUM, |b| b.try_into().ok()).into_iter().collect();
        let places: HashMap<RecordId, Vec<u8>> = db.column(&MEMBERS, PLACE, |b| Some(b.to_vec())).into_iter().collect();
        let photos: HashMap<RecordId, RecordId> = db.column(&MEMBERS, PHOTO, |b| b.try_into().ok()).into_iter().collect();
        let mut by: BTreeMap<RecordId, Vec<(Vec<u8>, RecordId)>> = BTreeMap::new();
        for (m, ()) in members {
            let (Some(a), Some(p)) = (of.get(&m), photos.get(&m)) else { unread.insert(hex::encode(m)); continue };
            if albums.contains(a) { by.entry(*a).or_default().push((places.get(&m).cloned().unwrap_or_default(), *p)); }
        }
        for (a, mut held) in by {
            held.sort_unstable();
            let Some(album) = lib.albums.get_mut(&hex::encode(a)) else { continue };
            // one deleted for good is in none, until it is put back
            album.items = held.iter().filter_map(|(_, p)| Some(items[items.binary_search_by(|i| i.0.cmp(p)).ok()?].1.id)).collect();
        }
    }
    lib.trash_days = trash_days(db);
    lib.items = items.into_iter().map(|(_, i)| i).collect();
    Read { lib, turn, unread }
}

fn album(db: &Db, r: RecordId, lib: &mut Library) {
    let id = hex::encode(r);
    let text = |f: Text| db.text(&ALBUMS, r, f).unwrap_or_default();
    let created = db.bytes(&ALBUMS, r, CREATED).and_then(|b| to_number(&b)).unwrap_or(0);
    let d = Details { about: text(ABOUT), cover: Some(text(COVER)).filter(|c| !c.is_empty()), by_hand: !text(BY_HAND).is_empty() };
    if d != Details::default() { lib.details.insert(id.clone(), d); }
    lib.albums.insert(id, Album { name: text(NAME), items: Vec::new(), created, other: Default::default() });
}

fn trash_days(db: &Db) -> u32 {
    let days = db.text(&SETTINGS, SETTING, TRASH_DAYS).and_then(|t| t.parse().ok());
    days.filter(|d| (1..=commonty_photos_core::library::MOST_TRASH_DAYS).contains(d)).unwrap_or(commonty_photos_core::library::DEFAULT_TRASH_DAYS)
}

/// One entry as the store has it now: none, where it is deleted for good
pub(crate) fn one(db: &Db, id: &Id) -> Option<Item> {
    let r = record(id);
    let mut i = item(&r, &db.bytes(&ENTRIES, r, FILE)?)?;
    let members = db.members(&ENTRIES, r, IN);
    let gone = db.bytes(&ENTRIES, r, GONE).is_some();
    match Holds::of(&mut members.iter().map(|m| m.as_bytes())).state(gone) {
        State::Gone => return None,
        State::Trash => i.trashed = Some(db.bytes(&ENTRIES, r, TRASHED).and_then(|b| to_number(&b)).unwrap_or(0)),
        State::Library => {}
    }
    (i.taken, i.offset_minutes) = db.bytes(&ENTRIES, r, TAKEN).and_then(|b| to_taken(&b)).unwrap_or_default();
    i.caption = db.text(&ENTRIES, r, CAPTION);
    i.favourite = db.bytes(&ENTRIES, r, FAVOURITE).is_some();
    i.hidden = db.bytes(&ENTRIES, r, HIDDEN).is_some();
    if let Some(b) = db.bytes(&ENTRIES, r, EDITS) { (i.edits, i.changed) = (Some(recipe(&b)), edit_number(&b)); }
    Some(i)
}

const GONE_FOR_GOOD: &str = "no such photo";

impl Facts {
    pub(crate) fn library(&self) -> Result<Read, String> { self.read(library) }
    pub(crate) fn turn(&self) -> Result<u64, String> { self.read(Db::turn) }

    /// New entries, all of them or none. One that is there already, by an id
    /// its source gives, is put in the library again
    pub(crate) fn add(&self, items: &[&Item]) -> Result<(), String> {
        self.edit(&ENTRIES, |e| {
            for i in items {
                let r = record(&i.id);
                e.put(r, FILE, file(i));
                e.put(r, TAKEN, taken(i));
                if let Some(c) = &i.caption { e.put(r, CAPTION, c); }
                if i.favourite { e.put(r, FAVOURITE, YES); }
                e.add(r, IN, LIBRARY);
                e.add(r, IN, KEPT);
            }
        })
    }

    /// What differs between `before` and `after`, and nothing else of the
    /// entry. Its edits are not changed here (`save_edit`)
    pub(crate) fn change(&self, before: &Item, after: &Item) -> Result<(), String> {
        if before.edits != after.edits { return Err("a photo's edits are saved by themselves".into()); }
        let r = record(&after.id);
        let whole = self.read(|db| db.bytes(&ENTRIES, r, FILE)).is_ok_and(|b| b.is_none_or(|b| b == file(before)));
        if file(before) != file(after) && !whole { return Err("another device's app wrote more of this photo than this one knows".into()); }
        self.edit(&ENTRIES, |e| {
            // deleted for good by another device since it was shown
            if state_in(e, r) == State::Gone { return Err(GONE_FOR_GOOD.to_string()); }
            if file(before) != file(after) { e.put(r, FILE, file(after)); }
            if taken(before) != taken(after) { e.put(r, TAKEN, taken(after)); }
            if before.caption != after.caption { e.put(r, CAPTION, after.caption.as_deref().unwrap_or("")); }
            for (field, was, is) in [(FAVOURITE, before.favourite, after.favourite), (HIDDEN, before.hidden, after.hidden)] {
                if was != is { e.put(r, field, if is { YES } else { "" }); }
            }
            match (before.trashed, after.trashed) {
                (None, Some(at)) => {
                    e.put(r, TRASHED, number(at));
                    e.remove(r, IN, LIBRARY);
                    if !e.holds(r, IN, KEPT) { e.add(r, IN, KEPT); }
                }
                // an adding of each, whatever is there: it stands over every
                // deletion that did not know of it
                (Some(_), None) => { e.add(r, IN, LIBRARY); e.add(r, IN, KEPT); }
                _ => {}
            }
            Ok(())
        })?
    }

    /// Those of them that are in Trash still, deleted for good: which went
    pub(crate) fn delete(&self, ids: &[Id], now: i64) -> Result<Vec<Id>, String> {
        let me = self.read(|db| hex::encode(&db.device()[..8]))?;
        self.edit(&ENTRIES, |e| {
            let mut gone = Vec::new();
            for id in ids {
                let r = record(id);
                if state_in(e, r) != State::Trash { continue; }
                e.remove(r, IN, LIBRARY);
                e.remove(r, IN, KEPT);
                e.put(r, GONE, format!("{now} {me}"));
                gone.push(*id);
            }
            gone
        })
    }

    pub(crate) fn set_trash_days(&self, days: u32) -> Result<(), String> { self.edit(&SETTINGS, |e| e.put(SETTING, TRASH_DAYS, days.to_string())) }
}

/// A photo's edits as the editor and the export take them.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Edits {
    /// What is saved and shown
    pub edits: Option<Recipe>,
    /// What another device saved at the same time, or was put aside for it
    pub apart: Vec<Recipe>,
}

impl Edits {
    /// Those of them that are not among `seen`.
    pub fn unseen(&self, seen: &[Recipe]) -> Vec<Recipe> {
        let mut out: Vec<Recipe> = Vec::new();
        for r in self.edits.iter().chain(&self.apart) { if !seen.contains(r) && !out.contains(r) { out.push(r.clone()); } }
        out
    }

    fn of(texts: Vec<String>, aside: Vec<Recipe>) -> Result<Edits, String> {
        let mut all = Vec::new();
        for t in texts { all.push(serde_json::from_str::<Recipe>(&t).map_err(|_| "this photo's edits do not read: a later version of the app saved them")?); }
        // the last is the one every device shows
        let edits = all.pop();
        let mut apart: Vec<Recipe> = Vec::new();
        for r in all.into_iter().chain(aside) { if Some(&r) != edits.as_ref() && !apart.contains(&r) { apart.push(r); } }
        Ok(Edits { edits, apart })
    }
}

fn aside_id(photo: RecordId, text: &str) -> RecordId { commonty_records::hash(&[&photo[..], text.as_bytes()].concat())[..16].try_into().expect("half of a hash") }

impl Facts {
    pub(crate) fn edits(&self, id: &Id) -> Result<Edits, String> {
        let r = record(id);
        self.read(|db| Edits::of(db.kept(&ENTRIES, r, EDITS), asides(db, r).into_iter().map(|a| a.1).collect()))?
    }

    /// `to` in the place of `seen`, the edits its maker was shown; any other
    /// that is there by then and nobody here has seen stays, put aside.
    /// `instead`: those of `seen` that stay so too, for it was chosen over them.
    /// `over`: nothing is saved unless the edit that is there is this one (or
    /// `to` itself) and all of them were seen: what is there is the answer
    pub(crate) fn save_edit(&self, id: &Id, to: Option<&Recipe>, over: Option<Option<&Recipe>>, seen: &[Recipe], instead: &[Recipe]) -> Result<Option<Edits>, String> {
        let r = record(id);
        let text = to.map(text_of).transpose()?.unwrap_or_default();
        let has = self.edits(id)?;
        let asks = |has: &Edits| over.is_some_and(|over| !has.unseen(seen).is_empty() || (has.edits.as_ref() != over && has.edits.as_ref() != to));
        if asks(&has) { return Ok(Some(has)); }
        // put aside before the edit takes their place: broken off between, one
        // is there twice and none is lost
        let stays: Vec<String> = has.unseen(seen).iter().chain(instead).filter(|r| Some(*r) != to).map(text_of).collect::<Result<_, _>>()?;
        if !stays.is_empty() {
            self.edit(&ASIDE, |e| for t in &stays {
                let a = aside_id(r, t);
                e.put(a, PHOTO, r);
                e.put(a, RECIPE, t);
                e.add(a, IN, KEPT);
            })?;
        }
        let wrote = self.edit(&ENTRIES, |e| {
            if state_in(e, r) == State::Gone { return Err(GONE_FOR_GOOD.to_string()); }
            // another device's came since it was looked at
            let now = Edits::of(e.kept(r, EDITS), Vec::new())?;
            if now.edits != has.edits || !now.unseen(&has.unseen(&[])).is_empty() { return Ok(false); }
            if now.edits.as_ref() != to || !now.apart.is_empty() { e.put(r, EDITS, &text); }
            Ok(true)
        })??;
        if !wrote {
            let has = self.edits(id)?;
            return if over.is_some() { Ok(Some(has)) } else { self.save_edit(id, to, None, &has.unseen(&[]), instead) };
        }
        let done: Vec<RecordId> = self.read(|db| asides(db, r))?.into_iter().filter(|(_, a)| Some(a) == to || (seen.contains(a) && !instead.contains(a))).map(|a| a.0).collect();
        if !done.is_empty() { self.edit(&ASIDE, |e| for a in done { e.remove(a, IN, KEPT); })?; }
        Ok(None)
    }
}

fn asides(db: &Db, photo: RecordId) -> Vec<(RecordId, Recipe)> {
    let there = |a: &RecordId| db.members(&ASIDE, *a, IN).iter().any(|m| m == KEPT);
    db.find(&ASIDE, PHOTO, photo).into_iter().filter(there).filter_map(|a| Some((a, serde_json::from_str(&db.text(&ASIDE, a, RECIPE)?).ok()?))).collect()
}

fn album_record(id: &str) -> Result<RecordId, String> { hex::decode(id).ok().and_then(|b| b.try_into().ok()).ok_or("say which album".into()) }
fn member(album: RecordId, photo: RecordId) -> RecordId { commonty_records::hash(&[album, photo].concat())[..16].try_into().expect("half of a hash") }

impl Facts {
    /// What a person changed of an album: its name, what is in it, their order,
    /// or whether it is there. A photo moved writes the photo moved
    pub(crate) fn album(&self, id: &str, before: Option<&Album>, after: Option<&Album>) -> Result<(), String> {
        let a = album_record(id)?;
        let Some(after) = after else {
            // what is in it stays noted: put back, it is there again
            return if before.is_some() { self.edit(&ALBUMS, |e| e.remove(a, IN, KEPT)) } else { Ok(()) };
        };
        if before.is_none_or(|b| b.name != after.name) {
            self.edit(&ALBUMS, |e| {
                e.put(a, NAME, &after.name);
                if before.is_none() { e.put(a, CREATED, number(after.created)); e.add(a, IN, KEPT); }
            })?;
        }
        let none = Vec::new();
        let was = before.map_or(&none, |b| &b.items);
        if *was == after.items { return Ok(()); }
        let had: BTreeSet<&Id> = was.iter().collect();
        let has: BTreeSet<&Id> = after.items.iter().collect();
        // added at the end, as nearly always: the last one's place alone is read
        let from = if after.items.starts_with(was) { was.len().saturating_sub(1) } else { 0 };
        let order = &after.items[from..];
        let now: Vec<Option<Vec<u8>>> = self.read(|db| order.iter().map(|p| had.contains(p).then(|| db.bytes(&MEMBERS, member(a, record(p)), PLACE).unwrap_or_default())).collect())?;
        let new = places(&now);
        self.edit(&MEMBERS, |e| {
            for p in was.iter().filter(|p| !has.contains(p)) { e.remove(member(a, record(p)), IN, KEPT); }
            for (p, place) in order.iter().zip(new) {
                let m = member(a, record(p));
                if let Some(place) = place { e.put(m, PLACE, place); }
                if !had.contains(p) { e.put(m, ALBUM, a); e.put(m, PHOTO, record(p)); e.add(m, IN, KEPT); }
            }
        })
    }

    /// An album deleted a moment ago, there again with what is noted of it
    pub(crate) fn album_back(&self, id: &str) -> Result<(), String> {
        let a = album_record(id)?;
        self.edit(&ALBUMS, |e| e.add(a, IN, KEPT))
    }

    pub(crate) fn album_details(&self, id: &str, before: &Details, after: &Details) -> Result<(), String> {
        let a = album_record(id)?;
        self.edit(&ALBUMS, |e| {
            if before.about != after.about { e.put(a, ABOUT, &after.about); }
            if before.cover != after.cover { e.put(a, COVER, after.cover.as_deref().unwrap_or("")); }
            if before.by_hand != after.by_hand { e.put(a, BY_HAND, if after.by_hand { YES } else { "" }); }
        })
    }
}

// The first place in an album, and the step to the next at its end: a photo
// put last takes four bytes, however many were put there one by one
const FIRST: u32 = 0x4000_0080;
const NEXT: u32 = 0x100;

fn next(after: &[u8]) -> Vec<u8> {
    if after.is_empty() { return FIRST.to_be_bytes().to_vec(); }
    let mut head = [0; 4];
    for (h, b) in head.iter_mut().zip(after) { *h = *b; }
    match ((u32::from_be_bytes(head) & !(NEXT - 1)) | 0x80).checked_add(NEXT) { Some(n) => n.to_be_bytes().to_vec(), None => position(after, &[]) }
}

fn between(after: &[u8], before: &[u8], out: &mut [Option<Vec<u8>>]) {
    if out.is_empty() { return; }
    let mid = out.len() / 2;
    let place = position(after, before);
    let (low, rest) = out.split_at_mut(mid);
    between(after, &place, low);
    between(&place, before, &mut rest[1..]);
    rest[0] = Some(place);
}

/// The places to write for these to stand in this order, each given its place
/// now, if it has one: as few as can be
fn places(now: &[Option<Vec<u8>>]) -> Vec<Option<Vec<u8>>> {
    // the longest run already in order stays: for each length, where the
    // lowest end of a run of it is
    let mut ends: Vec<usize> = Vec::new();
    let mut back: Vec<Option<usize>> = vec![None; now.len()];
    for (i, p) in now.iter().enumerate() {
        let Some(p) = p.as_ref().filter(|p| !p.is_empty()) else { continue };
        let at = ends.partition_point(|e| now[*e].as_ref() < Some(p));
        back[i] = at.checked_sub(1).map(|a| ends[a]);
        if at == ends.len() { ends.push(i) } else { ends[at] = i }
    }
    let mut stays = vec![false; now.len()];
    let mut at = ends.last().copied();
    while let Some(i) = at { stays[i] = true; at = back[i]; }
    let mut out = vec![None; now.len()];
    let mut i = 0;
    while i < now.len() {
        if stays[i] { i += 1; continue; }
        let end = (i..now.len()).find(|n| stays[*n]).unwrap_or(now.len());
        let mut last: Vec<u8> = i.checked_sub(1).and_then(|b| now[b].clone()).unwrap_or_default();
        match now.get(end).and_then(Option::as_ref) {
            Some(before) => between(&last, before, &mut out[i..end]),
            None => for o in &mut out[i..end] { last = next(&last); *o = Some(last.clone()); },
        }
        i = end;
    }
    out
}

/// The entries deleted for good
pub(crate) fn gone(db: &Db) -> Vec<Id> {
    let there: BTreeSet<RecordId> = db.column_of(&ENTRIES, IN, |_| Some(())).into_iter().map(|(r, ())| r).collect();
    let read = |r: &RecordId| item(r, &db.bytes(&ENTRIES, *r, FILE)?).map(|i| i.id);
    db.column(&ENTRIES, GONE, |_| Some(())).into_iter().filter(|(r, ())| !there.contains(r)).filter_map(|(r, ())| read(&r)).collect()
}

/// What a freeing pass must know of one original: read from the records as
/// they are, never from the library in memory
#[derive(Default, Debug)]
pub(crate) struct Original {
    /// an entry that is not surely deleted for good needs it
    pub needed: bool,
    /// the deletions of its entries: when, and by which device
    pub gone: BTreeSet<(i64, String)>,
    /// its entries
    pub of: Vec<Id>,
    /// one of them is there, and what its file is: the fingerprint, the bytes
    pub there: Option<(Id, u64)>,
}

/// Every original an entry names. Anything that does not read, or is not known
/// for what it is, is an error, for it may be what needs one
pub(crate) fn originals(db: &Db) -> Result<BTreeMap<String, Original>, String> {
    let unsure = || "a photo's record does not read, so no original goes".to_string();
    drop(db.store().map_err(|e| e.to_string())?);
    let mut items: BTreeMap<RecordId, Item> = BTreeMap::new();
    for (r, i) in db.column_by(&ENTRIES, FILE, |r, b| Some(item(r, b))) { items.insert(r, i.ok_or_else(unsure)?); }
    if db.list(&ENTRIES, usize::MAX).iter().any(|r| !items.contains_key(r)) { return Err(unsure()); }
    let holds: BTreeMap<RecordId, Holds> = db.column_of(&ENTRIES, IN, |m| Some(Holds::of(m))).into_iter().collect();
    // changes of this device not made again when it came back: the person is
    // still to say what they want
    let asked: BTreeSet<RecordId> = db.unsent().into_iter().filter(|u| u.table == ENTRIES.name()).map(|u| u.record).collect();
    let marked: BTreeSet<RecordId> = db.column(&ENTRIES, GONE, |_| Some(())).into_iter().map(|(r, ())| r).collect();
    let mut out: BTreeMap<String, Original> = BTreeMap::new();
    for (r, i) in items {
        let o = out.entry(i.content).or_default();
        o.of.push(i.id);
        let there = holds.get(&r).copied().unwrap_or_default().state(marked.contains(&r)) != State::Gone;
        if there { o.there = Some((i.fp, i.bytes)); }
        if there || asked.contains(&r) { o.needed = true; continue; }
        for g in db.kept(&ENTRIES, r, GONE) {
            let (at, by) = g.split_once(' ').ok_or_else(unsure)?;
            o.gone.insert((at.parse().map_err(|_| unsure())?, by.to_string()));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there(now: &[Option<Vec<u8>>]) -> Vec<Vec<u8>> { now.iter().zip(places(now)).map(|(was, new)| new.or(was.clone()).unwrap()).collect() }

    #[test]
    fn an_order_is_kept_by_writing_what_moved() {
        let first = there(&vec![None; 3000]);
        assert!(first.windows(2).all(|w| w[0] < w[1]) && first.iter().all(|p| p.len() == 4));
        let mut moved: Vec<Option<Vec<u8>>> = first.iter().cloned().map(Some).collect();
        let one = moved.remove(2900);
        moved.insert(3, one);
        assert_eq!(places(&moved).iter().flatten().count(), 1);
        let now = there(&moved);
        assert!(now.windows(2).all(|w| w[0] < w[1]));
        // turned round whole, and some put in the middle
        let turned: Vec<Option<Vec<u8>>> = now.into_iter().rev().map(Some).collect();
        let mut mixed: Vec<Option<Vec<u8>>> = there(&turned).into_iter().map(Some).collect();
        mixed.splice(70..70, vec![None; 500]);
        let now = there(&mixed);
        assert!(now.windows(2).all(|w| w[0] < w[1]));
        assert!(now.iter().map(Vec::len).max().unwrap() < 12, "{:?}", now.iter().map(Vec::len).max());
        // two devices picked one place apart, and something goes between
        let same = vec![Some(vec![5]), None, Some(vec![5]), Some(vec![9])];
        assert!(there(&same).windows(2).all(|w| w[0] < w[1]));
    }

    // one by one at the end, as they are added over years
    #[test]
    fn a_place_at_the_end_stays_short() {
        let mut last = Vec::new();
        for _ in 0..100_000 { let n = next(&last); assert!(n > last && n.len() == 4); last = n; }
        assert!(next(&[0xff; 9]) > vec![0xff; 9]);
    }

    #[test]
    fn a_files_record_is_read_as_it_was_written() {
        let mut i = Item { id: [3; 32], fp: [7; 32], content: format!("{}-2", hex::encode([7; 32])), taken: 0, offset_minutes: 0, bytes: 1 << 40, width: 4000, height: 3000, media: 1, duration_ms: 9,
            name: "Ünder.JPG".into(), kind: "jpeg".into(), camera: Some("Éclair".into()), place: Some(Place { lat: -1.5, lon: 179.25 }), caption: None, screenshot: true, favourite: false, hidden: false,
            trashed: None, edits: None, from: Some("import".into()), changed: 0, dated: true, other: Default::default() };
        let r = record(&i.id);
        assert_eq!(item(&r, &file(&i)).unwrap(), i);
        // what a later version adds is passed over; a part of one is none
        let mut later = file(&i);
        later[0] = 2;
        later.extend([1, 2, 3]);
        assert_eq!(item(&r, &later).unwrap(), i);
        for n in 0..file(&i).len() { assert!(item(&r, &file(&i)[..n]).is_none(), "{n}"); }
        i.content = "named otherwise".into();
        (i.camera, i.place, i.from) = (None, None, None);
        assert_eq!(item(&r, &file(&i)).unwrap(), i);
    }
}
