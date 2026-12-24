//! An upload's two steps write a few bytes, not the whole list of files. The
//! power cut at every write on the way: every file saved still reads, here and
//! from the boxes alone, and no piece in use is deleted. When this was written
//! 0.46's own code opened the folder after each of these cuts, read every file,
//! uploaded and cleaned up, and this code opened it again after that.
use commonty_storage::boxes::{DirStore, Faults, PieceStore};
use commonty_storage::catalog::{BundleState, Stray};
use commonty_storage::client::Upload;
use commonty_storage::keys::{FileDeviceKey, Keys};
use commonty_storage::stripe::piece_name;
use commonty_storage::{Client, Error, FleetConfig};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

type Files = BTreeMap<String, Vec<u8>>;

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut out = vec![0; len];
    blake3::Hasher::new().update(&seed.to_le_bytes()).finalize_xof().fill(&mut out);
    out
}

fn boxes(dir: &Path, faults: Option<&Arc<Faults>>) -> Vec<Arc<DirStore>> {
    let made = (0..3).map(|i| DirStore::create(&dir.join(format!("box{i}"))).unwrap());
    made.map(|s| Arc::new(if let Some(f) = faults { s.with_faults(f.clone()) } else { s })).collect()
}

// as the app has it: sealed on the disk, uploads by the steps alone
fn open(dir: &Path, bs: &[Arc<DirStore>]) -> Client {
    let mut c = Client::open_with(&dir.join("device"), Arc::new(FileDeviceKey::from_secret([7; 32])), FleetConfig::app(None)).unwrap();
    attach(&mut c, bs);
    c
}

fn attach(c: &mut Client, bs: &[Arc<DirStore>]) {
    for (i, b) in bs.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
    c.upload_elsewhere = true;
}

fn new(dir: &Path) -> (Client, Keys) {
    let keys = Keys::generate().unwrap();
    let mut c = Client::init_keys_with(&dir.join("device"), "device", &keys, Arc::new(FileDeviceKey::from_secret([7; 32])), FleetConfig::app(None)).unwrap();
    attach(&mut c, &boxes(dir, None));
    c.sync().unwrap();
    (c, keys)
}

fn send(c: &mut Client, up: Upload) -> Result<(), Error> {
    let p = up.prepare()?;
    assert!(c.start_upload(&p)?);
    p.send()?;
    c.finish_upload(p).map(drop)
}

fn send_all(c: &mut Client) -> Result<(), Error> {
    c.seal_open()?;
    while let Some(up) = c.take_upload() {
        send(c, up)?;
    }
    Ok(())
}

// a file sent straight from its source, `stop`: its pieces go up and that is all
fn direct(c: &mut Client, name: &str, bytes: &[u8], stop: bool) -> Result<(), Error> {
    let mut d = c.direct_begin()?;
    c.direct_file(&mut d, name, bytes.len() as u64)?;
    assert!(c.direct_add(&mut d, bytes)?.is_none());
    let up = c.direct_last(&mut d).expect("something new in it");
    if stop {
        let p = up.prepare()?;
        assert!(c.start_upload(&p)?);
        return p.send();
    }
    send(c, up)?;
    c.direct_commit(d).map(drop)
}

// what the catalog says is on the boxes is there, and every file reads: here,
// and on a device that has nothing but the boxes
fn all_there(c: &mut Client, keys: &Keys, bs: &[Arc<DirStore>], files: &Files, when: &str) {
    for b in c.cat.bundles.values().filter(|b| b.state == BundleState::Stored) {
        for (st, h) in b.stripe.iter().flat_map(|st| st.holders.iter().map(move |h| (st, h))) {
            let piece = piece_name(&b.id, st.k, st.m, h.piece as u32);
            assert!(bs[h.place as usize - 100].exists(&piece).unwrap(), "{when}: a piece in use is gone");
        }
    }
    for (name, bytes) in files {
        assert!(&c.get(name).unwrap() == bytes, "{when}: {name} here");
    }
    let t = TempDir::new().unwrap();
    let mut far = Client::create(&t.path().join("far"), "far", keys.clone()).unwrap();
    attach(&mut far, bs);
    far.sync().unwrap();
    for (name, bytes) in files {
        assert!(&far.get(name).unwrap() == bytes, "{when}: {name} from the boxes");
    }
}

