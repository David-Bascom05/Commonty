//! Records through real boxes (docs/design/records.md): two devices sync, a
//! box never changes or loses at once what it holds, sees nothing of it, and a
//! removed device stops counting.
use commonty_records::replica::set;
use commonty_records::{Kind, Limits, Op, Refused};
use commonty_records_store::seal::Keys;
use commonty_records_store::chain::{Change, Chain};
use commonty_records_store::{envelope, Error, Standing, Store};
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::keys::{GenKeys, KeySigner, Ring};
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

struct World {
    rt: Option<tokio::runtime::Runtime>,
    dir: tempfile::TempDir,
    boxes: Vec<(Scoped, PathBuf)>,
}

fn world(boxes: u8) -> World {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let dir = tempfile::TempDir::new().unwrap();
    let owner = key(1);
    let boxes = (0..boxes)
        .map(|i| {
            let root = dir.path().join(format!("box{i}"));
            let disk = Arc::new(DirStore::create_local(&root).unwrap());
            let box_key = key(40 + i);
            let server = Arc::new(PieceServer::new(disk, box_key.clone(), &[KeySigner::public(&owner)], &[], &[], 1 << 30));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let addr = listener.local_addr().unwrap();
            rt.spawn(commonty_storage_net::service::direct_with(listener, server, box_key.clone(), commonty_storage_net::resource::per_server()));
            let remote = RemoteStore::new(box_key.verifying_key().to_bytes(), Arc::new(owner.clone()), vec![Route::Direct(format!("http://{addr}"))]);
            (Scoped::new(Arc::new(remote), &KeySigner::public(&owner)), root.join(owner_prefix(&KeySigner::public(&owner))))
        })
        .collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    World { rt: Some(rt), dir, boxes }
}

// the boxes' connections are not waited for when a test ends
impl Drop for World {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

const DEVICES: [u8; 3] = [11, 12, 13];

impl World {
    fn keys(n: u8) -> Keys {
        let mut ring = Ring::default();
        ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
        Keys::new(Arc::new(ring), Arc::new(key(n)), "personal")
    }

    fn device(&self, name: &str, n: u8) -> Store {
        self.open(name, World::keys(n), &[])
    }

    fn open(&self, name: &str, keys: Keys, gone: &'static [u8]) -> Store {
        let accepts = move |signer: &[u8; 32]| {
            let is = |n: &u8| KeySigner::public(&key(*n)) == *signer;
            match () {
                _ if gone.iter().any(is) => Standing::Before,
                _ if DEVICES.iter().any(is) => Standing::Now,
                _ => Standing::Never,
            }
        };
        Store::open(&self.dir.path().join(name), keys, Box::new(accepts)).unwrap()
    }

    fn all(&self) -> Vec<&dyn PieceStore> {
        self.boxes.iter().map(|b| &b.0 as &dyn PieceStore).collect()
    }
}

const ID: [u8; 16] = [7; 16];

fn title(text: &str) -> Vec<Op> {
    vec![set("mail", ID, "title", Kind::Latest, b"", Some(text.as_bytes()))]
}

fn read(s: &Store) -> Option<String> {
    let cells = s.replica.cells();
    let shown = cells.record("mail", &ID).find(|(k, _)| &*k.field == "title").and_then(|(k, _)| cells.shown(k));
    shown.map(|v| String::from_utf8_lossy(&v.bytes).into_owned())
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.path() {
            p if p.is_dir() => files(&p, out),
            p => out.push(p),
        }
    }
}

