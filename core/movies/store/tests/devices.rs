// One library, several devices: renames, Trash and restore keep each other's
// changes, and Trash's clean-up never takes a film another device restored.
use commonty_movies_core::library::Kind;
use commonty_movies_core::name::parse;
use commonty_movies_store::waits::{carry, Change, Made};
use commonty_movies_store::{Adding, Blobs, Movies};
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::merged;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const DAY: i64 = 86_400;

// a device's own storage, as the app's Own is
struct Device(Mutex<Client>);

impl Device {
    fn client(&self) -> std::sync::MutexGuard<'_, Client> {
        self.0.lock().unwrap()
    }
}

impl Blobs for Device {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        self.client().get(n).map_err(|e| e.to_string())
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> {
        let mut c = self.client();
        c.clock = c.clock.map(|t| t + 1);
        c.put(n, b).map(drop).map_err(|e| e.to_string())
    }
    fn delete(&self, n: &str) -> Result<(), String> {
        self.client().delete(n).map_err(|e| e.to_string())
    }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.client().list().into_iter().filter(|l| l.name.starts_with(p)).map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect())
    }
    fn age(&self) -> Option<i64> {
        Some(0)
    }
    fn outlived(&self, prefix: &str) -> Result<Vec<merged::Outlived>, String> {
        Ok(merged::outlived(&self.client(), prefix))
    }
    fn stands(&self, n: &str) -> Result<bool, String> {
        merged::stands(&mut self.client(), n).map(|()| true).map_err(|e| e.to_string())
    }
    fn deleted(&self, prefix: &str) -> Result<Vec<String>, String> {
        Ok(self.client().deleted_under(prefix).into_iter().collect())
    }
    fn update(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        let mut c = self.client();
        c.clock = c.clock.map(|t| t + 1);
        merged::update(&mut c, n, join, change)
    }
    fn change(&self, n: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8], _person: bool) -> Result<(Option<String>, Vec<u8>), String> {
        let mut c = self.client();
        c.clock = c.clock.map(|t| t + 1);
        merged::change_on(&mut c, n, join, seen.and_then(merged::of_stamp), before, mine).map(|(id, now)| (Some(merged::stamp(id)), now))
    }
    fn update_here(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        let mut c = self.client();
        c.clock = c.clock.map(|t| t + 1);
        merged::update_here(&mut c, n, join, change)
    }
}

struct World {
    dir: TempDir,
    store: Arc<MemStore>,
    devices: Vec<(Device, Movies)>,
    title: String,
    video: String,
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(MemStore::new(1 << 40));
    let (first, rk) = Client::init(&dir.path().join("c0"), "d0").unwrap();
    let keys = Keys::from_recovery(&rk).unwrap();
    let second = Client::create(&dir.path().join("c1"), "d1", keys).unwrap();
    let mut devices = Vec::new();
    for (i, mut c) in [first, second].into_iter().enumerate() {
        c.clock = Some(1_000_000);
        c.keep_prefixes = vec!["movies/t/".into(), "movies/v/".into()];
        c.attach(1, "r", "h", "b", store.clone());
        c.sync().unwrap();
        let m = Movies::open(&dir.path().join(format!("m{i}")), [1; 32], [2; 32], "me").unwrap();
        devices.push((Device(Mutex::new(c)), m));
    }
    let (b, m) = &mut devices[0];
    let parsed = parse("Charade (1963).mp4");
    let a = Adding { name: "Charade (1963).mp4".into(), size: 4, kind: Kind::Film, title: parsed.title.clone(), year: parsed.year, parsed, container: "mp4".into(), tracks: vec![], duration_ms: 1, subtitles: vec![("en".into(), "WEBVTT".into())], unread: vec![] };
    let title = m.title_for(b, a.kind, &a.title, a.year, 100).unwrap();
    let open = || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(b"film".to_vec()))) };
    let video = m.add_file(b, &open, a, &title, 100).unwrap();
    let mut w = World { dir, store, devices, title, video };
    w.sync();
    w
}

