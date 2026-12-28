//! A phone's new photos while Commonty is locked (docs/design/add-key.md). At
//! an unlock the phone keeps what a locked one needs under a key of its own
//! (`Keys`): the backup's settings, what was sent, an add key and its grant,
//! and where the boxes are. A run while locked reads the gallery and sends
//! what is new, sealed, to those boxes; it has no way to the account's keys,
//! its catalog or any of its files. The next unlock looks at what became of
//! each file: filed into the library by any device, waiting for that, or lost
//! and to be sent again.
use crate::photos::used_here;
use crate::photos_phone::{camera, change, read, waits, Listed, Phone, Settings, SENT, SETTINGS};
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::adding::{Relays, Way};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_shared_take::watched::{Watched, SETTLED};
use commonty_storage::client::filing::{Done, Waiting};
use commonty_storage::dropped::About;
use commonty_storage::keys::{Key, KeySigner};
use commonty_storage::kept;
use commonty_storage::sending::{DropBox, Sent, Upload};
use commonty_storage_net::relay_gate::adder_token;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The phone's own key, which works also while Commonty is locked
pub trait Keys {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String>;
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String>;
}

/// The boxes to send to: whose space, with which add key, and each box's
/// place and address; and our relays, with what lets the add key in there
pub struct To<'a> {
    pub owner: Key,
    pub adder: &'a SigningKey,
    pub boxes: &'a [(u64, String)],
    pub relays: &'a Relays,
    pub shows: &'a str,
}
pub type Reach<'a> = dyn Fn(&To) -> Vec<(u64, Box<dyn DropBox>)> + 'a;

const STATE: &str = "state";
/// A new grant at an unlock once the last is so old
const DAY: u64 = 86_400;
/// So long an upload may wait to be filed in before the phone looks whether
/// any box still has it whole
const WEEK: u64 = 7 * DAY;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    // the add key's secret half, and the number of its last grant
    adder: [u8; 32],
    number: u64,
    // when its last grant ends
    ends: u64,
    may: Option<May>,
    set: Settings,
    known: Watched,
    // by the item's name, in hex
    files: BTreeMap<String, Its>,
}

// where a locked phone may send, and what it seals to
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct May {
    owner: Key,
    gen: u64,
    ends: u64,
    made: u64,
    inbox: Key,
    boxes: Vec<(u64, String)>,
    // ways to a box from away: our relays, and what they are shown
    relays: Relays,
    shows: String,
}

// a file sent, or on its way
#[derive(Clone, Serialize, Deserialize)]
struct Its {
    path: PathBuf,
    size: u64,
    modified: i64,
    sha: String,
    // at the boxes, whole
    sent: bool,
    // when an unlocked phone first found it there and not filed in
    waits: Option<u64>,
}
impl Its {
    fn is(&self, l: &Listed) -> bool {
        self.path == l.folder.join(&l.name) && Some(self.size) == l.size && self.modified == l.modified
    }
}

struct Place<'a> { dir: PathBuf, keys: &'a dyn Keys }
impl Place<'_> {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        match kept::read(&self.dir.join(name)).map_err(|e| e.to_string())? {
            Some(b) => self.keys.open(&b).map(Some),
            None => Ok(None),
        }
    }
    fn put(&self, name: &str, plain: &[u8]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        kept::write(&self.dir.join(name), &self.keys.seal(plain)?).map_err(|e| e.to_string())
    }
    fn state(&self) -> Result<Option<Kept>, String> {
        let Some(b) = self.get(STATE)? else { return Ok(None) };
        serde_json::from_slice(&b).map(Some).map_err(|e| format!("what this phone keeps to send while locked does not read: {e}"))
    }
    fn keep(&self, k: &Kept) -> Result<(), String> { self.put(STATE, &serde_json::to_vec(k).map_err(|e| e.to_string())?) }
    // the record of one upload, gone once nothing more is to be sent of it
    fn done_with(&self, id: &str) {
        match std::fs::remove_file(self.dir.join(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("photos: an upload's record is left on the phone: {e}"),
            _ => {}
        }
    }
}
fn place<'a>(dir: &Path, keys: &'a dyn Keys) -> Place<'a> { Place { dir: dir.join("photos").join("locked"), keys } }

/// How a run ended
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum After {
    /// everything there is to send is sent
    Done,
    /// stopped, or no box took more: the rest goes at a later run
    Left,
    /// nothing is set up to send with, until the next unlock
    Nothing,
}

