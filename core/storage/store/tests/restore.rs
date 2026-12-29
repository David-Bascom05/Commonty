//! The restore test (src/restore.rs): each fault put in on purpose is found
//! and named, a sound account passes, and nothing on a box changes.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::restore::{restore, Amount, Ask, Fault, Outcome, Places, Report, Stop, Unproven, SENDING};
use commonty_storage::stripe::{piece_name, Stripe};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

struct World {
    dir: TempDir,
    c: Client,
    keys: Keys,
    boxes: Vec<Arc<MemStore>>,
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{}", i % 3), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

// four boxes, three files, one of them saved twice, all sent
fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, key) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<_> = (0..4).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    c.put("secret-name/a.txt", b"first").unwrap();
    c.flush().unwrap();
    c.clock = Some(1_000_100);
    c.put("secret-name/a.txt", b"second").unwrap();
    c.flush().unwrap();
    c.put("big.bin", &data(9_000_000, 1)).unwrap();
    c.put("empty", b"").unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    World { dir, c, keys: Keys::from_recovery(&key).unwrap(), boxes }
}

impl World {
    fn places(&self) -> Places {
        self.boxes.iter().enumerate().map(|(i, b)| (100 + i as u64, b.clone() as Arc<dyn PieceStore>)).collect()
    }

    fn ask(&self, amount: Amount) -> Result<Report, Stop> {
        self.with(&self.keys, amount, BTreeMap::new())
    }

    fn with(&self, key: &Keys, amount: Amount, known: BTreeMap<u64, u64>) -> Result<Report, Stop> {
        restore(&Ask { key, account: None, places: &self.places(), known, amount, now: self.c.clock.unwrap() })
    }

    fn all(&self) -> Report {
        self.ask(Amount::Everything).unwrap()
    }

    // the bundle big.bin is in, alone
    fn bundle(&self) -> Stripe {
        let v = self.c.cat.index.versions.iter().find(|v| v.path == b"big.bin").unwrap();
        let chunk = self.c.cat.manifests.get(&v.content).unwrap()[0].id;
        let id = self.c.cat.chunks.get(&chunk).unwrap().bundle;
        self.c.cat.bundles.get(&id).unwrap().stripe.clone().unwrap()
    }

    // a piece of it: its name, its place and its box
    fn piece(&self, i: usize) -> (String, u64, &Arc<MemStore>) {
        let s = self.bundle();
        let place = s.holders.iter().find(|h| h.piece == i as u64).unwrap().place;
        (piece_name(&s.bundle, s.k, s.m, i as u32), place, &self.boxes[place as usize - 100])
    }

    fn catalog(&self) -> String {
        format!("index/{:016x}", self.c.cat.device)
    }

    fn held(&self) -> Vec<BTreeMap<String, Vec<u8>>> {
        self.boxes
            .iter()
            .map(|b| {
                let dirs = ["account", "index/", "pieces/", "stripes/", "keep/", "receipts/", "recovery/", "ids/", "inbox/"];
                let names = dirs.iter().flat_map(|d| if *d == "account" { vec!["account".into()] } else { b.list(d).unwrap_or_default() });
                names.map(|n| (n.clone(), b.get(&n).unwrap())).collect()
            })
            .collect()
    }
}

#[test]
fn a_sound_account_comes_back_whole_and_untouched() {
    let w = world();
    let before = w.held();
    let r = w.all();
    assert_eq!(r.faults, vec![], "{:?}", r.lines());
    assert_eq!((r.outcome(), r.files, r.restored, r.older, r.older_restored), (Outcome::Good, 3, 3, 1, 1));
    assert_eq!((r.not_read, r.not_whole, r.again), (0, 0, false));
    assert_eq!(r.restored_bytes, 9_000_006);
    assert!(r.unproven().contains(&Unproven::HomeLoss));
    assert_eq!(w.held(), before);
    // the next test's floor
    assert_eq!(r.devices, BTreeMap::from([(w.c.cat.device, w.c.cat.seq)]));
    let again = w.with(&w.keys, Amount::Everything, r.devices.clone()).unwrap();
    assert_eq!(again.outcome(), Outcome::Good);
}

