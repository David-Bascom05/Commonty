//! The store over real shared content: the users Worker in memory, boxes in
//! memory, the real keys and commits.

use commonty_accounts::{transport::Local as Transport, Speaker, Users};
use commonty_accounts_core::{
    access::Kind,
    log::{Action, Entry},
};
use commonty_accounts_keys::{
    content::{BoxStore, Content},
    KeyRing,
};
use commonty_accounts_worker::{
    content::Namespace,
    service::Service as Worker,
    wire::{Act, SSH_NAMESPACE},
};
use commonty_buckets::store::{Bucket, Expect, Failed, Object, Store};
use commonty_buckets_files::{Files, Spaces};
use commonty_storage::{
    boxes::{DirStore, MemStore, PieceStore},
    keys::{FileDeviceKey, KeySigner},
};
use commonty_storage_net::{
    server::PieceServer,
    service::direct,
    shared::SharedGate,
    wire::{Op, Request, Status},
};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const DOCS: Bucket = [7; 32];

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

struct World {
    users: Users,
    transport: Transport,
    owner: [u8; 32],
    way: SigningKey,
    ring: Mutex<KeyRing>,
    namespace: Namespace,
    boxes: Vec<BoxStore>,
    /// The same boxes, to be switched off or filled.
    disks: Vec<Arc<MemStore>>,
    /// The boxes and the Worker cannot be reached.
    cut: AtomicBool,
    /// Written by someone else between the next open and what is done with it.
    meanwhile: Mutex<Option<(String, Vec<u8>)>>,
}

impl World {
    fn new() -> World {
        World::under(Kind::Work)
    }

