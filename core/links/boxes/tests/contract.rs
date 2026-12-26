//! A link over real shared content: the users Worker in memory, the real keys
//! and commits, and boxes that let in only the current reader key.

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
use commonty_buckets_files::publish::FromBoxes;
use commonty_links::door::{Answer, Door, Refused, Request, Worker as _, ASK, FRESH};
use commonty_links::index::{Index, Parts};
use commonty_links::link::{Key, Keys, Link};
use commonty_links::pieces::Pieces;
use commonty_links::seal::{seal_part, sealed_len, Item, List, Sealed, LIST, WHOLE};
use commonty_links_boxes::{list_id, next_number, order, parts, put_pack, remove_packs, sign, stage, Asked};
use commonty_storage::{
    boxes::{DirStore, MemStore, PieceStore},
    keys::FileDeviceKey,
};
use commonty_storage_net::remote::parse_spec;
use commonty_storage_net::{remote::RemoteStore, server::PieceServer, service::direct, shared::SharedGate};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

const SPACE: Key = [7; 32];

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

struct World {
    users: Users,
    transport: Transport,
    owner: Key,
    way: SigningKey,
    ring: Mutex<KeyRing>,
    namespace: Namespace,
    boxes: Vec<BoxStore>,
    disks: Vec<Arc<MemStore>>,
    _rt: tokio::runtime::Runtime,
    /// What the disks hold, as boxes serve it over the network.
    served: Vec<Arc<DirStore>>,
    specs: Vec<String>,
    _dir: tempfile::TempDir,
}