impl World {
    // the library of the second device as a version kept it that knew nothing
    // of fields it does not know, opened by this one; with no record on it but
    // in that library
    fn kept_by_an_older_version(&mut self) {
        let dir = self.dir.path().join("m1");
        let disk = commonty_storage_media::cache::Disk::new(&dir, [1; 32]).unwrap();
        let mut kept: serde_json::Value = serde_json::from_slice(&disk.get("movies/state").unwrap()).unwrap();
        for new in ["again", "whole"] { kept.as_object_mut().unwrap().remove(new); }
        for kind in ["titles", "videos"] {
            for r in kept["lib"][kind].as_object_mut().unwrap().values_mut() { r.as_object_mut().unwrap().remove("later"); }
        }
        disk.put("movies/state", &serde_json::to_vec(&kept).unwrap()).unwrap();
        self.devices[1].1 = Movies::open(&dir, [1; 32], [2; 32], "me").unwrap();
    }
    fn sync(&mut self) {
        for _ in 0..2 {
            for (b, _) in &self.devices {
                b.client().sync().unwrap();
            }
        }
    }
    // a device reads the records as storage has them
    fn look(&mut self, d: usize) -> &commonty_movies_core::library::Library {
        let (b, m) = &mut self.devices[d];
        let mine = commonty_movies_store::Mine(b);
        m.refresh(b, &mine).unwrap();
        m.library()
    }
    fn originals(&self) -> usize {
        self.devices[0].0.list("movies/o/").unwrap().len()
    }
}

#[test]
fn a_rename_and_a_trash_made_apart_are_both_kept() {
    for first in 0..2 {
        let mut w = world();
        w.look(0);
        w.look(1);
        let (t, v) = (w.title.clone(), w.video.clone());
        let (b, m) = &mut w.devices[first];
        m.change_title(b, &t, |x| x.name = "Charade, restored".into()).unwrap();
        let (b, m) = &mut w.devices[1 - first];
        m.trash(b, &t, 200).unwrap();
        w.sync();
        for d in 0..2 {
            let lib = w.look(d);
            assert_eq!(lib.titles[&t].name, "Charade, restored", "{first} {d}");
            assert_eq!(lib.titles[&t].trashed, Some(200), "{first} {d}");
            assert_eq!(lib.videos[&v].trashed, Some(200), "{first} {d}");
        }
        // both folded the same copies at once; one more look joins the two
        w.sync();
        w.look(0);
        w.sync();
        for (d, _) in &w.devices {
            assert!(d.client().list().iter().all(|f| !f.conflict || !f.path.starts_with("movies/")), "folded in");
        }
    }
}

// a device whose copy of the record is old changes it: what it did not touch
// is not put back, whether the newer one is on this device by then or is only
// on the box, which is not waited for
#[test]
fn a_change_undoes_nothing_of_a_newer_record() {
    for here in [true, false] {
        let mut w = world();
        w.look(1);
        let (t, v) = (w.title.clone(), w.video.clone());
        let (b, m) = &mut w.devices[0];
        m.trash(b, &t, 200).unwrap();
        w.sync();
        let (b, m) = &mut w.devices[1];
        if here { b.get(&format!("movies/t/{t}")).unwrap(); }
        m.change_title(b, &t, |x| x.unmatched = true).unwrap();
        assert!(m.library().titles[&t].unmatched);
        if here { assert_eq!(m.library().titles[&t].trashed, Some(200), "not undone"); }
        let shown = &w.look(1).titles[&t];
        assert_eq!((shown.unmatched, shown.trashed), (true, Some(200)), "not undone, here: {here}");
        w.sync();
        w.look(0);
        let (b, m) = &mut w.devices[0];
        m.restore(b, &t).unwrap();
        w.sync();
        let lib = w.look(1);
        assert!(lib.titles[&t].unmatched && lib.titles[&t].trashed.is_none() && lib.videos[&v].trashed.is_none(), "here: {here}");
    }
}