#[test]
fn two_devices_meet_through_a_box_that_reads_nothing() {
    let w = world(2);
    let mut a = w.device("a", 11);
    a.sync(&w.all()).unwrap();
    a.write(title("the secret subject"), 1).unwrap();
    a.sync(&w.all()).unwrap();
    let mut b = w.device("b", 12);
    b.sync(&w.all()).unwrap();
    assert_eq!(read(&b).as_deref(), Some("the secret subject"));
    b.write(title("answered"), 2).unwrap();
    b.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();
    assert_eq!(read(&a).as_deref(), Some("answered"));
    // reopened from its own journal, with no box
    drop(a);
    assert_eq!(read(&w.device("a", 11)).as_deref(), Some("answered"));

    let mut held = Vec::new();
    files(w.dir.path(), &mut held);
    assert!(held.len() > 6);
    for path in held {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.to_string_lossy();
        for secret in ["the secret subject", "answered", "title", "personal", "mail"] {
            assert!(!bytes.windows(secret.len()).any(|x| x == secret.as_bytes()), "{secret} readable in {name}");
            assert!(!name.contains(secret), "{secret} in the name {name}");
        }
    }
}

#[test]
fn a_box_never_changes_what_it_holds_and_keeps_what_is_dropped() {
    let w = world(1);
    let (space, on_disk) = (&w.boxes[0].0, &w.boxes[0].1);
    let name = "records/aa/l/bb/00000000000000000000";
    let first = envelope::write(name, 0, &key(11), b"first");
    space.put(name, &first).unwrap();
    space.put(name, &first).unwrap();
    let second = envelope::write(name, 0, &key(12), b"second");
    assert!(space.put(name, &second).is_err(), "changed");
    assert!(space.put(name, b"unsigned").is_err());
    let elsewhere = "records/aa/l/bb/00000000000000000001";
    assert!(space.put(elsewhere, &first).is_err(), "signed for another name");
    assert_eq!(space.get(name).unwrap(), first);

    // one that rotted on the box's disk is replaced by a whole copy
    let mut rotten = first.clone();
    rotten[10] ^= 1;
    std::fs::write(on_disk.join(name), &rotten).unwrap();
    space.put(name, &first).unwrap();
    assert_eq!(space.get(name).unwrap(), first);

    space.delete(name).unwrap();
    assert!(space.get(name).is_err());
    assert!(space.list("records/aa/l/bb/").unwrap().is_empty());
    let mut kept = Vec::new();
    files(&on_disk.join("dropped-records"), &mut kept);
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read(&kept[0]).unwrap(), first);
}

#[test]
fn a_removed_device_stops_counting() {
    let w = world(1);
    let mut a = w.device("a", 11);
    let mut b = w.device("b", 12);
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    b.write(title("while a member"), 1).unwrap();
    b.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();
    let gone = b.log();
    a.remove(&w.all(), gone).unwrap();
    // b has not heard, and writes on
    b.write(title("after removal"), 2).unwrap();
    b.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();
    assert_eq!(read(&a).as_deref(), Some("while a member"));
    assert!(!b.admitted());
    assert_eq!(read(&b).as_deref(), Some("while a member"));
    assert!(b.write(title("again"), 3).is_err());
}

#[test]
fn checkpoints_replace_batches_and_a_new_device_reads_them() {
    let w = world(2);
    let mut a = w.device("a", 11);
    let mut b = w.device("b", 12);
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    for i in 0..20 {
        a.write(title(&format!("a{i}")), i).unwrap();
    }
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    b.write(title("last"), 30).unwrap();
    b.sync(&w.all()).unwrap();
    let batches = |w: &World| {
        let mut out = Vec::new();
        files(&w.boxes[0].1.join("records"), &mut out);
        out.iter().filter(|p| p.components().any(|c| c.as_os_str() == "l")).count()
    };
    let before = batches(&w);
    assert!(before >= 21, "{before}");
    a.sync(&w.all()).unwrap();
    a.checkpoint(&w.all()).unwrap();
    for _ in 0..3 {
        b.sync(&w.all()).unwrap();
        a.sync(&w.all()).unwrap();
    }
    assert!(a.replica.settled().is_some(), "not settled");
    assert!(batches(&w) < before / 2, "{} of {before} left", batches(&w));
    let mut c = w.device("c", 13);
    c.sync(&w.all()).unwrap();
    assert_eq!(read(&c).as_deref(), Some("last"));
}

