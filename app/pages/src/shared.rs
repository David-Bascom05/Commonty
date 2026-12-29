//! Pages in a family's or organisation's space (docs/design/pages.md,
//! Permissions and keys). A space's pages are documents like the person's own,
//! in shared content instead of the account's storage: a space of its own under
//! the space's access record, by its id. Who may read or write there is the
//! access record's to say and shared content's to check, never this file's.
//!
//! An edit is on this device's disk before the window hears back, then an
//! object of its own among those that wait (`out/`), then in shared content.
//! No two devices write one name, so people who write at once keep every word
use crate::pages::{file_parts, parse_object, signed_now, unhex, Chain, Covered, Objects, Pages, ToCome, JOURNAL, PRIVATE, ROOT, STATE};
use crate::pages_boxes::{keep_file, own_devices, restored_in, set_aside, Boxes as Store, Disk, Fetched, APP};
use crate::{close, now_ms, writes, Docs, Open, PagesExt, READ_MOST};
use commonty_accounts::users::hex32;
use commonty_accounts_keys::content::Content;
use commonty_accounts_core::access::{allows, Access, Kind, Rung, Service, Where, Who as AWho};
use commonty_accounts_worker::{content::Namespace, orgs::record_id};
use commonty_app_core::org::{At, Org, Who};
use commonty_app_device::device::Device;
use commonty_app_device::saves::{folder, NotSaved, Outcome, Stamp};
use commonty_app_device::signin::Speak;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_app_org::org::OrgExt;
use commonty_storage::keys::{seal_to, DeviceKey, Key};
use commonty_storage::kept;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

// what was typed goes out together, this long after the first of it
const TOGETHER: Duration = Duration::from_secs(10);
// without a signal a space is looked at again after this long
const LOOK_AGAIN: Duration = Duration::from_secs(300);
const TRIES: usize = 4;

#[path = "shared_files.rs"]
mod shared_files;
pub(crate) use shared_files::{file, file_to, loose, states, takes, why, States};

const SHARED: &str = "shared";
// words that could not go out for this long are said in their page (at once where shared content
// has no room for them: nothing passes by itself)
const SAID_AFTER: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 60 });

type Read = BTreeMap<String, Result<Vec<u8>, String>>;

// whose pages they are
#[derive(Clone, Copy, PartialEq)]
enum Whose { Space, Mine, Theirs }

// what the access record says of one shared content
#[derive(Clone, PartialEq)]
struct Standing {
    whose: Whose,
    // whether this person may write there
    may: bool,
    // how many people its owner asked in
    people: usize,
    // the username of whoever shares it, where that is one person
    by: Option<String>,
    // whose they are, where that is one person's account; None: not read since the start
    owner: Option<String>,
}

// one shared content of pages, open while unlocked
struct Place {
    ns: Namespace,
    open: Open,
    has: Standing,
    // the objects there when last looked, once it was
    names: Option<BTreeSet<String>>,
    looked: Option<Instant>,
    // files that are to go with these pages (shared_files.rs)
    wanted: BTreeSet<String>,
    // a send is on its way
    planned: bool,
    // the person is no longer in the space: kept here, shown nowhere
    left: bool,
    stuck: Option<Stuck>,
}

// what was typed did not go out: since when, whether for want of room, and whether the window was told
struct Stuck { since: Instant, at_ms: u64, full: bool, told: bool }
impl Stuck {
    fn shows(&self) -> bool { self.full || self.since.elapsed() >= SAID_AFTER }
}

// a shared content as a turn sees it (`Content`; a map in the tests)
pub(crate) trait Shelf {
    fn names(&self) -> BTreeSet<String>;
    fn read(&self, name: &str) -> Result<Vec<u8>, String>;
    // whether whoever wrote it might
    fn written_by_one_who_may(&self, name: &str) -> bool;
    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete(&mut self, name: &str) -> Result<(), String>;
    fn settle(&mut self) -> Result<(), String>;
}
impl Shelf for Content<'_> {
    fn names(&self) -> BTreeSet<String> { self.entries().into_iter().map(|e| e.name).collect() }
    fn read(&self, name: &str) -> Result<Vec<u8>, String> { self.get(name) }
    fn written_by_one_who_may(&self, name: &str) -> bool { matches!(self.author(name), Ok(Some(_))) }
    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.put(name, bytes, now_ms() / 1000) }
    fn delete(&mut self, name: &str) -> Result<(), String> { self.remove(name) }
    fn settle(&mut self) -> Result<(), String> { self.commit().map(|_| ()) }
}

/// The writing of one turn, all of it or nothing: `out`, what waits here, goes in, and this
/// device's own objects that `covered` names go out of it. Those only once their snapshot, which
/// an earlier turn wrote, was read back from the boxes and has every word of theirs
pub(crate) fn write_turn(c: &mut dyn Shelf, me: &[u8; 32], out: &BTreeSet<String>, mine: &dyn Fn(&str) -> Result<Vec<u8>, String>, covered: &[Covered]) -> Result<(), String> {
    let there = c.names();
    let mut any = false;
    for path in out {
        let mine = mine(path)?;
        // there already: a turn that went through and was not heard of. A name of this
        // device's with something else under it is written over
        if there.contains(path) && c.read(path).is_ok_and(|b| b == mine) { continue; }
        c.write(path, &mine)?;
        any = true;
    }
    for x in covered {
        if !x.proof.iter().all(|p| there.contains(p) && !out.contains(p) && c.written_by_one_who_may(p)) { continue; }
        let Ok(read) = x.proof.iter().map(|p| c.read(p)).collect::<Result<Vec<_>, _>>() else { continue };
        if !x.proves(me, &read) { eprintln!("pages: a snapshot in a shared page is not what was written: nothing goes"); continue; }
        for name in x.gone.iter().filter(|n| there.contains(*n) && !out.contains(*n)) {
            c.delete(name)?;
            any = true;
        }
    }
    if any { c.settle()?; }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Places {
    all: BTreeMap<String, Place>,
    // shared contents of files that are no pages, never asked again
    other: BTreeSet<String>,
    loaded: bool,
    searched: Option<Instant>,
    // what the window tells once: something kept here did not open
    said: Option<String>,
    // the pages that are read now because somebody is to have them; whether no box answers
    fetched: BTreeMap<String, bool>,
    // held while the pictures of a page are read
    looking: Arc<std::sync::Mutex<()>>,
    // held while what is kept here is read: two at once, and one would find gone what the
    // other set aside, and say nothing of it
    loading: Arc<std::sync::Mutex<()>>,
    #[cfg(all(test, unix))]
    out_of_reach: bool,
}
impl OfSitting for Places {
    const APP: &'static str = "pages";
}
impl Drop for Place {
    // locked: kept whole on this device, as the person's own are
    fn drop(&mut self) {
        let empty = Open { pages: Pages::new(self.open.device), dir: PathBuf::new(), seal: self.open.seal, device: self.open.device };
        close(std::mem::replace(&mut self.open, empty));
    }
}

impl Place {
    // the section of the window's list its pages stand in: one's own page is shared once
    // somebody else has it
    fn section(&self) -> &str {
        match self.has.whose {
            Whose::Space => &self.ns.record,
            Whose::Mine if self.has.people == 0 => PRIVATE,
            _ => SHARED,
        }
    }
}

impl Places {
    // where a new page of a space goes: two people may each have made the space's first
    fn of_record(&self, record: &str) -> Option<&String> {
        self.all.iter().find(|(_, p)| p.ns.record == record).map(|(t, _)| t)
    }
    // where a page stands. Two devices that shared it in the same moment made two copies: every
    // device takes the same one, the one that has people first, then by its id
    fn holding(&self, page: &str) -> Option<&String> {
        self.all.iter().filter(|(_, p)| p.open.pages.holds(page)).min_by_key(|(t, p)| (p.left, p.has.people == 0, !p.has.may, *t)).map(|(t, _)| t)
    }
    // the copies of one's own page
    fn copies(&self, page: &str) -> Vec<Namespace> {
        self.all.values().filter(|x| x.has.whose == Whose::Mine && x.open.pages.holds(page)).map(|x| x.ns.clone()).collect()
    }
}

// shared content as Pages asks for storage: what was read of it, and what waits here to be written
struct Space<'a> {
    dir: &'a Path,
    key: &'a dyn DeviceKey,
    // the objects there, and those that wait here
    names: &'a BTreeSet<String>,
    got: Option<Read>,
}

fn out_dir(dir: &Path) -> PathBuf { dir.join("out") }
fn out_name(path: &str) -> String { path.replace('/', "_") }

// the files of a folder; one that is not there has none, and one that cannot be read is an error
fn files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let list = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        list => list,
    };
    list.and_then(|l| l.map(|f| f.map(|f| f.path())).collect()).map_err(|e| format!("what Pages kept on this device cannot be read now: {e}"))
}

