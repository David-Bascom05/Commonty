// One library, several devices: renames, Trash and restore keep each other's
// changes, and Trash's clean-up never takes a film another device restored.
use commonty_movies_core::library::Kind;
use commonty_movies_core::name::parse;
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
    fn update(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        let mut c = self.client();
        c.clock = c.clock.map(|t| t + 1);
        merged::update(&mut c, n, join, change)
    }
}

struct World {
    _dir: TempDir,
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
        c.attach(1, "r", "h", "b", store.clone());
        c.sync().unwrap();
        let m = Movies::open(&dir.path().join(format!("m{i}")), [1; 32], [2; 32], "me").unwrap();
        devices.push((Device(Mutex::new(c)), m));
    }
    let (b, m) = &mut devices[0];
    let parsed = parse("Charade (1963).mp4");
    let a = Adding { name: "Charade (1963).mp4".into(), size: 4, kind: Kind::Film, title: parsed.title.clone(), year: parsed.year, parsed, container: "mp4".into(), tracks: vec![], duration_ms: 1, subtitles: vec![("en".into(), "WEBVTT".into())] };
    let title = m.title_for(b, a.kind, &a.title, a.year, 100).unwrap();
    let open = || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(b"film".to_vec()))) };
    let video = m.add_file(b, &open, a, &title, 100).unwrap();
    let mut w = World { _dir: dir, devices, title, video };
    w.sync();
    w
}

impl World {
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

// The person's choices, changed on two devices before either hears of the
// other's, and on one that has not looked since: every choice is kept
#[test]
fn choices_made_apart_are_all_kept() {
    let mut w = world();
    let choose = |w: &mut World, d: usize, change: &dyn Fn(&mut commonty_movies_store::Prefs)| {
        let (b, m) = &mut w.devices[d];
        let mut p = m.prefs().clone();
        change(&mut p);
        m.set_prefs(&commonty_movies_store::Mine(b), p).unwrap();
    };
    choose(&mut w, 0, &|p| p.volume = 80);
    w.sync();
    choose(&mut w, 0, &|p| p.volume = 30);
    choose(&mut w, 1, &|p| p.language = "fr".into());
    w.sync();
    for d in 0..2 {
        w.look(d);
        let p = w.devices[d].1.prefs();
        assert_eq!((p.volume, p.language.as_str()), (30, "fr"), "{d}");
    }
    // the other device's is in this one's storage, and not looked at yet
    choose(&mut w, 0, &|p| p.muted = true);
    w.sync();
    choose(&mut w, 1, &|p| p.size = "large".into());
    w.sync();
    for d in 0..2 {
        w.look(d);
        let p = w.devices[d].1.prefs();
        assert_eq!((p.volume, p.language.as_str(), p.muted, p.size.as_str()), (30, "fr", true, "large"), "{d}");
    }
}

// a device whose copy of the record is old changes it: what it did not touch
// is not put back
#[test]
fn a_change_reads_the_record_fresh_first() {
    let mut w = world();
    w.look(1);
    let (t, v) = (w.title.clone(), w.video.clone());
    let (b, m) = &mut w.devices[0];
    m.trash(b, &t, 200).unwrap();
    w.sync();
    let (b, m) = &mut w.devices[1];
    m.change_title(b, &t, |x| x.unmatched = true).unwrap();
    assert_eq!(m.library().titles[&t].trashed, Some(200), "not undone");
    w.sync();
    let (b, m) = &mut w.devices[0];
    m.restore(b, &t).unwrap();
    w.sync();
    let lib = w.look(1);
    assert!(lib.titles[&t].unmatched && lib.titles[&t].trashed.is_none() && lib.videos[&v].trashed.is_none());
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
