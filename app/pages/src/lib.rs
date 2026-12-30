//! Pages (docs/design/pages.md): the window's `pages` command. The rules are
//! `pages.rs` (tested there against a map); this is storage and
//! this device's disk under them.
//!
//! Every edit is in core's saves (app/device/src/saves.rs) before the
//! window's call returns, whatever a sync is doing: one object for everything
//! typed in a document until core sends it, two idle seconds after the last
//! edit or ten while typing. Beside it this device keeps a second copy, a
//! sealed journal and every document in `pages/` of the app's folder, to open
//! from. A save that fails, a lock or a crash loses nothing.
//! Each update is signed with this device's key and written as an object of
//! its own, `.commonty/pages/<doc>/u/<device>/<seq>`, so two devices never
//! write one path; every sync reads what the others wrote, checking each
//! before it is taken. Choices (Settings, Pages) are one small file, the
//! later write standing
mod asked;
pub mod attach;
pub mod pages;
pub mod pages_boxes;
mod pages_here;
pub mod pages_md;
pub mod pages_pdf;
mod pages_pictures;
pub mod preview;
mod shared;
mod tell;
pub mod whole;

pub use crate::pages::{exported, web_address};
use crate::pages::{Objects, Pages};
use crate::pages_boxes::{restored, Boxes, Disk, Fetched};
use commonty_app_device::device::Device;
use commonty_app_device::saves::{folder, Folder};
use commonty_storage::keys::Key;
use commonty_storage::Client;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64)
}

fn read_prefs(p: &mut Pages, b: &Boxes) {
    if let Ok(bytes) = b.get(PREFS) {
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            p.prefs.resume = v["resume"].as_bool();
            p.prefs.shortcuts = v["shortcuts"].as_bool();
            p.prefs.icons = v["icons"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).take(18).collect();
        }
    }
}

