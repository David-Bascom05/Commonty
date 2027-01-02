//! A phone's new photos while Commonty is locked (docs/design/add-key.md). At
//! an unlock the phone keeps what a locked one needs under a key of its own
//! (`Keys`): the backup's settings, what was sent, an add key and its grant,
//! and where the boxes are. A run while locked reads the gallery and sends
//! what is new, sealed, to those boxes; it has no way to the account's keys,
//! its catalog or any of its files. The next unlock looks at what became of
//! each file: filed into the library by any device, waiting for that, or lost
//! and to be sent again.
use crate::photos::used_here;
use crate::photos_phone::{change, read, waits, Listed, Phone, Plan, Settings, SENT, SETTINGS};
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::adding::{Relays, Way};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_shared_take::watched::{Watched, SETTLED};
use commonty_storage::client::filing::{Done, Waiting};
use commonty_storage::dropped::About;
use commonty_storage::keys::{Key, KeySigner};
use commonty_storage::{crypto, kept};
use commonty_storage::sending::{DropBox, Sent, Upload};
use commonty_storage_net::relay_gate::adder_token;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, OnceCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The phone's own key, which works also while Commonty is locked. `name`
/// is the record's: one does not open as another
pub trait Keys {
    fn seal(&self, name: &str, plain: &[u8]) -> Result<Vec<u8>, String>;
    fn open(&self, name: &str, sealed: &[u8]) -> Result<Vec<u8>, String>;
}

/// A random key, which the phone keeps under its Keystore's (photos_phone.rs)
pub struct Sealing(pub Zeroizing<[u8; 32]>);
impl Sealing {
    fn bound(name: &str) -> Vec<u8> { [b"commonty photos locked v1 ", name.as_bytes()].concat() }
}
impl Keys for Sealing {
    fn seal(&self, name: &str, plain: &[u8]) -> Result<Vec<u8>, String> { crypto::seal(&self.0, &Sealing::bound(name), plain).map_err(|e| e.to_string()) }
    fn open(&self, name: &str, sealed: &[u8]) -> Result<Vec<u8>, String> { crypto::open(&self.0, &Sealing::bound(name), sealed).map_err(|e| e.to_string()) }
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
// what was sent, kept apart: it is large, and only an unlocked phone writes it
const KNOWN: &str = "known";
// what the person chose (`Choice`); none while the backup is off
const CHOICE: &str = "choice";
/// A new grant at an unlock once the last is so old
const DAY: u64 = 86_400;
/// So long an upload may wait to be filed in before the phone looks whether
/// any box still has it whole
const WEEK: u64 = 7 * DAY;
/// A file with so many parts at a box goes on at the next run also across an
/// unlock; one with fewer the unlocked phone sends itself, from its beginning
const FAR: u64 = 8;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    // whose add key it is: made anew when the phone is set up again
    owner: Key,
    device: Key,
    // its secret half, and the number of its last grant
    adder: [u8; 32],
    number: u64,
    // when its last grant ends
    ends: u64,
    may: Option<May>,
    // large files given up while there was something to go on with, until they
    // are in Photos
    gave_up: Vec<GaveUp>,
}

/// A large file that a locked phone can't send, and that the open app does
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct GaveUp {
    pub(crate) path: PathBuf,
    size: u64,
    modified: i64,
    at: u64,
    pub(crate) why: Why,
}
impl GaveUp {
    pub(crate) fn named(&self) -> (PathBuf, u64, i64) { (self.path.clone(), self.size, self.modified) }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Why {
    /// the boxes have no room for what an add key puts down of it
    Room,
    /// no box took any of it for a week
    Away,
}

/// What a locked phone may send, and when: all of it in one write. A folder
/// that is not named here is not sent from, whatever else is known of it, the
/// camera's too. With no such record nothing is sent at all.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Choice {
    // the device it was chosen on, as the phone may be set up again
    device: Key,
    wifi: bool,
    charging: bool,
    folders: BTreeSet<PathBuf>,
}

/// One change of the choice at a time, from what the person set to the record
/// of it: the last one written is of the settings as they are last
static CHOOSING: std::sync::Mutex<()> = std::sync::Mutex::new(());

// no choice from here on, which a crash does not bring back. Where the record
// does not go, the phone's own key does, and its jobs: nothing opens it then
fn close(dir: &Path, phone: &dyn Phone) -> Result<(), String> {
    let at = dir.join("photos").join("locked");
    let gone = match std::fs::remove_file(at.join(CHOICE)) {
        Ok(()) => commonty_storage::boxes::sync_dir(&at),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    };
    gone.or_else(|e| {
        eprintln!("photos: the choice for a locked phone is not taken away, so its key is: {e}");
        phone.forget_key()?;
        phone.plan(&Plan::default())
    })
}

