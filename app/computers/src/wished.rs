//! Computers made with a desktop (docs/design/compute.md, A desktop): a new
//! one cannot be logged in to until it has started, so the wish is kept on
//! this device, and the desktop (desktop.rs) installed there once it answers.
//! An app closed or locked before that goes on when it is unlocked.
use crate::computers::ComputersExt;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// sealed to the device's key, beside the last list
const KEPT: &str = "computers-desktops";
/// a new computer is looked at this often, this many times; after that at
/// every look at all of them (kept.rs)
const EVERY: Duration = Duration::from_secs(10);
const LOOKS: u32 = 90;
/// an install that failed is begun again until it failed this often: the page
/// then says why
const FAILS: u32 = 3;

#[derive(Default)]
struct Wishes {
    who: String,
    ids: BTreeSet<String>,
    /// one waits for them now
    waits: bool,
    /// held while they are written: the last change is the last written
    writes: Arc<Mutex<()>>,
}
impl OfSitting for Wishes {
    const APP: &'static str = "computers";
}

fn wishes<T>(s: &Sitting, who: &str, f: impl FnOnce(&mut Wishes) -> T) -> Option<T> {
    if s.memory(|w: &mut Wishes| w.who == who) == Some(false) {
        let kept = s.device().unsealed(KEPT, who).map(|v| v["ids"].clone());
        let ids: BTreeSet<String> = kept.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        s.memory(|w: &mut Wishes| if w.who != who {
            *w = Wishes { who: who.into(), ids, ..Wishes::default() };
        });
    }
    s.memory(f)
}

fn set(s: &Sitting, who: &str, id: &str, on: bool) {
    let Some(writes) = wishes(s, who, |w| w.writes.clone()) else { return };
    let _one = writes.lock().unwrap_or_else(|e| e.into_inner());
    let new = wishes(s, who, |w| {
        let new = if on { w.ids.insert(id.into()) } else { w.ids.remove(id) };
        new.then(|| w.ids.clone())
    });
    if let Some(Some(ids)) = new {
        s.device().seal_kept(KEPT, &json!({ "who": who, "ids": ids }));
    }
}

/// The new computer `id` is to have a desktop
pub fn wish(s: &Sitting, who: &str, id: &str) {
    set(s, who, id, true);
    look(s, who);
}

/// It has one, or its owner sees to it
pub fn over(s: &Sitting, who: &str, id: &str) {
    set(s, who, id, false);
}

/// Whether `id` is to have one, and whether that is waited for now
pub fn of(s: &Sitting, who: &str, id: &str) -> (bool, bool) {
    wishes(s, who, |w| (w.ids.contains(id), w.waits)).unwrap_or_default()
}

// one look at each: those that need no other. `list` is None where the
// controller did not say what there is now
fn round(ids: &BTreeSet<String>, list: Option<&[Value]>, fails: &mut BTreeMap<String, u32>, told: &mut dyn FnMut(&str, &str, &str) -> Result<Value, String>) -> Vec<String> {
    let Some(list) = list else { return vec![] };
    ids.iter().filter(|id| {
        let Some(c) = list.iter().find(|c| c["id"] == id.as_str()) else { return true };
        if matches!(c["state"].as_str(), Some("trash" | "purging")) {
            return true;
        }
        if c["state"] != "running" {
            return false;
        }
        let name = c["name"].as_str().unwrap_or_default();
        // not reached yet: it is looked at again
        let Ok(v) = told(id, name, "state") else { return false };
        match v["state"].as_str() {
            Some("ready") => return true,
            Some("installing") => return false,
            Some("failed") => {
                let n = fails.entry((*id).clone()).or_default();
                *n += 1;
                if *n >= FAILS {
                    return true;
                }
            }
            _ => {}
        }
        if let Err(e) = told(id, name, "install") {
            eprintln!("computers: a desktop for {id}: {e}");
        }
        false
    }).cloned().collect()
}

