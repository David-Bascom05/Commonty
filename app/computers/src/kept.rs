//! Computers' saves on this device: what the page asks of them, and the daily
//! look at every computer (saves.rs does the work).
use crate::computers::ComputersExt;
use crate::saves::{self, Mine, Source, Step};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_storage::Error;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;
use zeroize::Zeroizing;

/// the computers are looked at this often while the app runs, and one whose
/// save failed is tried again after as long
const PASS_EVERY: u64 = 1800;
/// one off for a save being put on it is looked at again after so long
const SOON: u64 = 660;
/// an ask that did not reach its box is made again this many times
const TRIES: u32 = 4;

/// What is under way, by computer
#[derive(Default)]
struct Board {
    passed: u64,
    by: BTreeMap<String, Doing>,
}
impl OfSitting for Board {
    const APP: &'static str = "computers";
}

#[derive(Clone, Default)]
struct Doing {
    /// `save`, `back` or `create`; None: it ended
    what: Option<&'static str>,
    /// by itself: the page hears of it once it has something to do
    looks: bool,
    step: Step,
    /// why the last one did not work, and what it was
    error: Option<(&'static str, String)>,
}

struct Live<'a> {
    sitting: &'a Sitting,
    username: &'a str,
}

impl Live<'_> {
    fn on(&self) -> Result<&Device, String> {
        if self.here() { Ok(self.sitting.device()) } else { Err("locked".into()) }
    }
}

impl Source for Live<'_> {
    fn here(&self) -> bool {
        self.sitting.now() && !commonty_app_device::hooks::stopping()
    }
    fn mine(&self, id: &str) -> Result<Mine, String> {
        let c = self.on()?.computer_by_id(self.sitting, self.username, id)?;
        if c["trashed"].as_u64().unwrap_or(0) != 0 || c["purging"] == true {
            return Err("it is in Trash".into());
        }
        Ok(Mine {
            id: id.into(),
            name: c["name"].as_str().unwrap_or_default().into(),
            os: c["os"].as_str().unwrap_or_default().into(),
            running: c["running"] == true,
            pending: c["pending"].is_string(),
            failed: c["failed"].as_str().filter(|f| !f.is_empty() && c["resizeFailed"] != true).map(String::from),
            cores: c["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0,
            memory: (c["memory"].as_u64().unwrap_or(0) >> 20) as f64 / 1024.0,
        })
    }
    fn change(&self, id: &str, what: &str) -> Result<(), String> {
        self.on()?.computer_changed(self.sitting, self.username, &json!({ "id": id, "do": what })).map(|_| ())
    }
    fn ask(&self, id: &str, ask: &Value, wait: Duration) -> Result<Value, String> {
        let mut tried = 0;
        loop {
            let r = self.on()?.computer_box_ask(self.sitting, self.username, id, Some(ask), wait).map(|r| r.1);
            tried += 1;
            match r {
                // its connection went: what a box did twice is as once
                Err(e) if tried < TRIES && (e.contains("not connected") || e.contains("closed") || e.contains("did not answer") || e.contains("timed out") || e.contains("took too long") || e.contains("not answering")) => self.sleep(Duration::from_secs(5 * u64::from(tried))),
                // a box from before saves knows no such ask
                Err(e) if e == "not an ask" => return Err("its box does not do backups yet: it needs its next update".into()),
                r => return r,
            }
        }
    }
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.on()?.with_client(|c| c.get(path).map_err(|e| match e {
            Error::NotFound(_) => "a part of that save is missing".to_string(),
            e => e.to_string(),
        }))
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.on()?.by("computers").with_client_lent(|c| {
            c.put(path, bytes).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }
    fn list(&self, prefix: &str) -> Result<BTreeMap<String, u64>, String> {
        self.on()?.with_client(|c| Ok(c.list_under(prefix).into_iter().map(|l| (l.name, l.size)).collect()))
    }
    fn remove(&self, paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        self.on()?.by("computers").with_client_lent(|c| {
            c.delete_all(paths).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }
    fn back(&self, paths: &[String]) -> Result<(), String> {
        self.on()?.by("computers").with_client_lent(|c| {
            for p in paths {
                let last = c.versions_of(p).into_iter().filter(|v| !v.deleted && !c.is_forgotten(v.id)).max_by_key(|v| (v.time, v.id.device, v.id.seq));
                let last = last.ok_or("it is not in the storage's history")?;
                c.restore(p, last.id).map_err(|e| e.to_string())?;
            }
            c.save().map_err(|e| e.to_string())
        })
    }
    fn hear(&self) -> Result<bool, String> {
        self.on()?.sync_whole()
    }
    fn room(&self) -> Result<(u64, u64), String> {
        self.on()?.storage_usage().map(|u| (u.used, u.limit))
    }
    fn waiting(&self) -> usize {
        self.on().and_then(|d| d.with_client(|c| Ok(c.waiting_uploads().max(usize::from(c.unsent()))))).unwrap_or(usize::MAX)
    }
    fn now(&self) -> u64 {
        now()
    }
    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
    fn tell(&self, id: &str, step: Step) {
        self.sitting.memory(|b: &mut Board| {
            if let Some(d) = b.by.get_mut(id) {
                d.step = step;
            }
        });
    }
}

/// One thing at a time per computer; whether this one may begin
fn begin(sitting: &Sitting, id: &str, what: &'static str, looks: bool) -> bool {
    sitting.memory(|b: &mut Board| {
        let d = b.by.entry(id.into()).or_default();
        if d.what.is_some() {
            return false;
        }
        // what went wrong is said until its owner does something about it
        let error = d.error.take().filter(|_| looks);
        *d = Doing { what: Some(what), looks, error, ..Doing::default() };
        true
    }) == Some(true)
}

fn end(sitting: &Sitting, id: &str, r: Result<(), String>) {
    if let Err(e) = &r {
        eprintln!("computers: a save of {id}: {e}");
    }
    sitting.memory(|b: &mut Board| {
        let d = b.by.entry(id.into()).or_default();
        let what = d.what.unwrap_or("save");
        // a look that finds nothing wrong takes back only what it said itself
        let error = match r {
            Err(e) => Some((what, e)),
            Ok(()) => d.error.take().filter(|e| d.looks && (what, e.0) != ("save", "save")),
        };
        *d = Doing { error, ..Doing::default() };
    });
}

/// `f` behind the page, as what is under way on the computer `id`
fn behind(sitting: &Sitting, username: &str, id: &str, what: &'static str, f: impl FnOnce(&Live) -> Result<(), String> + Send + 'static) -> Result<(), String> {
    if !begin(sitting, id, what, false) {
        return Err("a backup of it is under way".into());
    }
    let (id, username) = (id.to_string(), username.to_string());
    let went = sitting.device().behind("computers", move |s| {
        // a panic is a failure, never one under way for ever
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&Live { sitting: s, username: &username })));
        end(s, &id, r.unwrap_or_else(|_| Err("it failed".into())));
    });
    if went { Ok(()) } else { Err("locked".into()) }
}

