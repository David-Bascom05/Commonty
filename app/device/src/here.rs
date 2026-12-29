//! "Keep on this device" (docs/design/storage.md, Kept on this device): the
//! one place that knows what a person keeps here, for every app, and brings
//! it. An app says only which files a thing of its own is now
//! (`Service::kept_files`); that is asked again after every sync and change,
//! so what is added to a folder, an album or a show follows by itself.
//!
//! The list of what is kept is this device's alone, sealed to its key. The
//! bytes are storage's (`Client::bring_here`), as the boxes hold them, so
//! every read of any app finds them with no box and no word of this file.
use crate::device::Device;
use crate::shared::opened::{Pin, Pinned};
use crate::sitting::{OfSitting, Sitting};
use commonty_storage::client::{Client, HereFile, Listed, Piece};
use commonty_storage::keys::seal_to;
use commonty_storage::kept;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FILE: &str = "kept-here";
/// What the page is told a change under
pub const APP: &str = "here";
const AT_ONCE: usize = 4;
const LEAVE_LEAST: u64 = 1 << 30;
const LEAVE_MOST: u64 = 10 << 30;
const THINGS_MOST: usize = 1000;
/// The apps that may read a kept file while Commonty is locked, each by what
/// its design allows: Music, the queue that plays (music.md, Playing while
/// locked). One more is a change of who may read what, and is asked first
const WHILE_LOCKED: &[&str] = &["music"];
const SEEN: usize = 4;
const TELL_EACH: Duration = Duration::from_millis(500);

/// A thing of an app's as the window names it
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Named {
    pub app: String,
    pub id: String,
    #[serde(default)]
    pub title: String,
}

/// One thing kept: an app's, by the id that app knows it by
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    pub app: String,
    pub id: String,
    pub title: String,
    /// a few of its files and what was in them: where it is after another
    /// device renamed it
    #[serde(default)]
    pub seen: Vec<Seen>,
}

// a file or folder of a shared space, whose bytes are kept as what is opened
// there is (shared/opened.rs)
fn pin(app: &str, id: &str) -> Option<Pin> {
    if app == "files" { Pin::of(id) } else { None }
}

/// One file of a kept thing, as it was last seen
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    name: String,
    size: u64,
    // its first chunk, hex; of a space's file, its mark
    begins: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct List {
    things: Vec<Thing>,
}