impl World {
    fn new() -> World {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let fleet = Speaker::public(&key(200));
        let admins = vec![admin().public_key().to_openssh().unwrap()];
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
            ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &users.admin_bytes(&invite)).unwrap();
        users
            .submit(vec![users.admin_signed(&invite, signature.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({}))
            .unwrap();
        let way = FileDeviceKey::from_secret([2; 32]).signing_key();
        let owner = users.sign_up(&key(1), "ann", &key(5), &way, None).unwrap();
        let record = users.access_create(&owner, &way, &owner, Kind::Personal).unwrap();
        let mut ring = KeyRing::new(fleet, owner, Arc::new(way.clone()));
        ring.publish(&transport).unwrap();
        for _ in 0..3 {
            ring.sync(&users, &transport, &record).unwrap();
        }
        let disks: Vec<Arc<MemStore>> = (1..=3).map(|_| Arc::new(MemStore::retaining(64 << 20))).collect();
        let boxes = (1..=3u8)
            .zip(disks.clone())
            .map(|(i, store)| {
                if commonty_storage::protection::ON {
                    store.trust_shared(fleet, Speaker::public(&key(77))).unwrap();
                }
                BoxStore { home: Some(i.into()), region: Some(1), disk: [i; 32], store }
            })
            .collect();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let served: Vec<_> = (0..3).map(|i| Arc::new(DirStore::create(&dir.path().join(i.to_string())).unwrap())).collect();
        let specs = served
            .iter()
            .enumerate()
            .map(|(i, disk)| {
                let own = key(100 + i as u8);
                let public = Speaker::public(&own);
                let gate = SharedGate::new(public, fleet, Speaker::public(&key(77)), Arc::new(transport.clone()));
                let server = PieceServer::new(disk.clone(), own.clone(), &[], &[], &[], 1 << 20).with_shared(Arc::new(gate));
                let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
                let at = listener.local_addr().unwrap();
                rt.spawn(direct(listener, Arc::new(server), own));
                format!("net:{}?direct=http://{at}", hex::encode(public))
            })
            .collect();
        let namespace = Namespace { record: hex::encode(record), service: "files".into(), thing: hex::encode(SPACE) };
        World { users, transport, owner, way, ring: Mutex::new(ring), namespace, boxes, disks, _rt: rt, served, specs, _dir: dir }
    }

    fn asked(&self) -> Asked {
        let users = Users::new(Box::new(self.transport.clone()), Speaker::public(&key(200)), vec![admin().public_key().to_openssh().unwrap()]);
        users.set_names_key(Some(Speaker::public(&key(77))));
        Asked::new(Arc::new(users))
    }

    fn content<T>(&self, f: impl FnOnce(&mut Content<'_>) -> T) -> T {
        let mut ring = self.ring.lock().unwrap();
        let namespace = self.namespace.clone();
        let mut c = Content::open(&self.users, &self.transport, self.owner, &self.way, &mut ring, namespace, &self.boxes).unwrap();
        f(&mut c)
    }

    /// The boxes as a door reaches them, over the network.
    fn pieces(&self, dir: &Path, from: usize) -> Pieces {
        let boxes: Vec<_> = self.specs[from..].iter().map(|s| parse_spec(s).unwrap()).collect();
        let from = FromBoxes(Box::new(move |seed: &Key| {
            let signer = Arc::new(FileDeviceKey::from_secret(*seed));
            let store = |(to, routes): &(Key, _)| -> BoxStore {
                let store: Arc<dyn PieceStore> = Arc::new(RemoteStore::new(*to, signer.clone(), Clone::clone(routes)));
                BoxStore { disk: *to, home: None, region: None, store }
            };
            boxes.iter().map(store).collect()
        }));
        Pieces::new(dir.to_path_buf(), 64 << 20, 3, Box::new(from)).unwrap()
    }

    /// Seals `files` to the link and stores them, as a device does.
    fn put(&self, keys: &Keys, files: &[(&str, Vec<u8>)]) -> Parts {
        let mut pack = Vec::new();
        let mut list = List { kind: "files".into(), title: "Summer".into(), items: Vec::new() };
        for (name, data) in files {
            let whole = seal_part(1, pack.len() as u64, &mut data.as_slice(), &mut pack).unwrap();
            let parts = BTreeMap::from([(WHOLE.to_string(), whole)]);
            list.items.push(Item { name: name.to_string(), parts, about: json!({ "type": "image/jpeg" }) });
        }
        let sealed = list.seal(keys).unwrap();
        self.content(|c| {
            put_pack(c, &keys.id, LIST, &mut sealed.as_slice(), 5).unwrap();
            put_pack(c, &keys.id, 1, &mut pack.as_slice(), 5).unwrap();
            c.commit().unwrap();
        });
        for (disk, to) in self.disks.iter().zip(&self.served) {
            for name in disk.list("s/").unwrap().iter().filter(|n| n.contains("/pieces/")) {
                to.put(name, &disk.get(name).unwrap()).unwrap();
            }
        }
        self.content(|c| parts(c, &keys.id, 2, None)).unwrap()
    }

    fn send(&self, door: &Door, asked: &Asked, index: &Index, all: &[&Parts]) {
        let bytes = index.bytes();
        let by = Speaker::public(&self.way);
        let signature = sign(&self.users, &self.owner, &self.way, &bytes);
        // the clock's lock is let go before the door asks the Worker
        let now = *self.transport.now.lock().unwrap();
        stage(door, asked, &self.owner, &by, &bytes, &signature, now).unwrap();
        all.iter().for_each(|p| door.take_parts(&self.owner, &p.bytes()).unwrap());
    }

    /// What a browser gets of a pack, or what the door says.
    fn fetch(&self, door: &Door, pieces: &Pieces, id: &Key, (pack, from, to): (u32, u64, u64), now: u64) -> Result<Vec<u8>, String> {
        let req = Request { account: self.owner, id: *id, pack, from, to, proof: None, address: [192, 0, 2, 1].into() };
        match door.serve(&req, now) {
            Answer::Bytes(chunks, _seat) => {
                let got = chunks.iter().map(|(c, a, b)| pieces.read(&self.owner, c, *a, *b, now));
                Ok(got.collect::<Option<Vec<_>>>().ok_or("no box has it")?.concat())
            }
            other => Err(format!("{other:?}")),
        }
    }
}

fn index(number: u64, links: &[(&Keys, &Parts)]) -> Index {
    Index { number, links: links.iter().map(|(k, p)| (hex::encode(k.id), p.entry(0, k.lock()))).collect::<BTreeMap<_, _>>() }
}

fn has(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w == part)
}

#[test]
fn a_stranger_opens_a_link_and_no_box_learns_a_name_or_a_byte() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let (asked, link) = (w.asked(), Link::new(w.owner).unwrap());
    let keys = link.keys(None);
    // text that does not compress away, over more than one stored chunk
    let film: Vec<u8> = (0..60_000u32).flat_map(|i| format!("the beach {i};").into_bytes()).collect();
    assert!(film.len() > 900_000);
    let files = [("Summer/beach.mp4", film.clone()), ("Summer/empty", Vec::new()), ("oma.jpg", film[..5000].to_vec())];
    let p = w.put(&keys, &files);
    let door = Door::new(dir.path().join("door"), Box::new(asked.clone())).unwrap();
    let pieces = w.pieces(&dir.path().join("cache"), 0);
    let first = index(next_number(&w.users, &w.owner).unwrap(), &[(&keys, &p)]);
    w.send(&door, &asked, &first, &[&p]);
    assert!(w.fetch(&door, &pieces, &keys.id, (LIST, 0, 9), 0).unwrap_err().starts_with("Later"), "not ordered yet");
    order(&w.users, &w.owner, &w.way, &first).unwrap();