// what waits to be written: the objects' names
fn waiting(dir: &Path) -> Result<BTreeSet<String>, String> {
    Ok(files(&out_dir(dir))?.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().replace('_', "/")).filter(|p| parse_object(p).is_some()).collect())
}

fn read_out(dir: &Path, key: &dyn DeviceKey, path: &str) -> Result<Vec<u8>, String> {
    let sealed = kept::read(&out_dir(dir).join(out_name(path))).map_err(|e| e.to_string())?.ok_or("not here")?;
    key.unseal(&sealed).map_err(|e| e.to_string())
}

impl Objects for Space<'_> {
    fn list(&self, prefix: &str) -> Vec<String> {
        match &self.got {
            Some(got) => got.keys().filter(|p| p.starts_with(prefix)).cloned().collect(),
            None => self.names.iter().filter(|p| p.starts_with(prefix)).cloned().collect(),
        }
    }
    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        match self.got.as_ref().and_then(|g| g.get(path)) {
            Some(r) => r.clone(),
            None => read_out(self.dir, self.key, path),
        }
    }
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        signed_now(bytes)?;
        keep_file(&out_dir(self.dir), &self.key.seal_public(), &out_name(path), bytes, None)
    }
    // shared content takes an object whole: one that is made is never typed on further, as a
    // turn may be sending it
    fn grow(&mut self, path: &str, bytes: Vec<u8>, on: Option<Stamp>) -> Result<(Stamp, Outcome), NotSaved> {
        if on.is_some() { return Err(NotSaved::Sent); }
        self.put(path, &bytes).map_err(NotSaved::Refused)?;
        let (tell, told) = std::sync::mpsc::channel();
        let _ = tell.send(Ok(()));
        Ok(("0".parse().map_err(|_| NotSaved::Refused("no stamp".into()))?, told))
    }
    fn waiting(&mut self, _: Vec<String>) -> HashSet<String> { HashSet::new() }
    fn crowd(&self) -> Option<usize> { Some(self.names.len()) }
    fn sign(&self, message: &[u8]) -> [u8; 64] { self.key.sign(message) }
    fn device(&self) -> [u8; 32] { self.key.public() }
    // the devices of what was read: each object's author was checked against the
    // access record by shared content before it was handed over (`fetch`)
    fn chain(&self) -> Chain {
        let mut devices: BTreeSet<[u8; 32]> = self.got.iter().flat_map(|g| g.keys()).filter_map(|p| parse_object(p)).collect();
        devices.insert(self.key.public());
        Chain { start: 0, links: vec![devices.into_iter().collect()] }
    }
    // (the others' are among them: whose is whose is told with `owned_by`)
    fn own(&self) -> Vec<[u8; 32]> { vec![] }
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { keep_file(self.dir, &self.key.seal_public(), name, bytes, None) }
    fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let sealed = kept::read(&self.dir.join(name)).map_err(|e| e.to_string())?;
        sealed.map(|s| self.key.unseal(&s)).transpose().map_err(|e| e.to_string())
    }
}

fn root(d: &Device) -> PathBuf { d.dir.join("pages").join("shared") }
fn own_of(d: &Device) -> Result<Vec<Key>, String> { d.with_client(|c| Ok(own_devices(c))) }
fn key_of(d: &Device) -> Result<Arc<dyn DeviceKey>, String> { d.with_client(|c| Ok(c.device_key())) }

const PLACE: &str = "place";
const OTHER: &str = "other";

fn read_sealed(path: &Path, key: &dyn DeviceKey) -> Result<Option<Value>, String> {
    let say = |e: &dyn std::fmt::Display| format!("what Pages kept on this device cannot be read now: {e}");
    let Some(sealed) = kept::read(path).map_err(|e| say(&e))? else { return Ok(None) };
    serde_json::from_slice(&key.unseal(&sealed).map_err(|e| say(&e))?).map(Some).map_err(|e| say(&e))
}

// `read_sealed` of `name` in `dir`. One that does not open with this device's key (sealed to
// the one before a forgotten PIN, or damaged) is set aside, and there is none; whether it was
fn read_or_aside(dir: &Path, name: &str, key: &dyn DeviceKey) -> Result<(Option<Value>, bool), String> {
    let Some(sealed) = kept::read(&dir.join(name)).map_err(|e| format!("what Pages kept on this device cannot be read now: {e}"))? else { return Ok((None, false)) };
    let opened = key.unseal(&sealed).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()));
    match opened {
        Ok(v) => Ok((Some(v), false)),
        Err(e) => {
            // a key that opens nothing now (locked meanwhile) says nothing of the file
            seal_to(&key.seal_public(), b"").and_then(|s| key.unseal(&s)).map_err(|e| format!("what Pages kept on this device cannot be read now: {e}"))?;
            eprintln!("pages: {name} of a shared page does not open, and is set aside: {e}");
            set_aside(dir, name).map(|()| (None, true))
        }
    }
}

// A shared page whose `place` was set aside: its words are set aside too where they do not
// open, and wait in their folder for the page where they do. What the person is told
fn told_of(dir: &Path, key: &dyn DeviceKey) -> String {
    let there = || [JOURNAL, STATE].map(|n| dir.join(n).exists());
    let (had, read) = (there(), restored_in(dir, key));
    if let Err(e) = &read { eprintln!("pages: {e}"); }
    let lost = read.is_err() || had != there();
    format!("Pages could not read what it kept on this device of a shared page. It is set aside, not deleted, and the page comes again from storage.{}",
        if lost { " Words you typed there that were not sent yet stay in the set-aside file." } else { "" })
}

// Objects that wait here under a key this device no longer has go nowhere, and hold up what does
fn old_out(dir: &Path, me: &[u8; 32]) -> Result<(), String> {
    for path in waiting(dir)?.iter().filter(|p| parse_object(p).is_some_and(|of| of != *me)) { set_aside(&out_dir(dir), &out_name(path))?; }
    Ok(())
}

fn open_place(d: &Device, ns: Namespace, has: Standing, key: &dyn DeviceKey) -> Result<Place, String> {
    let dir = root(d).join(&ns.thing);
    let (device, seal): ([u8; 32], Key) = (key.public(), key.seal_public());
    let new = !dir.exists();
    let mut pages = if new { Pages::new(device) } else { restored_in(&dir, key)? };
    pages.owned_by(own_of(d)?);
    match people_of(d) { Ok(all) => pages.whose_are(all, has.owner.clone()), Err(e) => eprintln!("pages: whose devices there are: {e}") }
    old_out(&dir, &device)?;
    keep_place(&dir, &seal, &ns, &has)?;
    let wanted = shared_files::wanted(&dir, key)?;
    Ok(Place { ns, open: Open { pages, dir, seal, device }, has, names: None, looked: None, wanted, planned: false, left: false, stuck: None })
}

fn keep_place(dir: &Path, seal: &Key, ns: &Namespace, has: &Standing) -> Result<(), String> {
    let v = json!({ "record": ns.record, "thing": ns.thing, "may": has.may, "people": has.people, "by": has.by, "mine": has.whose == Whose::Mine });
    keep_file(dir, seal, PLACE, v.to_string().as_bytes(), None)
}

// what this device kept of the spaces' pages, once a sitting
fn load(d: &Device, s: &Sitting) -> Result<(), String> {
    let loaded = || s.memory(|p: &mut Places| p.loaded).ok_or("locked");
    if loaded()? { return Ok(()); }
    let line = s.memory(|p: &mut Places| p.loading.clone()).ok_or("locked")?;
    let _one = line.lock().unwrap_or_else(|e| e.into_inner());
    if loaded()? { return Ok(()); }
    let mut found = Vec::new();
    let mut other = BTreeSet::new();
    let mut said = None;
    let list = files(&root(d))?;
    if !list.is_empty() {
        let key = key_of(d)?;
        // (only spares opening them once more)
        match read_sealed(&root(d).join(OTHER), key.as_ref()) {
            Ok(v) => other = v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
            Err(e) => eprintln!("pages: {e}"),
        }
        for f in list.iter().filter(|f| f.is_dir()) {
            let v = match read_or_aside(f, PLACE, key.as_ref())? {
                (Some(v), _) => v,
                (None, aside) => { if aside { said = Some(told_of(f, key.as_ref())); } continue }
            };
            let (Some(record), Some(thing)) = (v["record"].as_str(), v["thing"].as_str()) else { continue };
            let ns = Namespace { record: record.into(), service: "files".into(), thing: thing.into() };
            let by = v["by"].as_str().map(str::to_string);
            let whose = if v["mine"] == true { Whose::Mine } else if by.is_some() { Whose::Theirs } else { Whose::Space };
            let has = Standing { whose, may: v["may"] == true, people: v["people"].as_u64().unwrap_or(0) as usize, by, owner: None };
            match open_place(d, ns, has, key.as_ref()) {
                Ok(p) => found.push(p),
                Err(e) => eprintln!("pages: a space's pages kept here do not open: {e}"),
            }
        }
    }
    s.memory(|p: &mut Places| {
        p.loaded = true;
        p.other = other;
        p.said = said;
        for x in found { p.all.insert(x.ns.thing.clone(), x); }
    }).ok_or_else(|| "locked".into())
}

