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
    let mut T=[0f64;6]; let every: usize = std::env::var("EVERY").map_or(1, |v| v.parse().unwrap());
    loop {
        let z=std::time::Instant::now();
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
        T[0]+=z.elapsed().as_secs_f64(); let z=std::time::Instant::now();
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
        T[1]+=z.elapsed().as_secs_f64(); let z=std::time::Instant::now();
        for _ in 0..2 {
            send_all(&mut c).unwrap();
            c.sync().unwrap();
        }
        T[2]+=z.elapsed().as_secs_f64(); let z=std::time::Instant::now();
        all_there(&mut c, &keys, &bs, &files, &when);
        T[3]+=z.elapsed().as_secs_f64();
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
        (steps, cuts) = (steps + every as u32 as _, cuts + 1);
        assert!(steps < 2000, "the uploads never finished");
    }
    println!("last cut {steps}, {cuts} cuts; seconds: work to the cut {:.2}, reopen+read {:.2}, finish {:.2}, all_there {:.2}", T[0],T[1],T[2],T[3]);
    assert!(cuts > 0 || cuts > 60, "only {cuts} writes: the faults are not wired in");
}