    /// `Personal`: the space under the account's own record, as the app makes
    /// a bucket; else under an organisation's.
    fn under(kind: Kind) -> World {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let fleet = Speaker::public(&key(200));
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let admins = vec![admin.public_key().to_openssh().unwrap()];
        let transport = Transport::new(Worker::new(fleet, admins.clone()));
        *transport.now.lock().unwrap() = now;
        transport.service.lock().unwrap().set_names_key(key(77));
        let users = Users::new(Box::new(transport.clone()), fleet, admins);
        users.set_names_key(Some(Speaker::public(&key(77))));
        let state = users.state().unwrap();
        let invite = Act::Names(Entry {
            signer: fleet,
            seq: Users::next_names_seq(&state, &fleet),
            action: Action::Invite(Speaker::public(&key(1))),
            at: 0,
        });
        let signature =
            ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &users.admin_bytes(&invite)).unwrap();
        users
            .submit(vec![users.admin_signed(&invite, signature.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({}))
            .unwrap();
        let way = FileDeviceKey::from_secret([2; 32]).signing_key();
        let owner = users.sign_up(&key(1), "ann", &key(5), &way, None).unwrap();
        let whose = match kind {
            Kind::Personal => owner,
            _ => users.found(&owner, &way, "acme").unwrap(),
        };
        let record = users.access_create(&owner, &way, &whose, kind).unwrap();
        let mut ring = KeyRing::new(fleet, owner, Arc::new(way.clone()));
        ring.publish(&transport).unwrap();
        for _ in 0..3 {
            ring.sync(&users, &transport, &record).unwrap();
        }
        let disks: Vec<Arc<MemStore>> = (1..=3).map(|_| Arc::new(MemStore::retaining(16 << 20))).collect();
        let boxes = (1..=3u8)
            .zip(disks.clone())
            .map(|(i, store)| {
                // pins are taken only where home-loss protection is built in
                if commonty_storage::protection::ON {
                    store.trust_shared(fleet, Speaker::public(&key(77))).unwrap();
                }
                BoxStore { home: Some(i.into()), region: Some(1), disk: [i; 32], store }
            })
            .collect();
        let namespace = Namespace { record: hex::encode(record), service: "files".into(), thing: hex::encode(DOCS) };
        World {
            users,
            transport,
            owner,
            way,
            ring: Mutex::new(ring),
            namespace,
            boxes,
            disks,
            cut: AtomicBool::new(false),
            meanwhile: Mutex::default(),
        }
    }

    /// Another client of the same Worker, as a box is.
    fn users_again(&self) -> Users {
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let admins = vec![admin.public_key().to_openssh().unwrap()];
        let users = Users::new(Box::new(self.transport.clone()), Speaker::public(&key(200)), admins);
        users.set_names_key(Some(Speaker::public(&key(77))));
        users
    }

    fn content<T>(&self, f: impl FnOnce(&mut Content<'_>) -> T) -> T {
        self.opened(f).unwrap()
    }

    /// The space opened afresh, or not: with boxes off, it may not open.
    fn opened<T>(&self, f: impl FnOnce(&mut Content<'_>) -> T) -> Result<T, Failed> {
        let mut content = Content::open(
            &self.users,
            &self.transport,
            self.owner,
            &self.way,
            &mut self.ring.lock().unwrap(),
            self.namespace.clone(),
            &self.boxes,
        )
        .map_err(|_| Failed::Unavailable)?;
        Ok(f(&mut content))
    }
}

#[derive(Clone)]
struct Held(Arc<World>);

impl Spaces for Held {
    fn buckets(&self) -> Vec<Bucket> {
        vec![DOCS]
    }

    fn open(&self, bucket: &Bucket, _writing: bool, f: &mut dyn FnMut(&mut Content<'_>)) -> Result<(), Failed> {
        if *bucket != DOCS || self.0.cut.load(Ordering::SeqCst) {
            return Err(Failed::Unavailable);
        }
        self.0.opened(|content| {
            if let Some((name, data)) = self.0.meanwhile.lock().unwrap().take() {
                self.0.content(|other| {
                    other.put(&name, &data, 50).unwrap();
                    other.commit().unwrap();
                });
            }
            f(content)
        })
    }
}

fn object(data: &[u8], etag: &str, writer: &str) -> Object {
    Object {
        data: Arc::new(data.to_vec()),
        etag: etag.into(),
        modified: 100,
        headers: BTreeMap::from([("content-type".to_string(), "text/plain".to_string())]),
        writer: writer.into(),
    }
}

fn names(store: &Files<Held>, prefix: &str, after: &str) -> Vec<String> {
    store.list(&DOCS, prefix, after, 10).unwrap().into_iter().map(|(n, _)| n).collect()
}

#[test]
fn objects_are_files_and_keep_what_s3_says_of_them() {
    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    assert_eq!(store.get(&DOCS, "a/b"), Ok(None));
    assert_eq!(store.put(&DOCS, "a/b", object(b"secret words", "e1", "k1"), &Expect::Absent), Ok(true));
    let got = store.get(&DOCS, "a/b").unwrap().unwrap();
    assert_eq!(got, object(b"secret words", "e1", "k1"));
    assert_eq!(store.put(&DOCS, "a/b", object(b"two", "e2", "k1"), &Expect::Absent), Ok(false));
    assert_eq!(store.put(&DOCS, "a/b", object(b"two", "e2", "k1"), &Expect::Etag("e0".into())), Ok(false));
    assert_eq!(store.put(&DOCS, "a/b", object(b"two", "e2", "k1"), &Expect::Etag("e1".into())), Ok(true));
    assert_eq!(store.put(&DOCS, "c", object(b"three", "e3", "k2"), &Expect::Any), Ok(true));
    // the record is the bucket's own
    assert_eq!(names(&store, "", ""), ["a/b", "c"]);
    assert_eq!(names(&store, "a/", ""), ["a/b"]);
    assert_eq!(names(&store, "", "a/b"), ["c"]);
    assert_eq!(store.get(&DOCS, ".bucket/objects"), Ok(None));
    assert_eq!((store.stored_by("k1"), store.stored_by("k2")), (Ok(3), Ok(5)));
    for name in ["dir/", "a//b", "..", ".bucket/objects"] {
        assert_eq!(store.put(&DOCS, name, object(b"x", "e", "k"), &Expect::Any), Err(Failed::Name), "{name}");
    }
    // Files sees the same files, and no box sees a plain byte
    assert_eq!(world.content(|c| c.get("a/b").unwrap()), b"two");
    for b in &world.boxes {
        for name in b.store.list("s/").unwrap() {
            let raw = b.store.get(&name).unwrap();
            assert!(!raw.windows(5).any(|w| w == b"three" || w == b"e3\",\""));
        }
    }
    assert_eq!(store.delete(&DOCS, "a/b"), Ok(()));
    assert_eq!(store.delete(&DOCS, "a/b"), Ok(()));
    assert_eq!(names(&store, "", ""), ["c"]);
    assert_eq!(store.stored_by("k1"), Ok(0));
}

#[test]
fn what_files_changes_shows_and_is_not_taken_for_what_was_written() {
    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    store.put(&DOCS, "c", object(b"three", "e3", "k2"), &Expect::Any).unwrap();
    world.content(|c| {
        c.put("c", b"changed in Files", 200).unwrap();
        c.put("new", b"added in Files", 200).unwrap();
        c.commit().unwrap();
    });
    let got = store.get(&DOCS, "c").unwrap().unwrap();
    assert_eq!(got.data.as_slice(), b"changed in Files");
    assert!(got.etag.ends_with("-1") && got.writer.is_empty() && got.headers.is_empty(), "{got:?}");
    let listed = store.list(&DOCS, "", "", 10).unwrap();
    assert_eq!(listed[0].1.etag, got.etag, "a listing and a read agree");
    assert_eq!(listed[1].0, "new");
    assert_eq!(store.stored_by("k2"), Ok(0));
}

#[test]
fn a_write_that_raced_another_is_done_again_and_loses_nothing() {
    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    store.put(&DOCS, "a", object(b"one", "e1", "k"), &Expect::Any).unwrap();
    *world.meanwhile.lock().unwrap() = Some(("other".into(), b"theirs".to_vec()));
    assert_eq!(store.put(&DOCS, "b", object(b"mine", "e2", "k"), &Expect::Absent), Ok(true));
    assert_eq!(names(&store, "", ""), ["a", "b", "other"]);
    // the other writer took the name first: the condition is asked again
    *world.meanwhile.lock().unwrap() = Some(("c".into(), b"theirs".to_vec()));
    assert_eq!(store.put(&DOCS, "c", object(b"mine", "e3", "k"), &Expect::Absent), Ok(false));
    assert_eq!(store.get(&DOCS, "c").unwrap().unwrap().data.as_slice(), b"theirs");
}

#[test]
fn unreachable_is_said_and_nothing_changes() {
    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    store.put(&DOCS, "a", object(b"one", "e1", "k"), &Expect::Any).unwrap();
    world.cut.store(true, Ordering::SeqCst);
    assert_eq!(store.get(&DOCS, "a"), Err(Failed::Unavailable));
    assert_eq!(store.put(&DOCS, "a", object(b"two", "e2", "k"), &Expect::Any), Err(Failed::Unavailable));
    assert_eq!(store.delete(&DOCS, "a"), Err(Failed::Unavailable));
    assert_eq!(store.list(&DOCS, "", "", 1), Err(Failed::Unavailable));
    world.cut.store(false, Ordering::SeqCst);
    assert_eq!(store.get(&DOCS, "a").unwrap().unwrap().data.as_slice(), b"one");
}

#[test]
fn an_accounts_own_record_holds_a_bucket_too() {
    let world = Arc::new(World::under(Kind::Personal));
    let store = Files(Held(world.clone()));
    // an empty space exists once something is committed to it
    world.content(|c| {
        c.commit().unwrap();
    });
    assert_eq!(store.list(&DOCS, "", "", 1), Ok(Vec::new()));
    assert_eq!(store.put(&DOCS, "a", object(b"one", "e1", "k"), &Expect::Absent), Ok(true));
    assert_eq!(store.get(&DOCS, "a").unwrap().unwrap().data.as_slice(), b"one");
}

#[test]
fn a_box_serves_a_bucket_made_public_and_holds_no_key_of_it() {
    use commonty_buckets::public::{checked, Body, Order, Public, Request as Asking};
    use commonty_buckets_files::publish::list;

    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    // more than one chunk, and an empty file
    let big: Vec<u8> = (0..1_500_000u32).map(|i| (i % 251) as u8).collect();
    assert_eq!(store.put(&DOCS, "films/a.bin", object(&big, "e1", "k"), &Expect::Absent), Ok(true));
    assert_eq!(store.put(&DOCS, "empty", object(b"", "e2", "k"), &Expect::Absent), Ok(true));
    let first = world.content(|c| list(c, &DOCS, 1, false, false, None)).unwrap();
    assert_eq!(first.files.keys().collect::<Vec<_>>(), ["empty", "films/a.bin"], "the bucket's own files are not listed");
    assert_eq!(first.files["films/a.bin"].chunks.len(), 2);
    assert_eq!(first.files["films/a.bin"].kind, "text/plain");

    // the box: the boxes' stores, the signed list and the Worker's order only
    let member = key(9);
    let signed = first.sign(&member);
    let order = Order { public: true, number: 1, digest: signed.digest(), at: 1000 };
    let public = Public::new(vec![], move |_| Some(order));
    public.add("h", member.verifying_key().to_bytes(), 0);
    assert!(public.take("h", &signed));
    let headers: Vec<(String, String)> = Vec::new();
    let request = Asking { method: "GET", host: "h", path: "/films/a.bin", query: "", headers: &headers, address: [127, 0, 0, 1].into() };
    let answer = public.serve(&request, 1000);
    assert_eq!(answer.status, 200);
    let fleet = Fleet::of(&world);
    let boxes = fleet.chunks();
    let Body::Chunks(parts) = answer.body else { panic!("chunks") };
    let mut served = Vec::new();
    for (chunk, from, to) in &parts {
        served.extend(checked(&boxes, chunk, *from, *to).unwrap());
    }
    assert_eq!(served, big);

    // published again: what was there is not read, so a cut box does not matter
    let again = world.content(|c| list(c, &DOCS, 2, false, false, Some(&first))).unwrap();
    assert_eq!(again.files, first.files);

    // an opener altered to read past a chunk, or another kind of object, reads nothing
    let chunk = &parts[0].0;
    for (field, value) in [("size", json!(1u64 << 40)), ("piece_len", json!(1u64 << 40)), ("prefix", json!("s/../../")), ("pieces", json!(["x", "y", "z"]))] {
        let mut opener: serde_json::Value = serde_json::from_str(&chunk.key).unwrap();
        opener[field] = value;
        let mut altered = chunk.clone();
        altered.key = opener.to_string();
        assert!(checked(&boxes, &altered, 0, chunk.len).is_none(), "{field}");
    }
    // another file's opener under this chunk's hash is caught by the hash
    let mut swapped = chunk.clone();
    swapped.key = parts[1].0.key.clone();
    assert!(checked(&boxes, &swapped, 0, chunk.len).is_none());
}

#[test]
fn a_bucket_is_public_only_while_the_worker_says_this_list_is() {
    use commonty_buckets::public::{Public, Request as Asking};
    use commonty_buckets_files::publish::{list, publish, withdraw, Asked};

    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    assert_eq!(store.put(&DOCS, "a", object(b"one", "e1", "k"), &Expect::Absent), Ok(true));
    let (member, id) = (key(9), [3; 32]);
    let made = || world.content(|c| list(c, &DOCS, 0, false, false, None)).unwrap();
    let first = publish(&world.users, &world.owner, &world.way, &id, &member, made()).unwrap();

    // a box asks afresh for each question here, and serves at the Worker's time
    let status = |signed: &commonty_buckets::public::Signed| {
        let order = Asked::new(Arc::new(world.users_again()), world.owner, id).order().unwrap();
        let public = Public::new(vec![], move |_| Some(order));
        public.add("h", member.verifying_key().to_bytes(), 0);
        assert!(public.take("h", signed));
        let headers: Vec<(String, String)> = Vec::new();
        let request = Asking { method: "GET", host: "h", path: "/a", query: "", headers: &headers, address: [127, 0, 0, 1].into() };
        public.serve(&request, order.at).status
    };
    assert_eq!(status(&first), 200);
    let second = publish(&world.users, &world.owner, &world.way, &id, &member, made()).unwrap();
    assert_eq!(status(&second), 200);
    assert_eq!(status(&first), 404, "the list before is not served");
    withdraw(&world.users, &world.owner, &world.way, &id).unwrap();
    withdraw(&world.users, &world.owner, &world.way, &id).unwrap();
    assert_eq!(status(&second), 404);
    // someone else's key orders nothing
    assert!(publish(&world.users, &world.owner, &key(8), &id, &member, made()).is_err());
}

/// The world's boxes as a box on the sites domain meets them: each gives a
/// piece only to a read signed with the space's current reader key.
struct Fleet {
    gates: Vec<Arc<SharedGate>>,
    disks: Vec<BoxStore>,
}

struct Gated {
    gate: Arc<SharedGate>,
    disk: Arc<dyn PieceStore>,
    by: [u8; 32],
}

impl Fleet {
    fn of(world: &World) -> Arc<Fleet> {
        let gates = (0..world.boxes.len())
            .map(|i| {
                let gate = SharedGate::new(
                    [i as u8 + 1; 32],
                    Speaker::public(&key(200)),
                    Speaker::public(&key(77)),
                    Arc::new(world.transport.clone()),
                );
                Arc::new(gate.remembering_for(0))
            })
            .collect();
        Arc::new(Fleet { gates, disks: world.boxes.clone() })
    }

    fn chunks(self: &Arc<Self>) -> commonty_buckets_files::publish::FromBoxes {
        let fleet = self.clone();
        commonty_buckets_files::publish::FromBoxes(Box::new(move |seed| fleet.as_reader(seed)))
    }

    fn as_reader(&self, seed: &[u8; 32]) -> Vec<BoxStore> {
        let by = FileDeviceKey::from_secret(*seed).public();
        self.disks
            .iter()
            .zip(&self.gates)
            .map(|(b, gate)| {
                let mut b = b.clone();
                b.store = Arc::new(Gated { gate: gate.clone(), disk: b.store.clone(), by });
                b
            })
            .collect()
    }
}

impl Gated {
    fn ask(&self, op: Op, name: &str, a: u64, b: u64) -> std::io::Result<Vec<u8>> {
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let request = Request { op, name: name.into(), a, b, to: [0; 32], from: self.by, time, nonce: [0; 16], disk: 0, body: vec![] };
        let answer = self.gate.answer(&request, self.disk.as_ref(), time);
        match answer.status {
            Status::Ok => Ok(answer.body),
            _ => Err(std::io::Error::other("refused")),
        }
    }
}

impl PieceStore for Gated {
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.ask(Op::Get, name, 0, 0)
    }
    fn get_range(&self, name: &str, at: u64, len: u64) -> std::io::Result<Vec<u8>> {
        self.ask(Op::Range, name, at, len)
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        Ok(self.ask(Op::Exists, name, 0, 0)? == [1])
    }
    fn put(&self, _: &str, _: &[u8]) -> std::io::Result<()> {
        unimplemented!("a public bucket is only read")
    }
    fn delete(&self, _: &str) -> std::io::Result<()> {
        unimplemented!("a public bucket is only read")
    }
    fn list(&self, _: &str) -> std::io::Result<Vec<String>> {
        unimplemented!("a public bucket is only read")
    }
    fn free(&self) -> std::io::Result<u64> {
        unimplemented!("a public bucket is only read")
    }
    fn list_page(&self, _: &str, _: &str, _: usize) -> std::io::Result<Vec<String>> {
        unimplemented!("a public bucket is only read")
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        unimplemented!("a public bucket is only read")
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        unimplemented!("a public bucket is only read")
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        unimplemented!("a public bucket is only read")
    }
    fn retention_capability(&self) -> std::io::Result<bool> {
        unimplemented!("a public bucket is only read")
    }
    fn commit_recovery(&self, _: &str, _: &[u8], _: &[(String, [u8; 32])]) -> std::io::Result<()> {
        unimplemented!("a public bucket is only read")
    }
    fn commit_recovery_listed(&self, _: &str, _: &[u8], _: &commonty_storage::recovery_list::ListRef) -> std::io::Result<()> {
        unimplemented!("a public bucket is only read")
    }
    fn retention_protected(&self, _: &str) -> std::io::Result<bool> {
        unimplemented!("a public bucket is only read")
    }
    fn latch_protection(&self, _: &str) -> std::io::Result<()> {
        unimplemented!("a public bucket is only read")
    }
    fn protection_receipt(&self, _: &str) -> std::io::Result<Vec<u8>> {
        unimplemented!("a public bucket is only read")
    }
    fn authority_key(&self) -> std::io::Result<[u8; 32]> {
        unimplemented!("a public bucket is only read")
    }
    fn shared_challenge(&self, _: &str) -> std::io::Result<[u8; 32]> {
        unimplemented!("a public bucket is only read")
    }
    fn authorize_shared(&self, _: &str, _: [u8; 32], _: &[u8]) -> std::io::Result<()> {
        unimplemented!("a public bucket is only read")
    }
    fn retirement_proof(&self, _: &str) -> std::io::Result<Vec<u8>> {
        unimplemented!("a public bucket is only read")
    }
    fn recovery_receipt(&self, _: &str, _: u64) -> std::io::Result<Vec<u8>> {
        unimplemented!("a public bucket is only read")
    }
    fn admit_recovery_certificate(&self, _: &str, _: &[u8]) -> std::io::Result<()> {
        unimplemented!("a public bucket is only read")
    }
    fn reserve_capacity(&self, _: &str, _: u64) -> std::io::Result<u64> {
        unimplemented!("a public bucket is only read")
    }
    fn capacity_grant(&self, _: &str) -> std::io::Result<u64> {
        unimplemented!("a public bucket is only read")
    }
    fn charged_usage(&self, _: &str) -> std::io::Result<u64> {
        unimplemented!("a public bucket is only read")
    }
}

#[test]
fn a_box_gets_no_piece_without_the_current_reader_key() {
    use commonty_accounts_keys::content::Opener;
    use commonty_buckets_files::publish::list;

    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    assert_eq!(store.put(&DOCS, "a", object(b"public words", "e1", "k"), &Expect::Absent), Ok(true));
    let made = world.content(|c| list(c, &DOCS, 1, false, false, None)).unwrap();
    let chunk = &made.files["a"].chunks[0];
    let opener: Opener = serde_json::from_str(&chunk.key).unwrap();
    let fleet = Fleet::of(&world);
    assert_eq!(opener.read(&fleet.as_reader(opener.reader())).unwrap(), b"public words");
    assert!(opener.read(&fleet.as_reader(&[1; 32])).is_err(), "another key is given nothing");
    // and the reader key writes nothing
    let gated = &fleet.as_reader(opener.reader())[0];
    let name = format!("s/{}/files/{}/pieces/{}", world.namespace.record, world.namespace.thing, "0".repeat(64));
    let Some(gate) = fleet.gates.first() else { panic!("a box") };
    let time = 1;
    let request = Request {
        op: Op::Put,
        name,
        a: 0,
        b: 0,
        to: [0; 32],
        from: FileDeviceKey::from_secret(*opener.reader()).public(),
        time,
        nonce: [0; 16],
        disk: 0,
        body: vec![],
    };
    assert_ne!(gate.answer(&request, gated.store.as_ref(), time).status, Status::Ok);
}

#[test]
fn a_box_serves_its_sites_from_the_lists_it_was_given() {
    use commonty_buckets::public::{Body, Request as Asking};
    use commonty_buckets_files::publish::{list, publish, withdraw};
    use commonty_buckets_files::serving::{put_list, Serving, Site};

    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    assert_eq!(store.put(&DOCS, "a", object(b"one", "e1", "k"), &Expect::Absent), Ok(true));
    let (member, id) = (key(9), [3; 32]);
    let made = world.content(|c| list(c, &DOCS, 0, false, false, None)).unwrap();
    let signed = publish(&world.users, &world.owner, &world.way, &id, &member, made).unwrap();

    let dir = std::env::temp_dir().join(format!("commonty-serving-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let site = Site { host: "docs--ann.example".into(), member: member.verifying_key().to_bytes(), account: world.owner, id, cap: 0 };
    let odd = Site { host: "../out".into(), ..site.clone() };
    let serving = || Serving::new(Arc::new(world.users_again()), vec![], vec![site.clone(), odd.clone()], dir.clone());
    let status = |serving: &Serving| {
        let headers: Vec<(String, String)> = Vec::new();
        let request = Asking { method: "GET", host: &site.host, path: "/a", query: "", headers: &headers, address: [127, 0, 0, 1].into() };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let answer = serving.public.serve(&request, now);
        if let Body::Chunks(parts) = &answer.body {
            assert_eq!(commonty_buckets::public::checked(&Fleet::of(&world).chunks(), &parts[0].0, 0, 3).unwrap(), b"one");
        }
        answer.status
    };

    let first = serving();
    assert_eq!((first.load(), status(&first)), (0, 404), "nothing was put there yet");
    put_list(&dir, &site.host, &signed).unwrap();
    assert!(put_list(&dir, "../out", &signed).is_err());
    assert_eq!((first.load(), status(&first)), (1, 200));
    // a restart reads the same directory
    let again = serving();
    assert_eq!((again.load(), status(&again)), (1, 200));
    // a list someone else signed is not taken
    put_list(&dir, &site.host, &made_by(&signed, &key(8))).unwrap();
    assert_eq!(serving().load(), 0);
    put_list(&dir, &site.host, &signed).unwrap();
    // private again: the file is still there and serves nothing
    withdraw(&world.users, &world.owner, &world.way, &id).unwrap();
    let after = serving();
    assert_eq!((after.load(), status(&after)), (1, 404));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The same list under another's signature.
fn made_by(signed: &commonty_buckets::public::Signed, other: &SigningKey) -> commonty_buckets::public::Signed {
    let list: commonty_buckets::public::List = serde_json::from_slice(&signed.bytes).unwrap();
    list.sign(other)
}

/// Real piece servers over HTTP, each letting in only a current reader key,
/// holding what the world's boxes hold.
fn real_boxes(world: &World, dir: &std::path::Path, rt: &tokio::runtime::Runtime) -> Vec<String> {
    let prefix = format!("s/{}/files/{}/pieces/", world.namespace.record, world.namespace.thing);
    world
        .boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let disk = Arc::new(DirStore::create(&dir.join(i.to_string())).unwrap());
            for name in b.store.list(&prefix).unwrap() {
                disk.put(&name, &b.store.get(&name).unwrap()).unwrap();
            }
            let key = key(100 + i as u8);
            let public = Speaker::public(&key);
            let gate = SharedGate::new(public, Speaker::public(&key_200()), Speaker::public(&crate::key(77)), Arc::new(world.transport.clone()));
            let server = PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 20).with_shared(Arc::new(gate));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let at = listener.local_addr().unwrap();
            rt.spawn(direct(listener, Arc::new(server), key));
            format!("net:{}?direct=http://{at}", hex::encode(public))
        })
        .collect()
}

fn key_200() -> SigningKey {
    key(200)
}

#[test]
fn the_box_program_serves_from_other_boxes_over_the_network() {
    use commonty_buckets_files::boxserve::{run, Config, SiteConfig};
    use commonty_buckets_files::publish::{list, publish, withdraw};
    use commonty_buckets_files::serving::{put_list, upload};
    use std::io::{Read, Write};

    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    let big: Vec<u8> = (0..1_500_000u32).map(|i| (i % 251) as u8).collect();
    assert_eq!(store.put(&DOCS, "film", object(&big, "e1", "k"), &Expect::Absent), Ok(true));
    let (member, id) = (key(9), [3; 32]);
    let made = world.content(|c| list(c, &DOCS, 0, false, false, None)).unwrap();
    let signed = publish(&world.users, &world.owner, &world.way, &id, &member, made).unwrap();

    let dir = std::env::temp_dir().join(format!("commonty-boxserve-{}", std::process::id()));
    let lists = dir.join("lists");
    std::fs::create_dir_all(&lists).unwrap();
    put_list(&lists, "docs.example", &signed).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        users_url: String::new(),
        fleet: hex::encode(Speaker::public(&key(200))),
        names_key: hex::encode(Speaker::public(&key(77))),
        admins: vec![admin.public_key().to_openssh().unwrap()],
        takedown_keys: vec![],
        tunnelled: true,
        lists,
        boxes: real_boxes(&world, &dir, &rt),
        sites: vec![SiteConfig {
            host: "docs.example".into(),
            member: hex::encode(member.verifying_key().to_bytes()),
            account: hex::encode(world.owner),
            id: hex::encode(id),
            cap: 0,
        }],
    };
    let listener = rt.block_on(tokio::net::TcpListener::bind(config.listen)).unwrap();
    let at = listener.local_addr().unwrap();
    rt.spawn(run(config, Box::new(world.transport.clone()), listener));

    let get = || {
        let mut s = std::net::TcpStream::connect(at).unwrap();
        write!(s, "GET /film HTTP/1.1\r\nHost: docs.example\r\nConnection: close\r\n\r\n").unwrap();
        let mut answer = Vec::new();
        s.read_to_end(&mut answer).unwrap();
        let body = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        (String::from_utf8_lossy(&answer[..12]).into_owned(), answer.split_off(body))
    };
    let send = |host: &str, path: &str, body: &[u8]| {
        let mut s = std::net::TcpStream::connect(at).unwrap();
        write!(s, "PUT {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
        // a refusal may close before the body is all sent
        let _ = s.write_all(body);
        let mut status = [0; 12];
        s.read_exact(&mut status).unwrap();
        String::from_utf8_lossy(&status).into_owned()
    };
    // the lists are taken up as it starts
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let (mut status, mut body) = get();
    while status != "HTTP/1.1 200" && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
        (status, body) = get();
    }
    assert_eq!(status, "HTTP/1.1 200");
    assert_eq!(body.len(), big.len());
    assert!(body == big);

    // a new list reaches the box from the device, and only the current one
    assert_eq!(store.put(&DOCS, "new", object(b"fresh", "e2", "k2"), &Expect::Absent), Ok(true));
    let made = world.content(|c| list(c, &DOCS, 1, false, false, None)).unwrap();
    let next = publish(&world.users, &world.owner, &world.way, &id, &member, made).unwrap();
    let (path, sent) = upload(&next);
    let (old_path, old) = upload(&signed);
    let forged = upload(&made_by(&next, &key(8))).1;
    assert_eq!(send("other.example", &path, &sent), "HTTP/1.1 404");
    assert_eq!(send("docs.example", &path, &forged), "HTTP/1.1 404", "not the member's");
    assert_eq!(send("docs.example", &path, &old), "HTTP/1.1 404", "not what the path names");
    // as the app sends it: the box asks the Worker again within seconds
    let taken = commonty_buckets_files::publish::send(&next, 60, std::time::Duration::from_millis(200), |path, body| {
        Ok(send("docs.example", path, body)[9..].parse().unwrap())
    });
    assert_eq!(taken, Ok(()));
    let said = commonty_buckets_files::publish::send(&next, 2, std::time::Duration::ZERO, |path, body| {
        Ok(send("other.example", path, body)[9..].parse().unwrap())
    });
    assert!(said.unwrap_err().contains("is the box set up"));
    let on_disk = std::fs::read(dir.join("lists/docs.example.list")).unwrap();
    assert!(on_disk == sent, "kept for a restart");
    assert_eq!(send("docs.example", &old_path, &old), "HTTP/1.1 404", "an old list is not taken back");
    withdraw(&world.users, &world.owner, &world.way, &id).unwrap();
    // at once or within the box's next asking of the Worker
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while get().0 != "HTTP/1.1 404" {
        assert!(std::time::Instant::now() < until, "still served");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    rt.shutdown_background();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_publication_keeps_its_key_and_says_what_a_box_needs() {
    use commonty_buckets_files::publish::Publication;
    assert!(Publication::new("Not A Host", false, [1; 32], [2; 32]).is_none());
    let mut p = Publication::new("docs.example", true, [1; 32], [2; 32]).unwrap();
    let kept: Publication = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    assert_eq!(kept.member().to_bytes(), p.member().to_bytes());
    assert!(!p.serve_at("../x") && p.serve_at("films.example"));
    let site = serde_json::to_string(&p.site(&[3; 32])).unwrap();
    assert!(site.contains("films.example") && !site.contains(&hex::encode([1; 32])), "no secret in it: {site}");
}

#[test]
fn only_the_tunnel_on_this_box_says_who_a_visitor_is() {
    use commonty_buckets_files::boxserve::visitor;
    let here: std::net::SocketAddr = "127.0.0.1:5000".parse().unwrap();
    let afar: std::net::SocketAddr = "192.0.2.1:5000".parse().unwrap();
    assert_eq!(visitor(here, Some("198.51.100.7")).ip().to_string(), "198.51.100.7");
    assert_eq!(visitor(afar, Some("198.51.100.7")), afar);
    assert_eq!(visitor(here, Some("not an address")), here);
    assert_eq!(visitor(here, None), here);
}

// A simulation of one bucket: two programs' writes, Files changing the same
// files, a box off or full, everything unreachable, all from one seed, against
// what the bucket must hold. SIM_SEED=<n> replays a run.

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }
}

const NAMES: [&str; 4] = ["a", "b/c", "b/d", "e"];

fn simulate(seed: u64) {
    let world = Arc::new(World::new());
    let store = Files(Held(world.clone()));
    let mut rng = Rng(seed);
    // what the bucket holds; `unsure`: a write that failed may have landed
    let mut model: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    let mut unsure: BTreeMap<&str, Vec<Option<Vec<u8>>>> = BTreeMap::new();
    let heal = |world: &World| {
        world.cut.store(false, Ordering::SeqCst);
        for d in &world.disks {
            d.offline.store(false, Ordering::SeqCst);
            d.fail_puts.store(false, Ordering::SeqCst);
        }
    };
    let mut did = Vec::new();
    for step in 0..60 {
        let name = NAMES[rng.below(4) as usize];
        let data = format!("{seed}/{step}").into_bytes();
        let kind = rng.below(12);
        did.push((step, kind, name));
        let said = format!("seed {seed}, {did:?}");
        match kind {
            0..=2 => {
                let held = store.get(&DOCS, name);
                let (expect, holds) = match (rng.below(4), &held) {
                    (0, Ok(held)) => (Expect::Absent, Some(held.is_none())),
                    (1, Ok(Some(o))) => (Expect::Etag(o.etag.clone()), Some(true)),
                    (2, _) => (Expect::Etag("stale".into()), Some(false)),
                    _ => (Expect::Any, Some(true)),
                };
                match store.put(&DOCS, name, object(&data, &format!("e{step}"), "k"), &expect) {
                    Ok(true) => {
                        assert_ne!(holds, Some(false), "{said}");
                        model.insert(name, data);
                        unsure.remove(name);
                    }
                    Ok(false) => assert!(!matches!(expect, Expect::Any), "{said}"),
                    Err(_) => unsure.entry(name).or_default().push(Some(data)),
                }
            }
            3 => match store.delete(&DOCS, name) {
                Ok(()) => {
                    model.remove(name);
                    unsure.remove(name);
                }
                Err(_) => unsure.entry(name).or_default().push(None),
            },
            // someone saves in Files between our open and our commit
            4 => {
                let other = NAMES[rng.below(4) as usize];
                let theirs = format!("{seed}/{step}/theirs").into_bytes();
                heal(&world);
                *world.meanwhile.lock().unwrap() = Some((other.into(), theirs.clone()));
                let ours = store.put(&DOCS, name, object(&data, &format!("e{step}"), "k"), &Expect::Any);
                assert_eq!(ours, Ok(true), "{said}");
                model.insert(other, theirs);
                model.insert(name, data);
                unsure.remove(other);
                unsure.remove(name);
            }
            5 => world.disks[rng.below(3) as usize].offline.store(true, Ordering::SeqCst),
            6 => world.disks[rng.below(3) as usize].fail_puts.store(true, Ordering::SeqCst),
            7 => world.cut.store(true, Ordering::SeqCst),
            8 => heal(&world),
            // a read gives what was last written, or says it cannot
            _ => {
                if let Ok(got) = store.get(&DOCS, name) {
                    let got = got.map(|o| o.data.to_vec());
                    let may = unsure.get(name).is_some_and(|m| m.contains(&got));
                    assert!(got == model.get(name).cloned() || may, "{said}: read {got:?}");
                    match got {
                        Some(d) => model.insert(name, d),
                        None => model.remove(name),
                    };
                    unsure.remove(name);
                }
            }
        }
    }
    heal(&world);
    for name in NAMES {
        let got = store.get(&DOCS, name).unwrap_or_else(|e| panic!("seed {seed}, {name}: {e:?}")).map(|o| o.data.to_vec());
        let may = unsure.get(name).is_some_and(|m| m.contains(&got));
        assert!(got == model.get(name).cloned() || may, "seed {seed}, {name}: left as {got:?}, {did:?}");
    }
}

#[test]
fn a_bucket_under_faults_never_loses_or_invents_a_write() {
    match std::env::var("SIM_SEED").ok().and_then(|s| s.parse().ok()) {
        Some(seed) => simulate(seed),
        None => (1..=6).for_each(simulate),
    }
}