// The first change after an update, beside a box that gives nothing: made on
// the version the older library was read from, so nothing of it is undone, and
// nobody is told that the library was not read
#[test]
fn a_change_before_an_older_library_is_read_once_more_stands() {
    use std::sync::atomic::Ordering::SeqCst;
    let mut w = world();
    let (t, v) = (w.title.clone(), w.video.clone());
    let (b, m) = &mut w.devices[0];
    let second = m.title_for(b, Kind::Film, "Zulu", Some(1964), 100).unwrap();
    w.sync();
    w.devices[1].0.client().keep_prefixes.clear();
    w.look(1);
    w.kept_by_an_older_version();
    w.store.offline.store(true, SeqCst);
    let (b, m) = &mut w.devices[1];
    m.refresh(b, &commonty_movies_store::Mine(b)).unwrap();
    assert_eq!(m.unread(), 0, "it is all there");
    for name in [format!("movies/t/{t}"), format!("movies/t/{second}"), format!("movies/v/{v}")] { assert!(!merged::here(&b.client(), &name), "{name}"); }
    m.trash(b, &t, 200).unwrap();
    m.change_title(b, &second, |x| x.name = "Alamo".into()).unwrap();
    w.store.offline.store(false, SeqCst);
    w.sync();
    w.look(1);
    w.sync();
    for d in 0..2 {
        let lib = w.look(d);
        assert_eq!((lib.titles[&t].trashed, lib.videos[&v].trashed, lib.titles[&second].name.as_str()), (Some(200), Some(200), "Alamo"), "{d}");
    }
}

// What an older library left out of a record is there once that was read once
// more, and a change made then keeps it
#[test]
fn what_an_older_library_left_out_is_read() {
    let mut w = world();
    let name = format!("movies/t/{}", w.title);
    let t = w.title.clone();
    let b = &w.devices[0].0;
    let mut r: serde_json::Value = serde_json::from_slice(&b.get(&name).unwrap()).unwrap();
    r["later"] = 7.into();
    b.put(&name, &serde_json::to_vec(&r).unwrap()).unwrap();
    w.sync();
    w.look(1);
    w.kept_by_an_older_version();
    assert!(!w.devices[1].1.library().titles[&t].other.contains_key("later"));
    assert_eq!(w.look(1).titles[&t].other["later"], 7);
    let (b, m) = &mut w.devices[1];
    m.trash(b, &t, 200).unwrap();
    let r: serde_json::Value = serde_json::from_slice(&b.get(&name).unwrap()).unwrap();
    assert_eq!((r["later"].as_i64(), r["trashed"].as_i64()), (Some(7), Some(200)));
}

#[test]
fn trash_is_freed_only_after_a_week_by_both_clocks() {
    let mut w = world();
    let t = w.title.clone();
    let (b, m) = &mut w.devices[0];
    m.trash(b, &t, 200).unwrap();
    let out = 200 + 30 * DAY;
    assert_eq!(m.purge(b, out).unwrap(), 1);
    assert!(m.library().videos.is_empty() && m.library().titles.is_empty());
    m.purge(b, out + 6 * DAY).unwrap();
    assert_eq!(w.originals(), 1);
    // a device that only now sees the mark waits its own week
    w.sync();
    let (b, m) = &mut w.devices[1];
    m.purge(b, out + 8 * DAY).unwrap();
    assert_eq!(w.originals(), 1);
    let (b, m) = &mut w.devices[0];
    m.purge(b, out + 8 * DAY).unwrap();
    assert_eq!(w.originals(), 0);
    assert!(w.devices[0].0.list("movies/s/").unwrap().is_empty());
    assert_eq!(w.devices[0].0.get("movies/marks").unwrap(), b"{}");
}

