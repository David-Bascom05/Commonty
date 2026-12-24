// A machine stopping at any write step of a save and upload: afterwards
// nothing on a box or the device is corrupt, and saving again completes.
use commonty_storage::boxes::{DirStore, Faults, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::piece;
use commonty_storage::stripe::{parse_stripe_name, piece_name, Stripe};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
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

fn attach<T:PieceStore+'static>(c: &mut Client, bs: &[Arc<T>]) {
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
    // most of a run is waiting for the disk's flushes: runs go side by side,
    // each with its own folders, until one goes through without a crash
    let (next, whole) = (AtomicU64::new(0), AtomicU64::new(u64::MAX));
    std::thread::scope(|s| {
        for _ in 0..16 {
            s.spawn(|| loop {
                let step = next.fetch_add(1, Ordering::SeqCst);
                if step > whole.load(Ordering::SeqCst) {
                    return;
                }
                assert!(step < 500, "the save never finished");
                if !crash_run(step) {
                    whole.fetch_min(step, Ordering::SeqCst);
                }
            });
        }
    });
    let steps = whole.into_inner();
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
    // Payload + name mapping + retained reference + live alias publication;
    // without home-loss protection the value alone
    assert_eq!(faults.steps.load(Ordering::SeqCst), if commonty_storage::protection::ON { 17 } else { 6 });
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

// A save flushes the catalog alone and begins the log after it unflushed:
// a crash at each step of a save and the save after it, and every state the
// unflushed log can be found in (the old one, none, empty, its new header
// cut anywhere), loses nothing a save or commit reported done.
#[test]
fn a_save_flushes_once_and_loses_nothing_at_any_step() {
    let mut steps = 0;
    loop {
        let tmp = TempDir::new().unwrap();
        let dev = tmp.path().join("dev");
        let faults = Arc::new(Faults::default());
        let (mut c, _) = init_client(&dev, "laptop");
        c.faults = Some(faults.clone());
        c.put("before", b"saved").unwrap();
        faults.crash_after(steps);
        let saved = c.save();
        let during = c.put("during", b"committed after the save");
        let crashed = faults.crashed();
        drop(c);
        faults.disarm();
        let mut c = Client::open(&dev).unwrap();
        assert_eq!(c.get("before").unwrap(), b"saved", "crash after {steps} steps");
        match c.get("during") {
            Ok(b) => assert_eq!(b, b"committed after the save"),
            Err(_) => assert!(during.is_err(), "a commit reported done is missing (crash after {steps})"),
        }
        c.put("after", b"later").unwrap();
        assert_eq!(Client::open(&dev).unwrap().get("after").unwrap(), b"later");
        if !crashed {
            assert!(saved.is_ok() && during.is_ok());
            break;
        }
        steps += 1;
        assert!(steps < 100, "the save never finished");
    }
    assert!(steps >= 9, "only {steps} write steps: the save's are not counted");

    let tmp = TempDir::new().unwrap();
    let dev = tmp.path().join("dev");
    let (mut c, _) = init_client(&dev, "laptop");
    c.put("one", b"first").unwrap();
    c.put("two", b"second").unwrap();
    let old = std::fs::read(dev.join("log")).unwrap();
    c.save().unwrap();
    drop(c);
    let head = std::fs::read(dev.join("log")).unwrap();
    let catalog = std::fs::read(dev.join("catalog")).unwrap();
    let mut states: Vec<Option<Vec<u8>>> = vec![None, Some(old)];
    states.extend((0..=head.len()).map(|cut| Some(head[..cut].to_vec())));
    for state in states {
        std::fs::write(dev.join("catalog"), &catalog).unwrap();
        match &state {
            Some(b) => std::fs::write(dev.join("log"), b).unwrap(),
            None => {
                let _ = std::fs::remove_file(dev.join("log"));
            }
        }
        let mut c = Client::open(&dev).unwrap();
        assert_eq!(c.get("one").unwrap(), b"first", "log found as {state:?}");
        assert_eq!(c.get("two").unwrap(), b"second", "log found as {state:?}");
        c.put("three", b"third").unwrap();
        let c = Client::open(&dev).unwrap();
        assert_eq!(c.get("three").unwrap(), b"third", "log found as {state:?}");
    }
}

// Health records, catalog marks and all other values now pass through
// durable capture-on-write.
#[test]
fn a_box_flushes_all_captured_values_including_health_and_marks() {
    let tmp = TempDir::new().unwrap();
    let b = DirStore::create(&tmp.path().join("box")).unwrap();
    for name in ["health", "o/ab/health", "index/0123456789abcdef.k3y", "o/ab/index/0123456789abcdef.k3y"] {
        b.put(name, b"1").unwrap();
        assert_eq!(b.get(name).unwrap(), b"1");
    }
    assert!(commonty_storage::boxes::flushes("index/0123456789abcdef"));
    assert!(commonty_storage::boxes::flushes("o/ab/index/0123456789abcdef"));
    assert!(commonty_storage::boxes::flushes("index/xyz.k3y"));
    assert!(commonty_storage::boxes::flushes("pieces/ab/health.0"));
    assert!(commonty_storage::boxes::flushes("o/ab/health"));
    assert!(commonty_storage::boxes::flushes("o/ab/index/0123456789abcdef.k3y"));
}

// A sync that took in nothing but the times places answered writes no
// catalog; one that took in something saves it before telling anyone
#[test]
fn a_sync_with_nothing_new_writes_no_catalog() {
    let tmp = TempDir::new().unwrap();
    let bs:Vec<_>=(0..3).map(|_|Arc::new(commonty_storage::boxes::MemStore::retaining(256<<20))).collect();
    let dev = tmp.path().join("dev");
    let (mut c, _) = init_client(&dev, "laptop");
    attach(&mut c, &bs);
    c.put("one", b"first").unwrap();
    c.sync().unwrap();
    c.sync().unwrap();
    let before = std::fs::read(dev.join("catalog")).unwrap();
    c.sync().unwrap();
    assert_eq!(std::fs::read(dev.join("catalog")).unwrap(), before, "a quiet sync saved");
    // another device's change taken in is saved
    let keys = root(&c);
    let mut other = Client::create(&tmp.path().join("other"), "phone", keys).unwrap();
    attach(&mut other, &bs);
    other.sync().unwrap();
    other.put("two", b"second").unwrap();
    other.sync().unwrap();
    c.sync().unwrap();
    assert_ne!(std::fs::read(dev.join("catalog")).unwrap(), before, "what a sync took in was not saved");
    drop(c);
    let mut c = Client::open(&dev).unwrap();
    attach(&mut c, &bs);
    assert_eq!(c.get("two").unwrap(), b"second");
}

// Every byte of the newest saves is only in the log until the catalog is
// written whole: what happens to that file is what happens to them.
fn three_saves(dev: &std::path::Path) -> Vec<usize> {
    // sealed on the disk, as the app's is
    let keys = commonty_storage::keys::Keys::generate().unwrap();
    let mut c = Client::init_keys_with(dev, "laptop", &keys, held(), commonty_storage::FleetConfig::app(None)).unwrap();
    c.save().unwrap();
    let mut ends = vec![std::fs::metadata(dev.join("log")).unwrap().len() as usize];
    for n in ["one", "two", "three"] {
        c.put(n, n.as_bytes()).unwrap();
        ends.push(std::fs::metadata(dev.join("log")).unwrap().len() as usize);
    }
    ends
}

fn held() -> Arc<dyn commonty_storage::keys::DeviceKey> {
    Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([7; 32]))
}