fn all_go(at: &Path) -> Result<(), String> {
    let all = match std::fs::read_dir(at) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let mut last = Ok(());
    for f in all.flatten() {
        if let Err(e) = std::fs::remove_file(f.path()) { last = Err(e.to_string()); }
    }
    last
}

// the choice as the settings are now; the caller holds CHOOSING
fn choose(d: &Device, phone: &dyn Phone) -> Result<(), String> {
    let new = || {
        // the folders first: one is known only after the settings say whether
        // it is chosen (photos_phone.rs, `gallery`)
        let sent: Watched = read(d, SENT)?;
        let set: Settings = read(d, SETTINGS)?;
        let folders = sent.folders().iter().filter(|f| !set.off.contains(*f)).cloned().collect();
        let device = d.with_client(|c| Ok(c.device_key().public()))?;
        Ok::<_, String>(set.on.then_some(Choice { device, wifi: set.wifi, charging: set.charging, folders }))
    };
    let write = || {
        let Some(new) = new()? else { return close(&d.dir, phone) };
        let Some(keys) = phone.keys()? else { return close(&d.dir, phone) };
        let at = place(&d.dir, keys);
        if at.choice().ok().flatten().as_ref() == Some(&new) { return Ok(()); }
        at.put(CHOICE, &serde_json::to_vec(&new).map_err(|e| e.to_string())?)
    };
    // an old one must not stay where the new one can't be kept
    write().or_else(|e| { close(&d.dir, phone)?; Err(e) })
}
/// The choice kept for a locked phone, as the settings are now
pub(crate) fn chosen(d: &Device, phone: &dyn Phone) -> Result<(), String> {
    let _one = CHOOSING.lock().unwrap_or_else(|e| e.into_inner());
    choose(d, phone)
}
/// The person sets the backup otherwise: when this is Ok, a locked phone goes
/// by it already, or sends nothing until the next look
pub(crate) fn chosen_anew(d: &Device, phone: &dyn Phone, set: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let _one = CHOOSING.lock().unwrap_or_else(|e| e.into_inner());
    close(&d.dir, phone)?;
    let set = set();
    if let Err(e) = choose(d, phone) { eprintln!("photos: nothing is sent while locked until the next look: {e}"); }
    set
}

/// Which files were sent, for a locked phone to ask of one in the gallery and
/// not to read: each a hash under a key of this record. It keeps those deleted
/// since too, as one that Android brings back out of its trash is not new, and
/// its photo may have been deleted for good
#[derive(Clone, PartialEq)]
struct Known { key: [u8; 32], all: HashSet<[u8; 16]> }
impl Known {
    fn new() -> Result<Known, String> { Ok(Known { key: crypto::random_bytes().map_err(|e| e.to_string())?, all: HashSet::new() }) }
    fn of(&self, path: &Path, size: u64, modified: i64) -> [u8; 16] {
        let mut h = blake3::Hasher::new_keyed(&self.key);
        h.update(&size.to_le_bytes()).update(&modified.to_le_bytes()).update(path.as_os_str().as_encoded_bytes());
        let mut out = [0; 16];
        h.finalize_xof().fill(&mut out);
        out
    }
    fn add(&mut self, w: &Watched) {
        let new: Vec<_> = w.files().map(|(p, size, modified)| self.of(p, size, modified)).collect();
        self.all.extend(new);
    }
    fn has(&self, path: &Path, size: u64, modified: i64) -> bool { self.all.contains(&self.of(path, size, modified)) }
    fn encode(&self) -> Vec<u8> { self.key.iter().chain(self.all.iter().flatten()).copied().collect() }
    fn decode(b: &[u8]) -> Option<Known> {
        let (key, all) = b.split_first_chunk::<32>()?;
        let all = all.chunks(16).map(|h| h.try_into().ok()).collect::<Option<_>>()?;
        Some(Known { key: *key, all })
    }
}

// by the item's name, in hex: a record each, so that one more file writes
// its own alone
type Files = BTreeMap<String, Its>;

// where a locked phone may send, and what it seals to
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct May {
    owner: Key,
    gen: u64,
    ends: u64,
    made: u64,
    inbox: Key,
    boxes: Vec<(u64, String)>,
    // the most that all it puts down may come to
    most: u64,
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
    // when a box last took some of it; none since there was no room for more
    further: Option<u64>,
    // how far it is (`Upload`); none once nothing more is to be sent of it
    #[serde(skip)]
    up: Option<Zeroizing<Vec<u8>>>,
}
impl Its {
    fn named(&self) -> (PathBuf, u64, i64) { (self.path.clone(), self.size, self.modified) }
    fn is(&self, l: &Listed) -> bool {
        self.path == l.folder.join(&l.name) && Some(self.size) == l.size && self.modified == l.modified
    }
}

