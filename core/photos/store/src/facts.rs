//! Photos' facts in the person's records (docs/design/photos-records.md):
//! the tables, how a fact is written, and the library read from them. Each
//! fact is a field of its own, so what two devices changed apart is joined by
//! the records and by nothing here.
use commonty_photos_core::closed::Closed;
use commonty_photos_core::dates::{self, Before, Date, Dates};
use commonty_photos_core::facts;
use commonty_photos_core::library::{Album, Details, Item, Library, Place, View};
use commonty_photos_core::recipe::Recipe;
use commonty_records::codec::{Reader, Writer};
use commonty_records::RecordId;
use commonty_records_store::app::{members, position, Bytes, Db, Edit, Indexes, Kept, Latest, Set, Table, Text};
use commonty_records_store::home::App;
use rayon::prelude::*;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// The name Photos has among the apps that keep records
pub const APP: &str = "photos";

pub(crate) const ENTRIES: Table = Table::new("photos.entries", 1);
pub(crate) const FILE: Bytes = Bytes::new("file");
// what a person sets: of two changes made apart the newest shows, and a wrong
// clock pins nothing, for a change made knowing of one always follows it
const TAKEN: Latest = Latest::new("taken");
const CAPTION: Latest = Latest::new("caption");
const FAVOURITE: Latest = Latest::new("favourite");
const HIDDEN: Latest = Latest::new("hidden");
const TRASHED: Latest = Latest::new("trashed");
const EDITS: Kept = Kept::new("edits");
// where it was taken, once that was put right: before that `file` has it
const WHERE: Latest = Latest::new("where");
// what is known of a photo beyond the first form (`Item::other`), each a field
// of its own, so that two devices that change different ones both win. A name
// that is not here is not written, and said: one more fact is one more line
const FACTS: [Latest; 13] = [Latest::new("people"), Latest::new(ARCHIVED), Latest::new(WITH), Latest::new("bare"), Latest::new(IMPORT), Latest::new(TOUCHED), Latest::new("copyOf"), Latest::new("approved"), Latest::new("series"), Latest::new("collage"), Latest::new("mark"), Latest::new("film"), Latest::new("looked")];
const ARCHIVED: &str = "archived";
const WITH: &str = "with";
const IMPORT: &str = "import";
const TOUCHED: &str = "touched";
// what a person said of when and where it was taken (`Item::dates`): a date said
// on one device and a place on another are both there, and of two dates the one
// that gives way is still among what was said
const OWN: Latest = Latest::new("own");
const RIGHT: Latest = Latest::new("right");
const DATE: Latest = Latest::new("date");
const STANDS: Latest = Latest::new("stands");
const SAID: Set = Set::new("said");
// the file of a saved copy whose original is gone: it is this from then on,
// whatever a device that did not know of it writes of the one before
const REMADE: Bytes = Bytes::new("remade");
// each file it ever became, as `remade` has it: an edit may be of any (`drawn_on`)
const FILES: Set = Set::new("files");
// every file it was to be made, and when: one that is not its file may go
const MADE: Set = Set::new("made");
const GONE: Kept = Kept::new("gone");
// where a photo or an album is (State); of an album, whether it is there
const IN: Set = Set::new("in");
const LIBRARY: &str = "library";
const KEPT: &str = "kept";

const ALBUMS: Table = Table::new("photos.albums", 1);
const NAME: Latest = Latest::new("name");
const ABOUT: Latest = Latest::new("about");
const COVER: Latest = Latest::new("cover");
const BY_HAND: Latest = Latest::new("by_hand");
const CREATED: Bytes = Bytes::new("created");

// one for a photo in an album, its id made from both
const MEMBERS: Table = Table::new("photos.in", 1);
const ALBUM: Bytes = Bytes::new("album");
const PHOTO: Bytes = Bytes::new("photo");
const PLACE: Latest = Latest::new("place");

// an edit another took the place of, its id made from the photo and the edit
const ASIDE: Table = Table::new("photos.aside", 1);
const RECIPE: Text = Text::new("recipe");

const SETTINGS: Table = Table::new("photos.settings", 1);
const SETTING: RecordId = [1; 16];
const TRASH_DAYS: Latest = Latest::new("trash_days");

const YES: &str = "1";
// taken off. Written as a value: the store's empty one takes away only what its
// writer saw, and a later "no" would lose to an earlier "yes" made apart
const NO: &str = "\0";
fn given(b: &[u8]) -> &[u8] { if b == NO.as_bytes() { &[] } else { b } }
type Id = [u8; 32];

/// What Photos asks of the store for its lists
pub fn indexes(indexes: Indexes) -> Indexes { indexes.by_value(&ASIDE, PHOTO) }

/// The person's records as the device lends them to Photos: asked for each
/// time, for the store is opened anew when the account's keys change
#[derive(Clone)]
pub struct Facts(Arc<dyn Fn() -> Result<App, String> + Send + Sync>);