    // the browser: from the address alone
    let there = Link::read(&link.address("links.example.org")).unwrap().keys(None);
    let len = |pack: usize| p.packs[pack].iter().map(|c| c.len).sum::<u64>();
    let list = List::open(&w.fetch(&door, &pieces, &there.id, (LIST, 0, len(0)), 100).unwrap(), &there).unwrap();
    assert_eq!(list.items.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Summer/beach.mp4", "Summer/empty", "oma.jpg"]);
    for (f, (_, data)) in list.items.iter().zip(&files) {
        let whole: &Sealed = &f.parts[WHOLE];
        let (from, to) = (whole.at, whole.at + sealed_len(whole.size));
        let sealed = w.fetch(&door, &pieces, &there.id, (whole.pack, from, to), 100).unwrap();
        assert!(whole.open_all(&sealed).unwrap() == *data);
    }

    // everything any box holds: the pieces, what the door was given, its cache
    let mut held: Vec<Vec<u8>> = Vec::new();
    for b in &w.boxes {
        held.extend(b.store.list("s/").unwrap().iter().map(|n| b.store.get(n).unwrap()));
    }
    let mut dirs = vec![dir.path().to_path_buf()];
    while let Some(d) = dirs.pop() {
        for f in std::fs::read_dir(d).unwrap().map(|f| f.unwrap().path()) {
            if f.is_dir() { dirs.push(f) } else { held.push(std::fs::read(f).unwrap()) }
        }
    }
    assert!(held.len() > 6);
    let secrets = [&b"the beach 1"[..], b"oma.jpg", b"Summer", hex::encode(keys.list.as_slice()).as_bytes(), keys.list.as_slice()].map(<[u8]>::to_vec);
    for h in &held {
        assert!(!secrets.iter().any(|s| has(h, s)));
    }
    // nor do the doors' openers, which give the stored chunks, give more
    let chunks: Vec<u8> = p.packs.iter().flatten().flat_map(|c| pieces.read(&w.owner, c, 0, c.len, 100).unwrap()).collect();
    assert!(!secrets.iter().any(|s| has(&chunks, s)));

    // one box gone: the others have it
    let fresh = w.pieces(&dir.path().join("cache2"), 1);
    assert!(w.fetch(&door, &fresh, &there.id, (1, 0, 5000), 101).is_ok());
}

#[test]
fn ending_a_link_ends_it_and_the_others_stay() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let asked = w.asked();
    let door = |name: &str| Door::new(dir.path().join(name), Box::new(asked.clone())).unwrap();
    let (here, away) = (door("here"), door("away"));
    let pieces = w.pieces(&dir.path().join("cache"), 0);
    let (one, two) = (Link::new(w.owner).unwrap().keys(None), Link::new(w.owner).unwrap().keys(None));
    let (p, q) = (w.put(&one, &[("a", vec![1; 5000])]), w.put(&two, &[("b", vec![2; 5000])]));
    let both = index(1, &[(&one, &p), (&two, &q)]);
    [&here, &away].iter().for_each(|d| w.send(d, &asked, &both, &[&p, &q]));
    order(&w.users, &w.owner, &w.way, &both).unwrap();
    for d in [&here, &away] {
        assert!(w.fetch(d, &pieces, &one.id, (1, 0, 9), 100).is_ok() && w.fetch(d, &pieces, &two.id, (1, 0, 9), 100).is_ok());
    }
    // one box and one door cannot be reached while it ends
    w.disks[2].offline.store(true, Ordering::SeqCst);
    let less = index(next_number(&w.users, &w.owner).unwrap(), &[(&two, &q)]);
    w.send(&here, &asked, &less, &[]);
    order(&w.users, &w.owner, &w.way, &less).unwrap();
    let now = 100 + FRESH;
    assert_eq!(w.fetch(&here, &pieces, &one.id, (1, 0, 9), now), Err("Nothing".into()));
    assert!(w.fetch(&away, &pieces, &one.id, (1, 0, 9), now).is_err());
    assert!(w.fetch(&here, &pieces, &two.id, (1, 0, 9), now).is_ok());
    w.disks[2].offline.store(false, Ordering::SeqCst);
    assert!(w.fetch(&away, &pieces, &one.id, (1, 0, 9), now + 1000).is_err(), "back, it asks before it serves");
    // its bytes leave the space, and nothing else does
    w.content(|c| {
        remove_packs(c, &one.id).unwrap();
        c.commit().unwrap();
        assert!(c.entries().iter().all(|e| e.name.starts_with(&hex::encode(two.id))) && c.entries().len() == 2);
    });
    // another device that still thinks the first index holds changes nothing
    assert!(order(&w.users, &w.owner, &w.way, &both).is_err());
}

