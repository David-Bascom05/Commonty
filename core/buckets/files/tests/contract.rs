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
use commonty_storage::{boxes::MemStore, keys::FileDeviceKey};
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