#[test]
fn a_box_that_lost_everything_is_filled_again() {
    let w = world(1);
    let mut a = w.device("a", 11);
    a.sync(&w.all()).unwrap();
    a.write(title("kept"), 1).unwrap();
    a.sync(&w.all()).unwrap();
    std::fs::remove_dir_all(w.boxes[0].1.join("records")).unwrap();
    a.sync(&w.all()).unwrap();
    let mut b = w.device("b", 12);
    b.sync(&w.all()).unwrap();
    assert_eq!(read(&b).as_deref(), Some("kept"));
}

#[test]
fn a_removed_device_and_a_box_cannot_change_who_may_write_or_what_was_agreed() {
    let w = world(1);
    let space = &w.boxes[0].0;
    let mut a = w.device("a", 11);
    let mut b = w.device("b", 12);
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    a.write(title("true"), 1).unwrap();
    a.sync(&w.all()).unwrap();
    let gone = b.log();
    a.remove(&w.all(), gone).unwrap();

    // device b is now out of the account; with the box's help it adds a link
    // removing a, under its old signature
    let forger = World::keys(12);
    let chain: &Chain = a.chain();
    let link = chain.next(Change::Remove { log: a.log(), count: 0, last: [0; 32] });
    let name = forger.link_name(link.number);
    space.put(&name, &forger.seal_as(&name, &link.encode()).unwrap()).unwrap();
    let mut a = w.open("a", World::keys(11), &[12]);
    let length = a.chain().length;
    a.sync(&w.all()).unwrap();
    assert_eq!(a.chain().length, length);
    assert!(a.admitted());

    // and a checkpoint saying what it likes
    let name = forger.settled_name(1 << 40, &gone);
    space.put(&name, &forger.seal_as(&name, b"forged").unwrap()).unwrap();
    a.sync(&w.all()).unwrap();
    assert_eq!(read(&a).as_deref(), Some("true"));
    assert!(a.replica.settled().is_none());
}

#[test]
fn an_owner_who_lost_every_old_device_still_reads_the_store() {
    let w = world(1);
    let mut a = w.device("a", 11);
    a.sync(&w.all()).unwrap();
    a.write(title("mine"), 1).unwrap();
    a.sync(&w.all()).unwrap();
    let mut new = w.open("new", World::keys(12), &[11]);
    new.sync(&w.all()).unwrap();
    assert_eq!(read(&new).as_deref(), Some("mine"));
    assert!(new.admitted());
}

#[test]
fn a_device_away_half_a_year_is_set_aside_and_comes_back() {
    const DAY: u64 = 24 * 3600 * 1000;
    let w = world(1);
    let mut a = w.device("a", 11);
    let mut b = w.device("b", 12);
    let other = |text: &str| vec![set("mail", [8; 16], "title", Kind::Latest, b"", Some(text.as_bytes()))];
    a.sync_at(&w.all(), DAY).unwrap();
    b.sync_at(&w.all(), DAY).unwrap();
    b.write(title("shared"), 1).unwrap();
    b.sync_at(&w.all(), DAY).unwrap();
    a.sync_at(&w.all(), DAY).unwrap();
    // b goes away with two changes unsent: one to a record only it knows,
    // one to a cell that a then changes
    b.write(other("made away"), 2).unwrap();
    b.write(title("changed away"), 3).unwrap();
    a.write(title("changed here"), 4).unwrap();
    a.sync_at(&w.all(), 100 * DAY).unwrap();
    a.sync_at(&w.all(), 179 * DAY).unwrap();
    assert!(a.chain().access.cut(&b.log()).is_none());
    a.sync_at(&w.all(), 182 * DAY).unwrap();
    let old = b.log();
    assert!(a.chain().access.cut(&old).is_some(), "not set aside");

    b.sync_at(&w.all(), 200 * DAY).unwrap();
    assert!(b.log() != old && b.admitted());
    assert_eq!(read(&b).as_deref(), Some("changed here"));
    let waiting = b.unsent();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].value.as_deref(), Some(&b"changed away"[..]));
    a.sync_at(&w.all(), 201 * DAY).unwrap();
    for s in [&a, &b] {
        assert!(s.replica.cells().record("mail", &[8; 16]).next().is_some(), "the offline record is lost");
    }
    // reopened, it is the new log
    let log = b.log();
    drop(b);
    let mut b = w.device("b", 12);
    assert_eq!(b.log(), log);
    b.write(title("after"), 5).unwrap();
    b.sync_at(&w.all(), 202 * DAY).unwrap();
    a.sync_at(&w.all(), 202 * DAY).unwrap();
    assert_eq!(read(&a).as_deref(), Some("after"));
    b.dismiss_unsent().unwrap();
    assert!(b.unsent().is_empty());
}

