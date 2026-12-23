//! Pages (docs/design/pages.md): the window's `pages` command. The rules are
//! app-core's `pages.rs` (tested there against a map); this is storage and
//! this device's disk under them.
//!
//! Every edit is made durable on this device before the window's call
//! returns (a sealed journal in `pages/` of the app's folder), then goes to
//! storage in batches: one object for everything typed since the last flush,
//! two idle seconds after the last edit or ten while typing, and at every
//! sync. A save that fails, a lock or a crash loses nothing: the journal and
//! the sealed copy of every document are read back at the next unlock.
//! Each update is signed with this device's key and written as an object of
//! its own, `.commonty/pages/<doc>/u/<device>/<seq>`, so two devices never
//! write one path; every sync reads what the others wrote, checking each
//! before it is taken. Choices (Settings, Pages) are one small file, the
//! later write standing
use commonty_app_core::pages::{sync_unlocked, Objects, Pages};
use commonty_app_core::pages_boxes::{Boxes, Disk};
use commonty_app_device::device::Device;
use commonty_storage::keys::Key;
use commonty_storage::Client;
use serde_json::{json, Value};
use std::path::PathBuf;
use commonty_app_device::sitting::{OfSitting, Sitting};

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

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn read_prefs(p: &mut Pages, c: &Client) {
    if let Ok(bytes) = c.get(PREFS) {
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            p.prefs.resume = v["resume"].as_bool();
            p.prefs.shortcuts = v["shortcuts"].as_bool();
        }
    }
}

/// What the window may change in Pages: kept at once, and written to storage within seconds
pub fn writes(action: &Value) -> bool {
    matches!(action["do"].as_str(), Some("edit" | "db_edit" | "comment_add" | "comment_reply" | "comment_resolve" | "add_page" | "duplicate" | "history_restore" | "import_folder" | "import_enex" | "move_page" | "delete_page" | "prefs" | "import"))
}

// what a lock does with open documents: kept whole on this device, then dropped
fn close(mut o: Open) {
    let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
    if let Err(e) = o.pages.save(&mut disk, true) {
        eprintln!("pages: could not keep the documents at the lock: {e}");
    }
}

/// The window's `pages` command
pub trait PagesExt {
    fn pages(&self, action: &Value) -> Result<Value, String>;
}

// How long the window waits for the client (a sync or the unlock's own work has it)
// before it gives up: Pages opens by itself when the client is back
const OPEN_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

// Reads what this device kept, then storage's, into a fresh Pages: with the client
// What was kept here that cannot be read is set aside under a name of its own and said (Pages' `unreadable`);
// when it cannot even be set aside this is an error and Pages stays closed, so nothing is written over it
fn open_with(dir: PathBuf, client: &mut Client) -> Result<Open, String> {
    let (me, seal) = (client.device_key().public(), client.device_key().seal_public());
    let mut pages = Pages::new(me);
    let mut b = Boxes { client, dir: &dir, seal };
    pages.restore(&mut b)?;
    read_prefs(&mut pages, b.client);
    if let Err(e) = pages.pull(&b) { eprintln!("pages: read what is stored: {e}"); }
    Ok(Open { pages, dir, seal, device: me })
}

