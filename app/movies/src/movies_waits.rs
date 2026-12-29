//! What a person changes in a shared library (docs/design/movies.md, Shared
//! libraries), and in their own while this device has not looked at storage
//! yet: kept in the account's saves before the page is answered, shown
//! at once, and carried into the library behind the window, asked again by
//! itself until it is there, also after a lock or the app closed. Only a real
//! refusal is told, once: the library is no longer theirs to change, or its
//! boxes have no room.
use crate::movies::{mem, opened, pending, Job, Mem, Opened, ME};
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::saves::Stamp;
use commonty_app_device::sitting::Sitting;
use commonty_movies_store::waits::{Change, Made};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const AT: &str = ".commonty/movies/waits/";
// refusals no page has said yet
const REFUSED: &str = "refused";
const FIRST: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 2_000 });
const MOST: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });
// another device of the person's carries one only this long after it was made,
// and only just after a sync: the one it was made on may be gone for good
const LEFT: u64 = 600_000;

#[derive(Clone, Serialize, Deserialize)]
struct Waiting {
    space: String,
    // the device it was made on
    device: String,
    // in ms: the order they are carried in
    at: u64,
    // the title as it was called, for what is said of it
    title: String,
    change: Change,
    // the person was told that there is no room for it
    #[serde(default)]
    told: bool,
}

/// A change that was not made, as the page says it
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub(crate) struct Refused {
    pub(crate) title: String,
    /// what the person typed for it
    pub(crate) typed: Option<String>,
    /// no room there: it still waits, and goes once there is some
    pub(crate) room: bool,
}

/// What of it is under way, in this sitting
#[derive(Default)]
pub(crate) struct Going {
    running: bool,
    // something new since the last round
    asked: bool,
}

fn me(device: &Device) -> Result<String, String> {
    Ok(hex::encode(device.read_copy()?.device_key().public()))
}

// where a space's lie: the person's own under a name no library has
fn under(space: &str) -> String {
    format!("{AT}{}", if space == ME { "0".repeat(64) } else { space.to_string() })
}

/// Whether a change to the person's own library waits: no sync has ended here
/// for so long that storage is not known, or one before it waits still
pub(crate) fn late(device: &Device) -> Result<bool, String> {
    Ok(!current(device) || !kept(device, &under(ME))?.is_empty())
}

/// Whether storage is known well enough here to change the person's own library
pub(crate) fn current(device: &Device) -> bool {
    commonty_movies_store::Movies::current(device.movies_reader(ME).as_ref())
}

// those under a name, in the order they were made; one that does not
// read stays, and hides no other
fn kept(device: &Device, at: &str) -> Result<Vec<(String, Stamp, Waiting)>, String> {
    let saves = device.saves("movies");
    let mut out = Vec::new();
    for name in saves.names(at)? {
        let read = saves.read(&name).and_then(|t| t.map(|t| serde_json::from_slice::<Waiting>(&t.bytes).map(|w| (t.stamp, w)).map_err(|e| e.to_string())).transpose());
        match read {
            Ok(Some((stamp, w))) => out.push((name, stamp, w)),
            Ok(None) => {}
            Err(e) => eprintln!("movies: a change that waits does not read: {e}"),
        }
    }
    out.sort_by(|a, b| (a.2.at, &a.0).cmp(&(b.2.at, &b.0)));
    Ok(out)
}

/// What waits for a library being opened
pub(crate) fn of(device: &Device, space: &str) -> Result<Vec<Change>, String> {
    Ok(kept(device, &under(space))?.into_iter().map(|w| w.2.change).collect())
}

// the library shows what waits now
fn show(device: &Device, o: &Opened, space: &str) -> Result<(), String> {
    let all = of(device, space)?;
    o.lib.write().unwrap_or_else(|e| e.into_inner()).set_waiting(all)
}

/// On this device's disk when it returns, and shown; there as soon as can be
pub(crate) fn change(device: &Device, space: &str, o: &Opened, change: Change) -> Result<(), String> {
    let title = {
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        let t = m.library().titles.get(change.id()).ok_or("no such title")?;
        commonty_movies_core::meta::shown(m.details(&t.id), commonty_app_device::device::now() as i64).map_or_else(|| t.name.clone(), |f| f.title.clone())
    };
    let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, ms);
    // after every one that waits, whatever the clock says
    let at = kept(device, &under(space))?.last().map_or(clock, |l| clock.max(l.2.at + 1));
    let id = commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?;
    let name = format!("{}/{}", under(space), hex::encode(id));
    let w = Waiting { space: space.into(), device: me(device)?, at, title, change, told: false };
    device.saves("movies").save(&name, &serde_json::to_vec(&w).map_err(|e| e.to_string())?, None).map_err(|e| e.to_string())?;
    show(device, o, space)?;
    soon(device);
    Ok(())
}