/// Why nothing comes now
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "why")]
pub enum Waits {
    #[default]
    Nothing,
    /// no box answers
    Boxes,
    /// on mobile data, which the person has not allowed
    Mobile,
    /// the disk would be too full: what is still to come, and what may
    Room { need: u64, free: u64 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Got {
    // nothing has its name now: deleted, or not here yet
    gone: bool,
    ids: HashSet<[u8; 32]>,
    files: usize,
    bytes: u64,
    have: u64,
}

/// What this sitting knows of it
#[derive(Default)]
struct Now {
    busy: bool,
    again: bool,
    got: BTreeMap<(String, String), Got>,
    waits: Waits,
}
impl OfSitting for Now {
    const APP: &'static str = APP;
}

// one change of the list at a time
static CHANGING: Mutex<()> = Mutex::new(());

/// What is left of a disk for everything else, whatever is kept
pub fn leave_free(total: u64) -> u64 {
    (total / 20).clamp(LEAVE_LEAST, LEAVE_MOST)
}

fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Device {
    fn kept_here_file(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    fn kept_here_list(&self, c: &Client) -> Result<List, String> {
        kept::read_twice(&self.kept_here_file(), |b| opened(c, b)).map(Option::unwrap_or_default).map_err(|e| format!("what is kept on this device cannot be read: {e}"))
    }

    // `anew`: a list damaged in both its copies is set aside, and another begun
    fn kept_here_change<T>(&self, anew: bool, f: impl FnOnce(&mut List) -> T) -> Result<T, String> {
        let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
        let c = self.read_copy()?;
        if anew {
            kept::give_up_damaged(&self.kept_here_file(), |b| opened(&c, b)).map_err(say)?;
        }
        let was = self.kept_here_list(&c)?;
        let mut now = was.clone();
        let out = f(&mut now);
        if now != was {
            let sealed = seal_to(&c.device_key().seal_public(), &serde_json::to_vec(&now).map_err(say)?).map_err(say)?;
            kept::write_twice(&self.kept_here_file(), &sealed).map_err(say)?;
        }
        Ok(out)
    }

    /// The window's `here` command, for every app: `list`, and `keep`, `letGo`
    /// or `size` of `things`, a whole list of them at once
    pub fn here(&self, action: &Value) -> Result<Value, String> {
        let things = || serde_json::from_value::<Vec<Named>>(action["things"].clone()).map_err(|_| "which things".to_string());
        match action["do"].as_str() {
            Some("list") => {}
            Some("keep") => self.here_keep(things()?)?,
            Some("letGo") => self.here_let_go(&things()?)?,
            Some("size") => return self.here_size(&things()?),
            _ => return Err("no such action".into()),
        }
        self.here_shown()
    }

    /// Kept on this device from now on, all of them or, on an error, none
    pub fn here_keep(&self, things: Vec<Named>) -> Result<(), String> {
        if self.settings().space.is_some() && things.iter().any(|t| pin(&t.app, &t.id).is_none()) {
            return Err("Only in your own files".into());
        }
        for t in &things {
            if [&t.app, &t.id, &t.title].iter().any(|x| x.is_empty() || x.len() > 4096) {
                return Err("an app's thing, and its name".into());
            }
            if let Some(p) = pin(&t.app, &t.id) {
                let files = self.space_pinned(&p)?.ok_or_else(|| format!("{}: no longer there", t.title))?;
                if files.is_empty() { return Err(format!("{}: too large to keep from a shared space", t.title)); }
                continue;
            }
            // the app knows it, before it is on the list
            crate::hooks::kept_files(self, &t.app, &t.id)?.ok_or_else(|| format!("{}: no longer there", t.title))?;
        }
        self.kept_here_change(true, |l| {
            let mut all = l.things.clone();
            for t in things {
                if !all.iter().any(|h| h.app == t.app && h.id == t.id) {
                    all.push(Thing { app: t.app, id: t.id, title: t.title, seen: Vec::new() });
                }
            }
            if all.len() > THINGS_MOST {
                return Err(format!("At most {THINGS_MOST} things are kept"));
            }
            l.things = all;
            Ok(())
        })??;
        self.here_soon();
        Ok(())
    }

    /// No longer kept, or what is still coming stopped
    pub fn here_let_go(&self, things: &[Named]) -> Result<(), String> {
        let goes = |app: &str, id: &str| things.iter().any(|t| t.app == app && t.id == id);
        self.kept_here_change(false, |l| l.things.retain(|t| !goes(&t.app, &t.id)))?;
        if let Some(s) = self.this_sitting() {
            s.memory(|n: &mut Now| n.got.retain(|(app, id), _| !goes(app, id)));
        }
        self.here_soon();
        Ok(())
    }

    // before anything is kept: how large it is, how much of that is here, and
    // how much this disk still takes
    fn here_size(&self, things: &[Named]) -> Result<Value, String> {
        let c = self.read_copy()?;
        let (mut seen, mut bytes, mut need) = (HashSet::new(), 0, 0);
        let mut shared = HashSet::new();
        for t in things {
            if let Some(p) = pin(&t.app, &t.id) {
                for f in self.space_pinned(&p)?.unwrap_or_default() {
                    if shared.insert((f.record, f.thing, f.name)) {
                        bytes += f.size;
                        need += if f.here { 0 } else { f.size };
                    }
                }
                continue;
            }
            for f in crate::hooks::kept_files(self, &t.app, &t.id)?.unwrap_or_default() {
                let coming: HashSet<_> = c.not_here(&f).map_err(say)?.into_iter().map(|r| r.id).collect();
                for p in c.pieces_of(&f).map_err(say)?.into_iter().filter(|p| seen.insert(p.id)) {
                    bytes += p.sealed;
                    need += if coming.contains(&p.id) { p.sealed } else { 0 };
                }
            }
        }
        let (free, total) = commonty_storage::boxes::disk_space(c.dir()).map_err(say)?;
        let room = (free + c.here_bytes().1).saturating_sub(leave_free(total));
        Ok(json!({ "bytes": bytes, "have": bytes - need, "room": room, "fits": need <= room }))
    }

    /// `name` to be read once Commonty is locked, for an app that may
    /// (`WHILE_LOCKED`), where all of it is on this device. The app holds it,
    /// and lets go of it as its design says
    pub fn here_file(&self, app: &str, name: &str) -> Result<Option<HereFile>, String> {
        if !WHILE_LOCKED.contains(&app) {
            return Err(format!("{app} opens nothing while locked"));
        }
        self.read_copy()?.here_file(name).map_err(say)
    }

    fn here_shown(&self) -> Result<Value, String> {
        let c = self.read_copy()?;
        let list = self.kept_here_list(&c)?;
        let (_, lately) = c.here_bytes();
        let s = self.this_sitting().ok_or("locked")?;
        let shown = s.memory(|n: &mut Now| {
            let things: Vec<Value> = list
                .things
                .iter()
                .map(|t| {
                    let g = n.got.get(&(t.app.clone(), t.id.clone()));
                    json!({ "app": t.app, "id": t.id, "title": t.title, "files": g.map(|g| g.files), "bytes": g.map(|g| g.bytes), "have": g.map(|g| g.have), "gone": g.is_some_and(|g| g.gone) })
                })
                .collect();
            json!({ "things": things, "lately": lately, "waits": n.waits, "busy": n.busy })
        });
        shown.ok_or_else(|| "locked".into())
    }

    /// A thing of `app` is called otherwise since the person renamed or moved
    /// it here: kept as before, under its new id
    pub fn here_moved(&self, app: &str, moved: &[(String, String)]) {
        if moved.iter().all(|(a, b)| a == b) || !self.kept_here_file_there() {
            return;
        }
        let done = self.kept_here_change(false, |l| {
            for t in l.things.iter_mut().filter(|t| t.app == app) {
                let to = moved.iter().find_map(|(from, to)| if t.id == *from { Some(to.clone()) } else { t.id.strip_prefix(from.as_str()).filter(|_| from.ends_with('/')).map(|rest| format!("{to}{rest}")) });
                if let Some(to) = to {
                    renamed(t, to);
                }
            }
        });
        if let Err(e) = done {
            eprintln!("kept here: {e}");
        }
    }

    fn kept_here_file_there(&self) -> bool {
        kept::twins(&self.kept_here_file()).iter().any(|p| p.exists())
    }

    /// What is kept looked at again, behind whoever asks: after a sync, a
    /// change of a person's, and when the network is another
    pub fn here_soon(&self) {
        let Some(s) = self.this_sitting() else { return };
        let begins = s.memory(|n: &mut Now| {
            n.again = true;
            !std::mem::replace(&mut n.busy, true)
        });
        if begins != Some(true) {
            return;
        }
        let begun = self.behind(APP, |s| {
            while s.memory(|n: &mut Now| std::mem::take(&mut n.again) || { n.busy = false; false }) == Some(true) {
                if let Err(e) = turn(s) {
                    eprintln!("kept here: {e}");
                }
            }
        });
        if !begun {
            s.memory(|n: &mut Now| n.busy = false);
        }
    }

    /// This device left the account
    pub(crate) fn here_forget(&self) {
        for p in kept::twins(&self.kept_here_file()) {
            let _ = std::fs::remove_file(p);
        }
        let gone = self.read_copy().map_or_else(|_| commonty_storage::client::forget_here(&self.storage_dir()), |c| c.forget_here());
        if let Err(e) = gone {
            eprintln!("kept here: not removed: {e}");
        }
    }

    // how much may stay of what was opened lately: what the apps' own caches
    // leave of the budget, and a quarter of it whatever they hold (each cuts
    // itself to what the others leave the next time it opens)
    fn lately_most(&self) -> u64 {
        let all = self.settings().cache_mb.saturating_mul(1 << 20);
        all.saturating_sub(crate::hooks::held_except(self, &[])).max(all / 4)
    }
}

fn renamed(t: &mut Thing, to: String) {
    let name = |id: &str| id.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string();
    if t.title == name(&t.id) {
        t.title = name(&to);
    }
    t.id = to;
}

fn opened(c: &Client, sealed: &[u8]) -> Option<List> {
    serde_json::from_slice(&c.device_key().unseal(sealed).ok()?).ok()
}

fn hex_of(id: &[u8; 32]) -> String {
    commonty_storage::stripe::hex(id)
}

// One look at all that is kept: which files they are now, what is not here yet
// brought, and room made of what was opened lately
fn turn(s: &Sitting) -> Result<(), String> {
    let d = s.device();
    let c = d.read_copy()?;
    let list = d.kept_here_list(&c)?;
    let mut got = BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut known = true;
    let mut news: Vec<(Thing, Thing)> = Vec::new();
    let (mut shared, mut pins): (Vec<Pinned>, Vec<_>) = Default::default();
    for t in &list.things {
        let mut now = t.clone();
        if let Some(p) = pin(&t.app, &t.id) {
            match of_space(d, &mut now, p) {
                Ok(files) => {
                    if now != *t {
                        news.push((t.clone(), now.clone()));
                    }
                    pins.push(((now.app, now.id), files));
                }
                Err(e) => eprintln!("kept here: a space's: {e}"),
            }
            continue;
        }
        let mut files = crate::hooks::kept_files(d, &t.app, &t.id);
        // only Files keeps things by their name: of another app's thing that is
        // gone (in Trash, or its app off) the same files may well still be there
        if t.app == "files" && files.as_ref().is_ok_and(Option::is_none) {
            if let Some(to) = gone_to(&c, t) {
                renamed(&mut now, to);
                files = crate::hooks::kept_files(d, &now.app, &now.id);
            }
        }
        let files = match files {
            Ok(f) => f,
            Err(e) => {
                // its chunks stay as they are: nothing goes this time
                eprintln!("kept here: {}: {e}", t.app);
                known = false;
                continue;
            }
        };
        let Some(files) = files else {
            // it may come back (Trash, or another device's): what is here of
            // it counts as opened lately until then
            got.insert((now.app, now.id), Got { gone: true, ..Got::default() });
            continue;
        };
        let mut g = Got { files: files.len(), ..Got::default() };
        let mut seen = Vec::new();
        for f in &files {
            let (Ok(pieces), Ok(v)) = (c.pieces_of(f), c.resolve(f)) else {
                known = false;
                continue;
            };
            if let (Some(p), true) = (pieces.first(), seen.len() < SEEN) {
                seen.push(Seen { name: f.clone(), size: v.size, begins: hex_of(&p.id) });
            }
            for Piece { id, sealed } in pieces {
                if g.ids.insert(id) {
                    g.bytes += sealed;
                }
            }
        }
        if !seen.is_empty() {
            now.seen = seen;
        }
        if now != *t {
            news.push((t.clone(), now.clone()));
        }
        got.insert((now.app, now.id), g);
        names.extend(files);
    }
    if !news.is_empty() {
        d.kept_here_change(false, |l| {
            for (was, now) in &news {
                if let Some(t) = l.things.iter_mut().find(|t| **t == *was) {
                    *t = now.clone();
                }
            }
        })?;
    }
    if known {
        c.keep_only(got.values().flat_map(|g| g.ids.iter().copied()).collect());
    }
    c.lately_most(d.lately_most());
    make_room(&c);
    let mut seen = HashSet::new();
    let mut to_bring = Vec::new();
    let mut need = 0;
    for f in &names {
        // one still on its way up is on this device already, and comes here
        // once a box has it
        let up: HashSet<_> = c.pieces_of(f).unwrap_or_default().into_iter().map(|p| p.id).collect();
        for r in c.not_here(f).unwrap_or_default() {
            if up.contains(&r.id) && seen.insert(r.id) {
                need += r.len;
                to_bring.push(r);
            }
        }
    }
    for g in got.values_mut() {
        g.have = g.bytes;
    }
    let missing: BTreeMap<[u8; 32], u64> = names.iter().flat_map(|f| c.pieces_of(f).unwrap_or_default()).filter(|p| seen.contains(&p.id)).map(|p| (p.id, p.sealed)).collect();
    for g in got.values_mut() {
        g.have -= g.ids.iter().filter_map(|id| missing.get(id)).sum::<u64>();
    }
    // before any of it comes: what is kept is not let go of for room
    d.opened_pins(list.things.iter().filter(|t| pin(&t.app, &t.id).is_some()).map(|t| news.iter().find(|(was, _)| was == t).map_or(&t.id, |(_, now)| &now.id).clone()).collect())?;
    for (key, files) in pins {
        let sum = |l: &[Pinned], all: bool| l.iter().filter(|f| all || f.here).map(|f| f.size).sum();
        let g = files.as_ref().map_or(Got { gone: true, ..Got::default() }, |l| Got { files: l.len(), bytes: sum(l, true), have: sum(l, false), ..Got::default() });
        for f in files.unwrap_or_default().into_iter().filter(|f| !f.here) {
            if !shared.contains(&f) { shared.push(f); }
        }
        got.insert(key, g);
    }
    // what waited is said until this look is over
    let news = s.memory(|n: &mut Now| {
        let news = n.got != got;
        n.got = got;
        news
    });
    if news == Some(true) {
        d.tell_page(APP);
    }
    let mut waits = if to_bring.is_empty() { Waits::Nothing } else { bring(s, &c, &to_bring, need, &missing) };
    let spaces = if shared.is_empty() { Waits::Nothing } else { bring_shared(s, &c, &shared) };
    if waits == Waits::Nothing {
        waits = spaces;
    }
    let news = s.memory(|n: &mut Now| std::mem::replace(&mut n.waits, waits.clone()) != waits);
    if news == Some(true) || !to_bring.is_empty() || !shared.is_empty() {
        d.tell_page(APP);
    }
    Ok(())
}

// what is kept of a shared space, by its list as it was last read here; under
// another name when somebody renamed it. None: it is not there now
fn of_space(d: &Device, t: &mut Thing, mut p: Pin) -> Result<Option<Vec<Pinned>>, String> {
    let mut files = d.space_pinned(&p)?;
    if files.is_none() {
        let was: Vec<_> = t.seen.iter().map(|s| (s.name.as_str(), s.begins.as_str())).collect();
        if let Some(to) = d.space_pin_went(&p, &was)? {
            renamed(t, to);
            p = Pin::of(&t.id).ok_or("not a space's")?;
            files = d.space_pinned(&p)?;
        }
    }
    if let Some(l) = files.as_ref().filter(|l| !l.is_empty()) {
        t.seen = l.iter().take(SEEN).map(|f| Seen { name: f.name.clone(), size: f.size, begins: hex_of(&f.mark) }).collect();
    }
    Ok(files)
}

// a space's files, one after another: each is checked and sealed anew
fn bring_shared(s: &Sitting, c: &Client, all: &[Pinned]) -> Waits {
    let d = s.device();
    let mut waits = Waits::Nothing;
    for (i, f) in all.iter().enumerate() {
        if s.memory(|n: &mut Now| n.again) != Some(false) {
            return waits;
        }
        if may_not_use_network(d) {
            return Waits::Mobile;
        }
        crate::net::after_people();
        let free = make_room(c);
        if free < f.size {
            return Waits::Room { need: all[i..].iter().map(|f| f.size).sum(), free };
        }
        match d.space_bring(f) {
            Ok(true) => {
                s.memory(|n: &mut Now| {
                    for ((app, id), g) in n.got.iter_mut() {
                        if pin(app, id).is_some_and(|p| p.is(&f.record, &f.thing, &f.name)) {
                            g.have = (g.have + f.size).min(g.bytes);
                        }
                    }
                });
                d.tell_page(APP);
            }
            // gone meanwhile: the space's next reading says so
            Ok(false) => {}
            // the others may well be had
            Err(e) => {
                eprintln!("kept here: a shared file is not brought yet: {e}");
                waits = Waits::Boxes;
            }
        }
    }
    waits
}

// a kept folder or file whose name nothing has any more: where the same files
// are now, if another device renamed it. Only for what is kept by its name
fn gone_to(c: &Client, t: &Thing) -> Option<String> {
    let all: Vec<Listed> = if t.seen.is_empty() { Vec::new() } else { c.list() };
    t.seen.iter().find_map(|was| {
        let rest = if t.id.ends_with('/') { was.name.rfind(&t.id).map(|i| &was.name[i + t.id.len()..])? } else { "" };
        let same = |l: &&Listed| l.size == was.size && l.name.ends_with(rest) && c.pieces_of(&l.name).is_ok_and(|p| p.first().is_some_and(|p| hex_of(&p.id) == was.begins));
        let shown = commonty_app_core::names::shown(&all.iter().find(same)?.name);
        let to = shown.strip_suffix(rest)?;
        (!to.is_empty() && to.ends_with('/') == t.id.ends_with('/')).then(|| to.to_string())
    })
}

// the disk near full: what was opened lately goes first. How much may still
// be written
fn make_room(c: &Client) -> u64 {
    let spare = || commonty_storage::boxes::disk_space(c.dir()).map_or((0, 0), |(free, total)| (free, leave_free(total)));
    let (free, leave) = spare();
    if free < leave {
        c.let_go_lately(leave - free);
    }
    let (free, leave) = spare();
    free.saturating_sub(leave)
}

fn bring(s: &Sitting, c: &Client, all: &[commonty_storage::catalog::ChunkRef], need: u64, sizes: &BTreeMap<[u8; 32], u64>) -> Waits {
    let d = s.device();
    if may_not_use_network(d) {
        return Waits::Mobile;
    }
    let mut free = make_room(c);
    if free < need {
        c.let_go_lately(need - free);
        free = make_room(c);
    }
    if free < need {
        return Waits::Room { need, free };
    }
    let next = AtomicUsize::new(0);
    let stop: Mutex<Option<Waits>> = Mutex::new(None);
    let told = Mutex::new(Instant::now());
    let ended = |w: Waits| {
        stop.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(w);
    };
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(all.len()) {
            scope.spawn(|| loop {
                if stop.lock().unwrap_or_else(|e| e.into_inner()).is_some() || !s.now() {
                    return;
                }
                // asked for anew, or let go of: the next look begins at once
                if s.memory(|n: &mut Now| n.again) != Some(false) {
                    return;
                }
                let Some(r) = all.get(next.fetch_add(1, Ordering::SeqCst)) else { return };
                if may_not_use_network(d) {
                    return ended(Waits::Mobile);
                }
                // whoever waits for the network goes first
                crate::net::after_people();
                if make_room(c) < r.len {
                    return ended(Waits::Room { need: r.len, free: 0 });
                }
                match c.bring_here(r) {
                    Ok(()) => {
                        let size = sizes.get(&r.id).copied().unwrap_or(r.len);
                        s.memory(|n: &mut Now| n.got.values_mut().filter(|g| g.ids.contains(&r.id)).for_each(|g| g.have = (g.have + size).min(g.bytes)));
                        let mut at = told.lock().unwrap_or_else(|e| e.into_inner());
                        if at.elapsed() >= TELL_EACH {
                            *at = Instant::now();
                            drop(at);
                            d.tell_page(APP);
                        }
                    }
                    Err(e) => {
                        eprintln!("kept here: not brought yet: {e}");
                        return ended(Waits::Boxes);
                    }
                }
            });
        }
    });
    stop.into_inner().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
}

fn may_not_use_network(d: &Device) -> bool {
    !d.settings().keep_mobile && on_mobile_data(d)
}

#[cfg(target_os = "android")]
fn on_mobile_data(_: &Device) -> bool {
    crate::android::on_mobile_data()
}

#[cfg(not(target_os = "android"))]
fn on_mobile_data(_d: &Device) -> bool {
    #[cfg(any(test, feature = "testing"))]
    return MOBILE.lock().unwrap().contains(&_d.dir);
    #[cfg(not(any(test, feature = "testing")))]
    false
}

/// For tests: the folders of the devices that are on mobile data
#[cfg(any(test, feature = "testing"))]
pub static MOBILE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::{alone, PIN};