/// A run over the network, on a transport of its own that is closed at its end
pub fn send(dir: &Path, keys: &dyn Keys, phone: &dyn Phone, now: u64, going: &dyn Fn() -> bool) -> Result<After, String> {
    let way = OnceCell::new();
    let reach = |to: &To| match Way::open(to.adder, to.boxes, to.relays, to.shows) {
        Ok(w) => way.get_or_init(|| w).boxes(&to.owner, to.boxes),
        Err(e) => { eprintln!("photos: no way to the boxes: {e}"); vec![] }
    };
    run(dir, keys, phone, &reach, now, going)
}

/// This device's backup and its run while locked, which may be in a process of
/// its own: one at a time. None while the other goes on, unless it is waited for.
pub(crate) fn turn(dir: &Path, wait: bool) -> Result<Option<std::fs::File>, String> {
    use commonty_storage::boxes::{exclusive_file_lock, try_exclusive_file_lock};
    let dir = dir.join("photos");
    let open = || {
        std::fs::create_dir_all(&dir)?;
        let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("locked.turn"))?;
        if wait { exclusive_file_lock(f).map(Some) } else { try_exclusive_file_lock(f) }
    };
    open().map_err(|e: std::io::Error| format!("the turn to send photos: {e}"))
}

/// One run of a locked phone, as far as `going` lets it: first what was begun,
/// then what is new in the chosen folders. `dir` is the app's own folder.
pub fn run(dir: &Path, keys: &dyn Keys, phone: &dyn Phone, reach: &Reach, now: u64, going: &dyn Fn() -> bool) -> Result<After, String> {
    let Some(_turn) = turn(dir, false)? else { return Ok(After::Left) };
    let at = place(dir, keys);
    let Some(mut k) = at.state()? else { return Ok(After::Nothing) };
    let Some(may) = k.may.clone().filter(|m| now < m.ends) else { return Ok(After::Nothing) };
    if !k.set.on { return Ok(After::Nothing); }
    let is = phone.now()?;
    let ready = |set: &Settings| going() && phone.now().is_ok_and(|n| n.allowed != "none" && waits(set, &n).is_none());
    if !ready(&k.set) { return Ok(After::Left); }
    let adder = SigningKey::from_bytes(&k.adder);
    let boxes = reach(&To { owner: may.owner, adder: &adder, boxes: &may.boxes, relays: &may.relays, shows: &may.shows });
    if boxes.is_empty() { return Ok(After::Left); }
    let boxes: Vec<(u64, &dyn DropBox)> = boxes.iter().map(|(p, b)| (*p, b.as_ref())).collect();
    let listed = phone.list()?;
    let one = |k: &mut Kept, id: &str, mut u: Upload, l: &Listed| -> Result<bool, String> {
        let (set, had) = (k.set.clone(), u.held());
        let mut file = phone.open(&l.uri)().map_err(|e| e.to_string())?;
        let mut keep = |u: &Upload| {
            at.put(id, &u.encode()).map_err(commonty_storage::Error::Refused)?;
            Ok(ready(&set))
        };
        let sent = u.go(&adder, (may.gen, &may.inbox), &mut file, &boxes, now, &mut keep).map_err(|e| e.to_string())?;
        match sent {
            Sent::All => {
                // with one box to use its key stays, for a second one
                if !u.opens() { at.done_with(id); }
                if let Some(f) = k.files.get_mut(id).filter(|f| !f.sent) {
                    f.sent = true;
                    at.keep(k)?;
                }
            }
            // left as not sent: the unlock gives it up, and the file is new again
            Sent::Changed => at.done_with(id),
            // no box took anything: none has room, or none is there
            Sent::Going if u.held() == had => return Ok(false),
            Sent::Going => {}
        }
        Ok(ready(&set))
    };
    for (id, its) in k.files.clone() {
        let Some(l) = listed.iter().find(|l| its.is(l)) else { continue };
        let Some(b) = at.get(&id)? else { continue };
        let u = Upload::decode(&b).map_err(|e| e.to_string())?;
        if !one(&mut k, &id, u, l)? { return Ok(After::Left); }
    }
    for l in &listed {
        let Some(size) = l.size else { continue };
        // a folder never seen while unlocked: the camera's alone
        let chosen = if k.known.folders().contains(&l.folder) { !k.set.off.contains(&l.folder) } else { camera(&l.folder) };
        let settled = is.whole || (now as i64).saturating_sub(l.modified) >= SETTLED;
        let path = l.folder.join(&l.name);
        if !chosen || !settled || k.known.has(&path, size, l.modified) || k.files.values().any(|f| f.is(l)) { continue; }
        let about = About { name: l.name.clone(), kind: String::new(), folder: l.folder.to_string_lossy().into_owned(), time: u64::try_from(l.modified).unwrap_or(0) };
        // one that does not open, or is too large to go this way, waits for the unlock
        let Ok(file) = phone.open(&l.uri)() else { continue };
        let Ok(u) = Upload::begin(about, file) else { continue };
        let id = hex::encode(u.id());
        // both kept before anything of it is sent
        at.put(&id, &u.encode())?;
        k.files.insert(id.clone(), Its { path, size, modified: l.modified, sha: hex::encode(u.sha256()), sent: false, waits: None });
        at.keep(&k)?;
        if !one(&mut k, &id, u, l)? { return Ok(After::Left); }
    }
    Ok(After::Done)
}

