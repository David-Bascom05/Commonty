// A machine stopping at any write step of a save and upload: afterwards
// nothing on a box or the device is corrupt, and saving again completes.
use commonty_storage::boxes::{DirStore, Faults, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::piece;
use commonty_storage::stripe::{parse_stripe_name, piece_name, Stripe};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

// the recovery keys of the owners these tests made, by owner key
static ROOTS: std::sync::Mutex<Vec<([u8; 32], commonty_storage::keys::Keys)>> =
    std::sync::Mutex::new(Vec::new());

fn init_client(dir: &std::path::Path, name: &str) -> (Client, String) {
    let (c, rk) = Client::init(dir, name).unwrap();
    let keys = commonty_storage::keys::Keys::from_recovery(&rk).unwrap();
    ROOTS.lock().unwrap().push((c.owner(), keys));
    (c, rk)
}

// the owner's recovery key, as its first device was given it
fn root(c: &Client) -> commonty_storage::keys::Keys {
    let roots = ROOTS.lock().unwrap();
    roots
        .iter()
        .find(|(o, _)| *o == c.owner())
        .unwrap()
        .1
        .clone()
}

fn data(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| ((i * 7919) % 251) as u8 ^ seed).collect()
}

fn boxes(root: &Path, faults: Option<&Arc<Faults>>) -> Vec<Arc<DirStore>> {
    (0..3)
        .map(|i| {
            let s = DirStore::create(&root.join(format!("box{i}"))).unwrap();
            Arc::new(match faults {
                Some(f) => s.with_faults(f.clone()),
                None => s,
            })
        })
        .collect()
}

fn attach(c: &mut Client, bs: &[Arc<DirStore>]) {
    for (i, b) in bs.iter().enumerate() {
        c.attach(
            i as u64 + 1,
            &format!("r{i}"),
            &format!("h{i}"),
            &format!("b{i}"),
            b.clone(),
        );
    }
}

// every stripe record parses and is signed; every piece a record names, if
// present, matches its fingerprint
fn check_boxes(bs: &[Arc<DirStore>], owner: &commonty_storage::keys::Signers) {
    for b in bs {
        for name in b.list("stripes/").unwrap() {
            assert!(parse_stripe_name(&name).is_some());
            let st = Stripe::decode(&b.get(&name).unwrap()).expect("stripe record readable");
            assert!(st.valid(owner));
            for b2 in bs {
                for i in 0..st.n() {
                    let pn = piece_name(&st.bundle, st.k, st.m, i);
                    if let Ok(file) = b2.get(&pn) {
                        piece::verify(&file, &st.fingerprints[i as usize]).expect("piece intact");
                    }
                }
            }
        }
        assert!(
            b.list("tmp/").unwrap().is_empty(),
            "temp files left after reopening"
        );
    }
}

fn read_back(dir: &Path, keys: &Keys, bs: &[Arc<DirStore>], name: &str) -> Vec<u8> {
    let mut r =
        Client::create(&dir.join(format!("reader-{name}")), "reader", keys.clone()).unwrap();
    attach(&mut r, bs);
    r.sync().unwrap();
    r.get(name).unwrap()
}

// one run crashing after `steps` write steps; true if it crashed
fn crash_run(steps: u64) -> bool {
    let tmp = TempDir::new().unwrap();
    let faults = Arc::new(Faults::default());
    let bs = boxes(tmp.path(), Some(&faults));
    let dev = tmp.path().join("dev");
    let (mut c, _) = init_client(&dev, "laptop");
    attach(&mut c, &bs);
    c.faults = Some(faults.clone());
    let old = data(300_000, 1);
    c.put("old", &old).unwrap();
    c.sync().unwrap();
    let keys = root(&c);
    let signers = c.signers();

    let new = data(700_000, 2);
    faults.crash_after(steps);
    let result = c
        .put("new", &new)
        .and_then(|_| c.flush().map(|_| ()))
        .and_then(|_| c.sync().map(|_| ()));
    let crashed = faults.crashed();
    if std::env::var("CRASH_DEBUG").is_ok() {
        eprintln!(
            "steps {steps}: crashed {crashed} result {result:?} total {}",
            faults.steps.load(std::sync::atomic::Ordering::SeqCst)
        );
    }
    // publishing is best effort and may swallow a crash; nothing else may
    assert!(
        result.is_ok() || crashed,
        "an error without a crash: {result:?}"
    );
    drop(c);

    // the machine comes back: boxes and the device reopened from disk
    faults.disarm();
    let bs = boxes(tmp.path(), None);
    check_boxes(&bs, &signers);
    let mut c = Client::open(&dev).unwrap();
    attach(&mut c, &bs);
    assert_eq!(c.get("old").unwrap(), old);
    if c.list().iter().all(|l| l.name != "new") {
        c.put("new", &new).unwrap();
    }
    c.sync().unwrap();
    assert_eq!(c.get("new").unwrap(), new);
    check_boxes(&bs, &signers);
    assert_eq!(read_back(tmp.path(), &keys, &bs, "new"), new);
    assert_eq!(read_back(tmp.path(), &keys, &bs, "old"), old);
    crashed
}