#[test]
fn a_missing_piece_is_named_though_the_files_come_back() {
    let w = world();
    let n = w.bundle().n();
    // each one, the spare too
    for i in 0..n as usize {
        let (name, place, at) = w.piece(i);
        let held = at.get(&name).unwrap();
        at.delete(&name).unwrap();
        let r = w.all();
        assert_eq!(r.faults, vec![Fault::MissingPieces { place, pieces: 1 }]);
        assert_eq!((r.outcome(), r.restored), (Outcome::Weakened, 3));
        at.put(&name, &held).unwrap();
    }
    // moved to another box by repair: not missing
    let (name, place, at) = w.piece(0);
    let held = at.get(&name).unwrap();
    let to = w.boxes.iter().enumerate().find(|(i, b)| *i as u64 + 100 != place && !b.exists(&name).unwrap()).unwrap().1;
    to.put(&name, &held).unwrap();
    at.delete(&name).unwrap();
    assert_eq!(w.all().outcome(), Outcome::Good);
}

#[test]
fn an_altered_piece_is_named_and_too_many_fail_the_file() {
    let w = world();
    let s = w.bundle();
    let (name, place, at) = w.piece(0);
    let end = at.get(&name).unwrap().len() - 1;
    assert!(at.tamper(&name, end));
    let r = w.all();
    assert_eq!(r.faults, vec![Fault::AlteredPieces { place, pieces: 1 }]);
    assert_eq!(r.outcome(), Outcome::Weakened);
    // one more than the spares
    for i in 1..=s.m as usize {
        let (name, _, at) = w.piece(i);
        let end = at.get(&name).unwrap().len() - 1;
        assert!(at.tamper(&name, end));
    }
    let r = w.all();
    assert_eq!(r.outcome(), Outcome::Failed);
    assert_eq!((r.restored, r.failed.len(), r.failed[0].0.as_str()), (2, 1, "big.bin"));
}

#[test]
fn a_wrong_key_opens_nothing() {
    let w = world();
    let other = Keys::generate().unwrap();
    assert_eq!(w.with(&other, Amount::Everything, BTreeMap::new()), Err(Stop::WrongKey));
    // the account named, and still not its key
    let ask = Ask { key: &other, account: Some(w.keys.owner()), places: &w.places(), known: BTreeMap::new(), amount: Amount::Everything, now: 1_000_200 };
    assert!(matches!(restore(&ask), Err(Stop::WrongKey | Stop::KeyReplaced)));
}

#[test]
fn a_replaced_key_is_told_from_a_wrong_one_and_the_new_one_restores() {
    let mut w = world();
    let new = Keys::generate().unwrap();
    w.c.hand_over(&w.keys, &new, false).unwrap();
    w.c.sync().unwrap();
    assert_eq!(w.ask(Amount::Everything), Err(Stop::KeyReplaced));
    let ask = Ask { key: &new, account: Some(w.keys.owner()), places: &w.places(), known: BTreeMap::new(), amount: Amount::Everything, now: 1_000_200 };
    let r = restore(&ask).unwrap();
    assert_eq!(r.outcome(), Outcome::Good, "{:?}", r.lines());
}

#[test]
fn a_box_that_does_not_answer_is_named_and_not_waited_for() {
    let w = world();
    w.boxes[2].offline.store(true, Ordering::SeqCst);
    let r = w.all();
    assert_eq!(r.faults, vec![Fault::Silent { place: 102 }]);
    assert_eq!(r.outcome(), Outcome::Weakened);
    for b in &w.boxes {
        b.offline.store(true, Ordering::SeqCst);
    }
    assert_eq!(w.ask(Amount::Everything), Err(Stop::NoBoxAnswered));
}

#[test]
fn a_box_the_test_was_not_given_is_a_fault() {
    let w = world();
    let (_, place, _) = w.piece(0);
    let mut places = w.places();
    places.remove(&place);
    let r = restore(&Ask { key: &w.keys, account: None, places: &places, known: BTreeMap::new(), amount: Amount::Everything, now: 1_000_200 }).unwrap();
    assert!(r.faults.contains(&Fault::Silent { place }), "{:?}", r.faults);
}