/// The page's asks: a computer's saves, all that is kept, and what to do
pub fn told(d: &Device, sitting: &Sitting, username: &str, a: &Value) -> Result<Value, String> {
    let live = Live { sitting, username };
    let id = |k: &str| a[k].as_str().filter(|i| i.len() == 16 && i.bytes().all(|b| b.is_ascii_hexdigit())).map(String::from).ok_or("which computer");
    let which = || Ok::<_, String>((a["at"].as_u64().ok_or("which save")?, a["save"].as_str().ok_or("which save")?.to_string()));
    match a["do"].as_str().unwrap_or_default() {
        "saves" => {
            let id = id("id")?;
            let doing = sitting.memory(|b: &mut Board| b.by.get(&id).cloned()).flatten().unwrap_or_default();
            let what = doing.what.filter(|_| !doing.looks || !doing.step.what.is_empty());
            let mut v = shown(&saves::saves(&live, &id)?, what, &doing.step, doing.error.as_ref().map(|(w, e)| (*w, e.as_str())));
            v["bytes"] = json!(saves::bytes(&live, &id)?);
            Ok(v)
        }
        "savesKept" => {
            let (list, _) = d.computers_listed(sitting, username)?;
            let known: BTreeMap<String, String> = crate::computers::computers_only(&list, username).iter()
                .filter_map(|c| Some((c["id"].as_str()?.to_string(), c["name"].as_str()?.to_string()))).collect();
            let mut out = vec![];
            for id in saves::computers(&live)? {
                let all = saves::saves(&live, &id)?;
                let at = all.first().map(|a| a.0);
                let last = all.first().ok_or_else(String::new).and_then(|(at, save)| saves::read(&live, &id, *at, save));
                let name = known.get(&id).cloned().or(last.as_ref().ok().map(|s| s.name.clone())).unwrap_or_else(|| id.clone());
                let gib = |n: &str| last.as_ref().map(|s| s.disks[n].bytes >> 30).unwrap_or(0);
                out.push(json!({ "id": id, "name": name, "here": known.contains_key(&id), "at": at, "count": all.len(), "bytes": saves::bytes(&live, &id)?,
                    "os": last.as_ref().ok().map(|s| s.os.clone()), "cores": last.as_ref().ok().map(|s| s.cores), "memory": last.as_ref().ok().map(|s| s.memory),
                    "disk": gib("root") + gib("home") }));
            }
            Ok(json!({ "computers": out }))
        }
        "saveNow" => {
            let id = id("id")?;
            let of = id.clone();
            behind(sitting, username, &id, "save", move |l| saves::take(l, &of, true).map(|_| ()))?;
            Ok(json!({ "doing": true }))
        }
        "goBack" => {
            let (id, (at, save)) = (id("id")?, which()?);
            // it takes the place of what is on the computer
            d.ask_again(&a["pin"].as_str().map(|p| Zeroizing::new(p.to_string())))?;
            let of = id.clone();
            behind(sitting, username, &id, "back", move |l| saves::put_back(l, &of, at, &save, &of, true))?;
            Ok(json!({ "doing": true }))
        }
        // what a save alone takes, or every one of a computer's without `save`
        "saveSize" => {
            let id = id("id")?;
            Ok(json!({ "bytes": if a["save"].is_null() { saves::bytes(&live, &id)? } else { saves::taking(&live, &id, &[which()?])? } }))
        }
        "deleteSaves" => {
            let id = id("id")?;
            let gone = if a["save"].is_null() { saves::saves(&live, &id)? } else { vec![which()?] };
            if !begin(sitting, &id, "delete", false) {
                return Err("a backup of it is under way".into());
            }
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| saves::delete(&live, &id, &gone))).unwrap_or_else(|_| Err("it failed".into()));
            end(sitting, &id, Ok(()));
            let packs = r?;
            // nobody waits for the other devices' word
            let username = username.to_string();
            d.behind("computers", move |s| {
                if let Err(e) = saves::deleted(&Live { sitting: s, username: &username }, &id, &packs) {
                    eprintln!("computers: whether a save made meanwhile needs what was deleted is not known: {e}");
                }
            });
            Ok(json!({ "deleted": gone.len() }))
        }
        // a new computer with a save on it: whether the one it was taken from
        // is there, in Trash or gone with its box
        "createFrom" => {
            let (from, (at, save)) = (id("from")?, which()?);
            let s = saves::read(&live, &from, at, &save)?;
            let mut a = a.clone();
            a["image"] = json!(s.os);
            let c = d.computer_made(sitting, username, &a, Some((s.disks["root"].bytes, s.disks["home"].bytes)))?;
            let id = c["id"].as_str().ok_or("the controller said something else")?.to_string();
            let to = id.clone();
            behind(sitting, username, &id, "create", move |l| saves::put_back(l, &from, at, &save, &to, false))?;
            Ok(crate::computers::shown(&c, username))
        }
        other => Err(format!("{other:?}: not a computers action")),
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl crate::keys::Door for Live<'_> {
    fn stored(&self) -> Result<Vec<crate::keys::Kept>, String> {
        match self.on()?.computer_keys()? {
            (_, Some(e)) => Err(e),
            (all, None) => Ok(all),
        }
    }
    fn store(&self, key: &crate::keys::Kept) -> Result<(), String> {
        self.on()?.computer_key_add(key)
    }
    fn sent(&self) -> bool {
        self.waiting() == 0
    }
    fn gone(&self) -> Result<std::collections::BTreeSet<u64>, String> {
        self.on()?.devices_gone()
    }
    fn own(&self) -> Result<ed25519_dalek::SigningKey, String> {
        self.on()?.ssh_key()
    }
    fn now(&self) -> u64 {
        now()
    }
    fn login(&self, id: &str, keys: &[ed25519_dalek::SigningKey], script: &str) -> Result<(), crate::keys::No> {
        let door = self.on().and_then(|d| d.computer_door(id, &self.mine(id)?.name)).map_err(crate::keys::No::Else)?;
        door.by(keys).run(script)
    }
}