/// The files that wait to be filed in: the backup of an unlocked phone leaves
/// them alone, else a photo deleted meanwhile could come back
#[derive(Clone, Default)]
pub(crate) struct Pending(pub(crate) BTreeSet<(PathBuf, u64, i64)>);
impl OfSitting for Pending {
    const APP: &'static str = "photos";
}

pub trait PhotosLockedExt {
    /// Before each pass of the unlocked backup, which has the `turn`. False when what the phone
    /// sent while locked is not known, and no pass may follow.
    fn phone_locked_settle(&self, keys: &dyn Keys, now: u64) -> bool;
}

impl PhotosLockedExt for Device {
    fn phone_locked_settle(&self, keys: &dyn Keys, now: u64) -> bool {
        if self.photos_unlocked().is_err() || !used_here(self) { return false; }
        let Some(sitting) = self.this_sitting() else { return false };
        let at = place(&self.dir, keys);
        let mut k = match at.state() {
            Ok(k) => k.unwrap_or_default(),
            // the phone's key is gone, or the file is damaged. What was sent is
            // filed in all the same, and a new add key is made
            Err(e) => { eprintln!("photos: sending while locked begins anew: {e}"); Kept::default() }
        };
        if pending(&sitting, &k).is_none() { return false; }
        if let Err(e) = settle(self, &sitting, &at, &mut k, now) { eprintln!("photos: sending while locked is not set up yet: {e}"); }
        pending(&sitting, &k).is_some()
    }
}

/// What the unlocked phone has sent, as it goes: a run right after a lock
/// sends none of it again. The caller has the `turn`.
pub(crate) fn noted(dir: &Path, keys: &dyn Keys, known: &Watched) -> Result<(), String> {
    let at = place(dir, keys);
    let Some(mut k) = at.state()? else { return Ok(()) };
    k.known.learn(known);
    at.keep(&k)
}

fn pending(sitting: &Sitting, k: &Kept) -> Option<()> {
    let files = k.files.values().map(|f| (f.path.clone(), f.size, f.modified)).collect();
    sitting.memory(|p: &mut Pending| p.0 = files)
}

fn settle(d: &Device, sitting: &Sitting, at: &Place, k: &mut Kept, now: u64) -> Result<(), String> {
    let set: Settings = read(d, SETTINGS)?;
    if k.adder == [0; 32] {
        if !set.on { return Ok(()); }
        k.adder = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
    }
    let adder = SigningKey::from_bytes(&k.adder).public();
    // first, so that a run after this goes by what is set now
    (k.set, k.known) = (set, read(d, SENT)?);
    if !k.set.on { k.may = None; }
    at.keep(k)?;
    let mut wait = Ok(());
    for id in k.files.keys().cloned().collect::<Vec<_>>() {
        if !sitting.now() { return Ok(()); }
        // one that can't be settled now holds back no other
        if let Err(e) = became(d, at, k, &adder, &id, now) { wait = Err(e); }
    }
    tidy(at, k);
    if k.set.on { grant(d, at, k, &adder, now)?; }
    wait
}