// the access record as it is now, whose it is, and this account
fn access_of(d: &Device, record: &str, key: &dyn DeviceKey) -> Result<(Access, Key, Key), String> {
    let account = d.account_key()?;
    let chain = d.users()?.access_read(&hex32(record)?, &account, &Speak(key))?;
    Ok((chain.access, chain.create.whose, account))
}

// those asked in to one shared content by name, and with what
fn asked_in(a: &Access, whose: &Key, at: &Where) -> BTreeMap<Key, Rung> {
    a.grants.iter().filter(|g| g.at == *at).filter_map(|g| match g.who { AWho::Person(p) if p != *whose => Some((p, g.rung)), _ => None }).collect()
}

// what this person has there now
fn standing(d: &Device, ns: &Namespace, key: &dyn DeviceKey) -> Result<Standing, String> {
    let (a, whose, account) = access_of(d, &ns.record, key)?;
    let at = Where::Thing(Service::Files, hex32(&ns.thing)?);
    let may = allows(&a, &account, &at, Rung::Write);
    if a.kind != Kind::Personal { return Ok(Standing { whose: Whose::Space, may, people: 0, by: None, owner: Some(String::new()) }); }
    let owner = Some(hex::encode(whose));
    let (whose, by) = if whose == account { (Whose::Mine, None) } else { (Whose::Theirs, Some(called(&d.fresh_state()?, &whose))) };
    let people = if by.is_none() { asked_in(&a, &account, &at).len() } else { 0 };
    Ok(Standing { whose, may, people, by, owner })
}

fn called(st: &commonty_accounts_worker::service::State, k: &Key) -> String { st.username(k).unwrap_or_else(|| hex::encode(&k[..4])) }

/// An action on a page of a space, or one that makes a page there; None: the person's own
pub(crate) fn action(d: &Device, s: &Sitting, a: &Value) -> Option<Result<Value, String>> {
    if let Err(e) = load(d, s) { return Some(Err(e)); }
    match a["do"].as_str() {
        Some("people") => return Some(people(d, s, a)),
        Some("writers") => return Some(writers(d, a)),
        Some("share") => return Some(match not_whole(d, s, a) { Ok(Some(wait)) => Ok(wait), Ok(None) => share(d, s, a), Err(e) => Err(e) }),
        Some("unshare") => return Some(share(d, s, a)),
        // whether `share` would wait: asked until it would not
        Some("share_ready") => return Some(not_whole(d, s, a).map(|w| w.unwrap_or_else(|| json!({ "waits": null })))),
        // files: attach.rs, which asks here where they are
        Some("file_put" | "file_show" | "files" | "emoji_use" | "web_preview" | "web_picture") => return None,
        // a star is the person's own, on whosever page
        Some("star") => return None,
        // several pages stand there, each in a shared content of its own
        Some("deleted") if a["section"] == SHARED => return Some(Ok(json!({ "pages": [] })).map(|mut out| { add(s, a, &mut out); out })),
        _ => {}
    }
    let section = a["section"].as_str().filter(|x| *x != PRIVATE);
    let page = a["page"].as_str().or(a["parent"].as_str());
    if let (Some(x), Some(to)) = (a["page"].as_str(), a["parent"].as_str()) {
        if s.memory(|p: &mut Places| p.holding(x) != p.holding(to))? { return Some(Err("A page cannot be moved into a page that other people see yet".into())); }
    }
    let at = s.memory(|p: &mut Places| page.and_then(|x| p.holding(x)).or(section.and_then(|r| p.of_record(r))).cloned())?;
    let at = match (at, section) {
        (Some(t), _) => t,
        // the first page of a space
        (None, Some(record)) if page.is_none() && writes(a) && hex32(record).is_ok() => match begin(d, s, record) {
            Ok(t) => t,
            Err(e) => return Some(Err(e)),
        },
        (None, Some(_)) if a["do"] == "deleted" => return Some(Ok(json!({ "pages": [] }))),
        _ => return None,
    };
    Some(run(d, s, &at, a).and_then(|mut out| {
        if a["do"] == "import_plan" { out["fits"] = json!(fits(d, s, &at)?); }
        Ok(out)
    }))
}

// How many pages and files a space still takes, those that wait here taken off, and a tenth
// left for what people write meanwhile
fn fits(d: &Device, s: &Sitting, at: &str) -> Result<usize, String> {
    let (ns, dir) = s.memory(|p: &mut Places| p.all.get(at).map(|x| (x.ns.clone(), x.open.dir.clone()))).flatten().ok_or("locked")?;
    let room = d.with_shared(ns, false, |c| c.room())?;
    Ok((room - room / 10).saturating_sub(waiting(&dir)?.len()))
}

fn begin(d: &Device, s: &Sitting, record: &str) -> Result<String, String> {
    let key = key_of(d)?;
    // the thing is not there yet: whoever may write in the space's files may make it
    let account = d.account_key()?;
    let chain = d.users()?.access_read(&hex32(record)?, &account, &Speak(key.as_ref()))?;
    if !allows(&chain.access, &account, &Where::Service(Service::Files), Rung::Write) { return Err("You can read in this space, not write".into()); }
    let ns = d.create_shared_namespace(record, "files")?;
    let mut place = open_place(d, ns, Standing { whose: Whose::Space, may: true, people: 0, by: None, owner: None }, key.as_ref())?;
    place.names = Some(BTreeSet::new()); // new: nothing is there
    s.memory(|p: &mut Places| { let t = place.ns.thing.clone(); p.all.insert(t.clone(), place); t }).ok_or_else(|| "locked".into())
}

fn run(d: &Device, s: &Sitting, at: &str, a: &Value) -> Result<Value, String> {
    let mut a = a.clone();
    if a["section"].is_string() { a["section"] = json!(PRIVATE); }
    let changes = writes(&a);
    let (out, plan) = s.memory(|p: &mut Places| {
        let place = p.all.get_mut(at).ok_or("no such page")?;
        if changes && !place.has.may { return Err("You can read this page, not change it".to_string()); }
        let o = &mut place.open;
        let each = a["each"] == true;
        if changes && o.pages.behind() {
            let why = o.pages.why_behind();
            return if each { Ok((json!({ "wait": why }), false)) } else { Err(why) };
        }
        o.pages.others = place.has.whose != Whose::Mine;
        let mut out = o.pages.handle(&a)?;
        if changes {
            let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
            match o.pages.keep_here(&mut disk) {
                Err(e) if each => out["unwritten"] = json!(e),
                kept => kept.map_err(|e| format!("could not keep the change on this device: {e}"))?,
            }
            let mut files = BTreeSet::new();
            shared_files::named(&a, &mut files);
            place.want(files)?;
        }
        if out["section"] == PRIVATE { out["section"] = json!(place.section()); }
        let plan = changes && !place.planned;
        place.planned |= changes;
        Ok((out, plan))
    }).ok_or("locked")??;
    if plan {
        let at = at.to_string();
        d.behind("pages", move |s| {
            std::thread::sleep(TOGETHER);
            if s.memory(|p: &mut Places| p.all.get_mut(&at).map(|x| x.planned = false)).is_none() { return; }
            if let Err(e) = sync_one(s.device(), s, &at).and_then(|_| shared_files::send(s.device(), s, &at)) { eprintln!("pages: kept here, sent with the next sync: {e}"); }
        });
    }
    Ok(out)
}