/// Those wished for and not there yet, installed behind the page
pub fn look(s: &Sitting, who: &str) {
    let begins = wishes(s, who, |w| {
        let begins = !w.waits && !w.ids.is_empty();
        w.waits |= begins;
        begins
    });
    if begins != Some(true) {
        return;
    }
    let me = who.to_string();
    let went = s.device().behind("computers", move |s| {
        // a panic ends the wait, and never leaves it on
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wait(s, &me)));
        s.memory(|w: &mut Wishes| w.waits = false);
    });
    if !went {
        s.memory(|w: &mut Wishes| w.waits = false);
    }
}

fn wait(s: &Sitting, who: &str) {
    let d: &Device = s.device();
    let mut fails = BTreeMap::new();
    for _ in 0..LOOKS {
        // none left, and no wish made since that this one would miss
        let ids = wishes(s, who, |w| {
            w.waits = !w.ids.is_empty();
            w.ids.clone()
        }).unwrap_or_default();
        if ids.is_empty() || !s.now() || commonty_app_device::hooks::stopping() {
            return;
        }
        let list = match d.computers_listed(s, who) {
            Ok((all, None)) => Some(crate::computers::computers_only(&all, who)),
            _ => None,
        };
        for id in round(&ids, list.as_deref(), &mut fails, &mut |id, name, what| crate::desktop::told(d.computer_door(id, name)?.login(), what)) {
            over(s, who, &id);
        }
        std::thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_app_device::testing;

    #[test]
    fn a_new_computer_gets_its_desktop_once_it_answers() {
        let ids: BTreeSet<String> = ["a".to_string()].into();
        let one = |state: &str| vec![json!({ "id": "a", "name": "dev", "state": state })];
        let mut fails = BTreeMap::new();
        // what it says when asked, and what it was told
        let mut go = |list: Option<&[Value]>, says: Result<&str, &str>| {
            let mut did = vec![];
            let done = round(&ids, list, &mut fails, &mut |id, name, what| {
                assert_eq!((id, name), ("a", "dev"));
                did.push(what.to_string());
                says.map(|s| json!({ "state": s })).map_err(String::from)
            });
            (done.len(), did.join(" "))
        };
        // not there to log in to: nothing is asked of it, and the wish stays
        assert_eq!(go(None, Ok("none")), (0, "".into()));
        assert_eq!(go(Some(&one("starting")), Ok("none")), (0, "".into()));
        assert_eq!(go(Some(&one("stopped")), Ok("none")), (0, "".into()));
        assert_eq!(go(Some(&one("running")), Err("not reached")), (0, "state".into()));
        // there: begun once, and waited for
        assert_eq!(go(Some(&one("running")), Ok("none")), (0, "state install".into()));
        assert_eq!(go(Some(&one("running")), Ok("installing")), (0, "state".into()));
        assert_eq!(go(Some(&one("running")), Ok("ready")), (1, "state".into()));
        // one that fails is begun again, and not for ever
        assert_eq!(go(Some(&one("running")), Ok("failed")), (0, "state install".into()));
        assert_eq!(go(Some(&one("running")), Ok("failed")), (0, "state install".into()));
        assert_eq!(go(Some(&one("running")), Ok("failed")), (1, "state".into()));
        // deleted meanwhile
        assert_eq!(go(Some(&one("trash")), Ok("none")), (1, "".into()));
        assert_eq!(go(Some(&[]), Ok("none")), (1, "".into()));
    }

    #[test]
    fn a_wish_outlasts_the_app_and_is_its_accounts_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _slow) = testing::with_slow_box(&tmp.path().join("desktop"));
        let s = d.this_sitting().unwrap();
        d.with_client(|c| { crate::computers::keep_key(&s, c); Ok(()) }).unwrap();
        set(&s, "ann", "a", true);
        set(&s, "ann", "b", true);
        set(&s, "ann", "a", false);
        // as another start of the app finds it
        s.memory(|w: &mut Wishes| *w = Wishes::default());
        assert_eq!(of(&s, "ann", "b"), (true, false));
        assert_eq!(of(&s, "ann", "a"), (false, false));
        assert_eq!(of(&s, "bob", "b"), (false, false));
        let raw = std::fs::read(d.dir.join(KEPT)).unwrap();
        assert!(!raw.windows(3).any(|w| w == b"ann"), "it is sealed");
    }
}