impl PagesExt for Device {
    fn pages(&self, action: &Value) -> Result<Value, String> {
        let begun = std::time::Instant::now();
        // the first call after an unlock can land while the unlock's sync has the
        // client: wait for it, then open
        self.unlocked_here()?;
        let s = self.this_sitting().ok_or("locked")?;
        while !s.memory(|d: &mut Docs| -> Result<bool, String> {
            if d.0.is_none() {
                match self.with_client_away(|c| open_with(self.dir.join("pages"), c)) {
                    Some(Ok(open)) => d.0 = Some(open),
                    // what is kept here cannot be read nor set aside: closed, never written over
                    Some(Err(e)) => return Err(e),
                    None => {}
                }
            }
            Ok(d.0.is_some())
        }).ok_or("locked")?? {
            if begun.elapsed() > OPEN_WAIT { return Err("Pages is busy, try again".into()); }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        s.memory(|d: &mut Docs| {
            let Some(o) = d.0.as_mut() else { return Err("locked".into()) };
            let out = o.pages.handle(action)?;
            if writes(action) {
                // kept on this device before the window hears back: a failed save, a lock or a crash after this loses nothing
                let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
                o.pages.after_edit(&mut disk, now_ms()).map_err(|e| format!("could not keep the change on this device: {e}"))?;
                // Nothing here waits for storage (counted by the test of a page of ten thousand blocks typed in
                // during a sync): what was just kept leaves in the sync the window's command asks for in a
                // moment (`sync_soon`), which holds the pages only while it works on them. A choice (prefs) is the
                // exception, a rare one and not a key: it is written at once if the client is free
                if action["do"] == "prefs" {
                    let prefs = json!({ "resume": o.pages.prefs.resume, "shortcuts": o.pages.prefs.shortcuts }).to_string();
                    let (dir, seal) = (&o.dir, o.seal);
                    let saved = self.with_client_away(|c| {
                        let mut b = Boxes { client: c, dir, seal };
                        b.put(PREFS, prefs.as_bytes())?;
                        b.client.save().map_err(|e| e.to_string())
                    });
                    match saved {
                        Some(Err(e)) => eprintln!("pages: kept here, saved at the next sync: {e}"),
                        None => eprintln!("pages: kept here, saved at the next sync"),
                        Some(Ok(())) => {}
                    }
                }
            }
            Ok(out)
        }).ok_or("locked")?
    }
}

/// During a sync: what this device has not written goes out, what the
/// others wrote comes in, and a snapshot goes out where one is due
fn sync_pages(sitting: &Sitting, client: &mut Client) {
    // opened here if this device kept any and nothing has opened it (holding the pages: nothing is typed yet)
    let held = sitting.memory(|d: &mut Docs| {
        open_if_kept(&mut d.0, &sitting.device().dir, client);
        d.0.as_ref().map(|o| (o.dir.clone(), o.seal))
    });
    let Some(Some((dir, seal))) = held else { return };
    // the pages are held only while they are worked on: storage's answers are waited for without them, so a key
    // typed during a sync does not wait for it
    let with = |f: &mut dyn FnMut(&mut Pages)| {
        sitting.memory(|d: &mut Docs| if let Some(o) = d.0.as_mut() { f(&mut o.pages) });
    };
    let mut b = Boxes { client, dir: &dir, seal };
    if let Err(e) = sync_unlocked(&with, &mut b).and_then(|_| b.client.save().map_err(|e| e.to_string())) {
        eprintln!("pages: left for the next sync: {e}");
    }
}

// the sync's first step: the documents opened here if this device kept any (no rule that Pages must have been
// opened: a sync at unlock reaches what was kept before the page was opened)
fn open_if_kept(state: &mut Option<Open>, dir: &std::path::Path, client: &mut Client) {
    if state.is_none() {
        let kept = dir.join("pages");
        if !kept.exists() { return; }
        match open_with(kept, client) {
            Ok(open) => *state = Some(open),
            Err(e) => eprintln!("pages: {e}"),
        }
    }
}

struct PagesService;

impl commonty_app_device::hooks::Service for PagesService {
    // all it holds is in the device's memory (sitting.rs)
    fn forget(&self, _: &Device, _: u64) {}
    fn after_sync(&self, device: &Device) {
        // never lent (with_client_lent): the window's call waits for a lent
        // client with the documents held, and this one takes them with the client
        let Some(sitting) = device.this_sitting() else { return };
        if device.with_client_away(|c| sync_pages(&sitting, c)).is_none() {
            eprintln!("pages: left for the next sync: the client is out");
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

    // the sync's work, as the device runs it, on documents held in a cell instead of the sitting's memory
    fn sync_open(state: &mut Option<Open>, dir: &std::path::Path, client: &mut Client) {
        open_if_kept(state, dir, client);
        let Some(o) = state.as_mut() else { return };
        let cell = std::cell::RefCell::new(&mut o.pages);
        let mut b = Boxes { client, dir: &o.dir, seal: o.seal };
        let with = |f: &mut dyn FnMut(&mut Pages)| f(&mut cell.borrow_mut());
        if let Err(e) = sync_unlocked(&with, &mut b).and_then(|_| b.client.save().map_err(|e| e.to_string())) {
            eprintln!("pages: left for the next sync: {e}");
        }
    }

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
        let mut open_a = Some(open_with(app_a.join("pages"), &mut a).unwrap());
        {
            let o = open_a.as_mut().unwrap();
            let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            let blk = o.pages.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
            for edits in [json!([{ "do": "set_title", "title": "Trip plan" }]), json!([{ "do": "set_text", "block": blk, "text": "tickets" }]), json!([{ "do": "set_text", "block": blk, "text": "tickets, hotel" }])] {
                o.pages.handle(&json!({ "do": "edit", "page": page, "edits": edits })).unwrap();
                let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
                o.pages.after_edit(&mut disk, 1_000).unwrap();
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
        // and the first time it opens Pages the page is there
        let opened = open_with(app_b.join("pages"), &mut b).unwrap();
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
            let mut o = open_with(app.join("pages"), c).unwrap();
            let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            o.pages.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
            let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
            o.pages.after_edit(&mut disk, 1_000).unwrap();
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
        let (mut a, _b) = two_devices(tmp.path());
        let dir = tmp.path().join("laptop-app").join("pages");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("state"), b"not sealed to this device").unwrap();
        std::fs::write(dir.join("journal"), b"[a journal cut off").unwrap();
        let mut o = open_with(dir.clone(), &mut a).unwrap();
        assert_eq!(o.pages.unreadable().len(), 2, "{:?}", o.pages.unreadable());
        let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
        o.pages.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": "After" }] })).unwrap();
        let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
        o.pages.after_edit(&mut disk, 1_000).unwrap();
        o.pages.save(&mut disk, true).unwrap();
        assert_eq!(std::fs::read(dir.join("state.unreadable-1")).unwrap(), b"not sealed to this device");
        assert_eq!(std::fs::read(dir.join("journal.unreadable-1")).unwrap(), b"[a journal cut off");
        assert!(dir.join("state").exists() && dir.join("journal").exists(), "new ones of their own");
        let reopened = open_with(dir.clone(), &mut a).unwrap();
        assert!(reopened.pages.unreadable().is_empty(), "{:?}", reopened.pages.unreadable());
        assert_eq!(reopened.pages.problems().len(), 0);
    }

    // a read that fails and does not pass (here a directory where the file should be) is not a damaged file:
    // Pages stays closed with a message, and the file is left exactly where it is
    #[test]
    fn a_read_that_does_not_pass_keeps_pages_closed_and_leaves_the_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (mut a, _b) = two_devices(tmp.path());
        let dir = tmp.path().join("laptop-app").join("pages");
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let err = open_with(dir.clone(), &mut a).err().expect("closed");
        assert!(err.contains("just now") && err.contains("left where it is"), "{err}");
        assert!(dir.join("state").is_dir(), "not moved");
        assert!(!dir.join("state.unreadable-1").exists());
        // and once it reads again, Pages opens
        std::fs::remove_dir(dir.join("state")).unwrap();
        assert!(open_with(dir, &mut a).is_ok());
    }
}
