// One library, two devices, each on its own storage client over one box: what
// each changes apart is kept, on the photo and on the album.
use commonty_photos_core::library::Library;
use commonty_photos_store::colours::{self, Change};
use commonty_photos_store::library::Upload;
use commonty_photos_store::{joined, marks, Added, Blobs, Given, Photos};
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::merged;
use commonty_storage::VersionId;
use std::sync::{atomic::Ordering::SeqCst, Arc, Mutex, MutexGuard};
use tempfile::TempDir;

const T: i64 = 1_700_000_000;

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
    fn delete_if(&self, n: &str, stamp: &str) -> Result<bool, String> { self.client().delete_version(n, merged::of_stamp(stamp).unwrap()).map_err(|e| e.to_string()) }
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
// Trash emptied as it shows, Hidden open or not
fn empty(p: &mut Photos, now: i64, heard: Option<i64>, open: bool) -> Result<usize, String> { let shown = p.trash_shown(open); p.empty(now, heard, &shown) }

struct World { _dir: TempDir, store: Arc<MemStore>, devices: Vec<(Device, Photos)>, id: [u8; 32], other: [u8; 32] }

fn jpeg(seed: u32) -> Vec<u8> {
    let px: Vec<u8> = (0..32u32 * 32 * 3).map(|i| (i.wrapping_mul(seed) >> 3) as u8).collect();
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 90).encode(&px, 32, 32, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(MemStore::new(1 << 40));
    let (first, rk) = Client::init(&dir.path().join("c0"), "d0").unwrap();
    let second = Client::create(&dir.path().join("c1"), "d1", Keys::from_recovery(&rk).unwrap()).unwrap();
    let mut devices = Vec::new();
    for (i, mut c) in [first, second].into_iter().enumerate() {
        c.attach(1, "r", "h", "b", store.clone());
        // what is read of the library's records stays on the device
        c.keep_prefixes = vec!["photos/e/".into(), "photos/a/".into(), "photos/marks/".into()];
        c.sync().unwrap();
        devices.push((Device(Mutex::new(c)), Photos::open(&dir.path().join(format!("p{i}")), [1; 32], [2; 32]).unwrap()));
    }
    let up = |name: &str, seed| Upload { name: name.into(), bytes: jpeg(seed), from: None, modified: T, given: Given::default() };
    let (b, p) = &mut devices[0];
    let ids: Vec<[u8; 32]> = p.add(b, vec![up("a.jpg", 7), up("b.jpg", 13)], T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect();
    p.album(b, "summer", |l| l.album_new("summer", "Summer", T)).unwrap();
    let mut w = World { _dir: dir, store, devices, id: ids[0], other: ids[1] };
    w.sync();
    w
}

impl World {
    // storage's syncs until both have all, then each app's look at it
    fn sync(&mut self) {
        for _ in 0..2 {
            for (b, _) in &self.devices { b.client().sync().unwrap(); }
            for (b, p) in &mut self.devices { p.refresh(b).unwrap(); }
        }
    }
    fn change(&mut self, device: usize, now: i64, f: impl FnOnce(&mut Library, &[u8; 32]) -> Result<(), String>) -> Result<(), String> {
        let id = self.id;
        let (b, p) = &mut self.devices[device];
        p.change(b, &id, now, |l| f(l, &id))
    }
    fn album(&mut self, device: usize, f: impl FnOnce(&mut Library) -> Result<(), String>) {
        let (b, p) = &mut self.devices[device];
        p.album(b, "summer", f).unwrap();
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
        // and one copy is left of it
        assert_eq!(w.devices[0].0.list("photos/e/").unwrap().len(), 2);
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
        w.album(0, |l| l.album_add("summer", &[id]));
        w.devices[0].0.client().sync().unwrap();
        // only on the box, for this device; its Photos has looked, or not yet
        let c1 = w._dir.path().join("c1");
        w.devices[1].0.client().sync().unwrap();
        if seen { let (b, p) = &mut w.devices[1]; p.refresh(b).unwrap(); }
        for kept in ["cache", "keep"] { for f in std::fs::read_dir(c1.join(kept)).into_iter().flatten().flatten() { if f.path().is_file() { std::fs::remove_file(f.path()).unwrap(); } } }
        let reads = w.store.reads.load(SeqCst);
        let other = w.other;
        w.change(1, T + 9, |l, id| l.hide(id, true)).unwrap();
        w.change(1, T + 9, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
        w.album(1, |l| l.album_add("summer", &[other]));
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
            assert_eq!(l.albums["summer"].items.iter().collect::<std::collections::BTreeSet<_>>(), [&id, &other].into());
        });
        for prefix in ["photos/e/", "photos/a/", "photos/marks/"] {
            assert!(w.devices[0].0.list(prefix).unwrap().iter().all(|(n, _)| !n.contains("conflict")), "one copy is left");
        }
    }
}

// what this device has of storage's content, gone: only the list is left
fn let_go(w: &World, device: usize) {
    for kept in ["cache", "keep"] {
        for f in std::fs::read_dir(w._dir.path().join(format!("c{device}")).join(kept)).into_iter().flatten().flatten() {
            if f.path().is_file() { std::fs::remove_file(f.path()).unwrap(); }
        }
    }
}

// A later version's fields of an entry and an album: a change made here
// leaves them, whether what it is made on is on this device or not
#[test]
fn a_change_leaves_what_a_later_version_wrote() {
    for here in [true, false] {
        let mut w = world();
        let names = [format!("photos/e/{}", hex::encode(w.id)), "photos/a/summer".into()];
        for name in &names {
            let b = &w.devices[0].0;
            let mut now: serde_json::Value = serde_json::from_slice(&b.get(name).unwrap()).unwrap();
            now["later"] = serde_json::json!({ "a": [1] });
            b.put(name, &serde_json::to_vec(&now).unwrap()).unwrap();
        }
        w.sync();
        if !here { let_go(&w, 1); }
        w.change(1, T + 9, |l, id| l.favourite(id, true)).unwrap();
        let id = w.id;
        w.album(1, |l| l.album_add("summer", &[id]));
        w.sync();
        for (b, _) in &w.devices {
            for name in &names {
                let now: serde_json::Value = serde_json::from_slice(&b.get(name).unwrap()).unwrap();
                assert_eq!(now["later"], serde_json::json!({ "a": [1] }), "{name}, here {here}");
            }
        }
        w.both(|l| assert!(l.get(&id).unwrap().favourite && l.albums["summer"].items == [id]));
    }
}

