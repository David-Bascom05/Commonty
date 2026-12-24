//! Pages (docs/design/pages.md): the window's `pages` command. The rules are
//! `pages.rs` (tested there against a map); this is storage and
//! this device's disk under them.
//!
//! Every edit is on this device's disk before the window's call returns,
//! through core's saves (app/device/src/saves.rs): one object for everything
//! typed in a document until core sends it, a moment after the typing
//! pauses. No call here waits for a sync or a box, and a failed save, a lock
//! or a crash loses nothing. This device also keeps a sealed copy of every
//! document in `pages/` of the app's folder, to open from.
//! Each update is signed with this device's key and written as an object of
//! its own, `.commonty/pages/<doc>/u/<device>/<seq>`, so two devices never
//! write one path; every sync reads what the others wrote, checking each
//! before it is taken. Choices (Settings, Pages) are one small file, the
//! later write standing
pub mod pages;
pub mod pages_boxes;
pub mod pages_md;
pub mod pages_pdf;

use crate::pages::{Objects, Pages, Saving};
use crate::pages_boxes::{Boxes, Disk};
use commonty_app_device::device::Device;
use commonty_app_device::saves::{folder, Folder};
use commonty_storage::keys::Key;
use commonty_storage::Client;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use commonty_app_device::sitting::OfSitting;

const PREFS: &str = ".commonty/pages-prefs";

// the open documents, while unlocked, with where this device keeps its copy
struct Open {
    pages: Pages,
    dir: PathBuf,
    seal: Key,
    device: [u8; 32],
}

#[derive(Default)]
struct Docs(Option<Open>);
impl OfSitting for Docs {
    const APP: &'static str = "pages";
}
impl Drop for Docs {
    // locked: every document is kept whole on this device, then leaves memory
    fn drop(&mut self) {
        if let Some(o) = self.0.take() { close(o); }
    }
}

fn read_prefs(p: &mut Pages, b: &Boxes) {
    if let Ok(bytes) = b.get(PREFS) {
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            p.prefs.resume = v["resume"].as_bool();
            p.prefs.shortcuts = v["shortcuts"].as_bool();
        }
    }
}

/// What the window may change in Pages: saved at once, and in storage within seconds
pub fn writes(action: &Value) -> bool {
    matches!(action["do"].as_str(), Some("edit" | "db_edit" | "comment_add" | "comment_reply" | "comment_resolve" | "add_page" | "duplicate" | "history_restore" | "import_folder" | "import_enex" | "move_page" | "delete_page" | "prefs" | "import"))
}

// what a lock does with open documents: kept whole on this device, then dropped
fn close(mut o: Open) {
    let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
    if let Err(e) = o.pages.save(&mut disk) {
        eprintln!("pages: could not keep the documents at the lock: {e}");
    }
}

/// The window's `pages` command
pub trait PagesExt {
    fn pages(&self, action: &Value) -> Result<Value, String>;
}

// Reads what this device kept, then storage's and what waits for it, into a fresh Pages
// What was kept here that cannot be read is set aside under a name of its own and said (Pages' `unreadable`);
// when it cannot even be set aside this is an error and Pages stays closed, so nothing is written over it
fn open_with(dir: PathBuf, client: &Client, saves: &Arc<Folder>) -> Result<Open, String> {
    let (me, seal) = (client.device_key().public(), client.device_key().seal_public());
    let mut pages = Pages::new(me);
    let mut b = Boxes::new(client, saves, &dir);
    pages.restore(&mut b)?;
    read_prefs(&mut pages, &b);
    if let Err(e) = pages.pull(&b) { eprintln!("pages: read what is stored: {e}"); }
    Ok(Open { pages, dir, seal, device: me })
}

// The open documents, held for the time of one call and never while the disk or a box is waited for
type Hold<'a> = dyn Fn(&mut dyn FnMut(&mut Option<Open>)) + 'a;