impl Facts {
    pub fn new(of: impl Fn() -> Result<App, String> + Send + Sync + 'static) -> Facts { Facts(Arc::new(of)) }

    /// A store by itself in `dir`, of no account and sent to nobody, its key
    /// in this text: what the app's walk shows, and tests
    pub fn alone(dir: &std::path::Path) -> Result<Facts, String> {
        use commonty_storage::keys::{GenKeys, Ring};
        let mut ring = Ring::default();
        ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
        let keys = commonty_records_store::seal::Keys::new(Arc::new(ring), Arc::new(ed25519_dalek::SigningKey::from_bytes(&[7; 32])), "alone");
        let home = commonty_records_store::home::Home::open(dir, keys, Box::new(|_| commonty_records_store::Standing::Now), indexes(Indexes::default())).map_err(|e| e.to_string())?;
        let app = home.app(APP);
        Ok(Facts::new(move || Ok(app.clone())))
    }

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

fn goes(e: &mut Edit, r: RecordId, now: i64, me: &str) {
    e.remove(r, IN, LIBRARY);
    e.remove(r, IN, KEPT);
    e.put(r, GONE, format!("{now} {me}"));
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
// nothing in the file says when it was taken
const UNDATED: u8 = 64;

fn file(i: &Item) -> Vec<u8> {
    let print = hex::encode(i.fp);
    let rest = i.content.strip_prefix(&print);
    let mut w = Writer::default();
    w.u8(FORM);
    let flag = |on: bool, f: u8| if on { f } else { 0 };
    w.u8(flag(i.screenshot, SCREENSHOT) | flag(i.dated, DATED) | flag(i.place.is_some(), PLACED) | flag(i.camera.is_some(), CAMERA) | flag(i.from.is_some(), FROM) | flag(rest.is_some(), BY_PRINT) | flag(i.dates().file_only, UNDATED));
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

// what is in it, where it lies
struct File<'a> { flags: u8, id: &'a [u8], fp: Id, content: &'a str, bytes: u64, width: u32, height: u32, media: u8, duration_ms: u32, name: &'a str, kind: &'a str, place: Option<Place>, camera: Option<&'a str>, from: Option<&'a str> }

impl File<'_> {
    fn of(b: &[u8]) -> Option<File<'_>> {
        let mut c = Reader(b);
        if c.u8()? < FORM { return None; }
        let flags = c.u8()?;
        let on = |f: u8| flags & f != 0;
        let text = |b| std::str::from_utf8(b).ok();
        let (id, fp) = (c.raw(16)?, c.array()?);
        let content = text(c.bytes()?)?;
        if content.is_empty() && !on(BY_PRINT) { return None; }
        let small = |n: u64| u32::try_from(n).ok();
        let (bytes, width, height) = (c.varint()?, small(c.varint()?)?, small(c.varint()?)?);
        let (media, duration_ms) = (u8::try_from(c.varint()?).ok()?, small(c.varint()?)?);
        let (name, kind) = (text(c.bytes()?)?, text(c.bytes()?)?);
        let mut degrees = || c.array().map(f64::from_le_bytes);
        let place = if on(PLACED) { Some(Place { lat: degrees()?, lon: degrees()? }) } else { None };
        let camera = if on(CAMERA) { Some(text(c.bytes()?)?) } else { None };
        let from = if on(FROM) { Some(text(c.bytes()?)?) } else { None };
        Some(File { flags, id, fp, content, bytes, width, height, media, duration_ms, name, kind, place, camera, from })
    }
}

// An edit belongs to the file it was drawn on, and says which where that is not
// `file`: "<the original's name> <recipe>". So one saved on another device just
// as the copy became a file of its own is drawn on the picture its maker saw
fn drawn_on(edit: &[u8]) -> (Option<&str>, &[u8]) {
    // (its name begins with its fingerprint: what does not is no name, and the
    // whole of it an edit this version can't read)
    let named = edit.len() > 64 && edit[..64].iter().all(u8::is_ascii_hexdigit);
    match edit.iter().position(|b| *b == b' ').filter(|_| named) {
        Some(n) => (std::str::from_utf8(&edit[..n]).ok(), &edit[n + 1..]),
        None => (None, edit),
    }
}
fn original_in(r: &RecordId, file: &[u8]) -> Option<String> { item(r, file).map(|i| i.0.content) }
fn unhex(m: &[u8]) -> Option<Vec<u8>> { hex::decode(m).ok() }

// the file an entry is now: the one its edit is of, or else what it became
fn file_now<'a>(r: &RecordId, file: &'a [u8], remade: &'a [u8], edit: &[u8], files: &[u8]) -> Option<std::borrow::Cow<'a, [u8]>> {
    if edit.is_empty() { return Some(if remade.is_empty() { file } else { remade }.into()); }
    let Some(on) = drawn_on(edit).0 else { return Some(file.into()) };
    if original_in(r, remade).as_deref() == Some(on) { return Some(remade.into()); }
    members(files).filter_map(unhex).find(|f| original_in(r, f).as_deref() == Some(on)).map(Into::into)
}
fn file_in(db: &Db, r: RecordId) -> Option<Vec<u8>> {
    let v = db.row(&ENTRIES, r, &[FILE.name(), REMADE.name(), EDITS.name(), FILES.name()]);
    file_now(&r, &v[0], &v[1], &v[2], &v[3]).map(|f| f.into_owned())
}
// its original's name alone, as the store is in a change
fn original_now(e: &Edit, r: RecordId) -> Option<String> {
    let edit = e.bytes(r, EDITS).unwrap_or_default();
    if let Some(on) = drawn_on(&edit).0 { return Some(on.into()); }
    original_in(&r, &e.bytes(r, REMADE).filter(|_| edit.is_empty()).or_else(|| e.bytes(r, FILE))?)
}

// with whether nothing in the file says its date
fn item(r: &RecordId, b: &[u8]) -> Option<(Item, bool)> {
    let f = File::of(b)?;
    let on = |x: u8| f.flags & x != 0;
    let mut id = [0; 32];
    id[..16].copy_from_slice(r);
    id[16..].copy_from_slice(f.id);
    let content = if on(BY_PRINT) { hex::encode(f.fp) + f.content } else { f.content.into() };
    Some((Item { id, fp: f.fp, content, taken: 0, offset_minutes: 0, bytes: f.bytes, width: f.width, height: f.height, media: f.media, duration_ms: f.duration_ms,
        name: f.name.into(), kind: f.kind.into(), camera: f.camera.map(Into::into), place: f.place, caption: None, screenshot: on(SCREENSHOT), favourite: false, hidden: false,
        trashed: None, edits: None, from: f.from.map(Into::into), changed: 0, dated: on(DATED), other: Default::default() }, on(UNDATED)))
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
fn recipe(text: &[u8]) -> Recipe { serde_json::from_slice(drawn_on(text).1).unwrap_or_default() }
fn text_of(r: &Recipe) -> Result<String, String> { serde_json::to_string(r).map_err(|e| e.to_string()) }

fn to_fact(b: &[u8]) -> Option<Value> { serde_json::from_slice(b).ok() }

fn text<T: serde::Serialize>(v: &T) -> Result<String, String> { serde_json::to_string(v).map_err(|e| e.to_string()) }
fn read<T: serde::de::DeserializeOwned>(b: &[u8]) -> Option<T> { serde_json::from_slice(given(b)).ok() }

// all that was said of it, what is shown now too
fn said(d: &Dates) -> Result<BTreeSet<String>, String> {
    let date = d.date.iter().filter_map(|s| Some(Before { at: s.at, date: Some(s.to?), place: None }));
    let place = d.place.iter().filter_map(|s| Some(Before { at: s.at, date: None, place: Some(s.to.clone()?) }));
    d.earlier.iter().cloned().chain(date).chain(place).map(|b| text(&b)).collect()
}

fn write_dates(e: &mut Edit, r: RecordId, before: &Item, after: &Item) -> Result<(), String> {
    let (was, is) = (before.dates(), after.dates());
    let read = |i: &Item, d: &Dates| i.other.get("dates").is_none_or(|v| serde_json::to_value(d).is_ok_and(|d| d == *v));
    if !is.other.is_empty() || !read(after, &is) { return Err("Photos keeps nothing else of a date".into()); }
    fn put<T: serde::Serialize + PartialEq>(e: &mut Edit, r: RecordId, f: Latest, was: &Option<T>, is: &Option<T>) -> Result<(), String> {
        if was != is { e.put(r, f, is.as_ref().map(text).transpose()?.as_deref().unwrap_or(NO)); }
        Ok(())
    }
    put(e, r, OWN, &was.own, &is.own)?;
    put(e, r, DATE, &was.date, &is.date)?;
    put(e, r, STANDS, &was.place, &is.place)?;
    if was.right != is.right { e.put(r, RIGHT, if is.right { YES } else { NO }); }
    let (had, has) = (said(&was)?, said(&is)?);
    for s in has.difference(&had) { e.add(r, SAID, s); }
    for s in had.difference(&has) { e.remove(r, SAID, s); }
    Ok(())
}

fn to_dates(file_only: bool, own: &[u8], right: &[u8], date: &[u8], stands: &[u8], all: &[u8]) -> Dates {
    let mut d = Dates { file_only, right: !given(right).is_empty(), own: read(own), date: read(date), place: read(stands), ..Dates::default() };
    let now = said(&d).unwrap_or_default();
    let mut earlier: Vec<(Before, &[u8])> = members(all).filter(|m| !now.iter().any(|n| n.as_bytes() == *m)).filter_map(|m| Some((read::<Before>(m)?, m))).collect();
    earlier.sort_by(|a, b| a.0.at.cmp(&b.0.at).then(a.1.cmp(b.1)));
    d.earlier = earlier.into_iter().map(|b| b.0).collect();
    d
}

// the date alone, as `dates::settle` works it out
fn to_date(taken: &[u8], own: &[u8], date: &[u8]) -> Date {
    let as_written = || { let (taken, offset) = to_taken(taken).unwrap_or_default(); Date { taken, offset, ..Date::default() } };
    if given(own).is_empty() { return as_written(); }
    let Some(own) = read::<dates::Own>(own) else { return as_written() };
    match read::<dates::Set<Date>>(date) { Some(s) => s.to.unwrap_or(Date { taken: own.taken, offset: own.offset, ..Date::default() }), None => as_written() }
}

fn place_now(p: Option<&Place>) -> Vec<u8> { p.map_or(vec![0], |p| [&[1][..], &p.lat.to_le_bytes(), &p.lon.to_le_bytes()].concat()) }
fn to_place(b: &[u8]) -> Option<Option<Place>> {
    let n = |at: usize| Some(f64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?));
    match b { [0] => Some(None), [1, ..] => Some(Some(Place { lat: n(1)?, lon: n(9)? })), _ => None }
}

// the facts that differ, written each in its field
fn write_facts(e: &mut Edit, r: RecordId, before: &Map<String, Value>, after: &Map<String, Value>) -> Result<(), String> {
    for name in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        let (was, is) = (before.get(name), after.get(name));
        if was == is { continue; }
        let text = is.map(Value::to_string);
        if name == "dates" { continue; }
        let Some(at) = FACTS.iter().position(|f| f.name() == name) else { return Err(format!("Photos keeps no fact called {name}")) };
        e.put(r, FACTS[at], text.as_deref().unwrap_or(NO));
    }
    Ok(())
}

/// The library as the store on this device has it
#[derive(Clone)]
pub(crate) struct Read {
    pub lib: Library,
    /// another number whenever it may differ; none once a change was made here
    pub turn: Option<u64>,
    /// entries that are there and do not read
    pub unread: BTreeSet<String>,
}

impl std::ops::Deref for Read { type Target = Library; fn deref(&self) -> &Library { &self.lib } }
impl std::ops::DerefMut for Read { fn deref_mut(&mut self) -> &mut Library { &mut self.lib } }

// what an entry is read from, in `entry`'s order
fn fields() -> Vec<&'static str> {
    let mut all = vec![FILE.name(), TAKEN.name(), CAPTION.name(), FAVOURITE.name(), HIDDEN.name(), WHERE.name(), EDITS.name(), GONE.name(), IN.name(), TRASHED.name(), REMADE.name(), OWN.name(), RIGHT.name(), DATE.name(), STANDS.name(), SAID.name(), FILES.name()];
    all.extend(FACTS.iter().map(|f| f.name()));
    all
}