struct Place<'a> { dir: PathBuf, keys: &'a dyn Keys }
impl Place<'_> {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        match kept::read(&self.dir.join(name)).map_err(|e| e.to_string())? {
            Some(b) => self.keys.open(name, &b).map(|b| Some(Zeroizing::new(b))),
            None => Ok(None),
        }
    }
    fn put(&self, name: &str, plain: &[u8]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        kept::write(&self.dir.join(name), &self.keys.seal(name, plain)?).map_err(|e| e.to_string())
    }
    fn json<T: for<'a> Deserialize<'a>>(&self, name: &str) -> Result<Option<T>, String> {
        let Some(b) = self.get(name)? else { return Ok(None) };
        serde_json::from_slice(&b).map(Some).map_err(|e| format!("what this phone keeps to send while locked does not read: {e}"))
    }
    fn state(&self) -> Result<Option<Kept>, String> { self.json(STATE) }
    fn keep(&self, k: &Kept) -> Result<(), String> { self.put(STATE, &Zeroizing::new(serde_json::to_vec(k).map_err(|e| e.to_string())?)) }
    fn choice(&self) -> Result<Option<Choice>, String> { self.json(CHOICE) }
    fn known(&self) -> Result<Known, String> {
        match self.get(KNOWN)? {
            Some(b) => Known::decode(&b).ok_or_else(|| "what this phone sent before does not read".into()),
            None => Known::new(),
        }
    }
    // these too; or `anew`, these and no other
    fn keep_known(&self, w: &Watched, anew: bool) -> Result<(), String> {
        let was = self.known();
        let mut k = match &was { Ok(k) => k.clone(), Err(_) if anew => Known::new()?, Err(e) => return Err(e.clone()) };
        if anew { k.all.clear(); }
        k.add(w);
        if was.is_ok_and(|w| w == k && self.dir.join(KNOWN).exists()) { return Ok(()); }
        self.put(KNOWN, &k.encode())
    }
    fn names(&self) -> Result<Vec<String>, String> {
        let all = match std::fs::read_dir(&self.dir) {
            Ok(all) => all,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(format!("the records of uploads are not looked through: {e}")),
        };
        let all = all.map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned())).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        Ok(all.into_iter().filter(|n| n.len() == 32).collect())
    }
    // the files sent or on their way; and the records that do not read, whose
    // files an unlocked phone finds new again
    fn files(&self) -> Result<(Files, Vec<String>), String> {
        let (mut files, mut bad) = (Files::new(), vec![]);
        for id in self.names()? {
            let Some(b) = kept::read(&self.dir.join(&id)).map_err(|e| e.to_string())? else { continue };
            match self.keys.open(&id, &b).ok().and_then(|b| its(&b)) {
                Some(f) => { files.insert(id, f); }
                None => bad.push(id),
            }
        }
        Ok((files, bad))
    }
    fn note(&self, id: &str, f: &Its) -> Result<(), String> {
        let about = serde_json::to_vec(f).map_err(|e| e.to_string())?;
        let mut all = Zeroizing::new(u32::try_from(about.len()).map_err(|e| e.to_string())?.to_le_bytes().to_vec());
        all.extend_from_slice(&about);
        all.extend_from_slice(f.up.as_ref().map_or(&[][..], |u| &u[..]));
        self.put(id, &all)
    }
    fn done_with(&self, id: &str) {
        match std::fs::remove_file(self.dir.join(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("photos: an upload's record is left on the phone: {e}"),
            _ => {}
        }
    }
}
// a record as `note` writes it: what the file is, then how far it is
fn its(b: &[u8]) -> Option<Its> {
    let (len, rest) = b.split_first_chunk::<4>()?;
    let (about, up) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    let mut f: Its = serde_json::from_slice(about).ok()?;
    f.up = (!up.is_empty()).then(|| Zeroizing::new(up.to_vec()));
    Some(f)
}
fn place<'a>(dir: &Path, keys: &'a dyn Keys) -> Place<'a> { Place { dir: dir.join("photos").join("locked"), keys } }

/// A run: when it is, and how long it may go on
pub struct Run<'a> {
    pub now: u64,
    /// Only files from before this, in seconds. A box sees when a file comes,
    /// and is not to see to the minute when a photo was taken: a run that did
    /// not wait its random while first takes none that is newer
    pub before: Option<i64>,
    /// Asked between two parts
    pub going: &'a dyn Fn() -> bool,
    /// How many files are still to be sent, told as that changes
    pub left: &'a dyn Fn(usize),
}