#[test]
fn an_old_catalog_is_named_on_one_box_and_on_all() {
    let mut w = world();
    let device = w.c.cat.device;
    let olds: Vec<_> = w.boxes.iter().map(|b| b.get(&w.catalog()).unwrap()).collect();
    let marks: Vec<_> = w.boxes.iter().map(|b| b.list("index/").unwrap()).collect();
    w.c.clock = Some(1_000_200);
    w.c.put("later", b"later").unwrap();
    w.c.flush().unwrap();
    w.c.sync().unwrap();
    let seq = w.c.cat.seq;
    assert_eq!(w.all().outcome(), Outcome::Good);
    // one box went back
    w.boxes[1].put(&w.catalog(), &olds[1]).unwrap();
    let r = w.all();
    assert_eq!(r.faults, vec![Fault::OldCatalog { place: 101, device }]);
    assert_eq!((r.outcome(), r.restored), (Outcome::Weakened, 4));
    // every box did, marks and all: only who knows better can tell
    for ((b, old), marks) in w.boxes.iter().zip(&olds).zip(&marks) {
        for n in b.list("index/").unwrap() {
            b.delete(&n).unwrap();
        }
        for n in marks {
            b.put(n, b"1").unwrap();
        }
        b.put(&w.catalog(), old).unwrap();
    }
    let r = w.all();
    assert_eq!((r.outcome(), r.restored), (Outcome::Good, 3));
    assert!(r.unproven().contains(&Unproven::HiddenByAll));
    let r = w.with(&w.keys, Amount::Everything, BTreeMap::from([(device, seq)])).unwrap();
    assert_eq!(r.faults, vec![Fault::OldCatalogEverywhere { device }]);
}

#[test]
fn an_old_catalog_everywhere_is_told_by_another_device() {
    let mut w = world();
    let olds: Vec<_> = w.boxes.iter().map(|b| b.get(&w.catalog()).unwrap()).collect();
    w.c.clock = Some(1_000_200);
    w.c.put("later", b"later").unwrap();
    w.c.flush().unwrap();
    w.c.sync().unwrap();
    let mut other = Client::create(&w.dir.path().join("other"), "phone", w.keys.clone()).unwrap();
    other.clock = w.c.clock;
    attach(&mut other, &w.boxes);
    other.sync().unwrap();
    assert_eq!(w.all().outcome(), Outcome::Good);
    for (b, old) in w.boxes.iter().zip(&olds) {
        b.put(&w.catalog(), old).unwrap();
    }
    let r = w.all();
    assert!(r.faults.contains(&Fault::OldCatalogEverywhere { device: w.c.cat.device }), "{:?}", r.faults);
}

#[test]
fn altered_and_lost_records_are_named() {
    let w = world();
    let device = w.c.cat.device;
    assert!(w.boxes[0].tamper(&w.catalog(), 60));
    assert!(w.boxes[1].tamper("account", 40));
    let r = w.all();
    assert_eq!(r.faults, vec![Fault::AlteredAccount { place: 101 }, Fault::AlteredCatalog { place: 100, device }]);
    assert_eq!((r.outcome(), r.restored), (Outcome::Weakened, 3));
    for b in &w.boxes {
        for n in b.list("index/").unwrap() {
            b.delete(&n).unwrap();
        }
    }
    let r = w.all();
    assert!(r.faults.contains(&Fault::NoCatalog { device }));
    assert_eq!(r.outcome(), Outcome::Nothing);
}