// Waits until what was given to core's saves is on this device's disk. What an object sent
// meanwhile did not take goes into the next one
fn settled(hold: &Hold, client: &Client, saves: &Arc<Folder>, mut saving: Vec<Saving>) -> Result<(), String> {
    let mut failed = Ok(());
    while !saving.is_empty() {
        let hows: Vec<_> = saving.iter().map(Saving::wait).collect();
        let mut next = Ok(vec![]);
        hold(&mut |d| {
            let Some(o) = d.as_mut() else { return };
            let again = saving.iter().zip(&hows).fold(false, |again, (s, how)| o.pages.ended(s, how) || again);
            if again { next = o.pages.after_edit(&mut Boxes::new(client, saves, &o.dir)); }
        });
        if let Some(e) = hows.into_iter().filter_map(Result::err).find(|e| !Pages::goes_on(e)) { failed = Err(e.to_string()); }
        saving = next?;
    }
    failed
}

impl PagesExt for Device {
    fn pages(&self, action: &Value) -> Result<Value, String> {
        self.unlocked_here()?;
        let s = self.this_sitting().ok_or("locked")?;
        let (client, saves) = (self.read_copy()?, folder(&self.storage_dir()));
        let (out, saving) = s.memory(|d: &mut Docs| {
            // what is kept here cannot be read nor set aside: closed, never written over
            if d.0.is_none() { d.0 = Some(open_with(self.dir.join("pages"), &client, &saves)?); }
            let Some(o) = d.0.as_mut() else { return Err("locked".to_string()) };
            let out = o.pages.handle(action)?;
            if !writes(action) { return Ok((out, Ok(vec![]))); }
            let saving = o.pages.after_edit(&mut Boxes::new(&client, &saves, &o.dir));
            if action["do"] == "prefs" {
                let prefs = json!({ "resume": o.pages.prefs.resume, "shortcuts": o.pages.prefs.shortcuts }).to_string();
                let mine = self.saves("pages");
                mine.save(PREFS, prefs.as_bytes(), mine.stamp(PREFS)?).map_err(|e| e.to_string())?;
            }
            Ok((out, saving))
        }).ok_or("locked")??;
        // on this device before the window hears back: a lock or a crash after this loses nothing
        let hold = |f: &mut dyn FnMut(&mut Option<Open>)| { s.memory(|d: &mut Docs| f(&mut d.0)); };
        saving.and_then(|v| settled(&hold, &client, &saves, v)).map_err(|e| format!("could not keep the change on this device: {e}"))?;
        Ok(out)
    }
}

// After a sync: what an edit's own save left is saved, what the other devices wrote comes in, and
// a snapshot goes out where one is due. A sync at unlock reaches what was kept before the page was
// opened: opened here, no rule that Pages must have been. Whether the first pages came with it
fn sync_docs(hold: &Hold, dir: &Path, client: &Client, saves: &Arc<Folder>) -> bool {
    let mut left = Ok(vec![]);
    let mut wanted = vec![];
    hold(&mut |d| {
        let kept = dir.join("pages");
        if d.is_none() && kept.exists() {
            match open_with(kept, client, saves) {
                Ok(open) => *d = Some(open),
                Err(e) => eprintln!("pages: {e}"),
            }
        }
        let Some(o) = d.as_mut() else { return };
        let mut b = Boxes::new(client, saves, &o.dir);
        left = o.pages.left(&mut b);
        wanted = o.pages.wanted(&b);
    });
    if let Err(e) = left.and_then(|v| settled(hold, client, saves, v)) { eprintln!("pages: left for the next sync: {e}"); }
    // read with the documents free: a box may take its time
    let got: std::collections::HashMap<_, _> = {
        let b = Boxes::new(client, saves, dir);
        wanted.into_iter().map(|p| { let read = b.get(&p); (p, read) }).collect()
    };
    let mut first = false;
    hold(&mut |d| {
        let Some(o) = d.as_mut() else { return };
        let mut b = Boxes::new(client, saves, &o.dir);
        b.got = got.clone();
        let none = o.pages.is_empty();
        if let Err(e) = o.pages.pull(&b).and_then(|_| o.pages.tidy(&mut b)) { eprintln!("pages: left for the next sync: {e}"); }
        first = none && !o.pages.is_empty();
    });
    first
}

struct PagesService;

