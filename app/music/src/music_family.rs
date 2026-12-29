//! A family's library (docs/design/music.md, Rights in a shared library): an
//! organisation's songs in its shared space, one library per record, opened by
//! the shared part (commonty_app_device::shared) as Movies' is. Here are its
//! reads and writes, who stood where in the access record, and what the
//! person may do. Playlists, marks and history stay in the person's own storage.
use crate::music::ME;
use commonty_accounts::users::hex32;
use commonty_accounts_core::access::{allows, role_of, rung_at, same_where, Access, Rung as There, Where};
use commonty_accounts_core::log::Key;
use commonty_accounts_core::org::Role as Member;
use commonty_accounts_keys::content::{Content, SharedFile};
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::{Checker, Stored};
use commonty_accounts_worker::wire::Record as Name;
use commonty_app_core::apps::{declared, own_file};
use commonty_app_device::away;
use commonty_app_device::device::{now, Device};
use commonty_app_device::kept::KeptFiles;
use commonty_app_device::shared::MUSIC;
use commonty_app_device::sitting::OfSitting;
use commonty_music_core::access::Rung;
use commonty_music_core::rights::{Holders, Rights, Role, Standing};
use commonty_music_store::{family_thing, Blobs, Mine, Music, KIND};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, RwLock};

/// The library an action is about: the person's own, or the one of the space
/// the window's header shows.
pub(crate) fn space_of(action: &Value) -> Result<String, String> {
    match action["space"].as_str() {
        None | Some(ME) => Ok(ME.into()),
        Some(s) if commonty_app_core::org::key_ok(s) => Ok(s.into()),
        Some(_) => Err("not a space".into()),
    }
}

/// An organisation's library: one per record, the same for everyone in it.
pub(crate) fn family(record: &str) -> Result<Namespace, String> {
    Ok(Namespace { record: record.into(), service: KIND.into(), thing: family_thing(&hex32(record)?) })
}

#[derive(Default)]
struct Mem {
    // songs being read: opened once, then read from their boxes alone
    files: HashMap<(String, String), Arc<SharedFile>>,
    rights: HashMap<String, Value>,
    // the list of what waits is changed by one at a time, and sent to a family by one at a time
    turn: Arc<Mutex<()>>,
    stood: Option<Stood>,
    stood_kept: bool,
    queued: BTreeSet<String>,
    sends: HashMap<String, Arc<Mutex<()>>>,
}
impl OfSitting for Mem {
    const APP: &'static str = "music";
}

/// Write adds, edits and moves to Trash (music.md, Family).
fn everyone() -> Rights { Rights { add: Holders::Everyone, edit: Holders::Everyone, delete: Holders::Everyone } }

fn standing(a: &Access, who: &Key, at: &Where) -> Standing {
    let role = role_of(a, who).map(|r| match r {
        Member::Owner => Role::Owner,
        Member::Admin => Role::Admin,
        Member::Member => Role::Member,
        Member::Guest => Role::Guest,
    });
    let rung = rung_at(a, who, at).map(|r| match r {
        There::Read | There::Comment => Rung::Read,
        There::Write | There::Manage => Rung::Write,
        There::Owner => Rung::Owner,
    });
    Standing { role, rung, rights: everyone() }
}