enum Entry { There(Box<Item>), Gone, Unread }

// one entry of its fields' bytes, each empty where it has none
fn entry(r: &RecordId, v: &[&[u8]]) -> Option<Entry> {
    let &[file, taken, caption, favourite, hidden, place, edits, gone, held, trashed, remade, own, right, date, stands, said, files, ref facts @ ..] = v else { return None };
    if file.is_empty() { return None; }
    // an edit of a file nothing is known of yet hides no photo: it is one that
    // does not read, over what the photo was before it
    let now = file_now(r, file, remade, edits, files);
    let known = now.is_some();
    let Some((mut i, undated)) = item(r, now.as_deref().unwrap_or(if remade.is_empty() { file } else { remade })) else { return Some(Entry::Unread) };
    match Holds::of(&mut members(held)).state(!gone.is_empty()) {
        State::Gone => return Some(Entry::Gone),
        State::Trash => i.trashed = Some(to_number(trashed).unwrap_or(0)),
        State::Library => {}
    }
    (i.taken, i.offset_minutes) = to_taken(taken).unwrap_or_default();
    let [caption, favourite, hidden] = [caption, favourite, hidden].map(given);
    if !caption.is_empty() { i.caption = String::from_utf8(caption.to_vec()).ok(); }
    (i.favourite, i.hidden) = (!favourite.is_empty(), !hidden.is_empty());
    if let Some(p) = to_place(place) { i.place = p; }
    for (f, b) in FACTS.iter().map(|f| f.name()).zip(facts) {
        let b = given(b);
        if !b.is_empty() { if let Some(v) = to_fact(b) { i.other.insert(f.into(), v); } }
    }
    if undated || [own, right, date, stands, said].iter().any(|b| !b.is_empty()) { i.set_dates(&to_dates(undated, own, right, date, stands, said)); }
    if !edits.is_empty() { (i.edits, i.changed) = (Some(if known { recipe(edits) } else { Recipe::default() }), edit_number(edits)); }
    Some(Entry::There(Box::new(i)))
}

