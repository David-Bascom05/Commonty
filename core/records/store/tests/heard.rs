//! What a device asks before it frees something for good: whether all that the
//! others sent is here and was read (records-safety.md, G5). Each doubt alone
//! makes it a no.
use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::{Standing, Withheld};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::sync::Arc;

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");

/// A box that is there, is away, or keeps no records
struct Place(DirStore, AtomicU8);

const AWAY: u8 = 1;
const OLD: u8 = 2;

impl Place {
    fn new(dir: &Path) -> Place {
        Place(DirStore::create_local(dir).unwrap(), AtomicU8::new(0))
    }
    fn there(&self) -> io::Result<&DirStore> {
        match self.1.load(SeqCst) {
            AWAY => Err(io::ErrorKind::TimedOut.into()),
            _ => Ok(&self.0),
        }
    }
}

impl PieceStore for Place {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        match self.there()?.get(name) {
            Ok(held) if held == bytes => Ok(()),
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => self.0.put(name, bytes),
        }
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.there()?.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.there()?.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.there()?.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.there()?.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.there()?.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.0.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        Ok((self.free()?, 0))
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(Vec::new())
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
    fn takes_records(&self) -> io::Result<bool> {
        Ok(self.there().is_ok() && self.1.load(SeqCst) != OLD)
    }
    commonty_storage::no_retention!();
}

fn keys(who: u8, most: u64) -> Keys {
    let mut ring = Ring::default();
    for g in 0..=most {
        ring.gens.insert(g, GenKeys::from_secret([5; 32], &[6 + g as u8; 32]));
    }
    Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal")
}

fn open(dir: &Path, who: u8, most: u64) -> Db {
    Db::open(dir, keys(who, most), Box::new(|_| Standing::Now), Indexes::default()).unwrap()
}

fn add(db: &mut Db, text: &str) {
    db.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, A, text);
    })
    .unwrap();
}

fn heard(db: &Db, boxes: &[&dyn PieceStore]) -> bool {
    db.syncer().unwrap().heard(boxes)
}

/// Two devices that have read each other, and their boxes
fn world(d: &Path) -> (Place, Place, Db, Db) {
    let (x, y) = (Place::new(&d.join("x")), Place::new(&d.join("y")));
    let (mut a, mut b) = (open(&d.join("a"), 11, 0), open(&d.join("b"), 12, 0));
    add(&mut a, "from a");
    add(&mut b, "from b");
    for _ in 0..3 {
        a.sync(&[&x, &y]).unwrap();
        b.sync(&[&x, &y]).unwrap();
    }
    (x, y, a, b)
}

#[test]
fn all_was_heard_until_another_device_sends() {
    let d = tempfile::TempDir::new().unwrap();
    let (x, y, mut a, mut b) = world(d.path());
    a.sync(&[&x, &y]).unwrap();
    assert!(heard(&a, &[&x, &y]));
    // what it has not sent itself it knows of
    add(&mut a, "here alone");
    assert!(heard(&a, &[&x, &y]));
    a.sync(&[&x, &y]).unwrap();
    assert!(heard(&a, &[&x, &y]));
    add(&mut b, "later");
    assert!(heard(&a, &[&x, &y]), "no device can know what another has not sent");
    b.sync(&[&x, &y]).unwrap();
    assert!(!heard(&a, &[&x, &y]), "sent, and not read here");
    a.sync(&[&x, &y]).unwrap();
    assert!(heard(&a, &[&x, &y]));
}

/// On one box alone is enough, in any place, and a device that joins counts
#[test]
fn what_one_box_alone_has_is_asked_for() {
    let d = tempfile::TempDir::new().unwrap();
    let (x, y, a, mut b) = world(d.path());
    assert!(heard(&a, &[&x, &y]));
    add(&mut b, "to the second alone");
    x.1.store(AWAY, SeqCst);
    let _ = b.sync(&[&x, &y]);
    x.1.store(0, SeqCst);
    assert!(!heard(&a, &[&x, &y]));
}

#[test]
fn a_device_that_just_joined_is_asked_for() {
    let d = tempfile::TempDir::new().unwrap();
    let (x, y, mut a, _b) = world(d.path());
    let mut c = open(&d.path().join("c"), 13, 0);
    add(&mut c, "from c");
    c.sync(&[&x, &y]).unwrap();
    assert!(!heard(&a, &[&x, &y]));
    a.sync(&[&x, &y]).unwrap();
    assert!(heard(&a, &[&x, &y]));
}

#[test]
fn a_box_that_is_away_or_keeps_no_records_is_a_no() {
    let d = tempfile::TempDir::new().unwrap();
    let (x, y, a, _b) = world(d.path());
    for how in [AWAY, OLD] {
        y.1.store(how, SeqCst);
        assert!(!heard(&a, &[&x, &y]), "{how}");
        y.1.store(0, SeqCst);
        assert!(heard(&a, &[&x, &y]));
    }
    assert!(!heard(&a, &[]), "no box at all");
}