/// How a run ended
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ran {
    /// The backup is off, or the phone was not unlocked since it was turned on
    Off,
    /// The last unlock is a month ago, or the account's keys changed since:
    /// the next one goes on
    Ended,
    /// The unlocked backup goes on or waits for its turn, or another run does
    Busy,
    /// Not as the person set it, or Android lets no photo be seen
    Waits,
    /// No box is reached, or none has room
    NoBox,
    /// Stopped before its end
    Stopped,
    /// Nothing is left but photos newer than `Run::before`
    Later,
    /// Nothing is left to send
    All,
}

/// A run over the network, on a transport of its own that is closed at its end
pub fn send(dir: &Path, keys: &dyn Keys, phone: &dyn Phone, how: &Run) -> Result<Ran, String> {
    let way = OnceCell::new();
    let reach = |to: &To| match Way::open(to.adder, to.boxes, to.relays, to.shows) {
        Ok(w) => way.get_or_init(|| w).boxes(&to.owner, to.boxes),
        Err(e) => { eprintln!("photos: no way to the boxes: {e}"); vec![] }
    };
    run(dir, keys, phone, &reach, how)
}

/// This device's backup and its run while locked, which may be in a process of
/// its own: one at a time. None while the other goes on, unless it is waited
/// for: then a run ends at its next part, as it sees that (`wanted`).
pub(crate) fn turn(dir: &Path, wait: bool) -> Result<Option<Held>, String> {
    let take = || {
        if !wait { return Held::now(dir, "locked.turn"); }
        let _wanted = Held::waited(dir, "locked.wanted")?;
        Held::waited(dir, "locked.turn").map(Some)
    };
    take().map_err(|e: std::io::Error| format!("the turn to send photos: {e}"))
}
/// A file's lock, given back when this goes. Closing the file is not enough:
/// a process being started right then has it open too
pub(crate) struct Held(pub(crate) std::fs::File);
impl Held {
    fn now(dir: &Path, name: &str) -> std::io::Result<Option<Held>> { Ok(commonty_storage::boxes::try_exclusive_file_lock(lock_file(dir, name)?)?.map(Held)) }
    fn waited(dir: &Path, name: &str) -> std::io::Result<Held> { commonty_storage::boxes::exclusive_file_lock(lock_file(dir, name)?).map(Held) }
}
impl Drop for Held {
    fn drop(&mut self) { let _ = self.0.unlock(); }
}
fn lock_file(dir: &Path, name: &str) -> std::io::Result<std::fs::File> {
    let dir = dir.join("photos");
    std::fs::create_dir_all(&dir)?;
    std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(name))
}
/// Somebody waits for the turn
pub(crate) fn wanted(dir: &Path) -> bool {
    Held::now(dir, "locked.wanted").is_ok_and(|f| f.is_none())
}

// what one file came to in a run
enum Step { Next, NoRoom, Stop(Ran) }

// a file read through, which ends where the run is to stop
struct Asking<'a, R> { file: R, stops: &'a dyn Fn() -> Option<Ran>, why: &'a Cell<Option<Ran>> }
impl<R: std::io::Read> std::io::Read for Asking<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.why.set((self.stops)());
        if self.why.get().is_some() { return Err(std::io::Error::other("the run ends")); }
        self.file.read(buf)
    }
}