/// What the window may change in Pages: saved at once, and in storage within seconds
pub fn writes(action: &Value) -> bool {
    matches!(action["do"].as_str(), Some("edit" | "db_edit" | "comment_add" | "comment_reply" | "comment_resolve" | "comment_edit" | "comment_delete" | "comment_react" | "add_page" | "form_add" | "form_set" | "own_form" | "unsync" | "from_form" | "duplicate" | "undo" | "redo" | "history_restore" | "history_put_back" | "import_plan" | "import_page" | "import_enex" | "move_page" | "move_lines" | "put_template" | "web_preview" | "web_picture" | "delete_page" | "star" | "put_back" | "file_put" | "file_add" | "file_dropped" | "prefs" | "import"))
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

// Reads what this device kept, then storage's and what waits for it, into a fresh Pages
fn open_with(dir: PathBuf, client: &Client, saves: &Arc<Folder>) -> Result<Open, String> {
    let (me, seal) = (client.device_key().public(), client.device_key().seal_public());
    let b = Boxes { client, saves: saves.clone(), dir: &dir, seal };
    attach::tidy(&dir);
    let mut pages = restored(&b)?;
    read_prefs(&mut pages, &b);
    if let Err(e) = pages.pull(&b) { eprintln!("pages: read what is stored: {e}"); }
    pages.caught_up(&b);
    Ok(Open { pages, dir, seal, device: me })
}

impl PagesExt for Device {
    fn pages(&self, action: &Value) -> Result<Value, String> {
        if let Some(s) = self.this_sitting() {
            if let Some(done) = shared::action(self, &s, action) { return done; }
        }
        if let Some(done) = attach::action(self, action) { return done; }
        self.unlocked_here()?;
        let s = self.this_sitting().ok_or("locked")?;
        let (client, saves) = (self.read_copy()?, folder(&self.storage_dir()));
        // the documents are held only for what this device does alone, never
        // while a box is waited for: an edit gets to them, and to the disk,
        // whatever else goes on
        if !s.memory(|d: &mut Docs| d.0.is_some()).ok_or("locked")? {
            // (asked in every app: no reason to open the documents)
            if action["do"] == "reminders" { return Ok(json!({ "reminders": [], "shut": true })); }
            let o = open_with(self.dir.join("pages"), &client, &saves)?;
            s.memory(|d: &mut Docs| { d.0.get_or_insert(o); }).ok_or("locked")?;
        }
        let mut out = s.memory(|d: &mut Docs| {
            let Some(o) = d.0.as_mut() else { return Err("locked".to_string()) };
            // `each`: the window keeps what is not taken now and sends it again (edits.js)
            let each = action["each"] == true;
            let dir = o.dir.clone();
            let mut b = Boxes { client: &client, saves: saves.clone(), dir: &dir, seal: o.seal };
            if writes(action) && o.pages.behind() {
                let why = o.pages.why_behind();
                return if each { Ok(json!({ "wait": why })) } else { Err(why) };
            }
            let mut out = o.pages.handle(action)?;
            if writes(action) {
                // on this device before the window hears back: a failed save, a lock or a crash after this loses nothing
                match o.pages.after_edit(&mut b) {
                    // the documents have it, the disk has not
                    Err(e) if each => out["unwritten"] = json!(e),
                    kept => kept.map_err(|e| format!("could not keep the change on this device: {e}"))?,
                }
                if action["do"] == "prefs" {
                    let prefs = json!({ "resume": o.pages.prefs.resume, "shortcuts": o.pages.prefs.shortcuts, "icons": o.pages.prefs.icons }).to_string();
                    let mine = self.saves("pages");
                    mine.save(PREFS, prefs.as_bytes(), mine.stamp(PREFS)?).map_err(|e| e.to_string())?;
                }
            }
            Ok(out)
        }).ok_or("locked")??;
        shared::add(&s, action, &mut out);
        Ok(out)
    }
}

// The most a sync reads for Pages before it takes it in
const READ_MOST: usize = 32 << 20;

/// After a sync: what this device has not saved is saved, what the others
/// wrote comes in, and a snapshot goes out where one is due
fn sync_pages(sitting: &Sitting, client: &Client) {
    if sync_open(&|f| { sitting.memory(|d: &mut Docs| f(&mut d.0)); }, &sitting.device().dir, client, &folder(&sitting.device().storage_dir())) {
        // the window is told after the sync, and reads the open page again
        sitting.device().changed.lock().unwrap_or_else(|e| e.into_inner()).insert("pages");
    }
}

// gives the open documents for one step of a sync, and takes them back
type Documents<'a> = &'a dyn Fn(&mut dyn FnMut(&mut Option<Open>));

// the sync's work on the open documents (none yet: opened here if this device kept any).
// `held` gives them for one step; the boxes are asked between the steps.
// Whether anything came in
fn sync_open(held: Documents, dir: &Path, client: &Client, saves: &Arc<Folder>) -> bool {
    let mut open = false;
    held(&mut |d| open = d.is_some());
    if !open {
        // a sync at unlock reaches what was kept before the page was opened: opened here, no
        // rule that Pages must have been
        let kept = dir.join("pages");
        if !kept.exists() { return false; }
        let mut new = match open_with(kept, client, saves) {
            Ok(o) => Some(o),
            Err(e) => { eprintln!("pages: left for the next sync: {e}"); return false; }
        };
        held(&mut |d| if d.is_none() { *d = new.take(); });
    }
    let mut taken = 0;
    if let Err(e) = sync_steps(held, dir, client, saves, &mut taken) { eprintln!("pages: left for the next sync: {e}"); }
    taken > 0
}

fn sync_steps(held: Documents, dir: &Path, client: &Client, saves: &Arc<Folder>, taken: &mut usize) -> Result<(), String> {
    let dir = &dir.join("pages");
    let boxes = |o: &Open| Boxes { client, saves: saves.clone(), dir, seal: o.seal };
    let step = |f: &mut dyn FnMut(&mut Open) -> Result<(), String>| {
        let mut done = Err("locked".to_string());
        held(&mut |d| if let Some(o) = d { done = f(o) });
        done
    };
    step(&mut |o| o.pages.push(&mut boxes(o)).map(|_| ()))?;
    // each object is asked for once in a sync, so it ends whatever became of
    // them: one not read, or refused for want of another, is the next sync's
    let mut asked = std::collections::BTreeSet::new();
    loop {
        let (mut names, mut seal) = (Vec::new(), None);
        step(&mut |o| { (names, seal) = (o.pages.unread(&boxes(o)), Some(o.seal)); Ok(()) })?;
        let Some(seal) = seal else { break };
        names.retain(|n| !asked.contains(n));
        let (mut got, mut bytes, more) = (std::collections::BTreeMap::new(), 0, !names.is_empty());
        let from = Boxes { client, saves: saves.clone(), dir, seal };
        for name in names {
            if bytes > READ_MOST { break; }
            let read = from.get(&name);
            bytes += read.as_ref().map_or(0, Vec::len);
            asked.insert(name.clone());
            got.insert(name, read);
        }
        step(&mut |o| {
            o.pages.pull(&Fetched { boxes: boxes(o), got: std::mem::take(&mut got) }).map(|n| *taken += n)
        })?;
        if !more { break; }
    }
    step(&mut |o| o.pages.push(&mut boxes(o)).map(|_| ()))
}

// What devices that left the account wrote in Pages stays: their objects are written down as
// counting (docs/design/storage.md, What a device that left had signed). It is read beside the
// client, for nobody waits for it, and by the objects' names, so Pages need not have been opened
fn left(sitting: &Sitting) {
    let d = sitting.device();
    let Ok(copy) = d.read_copy() else { return };
    for gone in copy.left_waiting("pages").unwrap_or_default() {
        let (records, whole) = copy.left_files(&|p| pages::parse_object(p) == Some(gone.device));
        let done = d.with_client_away(|c| -> Result<(), String> {
            let say = |e: commonty_storage::Error| e.to_string();
            if c.keep_left(gone.device, &records).map_err(say)? > 0 {
                c.save().map_err(say)?;
                sync_pages(sitting, c);
            }
            // (a file or a line a box could not give now is looked for again after the next sync)
            if whole { c.left_done(&gone, "pages").map_err(say)?; }
            Ok(())
        });
        if let Some(Err(e)) = done { eprintln!("pages: what a device that left wrote is not written down yet: {e}"); }
    }
}

struct PagesService;

impl commonty_app_device::hooks::Service for PagesService {
    // all it holds is in the device's memory (sitting.rs)
    fn forget(&self, _: &Device, _: u64) {}
    fn after_sync(&self, device: &Device) {
        // a page's files before the words that name them. Nothing here holds up the words
        attach::give_now(device);
        let (Some(sitting), Ok(client)) = (device.this_sitting(), device.read_copy()) else { return };
        sync_pages(&sitting, &client);
        device.behind("pages", |s| {
            left(s);
            shared::sync(s);
        });
        // with the pages it brought
        device.here_soon();
    }
    // somebody wrote in a space's pages (a feed signal)
    fn shared_changed(&self, device: &Device, ns: &commonty_accounts_worker::content::Namespace) -> Option<Result<(), String>> {
        shared::changed(device, ns)
    }
    fn kept_files(&self, device: &Device, id: &str) -> Result<Option<Vec<String>>, String> { pages_here::kept_files(device, id) }
    fn texts(&self, device: &Device, wanted: Option<&std::collections::HashSet<String>>, take: &mut dyn FnMut(commonty_app_device::hooks::Said<'_>) -> bool) -> Result<(), String> { asked::texts(device, wanted, take) }
    // the member's own space changed (a feed signal): read at once when it was
    // a page of the open documents
    fn records_changed(&self, device: &Device) {
        let (Some(sitting), Ok(client)) = (device.this_sitting(), device.read_copy()) else { return };
        let saves = folder(&device.storage_dir());
        let new = sitting.memory(|d: &mut Docs| d.0.as_mut().is_some_and(|o| !o.pages.unread(&Boxes { client: &client, saves, dir: &o.dir, seal: o.seal }).is_empty()));
        if new == Some(true) { self.after_sync(device); }
    }
}

/// Every page into one zip (whole.rs): what became of it
pub fn all_pages<W: std::io::Write + std::io::Seek>(device: &Device, format: &str, out: W) -> Result<Value, String> {
    use crate::attach::PageFilesExt;
    whole::write(&|a| device.pages(a), &|f, to| device.page_file_to(f, to), format, out)
}

/// Tell the device what Pages keeps and what it must hear of
pub fn register() {
    commonty_app_device::hooks::register("pages", &PagesService);
}

/// What this crate adds to the device
pub mod prelude {
    pub use crate::attach::PageFilesExt;
    pub use crate::PagesExt;
}

#[cfg(all(test, unix))]
mod e2e_hold;
#[cfg(all(test, unix))]
mod e2e_kept;
#[cfg(all(test, unix))]
mod e2e_files;
#[cfg(all(test, unix))]
mod e2e_shared;
#[cfg(all(test, unix))]
mod e2e_away;
#[cfg(all(test, target_os = "linux"))]
mod e2e_here;
#[cfg(test)]
mod e2e_open_page;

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

    pub(crate) fn attach(c: &mut Client, bs: &[Arc<MemStore>]) {
        for (i, b) in bs.iter().enumerate() {
            let r = rec(i);
            c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
        }
    }

    // a laptop and a phone it approved: one account, two real storage clients over shared boxes
    pub(crate) fn two_devices(dir: &std::path::Path) -> (Client, Client) {
        two_devices_on(dir, &boxes())
    }

    pub(crate) fn boxes() -> Vec<Arc<MemStore>> {
        (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect()
    }

    pub(crate) fn two_devices_on(dir: &std::path::Path, bs: &[Arc<MemStore>]) -> (Client, Client) {
        let (mut a, _) = Client::init(&dir.join("laptop"), "laptop").unwrap();
        a.clock = Some(1_000_000);
        attach(&mut a, bs);
        a.sync().unwrap();
        let phone = dir.join("phone");
        let code = commonty_storage::client::request_join(&phone, "phone", bs[0].clone(), &rec(0)).unwrap();
        a.approve(&code.to_lowercase()).unwrap();
        let (mut b, _) = finish_join(&phone, bs[0].clone()).unwrap();
        b.clock = Some(1_000_000);
        attach(&mut b, bs);
        b.sync().unwrap();
        a.sync().unwrap();
        let _ = request_join;
        (a, b)
    }

    // the sync's work on documents a test holds itself: core gives storage what waits, and Pages hears of it
    pub(crate) fn sync_open(state: &mut Option<Open>, dir: &std::path::Path, client: &mut Client) -> bool {
        let state = std::cell::RefCell::new(state);
        sync_by(&|f| f(&mut state.borrow_mut()), dir, client)
    }

    fn sync_by(held: Documents, dir: &std::path::Path, client: &mut Client) -> bool {
        let saves = folder(client.dir());
        if let Err(e) = attach::give(client, &dir.join("pages")) { eprintln!("{e}"); }
        saves.give(client, true);
        let came = super::sync_open(held, dir, client, &saves);
        saves.give(client, true);
        came
    }

    pub(crate) fn open_with(dir: PathBuf, client: &mut Client) -> Open {
        super::open_with(dir, client, &folder(client.dir())).unwrap()
    }

    // what the window's call does after an edit
    pub(crate) fn kept(o: &mut Open, c: &Client) -> Result<(), String> {
        o.pages.after_edit(&mut Boxes { client: c, saves: folder(c.dir()), dir: &o.dir, seal: o.seal })
    }

    // The kept documents, or only the edits since, damaged on the disk: set
    // aside and said once, nothing written before the boxes have given this
    // device's own objects again, then all that was sent is there on both
    #[test]
    fn a_kept_copy_that_does_not_read_is_set_aside_and_said_once() {
        use std::sync::atomic::Ordering::SeqCst;
        for name in ["state", "journal"] {
            let tmp = tempfile::TempDir::new().unwrap();
            let bs = boxes();
            let (mut a, mut b) = two_devices_on(tmp.path(), &bs);
            let (app_a, app_b) = (tmp.path().join("laptop-app"), tmp.path().join("phone-app"));
            let dir = app_a.join("pages");
            let mut o = Some(open_with(dir.clone(), &mut a));
            let page = id(&o.as_mut().unwrap().pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            let block = o.as_mut().unwrap().pages.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].clone();
            let typed = |o: &mut Option<Open>, c: &Client, block: &Value, text: &str| {
                let o = o.as_mut().unwrap();
                o.pages.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": block, "text": text }] })).unwrap();
                kept(o, c).unwrap();
            };
            typed(&mut o, &a, &block, "sent");
            sync_open(&mut o, &app_a, &mut a);
            a.sync().unwrap();
            // the boxes have it: what core's saves kept of it goes too, as in the app
            folder(a.dir()).give(&mut a, true);
            a.reclaim_cache();
            typed(&mut o, &a, &block, "sent, not this");
            std::mem::forget(o.take());
            let bent = vec![7u8; 500];
            std::fs::write(dir.join(name), &bent).unwrap();
            // no box: said, set aside, and nothing is written, however often it opens
            for s in &bs { s.offline.store(true, SeqCst); }
            for turn in 0..2 {
                let mut o = open_with(dir.clone(), &mut a);
                // the documents read: they say all that was sent is in them
                assert_eq!(o.pages.behind(), name == "state");
                let said = o.pages.handle(&json!({ "do": "open" })).unwrap()["said"].clone();
                assert_eq!(said.is_string(), turn == 0, "{name}: {said}");
                assert!(o.pages.handle(&json!({ "do": "open" })).unwrap()["said"].is_null());
                close(o);
                assert_eq!(std::fs::read(dir.join(format!("{name}.unread-0"))).unwrap(), bent);
            }
            for s in &bs { s.offline.store(false, SeqCst); }
            let mut o = Some(open_with(dir.clone(), &mut a));
            sync_open(&mut o, &app_a, &mut a);
            assert!(!o.as_ref().unwrap().pages.behind(), "{name}");
            typed(&mut o, &a, &block, "sent, then on");
            sync_open(&mut o, &app_a, &mut a);
            a.sync().unwrap();
            b.sync().unwrap();
            let mut ob = Some(open_with(app_b.join("pages"), &mut b));
            sync_open(&mut ob, &app_b, &mut b);
            for (o, who) in [(&mut o, "here"), (&mut ob, "there")] {
                let r = o.as_mut().unwrap().pages.handle(&json!({ "do": "read", "page": page })).unwrap();
                assert_eq!(r["blocks"][0]["text"], "sent, then on", "{name}: {who}");
            }
            assert_eq!(std::fs::read(dir.join(format!("{name}.unread-0"))).unwrap(), bent);
        }
    }

    // The kept copy does not read, and core gives storage this device's last object just after
    // Pages took its copy of the storage's list: neither list names it then. Nothing may be
    // written before that object is read
    #[test]
    fn an_object_given_while_pages_opens_is_waited_for() {
        let mut apart = vec![];
        for name in ["state", "journal"] {
            let tmp = tempfile::TempDir::new().unwrap();
            let (mut a, mut b) = two_devices(tmp.path());
            let (app_a, app_b) = (tmp.path().join("laptop-app"), tmp.path().join("phone-app"));
            let dir = app_a.join("pages");
            let mut o = Some(open_with(dir.clone(), &mut a));
            let page = id(&o.as_mut().unwrap().pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            let block = o.as_mut().unwrap().pages.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].clone();
            let typed = |o: &mut Option<Open>, c: &Client, text: &str| {
                let o = o.as_mut().unwrap();
                o.pages.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": block, "text": text }] })).unwrap();
                kept(o, c).unwrap();
            };
            typed(&mut o, &a, "first");
            sync_open(&mut o, &app_a, &mut a);
            a.sync().unwrap();
            folder(a.dir()).give(&mut a, true);
            typed(&mut o, &a, "first, typed last");
            std::mem::forget(o.take());
            std::fs::write(dir.join(name), vec![7u8; 500]).unwrap();
            let before = a.read_copy();
            let saves = folder(a.dir());
            saves.give(&mut a, true);
            let mut o = Some(super::open_with(dir.clone(), &before, &saves).unwrap());
            let shown = |o: &mut Option<Open>| o.as_mut().unwrap().pages.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"].clone();
            if !o.as_ref().unwrap().pages.behind() {
                typed(&mut o, &a, "a wholly new text");
            }
            for _ in 0..3 {
                sync_open(&mut o, &app_a, &mut a);
                a.sync().unwrap();
                b.sync().unwrap();
            }
            let mut ob = Some(open_with(app_b.join("pages"), &mut b));
            sync_open(&mut ob, &app_b, &mut b);
            let (here, there) = (shown(&mut o), shown(&mut ob));
            if here != there { apart.push((name, here, there)); }
        }
        assert!(apart.is_empty(), "the two devices show different texts: {apart:?}");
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
        let mut open_a = Some(open_with(app_a.join("pages"), &mut a));
        {
            let o = open_a.as_mut().unwrap();
            let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            let blk = o.pages.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
            for edits in [json!([{ "do": "set_title", "title": "Trip plan" }]), json!([{ "do": "set_text", "block": blk, "text": "tickets" }]), json!([{ "do": "set_text", "block": blk, "text": "tickets, hotel" }])] {
                o.pages.handle(&json!({ "do": "edit", "page": page, "edits": edits })).unwrap();
                kept(o, &a).unwrap();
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
        let opened = open_with(app_b.join("pages"), &mut b);
        let tree = opened.pages.problems();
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
            let mut o = open_with(app.join("pages"), c);
            let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            o.pages.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
            kept(&mut o, c).unwrap();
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

    // written on both devices at once, and here again between the steps of
    // the sync that takes the other's in: all of it on both
    #[test]
    fn an_edit_between_the_steps_of_a_sync_joins_what_the_sync_brings() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let (app_a, app_b) = (tmp.path().join("laptop-app"), tmp.path().join("phone-app"));
        let mut oa = Some(open_with(app_a.join("pages"), &mut a));
        let edit = |o: &mut Open, c: &Client, page: &str, edits: Value| {
            o.pages.handle(&json!({ "do": "edit", "page": page, "edits": edits })).unwrap();
            kept(o, c).unwrap();
        };
        let read = |o: &mut Open, page: &str| o.pages.handle(&json!({ "do": "read", "page": page })).unwrap();
        let page = id(&oa.as_mut().unwrap().pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
        let block = read(oa.as_mut().unwrap(), &page)["blocks"][0]["id"].as_str().unwrap().to_string();
        sync_open(&mut oa, &app_a, &mut a);
        a.sync().unwrap();
        b.sync().unwrap();
        let mut ob = Some(open_with(app_b.join("pages"), &mut b));
        edit(ob.as_mut().unwrap(), &b, &page, json!([{ "do": "set_title", "title": "From the phone" }]));
        sync_open(&mut ob, &app_b, &mut b);
        b.sync().unwrap();
        a.sync().unwrap();
        // here one more letter is typed before every step
        let (state, typed) = (std::cell::RefCell::new(&mut oa), std::cell::Cell::new(0));
        super::sync_open(&|f| {
            let mut s = state.borrow_mut();
            typed.set(typed.get() + 1);
            edit(s.as_mut().unwrap(), &a, &page, json!([{ "do": "set_text", "block": block, "text": "x".repeat(typed.get()) }]));
            f(&mut s);
        }, &app_a, &a, &folder(a.dir()));
        assert!(typed.get() > 3);
        folder(a.dir()).give(&mut a, true);
        a.sync().unwrap();
        b.sync().unwrap();
        sync_open(&mut ob, &app_b, &mut b);
        for o in [&mut oa, &mut ob] {
            let r = read(o.as_mut().unwrap(), &page);
            assert_eq!(r["blocks"][0]["text"], "x".repeat(typed.get()), "{r}");
            assert!(r.to_string().contains("From the phone"), "{r}");
        }
    }

    // what the last edit before the end was
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Last {
        Sent,
        SamePage,
        OtherPage,
    }

    // The app ends without a lock after edits were sent, and opens again with
    // every box silent: a person writes on, and once the boxes answer both
    // devices have all of it. `full`: the disk had no room for the copy of the
    // documents meanwhile, only for the few bytes of an edit
    fn written_on_after_the_app_ended(full: bool, last: Last) {
        let tmp = tempfile::TempDir::new().unwrap();
        let bs = boxes();
        let (mut a, mut b) = two_devices_on(tmp.path(), &bs);
        let (app_a, app_b) = (tmp.path().join("laptop-app"), tmp.path().join("phone-app"));
        let copy = app_a.join("pages/state.tmp");
        let mut oa = Some(open_with(app_a.join("pages"), &mut a));
        let try_edit = |o: &mut Option<Open>, c: &Client, page: &str, edits: Value| -> Result<(), String> {
            let o = o.as_mut().unwrap();
            o.pages.handle(&json!({ "do": "edit", "page": page, "edits": edits }))?;
            kept(o, c)
        };
        let edit = |o: &mut Option<Open>, c: &Client, page: &str, edits: Value| try_edit(o, c, page, edits).unwrap();
        let read = |o: &mut Option<Open>, page: &str| o.as_mut().unwrap().pages.handle(&json!({ "do": "read", "page": page })).unwrap();
        let shown = |r: &Value| r["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>();
        let add = |o: &mut Option<Open>| id(&o.as_mut().unwrap().pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
        let (page, other) = (add(&mut oa), add(&mut oa));
        let block = read(&mut oa, &page)["blocks"][0]["id"].clone();
        edit(&mut oa, &a, &page, json!([{ "do": "set_text", "block": block, "text": "first" }]));
        sync_open(&mut oa, &app_a, &mut a);
        a.sync().unwrap();
        if full { std::fs::create_dir(&copy).unwrap(); }
        edit(&mut oa, &a, &page, json!([{ "do": "split", "block": block, "at": 5, "new": "new-1", "type": "text" }]));
        let second = read(&mut oa, &page)["blocks"][1]["id"].clone();
        edit(&mut oa, &a, &page, json!([{ "do": "set_text", "block": second, "text": "sent" }]));
        sync_open(&mut oa, &app_a, &mut a);
        a.sync().unwrap();
        // the other device reads it
        b.sync().unwrap();
        let mut ob = Some(open_with(app_b.join("pages"), &mut b));
        assert_eq!(shown(&read(&mut ob, &page)), ["first", "sent"]);
        let want = match last {
            Last::Sent => "first",
            Last::SamePage => { edit(&mut oa, &a, &page, json!([{ "do": "set_text", "block": block, "text": "first, typed last" }])); "first, typed last" }
            Last::OtherPage => { edit(&mut oa, &a, &other, json!([{ "do": "set_title", "title": "Other" }])); "first" }
        };
        // the uploader lets go of what it checked on the boxes
        assert!(a.reclaim_cache() > 0);
        // killed: no lock, so nothing more is written here
        std::mem::forget(oa.take());
        if full { std::fs::remove_dir(&copy).unwrap(); }
        let here = a.list().into_iter().filter(|l| l.path.contains(&page)).map(|l| a.is_here(&l.path)).collect::<Vec<_>>();
        for s in &bs { s.offline.store(true, std::sync::atomic::Ordering::SeqCst); }
        let mut oa = Some(open_with(app_a.join("pages"), &mut a));
        let opened = shown(&read(&mut oa, &page));
        let offline = try_edit(&mut oa, &a, &page, json!([{ "do": "set_text", "block": block, "text": "written offline" }]));
        for s in &bs { s.offline.store(false, std::sync::atomic::Ordering::SeqCst); }
        for _ in 0..3 {
            sync_open(&mut oa, &app_a, &mut a);
            a.sync().unwrap();
            b.sync().unwrap();
            sync_open(&mut ob, &app_b, &mut b);
            b.sync().unwrap();
            a.sync().unwrap();
        }
        let (ra, rb) = (shown(&read(&mut oa, &page)), shown(&read(&mut ob, &page)));
        eprintln!("== full {full}, last {last:?}, objects still here {here:?}: opened with {opened:?}, the edit offline {offline:?}; after: this device {ra:?}, the other {rb:?}");
        eprintln!("== problems {:?} / {:?}", oa.as_ref().unwrap().pages.problems(), ob.as_ref().unwrap().pages.problems());
        assert_eq!((opened, offline), (vec![want.to_string(), "sent".to_string()], Ok(())));
        let all = vec!["written offline".to_string(), "sent".to_string()];
        assert_eq!((ra, rb), (all.clone(), all));
    }

    #[test]
    fn all_is_there_on_both_devices_after_a_kill() {
        written_on_after_the_app_ended(false, Last::SamePage);
    }

    // storage had the edits and the copy of the documents was not written yet
    #[test]
    fn all_is_there_on_both_devices_after_a_kill_between_the_two_writes() {
        written_on_after_the_app_ended(true, Last::Sent);
    }

    #[test]
    fn all_is_there_on_both_devices_after_a_full_disk_and_a_kill() {
        written_on_after_the_app_ended(true, Last::SamePage);
    }

    #[test]
    fn all_is_there_on_both_devices_after_a_full_disk_and_a_kill_with_another_page_edited_last() {
        written_on_after_the_app_ended(true, Last::OtherPage);
    }

    // The disk takes no copy of the documents any more, then no edit either:
    // refused in words and not sent; with room again it is all kept
    #[test]
    fn an_edit_the_disk_does_not_take_is_refused_in_words_and_the_journal_ends_growing() {
        let tmp = tempfile::TempDir::new().unwrap();
        let bs = boxes();
        let (mut a, _b) = two_devices_on(tmp.path(), &bs);
        let app = tmp.path().join("laptop-app");
        let dir = app.join("pages");
        let mut o = Some(open_with(dir.clone(), &mut a));
        let page = id(&o.as_mut().unwrap().pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
        let block = o.as_mut().unwrap().pages.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].clone();
        let text = |n: usize, i: usize| {
            let mut x = (n * 100 + i + 1) as u64;
            (0..3_800).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; format!("{x:016x}") }).collect::<String>()
        };
        let typed = |o: &mut Option<Open>, c: &Client, n: usize| {
            let o = o.as_mut().unwrap();
            // most of a megabyte that packs badly, the last text its own
            let edits: Vec<Value> = (0..12).flat_map(|i| ["".to_string(), text(n, i)])
                .map(|t| json!({ "do": "set_text", "block": block, "text": t })).collect();
            o.pages.handle(&json!({ "do": "edit", "page": page, "edits": edits })).unwrap();
            kept(o, c)
        };
        typed(&mut o, &a, 0).unwrap();
        sync_open(&mut o, &app, &mut a);
        let sent = a.list().len();
        // not one edit fits, here or in core's saves
        std::fs::create_dir(dir.join("journal.tmp")).unwrap();
        let (saves, away) = (a.dir().join("saves"), a.dir().join("saves-away"));
        std::fs::rename(&saves, &away).unwrap();
        std::fs::write(&saves, b"").unwrap();
        let why = typed(&mut o, &a, 1).unwrap_err();
        assert!(why.contains("its disk does not take it") && why.contains("only in this window"), "{why}");
        sync_open(&mut o, &app, &mut a);
        assert_eq!(a.list().len(), sent, "sent, and not on this device's disk");
        std::fs::remove_dir(dir.join("journal.tmp")).unwrap();
        std::fs::remove_file(&saves).unwrap();
        std::fs::rename(&away, &saves).unwrap();
        // edits fit, the documents do not
        std::fs::create_dir(dir.join("state.tmp")).unwrap();
        let took = (2..40).find(|n| typed(&mut o, &a, *n).is_err()).expect("the journal grows without end");
        let size = std::fs::metadata(dir.join("journal")).unwrap().len();
        eprintln!("== refused at edit {took}, the journal is {size} bytes");
        assert!(took > 4 && size > 8 << 20 && size < 14 << 20, "{took}, {size}");
        std::fs::remove_dir(dir.join("state.tmp")).unwrap();
        // the same text again, as the window sends it: kept, with all before
        typed(&mut o, &a, took).unwrap();
        std::mem::forget(o.take());
        for s in &bs { s.offline.store(true, std::sync::atomic::Ordering::SeqCst); }
        let mut o = open_with(dir, &mut a);
        assert!(o.pages.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["text"] == text(took, 11));
    }

    // The app killed at the `n`th step of all it writes while edits are kept,
    // sent and let go of here, then opened with every box silent and written
    // on. False when it was through before that
    fn killed_at(n: u64) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let tmp = tempfile::TempDir::new().unwrap();
        let bs = boxes();
        let (mut a, mut b) = two_devices_on(tmp.path(), &bs);
        let (app_a, app_b) = (tmp.path().join("laptop-app"), tmp.path().join("phone-app"));
        let read = |o: &mut Option<Open>, page: &str| o.as_mut().unwrap().pages.handle(&json!({ "do": "read", "page": page })).unwrap();
        let shown = |r: &Value| r["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>();
        // through the client, whose steps are counted with those of its own files
        let edit = |o: &mut Option<Open>, c: &mut Client, page: &str, edits: Value| -> Result<(), String> {
            let o = o.as_mut().unwrap();
            o.pages.handle(&json!({ "do": "edit", "page": page, "edits": edits }))?;
            kept(o, c)
        };
        let mut oa = Some(open_with(app_a.join("pages"), &mut a));
        let pages = [0, 1].map(|_| id(&oa.as_mut().unwrap().pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()));
        let first = pages.each_ref().map(|p| read(&mut oa, p)["blocks"][0]["id"].clone());
        for (p, block) in pages.iter().zip(&first) { edit(&mut oa, &mut a, p, json!([{ "do": "set_text", "block": block, "text": "0" }])).unwrap(); }
        sync_open(&mut oa, &app_a, &mut a);
        a.sync().unwrap();
        b.sync().unwrap();
        let mut ob = Some(open_with(app_b.join("pages"), &mut b));
        let faults = Arc::new(commonty_storage::boxes::Faults::default());
        faults.crash_after(n);
        a.faults = Some(faults.clone());
        // what the window heard is kept, and what it was typing
        let (mut kept, mut typing) = (["0".to_string(), "0".to_string()], None);
        for (round, which) in [0, 1, 0, 1].into_iter().enumerate() {
            let text = format!("{}", round + 1);
            typing = Some((which, text.clone()));
            let done = edit(&mut oa, &mut a, &pages[which], json!([{ "do": "set_text", "block": first[which], "text": text }]));
            if faults.crashed() { break; }
            done.unwrap();
            kept[which] = text;
            typing = None;
            // the last edit of all is not sent
            if round == 3 { break; }
            sync_open(&mut oa, &app_a, &mut a);
            if faults.crashed() { break; }
            let _ = a.sync();
            if faults.crashed() { break; }
            a.reclaim_cache();
            b.sync().unwrap();
            sync_open(&mut ob, &app_b, &mut b);
        }
        let killed = faults.crashed();
        std::mem::forget(oa.take());
        drop(a);
        let mut a = Client::open(&tmp.path().join("laptop")).unwrap();
        a.clock = Some(1_000_000);
        attach(&mut a, &bs);
        for s in &bs { s.offline.store(true, SeqCst); }
        let mut oa = Some(open_with(app_a.join("pages"), &mut a));
        for (i, p) in pages.iter().enumerate() {
            let text = shown(&read(&mut oa, p)).remove(0);
            assert!(text == kept[i] || typing == Some((i, text.clone())), "killed at {n}: page {i} opened with {text}, kept {kept:?}, typing {typing:?}");
            edit(&mut oa, &mut a, p, json!([{ "do": "split", "block": first[i], "at": text.len(), "new": "new-1", "type": "text" }])).unwrap_or_else(|e| panic!("killed at {n}: {e}"));
            let next = read(&mut oa, p)["blocks"][1]["id"].clone();
            edit(&mut oa, &mut a, p, json!([{ "do": "set_text", "block": next, "text": "offline" }])).unwrap_or_else(|e| panic!("killed at {n}: {e}"));
        }
        let want = pages.each_ref().map(|p| shown(&read(&mut oa, p)));
        for s in &bs { s.offline.store(false, SeqCst); }
        for _ in 0..3 {
            sync_open(&mut oa, &app_a, &mut a);
            a.sync().unwrap();
            b.sync().unwrap();
            sync_open(&mut ob, &app_b, &mut b);
            b.sync().unwrap();
            a.sync().unwrap();
        }
        for (o, who) in [(&mut oa, "this device"), (&mut ob, "the other")] {
            assert_eq!(pages.each_ref().map(|p| shown(&read(o, p))), want, "killed at {n}: {who}");
        }
        killed
    }

    #[test]
    fn both_devices_end_the_same_wherever_the_app_is_killed() {
        // each kill is a world of its own, several side by side; no step
        // before the first that comes too late is passed over
        use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
        let (next, steps) = (AtomicU64::new(0), AtomicU64::new(u64::MAX));
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
                s.spawn(|| loop {
                    let n = next.fetch_add(1, SeqCst);
                    if n >= steps.load(SeqCst) {
                        break;
                    }
                    if !killed_at(n) {
                        steps.fetch_min(n, SeqCst);
                    }
                });
            }
        });
        let steps = steps.into_inner();
        eprintln!("== killed at each of {steps} steps");
        assert!(steps > 60, "{steps}");
    }

    // an object that is never taken, asked about anew by every change of the
    // page list, and one is changed before every step: the sync still ends,
    // with the page beside it taken in
    #[test]
    fn an_object_that_stays_unread_ends_no_sync_late() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (mut a, mut b) = two_devices(tmp.path());
        let (app_a, app_b) = (tmp.path().join("laptop-app"), tmp.path().join("phone-app"));
        let mut oa = Some(open_with(app_a.join("pages"), &mut a));
        let add = |o: &mut Open, c: &Client, title: &str| {
            let page = id(&o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap());
            o.pages.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
            kept(o, c).unwrap();
            page
        };
        let here = add(oa.as_mut().unwrap(), &a, "Here");
        let mut ob = Some(open_with(app_b.join("pages"), &mut b));
        let there = add(ob.as_mut().unwrap(), &b, "From the phone");
        sync_open(&mut ob, &app_b, &mut b);
        b.put(&format!(".commonty/pages/{there}/u/{}/{:016}", "ab".repeat(32), 1), b"not a page").unwrap();
        b.sync().unwrap();
        a.sync().unwrap();
        let (state, steps) = (std::cell::RefCell::new(&mut oa), std::cell::Cell::new(0));
        sync_by(&|f| {
            let mut s = state.borrow_mut();
            steps.set(steps.get() + 1);
            assert!(steps.get() < 30, "the sync goes on and on");
            let o = s.as_mut().unwrap();
            o.pages.handle(&json!({ "do": "edit", "page": here, "edits": [{ "do": "set_title", "title": format!("Here {}", steps.get()) }] })).unwrap();
            f(&mut s);
        }, &app_a, &mut a);
        let o = oa.as_mut().unwrap();
        assert!(o.pages.refused() > 0);
        let tree = o.pages.handle(&json!({ "do": "open" })).unwrap()["tree"].to_string();
        assert!(tree.contains("From the phone"), "{tree}");
    }
}