/// A heading and a day under it (`dates::stands`), and how many stand there
pub type Stand = ((u32, u8), u32);

// in the grid's order, the newest first
pub(crate) fn stands(of: impl Iterator<Item = (u32, u8)>) -> Vec<Stand> {
    let mut all: BTreeMap<(u32, u8, u32), u32> = BTreeMap::new();
    let mut add = |(month, day): (u32, u8), n: u32| *all.entry((dates::rank(month), day, month)).or_default() += n;
    // photos come by their time, mostly: those of a day at once
    let mut run: Option<((u32, u8), u32)> = None;
    for at in of {
        match &mut run {
            Some((day, n)) if *day == at => *n += 1,
            _ => if let Some((day, n)) = run.replace((at, 1)) { add(day, n); },
        }
    }
    if let Some((day, n)) = run { add(day, n); }
    all.into_iter().rev().map(|((_, day, month), n)| ((month, day), n)).collect()
}
pub(crate) fn stands_at(i: &Item) -> (u32, u8) { dates::stands(&dates::date(i)) }

/// The months of a view and its newest month's photos, in the grid's order, as
/// `library` has them: a pass over what tells a photo's month and whether it is
/// in the view, and then the photos of that month alone. One that does not
/// read is not shown; in an older month it counts until the library is read,
/// as reading every photo's file here would double what the first screen takes
fn first(db: &Db, view: View, open: bool, closed: impl FnOnce() -> Arc<Closed> + Send) -> First {
    if matches!(view, View::Hidden | View::HiddenTrash) && !open { return Default::default(); }
    struct Mini { stands: Option<(u32, u8)>, part_of: Option<RecordId> }
    let of = [TAKEN.name(), FAVOURITE.name(), HIDDEN.name(), GONE.name(), IN.name(), OWN.name(), DATE.name(), ARCHIVED, WITH];
    // (read from the disk meanwhile)
    let held = std::sync::OnceLock::new();
    let (all, (groups, who)) = rayon::join(|| db.rows(&ENTRIES, &of, |_, v| {
        let state = Holds::of(&mut members(v[4])).state(!v[3].is_empty());
        if state == State::Gone { return None; }
        let (favourite, hidden, archived) = (!given(v[1]).is_empty(), !given(v[2]).is_empty(), to_fact(given(v[7])) == Some(Value::Bool(true)));
        let shown = (open || !hidden) && view.holds(hidden, favourite, state == State::Trash, archived);
        let part_of = Some(given(v[8])).filter(|w| !w.is_empty()).and_then(to_fact).and_then(|w| facts::part_of(&w)).map(|id| record(&id));
        Some(Mini { stands: shown.then(|| dates::stands(&to_date(v[0], v[5], v[6]))), part_of })
    }), || if view == View::Timeline { grouped(held.get_or_init(closed)) } else { Default::default() });
    // one shown as part of another is in no view
    let at = |r: &RecordId| all.binary_search_by(|(x, _)| x.cmp(r)).ok().map(|n| &all[n].1);
    let part = |r: &RecordId, m: &Mini| m.part_of.is_some_and(|l| l != *r && at(&l).is_some_and(|l| l.part_of.is_none()));
    // nor one under another that is (closed.rs)
    let place = places_of(&who, &all.iter().map(|(r, _)| r).collect::<Vec<_>>());
    // the one on top of a group, and the place of each of it that is there
    let as_one = || groups.iter().filter_map(|g| {
        let at = &place[g.from..][..g.ids.len()];
        Some((at[g.top]?, g, at))
    });
    let there = |n: usize| all[n].1.stands.filter(|_| !part(&all[n].0, &all[n].1));
    let mut under = vec![false; if groups.is_empty() { 0 } else { all.len() }];
    for (top, _, at) in as_one() { if there(top).is_some() { for n in at.iter().flatten() { under[*n] = *n != top; } } }
    let shown = || (0..all.len()).filter(|n| !under.get(*n).is_some_and(|u| *u)).filter_map(|n| Some((&all[n].0, there(n)?)));
    let mut stand = stands(shown().map(|(_, s)| s));
    while let Some(((newest, _), _)) = stand.first().copied() {
        let items = month(db, all.len(), shown().filter(|(_, s)| s.0 == newest).map(|(r, _)| *r).collect());
        stand.retain(|((m, _), _)| *m != newest);
        if items.is_empty() { continue; }
        let (mut counts, mut shows_for) = (BTreeMap::new(), HashMap::new());
        for (top, g, at) in as_one() {
            let Some((month, _)) = all[top].1.stands else { continue };
            let of = || g.ids.iter().zip(at).filter(|(_, n)| n.is_some_and(|n| all[n].1.stands.is_some())).map(|(i, _)| *i);
            let many = of().count() as u32;
            if many < 2 { continue; }
            *counts.entry(month).or_default() += many - 1;
            if month == newest { shows_for.insert(g.ids[g.top], of().collect()); }
        }
        let here: BTreeSet<RecordId> = items.iter().map(|i| record(&i.id)).collect();
        let films: BTreeSet<RecordId> = all.iter().filter(|(r, m)| m.part_of.is_some_and(|l| here.contains(&l)) && part(r, m)).filter_map(|(_, m)| m.part_of).collect();
        let moving = items.iter().filter(|i| i.media != 1 && i.edits.is_none() && (i.inside().is_some() || films.contains(&record(&i.id)))).map(|i| i.id).collect();
        return First { moving, stand: stands(items.iter().map(stands_at)).into_iter().chain(stand).collect(), newest: items, under: counts, shows_for };
    }
    Default::default()
}