/// The spaces' pages among the person's own, in what the window is told of all of them
pub(crate) fn add(s: &Sitting, a: &Value, out: &mut Value) {
    let what = a["do"].as_str().unwrap_or_default();
    if !matches!(what, "open" | "search" | "deleted") { return; }
    // a page that went into shared content is there, and no more among the person's own
    let mine = |v: &Value| s.memory(|p: &mut Places| v["id"].as_str().is_some_and(|x| p.holding(x).is_some())).unwrap_or(false);
    let list = match what { "open" => "tree", "search" => "hits", _ => "pages" };
    if let Some(l) = out[list].as_array_mut() { l.retain(|n| !mine(n)); }
    if what == "open" {
        // the person's own first, where both could not be read
        if let Some(said) = s.memory(|p: &mut Places| p.said.take()).flatten() { out["said"] = json!(out["said"].as_str().map_or(said.clone(), |own| format!("{own} {said}"))); }
    }
    if what == "open" && out["deleted"][PRIVATE].as_u64().unwrap_or(0) > 0 {
        let gone = s.memory(|o: &mut Docs| o.0.as_mut().and_then(|o| o.pages.handle(&json!({ "do": "deleted", "section": PRIVATE })).ok())).flatten();
        if let Some(l) = gone.as_ref().and_then(|g| g["pages"].as_array()) { out["deleted"][PRIVATE] = json!(l.iter().filter(|n| !mine(n)).count()); }
    }
    let mut all: Vec<(String, Value)> = vec![];
    s.memory(|p: &mut Places| for (thing, place) in p.all.iter_mut().filter(|(_, p)| !p.left) {
        let at = place.section().to_string();
        if what == "deleted" && a["section"].as_str().unwrap_or(PRIVATE) != at { continue; }
        let mut ask = a.clone();
        if a["section"].is_string() { ask["section"] = json!(PRIVATE); }
        let Ok(mut r) = place.open.pages.handle(&ask) else { continue };
        let mut more = r[list].take();
        // the pages with words that are only on this device
        let here = if place.stuck.as_ref().is_some_and(Stuck::shows) { place.open.pages.with_unsent(&waiting(&place.open.dir).unwrap_or_default()) } else { BTreeSet::new() };
        for n in more.as_array_mut().into_iter().flatten() {
            n["section"] = json!(at);
            if !place.has.may { n["reads"] = json!(true); }
            if let Some(by) = &place.has.by { n["by"] = json!(by); }
            if place.has.people > 0 { n["with"] = json!(place.has.people); }
            if let Some(k) = place.stuck.as_ref().filter(|k| k.shows() && n["id"].as_str().is_some_and(|id| here.contains(id))) { n["here"] = json!({ "since": k.at_ms, "full": k.full }); }
        }
        if let Value::Array(more) = more { all.extend(more.into_iter().map(|n| (thing.clone(), n))); }
        if what == "open" {
            if let (Some(to), Some(more)) = (out["problems"].as_array_mut(), r["problems"].as_array()) { to.extend(more.iter().cloned()); }
            let had = out["deleted"][&at].as_u64().unwrap_or(0);
            out["deleted"][&at] = json!(had + r["deleted"][PRIVATE].as_u64().unwrap_or(0));
        }
    });
    // a page with two copies is listed once
    s.memory(|p: &mut Places| all.retain(|(at, n)| n["id"].as_str().is_none_or(|x| p.holding(x).is_none_or(|t| t == at))));
    if let Some(to) = out[list].as_array_mut() { to.extend(all.into_iter().map(|(_, n)| n)); }
}

// `turns`, and what became of the words that wait here: the window says in their page that they
// are only on this device while they cannot go out
fn sync_one(d: &Device, s: &Sitting, at: &str) -> Result<bool, String> {
    crate::tell::begin(d, now_ms());
    let done = turns(d, s, at);
    if done == Ok(true) { named(d, s, at); }
    let news = s.memory(|p: &mut Places| {
        let Some(x) = p.all.get_mut(at) else { return false };
        match &done {
            Ok(_) => x.stuck.take().is_some_and(|k| k.told),
            Err(e) => {
                if !(x.open.pages.unsent() || waiting(&x.open.dir).is_ok_and(|w| !w.is_empty())) { return false; }
                let k = x.stuck.get_or_insert_with(|| Stuck { since: Instant::now(), at_ms: now_ms(), full: false, told: false });
                let was = k.full;
                k.full = e.contains("shared manifest is full") || e.contains("too many files");
                let new = k.shows() && (!k.told || was != k.full);
                k.told |= new;
                new
            }
        }
    });
    if news == Some(true) { tell(d); }
    done
}

// One space's pages: what waits here goes out, and what others wrote comes in.
// Whether anything came in. Shared content takes all of a turn or none of it;
// somebody else's turn in between: read again and once more
fn turns(d: &Device, s: &Sitting, at: &str) -> Result<bool, String> {
    #[cfg(all(test, unix))]
    if s.memory(|p: &mut Places| p.out_of_reach) == Some(true) { return Err("nothing answers".into()); }
    let (key, own) = (key_of(d)?, own_of(d)?);
    let (ns, dir, was) = s.memory(|p: &mut Places| p.all.get(at).map(|x| (x.ns.clone(), x.open.dir.clone(), x.has.clone()))).flatten().ok_or("locked")?;
    let has = standing(d, &ns, key.as_ref())?;
    let (all, owner) = (people_of(d)?, has.owner.clone());
    let may = has.may;
    if has != was {
        keep_place(&dir, &key.seal_public(), &ns, &has)?;
        s.memory(|p: &mut Places| if let Some(x) = p.all.get_mut(at) { x.has = has; });
    }
    let (mut came, mut tries) = (false, 0);
    loop {
        // what was read before says which numbers are taken: nothing goes out until then
        let unsent = s.memory(|p: &mut Places| {
            let Some(x) = p.all.get_mut(at) else { return Ok(vec![]) };
            let (Some(there), true) = (&x.names, may && !x.open.pages.behind()) else { return Ok(vec![]) };
            let covered = x.open.pages.covered(there);
            let names = there.iter().cloned().chain(waiting(&dir)?).collect();
            x.open.pages.push(&mut Space { dir: &dir, key: key.as_ref(), names: &names, got: None }).map(|_| covered)
        }).ok_or("locked")?;
        let covered: Vec<Covered> = unsent?;
        let out = if may { waiting(&dir)? } else { BTreeSet::new() };
        let writes = !out.is_empty() || !covered.is_empty();
        let done = d.with_shared(ns.clone(), writes, |c| {
            if writes { write_turn(c, &key.public(), &out, &|p| read_out(&dir, key.as_ref(), p), &covered)?; }
            let names: BTreeSet<String> = c.entries().into_iter().map(|e| e.name).filter(|n| n.starts_with(ROOT)).collect();
            let want = s.memory(|p: &mut Places| p.all.get(at).map(|x| x.open.pages.unread(&Space { dir: &dir, key: key.as_ref(), names: &names, got: None }))).flatten().ok_or("locked")?;
            let mut got = Read::new();
            for path in want.into_iter().filter(|p| names.contains(p)) {
                // written by somebody who might not: as if it were not there
                if !matches!(c.author(&path), Ok(Some(_))) { continue; }
                let read = c.get(&path);
                got.insert(path, read);
            }
            Ok((names, got))
        });
        let (names, got) = match done {
            Ok(x) => x,
            Err(e) => {
                tries += 1;
                if !writes || tries >= TRIES { return Err(e); }
                std::thread::sleep(Duration::from_millis(200 * tries as u64));
                continue;
            }
        };
        // only what the list read after the turn has
        for path in out.intersection(&names) { let _ = std::fs::remove_file(out_dir(&dir).join(out_name(path))); }
        let more = s.memory(|p: &mut Places| {
            let Some(x) = p.all.get_mut(at) else { return Ok(false) };
            let first = x.names.is_none();
            x.open.pages.let_go(&names);
            x.open.pages.owned_by(own.clone());
            x.open.pages.whose_are(all.clone(), owner.clone());
            x.open.pages.reads_only = !may;
            let taken = x.open.pages.pull(&Space { dir: &dir, key: key.as_ref(), names: &names, got: Some(got) })?;
            came |= taken > 0;
            x.open.pages.caught_up(&Space { dir: &dir, key: key.as_ref(), names: &names, got: None });
            if taken > 0 { x.open.pages.save(&mut Disk { dir: &dir, seal: x.open.seal, device: x.open.device }, true)?; }
            // a file came that the page names already
            came |= !first && names.iter().any(|n| file_parts(n).is_some() && !x.names.as_ref().is_some_and(|had| had.contains(n)));
            x.names = Some(names);
            x.looked = Some(Instant::now());
            Ok::<_, String>(first && may && x.open.pages.unsent())
        }).ok_or("locked")??;
        if !more { return Ok(came); }
    }
}

// The spaces' pages somebody else began: each shared content of files this person reaches is
// opened once, to see whether it is one of pages
fn discover(d: &Device, s: &Sitting) -> Result<bool, String> {
    let orgs = d.org(&Org::List)?;
    let mut here: BTreeSet<String> = orgs.as_array().into_iter().flatten().filter_map(|o| o["id"].as_str().map(str::to_string)).collect();
    // and what one person shares with another: each person has one record, by its id
    let (users, account, key) = (d.users()?, d.account_key()?, key_of(d)?);
    for l in users.access_mine(&account, &Speak(key.as_ref()), now_ms() / 1000)? {
        if l.record == record_id(&users.owner(), &l.whose) && access_of(d, &hex::encode(l.record), key.as_ref()).is_ok_and(|(a, ..)| a.kind == Kind::Personal) { here.insert(hex::encode(l.record)); }
    }
    s.memory(|p: &mut Places| for x in p.all.values_mut() { x.left = !here.contains(&x.ns.record); });
    let mut new = false;
    for record in &here {
        let found = match d.shared_namespaces(record, Service::Files) {
            Ok(f) => f,
            Err(e) => { eprintln!("pages: a space's list did not read: {e}"); continue }
        };
        // one no longer shared with this person is not in the list of whoever shares it
        s.memory(|p: &mut Places| for x in p.all.values_mut().filter(|x| x.has.whose == Whose::Theirs && x.ns.record == *record) { x.left = !found.contains(&x.ns); });
        for ns in found { new |= look_at(d, s, &ns)?; }
    }
    s.memory(|p: &mut Places| p.searched = Some(Instant::now()));
    Ok(new)
}

