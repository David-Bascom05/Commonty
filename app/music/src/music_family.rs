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
use commonty_app_device::device::{now, Device};
use commonty_app_device::shared::MUSIC;
use commonty_app_device::sitting::OfSitting;
use commonty_music_core::access::Rung;
use commonty_music_core::rights::{Holders, Rights, Role, Standing};
use commonty_music_store::{family_thing, Blobs, Mine, Music, KIND};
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
        let changes = users.access_held().into_iter().find(|(k, _)| *k == id).map(|(_, c)| c).ok_or("that organisation's record is not read yet")?;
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
        let s = self.d.this_sitting().ok_or("Commonty is locked")?;
        let k = (self.space.to_string(), name.to_string());
        let held = s.memory(|m: &mut Mem| m.files.get(&k).cloned()).ok_or("Commonty is locked")?;
        let f = match held {
            Some(f) => f,
            None => {
                let f = Arc::new(self.d.with_shared(family(self.space)?, false, |c| c.range_file(name))?);
                s.memory(|m: &mut Mem| m.files.insert(k, f.clone()));
                f
            }
        };
        f.read_range(offset, len)
    }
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

/// One session of a family's library, which then knows where the person stands.
fn session<T>(device: &Device, space: &str, lib: &RwLock<Music>, writing: bool, f: impl FnOnce(&InShared, &Record) -> Result<T, String>) -> Result<T, String> {
    let account = device.account_key()?;
    device.with_shared(family(space)?, writing, |content| {
        // just read again by the shared part
        let record = Record::held(device, space)?;
        lib.write().unwrap_or_else(|e| e.into_inner()).set_standing(record.position(), record.me(&account), now() as i64);
        f(&InShared { c: Mutex::new(content), waiting: Default::default(), record: &record }, &record)
    })
}

/// A change of the library: made here and stored, or neither.
pub(crate) fn change<T>(device: &Device, space: &str, lib: &RwLock<Music>, f: impl FnOnce(&mut Music, &dyn Blobs) -> Result<T, String>) -> Result<T, String> {
    session(device, space, lib, true, |b, _| {
        let (before, out) = {
            let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
            (m.before(), f(&mut m, b))
        };
        kept(lib, before, out.and_then(|v| b.commit().map(|()| v)))
    })
}
fn kept<T>(lib: &RwLock<Music>, before: commonty_music_store::Before, out: Result<T, String>) -> Result<T, String> {
    if out.is_err() { lib.write().unwrap_or_else(|e| e.into_inner()).put_back(before)?; }
    out
}

/// One file into it, none where it is a song of it already, its bytes stored with the library free for the screens.
pub(crate) fn add(device: &Device, space: &str, lib: &RwLock<Music>, song: &commonty_shared_take::picked::Picked, now: i64) -> Result<Option<String>, String> {
    session(device, space, lib, true, |b, _| {
        let Some(added) = crate::music::store_one(lib, b, song, now)? else { return Ok(None) };
        b.commit()?;
        lib.write().unwrap_or_else(|e| e.into_inner()).added(added).map(Some)
    })
}

/// What the others changed, taken in; what an owner emptied from Trash long enough ago is freed.
pub(crate) fn refresh(device: &Device, space: &str, lib: &RwLock<Music>) -> Result<(), String> {
    let at = now() as i64;
    session(device, space, lib, false, |b, record| {
        let from = lib.read().unwrap_or_else(|e| e.into_inner()).snapshot();
        let got = Music::fetch(from, b, &Mine(&Nothing))?;
        let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
        record.fold(&m.positions(&got));
        m.apply(got, &|w, p| record.stood(w, p), at).map(|_| ())
    })?;
    if !lib.read().unwrap_or_else(|e| e.into_inner()).emptied_due(at) { return Ok(()); }
    session(device, space, lib, true, |b, record| {
        let (before, out) = {
            let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
            (m.before(), m.finish_emptied(b, &Mine(&Nothing), at, &|w, p| record.stood(w, p)))
        };
        kept(lib, before, out.and_then(|_| b.commit()))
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
        .unwrap_or_else(|| json!({ "shared": true, "ready": true, "read": true, "write": false, "empties": false }))
}

/// The library started: its keys made, by someone who may add to it.
pub(crate) fn start(device: &Device, space: &str) -> Result<(), String> {
    use commonty_app_org::prelude::*;
    if rights(device, space)?["canSetUp"] != true { return Err("this library cannot be started yet".into()); }
    device.org(&commonty_app_core::org::Org::Open { id: space.into(), service: KIND.into() }).map(|_| ())
}