/// The access record as this device last checked it, folded to any position.
pub(crate) struct Record {
    owner: Key,
    id: Key,
    names: Vec<Name>,
    changes: Vec<Stored>,
    at: Where,
    folded: Mutex<BTreeMap<u64, Option<Access>>>,
}
impl Record {
    fn held(device: &Device, space: &str) -> Result<Record, String> {
        let (users, id) = (device.users()?, hex32(space)?);
        let changes = users.access_held().into_iter().find(|(k, _)| *k == id).map(|(_, c)| c).ok_or("this library has not been opened on this device yet")?;
        Ok(Record { owner: users.owner(), id, names: users.records(), changes, at: Where::Thing(MUSIC, hex32(&family_thing(&id))?), folded: Default::default() })
    }
    fn kept(&self) -> std::sync::MutexGuard<'_, BTreeMap<u64, Option<Access>>> { self.folded.lock().unwrap_or_else(|e| e.into_inner()) }
    /// How many changes it has: the position now.
    fn position(&self) -> u64 { self.changes.len() as u64 }
    /// The record after its first so many changes, for each of these at one go.
    fn fold(&self, at: &BTreeSet<u64>) {
        let mut ck = Checker::new(&self.owner, None, &self.id);
        let mut kept = self.kept();
        let last = at.iter().copied().filter(|p| *p <= self.position()).max().unwrap_or(0);
        for s in self.changes.iter().take(last as usize) {
            // checked when it was read; one that does not fold now gives nobody anything after it
            if ck.feed(&self.names, s, now()).is_err() { break; }
            if at.contains(&ck.len()) { kept.insert(ck.len(), ck.access().cloned()); }
        }
        for p in at { kept.entry(*p).or_insert(None); }
    }
    /// Where a writer stood at a position. For the newest one, which a version
    /// is given when this device takes it in: storage has it only from
    /// someone who could write when it came (`InShared::get` asks who signed it),
    /// so a song stays when the person who added it leaves.
    fn stood(&self, who: &str, position: u64) -> Standing {
        let nobody = Standing { role: None, rung: None, rights: everyone() };
        let Ok(k) = hex32(who) else { return nobody };
        let folded = self.kept().contains_key(&position);
        if !folded { self.fold(&BTreeSet::from([position])); }
        let s = self.kept().get(&position).and_then(Option::as_ref).map_or(nobody, |a| standing(a, &k, &self.at));
        if position == self.position() && (s.role.is_none_or(|r| r == Role::Guest) || s.rung < Some(Rung::Write)) {
            return Standing { role: Some(Role::Member), rung: Some(Rung::Write), rights: everyone() };
        }
        s
    }
    /// Where the person stands now.
    fn me(&self, account: &Key) -> Standing {
        let p = self.position();
        self.fold(&BTreeSet::from([p]));
        let folded = self.kept();
        folded.get(&p).and_then(Option::as_ref).map_or(Standing { role: None, rung: None, rights: everyone() }, |a| standing(a, account, &self.at))
    }
}

/// The library within one opened session of its space; its writes are
/// committed together (`commit`).
pub(crate) struct InShared<'c, 'a> {
    c: Mutex<&'c mut Content<'a>>,
    // small writes wait here, so nothing is sent while the library is held
    waiting: Mutex<BTreeMap<String, Vec<u8>>>,
    record: &'c Record,
}
const SMALL: usize = 1 << 20;

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

impl<'a> InShared<'_, 'a> {
    fn with<T>(&self, f: impl FnOnce(&mut Content<'a>) -> T) -> T { f(&mut self.c.lock().unwrap_or_else(|e| e.into_inner())) }
    fn send(&self) -> Result<(), String> {
        let all = std::mem::take(&mut *self.waiting.lock().unwrap_or_else(|e| e.into_inner()));
        all.into_iter().try_for_each(|(n, b)| self.with(|c| c.put(&n, &b, now_ms()).map(|_| ())))
    }
    pub(crate) fn commit(&self) -> Result<(), String> {
        self.send()?;
        self.with(|c| c.commit().map(|_| ()))
    }
}
/// What an entry says of its writer is who signed it in storage; anything else is not read.
fn written_by(bytes: &[u8], author: Option<Key>) -> bool {
    #[derive(serde::Deserialize)]
    struct Writer { writer: String }
    author.is_some_and(|k| serde_json::from_slice::<Writer>(bytes).is_ok_and(|w| w.writer == hex::encode(k)))
}
impl Blobs for InShared<'_, '_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        if let Some(b) = self.waiting.lock().unwrap_or_else(|e| e.into_inner()).get(name) { return Ok(b.clone()); }
        let b = self.with(|c| c.get(name))?;
        let signed = ["music/t/", "music/l/", "music/m/", "music/settings"].iter().any(|p| name.starts_with(p));
        if signed && !written_by(&b, self.with(|c| c.author(name))?) { return Ok(Vec::new()); }
        // only an owner empties Trash: a mark of anyone else's is none
        if name.starts_with("music/gone/") {
            let by = self.with(|c| c.author(name))?.map(|k| self.record.me(&k));
            if by.is_none_or(|s| s.rung != Some(Rung::Owner)) { return Ok(Vec::new()); }
        }
        Ok(b)
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        declared("music", name)?;
        if bytes.len() > SMALL { return self.with(|c| c.put(name, bytes, now_ms()).map(|_| ())); }
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(name.into(), bytes.to_vec());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
        self.with(|c| if c.entries().iter().any(|e| e.name == name) { c.remove(name).map(|_| ()) } else { Ok(()) })
    }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        self.send()?;
        Ok(listed(self.with(|c| c.entries()), prefix))
    }
    fn age(&self) -> Option<i64> { Some(0) }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        declared("music", name)?;
        self.with(|c| c.put_reader(name, r, now_ms()).map(|_| ()))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        self.with(|c| c.range_file(name))?.read_range(offset, len)
    }
}
fn listed(all: Vec<commonty_accounts_keys::content::Entry>, prefix: &str) -> Vec<(String, String)> {
    all.into_iter().filter(|e| e.name.starts_with(prefix) && own_file(&e.name)).map(|e| (e.name, format!("{}.{}", e.size, e.time))).collect()
}