/// Computers that let in none of this device's keys, of which the account has
/// none: tried once while unlocked
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Default)]
struct Closed(std::collections::BTreeSet<String>);
#[cfg(any(target_os = "linux", target_os = "macos"))]
impl OfSitting for Closed {
    const APP: &'static str = "computers";
}

// a running computer's key, stored or changed where that is due (keys.rs);
// whether to look again soon
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn key_looked(live: &Live, id: &str) -> bool {
    use crate::keys::Look;
    if live.sitting.memory(|c: &mut Closed| c.0.contains(id)) != Some(false) {
        return false;
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::keys::look(live, id))).unwrap_or_else(|_| Err("it failed".into())) {
        Ok(Look::Fine) => {}
        Ok(Look::Later) => return true,
        Ok(Look::Closed) => {
            if live.on().and_then(|d| d.computer_keys()).is_ok_and(|(all, e)| e.is_none() && !all.iter().any(|k| k.of == id)) {
                live.sitting.memory(|c: &mut Closed| c.0.insert(id.into()));
            }
        }
        Err(e) => eprintln!("computers: the key of {id}: {e}"),
    }
    false
}

/// When each computer's apps were last looked at, while unlocked
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Default)]
struct Apps(BTreeMap<String, u64>);
#[cfg(any(target_os = "linux", target_os = "macos"))]
impl OfSitting for Apps {
    const APP: &'static str = "computers";
}