fn look_at(d: &Device, s: &Sitting, ns: &Namespace) -> Result<bool, String> {
    if s.memory(|p: &mut Places| p.all.contains_key(&ns.thing) || p.other.contains(&ns.thing)).ok_or("locked")? { return Ok(false); }
    let (empty, pages) = match d.with_shared(ns.clone(), false, |c| { let e = c.entries(); Ok((e.is_empty(), e.iter().any(|e| e.name.starts_with(ROOT)))) }) {
        Ok(x) => x,
        Err(e) => { eprintln!("pages: a shared space did not open: {e}"); return Ok(false) }
    };
    let key = key_of(d)?;
    if pages {
        let place = open_place(d, ns.clone(), standing(d, ns, key.as_ref())?, key.as_ref())?;
        s.memory(|p: &mut Places| { p.all.entry(ns.thing.clone()).or_insert(place); }).ok_or("locked")?;
        return sync_one(d, s, &ns.thing);
    }
    if !empty {
        let all = s.memory(|p: &mut Places| { p.other.insert(ns.thing.clone()); p.other.clone() }).ok_or("locked")?;
        keep_file(&root(d), &key.seal_public(), OTHER, json!(all).to_string().as_bytes(), None)?;
    }
    Ok(false)
}

/// After a sync: what waits goes out; what others wrote, where nothing told of it for a while
pub(crate) fn sync(s: &Sitting) {
    let d = s.device();
    if let Err(e) = load(d, s) { eprintln!("pages: {e}"); return; }
    let old = |t: Option<Instant>| t.is_none_or(|t| t.elapsed() > LOOK_AGAIN);
    late(d, s);
    alike(d, s);
    let Some((due, search)) = s.memory(|p: &mut Places| {
        let due: Vec<String> = p.all.iter().filter(|(_, x)| !x.left && (old(x.looked) || !x.planned && (x.open.pages.unsent() || waiting(&x.open.dir).map_or(true, |w| !w.is_empty())))).map(|(t, _)| t.clone()).collect();
        (due, old(p.searched))
    }) else { return };
    let mut came = false;
    for at in due {
        match sync_one(d, s, &at) { Ok(c) => came |= c, Err(e) => eprintln!("pages: a space's pages, left for the next sync: {e}") }
    }
    if search {
        match discover(d, s) { Ok(c) => came |= c, Err(e) => eprintln!("pages: the spaces were not looked through: {e}") }
    }
    let files = s.memory(|p: &mut Places| p.all.iter().filter(|(_, x)| shared_files::waits(d, x)).map(|(t, _)| t.clone()).collect::<Vec<_>>());
    for at in files.into_iter().flatten() {
        if let Err(e) = shared_files::send(d, s, &at) { eprintln!("pages: a shared page's file, left for the next sync: {e}"); }
    }
    if came { tell(d); }
}

// ---- a page with people of its own ----