// a second file another device added to a film while this one, apart, moved the
// film to Trash: it goes with the film, its days counted from when it was
// added, and the film leaves Trash with its last file
#[test]
fn a_file_added_elsewhere_to_a_film_in_trash_goes_with_it() {
    let (mut w, second) = added_apart(10 * DAY);
    let t = w.title.clone();
    let (b, m) = &mut w.devices[0];
    assert_eq!(m.purge(b, 200 + 30 * DAY).unwrap(), 1, "the first file");
    assert_eq!(m.library().videos.keys().collect::<Vec<_>>(), [&second], "the second has days left");
    assert!(m.library().titles[&t].trashed.is_some());
    let out = 40 * DAY;
    assert_eq!(m.purge(b, out - 1).unwrap(), 0);
    assert_eq!(m.purge(b, out).unwrap(), 1, "the second file");
    assert!(m.library().videos.is_empty() && m.library().titles.is_empty(), "nothing stays in Trash");
    m.purge(b, out + 8 * DAY).unwrap();
    assert_eq!(w.originals(), 0);
}

// restored meanwhile on the other device, or beside a record that cannot be
// read, it stays
#[test]
fn a_file_added_elsewhere_to_a_film_in_trash_is_kept_by_a_restore_or_a_record_not_read() {
    let (mut w, second) = added_apart(300);
    let t = w.title.clone();
    w.look(1);
    let (b, m) = &mut w.devices[1];
    m.restore(b, &t).unwrap();
    w.sync();
    let (b, m) = &mut w.devices[0];
    assert_eq!(m.purge(b, 200 + 60 * DAY).unwrap(), 0);
    assert_eq!(m.library().videos_of(&t).count(), 2, "restored with both");

    let (mut w, other) = added_apart(300);
    let t = w.title.clone();
    let (b, m) = &mut w.devices[0];
    b.put("movies/t/0000", b"half a rec").unwrap();
    m.purge(b, 200 + 60 * DAY).unwrap();
    assert!(m.library().videos.contains_key(&other) && m.library().titles.contains_key(&t));
    assert_ne!(second, other);
}

// the film moved to Trash on the first device at 200, and a second file added
// to it on the other, which did not know, at `at`
fn added_apart(at: i64) -> (World, String) {
    let mut w = world();
    let t = w.title.clone();
    w.look(1);
    let (b, m) = &mut w.devices[0];
    m.trash(b, &t, 200).unwrap();
    let (b, m) = &mut w.devices[1];
    let parsed = parse("Charade (1963) 1080p.mp4");
    let a = Adding { name: "Charade (1963) 1080p.mp4".into(), size: 5, kind: Kind::Film, title: parsed.title.clone(), year: parsed.year, parsed, container: "mp4".into(), tracks: vec![], duration_ms: 1, subtitles: vec![], unread: vec![] };
    let open = || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(b"film2".to_vec()))) };
    let second = m.add_file(b, &open, a, &t, at).unwrap();
    w.sync();
    let lib = w.look(0);
    assert!(lib.titles[&t].trashed.is_some() && lib.videos[&second].trashed.is_none());
    (w, second)
}

#[test]
fn a_film_restored_on_another_device_keeps_its_files() {
    let mut w = world();
    let (t, v) = (w.title.clone(), w.video.clone());
    let (b, m) = &mut w.devices[0];
    m.trash(b, &t, 200).unwrap();
    w.sync();
    w.look(1);
    // one empties Trash while the other, apart, restores
    let out = 200 + 30 * DAY;
    let (b, m) = &mut w.devices[0];
    m.purge(b, out).unwrap();
    let (b, m) = &mut w.devices[1];
    m.restore(b, &t).unwrap();
    w.sync();
    let (b, m) = &mut w.devices[0];
    m.purge(b, out + 8 * DAY).unwrap();
    assert_eq!(w.originals(), 1);
    assert_eq!(w.devices[0].0.list("movies/s/").unwrap().len(), 1);
    let lib = w.look(0);
    assert!(lib.videos[&v].trashed.is_none() && lib.titles.contains_key(&t));
}