// one shown as one: its photos, which of them is on top, and where among all
// the groups' photos they begin
struct Group<'a> { ids: &'a [Id], top: usize, from: usize }

// the groups, and every photo of them by its id, with its number among them
fn grouped(closed: &Closed) -> (Vec<Group<'_>>, Vec<(RecordId, usize)>) {
    let mut from = 0;
    let groups: Vec<Group> = closed.tops().filter_map(|t| {
        let ids = closed.of(t)?;
        let g = Group { ids, top: ids.iter().position(|i| i == t)?, from };
        from += ids.len();
        Some(g)
    }).collect();
    let mut who: Vec<(RecordId, usize)> = groups.iter().flat_map(|g| g.ids).enumerate().map(|(n, i)| (record(i), n)).collect();
    who.sort_unstable();
    (groups, who)
}

// where each of them is in `all`, whose ids are in order too: one pass
fn places_of(who: &[(RecordId, usize)], all: &[&RecordId]) -> Vec<Option<usize>> {
    let mut out = vec![None; who.len()];
    let mut all = all.iter().enumerate().peekable();
    for (r, n) in who {
        while all.next_if(|(_, a)| **a < r).is_some() {}
        out[*n] = all.peek().filter(|(_, a)| **a == r).map(|(place, _)| *place);
    }
    out
}

/// What the first screen shows
#[derive(Clone, Debug, Default, PartialEq)]
pub struct First {
    /// how many photos stand under each heading and day, in the grid's order
    pub stand: Vec<Stand>,
    /// the newest month's photos
    pub newest: Vec<Item>,
    /// how many more others show for, by heading (`Photos::under`)
    pub under: BTreeMap<u32, u32>,
    /// of the newest month's, those each that shows for others has under it,
    /// itself among them (`Photos::shows_for`)
    pub shows_for: HashMap<Id, Vec<Id>>,
    /// of the newest month's, those whose film plays (`Library::moving`)
    pub moving: BTreeSet<Id>,
}

// these photos of `all`, newest first, without those that do not read
fn month(db: &Db, all: usize, of: Vec<RecordId>) -> Vec<Item> {
    let made = |r: &RecordId, v: &[&[u8]]| match entry(r, v) { Some(Entry::There(i)) => Some(*i), _ => None };
    // a month of a few is read one by one, and not through all the others
    let mut items: Vec<Item> = if of.len() > all / 16 {
        db.rows(&ENTRIES, &fields(), |r, v| of.binary_search(r).is_ok().then(|| made(r, v)).flatten()).into_iter().map(|(_, i)| i).collect()
    } else {
        of.iter().filter_map(|r| { let v = db.row(&ENTRIES, *r, &fields()); made(r, &v.iter().map(|b| &b[..]).collect::<Vec<_>>()) }).collect()
    };
    items.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.id.cmp(&b.id)));
    items
}

pub(crate) fn library(db: &Db) -> Read {
    let turn = Some(db.turn());
    let mut unread = BTreeSet::new();
    let found = db.rows(&ENTRIES, &fields(), |r, v| entry(r, v).map(|e| match e { Entry::There(i) => Ok(Arc::from(i)), Entry::Gone => Err(true), Entry::Unread => Err(false) }));
    let mut items: Vec<(RecordId, Arc<Item>)> = Vec::with_capacity(found.len());
    for (r, i) in found {
        match i { Ok(i) => items.push((r, i)), Err(true) => {} Err(false) => { unread.insert(hex::encode(r)); } }
    }

    let mut lib = Library::default();
    for (r, ()) in db.column_of(&ALBUMS, IN, |m| Holds::of(m).kept.then_some(())) { album(db, r, &mut lib); }
    if !lib.albums.is_empty() {
        // who is in each, by place
        let rows = db.rows(&MEMBERS, &[IN.name(), ALBUM.name(), PHOTO.name(), PLACE.name()], |_, v| {
            if !Holds::of(&mut members(v[0])).kept { return None; }
            Some(v[1].try_into().ok().zip(v[2].try_into().ok()).map(|(a, p): (RecordId, RecordId)| (a, v[3].to_vec(), p)))
        });
        let mut by: BTreeMap<RecordId, Vec<(Vec<u8>, RecordId)>> = BTreeMap::new();
        for (m, row) in rows {
            let Some((a, place, p)) = row else { unread.insert(hex::encode(m)); continue };
            by.entry(a).or_default().push((place, p));
        }
        let ids: Vec<(RecordId, Id)> = items.iter().map(|(r, i)| (*r, i.id)).collect();
        // one deleted for good is in none, until it is put back
        let held = by.into_par_iter().map(|(a, mut held)| {
            held.sort_unstable();
            (a, held.iter().filter_map(|(_, p)| Some(ids[ids.binary_search_by(|i| i.0.cmp(p)).ok()?].1)).collect())
        });
        for (a, held) in held.collect::<Vec<(RecordId, Vec<Id>)>>() { if let Some(album) = lib.albums.get_mut(&hex::encode(a)) { album.items = held; } }
    }
    lib.trash_days = trash_days(db);
    lib.items = items.into_iter().map(|(_, i)| i).collect();
    Read { lib, turn, unread }
}

fn album(db: &Db, r: RecordId, lib: &mut Library) {
    let id = hex::encode(r);
    let text = |f: Latest| db.text(&ALBUMS, r, f).filter(|t| t != NO).unwrap_or_default();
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
    let held = db.row(&ENTRIES, r, &fields());
    match entry(&r, &held.iter().map(|b| &b[..]).collect::<Vec<_>>())? { Entry::There(i) => Some(*i), _ => None }
}