/// What waits is carried now, behind the window
pub(crate) fn soon(device: &Device) {
    go(device, false);
}

/// The same after a sync: also what another device of theirs left
pub(crate) fn synced(device: &Device) {
    go(device, true);
}

fn go(device: &Device, fresh: bool) {
    let begins = mem(device, |m| {
        m.waits.asked = true;
        !std::mem::replace(&mut m.waits.running, true)
    });
    if begins == Some(true) && !device.behind("movies", move |s| rounds(s, fresh)) {
        mem(device, |m| m.waits.running = false);
    }
}

fn rounds(s: &Sitting, mut fresh: bool) {
    let mut pause = FIRST;
    while s.memory(|m: &mut Mem| m.waits.asked = false).is_some() {
        let left = round(s, std::mem::take(&mut fresh)).unwrap_or_else(|e| {
            eprintln!("movies: what waits for a library stays for now: {e}");
            true
        });
        let on = s.memory(|m: &mut Mem| {
            m.waits.running = left || m.waits.asked;
            m.waits.running
        });
        if on != Some(true) {
            return;
        }
        let until = Instant::now() + pause;
        pause = (pause * 2).min(MOST);
        while Instant::now() < until {
            match s.memory(|m: &mut Mem| m.waits.asked) {
                None => return,
                Some(true) => {
                    pause = FIRST;
                    break;
                }
                Some(false) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}

/// Whether the person may still change it. An error: not known now
pub(crate) fn may(device: &Device, space: &str) -> Result<bool, String> {
    match device.movies_rights(space) {
        Ok(r) if r["write"] == true => Ok(true),
        // not started, or its keys are not here yet
        Ok(r) if r["ready"] != true => Err("the library is not ready".into()),
        Ok(_) => Ok(false),
        Err(e) if commonty_app_device::shared::not_theirs(&e) => {
            mem(device, |m| m.rights.insert(space.into(), serde_json::json!({ "shared": true, "ready": true, "read": false, "write": false })));
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Whether an error says that there is no room: nothing passes by itself then
fn no_room(e: &str) -> bool {
    ["no room on the boxes", "storage allowance is full", "shared manifest is full", "too many files"].iter().any(|w| e.contains(w))
}

// a test can say that a library is full
#[cfg(all(test, unix))]
use crate::e2e_family::taken;
#[cfg(not(all(test, unix)))]
fn taken(_: &Device, b: &dyn commonty_movies_store::Blobs, c: &commonty_movies_store::waits::Carried) -> Result<Made, String> {
    commonty_movies_store::waits::carry(b, c, commonty_app_device::device::now() as i64)
}

enum Came {
    There,
    Gone,
    // it is kept so first, and carried in the next round
    Dated(Change),
    Not(String),
}

// Every one that can go now is carried; whether some are left
fn round(s: &Sitting, fresh: bool) -> Result<bool, String> {
    let device = s.device();
    // none ever: nothing is asked
    if !device.dir.join("movies").exists() {
        return Ok(false);
    }
    let (all, me) = (kept(device, AT)?, me(device)?);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let ours = |w: &Waiting| w.device == me || (fresh && now.saturating_sub(w.at) > LEFT);
    let films: Vec<Job> = opened(device, ME).and_then(|o| pending(&o))?.into_iter().collect();
    let spaces: BTreeSet<&str> = all.iter().filter(|w| ours(&w.2)).map(|w| w.2.space.as_str()).chain(films.iter().map(|j| j.space())).collect();
    let mut left = false;
    let mut films_go = false;
    for space in spaces {
        if !s.now() {
            return Ok(true);
        }
        let mine: Vec<_> = all.iter().filter(|w| w.2.space == space && ours(&w.2)).collect();
        // their own: once a sync has ended
        if space == ME && !current(device) {
            left = true;
            continue;
        }
        let theirs = match if space == ME { Ok(true) } else { may(device, space) } {
            Ok(y) => y,
            Err(e) => {
                eprintln!("movies: a shared library is asked again: {e}");
                left = true;
                continue;
            }
        };
        films_go |= films.iter().any(|j| j.space() == space);
        if mine.is_empty() {
            continue;
        }
        let o = opened(device, space)?;
        let mut over: Vec<&(String, Stamp, Waiting)> = Vec::new();
        if !theirs {
            // each unlaid while it is still known what it changed
            let mut no = Vec::new();
            for w in mine {
                o.lib.write().unwrap_or_else(|e| e.into_inner()).unlay(&w.2.change)?;
                if !w.2.change.by_the_app() {
                    no.push(refusal(&w.2, false));
                }
                over.push(w);
            }
            tell(device, no)?;
        } else {
            let carried: Vec<_> = {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                mine.iter().map(|w| m.carried(w.2.change.clone())).collect()
            };
            let done = device.with_movies(space, true, |b, _| {
                // of a title one of whose changes did not go, none after it goes
                let mut held = BTreeSet::new();
                Ok(mine.iter().zip(&carried).map(|(w, c)| {
                    if held.contains(w.2.change.id()) {
                        return Came::Not("one before it waits".into());
                    }
                    match taken(device, b, c) {
                        Ok(Made::There) => Came::There,
                        Ok(Made::Gone) => Came::Gone,
                        Ok(Made::Dated(change)) => {
                            held.insert(w.2.change.id());
                            Came::Dated(change)
                        }
                        Err(e) => {
                            held.insert(w.2.change.id());
                            Came::Not(e)
                        }
                    }
                }).collect::<Vec<_>>())
            });
            let done = done.unwrap_or_else(|e| mine.iter().map(|_| Came::Not(e.clone())).collect());
            for (w, came) in mine.into_iter().zip(done) {
                match came {
                    Came::There => over.push(w),
                    Came::Gone => {
                        if !w.2.change.by_the_app() {
                            o.lib.write().unwrap_or_else(|e| e.into_inner()).say_gone(vec![w.2.title.clone()])?;
                        }
                        over.push(w);
                    }
                    Came::Dated(change) => {
                        left = true;
                        let dated = serde_json::to_vec(&Waiting { change, ..w.2.clone() }).map_err(|e| e.to_string())?;
                        device.saves("movies").save(&w.0, &dated, Some(w.1)).map_err(|e| e.to_string())?;
                        show(device, &o, space)?;
                        s.memory(|m: &mut Mem| m.waits.asked = true);
                    }
                    Came::Not(e) => {
                        left = true;
                        eprintln!("movies: a change to a library waits: {e}");
                        if no_room(&e) && !w.2.told && !w.2.change.by_the_app() {
                            let told = serde_json::to_vec(&Waiting { told: true, ..w.2.clone() }).map_err(|e| e.to_string())?;
                            device.saves("movies").save(&w.0, &told, Some(w.1)).map_err(|e| e.to_string())?;
                            tell(device, vec![refusal(&w.2, true)])?;
                        }
                    }
                }
            }
        }
        let anew = over.iter().any(|w| w.2.change.typed().is_some());
        for w in &over {
            device.saves("movies").remove(&w.0, w.1).map_err(|e| e.to_string())?;
        }
        if !over.is_empty() {
            show(device, &o, space)?;
            device.tell_page("movies");
        }
        if theirs && anew {
            let space = space.to_string();
            device.behind("movies", move |s| s.device().movies_lookup(&serde_json::json!({ "space": space })));
        }
    }
    // films still to add there: they go on beside this, and are looked at again
    if films_go {
        left |= device.behind("movies", |s| s.device().movies_resume());
    }
    Ok(left)
}

fn refusal(w: &Waiting, room: bool) -> Refused {
    Refused { title: w.title.clone(), typed: w.change.typed().map(str::to_string), room }
}

fn read(m: &commonty_movies_store::Movies) -> Result<Vec<Refused>, String> {
    m.local(REFUSED)?.map_or(Ok(vec![]), |b| serde_json::from_slice(&b)).map_err(|e| e.to_string())
}

// the refusals no page has said yet, changed under the library's own turn
fn refusals(device: &Device, change: impl FnOnce(&mut Vec<Refused>)) -> Result<(), String> {
    let o = opened(device, ME)?;
    let m = o.lib.write().unwrap_or_else(|e| e.into_inner());
    let mut all = read(&m)?;
    change(&mut all);
    m.put_local(REFUSED, &serde_json::to_vec(&all).map_err(|e| e.to_string())?)
}

/// Refusals the page has not said yet: also after a lock
pub(crate) fn refused(device: &Device) -> Vec<Refused> {
    opened(device, ME).and_then(|o| read(&o.lib.read().unwrap_or_else(|e| e.into_inner()))).unwrap_or_else(|e| {
        eprintln!("movies: what was refused does not read: {e}");
        vec![]
    })
}

fn tell(device: &Device, more: Vec<Refused>) -> Result<(), String> {
    if !more.is_empty() {
        refusals(device, |all| all.extend(more))?;
        device.tell_page("movies");
    }
    Ok(())
}

/// The page said the first `n` of them
pub(crate) fn said(device: &Device, n: usize) -> Result<(), String> {
    refusals(device, |all| drop(all.drain(..n.min(all.len()))))
}