#[test]
fn a_crash_at_any_write_step_corrupts_nothing() {
    let mut steps = 0;
    while crash_run(steps) {
        steps += 1;
        assert!(steps < 500, "the save never finished");
    }
    // the clean run went through every step a crash was tried at
    assert!(
        steps > 30,
        "only {steps} write steps: the faults are not wired in"
    );
}

#[test]
fn faults_count_every_step() {
    let tmp = TempDir::new().unwrap();
    let faults = Arc::new(Faults::default());
    let bs = boxes(tmp.path(), Some(&faults));
    bs[0].put("a/b", b"xyz").unwrap();
    assert_eq!(faults.steps.load(Ordering::SeqCst), 6);
    faults.crash_after(3);
    assert!(bs[0].put("a/c", b"xyz").is_err());
    assert!(bs[0].get("a/b").is_err(), "a crashed box answers nothing");
    faults.disarm();
    let reopened = DirStore::open(&tmp.path().join("box0")).unwrap();
    assert_eq!(reopened.get("a/b").unwrap(), b"xyz");
    assert!(!reopened.exists("a/c").unwrap());
    assert!(reopened.list("tmp/").unwrap().is_empty());
}

// The index log: a crash at each step of appending one save's record, and a
// record torn off at every byte, never lose an earlier save or corrupt the index.
#[test]
fn a_crash_mid_append_loses_nothing_saved_before() {
    for steps in 0..4 {
        let tmp = TempDir::new().unwrap();
        let dev = tmp.path().join("dev");
        let faults = Arc::new(Faults::default());
        let (mut c, _) = init_client(&dev, "laptop");
        c.faults = Some(faults.clone());
        for i in 0..5 {
            c.put(&format!("before{i}"), format!("saved {i}").as_bytes())
                .unwrap();
        }
        faults.crash_after(steps);
        let r = c.put("during", b"the save that crashes");
        assert_eq!(r.is_err(), faults.crashed());
        drop(c);
        faults.disarm();
        let mut c = Client::open(&dev).unwrap();
        for i in 0..5 {
            assert_eq!(
                c.get(&format!("before{i}")).unwrap(),
                format!("saved {i}").as_bytes()
            );
        }
        match c.get("during") {
            Ok(b) => assert_eq!(b, b"the save that crashes"),
            Err(_) => assert!(r.is_err(), "a save reported done is missing"),
        }
        c.put("after", b"later").unwrap();
        let c = Client::open(&dev).unwrap();
        assert_eq!(c.get("after").unwrap(), b"later");
    }
}

#[test]
fn a_torn_log_record_is_dropped_whole() {
    let tmp = TempDir::new().unwrap();
    let dev = tmp.path().join("dev");
    let (mut c, _) = init_client(&dev, "laptop");
    c.put("first", b"one").unwrap();
    let before = std::fs::metadata(dev.join("log")).unwrap().len();
    c.put("second", b"two").unwrap();
    drop(c);
    let full = std::fs::read(dev.join("log")).unwrap();
    assert!(
        full.len() as u64 > before,
        "the second save went to the log"
    );
    assert_eq!(Client::open(&dev).unwrap().get("second").unwrap(), b"two");
    for cut in before as usize..full.len() {
        std::fs::write(dev.join("log"), &full[..cut]).unwrap();
        let c = Client::open(&dev).unwrap();
        assert_eq!(c.get("first").unwrap(), b"one");
        assert!(c.get("second").is_err(), "cut at {cut} kept a torn record");
        assert_eq!(std::fs::metadata(dev.join("log")).unwrap().len(), before);
    }
}