impl commonty_app_device::hooks::Service for PagesService {
    // all it holds is in the device's memory (sitting.rs)
    fn forget(&self, _: &Device, _: u64) {}
    fn after_sync(&self, device: &Device) {
        let Some(s) = device.this_sitting() else { return };
        let Ok(client) = device.read_copy() else { return };
        if sync_docs(&|f| { s.memory(|d: &mut Docs| f(&mut d.0)); }, &device.dir, &client, &folder(&device.storage_dir())) {
            // Pages opened before this sync shows none: the window reads it again
            device.changed.lock().unwrap_or_else(|e| e.into_inner()).insert("pages");
        }
    }
}

/// Tell the device what Pages keeps and what it must hear of
pub fn register() {
    commonty_app_device::hooks::register("pages", &PagesService);
}

/// What this crate adds to the device
pub mod prelude {
    pub use crate::PagesExt;
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::MemStore;
    use commonty_storage::catalog::BoxRec;
    use commonty_storage::client::{finish_join, request_join};
    use std::sync::Arc;

    fn rec(i: usize) -> BoxRec {
        BoxRec { place: i as u64 + 1, path: format!("mem:{}", i + 1), region: format!("r{i}"), home: format!("h{i}"), name: format!("b{i}") }
    }

    fn attach(c: &mut Client, bs: &[Arc<MemStore>]) {
        for (i, b) in bs.iter().enumerate() {
            let r = rec(i);
            c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
        }
    }

    // a laptop and a phone it approved: one account, two real storage clients over shared boxes
    fn two_devices(dir: &std::path::Path) -> (Client, Client) {
        let bs: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let (mut a, _) = Client::init(&dir.join("laptop"), "laptop").unwrap();
        a.clock = Some(1_000_000);
        attach(&mut a, &bs);
        a.sync().unwrap();
        let phone = dir.join("phone");
        let code = commonty_storage::client::request_join(&phone, "phone", bs[0].clone(), &rec(0)).unwrap();
        a.approve(&code.to_lowercase()).unwrap();
        let (mut b, _) = finish_join(&phone, bs[0].clone()).unwrap();
        b.clock = Some(1_000_000);
        attach(&mut b, &bs);
        b.sync().unwrap();
        a.sync().unwrap();
        let _ = request_join;
        (a, b)
    }

    fn saves(c: &Client) -> Arc<Folder> {
        folder(c.dir())
    }

    // what the window's call does after an edit
    fn edited(c: &Client, o: &mut Open) {
        for s in o.pages.after_edit(&mut Boxes::new(c, &saves(c), &o.dir)).unwrap() {
            let how = s.wait();
            assert!(how.is_ok() && !o.pages.ended(&s, &how), "{how:?}");
        }
    }

    // a sync: core gives storage what waits, and Pages hears of it
    fn sync_open(state: &mut Option<Open>, dir: &Path, c: &mut Client) -> bool {
        saves(c).give(c, true);
        let held = std::cell::RefCell::new(state);
        let first = sync_docs(&|f| f(&mut held.borrow_mut()), dir, c, &saves(c));
        saves(c).give(c, true);
        first
    }

    fn id(v: &Value) -> String {
        v["id"].as_str().unwrap().to_string()
    }

