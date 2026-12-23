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
    boxes::{MemStore, PieceStore},
    keys::{FileDeviceKey, KeySigner},
};
use commonty_storage_net::{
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
        let boxes = (1..=3u8)
            .map(|i| {
                let store = Arc::new(MemStore::retaining(16 << 20));
                store.trust_shared(fleet, Speaker::public(&key(77))).unwrap();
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
        let mut content = Content::open(
            &self.users,
            &self.transport,
            self.owner,
            &self.way,
            &mut self.ring.lock().unwrap(),
            self.namespace.clone(),
            &self.boxes,
        )
        .unwrap();
        f(&mut content)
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
        self.0.content(|content| {
            if let Some((name, data)) = self.0.meanwhile.lock().unwrap().take() {
                self.0.content(|other| {
                    other.put(&name, &data, 50).unwrap();
                    other.commit().unwrap();
                });
            }
            f(content)
        });
        Ok(())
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