fn again(dev: &std::path::Path) -> Result<Client, commonty_storage::Error> {
    Client::open_with(dev, held(), commonty_storage::FleetConfig::app(None))
}

fn asides(dev: &std::path::Path) -> Vec<Vec<u8>> {
    let mut found: Vec<_> = std::fs::read_dir(dev).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("log.unreadable-")).collect();
    found.sort();
    found.iter().map(|p| std::fs::read(p).unwrap()).collect()
}

#[test]
fn a_log_that_cannot_be_read_stops_the_opening_and_stays_as_it_is() {
    let tmp = TempDir::new().unwrap();
    let dev = tmp.path().join("dev");
    three_saves(&dev);
    let (log, held, catalog) = (dev.join("log"), dev.join("held"), std::fs::read(dev.join("catalog")).unwrap());
    // there, and not to be read as a file
    std::fs::rename(&log, &held).unwrap();
    std::fs::create_dir(&log).unwrap();
    assert!(again(&dev).is_err());
    assert_eq!(std::fs::read(dev.join("catalog")).unwrap(), catalog, "nothing was written");
    std::fs::remove_dir(&log).unwrap();
    std::fs::rename(&held, &log).unwrap();
    let c = again(&dev).unwrap();
    for n in ["one", "two", "three"] {
        assert_eq!(c.get(n).unwrap(), n.as_bytes());
    }
    assert_eq!(c.damaged_at(), None);
}

