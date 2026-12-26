//! What an issue or a project links to in the person's other apps: pages,
//! files and photos, by their titles as this device can open them. Projects
//! knows none of those apps; the app gives it a `Beside` (app/tauri). A title
//! is read with no memory in hand and behind the window, so a look at an
//! issue never waits for another app
use super::{with, Device, Open, Value, APP};
use commonty_projects::links::{self, From, Library, To};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

/// A page, file or photo: its kind (`page`, `file` or `photo`) and its id there
pub type Thing = (&'static str, String);

/// The person's pages, files and photos
pub trait Beside: Send + Sync {
    /// The titles of these; one that cannot be opened here is left out
    fn titles(&self, device: &Device, of: &BTreeSet<Thing>) -> Result<BTreeMap<Thing, String>, String>;
    /// Those whose title holds `text`, the best to offer first
    fn offer(&self, device: &Device, text: &str) -> Result<Vec<(Thing, String)>, String>;
}

static BESIDE: OnceLock<Box<dyn Beside>> = OnceLock::new();

/// The app's other apps given to Projects, once, as it starts
pub fn beside(b: Box<dyn Beside>) {
    let _ = BESIDE.set(b);
}

pub(crate) fn here() -> bool {
    BESIDE.get().is_some()
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Titles(BTreeMap<Thing, String>);

impl Library for Titles {
    fn page_title(&self, page: &str) -> Option<String> {
        self.0.get(&("page", page.into())).cloned()
    }
    fn file_name(&self, file: &str, photo: bool) -> Option<String> {
        self.0.get(&(if photo { "photo" } else { "file" }, file.into())).cloned()
    }
    // what is offered is asked of the apps themselves (`offer`)
    fn offer(&self) -> Vec<(String, String, String)> {
        vec![]
    }
}

fn thing(to: &To) -> Option<Thing> {
    match to {
        To::Page { page } => Some(("page", page.clone())),
        To::File { file, photo } => Some((if *photo { "photo" } else { "file" }, file.clone())),
        _ => None,
    }
}

/// What the picker offers
pub(crate) fn offer(device: &Device, text: &str) -> Result<Value, String> {
    device.unlocked_here()?;
    let found = BESIDE.get().ok_or("nothing to link")?.offer(device, text.trim())?;
    Ok(json!({ "items": found.into_iter().map(|((kind, id), title)| json!({ "id": id, "title": title, "kind": kind })).collect::<Vec<_>>() }))
}

/// Before a link is made: whether what it leads to can be opened here is
/// known first
pub(crate) fn before(device: &Device, who: &str, action: &Value) -> Result<(), String> {
    if action["do"] != "link" || !here() {
        return Ok(());
    }
    let Some(t) = serde_json::from_value::<To>(action["to"].clone()).ok().as_ref().and_then(thing) else { return Ok(()) };
    with(device, who, |_| ())?;
    read(device, BTreeSet::from([t])).map(|_| ())
}

/// After a look at an issue's or a project's links: their titles are read
/// again behind the window, which draws again if one changed
pub(crate) fn after(device: &Device, action: &Value) {
    let id = action["id"].as_str().unwrap_or("").to_string();
    let from = match action["do"].as_str() {
        Some("issueLinks") => From::Issue(id),
        Some("projectLinks") => From::Project(id),
        _ => return,
    };
    if !here() {
        return;
    }
    let linked = |o: &mut Open| -> BTreeSet<Thing> {
        o.ws.iter().flat_map(|w| &w.teams).flat_map(|e| links::links(&e.team)).filter(|l| l.from == from).filter_map(|l| thing(&l.to)).collect()
    };
    let of = device.this_sitting().and_then(|s| s.memory(linked)).unwrap_or_default();
    if of.is_empty() {
        return;
    }
    device.behind(APP, move |s| match read(s.device(), of) {
        Ok(true) => s.device().tell_page(APP),
        Ok(false) => {}
        // what was read before stands; the next look reads again
        Err(e) => eprintln!("projects: titles of what is linked: {e}"),
    });
}

/// The titles of these read and held for the workspace; whether one changed
fn read(device: &Device, of: BTreeSet<Thing>) -> Result<bool, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    let mut got = BESIDE.get().ok_or("nothing to link")?.titles(device, &of)?;
    sitting
        .memory(|o: &mut Open| {
            let was = o.titles.clone();
            for t in of {
                match got.remove(&t) {
                    Some(title) => o.titles.0.insert(t, title),
                    None => o.titles.0.remove(&t),
                };
            }
            if o.titles == was {
                return false;
            }
            if let Some(w) = o.ws.as_mut() {
                w.library = Arc::new(o.titles.clone());
            }
            true
        })
        .ok_or_else(|| "locked".into())
}