/// It stays a yes once what was read went under a checkpoint, and a checkpoint
/// not taken here is a no
#[test]
fn a_checkpoint_settled_elsewhere() {
    let d = tempfile::TempDir::new().unwrap();
    let (x, y, mut a, mut b) = world(d.path());
    let boxes: [&dyn PieceStore; 2] = [&x, &y];
    a.checkpoint(&boxes).unwrap();
    let mut noes = 0;
    for _ in 0..4 {
        b.sync(&boxes).unwrap();
        noes += u32::from(!heard(&a, &boxes));
        a.sync(&boxes).unwrap();
        assert!(heard(&a, &boxes));
    }
    assert!(a.store().unwrap().replica.settled().is_some());
    assert!(noes > 0, "the other's agreement is a batch of its own");
    add(&mut b, "above it");
    b.sync(&boxes).unwrap();
    assert!(!heard(&a, &boxes));
}

/// What `who` would put next in its own log, `plain` as a newer app writes it
fn put_next(db: &Db, k: &Keys, plain: &[u8], places: &[&Place]) {
    use commonty_records::Seal;
    let log = db.store().unwrap().log();
    let n = db.store().unwrap().replica.applied().get(&log).map_or(0, |h| h.count);
    let sealed = k.seal(&log, n, plain);
    for place in places {
        place.put(&commonty_records_store::envelope::tagged(&k.batch_name(&log, n), &sealed), &sealed).unwrap();
    }
}

/// K1: a batch of a form not known here is a no, and the person is told
#[test]
fn a_change_of_an_unknown_form_is_a_no_and_is_told() {
    let d = tempfile::TempDir::new().unwrap();
    let (x, y, mut a, b) = world(d.path());
    assert_eq!(a.withheld(), None);
    put_next(&b, &keys(12, 0), &[b"CRB9".as_slice(), &[7; 60]].concat(), &[&x, &y]);
    a.sync(&[&x, &y]).unwrap();
    assert!(!heard(&a, &[&x, &y]));
    assert_eq!(a.withheld(), Some(Withheld::Newer));
    assert!(Withheld::Newer.to_string().contains("newer version"));
}

/// Bytes that went bad, and a batch under keys that are yet to come
#[test]
fn a_change_that_does_not_open_is_a_no() {
    let d = tempfile::TempDir::new().unwrap();
    let (x, y, mut a, mut b) = world(d.path());
    drop(b);
    b = open(&d.path().join("b"), 12, 1);
    add(&mut b, "under new keys");
    b.sync(&[&x, &y]).unwrap();
    let _ = a.sync(&[&x, &y]);
    assert!(!heard(&a, &[&x, &y]), "under keys not held here");
    assert_eq!(a.withheld(), None, "it is no newer app");
    drop(a);
    a = open(&d.path().join("a"), 11, 1);
    a.sync(&[&x, &y]).unwrap();
    assert!(heard(&a, &[&x, &y]));

    add(&mut b, "goes bad");
    b.sync(&[&x, &y]).unwrap();
    let dir = keys(12, 1).log_dir(&b.store().unwrap().log());
    for place in [&x, &y] {
        let last = place.list(&dir).unwrap().into_iter().max().unwrap();
        let mut bytes = place.get(&last).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        place.0.delete(&last).unwrap();
        place.0.put(&last, &bytes).unwrap();
    }
    a.sync(&[&x, &y]).unwrap();
    assert!(!heard(&a, &[&x, &y]), "its bytes went bad");
}

/// A change of who may write of a kind not known here: one that may be passed
/// over is still a no
#[test]
fn a_link_of_an_unknown_kind_is_a_no() {
    use commonty_records_store::chain::Change;
    for must in [false, true] {
        let d = tempfile::TempDir::new().unwrap();
        let (x, y, mut a, b) = world(d.path());
        let k = keys(12, 0);
        let (name, mut plain) = {
            let store = b.store().unwrap();
            let link = store.chain().next(Change::Other { kind: 99, said: vec![1] });
            (k.link_name(link.number), link.encode())
        };
        // the byte that says it must be understood stands before kind and length
        let at = plain.len() - 4;
        assert_eq!(plain[at], 0);
        plain[at] = u8::from(must);
        let sealed = k.seal_as(&name, &plain).unwrap();
        x.put(&name, &sealed).unwrap();
        assert!(!heard(&a, &[&x, &y]), "not read yet");
        let synced = a.sync(&[&x, &y]);
        assert_eq!(synced.is_err(), must, "{synced:?}");
        assert!(!heard(&a, &[&x, &y]), "must {must}");
    }
}