#[test]
fn a_record_that_cannot_be_read_is_kept_and_nothing_is_freed() {
    let mut w = world();
    let (t, v) = (w.title.clone(), w.video.clone());
    let (b, m) = &mut w.devices[0];
    m.trash(b, &t, 200).unwrap();
    m.purge(b, 200 + 30 * DAY).unwrap();
    b.put(&format!("movies/v/{v}"), b"half a rec").unwrap();
    m.purge(b, 200 + 40 * DAY).unwrap();
    assert_eq!(b.get(&format!("movies/v/{v}")).unwrap(), b"half a rec");
    assert_eq!(w.originals(), 1);
}

// one entry that does not come, or does not read, stops nothing else, and is
// read once it can be
#[test]
fn one_bad_entry_does_not_stop_the_rest() {
    let mut w = world();
    w.look(1);
    let (t, v) = (w.title.clone(), w.video.clone());
    let (b, m) = &mut w.devices[0];
    m.change_title(b, &t, |x| x.name = "New name".into()).unwrap();
    let name = format!("movies/v/{v}");
    let good = b.get(&name).unwrap();
    b.put(&name, b"half a rec").unwrap();
    w.sync();
    assert_eq!(w.look(1).titles[&t].name, "New name");
    assert_eq!(w.devices[1].1.unread(), 1);
    assert!(w.devices[1].1.library().videos.contains_key(&v), "as it was last read");
    w.devices[0].0.put(&name, &good).unwrap();
    w.sync();
    w.look(1);
    assert_eq!(w.devices[1].1.unread(), 0);
}

// Another device deleted one of a title's videos for good: the others go to
// Trash and come back with it, and that one is no longer in the library
#[test]
fn a_video_deleted_elsewhere_stops_no_other() {
    for nth in 0..3 {
        for to_trash in [true, false] {
            let mut w = world();
            let t = w.title.clone();
            let mut ids = vec![w.video.clone()];
            for n in [1u8, 2] {
                let (b, m) = &mut w.devices[0];
                let parsed = parse("Charade (1963).mp4");
                let a = Adding { name: format!("{n}.mp4"), size: 8, kind: Kind::Film, title: parsed.title.clone(), year: parsed.year, parsed, container: "mp4".into(), tracks: vec![], duration_ms: 1, subtitles: vec![], unread: vec![] };
                let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(vec![n; 8]))) };
                ids.push(m.add_file(b, &open, a, &t, 100).unwrap());
            }
            ids.sort();
            w.sync();
            w.look(1);
            let (b, m) = &mut w.devices[1];
            if !to_trash { m.trash(b, &t, 200).unwrap(); }
            w.sync();
            w.devices[0].0.delete(&format!("movies/v/{}", ids.remove(nth))).unwrap();
            w.sync();
            let (b, m) = &mut w.devices[1];
            if to_trash { m.trash(b, &t, 200).unwrap(); } else { m.restore(b, &t).unwrap(); }
            for look in [false, true] {
                if look { w.sync(); w.look(1); }
                let (lib, want) = (w.devices[1].1.library(), to_trash.then_some(200));
                let shown: Vec<_> = lib.videos.values().map(|v| (v.id.clone(), v.trashed)).collect();
                assert_eq!(shown, ids.iter().map(|i| (i.clone(), want)).collect::<Vec<_>>(), "{nth}, looked again: {look}");
                assert_eq!(lib.titles[&t].trashed, want);
            }
        }
    }
}