const GONE_FOR_GOOD: &str = "no such photo";

impl Facts {
    pub(crate) fn library(&self) -> Result<Read, String> { self.read(library) }
    pub(crate) fn first(&self, view: View, open: bool, closed: impl FnOnce() -> Arc<Closed> + Send) -> Result<First, String> { self.read(|db| first(db, view, open, closed)) }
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
                if i.hidden { e.put(r, HIDDEN, YES); }
                if let Some(x) = i.edits.as_ref().filter(|x| !x.is_empty()) { e.put(r, EDITS, text_of(x)?); }
                write_facts(e, r, &Map::new(), &i.other)?;
                write_dates(e, r, &Item { other: Map::new(), ..(*i).clone() }, i)?;
                if let Some(at) = i.trashed { e.put(r, TRASHED, number(at)); } else { e.add(r, IN, LIBRARY); }
                e.add(r, IN, KEPT);
            }
            Ok(())
        })?
    }

    /// What differs between `before` and `after`, and nothing else of the
    /// entry. Its edits are not changed here (`save_edit`)
    pub(crate) fn change(&self, before: &Item, after: &Item) -> Result<(), String> {
        if before.edits != after.edits { return Err("a photo's edits are saved by themselves".into()); }
        let r = record(&after.id);
        // a copy that became a file of its own has it there
        let (there, field) = self.read(|db| {
            let now = file_in(db, r);
            let is = now.is_some() && now == db.bytes(&ENTRIES, r, REMADE);
            (now, if is { REMADE } else { FILE })
        })?;
        // a place put right is a field of its own: `file` keeps the one it came with
        let came = there.as_deref().and_then(|b| item(&r, b)).map_or_else(|| before.place.clone(), |i| i.0.place);
        let file = |i: &Item| file(&Item { place: came.clone(), ..i.clone() });
        let whole = there.is_none_or(|b| b == file(before));
        if file(before) != file(after) && !whole { return Err("another device's app wrote more of this photo than this one knows".into()); }
        self.edit(&ENTRIES, |e| {
            // deleted for good by another device since it was shown
            if state_in(e, r) == State::Gone { return Err(GONE_FOR_GOOD.to_string()); }
            if file(before) != file(after) && original_in(&r, &e.bytes(r, field).unwrap_or_default()).is_some_and(|c| c != before.content) { return Err("this photo's file is changing".into()); }
            if file(before) != file(after) { e.put(r, field, file(after)); }
            if before.place != after.place { e.put(r, WHERE, place_now(after.place.as_ref())); }
            write_facts(e, r, &before.other, &after.other)?;
            write_dates(e, r, before, after)?;
            if taken(before) != taken(after) { e.put(r, TAKEN, taken(after)); }
            if before.caption != after.caption { e.put(r, CAPTION, after.caption.as_deref().unwrap_or(NO)); }
            for (field, was, is) in [(FAVOURITE, before.favourite, after.favourite), (HIDDEN, before.hidden, after.hidden)] {
                if was != is { e.put(r, field, if is { YES } else { NO }); }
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

    /// Said before a saved copy's own file is stored, as `content`: cut off
    /// after that, or another device's in its place, it may go. `at`: later
    /// than it is saved, which the freeing pass compares
    pub(crate) fn makes(&self, id: &Id, content: &str, at: i64) -> Result<(), String> {
        let me = self.read(|db| hex::encode(&db.device()[..8]))?;
        self.edit(&ENTRIES, |e| e.add(record(id), MADE, &format!("{content} {at} {me}")))
    }

    /// A saved copy is a file of its own from now on, `new`, with nothing of
    /// its edits left to draw; all or nothing. Whether it was written: not
    /// where its edits are others by now than `seen` (`edits_as_kept`)
    pub(crate) fn remade(&self, was: &Item, new: &Item, seen: &[String]) -> Result<bool, String> {
        let r = record(&was.id);
        let wrote = self.edit(&ENTRIES, |e| {
            if state_in(e, r) == State::Gone { return Err(GONE_FOR_GOOD.to_string()); }
            if e.kept(r, EDITS) != seen || original_now(e, r).as_ref() != Some(&was.content) { return Ok(false); }
            e.put(r, REMADE, file(new));
            e.add(r, FILES, &hex::encode(file(new)));
            e.put(r, EDITS, "");
            write_facts(e, r, &was.other, &new.other)?;
            write_dates(e, r, was, new)?;
            Ok(true)
        })??;
        // over another picture than this one is by now
        let over = if wrote { self.read(|db| asides(db, r))? } else { Vec::new() };
        if !over.is_empty() { self.edit(&ASIDE, |e| for (a, _) in over { e.remove(a, IN, KEPT); })?; }
        Ok(wrote)
    }

    /// The copies that became a file and show an edit of another, made by a
    /// device that did not know of it: to be drawn too
    pub(crate) fn redrawn(&self) -> Result<Vec<Id>, String> {
        self.read(|db| db.column(&ENTRIES, REMADE, |_| Some(())).into_iter().filter(|(r, ())| {
            let of = |f: Option<Vec<u8>>| f.and_then(|f| original_in(r, &f));
            of(file_in(db, *r)) != of(db.bytes(&ENTRIES, *r, REMADE))
        }).filter_map(|(r, ())| one(db, &db_id(db, r)?).map(|i| i.id)).collect())
    }

    /// That edit taken off, for the file it is of, `content`, is nowhere any
    /// more: the picture there is stays, or another edit that was there beside
    /// it. Whether it was so
    pub(crate) fn undrawn(&self, id: &Id, content: &str) -> Result<bool, String> {
        let r = record(id);
        self.edit(&ENTRIES, |e| {
            let Some(became) = e.bytes(r, REMADE).and_then(|b| original_in(&r, &b)) else { return false };
            if became == content || original_now(e, r).as_deref() != Some(content) { return false; }
            let on = |t: &str| drawn_on(t.as_bytes()).0.map_or_else(|| original_in(&r, &e.bytes(r, FILE).unwrap_or_default()), |c| Some(c.into()));
            let other = e.kept(r, EDITS).into_iter().rev().find(|t| on(t).is_some_and(|c| c != content));
            e.put(r, EDITS, other.unwrap_or_default());
            true
        })
    }

    /// Whether this entry is surely deleted for good
    pub(crate) fn is_gone(&self, id: &Id) -> Result<bool, String> {
        let r = record(id);
        self.read(|db| !db.kept(&ENTRIES, r, GONE).is_empty() && db.members(&ENTRIES, r, IN).is_empty())
    }

    /// Those of them that are in Trash as they were judged, since the same
    /// time, as hidden and with the same edits, deleted for good: which went
    pub(crate) fn delete(&self, due: &[Leaves], now: i64) -> Result<Vec<Id>, String> {
        let me = self.read(|db| hex::encode(&db.device()[..8]))?;
        self.edit(&ENTRIES, |e| {
            let mut gone = Vec::new();
            for Leaves { id, since, hidden, edits } in due {
                let r = record(id);
                if state_in(e, r) != State::Trash { continue; }
                let at = e.bytes(r, TRASHED).and_then(|b| to_number(&b)).unwrap_or(0);
                // a collage kept its picture as it was then
                let edited = e.bytes(r, EDITS).map(|x| edit_number(&x));
                if at != *since || e.bytes(r, HIDDEN).is_some_and(|b| !given(&b).is_empty()) != *hidden || edited != *edits { continue; }
                goes(e, r, now, &me);
                gone.push(*id);
            }
            gone
        })
    }

    /// These deleted for good, in Trash or not: a picture another took the
    /// place of
    pub(crate) fn replaced(&self, ids: &[Id], now: i64) -> Result<(), String> {
        let me = self.read(|db| hex::encode(&db.device()[..8]))?;
        self.edit(&ENTRIES, |e| for id in ids { goes(e, record(id), now, &me); })
    }

    pub(crate) fn set_trash_days(&self, days: u32) -> Result<(), String> { self.edit(&SETTINGS, |e| e.put(SETTING, TRASH_DAYS, days.to_string())) }
}

/// One in Trash, as it was when it was judged to go for good
#[derive(Clone, Copy, Debug)]
pub(crate) struct Leaves {
    pub id: Id,
    pub since: i64,
    pub hidden: bool,
    /// the number of its edits
    pub edits: Option<i64>,
}
impl Leaves { pub(crate) fn of(i: &Item) -> Option<Leaves> { Some(Leaves { id: i.id, since: i.trashed?, hidden: i.hidden, edits: i.edits.as_ref().map(|_| i.changed) }) } }

/// A photo's edits as the editor and the export take them.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Edits {
    /// What is saved and shown
    pub edits: Option<Recipe>,
    /// What another device saved at the same time, or was put aside for it
    pub apart: Vec<Recipe>,
}

const NO_READ: &str = "this photo's edits do not read: a later version of the app saved them";

impl Edits {
    /// Those of them that are not among `seen`.
    pub fn unseen(&self, seen: &[Recipe]) -> Vec<Recipe> {
        let mut out: Vec<Recipe> = Vec::new();
        for r in self.edits.iter().chain(&self.apart) { if !seen.contains(r) && !out.contains(r) { out.push(r.clone()); } }
        out
    }

    fn of(texts: Vec<String>, aside: Vec<Recipe>) -> Result<Edits, String> {
        let mut all = Vec::new();
        // an edit of another file than the one shown can't be chosen over this
        let on = texts.last().and_then(|t| drawn_on(t.as_bytes()).0.map(String::from));
        for t in texts.iter().filter(|t| drawn_on(t.as_bytes()).0 == on.as_deref()) { all.push(serde_json::from_slice::<Recipe>(drawn_on(t.as_bytes()).1).map_err(|_| NO_READ)?); }
        // the last is the one every device shows
        let edits = all.pop();
        let mut apart: Vec<Recipe> = Vec::new();
        for r in all.into_iter().chain(aside) { if Some(&r) != edits.as_ref() && !apart.contains(&r) { apart.push(r); } }
        Ok(Edits { edits, apart })
    }
}

fn aside_id(photo: RecordId, text: &str) -> RecordId { commonty_records::hash(&[&photo[..], text.as_bytes()].concat())[..16].try_into().expect("half of a hash") }

impl Facts {
    pub(crate) fn edits(&self, id: &Id) -> Result<Edits, String> { self.edits_as_kept(id).map(|e| e.0) }

    /// The same, and as the record has them, to see whether another came since:
    /// of one moment, or one saved between the two would be written over
    pub(crate) fn edits_as_kept(&self, id: &Id) -> Result<(Edits, Vec<String>), String> {
        let r = record(id);
        self.read(|db| {
            file_in(db, r).ok_or(NO_READ)?;
            let kept = db.kept(&ENTRIES, r, EDITS);
            Ok((Edits::of(kept.clone(), asides(db, r).into_iter().map(|a| a.1).collect())?, kept))
        })?
    }

    /// `to` in the place of `seen`, the edits its maker was shown; any other
    /// that is there by then and nobody here has seen stays, put aside.
    /// `instead`: those of `seen` that stay so too, for it was chosen over them.
    /// `over`: nothing is saved unless the edit that is there is this one (or
    /// `to` itself) and all of them were seen: what is there is the answer
    pub(crate) fn save_edit(&self, id: &Id, to: Option<&Recipe>, over: Option<Option<&Recipe>>, seen: &[Recipe], instead: &[Recipe]) -> Result<Option<Edits>, String> {
        let r = record(id);
        let text = to.map(text_of).transpose()?.unwrap_or_default();
        let (has, kept) = self.edits_as_kept(id)?;
        // of the file it is now: one of the first file says nothing of it
        let on = self.read(|db| {
            let now = file_in(db, r).and_then(|f| original_in(&r, &f));
            let first = db.bytes(&ENTRIES, r, FILE).and_then(|f| original_in(&r, &f));
            now.filter(|n| Some(n) != first.as_ref())
        })?;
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
            if e.kept(r, EDITS) != kept { return Ok(false); }
            let now = Edits::of(e.kept(r, EDITS), Vec::new())?;
            if now.edits.as_ref() != to || !now.apart.is_empty() {
                e.put(r, EDITS, match &on { Some(on) if !text.is_empty() => format!("{on} {text}"), _ => text });
                // a person's (`Item::touch`): edits taken off again, it still is one they changed
                let has = |f: &'static str| e.bytes(r, Latest::new(f)).is_some_and(|b| !given(&b).is_empty());
                if has(IMPORT) && !has(TOUCHED) { e.put(r, Latest::new(TOUCHED), "true"); }
            }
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
            if before.about != after.about { e.put(a, ABOUT, if after.about.is_empty() { NO } else { &after.about }); }
            if before.cover != after.cover { e.put(a, COVER, after.cover.as_deref().unwrap_or(NO)); }
            if before.by_hand != after.by_hand { e.put(a, BY_HAND, if after.by_hand { YES } else { NO }); }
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

fn db_id(db: &Db, r: RecordId) -> Option<Id> { item(&r, &db.bytes(&ENTRIES, r, FILE)?).map(|i| i.0.id) }

/// The entries deleted for good
pub(crate) fn gone(db: &Db) -> Vec<Id> {
    let there: BTreeSet<RecordId> = db.column_of(&ENTRIES, IN, |_| Some(())).into_iter().map(|(r, ())| r).collect();
    db.column(&ENTRIES, GONE, |_| Some(())).into_iter().filter(|(r, ())| !there.contains(r)).filter_map(|(r, ())| db_id(db, r)).collect()
}

/// What a freeing pass must know of one original: read from the records as
/// they are, never from the library in memory
#[derive(Default, Debug)]
pub(crate) struct Original {
    /// an entry that is not surely deleted for good needs it
    pub needed: bool,
    /// the deletions of its entries: when, and by which device
    pub gone: BTreeSet<(i64, String)>,
    /// when a saved copy was to be made this file, which it may not be
    pub made: BTreeSet<(i64, String)>,
    /// its entries
    pub of: Vec<Id>,
    /// one of them is there, and what its file is: the fingerprint, the bytes
    pub there: Option<(Id, u64)>,
}

fn unread_members(db: &Db) -> bool {
    let fields = [ALBUM, PHOTO].map(|f| db.column(&MEMBERS, f, |b| RecordId::try_from(b).ok()).into_iter().map(|(r, _)| r).collect::<BTreeSet<_>>());
    db.column_of(&MEMBERS, IN, |m| Holds::of(m).kept.then_some(())).iter().any(|(r, ())| fields.iter().any(|f| !f.contains(r)))
}

/// Every original an entry names. Anything that does not read, or is not known
/// for what it is, is an error, for it may be what needs one
pub(crate) fn originals(db: &Db) -> Result<BTreeMap<String, Original>, String> {
    let unsure = || "a photo's record does not read, so no original goes".to_string();
    drop(db.store().map_err(|e| e.to_string())?);
    let mut items: BTreeMap<RecordId, Item> = BTreeMap::new();
    for (r, i) in db.column_by(&ENTRIES, FILE, |r, b| Some(item(r, b))) { items.insert(r, i.ok_or_else(unsure)?.0); }
    // what a saved copy became, and the file its edit is of where that is
    // another, still to be drawn
    let mut both: Vec<(RecordId, Item)> = Vec::new();
    for (r, i) in db.column_by(&ENTRIES, REMADE, |r, b| Some(item(r, b))) {
        let i = i.ok_or_else(unsure)?.0;
        let now = file_in(db, r).and_then(|f| item(&r, &f)).ok_or_else(unsure)?.0;
        if now.content != i.content { both.push((r, now)); }
        items.insert(r, i);
    }
    // an edit whose file this device has not heard of: that file is needed
    if db.column(&ENTRIES, EDITS, |b| drawn_on(b).0.map(drop)).into_iter().any(|(r, ())| file_in(db, r).is_none()) { return Err(unsure()); }
    if db.list(&ENTRIES, usize::MAX).iter().any(|r| !items.contains_key(r)) { return Err(unsure()); }
    if unread_members(db) { return Err("an album's record does not read, so no original goes".into()); }
    let holds: BTreeMap<RecordId, Holds> = db.column_of(&ENTRIES, IN, |m| Some(Holds::of(m))).into_iter().collect();
    // changes of this device not made again when it came back: the person is
    // still to say what they want
    let asked: BTreeSet<RecordId> = db.unsent().into_iter().filter(|u| u.table == ENTRIES.name()).map(|u| u.record).collect();
    let marked: BTreeSet<RecordId> = db.column(&ENTRIES, GONE, |_| Some(())).into_iter().map(|(r, ())| r).collect();
    let mut out: BTreeMap<String, Original> = BTreeMap::new();
    for (r, i) in items.into_iter().chain(both) {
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
    for (r, all) in db.column_of(&ENTRIES, MADE, |m| Some(m.map(|m| String::from_utf8_lossy(m).into_owned()).collect::<Vec<_>>())) {
        for m in all {
            let (content, at, by) = m.split_once(' ').and_then(|(c, x)| { let (at, by) = x.split_once(' ')?; Some((c, at.parse().ok()?, by)) }).ok_or_else(unsure)?;
            let o = out.entry(content.into()).or_default();
            o.made.insert((at, by.to_string()));
            o.needed |= asked.contains(&r);
            if let Some(id) = db_id(db, r).filter(|id| !o.of.contains(id)) { o.of.push(id); }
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
        assert_eq!(item(&r, &file(&i)).unwrap().0, i);
        // what a later version adds is passed over; a part of one is none
        let mut later = file(&i);
        later[0] = 2;
        later.extend([1, 2, 3]);
        assert_eq!(item(&r, &later).unwrap().0, i);
        for n in 0..file(&i).len() { assert!(item(&r, &file(&i)[..n]).is_none(), "{n}"); }
        i.content = "named otherwise".into();
        (i.camera, i.place, i.from) = (None, None, None);
        assert_eq!(item(&r, &file(&i)).unwrap().0, i);
    }
}