#[test]
fn only_a_members_own_device_gives_a_door_anything() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let asked = w.asked();
    let door = Door::new(dir.path().join("door"), Box::new(asked.clone())).unwrap();
    let now = *w.transport.now.lock().unwrap();
    let i = index(1, &[]).bytes();
    let give = |account: &Key, by: &SigningKey, bytes: &[u8], signature: [u8; 64]| {
        stage(&door, &asked, account, &Speaker::public(by), bytes, &signature, now)
    };
    let good = sign(&w.users, &w.owner, &w.way, &i);
    let stranger = key(66);
    assert_eq!(give(&w.owner, &stranger, &i, sign(&w.users, &w.owner, &stranger, &i)), Err(Refused::Unknown));
    let own = Speaker::public(&stranger);
    assert_eq!(give(&own, &stranger, &i, sign(&w.users, &own, &stranger, &i)), Err(Refused::Unknown));
    assert_eq!(give(&w.owner, &w.way, b"other bytes", good), Err(Refused::Unknown));
    assert_eq!(give(&own, &w.way, &i, sign(&w.users, &own, &w.way, &i)), Err(Refused::Unknown), "nor for another member");
    assert_eq!(give(&w.owner, &w.way, &i, good), Ok(vec![]));
    assert_ne!(list_id(&w.owner), list_id(&own));
    assert!(door_is_quiet(&door, &w.owner));
}

fn door_is_quiet(door: &Door, account: &Key) -> bool {
    let req = Request { account: *account, id: [1; 32], pack: 0, from: 0, to: 1, proof: None, address: [192, 0, 2, 1].into() };
    matches!(door.serve(&req, ASK), Answer::Later(_) | Answer::Nothing)
}

/// The users service as it is when only its answers on indexes come through.
struct NoNames(Transport);

impl commonty_accounts::transport::Transport for NoNames {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<commonty_accounts::transport::Answer, String> {
        if path.starts_with("/v1/ordered/") {
            return self.0.call(method, path, body);
        }
        Err("cannot be reached".into())
    }
}

#[test]
fn a_door_that_cannot_read_the_names_takes_nobody_for_gone() {
    let w = World::new();
    let users = Users::new(Box::new(NoNames(w.transport.clone())), Speaker::public(&key(200)), vec![admin().public_key().to_openssh().unwrap()]);
    users.set_names_key(Some(Speaker::public(&key(77))));
    assert!(Asked::new(Arc::new(users)).orders(&[w.owner]).is_none(), "no answer, not: no member");
    let index = index(1, &[]);
    order(&w.users, &w.owner, &w.way, &index).unwrap();
    let (orders, _) = w.asked().orders(&[w.owner, [3; 32]]).unwrap();
    assert!(orders[0].is_some_and(|o| o.number == 1 && !o.public) && orders[1].is_none());
}