/// One run of a locked phone: first what was begun, then what is new in the
/// chosen folders, and last what the boxes had no room for before. `dir` is the app's own folder.
pub fn run(dir: &Path, keys: &dyn Keys, phone: &dyn Phone, reach: &Reach, how: &Run) -> Result<Ran, String> {
    let now = how.now;
    let Some(_turn) = turn(dir, false)? else { return Ok(Ran::Busy) };
    let at = place(dir, keys);
    let (Some(k), Some(choice)) = (at.state()?, at.choice()?) else { return Ok(Ran::Off) };
    if choice.device != k.device { return Ok(Ran::Off); }
    let Some(may) = k.may.as_ref().filter(|m| now < m.ends) else { return Ok(Ran::Ended) };
    let is = phone.now()?;
    let stops = || {
        // the person may set it otherwise at any time: asked before each part
        if !(how.going)() || at.choice().ok().flatten().as_ref() != Some(&choice) { return Some(Ran::Stopped); }
        if wanted(dir) { return Some(Ran::Busy); }
        let fits = phone.now().is_ok_and(|n| n.allowed != "none" && waits(choice.wifi, choice.charging, &n).is_none());
        (!fits).then_some(Ran::Waits)
    };
    if let Some(why) = stops() { return Ok(why); }
    let (known, (mut files, _)) = (at.known()?, at.files()?);
    let listed = phone.list()?;
    let mine: BTreeSet<(PathBuf, u64, i64)> = files.values().map(Its::named).collect();
    // one there was no room for is not begun again for a week
    let full: BTreeSet<(PathBuf, u64, i64)> = k.gave_up.iter().filter(|g| g.why == Why::Room && now.saturating_sub(g.at) < WEEK).map(GaveUp::named).collect();
    let newer = Cell::new(false);
    let new: Vec<(&Listed, PathBuf, u64)> = listed.iter().filter_map(|l| {
        let (size, path) = (l.size?, l.folder.join(&l.name));
        let chosen = choice.folders.contains(&l.folder);
        // a date that is still to come says nothing of when it was taken
        let ahead = l.modified > now as i64;
        let settled = is.whole || ahead || (now as i64).saturating_sub(l.modified) >= SETTLED;
        let old = ahead || how.before.is_none_or(|b| l.modified < b);
        let sent = known.has(&path, size, l.modified) || mine.contains(&(path.clone(), size, l.modified));
        if chosen && !old && !sent { newer.set(true); }
        // more than this key may put down: the unlocked phone sends it
        let fits = size <= may.most && !full.contains(&(path.clone(), size, l.modified));
        (chosen && settled && old && !sent && fits).then_some((l, path, size))
    }).collect();
    let begun: Vec<(String, &Listed)> = files.iter().filter(|(_, f)| f.up.is_some())
        .filter_map(|(id, f)| Some((id.clone(), listed.iter().find(|l| f.is(l) && choice.folders.contains(&l.folder))?))).collect();
    // one at the only box there is waits for a second, and is not counted
    let mut left = begun.iter().filter(|(id, _)| !files[id].sent).count() + new.len();
    (how.left)(left);
    let done = if newer.get() { Ran::Later } else { Ran::All };
    if begun.is_empty() && new.is_empty() { return Ok(done); }

    let adder = SigningKey::from_bytes(&k.adder);
    let boxes = reach(&To { owner: may.owner, adder: &adder, boxes: &may.boxes, relays: &may.relays, shows: &may.shows });
    if boxes.is_empty() { return Ok(Ran::NoBox); }
    let boxes: Vec<(u64, &dyn DropBox)> = boxes.iter().map(|(p, b)| (*p, b.as_ref())).collect();
    let one = |id: &str, f: &mut Its, l: &Listed| -> Result<Step, String> {
        let Some(mut u) = f.up.as_ref().and_then(|b| Upload::decode(b).ok()) else { return Ok(Step::Next) };
        let had = u.held();
        // gone from the phone since it was listed, or on a card taken out:
        // it holds back no other
        let Ok(mut file) = phone.open(&l.uri)() else { return Ok(Step::Next) };
        // a phone with no room left keeps nothing, and then nothing more is sent
        let (mut full, mut why) = (None, None);
        let mut keep = |u: &Upload| {
            if u.held() > had { f.further = Some(now); }
            f.up = Some(u.encode());
            at.note(id, f).map_err(|e| { full = Some(e.clone()); commonty_storage::Error::Refused(e) })?;
            why = stops();
            Ok(why.is_none())
        };
        // what came before this may have taken long
        if let Some(why) = stops() { return Ok(Step::Stop(why)); }
        let sent = u.go(&adder, (may.gen, &may.inbox), &mut file, &boxes, now, &mut keep);
        if let Some(e) = full { return Err(e); }
        match sent {
            Ok(Sent::All) => {
                f.sent = true;
                // with one box to use its key stays, for a second one
                if !u.opens() { f.up = None; }
                at.note(id, f)?;
            }
            // left as not sent: the unlock gives it up, and the file is new again
            Ok(Sent::Changed) => { f.up = None; at.note(id, f)?; }
            // no box took anything, as none is there
            Ok(Sent::Going) if why.is_none() && u.held() == had => return Ok(Step::Stop(Ran::NoBox)),
            Ok(Sent::NoRoom) => {
                f.further = None;
                at.note(id, f)?;
                if why.is_none() { return Ok(Step::NoRoom); }
            }
            Ok(Sent::Going) => {}
            // what of it was read is kept: the next run goes on, when it reads
            Err(e) => eprintln!("photos: a file on the phone is not sent yet: {e}"),
        }
        Ok(why.or_else(stops).map_or(Step::Next, Step::Stop))
    };
    let mut all = done;
    let (begun, no_room): (Vec<_>, Vec<_>) = begun.into_iter().partition(|(id, _)| files[id].further.is_some());
    let mut go_on = |those: Vec<(String, &Listed)>, left: &mut usize, all: &mut Ran| -> Result<Option<Ran>, String> {
        for (id, l) in those {
            let Some(f) = files.get_mut(&id) else { continue };
            let counted = usize::from(!f.sent);
            // one there is no room for holds back no other
            if let Step::Stop(why) = one(&id, f, l)? { return Ok(Some(why)); }
            // at one of its boxes only, or not read: for the next run
            if !f.sent && f.up.is_some() { *all = Ran::NoBox; }
            *left -= counted;
            (how.left)(*left);
        }
        Ok(None)
    };
    if let Some(why) = go_on(begun, &mut left, &mut all)? { return Ok(why); }
    for (l, path, size) in new {
        let about = About { name: l.name.clone(), kind: String::new(), folder: l.folder.to_string_lossy().into_owned(), time: u64::try_from(l.modified).unwrap_or(0) };
        let ends = Cell::new(None);
        let begun = phone.open(&l.uri)().ok().and_then(|file| Upload::begin(about, Asking { file, stops: &stops, why: &ends }).ok());
        if let Some(why) = ends.get() { return Ok(why); }
        // one that does not open, or is too large to go this way, waits for the unlock
        if let Some(u) = begun {
            let mut f = Its { path, size, modified: l.modified, sha: hex::encode(u.sha256()), sent: false, waits: None, further: Some(now), up: Some(u.encode()) };
            let id = hex::encode(u.id());
            // kept before anything of it is sent
            at.note(&id, &f)?;
            match one(&id, &mut f, l)? {
                Step::Next => {}
                // nor is there for the others
                Step::NoRoom => return Ok(Ran::NoBox),
                Step::Stop(why) => return Ok(why),
            }
            if !f.sent && f.up.is_some() { all = Ran::NoBox; }
        }
        left -= 1;
        (how.left)(left);
    }
    if let Some(why) = go_on(no_room, &mut left, &mut all)? { return Ok(why); }
    Ok(all)
}