/// The library read outside a session: songs and covers.
pub(crate) struct Lazy<'d> { pub(crate) d: &'d Device, pub(crate) space: &'d str }
impl Blobs for Lazy<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.d.with_shared(family(self.space)?, false, |c| c.get(name)) }
    fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { Err("not written from here".into()) }
    fn delete(&self, _: &str) -> Result<(), String> { Err("not written from here".into()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { self.d.with_shared(family(self.space)?, false, |c| Ok(listed(c.entries(), prefix))) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        if let Some(here) = from_kept(self.d, self.space, name, offset, len)? { return Ok(here); }
        let s = self.d.this_sitting().ok_or("Commonty is locked")?;
        let k = (self.space.to_string(), name.to_string());
        let held = s.memory(|m: &mut Mem| m.files.get(&k).cloned()).ok_or("Commonty is locked")?;
        let f = match held {
            Some(f) => f,
            None => {
                let f = Arc::new(self.d.with_shared(family(self.space)?, false, |c| c.range_file(name)).map_err(why)?);
                s.memory(|m: &mut Mem| m.files.insert(k, f.clone()));
                f
            }
        };
        f.read_range(offset, len).map_err(why)
    }
}
/// Why something of the family's cannot be had now, for a person; the reason itself is in the log
fn why(e: String) -> String {
    eprintln!("music: a song of a family's library is not read: {}", away::words(&e));
    if away::for_now(&e) { "it is not on this device, and the family's boxes do not answer".into() } else { away::words(&e).into() }
}

/// The person's own storage, where a family's library has nothing to read or write.
struct Nothing;
impl Blobs for Nothing {
    fn get(&self, _: &str) -> Result<Vec<u8>, String> { Err("not here".into()) }
    fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { Err("not here".into()) }
    fn delete(&self, _: &str) -> Result<(), String> { Err("not here".into()) }
    fn list(&self, _: &str) -> Result<Vec<(String, String)>, String> { Ok(Vec::new()) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// where the person stood in each family's record when it was last read, and how long that was: the record itself is
// in memory alone, and is not there while it is read again
const STOOD: &str = ".commonty/music/stood";
type Stood = BTreeMap<String, (u64, Option<Role>, Option<Rung>)>;
fn stood(device: &Device) -> Result<Stood, String> {
    let s = device.this_sitting().ok_or("Commonty is locked")?;
    if let Some(all) = s.memory(|m: &mut Mem| m.stood.clone()).ok_or("Commonty is locked")? { return Ok(all); }
    let all: Stood = device.saves("music").read_here(STOOD)?.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    Ok(s.memory(|m: &mut Mem| m.stood.get_or_insert(all).clone()).ok_or("Commonty is locked")?)
}
fn keep_stood(device: &Device, space: &str, position: u64, me: &Standing) -> Result<(), String> {
    let now = stood(device)?;
    let s = device.this_sitting().ok_or("Commonty is locked")?;
    if now.get(space) == Some(&(position, me.role, me.rung)) && s.memory(|m: &mut Mem| m.stood_kept) == Some(true) { return Ok(()); }
    let all = s.memory(|m: &mut Mem| {
        let all = m.stood.get_or_insert(now);
        all.insert(space.into(), (position, me.role, me.rung));
        all.clone()
    }).ok_or("Commonty is locked")?;
    device.saves("music").keep_here(STOOD, &serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    s.memory(|m: &mut Mem| m.stood_kept = true);
    Ok(())
}
/// Where the person stands, for a change made here: no network is asked. Whether it may go out is asked as it is sent.
fn stands(device: &Device, space: &str) -> Result<(u64, Standing), String> {
    if let Some((position, role, rung)) = stood(device)?.remove(space) { return Ok((position, Standing { role, rung, rights: everyone() })); }
    let (record, account) = (Record::held(device, space)?, device.account_key()?);
    Ok((record.position(), record.me(&account)))
}
/// The same for a change; in a family this device never read, that is read first, once.
fn stands_now(device: &Device, space: &str, lib: &RwLock<Music>) -> Result<(u64, Standing), String> {
    stands(device, space).or_else(|_| session(device, space, lib, false, |_, _| Ok(())).and_then(|()| stands(device, space)))
}
/// The record just read. Read again by somebody else in the same moment, it is not there for a moment.
fn just_read(device: &Device, space: &str) -> Result<Record, String> {
    for _ in 0..100 {
        if let Ok(r) = Record::held(device, space) { return Ok(r); }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Record::held(device, space)
}

/// One session of a family's library, which then knows where the person stands.
fn session<T>(device: &Device, space: &str, lib: &RwLock<Music>, writing: bool, f: impl FnOnce(&InShared, &Record) -> Result<T, String>) -> Result<T, String> {
    let account = device.account_key()?;
    device.with_shared(family(space)?, writing, |content| {
        // just read again by the shared part
        let record = just_read(device, space)?;
        let me = record.me(&account);
        if let Err(e) = keep_stood(device, space, record.position(), &me) { eprintln!("music: where the person stands in a family is not kept: {e}"); }
        lib.write().unwrap_or_else(|e| e.into_inner()).set_standing(record.position(), me, now() as i64);
        f(&InShared { c: Mutex::new(content), waiting: Default::default(), record: &record }, &record)
    })
}

// what waits to go to the families' libraries, and what of it was refused: with core's saves, on this device alone
const LATE: &str = ".commonty/music/families";

/// A change that waits: the object as it is to be, and the song as it stood before the first of them
#[derive(Clone, Default, Serialize, Deserialize)]
struct Wait {
    n: u64,
    text: String,
    was: Option<String>,
    // of a song added here: what goes with its entry, and its files, which are `kept` on this device
    #[serde(default)]
    also: BTreeMap<String, String>,
    #[serde(default)]
    files: Vec<String>,
}
/// One that will not go out, until the person has seen it
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Refused { song: String, what: String }
#[derive(Clone, Default, Serialize, Deserialize)]
struct Late {
    n: u64,
    waits: BTreeMap<String, Wait>,
    refused: Vec<Refused>,
    // the family's boxes have no room for them: said once, they wait on
    #[serde(default)]
    full: Option<bool>,
}
type All = BTreeMap<String, Late>;
const TRIES: u64 = 4;
// a list nobody looks at does not grow for ever
const REFUSED_MOST: usize = 100;

fn late(device: &Device) -> Result<All, String> {
    device.saves("music").read_here(LATE)?.map_or(Ok(All::new()), |b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
}
/// The list changed, on the disk when it returns; one change of it after the other.
fn late_changed<T>(device: &Device, space: &str, f: impl FnOnce(&mut Late) -> T) -> Result<T, String> {
    let turn = device.this_sitting().and_then(|s| s.memory(|m: &mut Mem| m.turn.clone())).ok_or("Commonty is locked")?;
    let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = late(device)?;
    let out = f(all.entry(space.into()).or_default());
    all.retain(|_, l| !l.waits.is_empty() || !l.refused.is_empty());
    device.saves("music").keep_here(LATE, &serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(out)
}

/// What a change of the library writes, held for the list.
#[derive(Default)]
struct Written(Mutex<BTreeMap<String, String>>);
impl Blobs for Written {
    fn get(&self, _: &str) -> Result<Vec<u8>, String> { Err("not read here".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        declared("music", name)?;
        let text = String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())?;
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(name.into(), text);
        Ok(())
    }
    fn delete(&self, _: &str) -> Result<(), String> { Err("not deleted from here".into()) }
    fn list(&self, _: &str) -> Result<Vec<(String, String)>, String> { Err("not read here".into()) }
    fn age(&self) -> Option<i64> { Some(0) }
}

/// A change of the library: on this device's disk when it returns, and shown. It goes to the family behind
/// that (`send`), now or when they can be reached; no network is asked here.
pub(crate) fn change<T>(device: &Device, space: &str, lib: &RwLock<Music>, f: impl FnOnce(&mut Music, &dyn Blobs) -> Result<T, String>) -> Result<T, String> {
    let (position, me) = stands_now(device, space, lib)?;
    let out = {
        let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
        m.set_standing(position, me, now() as i64);
        let (before, new) = (m.before(), Written::default());
        // the library's own file is written after the list: ended in between, the change is taken from there
        m.hold_saves();
        let made = f(&mut m, &new).and_then(|v| {
            let new = new.0.into_inner().unwrap_or_else(|e| e.into_inner());
            late_changed(device, space, |l| for (name, text) in new {
                l.n += 1;
                let old = l.waits.remove(&name).unwrap_or_else(|| Wait { was: before.of(&name), ..Default::default() });
                l.waits.insert(name, Wait { n: l.n, text, ..old });
            }).map(|()| v)
        });
        let made = match made { Ok(v) => { if let Err(e) = m.release_saves() { eprintln!("music: a change of a family's library is in the list, its own file later: {e}"); } Ok(v) } Err(e) => { m.put_back(before)?; m.release_saves()?; Err(e) } };
        made?
    };
    send_soon(device, space);
    Ok(out)
}

/// What waits is in this device's view of the library, also after a restart
pub(crate) fn waiting_in(device: &Device, space: &str, m: &mut Music) {
    match late(device) {
        Ok(mut all) => for (name, w) in all.remove(space).unwrap_or_default().waits {
            for (name, text) in std::iter::once((&name, &w.text)).chain(&w.also) {
                if let Err(e) = m.take_late(name, text) { eprintln!("music: a change that waits is not shown: {e}"); }
            }
        },
        Err(e) => eprintln!("music: what waits to go to a family is not read: {e}"),
    }
}

fn send_soon(device: &Device, space: &str) {
    let space = space.to_string();
    // one waits its turn already, and takes this along
    let new = device.this_sitting().and_then(|s| s.memory(|m: &mut Mem| m.queued.insert(space.clone())));
    if new != Some(true) { return; }
    device.behind("music", move |s| if let Err(e) = send(s.device(), &space) { eprintln!("music: a family's change goes out later: {e}"); });
}
/// After an unlock and after each sync: what waits goes out.
pub(crate) fn send_all(device: &Device) {
    for (space, l) in late(device).unwrap_or_default() { if !l.waits.is_empty() { send_soon(device, &space); } }
}

/// What waits for this family, sent. An error: it waits on. Refused for good, it is taken back here and the
/// person told once.
pub(crate) fn send(device: &Device, space: &str) -> Result<(), String> {
    // one at a time; another that comes meanwhile finds its own change still in the list
    let one = device.this_sitting().and_then(|s| s.memory(|m: &mut Mem| m.sends.entry(space.into()).or_default().clone())).ok_or("Commonty is locked")?;
    let _one = one.lock().unwrap_or_else(|e| e.into_inner());
    device.this_sitting().and_then(|s| s.memory(|m: &mut Mem| m.queued.remove(space)));
    let mut waits: Vec<(String, Wait)> = late(device)?.remove(space).unwrap_or_default().waits.into_iter().collect();
    if waits.is_empty() { return Ok(()); }
    waits.sort_by_key(|(_, w)| w.n);
    let lib = crate::music::opened_in(device, space)?.lib;
    // a song with its files goes by itself, so that a large one does not hold up what came after; changes go together
    for part in waits.chunk_by(|a, b| a.1.files.is_empty() && b.1.files.is_empty()) {
        send_part(device, space, &lib, &part.iter().cloned().collect())?;
    }
    Ok(())
}

fn send_part(device: &Device, space: &str, lib: &RwLock<Music>, waits: &BTreeMap<String, Wait>) -> Result<(), String> {
    let key = device.read_copy()?.device_key();
    let run = |b: &InShared, record: &Record| {
        // what others changed first, so that none of it is undone
        take_in(lib, b, record)?;
        for f in waits.values().flat_map(|w| &w.files) {
            if b.with(|c| c.entries().iter().any(|e| e.name == *f)) { continue; }
            b.put_reader(f, &mut kept(device, space, f)?.open(f, key.clone())?.ok_or("a song that was added is no longer on this device")?)?;
        }
        {
            let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
            for (name, w) in waits {
                if !m.take_late(name, &w.text)? { continue; }
                for (name, text) in &w.also { m.take_late(name, text)?; m.send_late(b, name, text)?; }
                m.send_late(b, name, &w.text)?;
            }
        }
        b.commit()
    };
    #[cfg(test)]
    if let Some(e) = tests::FAILS.with(|f| f.borrow_mut().take()) { return answered(device, space, lib, waits, Err(e)); }
    // it may have arrived with only the answer lost: made again it is the same
    let mut done = session(device, space, lib, true, run);
    for tries in 1..TRIES {
        // somebody else's turn at the library in between: read again, and once more
        if done.as_ref().err().is_none_or(|e| away::for_now(e)) { break; }
        std::thread::sleep(std::time::Duration::from_millis(200 * tries));
        done = session(device, space, lib, true, run);
    }
    answered(device, space, lib, waits, done)
}

/// What became of `waits`
fn answered(device: &Device, space: &str, lib: &RwLock<Music>, waits: &BTreeMap<String, Wait>, done: Result<(), String>) -> Result<(), String> {
    let gone = |l: &mut Late| for (name, w) in waits {
        match l.waits.get_mut(name) {
            Some(now) if now.n == w.n => { l.waits.remove(name); }
            // changed again while this went out: that change waits, of the song as the family has it by now
            Some(now) => (now.was, now.also, now.files) = (Some(w.text.clone()), BTreeMap::new(), Vec::new()),
            None => {}
        }
    };
    let Err(e) = done else {
        late_changed(device, space, |l| { gone(l); l.full = None; })?;
        waits.values().for_each(|w| let_go(device, space, &w.files));
        device.tell_page("music");
        return Ok(());
    };
    // nobody answered, or the keys are on their way: it waits
    if away::for_now(&e) { return Err(e); }
    // only the record says that they may not: whatever else it is, nothing is thrown away for it
    if may_write(device, space) == Ok(false) {
        let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
        // those made since too: they would be refused as these are
        let all = late_changed(device, space, |l| {
            let all = std::mem::take(&mut l.waits);
            l.refused.extend(all.iter().map(|(name, w)| said(name, w)));
            let over = l.refused.len().saturating_sub(REFUSED_MOST);
            l.refused.drain(..over);
            l.full = None;
            all
        })?;
        for (name, w) in &all {
            for name in w.also.keys() { m.undo_late(name, None)?; }
            m.undo_late(name, w.was.as_deref())?;
            let_go(device, space, &w.files);
        }
        drop(m);
        device.tell_page("music");
        return Ok(());
    }
    if ["shared manifest is full", "too many files", "no room on the boxes"].iter().any(|x| e.contains(x)) {
        late_changed(device, space, |l| if l.full.is_none() { l.full = Some(true); })?;
        device.tell_page("music");
    }
    Err(e)
}

// the song and what was to happen to it, for the person
fn said(name: &str, w: &Wait) -> Refused {
    let read = |t: &str| serde_json::from_str::<commonty_music_store::Entry>(t).ok();
    let (new, was) = (read(&w.text), w.was.as_deref().and_then(read));
    let what = match (&new, was.as_ref().is_some_and(|e| e.trashed.is_some())) {
        _ if name.starts_with("music/gone/") => "empty",
        _ if w.was.is_none() => "add",
        (Some(e), false) if e.trashed.is_some() => "trash",
        (Some(e), true) if e.trashed.is_none() => "restore",
        _ => "edit",
    };
    Refused { song: new.and_then(|e| e.track.tags().title).unwrap_or_default(), what: what.into() }
}

/// What will not go out, or has no room there, for the page: until the person has seen it. Of every family:
/// one they were taken off is no longer there to be looked at.
pub(crate) fn not_sent(device: &Device) -> Value {
    let all = late(device).unwrap_or_default();
    json!({ "refused": all.values().flat_map(|l| &l.refused).collect::<Vec<_>>(), "full": all.values().any(|l| l.full == Some(true)) })
}
pub(crate) fn seen(device: &Device) -> Result<(), String> {
    for space in late(device)?.into_keys() { late_changed(device, &space, |l| { l.refused.clear(); l.full = l.full.map(|_| false); })?; }
    Ok(())
}

/// Whether the access record lets the person change the library, read now.
fn may_write(device: &Device, space: &str) -> Result<bool, String> {
    let (users, account, id) = (device.users()?, device.account_key()?, hex32(space)?);
    let key = device.with_client(|c| Ok(c.device_key()))?;
    let way = commonty_app_device::signin::Speak(key.as_ref());
    // taken off it, they are not given the record any more: it is not among theirs
    if !users.access_mine(&account, &way, now())?.iter().any(|l| l.record == id) { return Ok(false); }
    let a = users.access_read(&id, &account, &way)?.access;
    Ok(allows(&a, &account, &Where::Thing(MUSIC, hex32(&family_thing(&id))?), There::Write))
}

// the files of songs added here, until the family's boxes have them: a folder for each kind, as a song and its
// small copy have one name (docs/design/music.md, Names)
fn kept(device: &Device, space: &str, name: &str) -> Result<KeptFiles, String> {
    let kind = ["o", "c", "art"].into_iter().find(|k| name.strip_prefix("music/").and_then(|n| n.strip_prefix(k)).is_some_and(|n| n.starts_with('/'))).ok_or("not a file of a song")?;
    Ok(KeptFiles { app: "music", dir: device.dir.join("music").join("out").join(space).join(kind), id: |n| n.rsplit_once('/').map(|p| p.1.to_string()) })
}
fn let_go(device: &Device, space: &str, files: &[String]) {
    for f in files { if let Some(at) = kept(device, space, f).ok().and_then(|k| k.at(f)) { if let Err(e) = std::fs::remove_file(at) { eprintln!("music: a song's file is still on this device: {e}"); } } }
}
/// Part of a file that is kept here still; None: it is not
fn from_kept(device: &Device, space: &str, name: &str, offset: u64, len: u64) -> Result<Option<Vec<u8>>, String> {
    let Ok(k) = kept(device, space, name) else { return Ok(None) };
    if k.at(name).is_none() { return Ok(None); }
    k.range(name, device.read_copy()?.device_key(), offset, len)
}

/// What an add writes: its files kept on this device, its texts held for the list.
struct Adding<'d> { d: &'d Device, space: &'d str, texts: Written, files: Mutex<Vec<String>> }
impl Blobs for Adding<'_> {
    fn get(&self, _: &str) -> Result<Vec<u8>, String> { Err("not read here".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if kept(self.d, self.space, name).is_ok() { self.put_reader(name, &mut &*bytes) } else { self.texts.put(name, bytes) }
    }
    fn delete(&self, _: &str) -> Result<(), String> { Err("not deleted from here".into()) }
    fn list(&self, _: &str) -> Result<Vec<(String, String)>, String> { Err("not read here".into()) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        declared("music", name)?;
        kept(self.d, self.space, name)?.keep(&self.d.read_copy()?.device_key().seal_public(), name, r)?;
        self.files.lock().unwrap_or_else(|e| e.into_inner()).push(name.into());
        Ok(())
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        from_kept(self.d, self.space, name, offset, len)?.ok_or_else(|| "not here".into())
    }
}

/// One file into it, none where it is a song of it already: on this device, whole and shown, when it returns, with
/// the library free for the screens meanwhile. It goes to the family's boxes behind that, as a change does.
pub(crate) fn add(device: &Device, space: &str, lib: &RwLock<Music>, song: &commonty_shared_take::picked::Picked, now: i64) -> Result<Option<String>, String> {
    let (position, me) = stands_now(device, space, lib)?;
    lib.write().unwrap_or_else(|e| e.into_inner()).set_standing(position, me, now);
    let b = Adding { d: device, space, texts: Default::default(), files: Default::default() };
    let added = crate::music::store_one(lib, &b, song, now);
    let files = b.files.into_inner().unwrap_or_else(|e| e.into_inner());
    let kept = added.and_then(|a| {
        let Some(a) = a else { return Ok(None) };
        let (name, mut also) = (a.name()?, b.texts.0.into_inner().unwrap_or_else(|e| e.into_inner()));
        let text = also.remove(&name).ok_or("a song with no entry")?;
        late_changed(device, space, |l| {
            l.n += 1;
            l.waits.insert(name, Wait { n: l.n, text, was: None, also, files: files.clone() });
        })?;
        // it waits in the list from here on: shown from there at the latest after the next unlock
        let id = a.id().to_string();
        if let Err(e) = lib.write().unwrap_or_else(|e| e.into_inner()).added(a) { eprintln!("music: a song added is in the list, the library's own file later: {e}"); }
        Ok(Some(id))
    });
    match &kept {
        Ok(Some(_)) => send_soon(device, space),
        Ok(None) => {}
        Err(_) => let_go(device, space, &files),
    }
    kept
}

fn take_in(lib: &RwLock<Music>, b: &InShared, record: &Record) -> Result<(), String> {
    let from = lib.read().unwrap_or_else(|e| e.into_inner()).snapshot();
    let got = Music::fetch(from, b, &Mine(&Nothing))?;
    let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
    record.fold(&m.positions(&got));
    m.apply(got, &|w, p| record.stood(w, p), now() as i64).map(|_| ())
}

/// What the others changed, taken in; what an owner emptied from Trash long enough ago is freed.
pub(crate) fn refresh(device: &Device, space: &str, lib: &RwLock<Music>) -> Result<(), String> {
    let at = now() as i64;
    session(device, space, lib, false, |b, record| {
        take_in(lib, b, record)
    })?;
    if !lib.read().unwrap_or_else(|e| e.into_inner()).emptied_due(at) { return Ok(()); }
    session(device, space, lib, true, |b, record| {
        let (before, out) = {
            let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
            (m.before(), m.finish_emptied(b, &Mine(&Nothing), at, &|w, p| record.stood(w, p)))
        };
        let out = out.and_then(|_| b.commit());
        if out.is_err() { lib.write().unwrap_or_else(|e| e.into_inner()).put_back(before)?; }
        out
    })
}

/// What the person may do there, asked of the record.
pub(crate) fn rights(device: &Device, space: &str) -> Result<Value, String> {
    let (users, account, id) = (device.users()?, device.account_key()?, hex32(space)?);
    let key = device.with_client(|c| Ok(c.device_key()))?;
    let a = users.access_read(&id, &account, &commonty_app_device::signin::Speak(key.as_ref()))?.access;
    let at = Where::Thing(MUSIC, hex32(&family_thing(&id))?);
    let ready = a.keys.iter().any(|k| same_where(&k.at, &Where::Service(MUSIC)));
    let write = allows(&a, &account, &at, There::Write);
    let starts = !ready && allows(&a, &account, &Where::Service(MUSIC), There::Write) && device.takes_kind(&id, MUSIC)?;
    let v = json!({ "shared": true, "ready": ready, "read": allows(&a, &account, &at, There::Read), "write": ready && write,
        "empties": ready && allows(&a, &account, &at, There::Owner), "canSetUp": starts });
    device.this_sitting().and_then(|s| s.memory(|m: &mut Mem| m.rights.insert(space.into(), v.clone())));
    Ok(v)
}

/// The same as last asked, for a screen that does not wait.
pub(crate) fn rights_held(device: &Device, space: &str) -> Value {
    if space == ME { return json!({ "shared": false, "ready": true, "read": true, "write": true, "empties": true }); }
    device.this_sitting().and_then(|s| s.memory(|m: &mut Mem| m.rights.get(space).cloned())).flatten()
        .unwrap_or_else(|| {
            // not asked since the unlock, as with no network: as the record said when it was last read
            let me = stands(device, space).map(|(_, s)| s);
            let rung = me.ok().filter(|s| s.role.is_some_and(|r| r != Role::Guest)).and_then(|s| s.rung);
            json!({ "shared": true, "ready": true, "read": true, "write": rung >= Some(Rung::Write), "empties": rung == Some(Rung::Owner) })
        })
}

/// The library started: its keys made, by someone who may add to it.
pub(crate) fn start(device: &Device, space: &str) -> Result<(), String> {
    use commonty_app_org::prelude::*;
    if rights(device, space)?["canSetUp"] != true { return Err("this library cannot be started yet".into()); }
    device.org(&commonty_app_core::org::Org::Open { id: space.into(), service: KIND.into() }).map(|_| ())
}

#[cfg(test)]
pub(crate) mod tests {
    // what the next sending on this thread ends with, instead of being tried
    thread_local! { pub(crate) static FAILS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }
}
