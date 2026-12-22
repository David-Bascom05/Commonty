//! Records through real boxes (docs/design/records.md): two devices sync, a
//! box never changes or loses at once what it holds, sees nothing of it, and a
//! removed device stops counting.
use commonty_records::replica::set;
use commonty_records::{Kind, Op};
use commonty_records_store::seal::Keys;
use commonty_records_store::{envelope, Store};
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
    fn device(&self, name: &str, n: u8) -> Store {
        let mut ring = Ring::default();
        ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
        let keys = Keys::new(Arc::new(ring), Arc::new(key(n)), "personal");
        let accepts = |signer: &[u8; 32]| DEVICES.iter().any(|n| KeySigner::public(&key(*n)) == *signer);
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