fn pieces(bs: &[Arc<DirStore>]) -> usize {
    bs.iter().map(|b| b.list("pieces/").unwrap().len()).sum()
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        match e.file_type().unwrap().is_dir() {
            true => copy(&e.path(), &to.join(e.file_name())),
            false => drop(std::fs::copy(e.path(), to.join(e.file_name())).unwrap()),
        }
    }
}

#[test]
fn the_power_cut_at_any_write_of_an_upload_loses_nothing() {
    let made = TempDir::new().unwrap();
    let (mut c, keys) = new(made.path());
    let mut before = Files::new();
    let mut save = |c: &mut Client, n: &str, bytes: Vec<u8>| {
        c.put(n, &bytes).unwrap();
        before.insert(n.into(), bytes);
    };
    save(&mut c, "stored", data(90_000, 1));
    send_all(&mut c).unwrap();
    save(&mut c, "waiting", data(80_000, 2));
    // two uploads that were cut short, one from a file of its own
    c.seal_open().unwrap();
    let p = c.take_upload().unwrap().prepare().unwrap();
    assert!(c.start_upload(&p).unwrap());
    direct(&mut c, "cut short", &data(70_000, 3), true).unwrap();
    drop((c, p));
    let (mut steps, mut cuts) = (0, 0);
    loop {
        let t = TempDir::new().unwrap();
        copy(made.path(), t.path());
        let faults = Arc::new(Faults::default());
        let mut c = open(t.path(), &boxes(t.path(), Some(&faults)));
        c.faults = Some(faults.clone());
        faults.crash_after(steps);
        // what was answered as saved
        let mut files = before.clone();
        let done = (|| {
            send_all(&mut c)?;
            // the content of the upload cut short, saved again
            for (n, seed) in [("again", 3), ("more", 4)] {
                c.put(n, &data(70_000, seed))?;
                files.insert(n.into(), data(70_000, seed));
            }
            send_all(&mut c)?;
            direct(&mut c, "straight", &data(60_000, 5), false)?;
            files.insert("straight".into(), data(60_000, 5));
            // strays go in a sync
            c.sync().map(drop)
        })();
        let cut = faults.crashed();
        assert!(cut || done.is_ok(), "{done:?}");
        drop(c);
        faults.disarm();
        let bs = boxes(t.path(), None);
        let mut c = open(t.path(), &bs);
        let when = format!("the power cut after {steps} writes");
        for (name, bytes) in &files {
            assert!(&c.get(name).unwrap() == bytes, "{when}: {name} at opening");
        }
        for _ in 0..2 {
            send_all(&mut c).unwrap();
            c.sync().unwrap();
        }
        all_there(&mut c, &keys, &bs, &files, &when);
        // after a restart a first try's pieces of a bundle that is stored stay,
        // noted: another device may know the bundle by now (clean_strays)
        let mut noted = 0;
        for x in &c.cat.strays {
            let st = c.cat.bundles.get(&x.bundle).and_then(|b| b.stripe.as_ref()).unwrap_or_else(|| panic!("{when}: a note of no stored bundle"));
            assert!(!st.holders.iter().any(|h| (h.piece, h.place) == (x.piece as u64, x.place)), "{when}: a note of a piece in use");
            noted += bs[x.place as usize - 100].exists(&piece_name(&x.bundle, x.k, x.m, x.piece)).unwrap() as usize;
        }
        let used: usize = c.cat.bundles.values().filter_map(|b| b.stripe.as_ref()).map(|st| st.holders.len()).sum();
        assert_eq!(pieces(&bs), used + noted, "{when}: what no file uses stays on the boxes, and no note says so");
        if !cut {
            break;
        }
        (steps, cuts) = (steps + 1, cuts + 1);
        assert!(steps < 2000, "the uploads never finished");
    }
    assert!(cuts > 60, "only {cuts} writes: the faults are not wired in");
}