#[test]
fn a_file_not_sent_yet_is_counted_apart() {
    let mut w = world();
    for b in &w.boxes {
        b.fail_puts.store(true, Ordering::SeqCst);
    }
    w.c.clock = Some(1_000_300);
    w.c.put("waiting", &data(100_000, 5)).unwrap();
    let _ = w.c.flush();
    for b in &w.boxes {
        b.fail_puts.store(false, Ordering::SeqCst);
    }
    // what the boxes are told of before the pieces are there
    let sealed = {
        let (mut cat, name) = ((*w.c.cat).clone(), w.catalog());
        cat.snapshot += 1;
        let key = w.c.ring().current().1.index;
        commonty_storage::crypto::seal(&key, name.as_bytes(), &cat.encode(true)).unwrap()
    };
    for b in &w.boxes {
        for n in b.list("index/").unwrap() {
            b.delete(&n).unwrap();
        }
        b.put(&w.catalog(), &sealed).unwrap();
    }
    let r = w.all();
    assert_eq!((r.files, r.restored, r.not_whole, r.not_whole_since), (4, 3, 1, 1_000_300));
    assert!(r.unproven().contains(&Unproven::NotWhole { files: 1, oldest: 1_000_300 }));
}

#[test]
fn a_sample_keeps_to_its_bytes_and_moves_with_its_seed() {
    let mut w = world();
    for i in 0..6u64 {
        w.c.put(&format!("f{i}"), &data(17_000_000 + i as usize, 10 + i)).unwrap();
        w.c.flush().unwrap();
    }
    w.c.sync().unwrap();
    let all = w.all();
    assert_eq!(all.outcome(), Outcome::Good, "{:?}", all.lines());
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..5 {
        let r = w.ask(Amount::Sample { bytes: 60_000_000, seed }).unwrap();
        assert_eq!(r.outcome(), Outcome::Good);
        assert!(r.read_bytes < 65_000_000, "{}", r.read_bytes);
        assert_eq!(r.restored + r.not_read, r.files);
        seen.insert(r.restored_bytes);
    }
    assert!(seen.len() > 1, "every seed drew the same");
    // too little for any file: one all the same
    let r = w.ask(Amount::Sample { bytes: 1, seed: 0 }).unwrap();
    assert!(r.restored >= 1);
    assert!(all.requests > r.requests);
}

#[test]
fn nothing_printed_names_a_file_a_device_or_a_key() {
    let w = world();
    for b in &w.boxes {
        for n in b.list("pieces/").unwrap() {
            b.delete(&n).unwrap();
        }
    }
    let r = w.all();
    assert_eq!(r.outcome(), Outcome::Failed);
    assert!(r.failed.iter().any(|f| f.0 == "secret-name/a.txt"));
    let lines = r.lines().join("\n");
    for said in [format!("{r:?}"), lines.clone()] {
        assert!(!said.contains("secret-name") && !said.contains("big.bin"), "{said}");
        assert!(!said.contains(&w.keys.recovery_key()));
    }
    assert!(!lines.contains("laptop") && !lines.contains(&w.c.cat.device.to_string()));
    assert!(lines.contains("FAILED") && lines.contains("not proved: that the files outlive the loss of a home"), "{lines}");
}

impl World {
    // this catalog on every box in place of the one there, with no mark
    fn tell(&self, mut cat: commonty_storage::catalog::Catalog) -> Vec<u8> {
        cat.snapshot += 1;
        let name = self.catalog();
        commonty_storage::crypto::seal(&self.c.ring().current().1.index, name.as_bytes(), &cat.encode(true)).unwrap()
    }
}

fn put_catalog(boxes: &[Arc<MemStore>], name: &str, sealed: &[u8]) {
    for b in boxes {
        for n in b.list("index/").unwrap() {
            b.delete(&n).unwrap();
        }
        b.put(name, sealed).unwrap();
    }
}

// a spare that is whole by its record and was made wrong rebuilds nothing
#[test]
fn a_spare_that_gives_other_bytes_is_named() {
    let w = world();
    let mut cat = (*w.c.cat).clone();
    let id = w.bundle().bundle;
    let s = cat.bundles.get_mut(&id).unwrap().stripe.as_mut().unwrap();
    let spare = s.k;
    let place = s.holders.iter().find(|h| h.piece == spare as u64).unwrap().place;
    let (file, print) = commonty_storage::piece::make(&id, spare, s.k, s.m, &data(s.piece_len as usize, 77));
    s.fingerprints[spare as usize] = print;
    w.boxes[place as usize - 100].put(&piece_name(&id, s.k, s.m, spare), &file).unwrap();
    put_catalog(&w.boxes, &w.catalog(), &w.tell(cat));
    let r = w.all();
    assert_eq!(r.faults, vec![Fault::WrongSpares { bundles: 1 }]);
    assert_eq!((r.outcome(), r.restored), (Outcome::Weakened, 3));
}

