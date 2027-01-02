// One library, two devices, each on its own storage client over one box: what
// each changes apart is kept, on the photo and on the album.
mod common;
use common::World as Records;
use commonty_photos_core::library::Library;
use commonty_photos_core::pack::{self, Size};
use commonty_photos_store::colours::{self, Change};
use commonty_photos_store::library::Upload;
use commonty_photos_store::{Added, Blobs, Given, Photos};
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::merged;
use commonty_storage::VersionId;
use std::sync::{atomic::Ordering::SeqCst, Arc, Mutex, MutexGuard};
use tempfile::TempDir;

const T: i64 = 1_700_000_000;
const SUMMER: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

// a device's own storage, as the app's Store is
struct Device(Mutex<Client>);

impl Device {
    fn client(&self) -> MutexGuard<'_, Client> { self.0.lock().unwrap() }
}

impl Blobs for Device {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.client().get(n).map_err(|e| e.to_string()) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.client().put(n, b).map(drop).map_err(|e| e.to_string()) }
    fn delete(&self, n: &str) -> Result<(), String> { self.client().delete(n).map_err(|e| e.to_string()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.client().list().into_iter().filter(|l| l.name.starts_with(p)).map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
    fn update(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        merged::update(&mut self.client(), n, join, change)
    }
    fn update_here(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        merged::update_here(&mut self.client(), n, join, change)
    }
    fn change(&self, n: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(Option<String>, Vec<u8>), String> {
        let seen = seen.and_then(|s| s.split_once('.')).map(|(d, n)| VersionId { device: d.parse().unwrap(), seq: n.parse().unwrap() });
        merged::change_on(&mut self.client(), n, join, seen, before, mine).map(|(id, now)| (Some(stamp(id)), now))
    }
    fn put_stamped(&self, n: &str, b: &[u8]) -> Result<Option<String>, String> { self.client().put(n, b).map(|id| Some(stamp(id))).map_err(|e| e.to_string()) }
}
fn stamp(id: VersionId) -> String { format!("{}.{}", id.device, id.seq) }

struct World { _dir: TempDir, store: Arc<MemStore>, records: Records, devices: Vec<(Device, Photos)>, id: [u8; 32], other: [u8; 32] }

fn jpeg(seed: u32) -> Vec<u8> {
    let px: Vec<u8> = (0..32u32 * 32 * 3).map(|i| (i.wrapping_mul(seed) >> 3) as u8).collect();
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 90).encode(&px, 32, 32, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

fn open(records: &Records, dir: &std::path::Path) -> Photos { Photos::open(dir, [1; 32], [2; 32], records.facts(dir)).unwrap() }

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(MemStore::new(1 << 40));
    let (first, rk) = Client::init(&dir.path().join("c0"), "d0").unwrap();
    let second = Client::create(&dir.path().join("c1"), "d1", Keys::from_recovery(&rk).unwrap()).unwrap();
    let mut devices = Vec::new();
    let records = Records::default();
    for (i, mut c) in [first, second].into_iter().enumerate() {
        c.attach(1, "r", "h", "b", store.clone());
        c.sync().unwrap();
        devices.push((Device(Mutex::new(c)), open(&records, &dir.path().join(format!("p{i}")))));
    }
    let up = |name: &str, seed| Upload { name: name.into(), bytes: jpeg(seed), from: None, modified: T, given: Given::default() };
    let (b, p) = &mut devices[0];
    let ids: Vec<[u8; 32]> = p.add(b, vec![up("a.jpg", 7), up("b.jpg", 13)], T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect();
    p.album(b, SUMMER, |l| l.album_new(SUMMER, "Summer", T)).unwrap();
    let mut w = World { _dir: dir, store, records, devices, id: ids[0], other: ids[1] };
    w.sync();
    w
}

impl World {
    // storage's syncs until both have all, then each app's look at it
    fn sync(&mut self) {
        for _ in 0..2 {
            for d in 0..2 { self.send(d); }
            for (b, p) in &mut self.devices { p.refresh(b).unwrap(); }
        }
    }
    // a device's storage and records, its Photos not looked at them yet
    fn send(&self, d: usize) {
        self.devices[d].0.client().sync().unwrap();
        self.records.sync(&self.dir(d));
    }
    fn dir(&self, d: usize) -> std::path::PathBuf { self._dir.path().join(format!("p{d}")) }
    fn change(&mut self, device: usize, now: i64, f: impl FnOnce(&mut Library, &[u8; 32]) -> Result<(), String>) -> Result<(), String> {
        let id = self.id;
        let (b, p) = &mut self.devices[device];
        p.change(b, &id, now, |l| f(l, &id))
    }
    fn album(&mut self, device: usize, f: impl FnOnce(&mut Library) -> Result<(), String>) {
        let (b, p) = &mut self.devices[device];
        p.album(b, SUMMER, f).unwrap();
    }
    fn both(&self, check: impl Fn(&Library)) {
        for (_, p) in &self.devices { check(p.library()); }
    }
}

#[test]
fn a_favourite_on_one_device_and_a_caption_on_another_are_both_kept() {
    for favourite_later in [true, false] {
        let mut w = world();
        let (f, c) = if favourite_later { (T + 9, T + 5) } else { (T + 5, T + 9) };
        w.change(0, f, |l, id| l.favourite(id, true)).unwrap();
        w.change(1, c, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
        w.sync();
        w.both(|l| {
            let i = l.get(&w.id).unwrap();
            assert!(i.favourite && i.caption.as_deref() == Some("Lake"), "{i:?}");
        });
    }
}

// What another device changed is known of and is only on the box: the
// change is taken and shown with the box not asked, and both are kept
#[test]
fn a_change_asks_no_box_and_is_joined_with_another_devices_later() {
    for seen in [true, false] {
        let mut w = world();
        let id = w.id;
        w.change(0, T + 5, |l, id| l.favourite(id, true)).unwrap();
        w.album(0, |l| l.album_add(SUMMER, &[id]));
        w.send(0);
        // only on the box, for this device; its Photos has looked, or not yet
        let c1 = w._dir.path().join("c1");
        w.send(1);
        if seen { let (b, p) = &mut w.devices[1]; p.refresh(b).unwrap(); }
        for kept in ["cache", "keep"] { for f in std::fs::read_dir(c1.join(kept)).into_iter().flatten().flatten() { if f.path().is_file() { std::fs::remove_file(f.path()).unwrap(); } } }
        let reads = w.store.reads.load(SeqCst);
        let other = w.other;
        w.change(1, T + 9, |l, id| l.hide(id, true)).unwrap();
        w.change(1, T + 9, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
        w.album(1, |l| l.album_add(SUMMER, &[other]));
        let (b, p) = &mut w.devices[1];
        let turned = commonty_photos_core::recipe::Recipe { turns: 1, ..Default::default() };
        assert_eq!(p.edit_over(b, &id, T + 10, Some(turned.clone()), None, &[], &[]).unwrap(), None);
        let i = p.library().get(&id).unwrap();
        assert!(i.hidden && i.caption.is_some() && i.edits.is_some(), "shown at once: {i:?}");
        assert_eq!(w.store.reads.load(SeqCst), reads, "the box was asked");
        w.sync();
        w.sync();
        w.both(|l| {
            let i = l.get(&id).unwrap();
            assert!(i.favourite && i.hidden && i.caption.as_deref() == Some("Lake") && i.edits.as_ref() == Some(&turned), "{i:?}");
            assert_eq!(l.albums[SUMMER].items.iter().collect::<std::collections::BTreeSet<_>>(), [&id, &other].into());
        });
    }
}

// The app stopped after a change that was noted alone: the next one is still
// made on that, not on what the record as a whole had before it
#[test]
fn a_change_after_a_restart_is_made_on_the_one_before_it() {
    let mut w = world();
    let id = w.id;
    w.change(0, T + 5, |l, id| l.favourite(id, true)).unwrap();
    w.records.stop(&w.dir(0));
    w.devices[0].1 = open(&w.records, &w.dir(0));
    for d in [0, 1] { w.send(d); }
    { let (b, p) = &mut w.devices[1]; p.refresh(b).unwrap(); }
    w.change(1, T + 6, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
    for d in [1, 0] { w.send(d); }
    w.change(0, T + 9, |l, id| l.favourite(id, false)).unwrap();
    w.sync();
    w.sync();
    w.both(|l| { let i = l.get(&id).unwrap(); assert!(!i.favourite && i.caption.is_some(), "{i:?}"); });
}

#[test]
fn a_change_made_before_the_app_looked_again_keeps_what_the_records_already_have() {
    // on this device by then, or only on the box: a change waits for no box
    for here in [true, false] {
        let mut w = world();
        w.change(0, T + 5, |l, id| l.favourite(id, true)).unwrap();
        w.send(0);
        // the second device has it, its Photos has not looked yet
        if here { w.send(1); }
        w.change(1, T + 9, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
        assert_eq!(w.devices[1].1.library().get(&w.id).unwrap().favourite, here, "the change shows what came");
        w.sync();
        w.both(|l| assert!(l.get(&w.id).unwrap().favourite && l.get(&w.id).unwrap().caption.is_some()));
    }
}

// A later version's entry, by its file's form and by its edits: shown as far as
// it reads, and nothing of the later version is written over or freed
#[test]
fn what_a_later_version_wrote_is_shown_and_left() {
    use commonty_photos_core::recipe::Recipe;
    use commonty_records_store::app::{Bytes, Kept, Table, Text};
    const ENTRIES: Table = Table::new("photos.entries", 1);
    let mut w = world();
    let (id, other) = (w.id, w.other);
    let r = |id: &[u8; 32]| -> [u8; 16] { id[..16].try_into().unwrap() };
    let app = |w: &World, d: usize| w.records.home(&w.dir(d)).app("photos");
    let mut file = app(&w, 0).read(|db| db.bytes(&ENTRIES, r(&id), Bytes::new("file"))).unwrap().unwrap();
    file[0] = 2;
    file.extend(b"more");
    app(&w, 0).edit(&ENTRIES, |e| {
        e.put(r(&id), Bytes::new("file"), &file);
        e.put(r(&id), Text::new("later"), "its own");
    }).unwrap();
    w.sync();
    w.change(1, T + 9, |l, id| l.favourite(id, true)).unwrap();
    // what it would leave out is not written
    assert!(w.change(1, T + 9, |l, id| { l.items.get_mut(id).unwrap().width = 9; Ok(()) }).is_err());
    w.sync();
    w.both(|l| { let i = l.get(&id).unwrap(); assert!(i.favourite && i.width == 32, "{i:?}"); });
    assert_eq!(app(&w, 1).read(|db| (db.bytes(&ENTRIES, r(&id), Bytes::new("file")), db.text(&ENTRIES, r(&id), Text::new("later")))).unwrap(), (Some(file), Some("its own".into())));
    // edits that do not read are never as if there were none, nor saved over
    // (the last is of a file whose batch is not here yet)
    for bad in ["{\"turns\":1,\"blur\":{}}{".to_string(), "no edit".into(), format!("{} {{\"turns\":1}}", "ab".repeat(32))] {
        app(&w, 0).edit(&ENTRIES, |e| e.put(r(&other), Kept::new("edits"), &bad)).unwrap();
        w.sync();
        w.both(|l| assert_eq!(l.get(&other).unwrap().edits, Some(Recipe::default()), "{bad}"));
        for (b, p) in &mut w.devices {
            assert!(p.edits(&other).is_err(), "{bad}");
            assert!(p.edit(b, &other, T + 20, Some(Recipe { turns: 2, ..Default::default() })).is_err());
            assert!(p.edit_over(b, &other, T + 20, None, None, &[], &[]).is_err());
        }
    }
}

#[test]
fn a_mark_taken_off_stays_off_and_a_photo_taken_out_of_trash_stays_out() {
    let mut w = world();
    w.change(0, T + 1, |l, id| l.favourite(id, true).and_then(|_| l.trash(id, T + 1))).unwrap();
    w.sync();
    // a device whose clock is far behind takes both back
    w.change(1, T - 90_000, |l, id| l.favourite(id, false).and_then(|_| l.restore(id))).unwrap();
    w.change(0, T + 9, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
    w.sync();
    w.both(|l| {
        let i = l.get(&w.id).unwrap();
        assert!(!i.favourite && i.trashed.is_none() && i.caption.is_some(), "{i:?}");
    });
}

#[test]
fn an_album_keeps_what_both_devices_put_in_and_loses_what_one_took_out() {
    let mut w = world();
    let (a, b) = (w.id, w.other);
    w.album(0, |l| l.album_add(SUMMER, &[a]));
    w.sync();
    w.album(0, |l| l.album_remove(SUMMER, &[a]));
    w.album(1, |l| l.album_add(SUMMER, &[b]));
    w.sync();
    w.both(|l| {
        assert_eq!(l.albums.len(), 1, "no album beside it");
        assert_eq!(l.albums[SUMMER].items, vec![b]);
    });
}

// "Revert to original" saved on one device: the photo has no edits on the
// other either, even where that one changed something else meanwhile
#[test]
fn a_saved_revert_gives_the_original_back_on_every_device() {
    let mut w = world();
    let edits = |w: &World, d: usize| w.devices[d].1.get(&w.id, false).unwrap().edits.clone();
    let turned = commonty_photos_core::recipe::Recipe { turns: 1, straighten: 3.5, ..Default::default() };
    { let (b, p) = &mut w.devices[0]; p.edit(b, &w.id, T, Some(turned.clone())).unwrap(); }
    w.sync();
    assert_eq!((edits(&w, 0), edits(&w, 1)), (Some(turned.clone()), Some(turned)));
    { let (b, p) = &mut w.devices[1]; p.edit(b, &w.id, T + 1, None).unwrap(); }
    w.change(0, T + 2, |l, id| l.caption(id, Some("the lake".into()))).unwrap();
    w.sync();
    for d in 0..2 {
        assert_eq!(edits(&w, d), None, "device {d}");
        assert_eq!(w.devices[d].1.get(&w.id, false).unwrap().caption.as_deref(), Some("the lake"));
    }
}

// a colour saved, named or removed on one device is so on the other, and what
// each did before it saw the other's is all kept
#[test]
fn saved_colours_are_on_every_device() {
    let mut w = world();
    let names = |w: &World, d: usize| { let mut n: Vec<String> = colours::read(&w.devices[d].0).saved.into_iter().map(|s| s.name).collect(); n.sort(); n };
    let does = |w: &World, d: usize, c: Change| colours::change(&w.devices[d].0, &c).map(drop);
    does(&w, 0, Change::Save { color: "#1d5c42ff", name: " Sea " }).unwrap();
    does(&w, 0, Change::Save { color: "#FF0000FF", name: "Red" }).unwrap();
    does(&w, 0, Change::Used("#FF0000FF")).unwrap();
    w.sync();
    assert_eq!((names(&w, 0), names(&w, 1)), (vec!["Red".to_string(), "Sea".into()], vec!["Red".into(), "Sea".into()]));
    assert_eq!(colours::read(&w.devices[1].0).recent, ["#FF0000FF"]);
    // one names, the other removes and saves, neither having seen the other's
    does(&w, 0, Change::Save { color: "#1D5C42FF", name: "Lake" }).unwrap();
    does(&w, 1, Change::Forget("#FF0000FF")).unwrap();
    w.sync();
    does(&w, 1, Change::Save { color: "#1D447080", name: "Sky" }).unwrap();
    w.sync();
    for d in 0..2 { assert_eq!(names(&w, d), ["Lake", "Sky"], "device {d}"); }
    for (color, name) in [("red", "Red"), ("#1D5C42FF", " "), ("#1D5C42FF", &"x".repeat(61))] {
        assert!(does(&w, 0, Change::Save { color, name }).is_err());
    }
}

// how solid marks are, on every device; the marks of the edit that lost are
// as they were too
#[test]
fn marks_are_as_solid_on_every_device() {
    use commonty_photos_core::recipe::Recipe;
    let mut w = world();
    let id = w.id;
    let recipe = |x: f32, o: f32| -> Recipe { serde_json::from_value(serde_json::json!({ "markup": [{ "kind": "arrow", "from": { "x": x, "y": 0.1 }, "to": { "x": 0.9, "y": 0.9 }, "color": "#ff0000", "width": 0.01, "opacity": o }] })).unwrap() };
    let edit = |w: &mut World, d: usize, now, r: Option<Recipe>| { let (b, p) = &mut w.devices[d]; p.edit(b, &id, now, r) };
    let on = |w: &World, d: usize| w.devices[d].1.edits(&id).unwrap();
    edit(&mut w, 0, T + 1, Some(recipe(0.1, 0.3))).unwrap();
    w.sync();
    for d in 0..2 { assert_eq!(on(&w, d).edits, Some(recipe(0.1, 0.3)), "device {d}"); }
    // both edit apart: one is shown on both, each has its own opacity
    edit(&mut w, 0, T + 9, Some(recipe(0.2, 0.4))).unwrap();
    edit(&mut w, 1, T + 5, Some(recipe(0.3, 0.6))).unwrap();
    w.sync();
    let both = on(&w, 0);
    assert_eq!(both, on(&w, 1), "the same on both");
    assert!(both.unseen(&[]).len() == 2 && both.unseen(&[recipe(0.2, 0.4), recipe(0.3, 0.6)]).is_empty(), "{both:?}");
    for d in &w.devices { assert_eq!(d.1.library().get(&id).unwrap().edits, both.edits, "the one shown"); }
    // refused: nothing of it is kept
    assert!(edit(&mut w, 0, T + 10, Some(recipe(0.2, 1.5))).is_err());
    assert_eq!(on(&w, 0), both);
}

// another device's edit is only on the box: Save waits for no box and asks
// nothing, and both edits are there once this device has heard of it
#[test]
fn an_edit_over_one_that_is_not_on_this_device_is_saved_and_both_are_kept() {
    use commonty_photos_core::recipe::Recipe;
    let turned = |turns| Some(Recipe { turns, ..Default::default() });
    for clock in [86_400, 1] {
        let mut w = world();
        let id = w.id;
        { let (b, p) = &mut w.devices[1]; assert_eq!(p.edit_over(b, &id, T + clock, turned(1), None, &[], &[]).unwrap(), None); }
        w.send(1);
        let reads = w.store.reads.load(SeqCst);
        let (b, p) = &mut w.devices[0];
        assert_eq!(p.edit_over(b, &id, T + 5, turned(2), None, &[], &[]).unwrap(), None);
        assert_eq!(p.library().get(&id).unwrap().edits, turned(2), "shown at once");
        assert_eq!(w.store.reads.load(SeqCst), reads, "the box was asked");
        w.sync();
        let has: Vec<_> = w.devices.iter().map(|(_, p)| p.edits(&id).unwrap()).collect();
        assert_eq!(has[0], has[1], "the same on both");
        let mut both = has[0].unseen(&[]);
        both.sort_by_key(|r| r.turns);
        assert_eq!(both, [turned(1).unwrap(), turned(2).unwrap()], "{clock}: {has:?}");
        // the editor, opened now, says so
        let (b, p) = &mut w.devices[0];
        assert!(p.edit_over(b, &id, T + 90_000, turned(3), None, &[], &[]).unwrap().is_some(), "asked about both");
    }
}

// another device saved since this one's editor opened: nothing is saved
// until the person chose, also where Photos here has not looked yet
#[test]
fn an_edit_over_another_devices_is_asked_about() {
    use commonty_photos_core::recipe::Recipe;
    let mut w = world();
    let id = w.id;
    let turned = |turns| Some(Recipe { turns, ..Default::default() });
    // its clock runs a day ahead
    { let (b, p) = &mut w.devices[1]; assert_eq!(p.edit_over(b, &id, T + 86_400, turned(1), None, &[], &[]).unwrap(), None); }
    for d in [1, 0] { w.send(d); }
    let (b, p) = &mut w.devices[0];
    assert_eq!(p.edit_over(b, &id, T + 5, turned(2), None, &[], &[]).unwrap().unwrap().there, turned(1));
    assert_eq!(p.edits(&id).unwrap().edits, turned(1), "nothing saved");
    // the same edit made twice is no question
    assert_eq!(p.edit_over(b, &id, T + 5, turned(1), None, &[], &[]).unwrap(), None);
    assert_eq!(p.edit_over(b, &id, T + 6, turned(2), turned(1), &[], turned(1).as_slice()).unwrap(), None);
    w.sync();
    for (_, p) in &w.devices {
        let e = p.edits(&id).unwrap();
        assert_eq!((e.edits, e.apart), (turned(2), turned(1).into_iter().collect()));
    }
}

// two saves on one device at the same moment, each over the same edit: one is
// saved and the other is asked about, never both as if they had been
#[test]
fn of_two_edits_saved_at_once_one_is_asked_about() {
    use commonty_photos_core::recipe::Recipe;
    let w = world();
    let (id, dir) = (w.id, w.dir(0));
    let edit = |n: u32| Some(Recipe { straighten: n as f32 / 100.0, ..Default::default() });
    let (b, mut one, mut two) = (&w.devices[0].0, open(&w.records, &dir), open(&w.records, &dir));
    for p in [&mut one, &mut two] { p.refresh(b).unwrap(); }
    let mut was = None;
    for n in 0..200 {
        let (at, over) = (std::sync::Barrier::new(2), &was);
        let save = |p: &mut Photos, to: Option<Recipe>| { at.wait(); p.edit_over(b, &id, T, to, over.clone(), &[], &[]).unwrap() };
        let (x, y) = std::thread::scope(|s| {
            let x = s.spawn(|| save(&mut one, edit(2 * n + 1)));
            let y = save(&mut two, edit(2 * n + 2));
            (x.join().unwrap(), y)
        });
        let now = one.edits(&id).unwrap().edits;
        match (x, y) {
            (None, Some(asked)) => assert!(now == edit(2 * n + 1) && asked.there == now),
            (Some(asked), None) => assert!(now == edit(2 * n + 2) && asked.there == now),
            (x, y) => panic!("round {n}: {x:?} {y:?}"),
        }
        was = now;
    }
}

// the editor is open here on the photo without edits; other devices save, one
// after the other, before Save here. Each of theirs is asked about once and
// kept, whichever of them the join shows
#[test]
fn edits_that_come_while_the_editor_is_open_are_each_asked_about() {
    use commonty_photos_core::recipe::Recipe;
    let turned = |turns: u8| Recipe { turns, flip: true, ..Default::default() };
    // `mine_first`: saved here once already, over nothing, while theirs was on its way
    for (mine_first, clock) in [(false, 0), (true, 50), (true, 0)] {
        let mut w = world();
        let id = w.id;
        let mine = Recipe { brightness: 0.2, ..Default::default() };
        let (mut over, mut seen) = (None, vec![]);
        if mine_first {
            let (b, p) = &mut w.devices[0];
            assert_eq!(p.edit_over(b, &id, T + 20, Some(mine.clone()), None, &[], &[]).unwrap(), None);
            over = Some(mine.clone());
        }
        let last = Recipe { brightness: 0.4, ..Default::default() };
        for n in [1, 2] {
            // the other device, which has not heard of any here
            let (b, p) = &mut w.devices[1];
            p.edit(b, &id, T + clock + n, Some(turned(n as u8))).unwrap();
            for d in [1, 0, 1] { w.send(d); }
            // no look at Photos in between: Save meets what is stored
            let (b, p) = &mut w.devices[0];
            let asked = p.edit_over(b, &id, T + 100, Some(last.clone()), over.clone(), &seen, &[]).unwrap();
            let asked = asked.unwrap_or_else(|| panic!("not asked: {mine_first} {clock} {n}: {:?}", p.edits(&id)));
            assert_eq!(asked.unseen, [turned(n as u8)], "{mine_first} {clock} {n}");
            // Keep theirs, or closed: seen by now
            seen.extend(asked.unseen);
            over = asked.there;
        }
        let (b, p) = &mut w.devices[0];
        assert_eq!(p.edit_over(b, &id, T + 100, Some(last.clone()), over, &seen, &[turned(2)]).unwrap(), None);
        w.sync();
        for (_, p) in &w.devices {
            let e = p.edits(&id).unwrap();
            assert_eq!((e.edits, e.apart), (Some(last.clone()), vec![turned(2)]), "{mine_first} {clock}");
        }
    }
}

// both came before Save: one question, and none of the two is lost
#[test]
fn two_edits_that_came_are_one_question() {
    use commonty_photos_core::recipe::Recipe;
    let turned = |turns: u8| Recipe { turns, flip: true, ..Default::default() };
    let (mine, mut w) = (Recipe { brightness: 0.2, ..Default::default() }, world());
    let id = w.id;
    // the two others save without having seen each other
    for d in [0, 1] { let (b, p) = &mut w.devices[d]; p.edit(b, &id, T + 1 + d as i64, Some(turned(1 + d as u8))).unwrap(); }
    w.sync();
    let (b, p) = &mut w.devices[0];
    let asked = p.edit_over(b, &id, T + 5, Some(mine.clone()), None, &[], &[]).unwrap().expect("asked");
    // which of them is shown the records say, the same on both devices
    let there = asked.there.clone().unwrap();
    let beside = turned(3 - there.turns);
    assert_eq!(asked.unseen, [there.clone(), beside.clone()]);
    assert_eq!(w.devices[1].1.library().get(&id).unwrap().edits, Some(there));
    let (b, p) = &mut w.devices[0];
    // the one that is stored was shown, the one beside it was not
    let again = p.edit_over(b, &id, T + 5, Some(mine.clone()), asked.there.clone(), &[], &[]).unwrap().expect("asked");
    assert_eq!(again.unseen, [beside]);
    assert_eq!(p.edit_over(b, &id, T + 5, Some(mine.clone()), asked.there, &asked.unseen, &asked.unseen).unwrap(), None);
    let e = p.edits(&id).unwrap();
    assert_eq!((e.edits, e.apart.len()), (Some(mine), 2));
}

// saved on both at one clock reading: one is shown, the other is beside it
#[test]
fn two_edits_saved_at_the_same_moment_are_both_there() {
    use commonty_photos_core::recipe::Recipe;
    let turned = |turns: u8| Recipe { turns, flip: true, ..Default::default() };
    for swapped in [false, true] {
        let mut w = world();
        let id = w.id;
        for d in [0, 1] {
            let (b, p) = &mut w.devices[d];
            p.edit(b, &id, T + 5, Some(turned(1 + (d ^ usize::from(swapped)) as u8))).unwrap();
        }
        w.sync();
        let has = |d: usize| { let (_, p) = &w.devices[d]; p.edits(&id).unwrap() };
        let (one, two) = (has(0), has(1));
        assert_eq!(one, two, "the same on both");
        let all = one.unseen(&[]);
        assert!(all.len() == 2 && all.contains(&turned(1)) && all.contains(&turned(2)), "{one:?}");
        // and it can be deleted as any other
        let (b, p) = &mut w.devices[0];
        p.change(b, &id, T + 6, |l| l.trash(&id, T + 6)).unwrap();
        assert_eq!(p.purge(b, T + 7, true, true).unwrap(), 1);
    }
}

// Save, Cancel's draft and "Revert to original": what is stored of the photo
// is its record alone; no file is written
#[test]
fn save_and_revert_change_the_recipe_and_never_the_original() {
    use commonty_photos_core::recipe::Recipe;
    let mut w = world();
    let id = w.id;
    let all = |b: &Device| -> std::collections::BTreeMap<String, (String, Vec<u8>)> { b.list("photos/").unwrap().into_iter().map(|(n, v)| { let x = b.get(&n).unwrap(); (n, (v, x)) }).collect() };
    let (b, p) = &mut w.devices[0];
    let (before, original) = (all(b), p.original(b, &id, false).unwrap());
    assert!(before.keys().any(|n| n.starts_with("photos/o/")));
    // which files were written since: not one of them again, even with the same bytes
    let changed = |b: &Device| -> Vec<String> { all(b).into_iter().filter(|(n, x)| before.get(n) != Some(x)).map(|(n, _)| n.split('/').take(2).collect::<Vec<_>>().join("/")).collect() };
    let edit = Recipe { turns: 1, brightness: 0.3, ..Default::default() };
    p.edit(b, &id, T + 5, Some(edit.clone())).unwrap();
    assert_eq!(changed(b), [""; 0], "Save");
    assert_eq!((p.original(b, &id, false).unwrap(), p.edits(&id).unwrap().edits), (original.clone(), Some(edit)));
    // Reset, then Save
    p.edit(b, &id, T + 9, None).unwrap();
    assert_eq!(changed(b), [""; 0], "Revert");
    assert_eq!((p.original(b, &id, false).unwrap(), p.edits(&id).unwrap().edits), (original, None));
}

// a photo added on one device, into the month the others are in
fn add(w: &mut World, device: usize, name: &str, seed: u32) -> [u8; 32] {
    let (b, p) = &mut w.devices[device];
    match &p.add(b, vec![Upload { name: name.into(), bytes: jpeg(seed), from: None, modified: T, given: Given::default() }], T).unwrap()[0] {
        Added::Entry { id, .. } => *id,
        Added::Failed(e) => panic!("{e}"),
    }
}

// every photo has its grid pictures, on both devices
fn all_drawn(w: &World, ids: &[[u8; 32]]) {
    for (d, (b, p)) in w.devices.iter().enumerate() {
        for (n, id) in ids.iter().enumerate() {
            for size in [Size::Grid, Size::Grid2x] {
                assert!(p.image(b, size, id, false).is_ok(), "device {d}, photo {n}, {size:?}: {:?}", p.image(b, size, id, false).err());
            }
        }
    }
}

#[test]
fn photos_added_apart_to_one_month_keep_their_grid_pictures() {
    let mut w = world();
    let mut ids = vec![w.id, w.other];
    // looked at, so each device has the packs in its memory
    all_drawn(&w, &ids);
    for round in 0..3 {
        ids.push(add(&mut w, 0, "c.jpg", 17 + round));
        ids.push(add(&mut w, 1, "d.jpg", 37 + round));
        w.sync();
        all_drawn(&w, &ids);
    }
    assert_eq!(w.devices[0].0.list("photos/p/g/").unwrap().len(), 1, "one pack, no copy beside it");
}

#[test]
fn a_photo_added_before_the_app_looked_again_leaves_the_others_grid_pictures() {
    let mut w = world();
    all_drawn(&w, &[w.id, w.other]);
    let c = add(&mut w, 0, "c.jpg", 17);
    // storage on the second device has it, its Photos has not looked yet
    for d in [0, 1] { w.send(d); }
    let d = add(&mut w, 1, "d.jpg", 37);
    w.sync();
    all_drawn(&w, &[w.id, w.other, c, d]);
}

#[test]
fn a_grid_picture_that_was_lost_is_made_again_from_the_photo() {
    let mut w = world();
    let c = add(&mut w, 0, "c.jpg", 17);
    w.sync();
    assert!(w.devices[1].1.undrawn(&w.devices[1].0).unwrap().is_empty());
    // as an earlier version left it: a pack written over with its own two
    for size in ["g", "g2"] {
        let (b, _) = &w.devices[0];
        let name = b.list(&format!("photos/p/{size}/")).unwrap()[0].0.clone();
        let two: Vec<_> = pack::tiles(&b.get(&name).unwrap()).unwrap().into_iter().filter(|(id, _)| *id != c).collect();
        b.put(&name, &pack::build(&two.iter().map(|(id, t)| (*id, t.as_slice())).collect::<Vec<_>>())).unwrap();
    }
    w.sync();
    let (b, p) = &mut w.devices[1];
    assert!(p.image(b, Size::Grid, &c, false).is_err());
    assert_eq!(p.undrawn(b).unwrap(), vec![c]);
    let r = commonty_photos_render::picture(&p.image(b, Size::Screen, &c, false).unwrap(), 1).unwrap();
    p.draw_again(b, &c, &r).unwrap();
    assert!(p.undrawn(b).unwrap().is_empty());
    w.sync();
    all_drawn(&w, &[w.id, w.other, c]);
}

#[test]
fn a_photo_deleted_for_good_does_not_come_back_with_the_others_pack() {
    let mut w = world();
    let (gone, other) = (w.id, w.other);
    w.change(0, T + 1, |l, id| l.trash(id, T + 1)).unwrap();
    w.sync();
    { let (b, p) = &mut w.devices[0]; assert_eq!(p.purge(b, T + 2, true, true).unwrap(), 1); p.tidy(b).unwrap(); }
    let d = add(&mut w, 1, "d.jpg", 37);
    w.sync();
    all_drawn(&w, &[other, d]);
    for (b, _) in &w.devices {
        for (n, _) in b.list("photos/p/").unwrap() {
            assert!(!pack::ids(&b.get(&n).unwrap()).unwrap().contains(&gone), "{n}");
        }
    }
}

// What later parts of Photos know of a photo (`Item::other`)
fn fact(w: &mut World, d: usize, id: &[u8; 32], name: &str, v: Option<serde_json::Value>) -> Result<(), String> {
    let (b, p) = &mut w.devices[d];
    p.change(b, id, T, |l| {
        let all = &mut l.items.get_mut(id).unwrap().other;
        match v { Some(v) => { all.insert(name.into(), v); } None => { all.remove(name); } }
        Ok(())
    })
}

#[test]
fn facts_set_apart_are_both_there_and_one_not_known_is_refused() {
    use serde_json::json;
    let mut w = world();
    let id = w.id;
    let known = [("people", json!(["Ana"])), ("archived", json!(true)), ("with", json!({ "of": hex::encode(w.other), "as": "motion" })), ("bare", json!(true)),
        ("import", json!("x")), ("touched", json!(true)), ("copyOf", json!(hex::encode(w.other))), ("approved", json!({ "at": 1, "for": [] })), ("dates", json!({ "right": true })),
        ("mark", json!("8D3F")), ("film", json!([5, 7])), ("looked", json!(2))];
    for (n, (name, v)) in known.iter().enumerate() { fact(&mut w, n % 2, &id, name, Some(v.clone())).unwrap(); }
    w.change(0, T, |l, id| l.favourite(id, true)).unwrap();
    w.sync();
    w.both(|l| {
        let i = l.get(&id).unwrap();
        assert!(i.favourite);
        for (name, v) in &known { assert_eq!(i.other.get(*name), Some(v), "{name}"); }
    });
    // taken off on one, it is off on both, and the rest stays
    fact(&mut w, 1, &id, "archived", None).unwrap();
    w.sync();
    w.both(|l| assert!(!l.get(&id).unwrap().other.contains_key("archived") && l.get(&id).unwrap().other.len() == known.len() - 1));
    // one Photos has no field for would be lost at the next opening
    assert!(fact(&mut w, 0, &id, "unheard", Some(json!(1))).is_err());
    assert!(fact(&mut w, 0, &id, "dates", Some(json!({ "right": true, "unheard": 1 }))).is_err());
    w.both(|l| assert!(!l.get(&id).unwrap().other.contains_key("unheard")));
}

// of two changes of one thing made apart the later shows, on every device,
// whichever device made it and however often the other had changed things before
#[test]
fn the_later_of_two_changes_made_apart_shows() {
    let mut w = world();
    let id = w.id;
    for n in 0..12usize {
        let (first, later) = (n % 2, 1 - n % 2);
        // the earlier one also made more changes
        for d in [first, first, first, later] {
            std::thread::sleep(std::time::Duration::from_millis(3));
            let said = format!("{n} {d}");
            w.change(d, T, |l, id| { l.caption(id, Some(said.clone()))?; l.favourite(id, true)?; l.hide(id, true) }).unwrap();
            // on and off again on the later one
            if d == later { w.change(d, T, |l, id| { l.favourite(id, false)?; l.hide(id, false) }).unwrap(); }
            fact(&mut w, d, &id, "archived", Some(said.clone().into())).unwrap();
            w.album(d, |l| l.album_rename(SUMMER, &said));
        }
        w.sync();
        let want = format!("{n} {later}");
        w.both(|l| {
            let i = l.get(&id).unwrap();
            assert_eq!((i.caption.as_deref(), i.favourite, i.hidden, i.other["archived"].as_str()), (Some(want.as_str()), false, false, Some(want.as_str())));
            assert_eq!(l.albums[SUMMER].name, want);
        });
        // put on by one, and taken off by the other later
        let said = |w: &mut World, d: usize, on: bool| {
            std::thread::sleep(std::time::Duration::from_millis(3));
            w.change(d, T, |l, id| l.caption(id, on.then(|| "x".into()))).unwrap();
            fact(w, d, &id, "archived", on.then(|| true.into())).unwrap();
            let (b, p) = &mut w.devices[d];
            p.album_details(b, SUMMER, |a| (a.about, a.by_hand) = (if on { "x".into() } else { String::new() }, on)).unwrap();
        };
        said(&mut w, first, true);
        said(&mut w, later, true);
        said(&mut w, later, false);
        w.sync();
        w.both(|l| {
            let i = l.get(&id).unwrap();
            assert!(i.caption.is_none() && !i.other.contains_key("archived") && !l.details.contains_key(SUMMER), "{i:?} {:?}", l.details);
        });
    }
}

#[test]
fn a_copy_says_what_it_is_of_on_every_device_and_keeps_the_original_its_photo_leaves() {
    let mut w = world();
    let of = w.id;
    use commonty_photos_core::recipe::Recipe;
    let edit = Recipe { turns: 1, ..Recipe::default() };
    let (b, p) = &mut w.devices[0];
    let up = Upload { name: "a.jpg".into(), bytes: jpeg(7), from: None, modified: T, given: Given::default() };
    let Added::Entry { id: copy, .. } = p.add(b, vec![up], T).unwrap()[0] else { panic!("not added") };
    p.edit(b, &copy, T, Some(edit.clone())).unwrap();
    fact(&mut w, 0, &copy, "copyOf", Some(hex::encode(of).into())).unwrap();
    // the other device deletes the photo for good, knowing of no copy
    w.change(1, T + 1, |l, id| l.trash(id, T + 1)).unwrap();
    { let (b, p) = &mut w.devices[1]; assert_eq!(p.purge(b, T + 2, true, true).unwrap(), 1); }
    w.sync();
    w.both(|l| {
        assert!(l.get(&of).is_none());
        let c = l.get(&copy).unwrap();
        assert_eq!((c.other["copyOf"].as_str(), c.edits.as_ref()), (Some(hex::encode(of).as_str()), Some(&edit)));
        assert!(!l.items.values().any(|i| i.content == c.content && i.id != copy));
    });
    let (b, p) = &w.devices[1];
    assert_eq!(p.original(b, &copy, false).unwrap(), jpeg(7));
}

// Two approvals at once, each keeping the photo the other lets go: what each
// went for is on both photos on both devices, so that none is lost to them
#[test]
fn approvals_made_apart_are_both_there_with_what_each_went_for() {
    let mut w = world();
    let (a, b) = (w.id, w.other);
    let approve = |w: &mut World, d: usize, go: [u8; 32], kept: [u8; 32], at: i64| {
        let (s, p) = &mut w.devices[d];
        p.change(s, &go, at, |l| {
            l.trash(&go, at)?;
            l.items.get_mut(&go).unwrap().other.insert("approved".into(), serde_json::json!({ "at": at, "for": [hex::encode(kept)] }));
            Ok(())
        }).unwrap();
    };
    approve(&mut w, 0, a, b, T + 5);
    approve(&mut w, 1, b, a, T + 3);
    w.sync();
    w.both(|l| for (id, kept, at) in [(a, b, T + 5), (b, a, T + 3)] {
        let i = l.get(&id).unwrap();
        assert_eq!((i.trashed, &i.other["approved"]), (Some(at), &serde_json::json!({ "at": at, "for": [hex::encode(kept)] })));
    });
    // both put back by both, whatever each knew: in the library
    for d in [0, 1] { for id in [a, b] { let (s, p) = &mut w.devices[d]; p.change(s, &id, T + 9, |l| l.restore(&id)).unwrap(); } }
    w.sync();
    w.both(|l| assert!([a, b].iter().all(|i| l.get(i).unwrap().trashed.is_none())));
}

#[test]
fn a_place_put_right_stands_beside_what_another_device_wrote_of_the_photo() {
    use commonty_photos_core::library::Place;
    let mut w = world();
    let id = w.id;
    let here = Some(Place { lat: 48.0, lon: 11.0 });
    w.change(0, T + 1, |l, id| { l.items.get_mut(id).unwrap().place = here.clone(); Ok(()) }).unwrap();
    w.change(1, T + 2, |l, id| { l.items.get_mut(id).unwrap().width = 99; Ok(()) }).unwrap();
    w.sync();
    w.both(|l| { let i = l.get(&id).unwrap(); assert_eq!((&i.place, i.width), (&here, 99)); });
    // none at all is said too, and both can go on writing
    w.change(1, T + 3, |l, id| { let i = l.items.get_mut(id).unwrap(); (i.place, i.width) = (None, 98); Ok(()) }).unwrap();
    w.sync();
    w.both(|l| { let i = l.get(&id).unwrap(); assert_eq!((&i.place, i.width), (&None, 98)); });
}

// Emptying Trash takes what it showed, as it was shown
#[test]
fn one_put_back_and_deleted_again_or_hidden_since_is_not_in_what_trash_showed() {
    for hides in [false, true] {
        let mut w = world();
        let id = w.id;
        w.change(0, T, |l, id| l.trash(id, T)).unwrap();
        w.sync();
        if hides { w.change(1, T + 1, |l, id| l.hide(id, true)).unwrap(); }
        else { w.change(1, T + 1, |l, id| l.restore(id)).unwrap(); w.change(1, T + 90, |l, id| l.trash(id, T + 90)).unwrap(); }
        // the records came, the screen has not shown it yet
        w.records.sync_all();
        let (b, p) = &mut w.devices[0];
        assert_eq!(p.library().get(&id).unwrap().trashed, Some(T));
        assert_eq!(p.purge(b, T + 100, true, false).unwrap(), 0, "hidden since: {hides}");
        p.refresh(b).unwrap();
        assert!(p.library().get(&id).unwrap().trashed.is_some());
        // with Hidden open, or as it is now: it goes
        assert_eq!(p.purge(b, T + 100, true, true).unwrap(), 1);
    }
}

// One photo's date and place corrected on two devices that had not seen each
// other: the same on both, the later date; the other date, what the file says
// and the original stay
#[test]
fn dates_corrected_apart_are_one_date_and_nothing_is_lost() {
    use commonty_photos_core::dates::{self, Change};
    use commonty_photos_core::library::Place;
    for later in [0, 1] {
        let mut w = world();
        let id = w.id;
        let at = |t: &str| Change::At(dates::read(t).unwrap());
        let originals = |w: &World| { let b = &w.devices[0].0; b.list("photos/o/").unwrap().into_iter().map(|(n, v)| (b.get(&n).unwrap(), n, v)).collect::<Vec<_>>() };
        let (before, file) = (originals(&w), dates::date(w.devices[0].1.library().get(&id).unwrap()));
        let when = |d: usize| if d == later { T + 9 } else { T + 5 };
        let said = ["about 1974", "June 1975"];
        for d in [1 - later, later] {
            w.change(d, when(d), |l, id| l.correct(id, &at(said[d]), when(d))).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        w.change(1, when(1), |l, id| l.correct(id, &Change::Place(Place { lat: 48.0, lon: 11.0 }), when(1))).unwrap();
        w.change(0, T + 20, |l, id| l.favourite(id, true)).unwrap();
        w.sync();
        w.both(|l| {
            let i = l.get(&id).unwrap();
            assert_eq!(dates::words(&dates::date(i)), said[later]);
            assert_eq!(i.dates().earlier.iter().filter_map(|b| b.date).map(|d| dates::words(&d)).collect::<Vec<_>>(), [said[1 - later]]);
            assert_eq!(dates::file_date(i), file);
            assert!(i.favourite && i.place == Some(Place { lat: 48.0, lon: 11.0 }), "{i:?}");
        });
        assert_eq!(w.devices[0].1.library().get(&id), w.devices[1].1.library().get(&id));
        assert_eq!(originals(&w), before, "no original is written again");
        // it stands under a heading of its own
        assert!(w.devices[0].1.summary(commonty_photos_core::library::View::Timeline, false).iter().any(|m| m.month == [197400, 197506][later]));
    }
}

// Undone on one device, it is undone on the other, which had it
#[test]
fn an_undone_date_is_undone_on_every_device() {
    use commonty_photos_core::dates::{self, Change};
    let mut w = world();
    let id = w.id;
    let was = w.devices[0].1.library().get(&id).unwrap().clone();
    w.change(0, T + 5, |l, id| l.correct(id, &Change::At(dates::read("1974").unwrap()), T + 5)).unwrap();
    w.sync();
    let made = w.devices[0].1.library().get(&id).unwrap().dates();
    // by a clock that runs behind
    w.change(0, T + 1, |l, id| l.correct_undo(id, &was.dates(), &made, T + 1).map(drop)).unwrap();
    w.sync();
    w.both(|l| assert_eq!(l.get(&id).unwrap().taken, was.taken));
}

// What an import brought is as it left it until a person changes it, on any
// device: an import that runs again on another one does not know better
#[test]
fn what_a_person_changed_of_an_import_is_changed_on_every_device() {
    use commonty_photos_core::facts::Facts;
    let mut w = world();
    let id = w.id;
    let (b, p) = &mut w.devices[0];
    p.change_own(b, &id, T, |l| { let f = Facts { import: Some("x".into()), ..l.get(&id).unwrap().facts() }; l.set_facts(&id, &f) }).unwrap();
    w.sync();
    w.both(|l| assert!(l.get(&id).unwrap().untouched()));
    let (b, p) = &mut w.devices[1];
    p.change_own(b, &id, T, |l| l.hide(&id, true)).unwrap();
    assert!(p.library().get(&id).unwrap().untouched(), "no person did it");
    w.change(0, T, |l, id| l.caption(id, Some("mine".into()))).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(3));
    let (b, p) = &mut w.devices[1];
    p.change_own(b, &id, T, |l| l.favourite(&id, true)).unwrap();
    w.sync();
    w.both(|l| { let i = l.get(&id).unwrap(); assert!(!i.untouched() && i.favourite && i.hidden && i.caption.is_some()); });
}

// Otherwise: an import hides again a photo its person edited, once the edits
// were taken off
#[test]
fn an_import_edited_and_put_back_is_one_a_person_changed() {
    use commonty_photos_core::facts::Facts;
    let mut w = world();
    let id = w.id;
    let (b, p) = &mut w.devices[0];
    p.change_own(b, &id, T, |l| { let f = Facts { import: Some("x".into()), ..l.get(&id).unwrap().facts() }; l.set_facts(&id, &f) }).unwrap();
    p.edit(b, &id, T, Some(commonty_photos_core::recipe::Recipe { turns: 1, ..Default::default() })).unwrap();
    p.edit(b, &id, T, None).unwrap();
    assert!(p.library().get(&id).unwrap().edits.is_none() && !p.library().get(&id).unwrap().untouched());
    w.sync();
    w.both(|l| assert!(!l.get(&id).unwrap().untouched()));
}