// Notes left from before are of no upload that was done, and of no other
// catalog than theirs, however they come back
#[test]
fn an_old_note_deletes_nothing_the_catalog_names() {
    let t = TempDir::new().unwrap();
    let (mut c, keys) = new(t.path());
    let bs = boxes(t.path(), None);
    let notes = t.path().join("device/uploads");
    let files: Files = [("one".into(), data(50_000, 1)), ("two".into(), data(50_000, 2))].into();
    // an upload cut short, whose pieces are cleaned up: its notes, kept aside
    direct(&mut c, "cut short", &data(50_000, 3), true).unwrap();
    let old = std::fs::read(&notes).unwrap();
    c.sync().unwrap();
    c.save().unwrap();
    assert_eq!(c.cat.strays, []);
    // done, and its notes still in the file: at opening they are gone
    c.put("one", &files["one"]).unwrap();
    c.seal_open().unwrap();
    let up = c.take_upload().unwrap();
    let one = up.bundle();
    send(&mut c, up).unwrap();
    drop(c);
    let mut c = open(t.path(), &bs);
    assert_eq!(c.cat.strays, []);
    // a catalog written whole while pieces travel has the notes on the disk:
    // so it is written again when they have arrived, for 0.46 that reads no file
    c.put("two", &files["two"]).unwrap();
    c.seal_open().unwrap();
    let p = c.take_upload().unwrap().prepare().unwrap();
    assert!(c.start_upload(&p).unwrap());
    c.save().unwrap();
    p.send().unwrap();
    let whole = c.cat.snapshot;
    c.finish_upload(p).unwrap();
    assert_eq!(c.cat.snapshot, whole + 1);
    // notes of an earlier catalog: void
    drop(c);
    std::fs::write(&notes, &old).unwrap();
    let mut c = open(t.path(), &bs);
    assert_eq!(c.cat.strays, []);
    // and one that says a piece in use is a stray, of this very catalog
    let st = c.cat.bundles[&one].stripe.clone().unwrap();
    c.cat.strays = st.holders.iter().map(|h| Stray { bundle: one, k: st.k, m: st.m, piece: h.piece as u32, place: h.place }).collect();
    let bytes = c.cat.encode_notes();
    c.cat.strays.clear();
    c.cat.take_notes(&bytes);
    assert_eq!(c.cat.strays, []);
    c.sync().unwrap();
    all_there(&mut c, &keys, &bs, &files, "after old notes");
}

// What an upload writes on this device does not grow with the library
#[test]
fn an_upload_writes_no_list_of_files() {
    let wrote = |files: u64| {
        let t = TempDir::new().unwrap();
        let (mut c, _) = new(t.path());
        for i in 0..files {
            c.cat.manifests.insert(*blake3::hash(&i.to_le_bytes()).as_bytes(), vec![].into());
        }
        c.put("a", &data(50_000, 1)).unwrap();
        c.seal_open().unwrap();
        let sizes = || ["catalog", "log", "uploads"].map(|f| std::fs::metadata(t.path().join("device").join(f)).map_or(0, |m| m.len()));
        let p = c.take_upload().unwrap().prepare().unwrap();
        let (snapshot, before) = (c.cat.snapshot, sizes());
        assert!(c.start_upload(&p).unwrap());
        p.send().unwrap();
        c.finish_upload(p).unwrap();
        let after = sizes();
        assert_eq!((c.cat.snapshot, after[0]), (snapshot, before[0]), "the catalog was written whole");
        after[1] - before[1] + after[2]
    };
    let few = wrote(10);
    assert!(few < 2000 && wrote(20_000) == few, "{few} bytes");
}