/// The files that wait to be filed in: the backup of an unlocked phone leaves
/// them alone, else a photo deleted meanwhile could come back. With those on
/// their way, which the next run goes on with
#[derive(Clone, Default)]
pub(crate) struct Pending { pub(crate) all: BTreeSet<(PathBuf, u64, i64)>, pub(crate) begun: BTreeSet<(PathBuf, u64, i64)>, pub(crate) gave_up: Vec<GaveUp> }
impl OfSitting for Pending {
    const APP: &'static str = "photos";
}

pub trait PhotosLockedExt {
    /// This phone is no longer the account's device, or is set up anew: what
    /// it kept to send while locked goes, with its key and its jobs. A run
    /// under way ends at its next part, and what it still writes opens for
    /// nobody
    fn phone_locked_left(&self, phone: &dyn Phone);
    /// Before each pass of the unlocked backup, which has the `turn`. False when what the phone
    /// sent while locked is not known, and no pass may follow.
    fn phone_locked_settle(&self, phone: &dyn Phone, keys: &dyn Keys, now: u64) -> bool;
}

impl PhotosLockedExt for Device {
    fn phone_locked_left(&self, phone: &dyn Phone) {
        let _one = CHOOSING.lock().unwrap_or_else(|e| e.into_inner());
        // each whatever becomes of the others
        let gone = [close(&self.dir, phone), phone.plan(&Plan::default()), phone.forget_key(), all_go(&self.dir.join("photos").join("locked"))];
        gone.into_iter().filter_map(Result::err).for_each(|e| eprintln!("photos: not all that this phone kept to send while locked is gone: {e}"));
    }
    fn phone_locked_settle(&self, phone: &dyn Phone, keys: &dyn Keys, now: u64) -> bool {
        if self.photos_unlocked().is_err() || !used_here(self) { return false; }
        let Some(sitting) = self.this_sitting() else { return false };
        let at = place(&self.dir, keys);
        let who = self.with_client(|c| Ok((c.owner(), c.device_key().public(), c.account().member(&c.device_key().public()).is_some())));
        // off the account, and about to lock: nothing is made anew for it
        let Ok((owner, device, true)) = who else { return false };
        // the phone's key is gone, or a file is damaged: what was sent is
        // filed in all the same, and a new add key is made. So it is too when
        // the phone was set up again, as another device or for another person
        let state = at.state().unwrap_or_else(|e| { eprintln!("photos: sending while locked begins anew: {e}"); None });
        let (mut files, bad) = match at.files() {
            Ok(files) => files,
            Err(e) => { eprintln!("photos: {e}"); return false; }
        };
        bad.iter().for_each(|id| at.done_with(id));
        let mut k = state.filter(|k| (k.owner, k.device) == (owner, device)).unwrap_or_else(|| {
            std::mem::take(&mut files).keys().for_each(|id| at.done_with(id));
            Kept { owner, device, ..Kept::default() }
        });
        if pending(&sitting, &files, &k).is_none() { return false; }
        if let Err(e) = settle(self, phone, &sitting, &at, &mut k, &mut files, now) { eprintln!("photos: sending while locked is not set up yet: {e}"); }
        pending(&sitting, &files, &k).is_some()
    }
}