// A later version writes a field this one does not know: a change made here
// keeps it
#[test]
fn a_field_of_a_later_version_is_kept_by_a_change() {
    let mut w = world();
    let (t, names) = (w.title.clone(), [format!("movies/t/{}", w.title), format!("movies/v/{}", w.video)]);
    let read = |b: &Device, name: &str| -> serde_json::Value { serde_json::from_slice(&b.get(name).unwrap()).unwrap() };
    for name in &names {
        let b = &w.devices[0].0;
        let mut r = read(b, name);
        r["later"] = serde_json::json!({ "set": [1, 2] });
        b.put(name, &serde_json::to_vec(&r).unwrap()).unwrap();
    }
    w.sync();
    w.look(1);
    let (b, m) = &mut w.devices[1];
    m.change_title(b, &t, |x| x.name = "Another".into()).unwrap();
    m.trash(b, &t, 200).unwrap();
    for name in &names {
        let r = read(&w.devices[1].0, name);
        assert_eq!((r["later"]["set"][1].as_i64(), r["trashed"].as_i64()), (Some(2), Some(200)), "{name}");
    }
}

// Deleted for good on one device while the other, apart, changed it: a change a
// person made brings the film back, whole, while its file is there; what the
// app wrote by itself does not. Whoever syncs first, both devices end alike,
// it is said once and where the change was made, and nothing moves after
#[test]
fn a_film_deleted_elsewhere_comes_back_for_a_persons_change_alone() {
    type Act = fn(&mut Movies, &Device, &str, &str);
    let acts: [(&str, bool, Act); 7] = [
        ("renamed", true, |m, b, t, _| m.change_title(b, t, |t| t.name = "Another".into()).unwrap()),
        ("no match", true, |m, b, t, _| m.change_title(b, t, |t| t.unmatched = true).unwrap()),
        ("out of Trash", true, |m, b, t, _| m.restore(b, t).unwrap()),
        ("a still", false, |m, b, t, _| m.set_still(b, t, "still").unwrap()),
        ("tracks", false, |m, b, _, v| m.set_probed(b, vec![(v.into(), commonty_movies_core::probe::Probe { duration_ms: 9, ..Default::default() })]).unwrap()),
        ("a place", false, |m, b, _, v| m.set_place(&commonty_movies_store::Mine(b), v, commonty_movies_core::progress::Place::new(60, Some(100), 300, "d1"), true).unwrap()),
        ("a still, then renamed", true, |m, b, t, _| { m.set_still(b, t, "still").unwrap(); m.change_title(b, t, |t| t.name = "Another".into()).unwrap() }),
    ];
    let out = 200 + 30 * DAY;
    for (what, persons, act) in acts {
        for (first, file) in [(0, true), (1, true), (0, false), (1, false)] {
            let case = format!("{what}, device {first} first, its file there: {file}");
            let mut w = world();
            let (t, v) = (w.title.clone(), w.video.clone());
            w.look(1);
            let (b, m) = &mut w.devices[0];
            m.trash(b, &t, 200).unwrap();
            if what == "out of Trash" { w.sync(); w.look(1); }
            let (b, m) = &mut w.devices[0];
            m.purge(b, out).unwrap();
            if !file { m.purge(b, out + 8 * DAY).unwrap(); }
            let (b, m) = &mut w.devices[1];
            act(m, b, &t, &v);
            let name = m.library().titles[&t].name.clone();
            for d in [first, 1 - first, first] { w.devices[d].0.client().sync().unwrap(); }
            let back = persons && file;
            for round in 0..3 {
                for d in [first, 1 - first] {
                    let lib = w.look(d);
                    let there = (lib.titles.contains_key(&t), lib.videos.contains_key(&v));
                    // what the deleting device has of it waits for the other to look
                    if round > 0 || !back { assert_eq!(there, (back, back), "{case}, round {round}, device {d}"); }
                    if back && round > 0 { assert!(lib.titles[&t].trashed.is_none() && lib.videos[&v].trashed.is_none() && lib.titles[&t].name == name, "{case}"); }
                }
                w.sync();
            }
            assert_eq!(w.devices[0].1.gone(), [""; 0], "{case}");
            let said: &[&str] = if persons && !file { &[&name] } else { &[] };
            assert_eq!(w.devices[1].1.gone(), said, "{case}");
            w.devices[1].1.gone_said().unwrap();
            for (d, _) in &w.devices {
                assert!(d.outlived("movies/").unwrap().is_empty(), "{case}: settled");
                assert!(d.client().list().iter().all(|l| !l.conflict), "{case}: no copy left");
            }
            // its file is not freed any more, or goes with it
            for d in [0, 1, 0] {
                let (b, m) = &mut w.devices[d];
                m.purge(b, out + 9 * DAY).unwrap();
                m.purge(b, out + 20 * DAY).unwrap();
                w.sync();
            }
            assert_eq!(w.originals(), usize::from(back), "{case}");
            assert_eq!(w.look(1).videos.contains_key(&v), back, "{case}");
            assert!(w.devices[1].1.gone().is_empty(), "{case}: said once");
        }
    }
}