// a device whose copies cannot be joined now: a version they were made from
// is not on it, and no box answers
struct Apart<'a>(&'a Device);
impl Blobs for Apart<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn update(&self, _: &str, _: merged::Join, _: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { Err("no box answers".into()) }
    fn update_here(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { self.0.update_here(n, join, change) }
    fn change(&self, n: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(Option<String>, Vec<u8>), String> { self.0.change(n, join, seen, before, mine) }
    fn put_stamped(&self, n: &str, b: &[u8]) -> Result<Option<String>, String> { self.0.put_stamped(n, b) }
}

// Two copies that cannot be joined yet, the one shown not the one that has
// the name: a change made then is made on the one shown, and the other's stays
#[test]
fn a_change_made_on_a_copy_not_joined_yet_loses_nothing_of_the_other() {
    let mut w = world();
    let id = w.id;
    // the first device's is saved later by its clock, and so has the name
    w.devices[0].0.client().clock = Some(4_000_000_000);
    w.change(0, T + 5, |l, id| l.favourite(id, true)).unwrap();
    w.change(1, T + 9, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
    for d in [0, 1, 0, 1] { w.devices[d].0.client().sync().unwrap(); }
    let_go(&w, 1);
    let (b, p) = &mut w.devices[1];
    let copies = b.list("photos/e/").unwrap().into_iter().filter(|(n, _)| n.contains(&hex::encode(id))).collect::<Vec<_>>();
    assert_eq!(copies.len(), 2);
    for (n, _) in &copies { b.get(n).unwrap(); }
    p.refresh(&Apart(b)).unwrap();
    let shown = p.library().get(&id).unwrap();
    assert!(shown.caption.is_some() && !shown.favourite, "nothing tested: the one with the name is shown");
    p.change(&Apart(b), &id, T + 20, |l| l.hide(&id, true)).unwrap();
    w.sync();
    w.sync();
    w.both(|l| { let i = l.get(&id).unwrap(); assert!(i.favourite && i.hidden && i.caption.is_some(), "{i:?}"); });
}

// The app stopped after a change that was noted alone: the next one is still
// made on that, not on what the record as a whole had before it
#[test]
fn a_change_after_a_restart_is_made_on_the_one_before_it() {
    let mut w = world();
    let id = w.id;
    w.devices[0].1.note().keep().unwrap();
    w.change(0, T + 5, |l, id| l.favourite(id, true)).unwrap();
    w.devices[0].1 = Photos::open(&w._dir.path().join("p0"), [1; 32], [2; 32]).unwrap();
    for d in [0, 1] { w.devices[d].0.client().sync().unwrap(); }
    { let (b, p) = &mut w.devices[1]; p.refresh(b).unwrap(); }
    w.change(1, T + 6, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
    for d in [1, 0] { w.devices[d].0.client().sync().unwrap(); }
    // the other's is only on the box
    let_go(&w, 0);
    w.change(0, T + 9, |l, id| l.favourite(id, false)).unwrap();
    w.sync();
    w.sync();
    w.both(|l| { let i = l.get(&id).unwrap(); assert!(!i.favourite && i.caption.is_some(), "{i:?}"); });
}

#[test]
fn a_change_made_before_the_app_looked_again_keeps_what_storage_already_has() {
    // on this device by then, or only on the box: a change waits for no box
    for here in [true, false] {
        let mut w = world();
        w.change(0, T + 5, |l, id| l.favourite(id, true)).unwrap();
        // storage on the second device has it, its Photos has not looked yet
        for d in [0, 1] { w.devices[d].0.client().sync().unwrap(); }
        if here { bring(&w.devices[1], &w.id); }
        w.change(1, T + 9, |l, id| l.caption(id, Some("Lake".into()))).unwrap();
        assert_eq!(w.devices[1].1.library().get(&w.id).unwrap().favourite, here, "the change shows what it joined");
        w.sync();
        w.both(|l| assert!(l.get(&w.id).unwrap().favourite && l.get(&w.id).unwrap().caption.is_some()));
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
    w.album(0, |l| l.album_add("summer", &[a]));
    w.sync();
    w.album(0, |l| l.album_remove("summer", &[a]));
    w.album(1, |l| l.album_add("summer", &[b]));
    w.sync();
    w.both(|l| {
        assert_eq!(l.albums.len(), 1, "no album beside it");
        assert_eq!(l.albums["summer"].items, vec![b]);
    });
}

#[test]
fn an_entry_that_does_not_read_is_never_written_over() {
    let mut w = world();
    let name = format!("photos/e/{}", w.id.iter().map(|b| format!("{b:02x}")).collect::<String>());
    // a later version's form, which this one cannot read
    w.devices[0].0.put(&name, b"{\"v\":9}").unwrap();
    assert!(w.change(0, T + 9, |l, id| l.favourite(id, true)).is_err());
    assert_eq!(w.devices[0].0.get(&name).unwrap(), b"{\"v\":9}");
    assert!(!w.devices[0].1.library().get(&w.id).unwrap().favourite, "a change not written does not show");
}

#[test]
fn a_join_keeps_fields_it_does_not_know_and_is_the_same_either_way_round() {
    let entry = |more: &str, changed: i64| format!("{{\"id\":\"{0}\",\"fp\":\"{0}\",\"content\":\"c\",\"taken\":1,\"bytes\":1,\"width\":1,\"height\":1,\"media\":0,\"name\":\"a\",\"kind\":\"jpeg\",\"changed\":{changed}{more}}}", "07".repeat(32));
    let (base, a, b) = (entry("", 1), entry(",\"later\":[1]", 2), entry(",\"favourite\":true", 3));
    let one = joined::entry(Some(base.as_bytes()), a.as_bytes(), b.as_bytes()).unwrap();
    assert_eq!(one, joined::entry(Some(base.as_bytes()), b.as_bytes(), a.as_bytes()).unwrap());
    let v: serde_json::Value = serde_json::from_slice(&one).unwrap();
    assert!(v["later"][0] == 1 && v["favourite"] == true, "{v}");
    assert!(joined::entry(None, a.as_bytes(), b"[]").is_none());
}

// "Revert to original" saved on one device: the photo has no edits on the
// other either, even where that one changed something else meanwhile
#[test]
fn a_saved_revert_gives_the_original_back_on_every_device() {
    let mut w = world();
    let edits = |w: &World, d: usize| w.devices[d].1.get(&w.id, false).unwrap().edits.clone();
    let turned = commonty_photos_core::recipe::Recipe { turns: 1, straighten: 3.5, ..Default::default() };
    w.change(0, T, |l, id| l.edit(id, Some(turned.clone()))).unwrap();
    w.sync();
    assert_eq!((edits(&w, 0), edits(&w, 1)), (Some(turned.clone()), Some(turned)));
    w.change(1, T + 1, |l, id| l.edit(id, None)).unwrap();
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

// how solid marks are, and the edit before another version's, on every
// device; the marks of the edit that lost are as they were too, and the
// record goes with its photo
#[test]
fn marks_are_as_solid_on_every_device() {
    use commonty_photos_core::recipe::Recipe;
    let mut w = world();
    let id = w.id;
    let recipe = |x: f32, o: f32| -> Recipe { serde_json::from_value(serde_json::json!({ "markup": [{ "kind": "arrow", "from": { "x": x, "y": 0.1 }, "to": { "x": 0.9, "y": 0.9 }, "color": "#ff0000", "width": 0.01, "opacity": o }] })).unwrap() };
    let edit = |w: &mut World, d: usize, now, r: Option<Recipe>| { let (b, p) = &mut w.devices[d]; p.edit(b, &id, now, r) };
    let on = |w: &World, d: usize| marks::read(&w.devices[d].0, w.devices[d].1.library().get(&id).unwrap()).unwrap();
    edit(&mut w, 0, T + 1, Some(recipe(0.1, 0.3))).unwrap();
    w.sync();
    for d in 0..2 { assert_eq!((on(&w, d).edits, on(&w, d).made), (Some(recipe(0.1, 0.3)), None), "device {d}"); }
    // both edit apart: the later is shown, with its own opacity, on both
    edit(&mut w, 0, T + 9, Some(recipe(0.2, 0.4))).unwrap();
    edit(&mut w, 1, T + 5, Some(recipe(0.3, 0.6))).unwrap();
    w.sync();
    for d in 0..2 { assert_eq!((on(&w, d).edits, on(&w, d).made), (Some(recipe(0.2, 0.4)), None), "device {d}"); }
    for d in 0..2 { assert_eq!(on(&w, d).apart, [recipe(0.3, 0.6)], "device {d}: the other is kept"); }
    // refused: nothing of it is kept
    assert!(edit(&mut w, 0, T + 10, Some(recipe(0.2, 1.5))).is_err());
    assert_eq!(on(&w, 0).edits, Some(recipe(0.2, 0.4)));
    // one that does not read is said, never shown as solid
    let name = format!("photos/marks/{}", hex::encode(id));
    let was = w.devices[0].0.get(&name).unwrap();
    w.devices[0].0.put(&name, b"[]").unwrap();
    assert!(marks::read(&w.devices[0].0, w.devices[0].1.library().get(&id).unwrap()).is_err());
    assert!(edit(&mut w, 0, T + 11, Some(recipe(0.5, 0.5))).is_err());
    w.devices[0].0.put(&name, &was).unwrap();
    // gone for good with the photo
    w.change(0, T + 12, |l, id| l.trash(id, T + 12)).unwrap();
    let (b, p) = &mut w.devices[0];
    assert_eq!(p.purge(b, T + 13, true, true).unwrap(), 1);
    assert!(b.list("photos/marks/").unwrap().is_empty());
}

// a version that knows no filter writes the entry again without it: the filter
// is still there, on every device; an edit saved there is another edit
#[test]
fn a_filter_stays_through_an_older_version() {
    use commonty_photos_core::recipe::{Filter, Recipe};
    let mut w = world();
    let id = w.id;
    let on = |w: &World, d: usize| marks::read(&w.devices[d].0, w.devices[d].1.library().get(&id).unwrap()).unwrap();
    // as that version writes it: its own fields alone
    let rewrites = |w: &mut World, now: i64, turns: Option<u8>| {
        let (b, p) = &mut w.devices[0];
        let name = format!("photos/e/{}", hex::encode(id));
        let mut v: serde_json::Value = serde_json::from_slice(&b.get(&name).unwrap()).unwrap();
        v["edits"].as_object_mut().unwrap().remove("filter");
        if let Some(t) = turns { v["edits"]["turns"] = t.into(); }
        v["changed"] = now.into();
        b.put(&name, &serde_json::to_vec(&v).unwrap()).unwrap();
        p.refresh(b).unwrap();
    };
    // with more in the edit, and the filter alone
    for (n, turns) in [(0, 1u8), (1, 0)] {
        let at = T + 100 * n;
        let r = Recipe { turns, filter: Some(Filter { name: "Mono".into(), strength: 0.5 }), ..Default::default() };
        { let (b, p) = &mut w.devices[0]; p.edit(b, &id, at + 1, Some(r.clone())).unwrap(); }
        rewrites(&mut w, at + 20, None);
        w.sync();
        for d in 0..2 {
            assert_eq!(w.devices[d].1.library().get(&id).unwrap().edits.as_ref().unwrap().filter, None);
            assert_eq!((on(&w, d).edits, on(&w, d).made), (Some(r.clone()), None), "device {d}, {turns} turns");
        }
        // edited there: that is shown, and this is one step back
        rewrites(&mut w, at + 30, Some(3));
        w.sync();
        for d in 0..2 { assert_eq!((on(&w, d).edits.unwrap().turns, on(&w, d).made), (3, Some(r.clone())), "device {d}"); }
    }
}

// what the app reads behind every sync of the records it keeps on the device
fn keep((b, _): &(Device, Photos)) {
    let c = b.client();
    for name in c.kept_missing().iter().filter(|n| n.starts_with("photos/marks/")) { c.get(name).unwrap(); }
}

// what storage has of a photo's entry and edits, on this device; its Photos
// has not looked
fn bring((b, p): &(Device, Photos), id: &[u8; 32]) {
    b.update(&format!("photos/e/{}", hex::encode(id)), joined::entry, &mut |_| Ok(None)).unwrap();
    marks::read(b, p.library().get(id).unwrap()).unwrap();
}

// the record of another device's edit is here and its entry is not, as the
// app keeps them: the edit made here is not lost behind the other's, however
// far behind this device's clock is
#[test]
fn an_edit_made_with_only_the_record_of_another_here_is_kept() {
    use commonty_photos_core::recipe::Recipe;
    let turned = |turns| Recipe { turns, ..Default::default() };
    for clock in [1, 50] {
        let mut w = world();
        let id = w.id;
        { let (b, p) = &mut w.devices[0]; p.edit(b, &id, T + 20, Some(turned(1))).unwrap(); }
        for d in [0, 1] { w.devices[d].0.client().sync().unwrap(); }
        keep(&w.devices[1]);
        { let (b, p) = &mut w.devices[1]; p.edit(b, &id, T + clock, Some(turned(2))).unwrap(); }
        w.sync();
        for (b, p) in &w.devices {
            let e = marks::read(b, p.library().get(&id).unwrap()).unwrap();
            assert_eq!(e.edits, Some(turned(2)), "the later one, made by who had the other: {clock}, {e:?}");
        }
    }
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
        for d in [1, 0] { w.devices[d].0.client().sync().unwrap(); }
        let reads = w.store.reads.load(SeqCst);
        let (b, p) = &mut w.devices[0];
        assert_eq!(p.edit_over(b, &id, T + 5, turned(2), None, &[], &[]).unwrap(), None);
        assert_eq!(p.library().get(&id).unwrap().edits, turned(2), "shown at once");
        assert_eq!(w.store.reads.load(SeqCst), reads, "the box was asked");
        w.sync();
        let has: Vec<_> = w.devices.iter().map(|(b, p)| marks::read(b, p.library().get(&id).unwrap()).unwrap()).collect();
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
    for d in [1, 0] { w.devices[d].0.client().sync().unwrap(); }
    bring(&w.devices[0], &id);
    let (b, p) = &mut w.devices[0];
    assert_eq!(p.edit_over(b, &id, T + 5, turned(2), None, &[], &[]).unwrap().unwrap().there, turned(1));
    assert_eq!(marks::read(b, p.library().get(&id).unwrap()).unwrap().edits, turned(1), "nothing saved");
    // the same edit made twice is no question
    assert_eq!(p.edit_over(b, &id, T + 5, turned(1), None, &[], &[]).unwrap(), None);
    assert_eq!(p.edit_over(b, &id, T + 6, turned(2), turned(1), &[], turned(1).as_slice()).unwrap(), None);
    w.sync();
    for (b, p) in &w.devices {
        let e = marks::read(b, p.library().get(&id).unwrap()).unwrap();
        assert_eq!((e.edits, e.made, e.apart), (turned(2), None, turned(1).into_iter().collect()));
    }
}

// storage that refuses to write a photo's entry
struct NoEntries<'a>(&'a Device, bool);
impl Blobs for NoEntries<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { if self.1 && n.starts_with("photos/e/") { Err("away".into()) } else { self.0.get(n) } }
    // with the second, nor to read it
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { if n.starts_with("photos/e/") { Err("refused".into()) } else { self.0.put(n, b) } }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// the entry's writing fails, twice and thrice: the edit still stored keeps
// its opacities, the same marks saved more or less solid included
#[test]
fn an_edit_not_written_leaves_the_stored_ones_marks() {
    for away in [true, false] { not_written(away); }
}
fn not_written(away: bool) {
    use commonty_photos_core::recipe::Recipe;
    let mut w = world();
    let id = w.id;
    let recipe = |marks: &[(f32, f32)]| -> Recipe { serde_json::from_value(serde_json::json!({ "markup": marks.iter().map(|(x, o)| serde_json::json!({ "kind": "arrow", "from": { "x": x, "y": 0.1 }, "to": { "x": 0.9, "y": 0.9 }, "color": "#ff0000", "width": 0.01, "opacity": o })).collect::<Vec<_>>() })).unwrap() };
    let was = recipe(&[(0.1, 0.3), (0.2, 0.4)]);
    let (b, p) = &mut w.devices[0];
    p.edit(b, &id, T + 1, Some(was.clone())).unwrap();
    for (n, r) in [recipe(&[(0.1, 0.9)]), recipe(&[(0.5, 0.5)]), recipe(&[(0.1, 0.8), (0.2, 0.7)])].into_iter().enumerate() {
        assert!(p.edit(&NoEntries(b, away), &id, T + 2 + n as i64, Some(r)).is_err());
        p.refresh(b).unwrap();
        let e = marks::read(b, p.library().get(&id).unwrap()).unwrap();
        assert_eq!((e.edits, e.made), (Some(was.clone()), None), "after {} failed", n + 1);
    }
    // a favourite after that is no edit
    if !away { p.change(b, &id, T + 20, |l| l.favourite(&id, true)).unwrap();
    assert_eq!(marks::read(b, p.library().get(&id).unwrap()).unwrap().edits, Some(was)); }
    // and one that is written is what is there
    let now = recipe(&[(0.1, 0.6)]);
    p.edit(b, &id, T + 30, Some(now.clone())).unwrap();
    assert_eq!(marks::read(b, p.library().get(&id).unwrap()).unwrap().edits, Some(now));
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
            for d in [1, 0, 1] { w.devices[d].0.client().sync().unwrap(); }
            for d in [0, 1] { keep(&w.devices[d]); }
            bring(&w.devices[0], &id);
            // no look at Photos in between: Save meets what is stored
            let (b, p) = &mut w.devices[0];
            let asked = p.edit_over(b, &id, T + 100, Some(last.clone()), over.clone(), &seen, &[]).unwrap();
            let asked = asked.unwrap_or_else(|| panic!("not asked: {mine_first} {clock} {n}: {:?}", marks::read(b, p.library().get(&id).unwrap())));
            assert_eq!(asked.unseen, [turned(n as u8)], "{mine_first} {clock} {n}");
            // Keep theirs, or closed: seen by now
            seen.extend(asked.unseen);
            over = asked.there;
        }
        let (b, p) = &mut w.devices[0];
        assert_eq!(p.edit_over(b, &id, T + 100, Some(last.clone()), over, &seen, &[turned(2)]).unwrap(), None);
        w.sync();
        for (b, p) in &w.devices {
            let e = marks::read(b, p.library().get(&id).unwrap()).unwrap();
            assert_eq!((e.edits, e.made, e.apart), (Some(last.clone()), None, vec![turned(2)]), "{mine_first} {clock}");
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
    assert_eq!((&asked.there, &asked.unseen), (&Some(turned(2)), &vec![turned(2), turned(1)]));
    // the one that is stored was shown, the one beside it was not
    let again = p.edit_over(b, &id, T + 5, Some(mine.clone()), asked.there.clone(), &[], &[]).unwrap().expect("asked");
    assert_eq!(again.unseen, [turned(1)]);
    assert_eq!(p.edit_over(b, &id, T + 5, Some(mine.clone()), asked.there, &asked.unseen, &asked.unseen).unwrap(), None);
    let e = marks::read(b, p.library().get(&id).unwrap()).unwrap();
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
        let has = |d: usize| { let (b, p) = &w.devices[d]; marks::read(b, p.library().get(&id).unwrap()).unwrap() };
        let (one, two) = (has(0), has(1));
        assert_eq!(one, two, "the same on both");
        let all = one.unseen(&[]);
        assert!(all.len() == 2 && all.contains(&turned(1)) && all.contains(&turned(2)), "{one:?}");
    }
}

// Save, Cancel's draft and "Revert to original": what is stored of the photo
// is its entry and the small record beside it; the original is never written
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
    assert_eq!(changed(b), ["photos/e", "photos/marks"], "Save");
    assert_eq!((p.original(b, &id, false).unwrap(), marks::read(b, p.library().get(&id).unwrap()).unwrap().edits), (original.clone(), Some(edit)));
    // Reset, then Save
    p.edit(b, &id, T + 9, None).unwrap();
    assert_eq!(changed(b), ["photos/e", "photos/marks"], "Revert");
    assert_eq!((p.original(b, &id, false).unwrap(), marks::read(b, p.library().get(&id).unwrap()).unwrap().edits), (original, None));
    let entry = |x: &[u8]| { let mut v: serde_json::Value = serde_json::from_slice(x).unwrap(); v.as_object_mut().unwrap().remove("changed"); v };
    let name = format!("photos/e/{}", hex::encode(id));
    assert_eq!(entry(&all(b)[&name].1), entry(&before[&name].1), "the entry is what it was, but for its time");
}

// a rectangle, a line and a blur, cropped away and saved: the entry every
// version reads has none of them, the edit read back has all three as drawn
#[test]
fn marks_cropped_away_are_whole_in_the_record_and_not_in_the_entry() {
    use commonty_photos_core::recipe::{Mark, Point, Recipe, Rect};
    let mut w = world();
    let id = w.id;
    let p = |x, y| Point { x, y };
    // in fractions of the crop, as the editor sends them
    let away = Recipe { crop: Some(Rect { x: 0.0, y: 0.0, w: 0.5, h: 0.5 }), markup: vec![
        Mark::Rect { rect: Rect { x: 1.4, y: 1.2, w: 0.4, h: 0.6 }, color: "#ff0000".into(), width: 0.02, opacity: Some(0.5) },
        Mark::Pen { points: vec![p(1.5, 0.2), p(1.8, 1.8)], color: "#ff0000".into(), width: 0.04, highlighter: false, opacity: None },
        Mark::Blur { rect: Rect { x: 1.2, y: 0.4, w: 0.6, h: 0.4 }, size: 0.04 },
        // and one across the edge, seen through
        Mark::Rect { rect: Rect { x: 0.5, y: 0.25, w: 1.0, h: 0.5 }, color: "#00ff00".into(), width: 0.02, opacity: Some(0.25) }], ..Default::default() };
    let (b, l) = &mut w.devices[0];
    l.edit(b, &id, T + 5, Some(away.clone())).unwrap();
    w.sync();
    for (b, l) in &w.devices {
        let i = l.library().get(&id).unwrap();
        let entry = &i.edits.as_ref().unwrap().markup;
        assert!(entry.len() == 2 && entry.iter().all(|m| matches!(m, Mark::Pen { color, .. } if color == "#00ff00")), "{entry:?}");
        assert_eq!(marks::read(b, i).unwrap().edits, Some(away.clone()));
    }
    // an older version that keeps the entry's marks and adds a caption, and one
    // that brightens it: what the edge cut in two is still seen through
    let (b, l) = &mut w.devices[1];
    let mut older = l.library().get(&id).unwrap().edits.clone().unwrap();
    older.brightness = 0.1;
    l.change(b, &id, T + 9, |x| x.edit(&id, Some(older))).unwrap();
    let e = marks::read(b, l.library().get(&id).unwrap()).unwrap();
    assert!(e.edits.unwrap().markup.iter().all(|m| m.opacity() == Some(0.25)));
    assert_eq!(e.made, Some(away), "and the whole edit is one Undo away");
}

// a device's storage; with `1`, no entry reads
struct Away<'a>(&'a Device, bool);
impl Blobs for Away<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { if self.1 && n.starts_with("photos/e/") { Err("no box answers".into()) } else { self.0.get(n) } }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// Trash is empty on the page at once and after a restart; what was in it is
// deleted once this device has heard the others since, and only what is still
// as it was: one put back elsewhere stays and shows again, one trashed after
// the order stays in Trash
#[test]
fn trash_is_emptied_behind_the_person_and_only_of_what_was_meant() {
    use commonty_photos_core::library::View;
    use commonty_photos_store::Shared;
    let mut w = world();
    let (put_back, goes) = (w.id, w.other);
    let up = Upload { name: "c.jpg".into(), bytes: jpeg(29), from: None, modified: T, given: Given::default() };
    let later = { let (b, p) = &mut w.devices[0]; match p.add(b, vec![up], T).unwrap()[..] { [Added::Entry { id, .. }] => id, _ => panic!() } };
    for id in [put_back, goes] { let (b, p) = &mut w.devices[0]; p.change(b, &id, T + 1, |l| l.trash(&id, T + 1)).unwrap(); }
    w.sync();
    let dir = w._dir.path().join("p0");
    let trash = |p: &Photos| p.listed(View::Trash, false).into_iter().map(|(_, id)| id).collect::<Vec<_>>();
    {
        let (b, p) = &mut w.devices[0];
        assert_eq!(empty(&mut *p, T + 10, Some(T + 9), false).unwrap(), 2);
        assert!(trash(p).is_empty() && p.summary(View::Trash, false).is_empty());
        for id in [put_back, goes] { assert!(b.get(&format!("photos/e/{}", hex::encode(id))).is_ok(), "nothing is deleted yet"); }
        assert_eq!(empty(&mut *p, T + 10, Some(T + 9), false).unwrap(), 0, "ordered once");
    }
    // the app stopped right then
    let shared = Shared::new(Photos::open(&dir, [1; 32], [2; 32]).unwrap());
    assert!(trash(&shared.read()).is_empty(), "after a restart");
    let b = &w.devices[0].0;
    shared.write().change(b, &later, T + 11, |l| l.trash(&later, T + 11)).unwrap();
    // not known when it heard the others; not since the order; too long ago;
    // no entry reads; then the clock set back, and put right with none heard
    for (now, heard, away) in [(T + 20, None, false), (T + 20, Some(T + 10), false), (T + 20, Some(T + 5), false), (T + 20 + 2 * 86_400, Some(T + 11), false),
        (T + 20, Some(T + 20), true), (T + 5, Some(T + 9), false), (T + 20, Some(T + 9), false)] {
        assert_eq!(shared.emptied(&Away(b, away), heard, now).unwrap(), 0, "{} {heard:?} {away}", now - T);
        assert_eq!(trash(&shared.read()), [later]);
    }
    // meanwhile the other device puts one back, and its sync brings that here
    { let (o, p) = &mut w.devices[1]; p.change(o, &put_back, T + 12, |l| l.restore(&put_back)).unwrap(); }
    for d in [1, 0, 1, 0] { w.devices[d].0.client().sync().unwrap(); }
    let b = &w.devices[0].0;
    assert_eq!(shared.emptied(b, Some(T + 21), T + 21).unwrap(), 1);
    let p = shared.read();
    assert!(p.get(&goes, true).is_none() && b.get(&format!("photos/e/{}", hex::encode(goes))).is_err());
    assert!(p.get(&put_back, false).unwrap().trashed.is_none(), "put back elsewhere");
    assert_eq!(trash(&p), [later]);
    // trashed again, it is not what was meant then
    shared.write().change(b, &put_back, T + 30, |l| l.trash(&put_back, T + 30)).unwrap();
    assert_eq!(shared.emptied(b, Some(T + 40), T + 40).unwrap(), 0);
    assert_eq!(trash(&shared.read()).len(), 2);
}

// Nothing of the order can be read or told by a file of its own on the disk,
// and a hidden photo is in it only with Hidden open
#[test]
fn an_order_to_empty_trash_lies_sealed_with_the_library() {
    let mut w = world();
    let id = w.id;
    { let (b, p) = &mut w.devices[0]; p.change(b, &id, T + 1, |l| { l.hide(&id, true)?; l.trash(&id, T + 1) }).unwrap(); }
    let dir = w._dir.path().join("p0");
    let names = || { let mut n: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect(); n.sort(); n };
    let p = &mut w.devices[0].1;
    // the record as a whole is there before
    p.note().keep().unwrap();
    let before = names();
    assert_eq!(empty(&mut *p, T + 2, None, false).unwrap(), 0, "Hidden is closed");
    assert_eq!(empty(&mut *p, T + 2, None, true).unwrap(), 1);
    assert_eq!(names(), before);
    let hex = hex::encode(id);
    for f in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|f| f.is_file()) {
        let bytes = std::fs::read(&f).unwrap();
        assert!(!bytes.windows(hex.len()).any(|x| x == hex.as_bytes()) && !bytes.windows(32).any(|x| x == id), "{}", f.display());
    }
}

// a device's storage that notes what it deletes
struct Notes<'a>(&'a Device, Mutex<Vec<String>>);
impl Blobs for Notes<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.1.lock().unwrap().push(n.into()); self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn update(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { self.0.update(n, join, change) }
    fn update_here(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { self.0.update_here(n, join, change) }
    fn change(&self, n: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(Option<String>, Vec<u8>), String> { self.0.change(n, join, seen, before, mine) }
    fn put_stamped(&self, n: &str, b: &[u8]) -> Result<Option<String>, String> { self.0.put_stamped(n, b) }
}

// Trash emptied on two devices at once: a photo goes once, by the device that
// is first, or by both when neither has heard of the other's. One put back on
// either stays, with its original, also when the other deletes before it has
// heard of that
#[test]
fn trash_emptied_on_two_devices_keeps_what_either_put_back() {
    use commonty_photos_store::Shared;
    const WEEK: i64 = 7 * 86_400;
    for heard in [true, false] {
        let mut w = world();
        let up = |name: &str, seed| Upload { name: name.into(), bytes: jpeg(seed), from: None, modified: T, given: Given::default() };
        let more: Vec<[u8; 32]> = { let (b, p) = &mut w.devices[0]; p.add(b, vec![up("c.jpg", 29), up("d.jpg", 31)], T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect() };
        let (goes, back) = ([w.id, w.other], [more[0], more[1]]);
        for id in goes.iter().chain(&back) { let (b, p) = &mut w.devices[0]; p.change(b, id, T + 1, |l| l.trash(id, T + 1)).unwrap(); }
        w.sync();
        let libs = [0, 1].map(|d| Shared::new(Photos::open(&w._dir.path().join(format!("p{d}")), [1; 32], [2; 32]).unwrap()));
        let on = [0, 1].map(|d| Notes(&w.devices[d].0, Mutex::default()));
        let sync = |d: usize| w.devices[d].0.client().sync().unwrap();
        for d in [0, 1] { assert_eq!(empty(&mut libs[d].write(), T + 10, Some(T + 9), false).unwrap(), 4); }
        for d in [0, 1] { libs[d].write().change(&on[d], &back[d], T + 12, |l| l.restore(&back[d])).unwrap(); }
        if heard { for d in [0, 1, 0, 1] { sync(d); } }
        // else the first one has not heard of what the second put back
        libs[0].emptied(&on[0], Some(T + 20), T + 20).unwrap();
        if heard { libs[1].emptied(&on[1], Some(T + 20), T + 20).unwrap(); }
        for d in [0, 1, 0, 1] { sync(d); }
        for d in [1, 0, 1] { libs[d].emptied(&on[d], Some(T + 30), T + 30).unwrap(); sync(d); }
        let name = |id: &[u8; 32]| format!("photos/e/{}", hex::encode(id));
        let deleted: Vec<String> = on.iter().flat_map(|o| o.1.lock().unwrap().clone()).collect();
        for id in &goes { assert_eq!(deleted.iter().filter(|n| **n == name(id)).count(), 1 + usize::from(heard), "heard {heard}: {deleted:?}"); }
        for d in [0, 1, 0, 1] { sync(d); }
        for now in [T + WEEK, T + 3 * WEEK, T + 5 * WEEK] { for d in [0, 1] { libs[d].weekly(&on[d], now).unwrap(); sync(d); } }
        // what both marked to be freed is freed once, and no mark stays
        for d in [0, 1] { assert_eq!((on[d].list("photos/o/").unwrap().len(), on[d].list("photos/gone/").unwrap().len()), (2, 0), "heard {heard}, device {d}"); }
        for d in [0, 1] {
            libs[d].refresh(&on[d]).unwrap();
            let p = libs[d].read();
            assert_eq!(p.library().items.len(), 2, "heard {heard}, device {d}");
            for id in &back {
                assert!(p.get(id, false).unwrap().trashed.is_none(), "heard {heard}, device {d}");
                assert!(!p.original(&on[d], id, false).unwrap().is_empty(), "heard {heard}, device {d}: its original");
                eprintln!("heard {heard}, device {d}, back {}: tile {:?}, screen {:?}", hex::encode(&id[..2]), p.image(&on[d], commonty_photos_core::pack::Size::Grid, id, false).map(|x| x.len()), p.image(&on[d], commonty_photos_core::pack::Size::Screen, id, false).map(|x| x.len()));
            }
        }
    }
}

// The first freeing pass in weeks, over marks that waited: what is freed is
// what no entry on any device refers to and whose time is up, each once. A
// photo put back elsewhere, one in an album, and one marked lately keep their
// originals; a mark with no original keeps no other from being freed
#[test]
fn the_first_freeing_pass_in_weeks_frees_only_what_is_deleted_everywhere() {
    use commonty_photos_store::Shared;
    const DAY: i64 = 86_400;
    let mut w = world();
    let seeds = [29, 31, 37, 41, 43, 47];
    let up = |seed: u32| Upload { name: format!("{seed}.jpg"), bytes: jpeg(seed), from: None, modified: T, given: Given::default() };
    let ids: Vec<[u8; 32]> = { let (b, p) = &mut w.devices[0]; p.add(b, seeds.map(up).into(), T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect() };
    let [twice, old, older, back, shown, lately] = ids[..] else { panic!() };
    w.album(0, |l| l.album_add("summer", &[shown]));
    w.sync();
    let of: Vec<String> = ids.iter().map(|i| w.devices[0].1.library().get(i).unwrap().content.clone()).collect();
    let kept: Vec<String> = [w.id, w.other].iter().map(|i| w.devices[0].1.library().get(i).unwrap().content.clone()).collect();
    let libs = [0, 1].map(|d| Shared::new(Photos::open(&w._dir.path().join(format!("p{d}")), [1; 32], [2; 32]).unwrap()));
    let on = [0, 1].map(|d| Notes(&w.devices[d].0, Mutex::default()));
    let sync = || for d in [0, 1, 0, 1] { w.devices[d].0.client().sync().unwrap(); };
    let trash = |d: usize, id: &[u8; 32], at: i64| libs[d].write().change(&on[d], id, at, |l| l.trash(id, at)).unwrap();
    let emptied = |d: usize, at: i64| { empty(&mut libs[d].write(), at, None, false).unwrap(); libs[d].emptied(&on[d], Some(at + 1), at + 1).unwrap() };
    for id in [&older, &old] { trash(0, id, T + 1); }
    assert_eq!(emptied(0, T + 2), 2);
    sync();
    // one deleted on both, neither having heard of the other's
    trash(0, &twice, T + DAY);
    sync();
    for l in [0, 1] { libs[l].refresh(&on[l]).unwrap(); assert_eq!(emptied(l, T + DAY + 2), 1); }
    sync();
    let marks = |d: usize, c: &str| on[d].list(&format!("photos/gone/{c}")).unwrap().len();
    assert_eq!(marks(0, &of[0]), 2, "nothing tested");
    // one deleted here while the other device puts it back
    trash(0, &back, T + 2 * DAY);
    sync();
    libs[1].refresh(&on[1]).unwrap();
    assert_eq!(emptied(0, T + 2 * DAY + 2), 1);
    libs[1].write().change(&on[1], &back, T + 2 * DAY + 3, |l| l.restore(&back)).unwrap();
    sync();
    // marks of one that is in an album, and of an original that is not there
    let none = "0".repeat(64);
    for c in [&of[4], &none] { on[0].put(&format!("photos/gone/{c}"), T.to_string().as_bytes()).unwrap(); }
    let now = T + 70 * DAY;
    trash(0, &lately, now - DAY);
    assert_eq!(emptied(0, now - DAY + 2), 1);
    sync();
    for o in &on { o.1.lock().unwrap().clear(); }
    let freed = |d: usize| { let mut n: Vec<String> = on[d].1.lock().unwrap().iter().filter_map(|n| n.strip_prefix("photos/o/")).map(str::to_string).collect(); n.sort(); n };
    let mut due = of[..3].to_vec();
    due.sort();
    assert_eq!(libs[0].weekly(&on[0], now).unwrap().unwrap().originals, 3);
    assert_eq!(freed(0), due);
    // the other's pass, and the next ones: nothing of it twice
    sync();
    libs[1].weekly(&on[1], now).unwrap().unwrap();
    assert_eq!(freed(1), Vec::<String>::new());
    sync();
    for d in [0, 1] {
        for c in kept.iter().chain([&of[3], &of[4], &of[5]]) { assert!(on[d].get(&format!("photos/o/{c}")).is_ok(), "device {d}: {c}"); }
        for (c, n) in [(&of[0], 0), (&of[1], 0), (&of[2], 0), (&of[3], 0), (&of[4], 0), (&of[5], 1), (&none, 1)] { assert_eq!(marks(d, c), n, "device {d}: {c}"); }
        libs[d].refresh(&on[d]).unwrap();
        assert!(libs[d].read().get(&back, false).unwrap().trashed.is_none());
    }
}

// A pass that stopped with an original gone and its mark there: the next one
// frees the others as ever
#[test]
fn a_mark_left_without_its_original_keeps_no_other_from_being_freed() {
    use commonty_photos_store::Shared;
    let mut w = world();
    for id in [w.id, w.other] { let (b, p) = &mut w.devices[0]; p.change(b, &id, T + 1, |l| l.trash(&id, T + 1)).unwrap(); }
    let lib = Shared::new(Photos::open(&w._dir.path().join("p0"), [1; 32], [2; 32]).unwrap());
    let b = &w.devices[0].0;
    empty(&mut lib.write(), T + 2, None, false).unwrap();
    assert_eq!(lib.emptied(b, Some(T + 3), T + 3).unwrap(), 2);
    let marked = b.list("photos/gone/").unwrap();
    assert_eq!(marked.len(), 2);
    b.delete(&marked[0].0.replace("photos/gone/", "photos/o/")).unwrap();
    for week in [1, 3, 5] { lib.weekly(b, T + week * 7 * 86_400).unwrap(); }
    assert!(b.list("photos/o/").unwrap().is_empty());
    assert_eq!(b.list("photos/gone/").unwrap(), marked[..1]);
}

// Trash's time set on two devices before either heard of the other: the
// longer one holds and shows, whichever wrote last, and it can be made
// shorter after
#[test]
fn trash_keeps_the_longer_of_two_times_set_apart() {
    use commonty_photos_store::Shared;
    const DAY: i64 = 86_400;
    for (one, two) in [(90, 7), (7, 90)] {
        let mut w = world();
        let id = w.id;
        w.change(0, T, |l, id| l.trash(id, T)).unwrap();
        w.sync();
        // the second one's is the later by its clock, and so has the name
        w.devices[1].0.client().clock = Some(4_000_000_000);
        for (d, days) in [(0, one), (1, two)] { let (b, p) = &mut w.devices[d]; p.set_trash_days(b, days).unwrap(); }
        let sync = |w: &World| for d in [0, 1, 0, 1] { w.devices[d].0.client().sync().unwrap(); };
        // storage has both, and each device's pass comes before Photos looked
        sync(&w);
        let libs = [0, 1].map(|d| Shared::new(Photos::open(&w._dir.path().join(format!("p{d}")), [1; 32], [2; 32]).unwrap()));
        let pass = |w: &World, at: i64| for d in [0, 1] { let _ = libs[d].weekly(&w.devices[d].0, at); sync(w); };
        pass(&w, T + 40 * DAY);
        for d in [0, 1] {
            libs[d].refresh(&w.devices[d].0).unwrap();
            assert_eq!((libs[d].read().trash_days(), libs[d].read().get(&id, true).is_some()), (90, true), "{one} and {two}, device {d}");
        }
        libs[0].write().set_trash_days(&w.devices[0].0, 10).unwrap();
        sync(&w);
        pass(&w, T + 60 * DAY);
        for d in [0, 1] {
            libs[d].refresh(&w.devices[d].0).unwrap();
            assert_eq!((libs[d].read().trash_days(), libs[d].read().get(&id, true).is_some()), (10, false), "{one} and {two}, device {d}");
        }
    }
}

// An entry is deleted as the version that was judged: one another device
// saved since stays
#[test]
fn only_the_version_judged_is_deleted() {
    let mut w = world();
    let name = format!("photos/e/{}", hex::encode(w.id));
    let stamp = |w: &World| w.devices[0].0.list(&name).unwrap()[0].1.clone();
    w.change(0, T, |l, id| l.trash(id, T)).unwrap();
    w.sync();
    let judged = stamp(&w);
    w.change(1, T + 5, |l, id| l.restore(id)).unwrap();
    w.sync();
    assert!(!w.devices[0].0.delete_if(&name, &judged).unwrap());
    assert!(w.devices[0].0.get(&name).is_ok());
    assert!(w.devices[0].0.delete_if(&name, &stamp(&w)).unwrap());
    assert!(w.devices[0].0.get(&name).is_err());
}