// a box where something happens as the first piece is asked for
type Then = Box<dyn FnOnce() + Send>;
struct Meanwhile(Arc<MemStore>, Arc<std::sync::Mutex<Option<Then>>>);

impl PieceStore for Meanwhile {
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> {
        if n.starts_with("pieces/") {
            if let Some(then) = self.1.lock().unwrap().take() {
                then();
            }
        }
        self.0.get(n)
    }
    fn put(&self, _: &str, _: &[u8]) -> std::io::Result<()> { panic!("the restore test wrote") }
    fn delete(&self, _: &str) -> std::io::Result<()> { panic!("the restore test deleted") }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> std::io::Result<Vec<String>> { self.0.list_page(p, a, l) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { self.0.takes_checkpoints() }
    commonty_storage::no_retention!();
}

#[test]
fn a_device_writing_meanwhile_is_no_fault_and_a_loss_still_is() {
    // `told`: whether the catalogs say what happened to the file
    for told in [true, false] {
        let w = world();
        let bundle = w.bundle().bundle;
        let mut cat = (*w.c.cat).clone();
        cat.index.versions.retain(|v| v.path != b"big.bin");
        let (boxes, name, sealed) = (w.boxes.clone(), w.catalog(), w.tell(cat));
        let then: Then = Box::new(move || {
            for b in &boxes {
                for n in b.list("pieces/").unwrap().iter().filter(|n| n.contains(&commonty_storage::stripe::hex(&bundle))) {
                    b.delete(n).unwrap();
                }
            }
            if told {
                put_catalog(&boxes, &name, &sealed);
            }
        });
        let then = Arc::new(std::sync::Mutex::new(Some(then)));
        let places: Places = w.boxes.iter().enumerate().map(|(i, b)| (100 + i as u64, Arc::new(Meanwhile(b.clone(), then.clone())) as Arc<dyn PieceStore>)).collect();
        let r = restore(&Ask { key: &w.keys, account: None, places: &places, known: BTreeMap::new(), amount: Amount::Everything, now: 1_000_200 }).unwrap();
        let expect = if told { (Outcome::Good, true, 2) } else { (Outcome::Failed, false, 2) };
        assert_eq!((r.outcome(), r.again, r.restored), expect, "{:?}", r.lines());
    }
}

// A cleanup that took a file's records with it looks like a file not sent yet
#[test]
fn a_file_whose_records_are_gone_is_never_good_after_a_day() {
    let mut w = world();
    let mut cat = (*w.c.cat).clone();
    let id = w.bundle().bundle;
    cat.chunks.retain(|_, l| l.bundle != id);
    cat.bundles.remove(&id);
    put_catalog(&w.boxes, &w.catalog(), &w.tell(cat));
    // just saved: said, and no fault yet
    let r = w.all();
    assert_eq!((r.outcome(), r.files, r.restored, r.not_whole, r.lost), (Outcome::Good, 3, 2, 1, 0));
    assert!(r.lines().iter().any(|l| l == "not proved: 1 files or older versions not whole on the boxes"), "{:?}", r.lines());
    // a day on; or saved by a clock a day ahead
    for at in [1_000_100 + SENDING + 1, 1_000_100 - SENDING - 1] {
        w.c.clock = Some(at);
        for amount in [Amount::Everything, Amount::Sample { bytes: 1, seed: 0 }] {
            let r = w.ask(amount).unwrap();
            assert_eq!((r.outcome(), r.lost, r.not_whole), (Outcome::Failed, 1, 0));
            assert_eq!(r.failed[0].0, "big.bin");
            assert!(r.lines().iter().any(|l| l.contains("not whole on the boxes") && l.starts_with("FAULT")), "{:?}", r.lines());
        }
    }
}

#[test]
fn a_box_that_lost_a_catalog_is_named_while_another_has_it() {
    let w = world();
    let device = w.c.cat.device;
    for n in w.boxes[2].list("index/").unwrap() {
        w.boxes[2].delete(&n).unwrap();
    }
    let r = w.all();
    assert_eq!(r.faults, vec![Fault::LostCatalog { place: 102, device }]);
    assert_eq!((r.outcome(), r.restored), (Outcome::Weakened, 3));
}

// a box added since the device last wrote, and a box's second disk, which
// devices do not write to
#[test]
fn a_place_a_device_never_wrote_to_lacks_nothing() {
    let w = world();
    let (new, disk) = (Arc::new(MemStore::new(1 << 40)), Arc::new(MemStore::new(1 << 40)));
    new.put("account", &w.boxes[0].get("account").unwrap()).unwrap();
    let mut places = w.places();
    places.insert(900, new);
    places.insert(commonty_storage_core::disks::disk_place(100, 1), disk);
    let r = restore(&Ask { key: &w.keys, account: None, places: &places, known: BTreeMap::new(), amount: Amount::Everything, now: 1_000_200 }).unwrap();
    assert_eq!((r.outcome(), r.faults), (Outcome::Good, vec![]));
}

#[test]
fn a_version_deleted_for_good_is_counted_nowhere() {
    let mut w = world();
    let old = w.c.cat.index.versions.iter().find(|v| v.path == b"secret-name/a.txt" && v.time == 1_000_000).unwrap().clone();
    let mut cat = (*w.c.cat).clone();
    cat.index.forget(&[old.id]);
    // its bytes there still, and gone
    put_catalog(&w.boxes, &w.catalog(), &w.tell(cat.clone()));
    let r = w.all();
    assert_eq!((r.outcome(), r.files, r.older, r.not_whole), (Outcome::Good, 3, 0, 0));
    cat.manifests.remove(&old.content);
    put_catalog(&w.boxes, &w.catalog(), &w.tell(cat));
    w.c.clock = Some(1_000_100 + 2 * SENDING);
    let r = w.all();
    assert_eq!((r.outcome(), r.files, r.older, r.not_whole, r.lost), (Outcome::Good, 3, 0, 0, 0));
}

// The app takes in no catalog of a device taken off the account or retired by
// hand: nor does the test, whatever state that catalog is in
#[test]
fn a_retired_device_s_catalog_counts_for_nothing() {
    for revoked in [true, false] {
        let mut w = world();
        let mut phone = Client::create(&w.dir.path().join("phone"), "phone", w.keys.clone()).unwrap();
        phone.clock = w.c.clock;
        attach(&mut phone, &w.boxes);
        phone.sync().unwrap();
        w.c.sync().unwrap();
        assert_eq!(w.all().outcome(), Outcome::Good);
        let device = phone.cat.device;
        // saved there, and never taken in by the laptop
        phone.put("phones-own", b"last").unwrap();
        phone.flush().unwrap();
        let name = format!("index/{device:016x}");
        let last = commonty_storage::crypto::seal(&phone.ring().current().1.index, name.as_bytes(), &phone.cat.encode(true)).unwrap();
        let before = w.boxes[1].get(&name).unwrap();
        w.boxes[1].put(&name, &last).unwrap();
        assert_eq!(w.all().files, 4);
        // revoking takes in what is there: this one comes after
        w.boxes[1].put(&name, &before).unwrap();
        if revoked {
            w.c.revoke("phone").unwrap();
        } else {
            w.c.retire("phone").unwrap();
        }
        w.c.sync().unwrap();
        // newer on one box, unreadable on another, on the others older or gone
        w.boxes[1].put(&name, &last).unwrap();
        w.boxes[2].put(&name, b"no catalog").unwrap();
        let _ = w.boxes[3].delete(&name);
        let r = w.all();
        assert_eq!((r.outcome(), r.files), (Outcome::Good, 3), "revoked: {revoked}, {:?}", r.lines());
        assert!(!r.devices.contains_key(&device));
    }
}