// Its file neither listed nor known to be deleted, or a view of storage that is
// old: the entry stays as it is, nothing is said, and it is settled once that
// is known
#[test]
fn an_entry_whose_file_is_not_known_to_be_deleted_is_kept() {
    struct Partly<'a>(&'a Device, bool);
    impl Blobs for Partly<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
        fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { panic!("written on half a view") }
        fn delete(&self, n: &str) -> Result<(), String> { panic!("deleted on half a view: {n}") }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { if p == "movies/o/" { Ok(vec![]) } else { self.0.list(p) } }
        fn age(&self) -> Option<i64> { if self.1 { None } else { Some(0) } }
        fn outlived(&self, p: &str) -> Result<Vec<merged::Outlived>, String> { self.0.outlived(p) }
        fn stands(&self, n: &str) -> Result<bool, String> { panic!("settled on half a view: {n}") }
        fn deleted(&self, p: &str) -> Result<Vec<String>, String> { if p == "movies/o/" { Ok(vec![]) } else { self.0.deleted(p) } }
    }
    let mut w = world();
    let t = w.title.clone();
    w.look(1);
    let (b, m) = &mut w.devices[0];
    m.trash(b, &t, 200).unwrap();
    m.purge(b, 200 + 30 * DAY).unwrap();
    let (b, m) = &mut w.devices[1];
    m.change_title(b, &t, |t| t.name = "Another".into()).unwrap();
    w.sync();
    let b = &w.devices[1].0;
    assert_eq!(b.outlived("movies/").unwrap().len(), 1);
    for old in [false, true] {
        assert_eq!(commonty_movies_store::outlived::settle(&Partly(b, old), &|_| None).unwrap(), Default::default(), "old {old}");
    }
    assert_eq!(b.outlived("movies/").unwrap().len(), 1);
    let lib = w.look(1);
    assert!(lib.titles[&t].name == "Another" && lib.videos.len() == 1, "once all of it is read");

    // a title and its video stay together: the person changed one, the app the other
    for of_the_video in [false, true] {
        let mut w = world();
        let (t, v) = (w.title.clone(), w.video.clone());
        w.look(1);
        let (b, m) = &mut w.devices[0];
        m.trash(b, &t, 200).unwrap();
        m.purge(b, 200 + 30 * DAY).unwrap();
        let (b, m) = &mut w.devices[1];
        if of_the_video {
            m.set_still(b, &t, "still").unwrap();
            let name = format!("movies/v/{v}");
            let mut r: serde_json::Value = serde_json::from_slice(&b.get(&name).unwrap()).unwrap();
            r["episode"] = 5.into();
            b.put(&name, &serde_json::to_vec(&r).unwrap()).unwrap();
        } else {
            m.change_title(b, &t, |t| t.name = "Another".into()).unwrap();
            m.set_probed(b, vec![(v.clone(), commonty_movies_core::probe::Probe { duration_ms: 9, ..Default::default() })]).unwrap();
        }
        w.sync();
        let b = &w.devices[1].0;
        assert_eq!(b.outlived("movies/").unwrap().len(), 2);
        assert_eq!(commonty_movies_store::outlived::settle(&Partly(b, false), &|_| None).unwrap(), Default::default(), "the video changed: {of_the_video}");
        let lib = w.look(1);
        assert!(lib.titles.contains_key(&t) && lib.videos.contains_key(&v), "once all of it is read, the video changed: {of_the_video}");
    }
}