// a running computer's apps, brought up to date once a day (apps.rs)
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn apps_looked(live: &Live, id: &str) {
    apps_day(live.sitting, id, now(), &|| {
        let m = live.mine(id)?;
        let door = live.on()?.computer_door(id, &m.name)?;
        crate::apps::looked(&|| door.login())
    });
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn apps_day(sitting: &Sitting, id: &str, at: u64, looked: &dyn Fn() -> Result<usize, String>) {
    if sitting.memory(|a: &mut Apps| a.0.get(id).is_some_and(|was| at < was.saturating_add(86400))) != Some(false) {
        return;
    }
    match looked() {
        // one that was not reached is looked at again at the next pass
        Ok(_) => drop(sitting.memory(|a: &mut Apps| a.0.insert(id.into(), at))),
        Err(e) => eprintln!("computers: the apps of {id}: {e}"),
    }
}

/// One computer's saves as the page shows them
pub fn shown(all: &[(u64, String)], what: Option<&str>, step: &Step, error: Option<(&str, &str)>) -> Value {
    json!({ "saves": all.iter().map(|(at, save)| json!({ "at": at, "save": save })).collect::<Vec<_>>(), "doing": what, "step": step,
        "error": error.map(|e| e.1), "failed": error.map(|e| e.0) })
}

/// Every computer looked at, one after the other, behind the screen: one left
/// off by an app that went away is mended, and with `daily` each is saved
pub fn tick(d: &Device, daily: bool) {
    let Some(sitting) = d.this_sitting() else { return };
    let due = sitting.memory(|b: &mut Board| {
        let due = now() >= b.passed.saturating_add(PASS_EVERY);
        if due {
            b.passed = now();
        }
        due
    });
    if due != Some(true) {
        return;
    }
    d.behind("computers", move |s| {
        let Ok(username) = s.device().username() else { return };
        let Ok((list, _)) = s.device().computers_listed(s, &username) else { return };
        let live = Live { sitting: s, username: &username };
        let mut soon = false;
        for c in crate::computers::computers_only(&list, &username) {
            let id = c["id"].as_str().unwrap_or_default();
            if matches!(c["state"].as_str(), Some("trash" | "purging")) || !live.here() {
                continue;
            }
            let look = |what: &'static str, f: &dyn Fn() -> Result<bool, String>| {
                if !begin(s, id, what, true) {
                    return false;
                }
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("it failed".into()));
                let on = r == Ok(true);
                end(s, id, r.map(|_| ()));
                on
            };
            // a running one was not left off: nothing is asked of its box
            let fine = c["state"] == "running" || look("back", &|| match saves::resume(&live, id) {
                Ok(saves::Left::Busy) => Ok(false),
                Ok(_) => Ok(true),
                // its box is not reached, or does no backups yet: the save says it
                Err(e) if e.contains("its box") => Ok(true),
                Err(e) => Err(e),
            });
            soon |= !fine;
            if fine && daily {
                look("save", &|| saves::pass(&live, id).map(|_| true));
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            if c["state"] == "running" && live.here() {
                soon |= key_looked(&live, id);
                if daily {
                    apps_looked(&live, id);
                }
            }
        }
        // a long pass is not followed by another at once
        s.memory(|b: &mut Board| b.passed = if soon { (now() + SOON).saturating_sub(PASS_EVERY) } else { now() });
    });
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_app_device::testing;

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn apps_are_looked_at_once_a_day_and_again_soon_when_not_reached() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = testing::with_slow_box(tmp.path());
        let sitting = d.this_sitting().unwrap();
        let asked = std::cell::Cell::new(0);
        let look = |id: &str, at: u64, r: Result<usize, String>| {
            let was = asked.get();
            apps_day(&sitting, id, at, &|| {
                asked.set(asked.get() + 1);
                r.clone()
            });
            asked.get() > was
        };
        let day = 86400;
        assert!(look("a", day, Err("the computer does not answer".into())));
        assert!(look("a", day + PASS_EVERY, Ok(0)));
        assert!(!look("a", day + 2 * PASS_EVERY, Ok(0)), "seen today");
        assert!(look("b", day + 2 * PASS_EVERY, Ok(1)), "each computer by itself");
        assert!(!look("a", 2 * day + PASS_EVERY - 1, Ok(0)));
        assert!(look("a", 2 * day + PASS_EVERY, Ok(0)));
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(!look("a", 9 * day, Ok(0)), "nothing is asked once locked");
    }

    // two real devices of one account on one box: a part the other deleted is
    // there again for both, and stays where the other's delete, made before it
    // heard of that, comes later
    #[test]
    fn a_part_brought_back_stays_whichever_device_deletes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = testing::with_slow_box(&tmp.path().join("desktop"));
        let mut other = testing::second(&d, &tmp.path().join("laptop"), &slow);
        let sitting = d.this_sitting().unwrap();
        let live = Live { sitting: &sitting, username: "ann" };
        let hear = || while !live.hear().unwrap() {};
        let (a, b) = (format!("{}x/packs/a", saves::FOLDER), format!("{}x/packs/b", saves::FOLDER));
        live.write(&a, b"one part").unwrap();
        live.write(&b, b"another").unwrap();
        hear();
        other.sync().unwrap();

        // heard of, then brought back
        other.delete_all(std::slice::from_ref(&a)).unwrap();
        other.save().unwrap();
        other.sync().unwrap();
        hear();
        assert_eq!(live.list(saves::FOLDER).unwrap().into_keys().collect::<Vec<_>>(), [b.as_str()]);
        live.back(std::slice::from_ref(&a)).unwrap();
        hear();
        other.sync().unwrap();
        assert_eq!(live.read(&a).unwrap(), b"one part");
        assert_eq!(other.get(&a).unwrap(), b"one part");

        // deleted and brought back here, while the other deletes what it knew
        live.remove(std::slice::from_ref(&b)).unwrap();
        live.back(std::slice::from_ref(&b)).unwrap();
        other.delete_all(std::slice::from_ref(&b)).unwrap();
        other.save().unwrap();
        other.sync().unwrap();
        hear();
        other.sync().unwrap();
        assert_eq!(live.read(&b).unwrap(), b"another");
        assert_eq!(other.get(&b).unwrap(), b"another");
        assert_eq!(live.list(saves::FOLDER).unwrap().len(), 2);

        // one that never was is said
        assert!(live.back(&[format!("{}x/packs/c", saves::FOLDER)]).is_err());
    }
    // a key stored on one device opens the computer from another of the
    // account, and one that left is known to be gone
    #[test]
    fn a_computers_key_is_every_devices() {
        use crate::keys;
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = testing::with_slow_box(&tmp.path().join("desktop"));
        let mut other = testing::second(&d, &tmp.path().join("laptop"), &slow);
        let sitting = d.this_sitting().unwrap();
        let live = Live { sitting: &sitting, username: "ann" };
        assert!(d.devices_gone().unwrap().is_empty());
        let k = keys::made("0123456789abcdef", 5, d.devices_gone().unwrap()).unwrap();
        d.computer_key_add(&k).unwrap();
        while !live.hear().unwrap() {}
        other.sync().unwrap();
        let got = keys::read(&keys::path(&k), &other.get(&keys::path(&k)).unwrap()).unwrap();
        assert!(got.key == k.key && got.of == k.of);
        // offered first, this device's own after it, and signed with
        let own = d.ssh_key().unwrap();
        assert_eq!(d.computer_offers(&k.of).unwrap(), [k.key.clone(), own.clone()]);
        assert_eq!(d.computer_offers("fedcba9876543210").unwrap(), [own]);
        // no backup of a computer is made of it
        assert!(saves::computers(&live).unwrap().is_empty());
        // the laptop leaves
        let laptop = d.with_client(|c| Ok(c.devices().into_iter().find(|d| !d.3).unwrap().0)).unwrap();
        d.by("computers").with_client_lent(|c| c.retire(&format!("{laptop:x}")).map_err(|e| e.to_string())).unwrap();
        assert_eq!(d.devices_gone().unwrap(), [laptop].into());
    }
}