    #[test]
    fn some_of_every_disk_is_left_free() {
        assert_eq!([10, 100, 4000].map(|gb: u64| leave_free(gb << 30) >> 30), [1, 5, 10]);
    }

    // docs/design/storage.md, Kept on this device: a removed device
    #[test]
    fn nothing_of_it_stays_once_the_device_left_the_account() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        d.kept_here_change(false, |l| l.things.push(Thing { app: "files".into(), id: "a".into(), title: "a".into(), seen: vec![] })).unwrap();
        let here = d.storage_dir().join("here");
        std::fs::create_dir_all(&here).unwrap();
        std::fs::write(here.join("ab".repeat(32)), b"sealed").unwrap();
        assert!(d.kept_here_file_there());
        d.left();
        assert!(!d.kept_here_file_there() && !here.exists());
        // the same while locked
        std::fs::create_dir_all(&here).unwrap();
        d.lock(commonty_app_core::lock::Why::Asked);
        d.left();
        assert!(!here.exists());
    }

    // no name of what is kept lies open on the disk, and a list that is
    // damaged is never taken for a shorter one
    #[test]
    fn the_list_is_sealed_and_kept_twice() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let thing = |id: &str| Thing { app: "files".into(), id: id.into(), title: id.into(), seen: vec![] };
        d.kept_here_change(false, |l| l.things.push(thing("Holiday"))).unwrap();
        let [a, b] = kept::twins(&d.kept_here_file());
        assert!(!std::fs::read(&a).unwrap().windows(7).any(|w| w == b"Holiday"));
        std::fs::write(&a, b"spoiled").unwrap();
        let c = d.read_copy().unwrap();
        assert_eq!(d.kept_here_list(&c).unwrap().things, [thing("Holiday")]);
        std::fs::write(&a, b"spoiled").unwrap();
        std::fs::write(&b, b"spoiled").unwrap();
        assert!(d.kept_here_list(&c).is_err());
        assert!(d.kept_here_change(false, |_| ()).is_err());
        // something kept again: a list begun anew
        d.kept_here_change(true, |l| l.things.push(thing("New"))).unwrap();
        assert_eq!(d.kept_here_list(&c).unwrap().things, [thing("New")]);
    }
}