// what became of a file sent, or half sent, while locked
fn became(d: &Device, at: &Place, k: &mut Kept, adder: &Key, id: &str, now: u64) -> Result<(), String> {
    let Some(its) = k.files.get(id).cloned() else { return Ok(()) };
    let item: [u8; 16] = hex::decode(id).ok().and_then(|b| b.try_into().ok()).ok_or("an odd upload's name")?;
    let on_list = || d.with_client(|c| c.filed(adder).map(|f| f.items.get(&item).copied()).map_err(|e| e.to_string()));
    match on_list()? {
        // whether the photo is still in the library does not matter
        Some(Done::In) => return forget(d, at, k, id, true),
        Some(Done::GivenUp) => {}
        None if its.sent => {
            let since = *k.files.get_mut(id).and_then(|f| f.waits.get_or_insert(now).into()).ok_or("gone")?;
            if its.waits.is_none() { at.keep(k)?; }
            if now.saturating_sub(since) < WEEK { return Ok(()); }
            d.sync_now().ok_or("another sync is under way")??;
            let drops = d.with_client(|c| Ok(c.drops()))?;
            let there = drops.waiting().into_iter().find(|w| w.adder == *adder && w.item == item);
            if there.is_some_and(|w| whole(d, &w)) {
                if let Some(f) = k.files.get_mut(id) { f.waits = Some(now); }
                return at.keep(k);
            }
        }
        // half sent: the unlocked phone sends the file itself
        None => {}
    }
    // given up: its name on the list, the list at the boxes, and looked at
    // once more, as a device may have filed it in meanwhile. Only then is the
    // file new again
    d.by("photos").with_client_mut_bg(|c| c.note_given_up(adder, k.ends, item).map(|_| ()).map_err(|e| d.write_failed(e)))?;
    d.sync_now().ok_or("another sync is under way")??;
    if d.with_client(|c| c.may_clear(adder, &item).map_err(|e| e.to_string()))?.is_none() { return Ok(()); }
    let filed = on_list()? == Some(Done::In);
    forget(d, at, k, id, filed)
}

fn whole(d: &Device, w: &Waiting) -> bool {
    let Ok(drops) = d.with_client(|c| Ok(c.drops())) else { return false };
    let headers = drops.headers(w);
    d.with_client(|c| c.open_upload(w, &headers).map_err(|e| e.to_string())).is_ok_and(|h| drops.read(&h, &mut |_| Ok(())).is_ok())
}

// `filed`: it counts as backed up from here on, also when its photo was
// deleted since; else the file is new again
fn forget(d: &Device, at: &Place, k: &mut Kept, id: &str, filed: bool) -> Result<(), String> {
    let Some(f) = k.files.get(id).cloned() else { return Ok(()) };
    if filed { k.known = change(d, SENT, |w: &mut Watched| w.note(f.path, f.size, f.modified, f.sha))?; }
    k.files.remove(id);
    at.keep(k)?;
    at.done_with(id);
    Ok(())
}

// records of uploads that the state does not name: a stop between the two
fn tidy(at: &Place, k: &Kept) {
    let all = match std::fs::read_dir(&at.dir) {
        Ok(all) => all,
        Err(e) => return eprintln!("photos: the records of uploads are not looked through: {e}"),
    };
    for e in all.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.len() == 32 && !k.files.contains_key(&name) { at.done_with(&name); }
    }
}

fn grant(d: &Device, at: &Place, k: &mut Kept, adder: &Key, now: u64) -> Result<(), String> {
    // where the relays are may be learned later than the grant was made
    let relays = d.net.relays();
    if relays != Relays::default() {
        if let Some(m) = k.may.as_mut().filter(|m| m.relays != relays) {
            m.relays = relays.clone();
            at.keep(k)?;
        }
    }
    let (granting, gen, boxes, chain) = d.with_client(|c| {
        let boxes: BTreeMap<u64, String> = c.cat.boxes.iter().map(|b| (b.place, b.path.clone())).collect();
        Ok((c.granting(), c.ring().current().0, boxes, c.account().encode()))
    })?;
    // a box taken off the account, or reached another way since
    let same = |m: &May| m.boxes.iter().all(|(p, at)| boxes.get(p) == Some(at));
    if k.may.as_ref().is_some_and(|m| m.gen == gen && now.saturating_sub(m.made) < DAY && same(m)) { return Ok(()); }
    let g = granting.next(adder, k.number, now).map_err(|e| e.to_string())?;
    // remembered before any box has it
    (k.number, k.ends) = (g.grant.number, k.ends.max(g.grant.ends));
    at.keep(k)?;
    let took = granting.put(&g);
    let to: Vec<(u64, String)> = g.places.iter().filter(|p| took.contains(p)).filter_map(|p| Some((*p, boxes.get(p)?.clone()))).collect();
    if to.is_empty() { return Err("no box took the grant".into()); }
    k.may = Some(May { owner: g.grant.owner, gen: g.grant.gen, ends: g.grant.ends, made: now, inbox: g.inbox, boxes: to, relays, shows: adder_token(&chain, &g.signed) });
    at.keep(k)
}