/// What the unlocked phone has sent, as it goes: a run right after a lock
/// sends none of it again. The caller has the `turn`.
pub(crate) fn noted(dir: &Path, keys: &dyn Keys, known: &Watched) -> Result<(), String> {
    let at = place(dir, keys);
    if at.state()?.is_none() { return Ok(()); }
    at.keep_known(known, false)
}

fn pending(sitting: &Sitting, files: &Files, k: &Kept) -> Option<()> {
    let of = |some: &dyn Fn(&Its) -> bool| files.values().filter(|f| some(f)).map(Its::named).collect();
    let now = Pending { all: of(&|_| true), begun: of(&|f| f.up.is_some() && !f.sent), gave_up: k.gave_up.clone() };
    sitting.memory(|p: &mut Pending| *p = now)
}

fn settle(d: &Device, phone: &dyn Phone, sitting: &Sitting, at: &Place, k: &mut Kept, files: &mut Files, now: u64) -> Result<(), String> {
    // first, so that a run after this goes by what is set now
    chosen(d, phone)?;
    let on = read::<Settings>(d, SETTINGS)?.on;
    if k.adder == [0; 32] {
        if !on { return Ok(()); }
        k.adder = crypto::random_bytes().map_err(|e| e.to_string())?;
    }
    let adder = SigningKey::from_bytes(&k.adder).public();
    if !on { k.may = None; }
    let sent: Watched = read(d, SENT)?;
    at.keep_known(&sent, true)?;
    at.keep(k)?;
    let mut wait = Ok(());
    // one that is far is not begun again, while it gets further and can still
    // be finished. Else the unlocked phone sends it, as any other
    let listed = OnceCell::new();
    let choice = at.choice().ok().flatten();
    let goes_on = |f: &Its| -> Result<(), Option<Why>> {
        let Some(u) = f.up.as_ref().and_then(|b| Upload::decode(b).ok()).filter(|u| u.furthest() >= FAR) else { return Err(None) };
        let Some(may) = k.may.as_ref().filter(|m| now < m.ends) else { return Err(None) };
        // another device filed it in, or it was given up before
        let on_list = || filed_or_given_up(d, &adder, &u.id()).unwrap_or(false);
        let fits = || d.with_client(|c| Ok(c.granting())).is_ok_and(|g| g.fits(&u, &may.boxes.iter().map(|(p, _)| *p).collect::<Vec<_>>(), may.most));
        let chosen = choice.as_ref().is_some_and(|c| {
            // a gallery that does not answer says nothing of it
            listed.get_or_init(|| phone.list().ok()).as_ref().is_none_or(|all: &Vec<Listed>| all.iter().any(|l| f.is(l) && c.folders.contains(&l.folder)))
        });
        if !chosen || on_list() { return Err(None); }
        match f.further {
            None => Err(Some(Why::Room)),
            Some(t) if now.saturating_sub(t) >= WEEK => Err(Some(Why::Away)),
            Some(_) => if fits() { Ok(()) } else { Err(Some(Why::Room)) },
        }
    };
    let (mut done, mut gave_up) = (vec![], k.gave_up.clone());
    gave_up.retain(|g| !sent.has(&g.path, g.size, g.modified));
    for (id, f) in files.iter() {
        match if f.sent { Err(None) } else { goes_on(f) } {
            Ok(()) => continue,
            Err(Some(why)) => {
                gave_up.retain(|g| g.named() != f.named());
                gave_up.push(GaveUp { path: f.path.clone(), size: f.size, modified: f.modified, at: now, why });
            }
            Err(None) => {}
        }
        done.push(id.clone());
    }
    k.gave_up = gave_up;
    at.keep(k)?;
    for id in done {
        if !sitting.now() { return Ok(()); }
        // one that can't be settled now holds back no other
        if let Err(e) = became(d, at, (&adder, k.ends), files, &id, now) { wait = Err(e); }
    }
    if let Err(e) = tidy(d, &adder, k.ends, files) { eprintln!("photos: parts of cut off uploads stay at the boxes for now: {e}"); }
    if on { grant(d, at, k, &adder, now)?; }
    wait
}