#[test]
fn logs_stay_short_without_anyone_asking() {
    let w = world(1);
    let mut a = w.device("a", 11);
    let mut b = w.device("b", 12);
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    let held = || {
        let mut out = Vec::new();
        files(&w.boxes[0].1.join("records"), &mut out);
        out.iter().filter(|p| p.components().any(|c| c.as_os_str() == "l")).count()
    };
    let mut most = 0;
    for i in 0..1200u64 {
        let d = if i % 2 == 0 { &mut a } else { &mut b };
        d.write(title(&format!("v{i}")), i).unwrap();
        if i % 50 >= 48 {
            d.sync(&w.all()).unwrap();
            most = most.max(held());
        }
    }
    assert!(a.replica.settled().is_some() && b.replica.settled().is_some());
    assert!(most < 600, "{most} batches on the box");
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    assert_eq!(read(&a), read(&b));
}

#[test]
fn a_member_who_leaves_a_shared_space_stops_counting_by_itself() {
    let w = world(1);
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let old = ring.clone();
    ring.gens.insert(1, GenKeys::from_secret([5; 32], &[7; 32]));
    let new = ring;
    let keys = |ring: &Ring, n: u8| Keys::new(Arc::new(ring.clone()), Arc::new(key(n)), "space-1");
    let mut a = w.open("a", keys(&old, 11), &[]);
    let mut b = w.open("b", keys(&old, 12), &[]);
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    b.write(title("from the member"), 1).unwrap();
    b.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();

    // b is taken off the space and the key moves on; no app says more
    drop(a);
    let mut a = w.open("a", keys(&new, 11), &[12]);
    a.sync(&w.all()).unwrap();
    let gone = b.log();
    assert!(a.chain().access.cut(&gone).is_some(), "still a writer");
    assert_eq!(read(&a).as_deref(), Some("from the member"));
    b.write(title("after leaving"), 2).unwrap();
    b.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();
    assert_eq!(read(&a).as_deref(), Some("from the member"));
    a.write(title("secret from b"), 3).unwrap();
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    assert_ne!(read(&b).as_deref(), Some("secret from b"));

    // someone new, with every generation, reads what the space holds
    let mut c = w.open("c", keys(&new, 13), &[12]);
    c.sync(&w.all()).unwrap();
    assert_eq!(read(&c).as_deref(), Some("secret from b"));
}

#[test]
fn a_change_nobody_read_from_one_since_removed_does_not_block_the_next() {
    let w = world(1);
    let mut a = w.device("a", 11);
    let mut c = w.device("c", 13);
    a.sync(&w.all()).unwrap();
    c.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();
    // b joins and is removed before either has read that it joined
    let mut b = w.device("b", 12);
    b.sync(&w.all()).unwrap();
    drop(a);
    let mut a = w.open("a", World::keys(11), &[12]);
    let other = c.log();
    a.remove(&w.all(), other).unwrap();
    assert!(a.chain().access.cut(&other).is_some());
    assert!(a.chain().access.cut(&b.log()).is_some());
}