#[test]
fn a_damaged_record_takes_no_other_with_it() {
    for at in 0..3 {
        // its length, its hash, its bytes
        for byte in [0, 5, 20, 60] {
            let tmp = TempDir::new().unwrap();
            let dev = tmp.path().join("dev");
            let ends = three_saves(&dev);
            let mut log = std::fs::read(dev.join("log")).unwrap();
            log[ends[at] + byte] ^= 0x55;
            std::fs::write(dev.join("log"), &log).unwrap();
            for opening in 0..2 {
                let c = again(&dev).unwrap();
                for (n, name) in ["one", "two", "three"].iter().enumerate() {
                    assert_eq!(c.get(name).is_ok(), n != at, "{name}, with record {at} damaged at byte {byte}, opening {opening}");
                }
                // the last one may have been cut by a crash: no more is said of it
                let aside = if at == 2 { vec![] } else { vec![log.clone()] };
                assert_eq!(asides(&dev), aside, "the log as it was found is kept once");
                assert_eq!(c.damaged_at().is_some(), at != 2);
            }
            let mut c = again(&dev).unwrap();
            c.put("four", b"four").unwrap();
            assert_eq!(again(&dev).unwrap().get("four").unwrap(), b"four");
        }
    }
}

#[test]
fn a_log_with_a_damaged_head_keeps_every_record() {
    let tmp = TempDir::new().unwrap();
    let dev = tmp.path().join("dev");
    three_saves(&dev);
    let (catalog, whole) = (std::fs::read(dev.join("catalog")).unwrap(), std::fs::read(dev.join("log")).unwrap());
    // each byte of its form and of the catalog it follows, each bit
    for byte in 0..16 {
        for bit in 0..8 {
            let mut log = whole.clone();
            log[byte] ^= 1 << bit;
            std::fs::write(dev.join("catalog"), &catalog).unwrap();
            std::fs::write(dev.join("log"), &log).unwrap();
            let c = again(&dev).unwrap();
            assert!(["one", "two", "three"].iter().all(|n| c.get(n).is_ok()), "byte {byte}, bit {bit}");
            assert!(asides(&dev).contains(&log));
        }
    }
}

// damage is put right in steps: a crash at any of them loses nothing that
// was still there
#[test]
fn a_crash_while_setting_a_damaged_log_aside_loses_nothing_more() {
    let tmp = TempDir::new().unwrap();
    let dev = tmp.path().join("dev");
    let ends = three_saves(&dev);
    let (catalog, mut log) = (std::fs::read(dev.join("catalog")).unwrap(), std::fs::read(dev.join("log")).unwrap());
    log[ends[0] + 60] ^= 1;
    // the copy beside it is there, whole or torn, and the rest is as it was
    for copy in [&log[..], &log[..log.len() / 2], b""] {
        std::fs::write(dev.join("catalog"), &catalog).unwrap();
        std::fs::write(dev.join("log"), &log).unwrap();
        std::fs::write(dev.join("log.unreadable-1"), copy).unwrap();
        let c = again(&dev).unwrap();
        assert!(c.get("two").is_ok() && c.get("three").is_ok());
        assert!(asides(&dev).contains(&log));
    }
}

// the storage command's log is not sealed: a damaged record there is told
// too, and those after it are read when its own length leads to them
#[test]
fn a_plain_log_tells_of_damage_too() {
    for (byte, reads) in [(0, false), (20, true), (60, true)] {
        let tmp = TempDir::new().unwrap();
        let dev = tmp.path().join("dev");
        let (mut c, _) = init_client(&dev, "laptop");
        c.save().unwrap();
        let at = std::fs::metadata(dev.join("log")).unwrap().len() as usize;
        c.put("one", b"one").unwrap();
        c.put("two", b"two").unwrap();
        drop(c);
        let mut log = std::fs::read(dev.join("log")).unwrap();
        log[at + byte] ^= 1;
        std::fs::write(dev.join("log"), &log).unwrap();
        let c = Client::open(&dev).unwrap();
        assert_eq!((c.get("one").is_ok(), c.get("two").is_ok()), (false, reads), "byte {byte}");
        assert_eq!(asides(&dev), vec![log]);
        assert!(c.damaged_at().is_some());
    }
}
