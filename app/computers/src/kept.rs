//! Computers' saves on this device: what the page asks of them, and the daily
//! look at every computer (saves.rs does the work).
use crate::computers::ComputersExt;
use crate::saves::{self, Mine, Source, Step};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_storage::Error;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// the computers are looked at this often while the app runs, and one whose
/// save failed is tried again after as long
const PASS_EVERY: u64 = 1800;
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
    step: Step,
    /// why the last one did not work
    error: Option<String>,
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
            failed: c["failed"].as_str().filter(|f| !f.is_empty()).map(String::from),
            cores: c["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0,
            memory: (c["memory"].as_u64().unwrap_or(0) >> 20) as f64 / 1024.0,
        })
    }
    fn change(&self, id: &str, what: &str) -> Result<(), String> {
        self.on()?.computer_changed(self.sitting, self.username, id, what).map(|_| ())
    }
    fn ask(&self, id: &str, ask: &Value, wait: Duration) -> Result<Value, String> {
        let mut tried = 0;
        loop {
            let r = self.on()?.computer_box_ask(self.sitting, self.username, id, Some(ask), wait).map(|r| r.1);
            tried += 1;
            match r {
                // its connection went: what a box did twice is as once
                Err(e) if tried < TRIES && (e.contains("not connected") || e.contains("closed") || e.contains("did not answer") || e.contains("timed out")) => self.sleep(Duration::from_secs(5 * u64::from(tried))),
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
    fn list(&self, prefix: &str) -> Result<BTreeSet<String>, String> {
        self.on()?.with_client(|c| Ok(c.list_under(prefix).into_iter().map(|l| l.name).collect()))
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
fn begin(sitting: &Sitting, id: &str, what: &'static str) -> bool {
    sitting.memory(|b: &mut Board| {
        let d = b.by.entry(id.into()).or_default();
        if d.what.is_some() {
            return false;
        }
        *d = Doing { what: Some(what), ..Doing::default() };
        true
    }) == Some(true)
}

fn end(sitting: &Sitting, id: &str, r: Result<(), String>) {
    if let Err(e) = &r {
        eprintln!("computers: a save of {id}: {e}");
    }
    sitting.memory(|b: &mut Board| b.by.insert(id.into(), Doing { error: r.err(), ..Doing::default() }));
}

/// `f` behind the page, as what is under way on the computer `id`
fn behind(sitting: &Sitting, username: &str, id: &str, what: &'static str, f: impl FnOnce(&Live) -> Result<(), String> + Send + 'static) -> Result<(), String> {
    if !begin(sitting, id, what) {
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
            // the daily look says nothing until it has something to do
            let what = doing.what.filter(|w| *w != "save" || !doing.step.what.is_empty());
            Ok(shown(&saves::saves(&live, &id)?, what, &doing.step, doing.error.as_deref()))
        }
        "savesKept" => {
            let (list, _) = d.computers_listed(sitting, username)?;
            let known: BTreeMap<String, String> = crate::computers::computers_only(&list, username).iter()
                .filter_map(|c| Some((c["id"].as_str()?.to_string(), c["name"].as_str()?.to_string()))).collect();
            let mut out = vec![];
            for id in saves::computers(&live)? {
                let all = saves::saves(&live, &id)?;
                let Some((at, save)) = all.first() else { continue };
                let last = saves::read(&live, &id, *at, save);
                let name = known.get(&id).cloned().or(last.as_ref().ok().map(|s| s.name.clone())).unwrap_or_else(|| id.clone());
                let gib = |n: &str| last.as_ref().map(|s| s.disks[n].bytes >> 30).unwrap_or(0);
                out.push(json!({ "id": id, "name": name, "here": known.contains_key(&id), "at": at, "count": all.len(),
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
            let of = id.clone();
            behind(sitting, username, &id, "back", move |l| saves::put_back(l, &of, at, &save, &of, true))?;
            Ok(json!({ "doing": true }))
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

/// One computer's saves as the page shows them
pub fn shown(all: &[(u64, String)], what: Option<&str>, step: &Step, error: Option<&str>) -> Value {
    json!({ "saves": all.iter().map(|(at, save)| json!({ "at": at, "save": save })).collect::<Vec<_>>(), "doing": what, "step": step, "error": error })
}

/// The daily saves: every computer looked at, one after the other, behind
/// the screen
pub fn tick(d: &Device) {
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
    d.behind("computers", |s| {
        let Ok(username) = s.device().username() else { return };
        let Ok((list, _)) = s.device().computers_listed(s, &username) else { return };
        let live = Live { sitting: s, username: &username };
        for c in crate::computers::computers_only(&list, &username) {
            let id = c["id"].as_str().unwrap_or_default();
            if matches!(c["state"].as_str(), Some("trash" | "purging")) || !live.here() || !begin(s, id, "save") {
                continue;
            }
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| saves::pass(&live, id)));
            end(s, id, r.unwrap_or_else(|_| Err("it failed".into())).map(|_| ()));
        }
        // a long pass is not followed by another at once
        s.memory(|b: &mut Board| b.passed = now());
    });
}