// Parts of this phone's own that no record here is of: nothing goes on with
// them, as the caller has the `turn`. On the list first, as any given up
fn tidy(d: &Device, adder: &Key, ends: u64, files: &Files) -> Result<(), String> {
    let drops = d.with_client(|c| Ok(c.drops()))?;
    // with a box away it is not known yet what has no header
    for u in drops.unfinished().unwrap_or_default() {
        if u.adder != *adder || files.contains_key(&hex::encode(u.item)) { continue; }
        let may = || d.with_client(|c| c.may_clear(adder, &u.item).map_err(|e| e.to_string()));
        let mut leave = may()?;
        if leave.is_none() {
            give_up(d, adder, ends, u.item)?;
            leave = may()?;
        }
        if let Some(leave) = leave { drops.clear(&leave); }
    }
    Ok(())
}

fn filed_or_given_up(d: &Device, adder: &Key, item: &[u8; 16]) -> Result<bool, String> {
    d.with_client(|c| c.filed(adder).map(|f| f.items.contains_key(item)).map_err(|e| e.to_string()))
}

// its name on the list, unless it is there, and the list at the boxes
fn give_up(d: &Device, adder: &Key, ends: u64, item: [u8; 16]) -> Result<(), String> {
    if !filed_or_given_up(d, adder, &item)? { d.by("photos").with_client_mut_bg(|c| c.note_given_up(adder, ends, item).map(|_| ()).map_err(|e| d.write_failed(e)))?; }
    d.sync_now().ok_or("another sync is under way")?.map(|_| ())
}

// what became of a file sent, or half sent, while locked
fn became(d: &Device, at: &Place, (adder, ends): (&Key, u64), files: &mut Files, id: &str, now: u64) -> Result<(), String> {
    let Some(its) = files.get(id).cloned() else { return Ok(()) };
    let item: [u8; 16] = hex::decode(id).ok().and_then(|b| b.try_into().ok()).ok_or("an odd upload's name")?;
    let on_list = || d.with_client(|c| c.filed(adder).map(|f| f.items.get(&item).copied()).map_err(|e| e.to_string()));
    match on_list()? {
        // whether the photo is still in the library does not matter
        Some(Done::In) => return forget(d, at, files, id, true),
        Some(Done::GivenUp) => {}
        None if its.sent => {
            let mut since = |t: u64| -> Result<(), String> {
                let f = files.get_mut(id).ok_or("gone")?;
                f.waits = Some(t);
                at.note(id, f)
            };
            let Some(first) = its.waits else { return since(now) };
            if now.saturating_sub(first) < WEEK { return Ok(()); }
            d.sync_now().ok_or("another sync is under way")??;
            let drops = d.with_client(|c| Ok(c.drops()))?;
            let there = drops.waiting().into_iter().find(|w| w.adder == *adder && w.item == item);
            if there.is_some_and(|w| whole(d, &w)) { return since(now); }
        }
        // half sent: the unlocked phone sends the file itself
        None => {}
    }
    // given up: its name on the list, the list at the boxes, and looked at
    // once more, as a device may have filed it in meanwhile. Only then is the
    // file new again
    give_up(d, adder, ends, item)?;
    let Some(leave) = d.with_client(|c| c.may_clear(adder, &item).map_err(|e| e.to_string()))? else { return Ok(()) };
    let filed = on_list()? == Some(Done::In);
    // what a box that is away still has goes later (`tidy`)
    d.with_client(|c| Ok(c.drops()))?.clear(&leave);
    forget(d, at, files, id, filed)
}

fn whole(d: &Device, w: &Waiting) -> bool {
    let Ok(drops) = d.with_client(|c| Ok(c.drops())) else { return false };
    let headers = drops.headers(w);
    d.with_client(|c| c.open_upload(w, &headers).map_err(|e| e.to_string())).is_ok_and(|h| drops.read(&h, &mut |_| Ok(())).is_ok())
}

// `filed`: it counts as backed up from here on, also when its photo was
// deleted since; else the file is new again
fn forget(d: &Device, at: &Place, files: &mut Files, id: &str, filed: bool) -> Result<(), String> {
    let Some(f) = files.get(id).cloned() else { return Ok(()) };
    if filed { at.keep_known(&change(d, SENT, |w: &mut Watched| w.note(f.path, f.size, f.modified, f.sha))?, true)?; }
    files.remove(id);
    at.done_with(id);
    Ok(())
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
    k.may = Some(May { owner: g.grant.owner, gen: g.grant.gen, ends: g.grant.ends, made: now, inbox: g.inbox, boxes: to, most: g.grant.bytes.min(g.grant.half), relays, shows: adder_token(&chain, &g.signed) });
    at.keep(k)
}