    // The path the app takes: Pages opened on one device, a page written and edited, the
    // device locked and unlocked (its sync at unlock writes what was kept, Pages not
    // touched since), and the other device, which never opened Pages, opens it
    #[test]
    fn a_page_written_on_one_device_is_shown_on_another_that_never_opened_pages() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let app_a = tmp.path().join("laptop-app");
        let mut open_a = Some(open_with(app_a.join("pages"), &a, &saves(&a)).unwrap());
        {
            let o = open_a.as_mut().unwrap();
            let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            let blk = o.pages.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
            for edits in [json!([{ "do": "set_title", "title": "Trip plan" }]), json!([{ "do": "set_text", "block": blk, "text": "tickets" }]), json!([{ "do": "set_text", "block": blk, "text": "tickets, hotel" }])] {
                o.pages.handle(&json!({ "do": "edit", "page": page, "edits": edits })).unwrap();
                edited(&a, o);
            }
        }
        // locked twice, unlocked twice: nothing was sent while Pages was open
        for _ in 0..2 {
            close(open_a.take().expect("open or kept"));
            sync_open(&mut open_a, &app_a, &mut a);
            a.sync().unwrap();
            assert!(open_a.is_some(), "the unlock's sync opens what the device kept");
        }
        // the other device syncs as at an unlock; it never opened Pages
        let app_b = tmp.path().join("phone-app");
        let mut open_b = None;
        b.sync().unwrap();
        sync_open(&mut open_b, &app_b, &mut b);
        assert!(open_b.is_none(), "nothing kept here: the sync leaves Pages alone");
        // Pages opened there before a sync had brought any: the sync that brings the first says so, once
        let mut early = Some(Open { pages: Pages::new(b.device_key().public()), dir: app_b.join("early"), seal: b.device_key().seal_public(), device: b.device_key().public() });
        assert!(sync_open(&mut early, &app_b, &mut b) && !sync_open(&mut early, &app_b, &mut b));
        // and the first time it opens Pages the page is there
        let opened = open_with(app_b.join("pages"), &b, &saves(&b)).unwrap();
        let tree = opened.pages.problems().to_vec();
        assert!(tree.is_empty(), "{tree:?}");
        let mut pages = opened.pages;
        let r = pages.handle(&json!({ "do": "open" })).unwrap();
        assert_eq!(r["tree"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(r["tree"][0]["title"], "Trip plan");
        assert_eq!(pages.handle(&json!({ "do": "read", "page": r["tree"][0]["id"] })).unwrap()["blocks"][0]["text"], "tickets, hotel");
    }

    // both devices have a page, both are locked and unlocked through the app's own path (the
    // sync at unlock opens what was kept): the page list is there again on both
    #[test]
    fn the_page_list_is_there_again_on_both_devices_after_a_lock() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let (app_a, app_b) = (tmp.path().join("laptop-app"), tmp.path().join("phone-app"));
        let make = |c: &mut Client, app: &std::path::Path, title: &str| -> Open {
            let mut o = open_with(app.join("pages"), c, &saves(c)).unwrap();
            let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            o.pages.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
            edited(c, &mut o);
            o
        };
        let (oa, ob) = (make(&mut a, &app_a, "From the laptop"), make(&mut b, &app_b, "From the phone"));
        // locked before anything left either device
        close(oa);
        close(ob);
        // unlocked: each device's sync opens what it kept and sends it; the boxes sync between
        let (mut sa, mut sb) = (None, None);
        sync_open(&mut sa, &app_a, &mut a);
        a.sync().unwrap();
        b.sync().unwrap();
        sync_open(&mut sb, &app_b, &mut b);
        b.sync().unwrap();
        a.sync().unwrap();
        sync_open(&mut sa, &app_a, &mut a);
        sync_open(&mut sb, &app_b, &mut b);
        let titles = |o: &mut Option<Open>| -> Vec<String> {
            let mut t: Vec<String> = o.as_mut().unwrap().pages.handle(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().iter().map(|n| n["title"].as_str().unwrap().to_string()).collect();
            t.sort();
            t
        };
        let want = vec!["From the laptop".to_string(), "From the phone".to_string()];
        assert_eq!(titles(&mut sa), want);
        assert_eq!(titles(&mut sb), want);
    }

    // what this device kept and cannot read (a file the device's key does not open, a journal cut off) is moved
    // aside under a name of its own, said, and never written over
    #[test]
    fn what_cannot_be_read_is_set_aside_and_said_and_never_written_over() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let dir = tmp.path().join("laptop-app").join("pages");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("state"), b"not sealed to this device").unwrap();
        std::fs::write(dir.join("journal"), b"[a journal cut off").unwrap();
        let mut o = open_with(dir.clone(), &a, &saves(&a)).unwrap();
        assert_eq!(o.pages.unreadable().len(), 2, "{:?}", o.pages.unreadable());
        let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
        o.pages.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": "After" }] })).unwrap();
        edited(&a, &mut o);
        o.pages.save(&mut Disk { dir: &o.dir, seal: o.seal, device: o.device }).unwrap();
        assert_eq!(std::fs::read(dir.join("state.unreadable-1")).unwrap(), b"not sealed to this device");
        assert_eq!(std::fs::read(dir.join("journal.unreadable-1")).unwrap(), b"[a journal cut off");
        assert!(dir.join("state").exists() && !dir.join("journal").exists(), "a new one of its own; edits are core's to keep");
        let reopened = open_with(dir.clone(), &a, &saves(&a)).unwrap();
        assert!(reopened.pages.unreadable().is_empty(), "{:?}", reopened.pages.unreadable());
        assert_eq!(reopened.pages.problems().len(), 0);
    }

    // a read that fails and does not pass (here a directory where the file should be) is not a damaged file:
    // Pages stays closed with a message, and the file is left exactly where it is
    #[test]
    fn a_read_that_does_not_pass_keeps_pages_closed_and_leaves_the_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (a, _b) = two_devices(tmp.path());
        let dir = tmp.path().join("laptop-app").join("pages");
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let err = open_with(dir.clone(), &a, &saves(&a)).err().expect("closed");
        assert!(err.contains("just now") && err.contains("left where it is"), "{err}");
        assert!(dir.join("state").is_dir(), "not moved");
        assert!(!dir.join("state.unreadable-1").exists());
        // and once it reads again, Pages opens
        std::fs::remove_dir(dir.join("state")).unwrap();
        assert!(open_with(dir, &a, &saves(&a)).is_ok());
    }

    // While a sync has the client, or a call that does not give it back, nothing here waits: Pages opens, an edit and a setting are taken
    // and on this device's disk, and all of it is in storage once the client is back
    #[cfg(unix)]
    #[test]
    fn typing_waits_for_no_sync_and_no_call() {
        use commonty_app_device::testing::{alone, with_a_sync_out, PIN};
        register();
        for sync in [true, false] {
            let tmp = tempfile::TempDir::new().unwrap();
            let d = alone(tmp.path());
            d.unlock(Some(PIN)).unwrap();
            let typed = || {
                let began = std::time::Instant::now();
                let page = id(&d.pages(&json!({ "do": "add_page", "section": "private" })).unwrap());
                let blk = id(&d.pages(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]);
                for text in ["tickets", "tickets, hotel"] {
                    d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": blk, "text": text }] })).unwrap();
                }
                d.pages(&json!({ "do": "prefs", "resume": false })).unwrap();
                let took = began.elapsed();
                let kept = d.saves("pages").waiting().len();
                assert!(took < std::time::Duration::from_secs(2), "{took:?}");
                assert!(kept >= 3, "the page, the list of pages and the setting: {kept}");
                page
            };
            let page = if sync { with_a_sync_out(&d, typed).0 } else {
                let ((taken, is), (end, ends)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
                std::thread::scope(|s| {
                    let d = &d;
                    let out = s.spawn(move || d.with_client_lent(|_| { taken.send(()).unwrap(); let _ = ends.recv(); Ok(()) }));
                    is.recv().unwrap();
                    let page = typed();
                    assert!(!out.is_finished(), "typed while the call had the client");
                    end.send(()).unwrap();
                    out.join().unwrap().unwrap();
                    page
                })
            };
            d.with_client_mut(|c| { saves(c).give(c, true); Ok(()) }).unwrap();
            // read as another device would: from storage alone
            d.with_client(|c| {
                let mut fresh = Pages::new(c.device_key().public());
                let dir = tmp.path().join("fresh");
                let b = Boxes::new(c, &saves(c), &dir);
                let stored: Vec<_> = c.list().into_iter().map(|l| l.path).collect();
                assert!(stored.iter().any(|p| p.contains(&page)), "{stored:?}, waiting: {:?}", saves(c).waiting(None));
                let taken = fresh.pull(&b).unwrap();
                assert!(taken >= 2, "{taken}: {:?}", fresh.problems());
                assert_eq!(fresh.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"], "tickets, hotel");
                assert_eq!(serde_json::from_slice::<Value>(&c.get(PREFS).unwrap()).unwrap()["resume"], false);
                Ok(())
            }).unwrap();
        }
    }
}