fn note(record: u8, text: &str) -> Vec<Op> {
    vec![set("notes", [record; 16], "text", Kind::Latest, b"", Some(text.as_bytes()))]
}

fn notes(s: &Store) -> usize {
    (0..=255).filter(|r| s.replica.cells().record("notes", &[*r; 16]).next().is_some()).count()
}

fn signer(n: u8) -> [u8; 32] {
    KeySigner::public(&key(n))
}

fn not_allowed(r: Result<(), Error>) -> bool {
    matches!(r, Err(Error::Refused(Refused::NotAllowed)))
}

/// Threats: a member writes outside what they were given, fills the store, or
/// takes their own limit off, or another writer out
#[test]
fn a_limited_member_writes_its_tables_up_to_its_size_and_changes_no_one() {
    let w = world(1);
    let mut a = w.device("a", 11);
    a.sync(&w.all()).unwrap();
    a.write(title("owner's"), 1).unwrap();
    let only_notes = Limits { tables: vec!["notes".into()], bytes: 4096 };
    a.limit(&w.all(), signer(12), Some(only_notes.clone())).unwrap();

    let mut b = w.device("b", 12);
    b.sync(&w.all()).unwrap();
    assert!(b.limited());
    b.write(note(1, "mine"), 2).unwrap();
    assert!(not_allowed(b.write(title("taken over"), 3)));
    let mut written = 1;
    while b.write(note(written + 1, "more"), 4).is_ok() {
        written += 1;
        assert!(written < 100, "no end to it");
    }
    assert!(written > 4, "{written}");
    b.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();
    assert_eq!((notes(&a), read(&a).as_deref()), (written as usize, Some("owner's")));

    let (mine, theirs) = (b.log(), a.log());
    assert!(not_allowed(b.remove(&w.all(), theirs)));
    assert!(not_allowed(b.limit(&w.all(), signer(12), None)));
    assert!(not_allowed(b.limit(&w.all(), signer(11), Some(only_notes))));

    // a client that signs such links anyway: they take their numbers and
    // change nothing, so the owner can still change who may write
    let space = &w.boxes[0].0;
    let forger = World::keys(12);
    for change in [Change::Remove { log: theirs, count: 0, last: [0; 32] }, Change::Limit { signer: signer(12), limits: None }] {
        a.sync(&w.all()).unwrap();
        let link = a.chain().next(change);
        let name = forger.link_name(link.number);
        space.put(&name, &forger.seal_as(&name, &link.encode()).unwrap()).unwrap();
    }
    a.sync(&w.all()).unwrap();
    assert!(a.admitted() && a.chain().limited.contains_key(&signer(12)));
    a.remove(&w.all(), mine).unwrap();
    assert!(a.chain().access.cut(&mine).is_some());
}

/// Threat: a member limited after writing goes on as before; and lifting it
#[test]
fn a_limit_set_later_holds_from_there_and_can_be_lifted() {
    let w = world(1);
    let mut a = w.device("a", 11);
    let mut b = w.device("b", 12);
    a.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    b.write(title("before"), 1).unwrap();
    b.sync(&w.all()).unwrap();
    a.limit(&w.all(), signer(12), Some(Limits { tables: vec!["notes".into()], bytes: 1 << 20 })).unwrap();
    // written before it heard: kept for the person, not counted
    b.write(title("after"), 2).unwrap();
    b.sync(&w.all()).unwrap();
    b.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();
    assert_eq!(read(&a).as_deref(), Some("before"));
    assert_eq!(read(&b).as_deref(), Some("before"));
    assert_eq!(b.unsent().len(), 1);
    assert!(not_allowed(b.write(title("again"), 3)));

    a.limit(&w.all(), signer(12), None).unwrap();
    b.sync(&w.all()).unwrap();
    b.write(title("free"), 4).unwrap();
    b.sync(&w.all()).unwrap();
    a.sync(&w.all()).unwrap();
    assert_eq!(read(&a).as_deref(), Some("free"));
}