// A film put in Trash with no connection, and carried into the library 40 days
// on: its days there begin that day, for the film and its files, on each device
#[test]
fn trash_that_waited_begins_the_day_it_is_there() {
    let mut w = world();
    let t = w.title.clone();
    let late = 200 + 40 * DAY;
    w.look(0);
    let (b, m) = &mut w.devices[0];
    let gone = Change::Trash { id: t.clone(), at: 200 };
    m.set_waiting(vec![gone.clone()]).unwrap();
    assert_eq!(m.library().titles[&t].trashed, Some(200), "in Trash here at once");
    // nothing of it is emptied here meanwhile, though its days seem over
    assert_eq!(m.purge(b, late).unwrap(), 0);
    let c = m.carried(gone);
    assert!(matches!(carry(b, &c, late).unwrap(), Made::There));
    // made twice, days apart: the first day stands
    assert!(matches!(carry(b, &c, late + 3 * DAY).unwrap(), Made::There));
    m.set_waiting(vec![]).unwrap();
    assert_eq!(m.purge(b, late).unwrap(), 0, "nor once it is there");
    w.sync();
    let v = w.video.clone();
    let lib = w.look(1);
    assert_eq!((lib.titles[&t].trashed, lib.videos[&v].trashed), (Some(late), Some(late)));
    let (b, m) = &mut w.devices[1];
    assert_eq!(m.purge(b, late + 30 * DAY - 1).unwrap(), 0);
    assert_eq!(m.purge(b, late + 30 * DAY).unwrap(), 1);
}

// Put back while that Trash still waited: the files are found by the day they
// got there, also when the line is lost with only the film itself back
#[test]
fn a_restore_behind_trash_that_waited_finds_the_files() {
    for lost in [false, true] {
        let mut w = world();
        let (t, v) = (w.title.clone(), w.video.clone());
        let late = 200 + 40 * DAY;
        let (b, m) = &mut w.devices[0];
        let (gone, back) = (Change::Trash { id: t.clone(), at: 200 }, Change::Restore { id: t.clone(), when: Some(200) });
        m.set_waiting(vec![gone.clone(), back.clone()]).unwrap();
        assert_eq!((m.library().titles[&t].trashed, m.library().videos[&v].trashed), (None, None));
        carry(b, &m.carried(gone), late).unwrap();
        m.set_waiting(vec![back.clone()]).unwrap();
        assert_eq!(m.purge(b, late + 60 * DAY).unwrap(), 0, "one that is to come back is not emptied");
        // read again with only the restore waiting, it is back here
        m.refresh(b, &commonty_movies_store::Mine(b)).unwrap();
        assert_eq!((m.library().titles[&t].trashed, m.library().videos[&v].trashed), (None, None));
        // the day is told first, to be kept, and nothing is written yet
        let Made::Dated(back) = carry(b, &m.carried(back), late).unwrap() else { panic!("no day") };
        assert_eq!(back, Change::Restore { id: t.clone(), when: Some(late) });
        if lost {
            let name = format!("movies/t/{t}");
            let mut r: serde_json::Value = serde_json::from_slice(&b.get(&name).unwrap()).unwrap();
            r.as_object_mut().unwrap().remove("trashed");
            b.put(&name, &serde_json::to_vec(&r).unwrap()).unwrap();
        }
        assert!(matches!(carry(b, &m.carried(back), late).unwrap(), Made::There));
        w.sync();
        let lib = w.look(1);
        assert_eq!((lib.titles[&t].trashed, lib.videos[&v].trashed), (None, None), "lost: {lost}");
    }
}
