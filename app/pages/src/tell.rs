//! Who named this person in a comment, told outside the app (docs/design/pages.md, Comments;
//! docs/design/notifications.md). Only people who can open a page have its comments, so nobody
//! else is ever told
use crate::pages::Named;
use commonty_app_device::device::Device;
use commonty_shared_notify::Note;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const APP: &str = "pages";
/// What was told of, by this device only
const TOLD: &str = ".commonty/pages-told";
const MOST: usize = 2_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Told {
    /// milliseconds: what was written before is not news here
    since: u64,
    told: BTreeMap<String, u64>,
}

impl Told {
    // those not told of yet, which are from now on
    fn new_of(&mut self, all: Vec<Named>) -> Vec<Named> {
        let new: Vec<Named> = all.into_iter().filter(|n| n.at >= self.since && self.told.insert(n.id.clone(), n.at).is_none()).collect();
        while self.told.len() > MOST {
            let Some((id, at)) = self.told.iter().min_by_key(|(_, at)| **at).map(|(i, at)| (i.clone(), *at)) else { break };
            self.told.remove(&id);
            self.since = self.since.max(at + 1);
        }
        new
    }
}

// (one that is not read is no reason to tell all of it again)
fn read(d: &Device) -> Result<Option<Told>, String> {
    let Some(b) = d.saves(APP).read_here(TOLD)? else { return Ok(None) };
    Ok(serde_json::from_slice(&b).ok())
}
fn keep(d: &Device, t: &Told) -> Result<(), String> {
    let b = serde_json::to_vec(t).map_err(|e| e.to_string())?;
    d.saves(APP).keep_here(TOLD, &b).map_err(|e| e.to_string())
}

/// Before anything comes in on a device that told of nothing yet: news starts now
pub(crate) fn begin(d: &Device, now: u64) {
    match read(d) {
        Ok(None) => if let Err(e) = keep(d, &Told { since: now, ..Told::default() }) { eprintln!("pages: what was told here: {e}"); },
        Ok(Some(_)) => {}
        Err(e) => eprintln!("pages: what was told here: {e}"),
    }
}

/// The comments that name this person, each told of once. `who(page, device)`: a writer's name
pub(crate) fn named(d: &Device, all: Vec<Named>, who: impl Fn(&str, &str) -> Option<String>) {
    if all.is_empty() { return; }
    let mut told = match read(d) { Ok(Some(t)) => t, Ok(None) => return, Err(e) => { eprintln!("pages: what was told here: {e}"); return; } };
    let new = told.new_of(all);
    if new.is_empty() { return; }
    // (kept first: told twice is worse than once too few)
    if let Err(e) = keep(d, &told) { eprintln!("pages: told of later: {e}"); return; }
    d.say(new.into_iter().map(|n| { let by = who(&n.page, &n.device); note(n, by) }).collect());
}

fn note(n: Named, by: Option<String>) -> Note {
    let page = if n.title.is_empty() { "Untitled" } else { &n.title };
    let place: Value = json!({ "page": n.page, "comment": n.thread });
    Note { app: APP, kind: "mentioned", title: format!("{} mentioned you in {page}", by.as_deref().unwrap_or("Someone")), id: n.id, text: n.text, place }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(id: &str, at: u64) -> Named { Named { id: id.into(), page: "p".into(), title: String::new(), thread: "t".into(), text: "@ravi?".into(), device: "aa".into(), at } }

    #[test]
    fn each_is_told_once_and_none_from_before() {
        let mut t = Told { since: 10, ..Told::default() };
        let ids = |l: Vec<Named>| l.into_iter().map(|n| n.id).collect::<Vec<_>>();
        assert_eq!(ids(t.new_of(vec![one("old", 9), one("a", 10), one("b", 12)])), ["a", "b"]);
        // changed later it is the same one
        assert!(t.new_of(vec![one("a", 20), one("old", 9)]).is_empty());
        for i in 0..MOST as u64 { t.new_of(vec![one(&format!("n{i}"), 100 + i)]); }
        assert_eq!(t.told.len(), MOST);
        assert!(t.new_of(vec![one("a", 20), one("b", 12)]).is_empty(), "one that is not kept any more is not news either");
        let n = note(one("a", 1), None);
        assert_eq!((n.title.as_str(), n.place), ("Someone mentioned you in Untitled", json!({ "page": "p", "comment": "t" })));
        assert_eq!(note(one("a", 1), Some("ann".into())).title, "ann mentioned you in Untitled");
    }
}