// Whose devices these are, by the checked names log: `devices` as a comment names them, `peers`
// as a page's history does. Those of nobody are left out; a device taken off its account since
// is still theirs
fn writers(d: &Device, a: &Value) -> Result<Value, String> {
    let page = a["page"].as_str().and_then(unhex).ok_or("not a page")?;
    let devices: BTreeSet<&str> = a["devices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let peers: BTreeSet<u64> = a["peers"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
    let (st, me) = (d.fresh_state()?, d.account_key()?);
    let (mut by, mut at) = (serde_json::Map::new(), serde_json::Map::new());
    for w in &st.signin.accounts {
        for k in w.ways.iter().map(|w| &w.key).chain(&w.removed) {
            let who = || json!({ "name": called(&st, &w.account), "me": w.account == me });
            let short = hex::encode(&k[..8]);
            if devices.contains(short.as_str()) { by.insert(short, who()); }
            let peer = commonty_pages_core::update::peer_id(k, &page);
            if peers.contains(&peer) { at.insert(peer.to_string(), who()); }
        }
    }
    Ok(json!({ "devices": by, "peers": at }))
}

// every device by its account, those taken off since too
fn people_of(d: &Device) -> Result<std::collections::HashMap<Key, String>, String> {
    Ok(d.fresh_state()?.signin.accounts.iter().flat_map(|w| w.ways.iter().map(|x| x.key).chain(w.removed.iter().copied()).map(|k| (k, hex::encode(w.account)))).collect())
}

// Who has the page: whoever shares it, and those they asked in
fn people(d: &Device, s: &Sitting, a: &Value) -> Result<Value, String> {
    let page = a["page"].as_str().ok_or("no page")?;
    let st = d.fresh_state()?;
    let me = d.account_key()?;
    let person = |k: &Key, rung: &str| json!({ "key": hex::encode(k), "name": called(&st, k), "me": *k == me, "rung": rung });
    let at = s.memory(|p: &mut Places| p.holding(page).cloned().and_then(|t| p.all.get(&t)).map(|x| (x.ns.clone(), x.has.clone()))).ok_or("locked")?;
    let Some((ns, has)) = at else { return Ok(json!({ "people": [person(&me, "owner")], "manage": true })) };
    if has.whose == Whose::Space { return Ok(json!({ "space": ns.record, "people": [], "manage": false })); }
    let (access, whose, _) = access_of(d, &ns.record, key_of(d)?.as_ref())?;
    let mut all = vec![person(&whose, "owner")];
    let mut asked = asked_in(&access, &whose, &Where::Thing(Service::Files, hex32(&ns.thing)?));
    // and those of another copy of it
    for other in s.memory(|p: &mut Places| p.copies(page)).ok_or("locked")?.iter().filter(|x| x.thing != ns.thing) {
        for (k, r) in asked_in(&access, &whose, &Where::Thing(Service::Files, hex32(&other.thing)?)) {
            let had = asked.entry(k).or_insert(r);
            if *had == Rung::Read { *had = r; }
        }
    }
    for (k, rung) in asked {
        all.push(person(&k, if rung == Rung::Read { "read" } else { "write" }));
    }
    Ok(json!({ "people": all, "manage": has.whose == Whose::Mine }))
}

// Asks a person in to a page, changes what they may do there, or takes them out. The first
// time the page goes into shared content of its own, with all that is in it
fn share(d: &Device, s: &Sitting, a: &Value) -> Result<Value, String> {
    let page = a["page"].as_str().ok_or("no page")?;
    let (st, me) = (d.fresh_state()?, d.account_key()?);
    let who = match a["person"].as_str() {
        Some(k) => hex32(k)?,
        None => {
            let name = a["name"].as_str().unwrap_or_default().trim().trim_start_matches('@').to_lowercase();
            st.account_named(&name).ok_or_else(|| format!("Nobody here is called {name}"))?
        }
    };
    if who == me { return Err("This page is yours already".into()); }
    let held = |s: &Sitting| s.memory(|p: &mut Places| p.holding(page).cloned().and_then(|t| p.all.get(&t)).map(|x| (x.ns.clone(), x.has.whose))).ok_or("locked");
    let ns = match held(s)? {
        Some((ns, Whose::Mine)) => ns,
        Some((_, Whose::Space)) => return Err("This page is its space's: everyone there has it".into()),
        Some((_, Whose::Theirs)) => return Err("Only the person who shares this page can ask others in".into()),
        None if a["do"] == "unshare" => return Err("This page is shared with nobody".into()),
        None => {
            // another device of this person's shared it a moment ago
            copies(d, s)?;
            match held(s)? {
                Some((ns, Whose::Mine)) => ns,
                _ => {
                    let made = apart(d, s, page)?;
                    sync_one(d, s, &made.thing)?;
                    // or in this one: both devices settle on the same. The other may be asking somebody in now
                    for _ in 0..4 {
                        copies(d, s)?;
                        let all = s.memory(|p: &mut Places| p.copies(page)).ok_or("locked")?;
                        for x in all.iter().filter(|x| x.thing != made.thing) { sync_one(d, s, &x.thing)?; }
                        if all.len() < 2 || held(s)?.is_some_and(|(x, _)| x.thing != made.thing) { break; }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    held(s)?.map_or(made, |x| x.0)
                }
            }
        }
    };
    // nobody is asked in to a page that is not there yet
    sync_one(d, s, &ns.thing)?;
    // somebody who has it already has it where they were asked in, in each copy of it
    let (access, ..) = access_of(d, &ns.record, key_of(d)?.as_ref())?;
    let mut to = vec![];
    for x in s.memory(|p: &mut Places| p.copies(page)).ok_or("locked")? {
        if asked_in(&access, &me, &Where::Thing(Service::Files, hex32(&x.thing)?)).contains_key(&who) { to.push(x.thing); }
    }
    if to.is_empty() { to.push(ns.thing.clone()); }
    let pin = a["pin"].as_str().map(|p| zeroize::Zeroizing::new(p.to_string()));
    for thing in to {
        let (id, person, at, pin) = (ns.record.clone(), Who::Person(hex::encode(who)), At::Thing("files".into(), thing), pin.clone());
        d.org(&if a["do"] == "unshare" { Org::Ungrant { id, who: person, at, pin } } else {
            let rung = if a["rung"] == "read" { "read" } else { "write" };
            Org::Grant { id, who: person, rung: rung.into(), at, pin }
        })?;
    }
    if let Err(e) = sync_one(d, s, &ns.thing) { eprintln!("pages: shared, read again with the next sync: {e}"); }
    let at = ns.thing.clone();
    d.behind("pages", move |s| if let Err(e) = shared_files::send(s.device(), s, &at) { eprintln!("pages: a shared page's file, left for the next sync: {e}"); });
    people(d, s, a)
}

// What this device has not read yet of one's own page and those in it
fn to_come(d: &Device, s: &Sitting, page: &str) -> Result<Option<ToCome>, String> {
    // (what waits here for storage too)
    let lists: Vec<String> = d.saves(APP).names(ROOT)?.into_iter().collect();
    s.memory(|o: &mut Docs| o.0.as_ref().map(|o| o.pages.to_come(page, &lists))).flatten().ok_or_else(|| "locked".into())
}

// A page with one in it that this device has not read is not shared yet: whoever is asked in
// would find that one blank. It is read behind the window, which shares when all of it is here
fn not_whole(d: &Device, s: &Sitting, a: &Value) -> Result<Option<Value>, String> {
    let page = a["page"].as_str().ok_or("no page")?;
    // (in shared content already, where all of it is)
    if s.memory(|p: &mut Places| p.holding(page).is_some()).ok_or("locked")? { return Ok(None); }
    // (opened, if they are not)
    d.pages(&json!({ "do": "open" }))?;
    let Some(rest) = to_come(d, s, page)? else { return Ok(None) };
    let (new, away) = s.memory(|p: &mut Places| { let had = p.fetched.get(page).copied(); (had.is_none(), *p.fetched.entry(page.into()).or_default()) }).ok_or("locked")?;
    if new {
        let page = page.to_string();
        d.behind("pages", move |s| {
            fetch(s, &page);
            s.memory(|p: &mut Places| p.fetched.remove(&page));
        });
    }
    Ok(Some(json!({ "waits": { "title": rest.title, "pages": rest.pages, "away": away } })))
}

// Reads what is missing of a page until all of it is here, beside the client: nobody waits for it
fn fetch(s: &Sitting, page: &str) {
    let d = s.device();
    let mut pause = 1;
    while s.now() {
        let rest = match to_come(d, s, page) { Ok(Some(r)) => r, Ok(None) => return, Err(e) => { eprintln!("pages: a page to share is not read: {e}"); return } };
        let (mut got, mut bytes, mut away) = (BTreeMap::new(), 0, false);
        for name in rest.names {
            if bytes > READ_MOST || away { break; }
            #[cfg(all(test, unix))]
            if s.memory(|p: &mut Places| p.out_of_reach) == Some(true) { away = true; break; }
            match d.saves(APP).read(&name) {
                Ok(Some(t)) => { bytes += t.bytes.len(); got.insert(name, Ok(t.bytes)); }
                // one that joined it has its words: listed the next time
                Ok(None) => {}
                Err(e) => { eprintln!("pages: {name} of a page to share is not read yet: {e}"); away = true; }
            }
        }
        let some = !got.is_empty();
        let taken = d.read_copy().and_then(|c| s.memory(|o: &mut Docs| o.0.as_mut().map(|o| {
            let boxes = Store { client: &c, saves: folder(&d.storage_dir()), dir: &o.dir, seal: o.seal };
            o.pages.pull(&Fetched { boxes, got })
        })).flatten().unwrap_or_else(|| Err("locked".into())));
        if let Err(e) = taken { eprintln!("pages: a page to share, read again later: {e}"); }
        if s.memory(|p: &mut Places| if let Some(x) = p.fetched.get_mut(page) { *x = away; }).is_none() { return; }
        if some && !away { pause = 1; continue; }
        std::thread::sleep(Duration::from_secs(pause));
        pause = (pause * 2).min(20);
    }
}

// The shared contents under one's own record that this device does not know yet
fn copies(d: &Device, s: &Sitting) -> Result<(), String> {
    let record = record_id(&d.users()?.owner(), &d.account_key()?);
    // (nothing was ever shared: there is no record yet)
    if access_of(d, &hex::encode(record), key_of(d)?.as_ref()).is_err() { return Ok(()); }
    for ns in d.shared_namespaces(&hex::encode(record), Service::Files)? { look_at(d, s, &ns)?; }
    Ok(())
}

// One's own page into shared content of its own, under one's own record. It is whole on this
// device's disk there before it goes from the others, which show it no more either way
fn apart(d: &Device, s: &Sitting, page: &str) -> Result<Namespace, String> {
    // (open, if they are not)
    d.pages(&json!({ "do": "read", "page": page }))?;
    let whole = s.memory(|o: &mut Docs| {
        let o = o.0.as_mut().ok_or("locked")?;
        if o.pages.behind() { return Err(o.pages.why_behind()); }
        o.pages.whole(page)
    }).ok_or("locked")??;
    let (key, users, account) = (key_of(d)?, d.users()?, d.account_key()?);
    let way = Speak(key.as_ref());
    let record = record_id(&users.owner(), &account);
    if users.access_read(&record, &account, &way).is_err() { users.access_create(&account, &way, &account, Kind::Personal)?; }
    let ns = d.create_shared_namespace(&hex::encode(record), "files")?;
    let mut place = open_place(d, ns.clone(), Standing { whose: Whose::Mine, may: true, people: 0, by: None, owner: None }, key.as_ref())?;
    place.names = Some(BTreeSet::new());
    let o = &mut place.open;
    o.pages.take_in(whole)?;
    let files = o.pages.files_all();
    o.pages.save(&mut Disk { dir: &o.dir, seal: o.seal, device: o.device }, true)?;
    place.want(files.into_iter().collect())?;
    s.memory(|p: &mut Places| { p.all.insert(ns.thing.clone(), place); }).ok_or("locked")?;
    let (client, saves) = (d.read_copy()?, folder(&d.storage_dir()));
    s.memory(|o: &mut Docs| {
        let o = o.0.as_mut().ok_or("locked")?;
        // typed between the two
        o.pages.handle(&json!({ "do": "delete_page", "page": page }))?;
        o.pages.after_edit(&mut Store { client: &client, saves: saves.clone(), dir: &o.dir, seal: o.seal })
    }).ok_or("locked")??;
    late(d, s);
    Ok(ns)
}

// What another device of this person's wrote in a page before it heard that the page is
// shared now: taken over, so no word stays behind
fn late(d: &Device, s: &Sitting) {
    let there = s.memory(|p: &mut Places| p.all.iter().filter(|(_, x)| x.has.whose == Whose::Mine).map(|(t, x)| (t.clone(), x.open.pages.versions())).collect::<Vec<_>>());
    for (at, versions) in there.into_iter().flatten() {
        let Some((late, files)) = s.memory(|o: &mut Docs| o.0.as_ref().map(|o| (o.pages.later_than(&versions), o.pages.files_in(versions.iter().map(|(id, _)| id))))).flatten() else { return };
        let new = s.memory(|p: &mut Places| p.all.get_mut(&at).map(|x| {
            let o = &mut x.open;
            let new = o.pages.take_late(late)?;
            if new {
                o.pages.save(&mut Disk { dir: &o.dir, seal: o.seal, device: o.device }, true)?;
                x.want(files.into_iter().collect())?;
            }
            Ok::<_, String>(new)
        })).flatten();
        match new { Some(Ok(true)) => tell(d), Some(Err(e)) => eprintln!("pages: what was written late, left for the next sync: {e}"), _ => {} }
    }
}

// What was written in one of two copies of a page goes into the other too: whoever was asked in
// to either has every word
fn alike(d: &Device, s: &Sitting) {
    let new = s.memory(|p: &mut Places| {
        let all: Vec<_> = p.all.iter().filter(|(_, x)| x.has.whose == Whose::Mine && x.names.is_some() && !x.open.pages.behind()).map(|(t, x)| (t.clone(), x.open.pages.versions())).collect();
        let mut new = false;
        for (at, there) in &all {
            for (other, theirs) in all.iter().filter(|(o, v)| o != at && v.iter().any(|(id, _)| there.iter().any(|(t, _)| t == id))) {
                let both: Vec<_> = there.iter().filter(|(id, _)| theirs.iter().any(|(t, _)| t == id)).cloned().collect();
                let Some(late) = p.all.get(other).map(|x| x.open.pages.later_than(&both)) else { continue };
                let Some(x) = p.all.get_mut(at) else { continue };
                let o = &mut x.open;
                match o.pages.take_late(late).and_then(|any| { if any { o.pages.save(&mut Disk { dir: &o.dir, seal: o.seal, device: o.device }, true)?; } Ok(any) }) {
                    Ok(any) => new |= any,
                    Err(e) => eprintln!("pages: a page's other copy, left for the next sync: {e}"),
                }
            }
        }
        new
    });
    if new == Some(true) { tell(d); }
}

// what came in may name this person in a comment
fn named(d: &Device, s: &Sitting, at: &str) {
    let Ok(me) = d.account_key().map(hex::encode) else { return };
    let all = s.memory(|p: &mut Places| p.all.get_mut(at).map(|x| x.open.pages.who_named(&me, 0))).flatten().unwrap_or_default();
    crate::tell::named(d, all, |page, device| writers(d, &json!({ "page": page, "devices": [device] })).ok()?["devices"][device]["name"].as_str().map(str::to_string));
}

fn tell(d: &Device) { d.changed.lock().unwrap_or_else(|e| e.into_inner()).insert("pages"); }

/// Somebody wrote in a shared content of files (a feed signal); None: not one of pages
pub(crate) fn changed(d: &Device, ns: &Namespace) -> Option<Result<(), String>> {
    if ns.service != "files" { return None; }
    let s = d.this_sitting()?;
    if let Err(e) = load(d, &s) { return Some(Err(e)); }
    let known = s.memory(|p: &mut Places| p.all.contains_key(&ns.thing))?;
    let came = if known { sync_one(d, &s, &ns.thing) } else { look_at(d, &s, ns) };
    match came {
        Ok(true) => { tell(d); Some(Ok(())) }
        Ok(false) => known.then_some(Ok(())),
        Err(e) => Some(Err(e)),
    }
}

/// A page of one's own shared once more, as a second device does that has not heard of the first
#[cfg(all(test, unix))]
pub(crate) fn again(d: &Device, page: &str) -> Result<(), String> {
    let s = d.this_sitting().ok_or("locked")?;
    s.memory(|o: &mut Docs| o.0.as_mut().unwrap().pages.handle(&json!({ "do": "put_back", "page": page }))).unwrap()?;
    let ns = apart(d, &s, page)?;
    sync_one(d, &s, &ns.thing).map(|_| ())
}

/// The words of a page in each copy of it
#[cfg(all(test, unix))]
pub(crate) fn words_everywhere(d: &Device, page: &str) -> Vec<Vec<String>> {
    d.this_sitting().unwrap().memory(|p: &mut Places| p.all.values_mut().filter(|x| x.open.pages.holds(page)).map(|x| {
        let r = x.open.pages.handle(&json!({ "do": "read", "page": page })).unwrap();
        r["blocks"].as_array().unwrap().iter().filter_map(|b| b["text"].as_str().map(str::to_string)).collect()
    }).collect()).unwrap()
}

/// Asks somebody in to every copy, as two devices do that each know one
#[cfg(all(test, unix))]
pub(crate) fn ask_in_everywhere(d: &Device, page: &str, person: &str) {
    for ns in d.this_sitting().unwrap().memory(|p: &mut Places| p.copies(page)).unwrap() {
        let pin = Some(zeroize::Zeroizing::new(commonty_app_device::testing::PIN.to_string()));
        d.org(&Org::Grant { id: ns.record, who: Who::Person(person.into()), rung: "write".into(), at: At::Thing("files".into(), ns.thing), pin }).unwrap();
    }
}

/// Every space's pages, now, and those not known yet
#[cfg(all(test, unix))]
pub(crate) fn all(d: &Device) -> Result<(), String> {
    let s = d.this_sitting().ok_or("locked")?;
    load(d, &s)?;
    discover(d, &s)?;
    alike(d, &s);
    for at in s.memory(|p: &mut Places| p.all.iter().filter(|(_, x)| !x.left).map(|(t, _)| t.clone()).collect::<Vec<_>>()).ok_or("locked")? { sync_one(d, &s, &at)?; shared_files::send(d, &s, &at)?; }
    Ok(())
}

/// One of them, now
#[cfg(all(test, unix))]
pub(crate) fn one(d: &Device, at: &str) -> Result<bool, String> { sync_one(d, &d.this_sitting().ok_or("locked")?, at) }
/// Whether anything answers this device
#[cfg(all(test, unix))]
pub(crate) fn reach(d: &Device, on: bool) { d.this_sitting().unwrap().memory(|p: &mut Places| p.out_of_reach = !on); }

/// The folder of the shared content a page stands in
#[cfg(all(test, unix))]
pub(crate) fn folder_of(d: &Device, page: &str) -> PathBuf {
    d.this_sitting().unwrap().memory(|p: &mut Places| p.all[p.holding(page).unwrap()].open.dir.clone()).unwrap()
}

/// One's own page as on a device that knows of it and has not read it
#[cfg(all(test, unix))]
pub(crate) fn not_read(d: &Device, page: &str) { d.this_sitting().unwrap().memory(|o: &mut Docs| o.0.as_mut().unwrap().pages.not_read(page)).unwrap(); }

/// The name of one object that waits to go out, made now as a send makes it
#[cfg(all(test, unix))]
pub(crate) fn next_out(d: &Device, at: &str) -> String {
    let (s, key) = (d.this_sitting().unwrap(), key_of(d).unwrap());
    s.memory(|p: &mut Places| {
        let x = p.all.get_mut(at).unwrap();
        let (dir, names) = (x.open.dir.clone(), x.names.clone().unwrap());
        x.open.pages.push(&mut Space { dir: &dir, key: key.as_ref(), names: &names, got: None }).unwrap();
        waiting(&dir).unwrap().into_iter().next().unwrap()
    }).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::keys::{FileDeviceKey, KeySigner};

    fn hex_of(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
    // a shared content, with a list that ends, as the real one does
    #[derive(Clone, Default)]
    struct Boxes { files: BTreeMap<String, Vec<u8>>, bad: BTreeSet<String>, most: usize }
    struct Turn<'a> { at: &'a mut Boxes, now: Boxes }
    impl Shelf for Turn<'_> {
        fn names(&self) -> BTreeSet<String> { self.now.files.keys().cloned().collect() }
        fn read(&self, n: &str) -> Result<Vec<u8>, String> { if self.now.bad.contains(n) { return Err("no box has it now".into()); } self.now.files.get(n).cloned().ok_or("none".into()) }
        fn written_by_one_who_may(&self, _: &str) -> bool { true }
        fn write(&mut self, n: &str, b: &[u8]) -> Result<(), String> { self.now.files.insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&mut self, n: &str) -> Result<(), String> { self.now.files.remove(n).map(|_| ()).ok_or("none".into()) }
        fn settle(&mut self) -> Result<(), String> { if self.now.files.len() > self.at.most { return Err("this shared manifest is full".into()); } *self.at = self.now.clone(); Ok(()) }
    }

    struct Dev { pages: Pages, key: FileDeviceKey, dir: tempfile::TempDir, names: Option<BTreeSet<String>>, gone: usize }
    impl Dev {
        fn new(n: u8) -> Dev {
            let key = FileDeviceKey::from_secret([n; 32]);
            Dev { pages: Pages::new(key.public()), key, dir: tempfile::tempdir().unwrap(), names: None, gone: 0 }
        }
        // what `turns` does, over the map
        fn turn(&mut self, at: &mut Boxes) -> Result<(), String> {
            let dir = self.dir.path().to_path_buf();
            loop {
                let covered = match &self.names {
                    Some(there) => {
                        let covered = self.pages.covered(there);
                        let names = there.iter().cloned().chain(waiting(&dir)?).collect();
                        self.pages.push(&mut Space { dir: &dir, key: &self.key, names: &names, got: None })?;
                        covered
                    }
                    None => vec![],
                };
                let out = waiting(&dir)?;
                let had = at.files.len() + out.len();
                write_turn(&mut Turn { now: at.clone(), at }, &self.key.public(), &out, &|p| read_out(&dir, &self.key, p), &covered)?;
                self.gone += had.saturating_sub(at.files.len());
                for p in &out { std::fs::remove_file(out_dir(&dir).join(out_name(p))).unwrap(); }
                let names: BTreeSet<String> = at.files.keys().cloned().collect();
                let got = self.pages.unread(&Space { dir: &dir, key: &self.key, names: &names, got: None }).into_iter().map(|p| { let b = at.files.get(&p).cloned().ok_or("none".into()); (p, b) }).collect();
                self.pages.let_go(&names);
                self.pages.pull(&Space { dir: &dir, key: &self.key, names: &names, got: Some(got) })?;
                self.pages.caught_up(&Space { dir: &dir, key: &self.key, names: &names, got: None });
                if self.names.replace(names).is_some() || !self.pages.unsent() { return Ok(()); }
            }
        }
        fn act(&mut self, a: Value) -> Value { self.pages.handle(&a).unwrap() }
        fn says(&mut self, page: &str, id: &str, text: &str) { self.act(json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": null, "new": id, "type": "text" }, { "do": "set_text", "block": id, "text": text }] })); }
        fn words(&mut self, page: &str) -> BTreeSet<String> { self.act(json!({ "do": "read", "page": page }))["blocks"].as_array().unwrap().iter().filter_map(|b| b["text"].as_str().filter(|t| !t.is_empty()).map(String::from)).collect() }
    }

    // Three devices write several thousand times in one section, each word its own object, while a
    // fourth is away since the first of them and a fifth has never been there. The list stays small,
    // and both have every word
    #[test]
    fn a_busy_section_stays_small_and_one_who_was_away_has_every_word() {
        let mut at = Boxes { most: 3_700, ..Default::default() };
        let mut devs: Vec<Dev> = (1..=4).map(Dev::new).collect();
        devs[0].names = Some(BTreeSet::new());
        let pages: Vec<String> = (0..3).map(|i| { let p = devs[0].act(json!({ "do": "add_page", "section": PRIVATE }))["id"].as_str().unwrap().to_string(); devs[0].says(&p, &format!("first{i}"), &format!("before {i}")); p }).collect();
        for d in &mut devs { d.turn(&mut at).unwrap(); }
        assert!(devs[3].words(&pages[0]).contains("before 0"));
        let mut all: Vec<BTreeSet<String>> = (0..3).map(|i| BTreeSet::from([format!("before {i}")])).collect();
        let (mut most, mut written) = (0, 0);
        for n in 0..3_600usize {
            let (who, page) = (n % 3, n / 7 % 3);
            let text = format!("word {n}");
            // (a line is written over now and then, so that the page stays one a person has)
            if n % 40 < 3 { devs[who].says(&pages[page], &format!("l{n}"), &text); all[page].insert(text); }
            else { devs[who].act(json!({ "do": "edit", "page": pages[page], "edits": [{ "do": "set_title", "title": text }] })); }
            devs[who].turn(&mut at).unwrap();
            written += 1;
            most = most.max(at.files.len());
        }
        assert!(written == 3_600 && most < 400, "{most} objects in the list at once");
        for d in &mut devs { d.turn(&mut at).unwrap(); }
        for d in &mut devs[..3] { d.turn(&mut at).unwrap(); }
        assert!(devs[..3].iter().all(|d| d.gone > 500), "each took its own out");
        let mut fresh = Dev::new(9);
        fresh.turn(&mut at).unwrap();
        devs.push(fresh);
        for (i, d) in devs.iter_mut().enumerate() {
            for (page, words) in pages.iter().zip(&all) { let has = d.words(page); assert!(words.is_subset(&has), "{i}: {:?}", words.difference(&has).take(5).collect::<Vec<_>>()); }
            assert!(d.pages.problems().is_empty(), "{i}: {:?}", d.pages.problems());
        }
        // what the one who was away writes now is there for all
        devs[3].says(&pages[1], "late", "back again");
        devs[3].turn(&mut at).unwrap();
        for d in &mut devs { d.turn(&mut at).unwrap(); assert!(d.words(&pages[1]).contains("back again")); }
    }

    fn busy(at: &mut Boxes) -> (Dev, String) {
        let mut a = Dev::new(1);
        a.names = Some(BTreeSet::new());
        let page = a.act(json!({ "do": "add_page", "section": PRIVATE }))["id"].as_str().unwrap().to_string();
        let mut i = 0;
        while !at.files.keys().any(|p| p.contains("/s/")) { a.says(&page, &format!("b{i}"), &format!("word {i}")); a.turn(at).unwrap(); i += 1; }
        (a, page)
    }

    // A page too large for one object: what this device wrote is in several, each going on from the
    // one before, and only what they have goes
    #[test]
    fn a_page_too_large_for_one_object_keeps_every_word_too() {
        let mut at = Boxes { most: 3_700, ..Default::default() };
        // a list that is a third full: made whole after three
        for i in 0..1_001 { at.files.insert(format!("other/{i}"), vec![]); }
        let mut a = Dev::new(1);
        a.names = Some(at.files.keys().cloned().collect());
        let page = a.act(json!({ "do": "add_page", "section": PRIVATE }))["id"].as_str().unwrap().to_string();
        // (words that do not press together)
        let mut x = 7u64;
        let mut long = |n: usize| (0..n).map(|_| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); char::from(b'a' + ((x >> 33) % 26) as u8) }).collect::<String>();
        let mut all = vec![];
        for turn in 0..16 {
            for part in 0..8 { let t = long(90_000); a.says(&page, &format!("t{turn}x{part}"), &t); all.push(t); }
            a.turn(&mut at).unwrap();
        }
        a.turn(&mut at).unwrap();
        let of = |what: &str| at.files.keys().filter(|p| p.contains(&format!("{page}/{what}/"))).count();
        assert!(of("s") >= 3, "several snapshots: {}", of("s"));
        assert!(of("u") < 12 && a.gone > 4, "{} updates, {} gone", of("u"), a.gone);
        let mut other = Dev::new(2);
        other.turn(&mut at).unwrap();
        let has = other.words(&page);
        assert!(all.iter().all(|w| has.contains(w)), "{} of {}", has.len(), all.len());
        assert!(other.pages.problems().is_empty(), "{:?}", other.pages.problems());
    }

    // Nothing goes on the word of this device alone: a snapshot that is not listed, that cannot be
    // read back, or that is not what was written keeps everything where it is
    #[test]
    fn nothing_goes_before_its_snapshot_was_read_back() {
        let mut at = Boxes { most: 3_700, ..Default::default() };
        let (mut a, page) = busy(&mut at);
        let snap = at.files.keys().find(|p| p.contains("/s/")).unwrap().clone();
        let updates = |at: &Boxes| at.files.keys().filter(|p| p.contains(&format!("{page}/u/"))).count();
        let n = updates(&at);
        assert!(n > 20 && a.gone == 0, "none in the turn that wrote it");
        let whole = at.files[&snap].clone();
        at.bad.insert(snap.clone());
        a.turn(&mut at).unwrap();
        assert_eq!(updates(&at), n);
        at.bad.clear();
        for other in [vec![], whole[..whole.len() - 1].to_vec(), { let mut b = whole.clone(); *b.last_mut().unwrap() ^= 1; b }] {
            at.files.insert(snap.clone(), other);
            a.turn(&mut at).unwrap();
            assert_eq!(updates(&at), n);
        }
        at.files.remove(&snap);
        a.turn(&mut at).unwrap();
        assert_eq!(updates(&at), n);
        // another device's objects never go
        at.files.insert(snap, whole);
        let theirs = at.files.keys().find(|p| p.contains(&format!("{page}/u/"))).unwrap().replace(&hex_of(&a.key.public()), &hex_of(&[7; 32]));
        at.files.insert(theirs.clone(), vec![1]);
        // (seen in the list by one turn, taken out by the next)
        a.turn(&mut at).unwrap();
        a.turn(&mut at).unwrap();
        assert_eq!(updates(&at), 2, "the last of its own, and the other's");
        assert!(at.files.contains_key(&theirs));
        // what this device kept is lost: it counts on, and its words are there for all
        let mut again = Dev::new(1);
        at.files.remove(&theirs);
        again.pages.read_own_first(None);
        again.turn(&mut at).unwrap();
        again.says(&page, "more", "after the loss");
        again.turn(&mut at).unwrap();
        let mut other = Dev::new(2);
        other.turn(&mut at).unwrap();
        assert!(["word 0", "word 20", "after the loss"].iter().all(|w| other.words(&page).contains(*w)), "{:?}", other.words(&page));
    }

    // A snapshot goes from the list once a later one has all of it. After the app ends that is
    // not taken for one that was lost, to be written again
    #[test]
    fn a_snapshot_let_go_is_not_written_again_after_a_restart() {
        let mut at = Boxes { most: 3_700, ..Default::default() };
        let (mut a, page) = busy(&mut at);
        let first = at.files.keys().find(|p| p.contains("/s/")).unwrap().clone();
        let mut i = 0;
        while at.files.contains_key(&first) {
            a.act(json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": format!("title {i}") }, { "do": "set_text", "block": "b1", "text": format!("again {i}") }] }));
            a.turn(&mut at).unwrap();
            i += 1;
            assert!(i < 2_000, "the first snapshot stays");
        }
        a.turn(&mut at).unwrap();
        a.pages = restored_in(a.dir.path(), &a.key).unwrap();
        let there: Vec<String> = at.files.keys().cloned().collect();
        a.turn(&mut at).unwrap();
        a.turn(&mut at).unwrap();
        assert_eq!(at.files.keys().cloned().collect::<Vec<_>>(), there);
        assert!(a.words(&page).contains("word 0"));
    }
}
