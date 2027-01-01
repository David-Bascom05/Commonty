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
use commonty_links::added::{seal_added, size_of, Opening, Owner, HEAD};
use commonty_links::door::{Answer, Door, Given, Refused, Request, Worker as _, ASK, FRESH};
use commonty_links::inbox::Room;
use commonty_links::index::{digest, Entry as Listed, Index, Parts, MOST_LINKS, MOST_PARTS};
use commonty_links::link::{Key, Keys, Link};
use commonty_links::pieces::Pieces;
use commonty_links::seal::{seal_part, sealed_len, Item, List, Sealed, WHOLE};
use commonty_links_boxes::serving::{run, Config};
use commonty_links_boxes::{current, list_id, more_pack, pack_there, parts, put_pack, remove_packs, renewed, sign, stage, waiting, Asked, Next};
use commonty_storage::{
    boxes::{DirStore, MemStore, PieceStore},
    keys::FileDeviceKey,
};
use commonty_storage_net::remote::parse_spec;
use commonty_storage_net::{remote::RemoteStore, server::PieceServer, service::direct, shared::SharedGate};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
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
        let mut next = 0;
        let n = 0;
        let mut pack = Vec::new();
        let mut list = List { kind: "files".into(), title: "Summer".into(), items: Vec::new(), coming: 0, adds: None, opens: 0 };
        for (name, data) in files {
            let whole = seal_part(n, pack.len() as u64, &mut data.as_slice(), &mut pack).unwrap();
            let parts = BTreeMap::from([(WHOLE.to_string(), whole)]);
            list.items.push(Item { name: name.to_string(), parts, about: json!({ "type": "image/jpeg" }) });
        }
        let sealed = list.seal(keys).unwrap();
        let list = self.content(|c| {
            assert_eq!(put_pack(c, &keys.id, &mut next, &mut pack.as_slice(), 5).unwrap(), n);
            let list = put_pack(c, &keys.id, &mut next, &mut sealed.as_slice(), 5).unwrap();
            c.commit().unwrap();
            list
        });
        self.serve_new();
        self.content(|c| parts(c, &keys.id, list, &BTreeSet::from([n]), next, None)).unwrap()
    }

    /// What the disks have, on the boxes of the network too.
    fn serve_new(&self) {
        for (disk, to) in self.disks.iter().zip(&self.served) {
            for name in disk.list("s/").unwrap().iter().filter(|n| n.contains("/pieces/")) {
                to.put(name, &disk.get(name).unwrap()).unwrap();
            }
        }
    }

    /// Orders what comes after `base`.
    fn next(&self, base: Option<&Index>, links: &[(&Keys, &Parts)]) -> Result<Next, String> {
        Next::new(&self.users, &self.owner, base, entries(links))
    }

    fn order(&self, next: &Next) {
        next.order(&self.users, &self.owner, &self.way).unwrap();
    }

    fn send(&self, door: &Door, asked: &Asked, index: &Index, all: &[&Parts]) {
        let bytes = index.bytes();
        let by = Speaker::public(&self.way);
        let signature = sign(&self.users, &self.owner, &self.way, &digest(&bytes));
        // the clock's lock is let go before the door asks the Worker
        let now = *self.transport.now.lock().unwrap();
        stage(door, asked, &self.owner, &by, &bytes, &signature, now).unwrap();
        all.iter().for_each(|p| door.take_parts(&self.owner, &p.bytes()).unwrap());
    }

    /// What a browser gets of a pack, or what the door says.
    fn fetch(&self, door: &Door, pieces: &Pieces, id: &Key, (pack, from, to): (Option<u32>, u64, u64), now: u64) -> Result<Vec<u8>, String> {
        let req = Request { id: *id, pack, from, to, proof: None, opening: None, address: [192, 0, 2, 1].into() };
        match door.serve(&req, now) {
            Answer::Bytes(given) => {
                let Given { account, chunks, seat: _seat, .. } = *given;
                assert_eq!(account, self.owner);
                let got = chunks.iter().map(|(c, a, b)| pieces.read(&self.owner, c, *a, *b, now));
                Ok(got.collect::<Option<Vec<_>>>().ok_or("no box has it")?.concat())
            }
            other => Err(format!("{other:?}")),
        }
    }
}

fn entries(links: &[(&Keys, &Parts)]) -> BTreeMap<String, Listed> {
    links.iter().map(|(k, p)| (hex::encode(k.id), p.entry(0, k.lock()))).collect()
}

fn index(number: u64, links: &[(&Keys, &Parts)]) -> Index {
    Index { number, links: entries(links) }
}

fn has(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w == part)
}

#[test]
fn a_stranger_opens_a_link_and_no_box_learns_a_name_or_a_byte() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let (asked, link) = (w.asked(), Link::new().unwrap());
    let keys = link.keys(None);
    // text that does not compress away, over more than one stored chunk
    let film: Vec<u8> = (0..60_000u32).flat_map(|i| format!("the beach {i};").into_bytes()).collect();
    assert!(film.len() > 900_000);
    let files = [("Summer/beach.mp4", film.clone()), ("Summer/empty", Vec::new()), ("oma.jpg", film[..5000].to_vec())];
    let p = w.put(&keys, &files);
    let door = Door::new(dir.path().join("door"), room(), Box::new(asked.clone())).unwrap();
    let pieces = w.pieces(&dir.path().join("cache"), 0);
    let first = w.next(None, &[(&keys, &p)]).unwrap();
    w.send(&door, &asked, first.index(), &[&p]);
    assert!(w.fetch(&door, &pieces, &keys.id, (None, 0, 9), 0).unwrap_err().starts_with("Later"), "not ordered yet");
    w.order(&first);

    // the browser: from the address alone
    let there = Link::read(&link.address("links.example.org")).unwrap().keys(None);
    let list = List::open(&w.fetch(&door, &pieces, &there.id, (None, 0, p.len_of(p.list).unwrap()), 100).unwrap(), &there).unwrap();
    assert_eq!(list.items.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Summer/beach.mp4", "Summer/empty", "oma.jpg"]);
    for (f, (_, data)) in list.items.iter().zip(&files) {
        let whole: &Sealed = &f.parts[WHOLE];
        let (from, to) = (whole.at, whole.at + sealed_len(whole.size));
        let sealed = w.fetch(&door, &pieces, &there.id, (Some(whole.pack), from, to), 100).unwrap();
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
    let chunks: Vec<u8> = p.packs.values().flatten().flat_map(|c| pieces.read(&w.owner, c, 0, c.len, 100).unwrap()).collect();
    assert!(!secrets.iter().any(|s| has(&chunks, s)));

    // one box gone: the others have it
    let fresh = w.pieces(&dir.path().join("cache2"), 1);
    assert!(w.fetch(&door, &fresh, &there.id, (Some(0), 0, 5000), 101).is_ok());
}

#[test]
fn ending_a_link_ends_it_and_the_others_stay() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let asked = w.asked();
    let door = |name: &str| Door::new(dir.path().join(name), room(), Box::new(asked.clone())).unwrap();
    let (here, away) = (door("here"), door("away"));
    let pieces = w.pieces(&dir.path().join("cache"), 0);
    let (one, two) = (Link::new().unwrap().keys(None), Link::new().unwrap().keys(None));
    let (p, q) = (w.put(&one, &[("a", vec![1; 5000])]), w.put(&two, &[("b", vec![2; 5000])]));
    let both = w.next(None, &[(&one, &p), (&two, &q)]).unwrap();
    [&here, &away].iter().for_each(|d| w.send(d, &asked, both.index(), &[&p, &q]));
    w.order(&both);
    for d in [&here, &away] {
        assert!(w.fetch(d, &pieces, &one.id, (Some(0), 0, 9), 100).is_ok() && w.fetch(d, &pieces, &two.id, (Some(0), 0, 9), 100).is_ok());
    }
    // one box and one door cannot be reached while it ends
    w.disks[2].offline.store(true, Ordering::SeqCst);
    let less = w.next(Some(both.index()), &[(&two, &q)]).unwrap();
    w.send(&here, &asked, less.index(), &[]);
    w.order(&less);
    let now = 100 + FRESH;
    assert_eq!(w.fetch(&here, &pieces, &one.id, (Some(0), 0, 9), now), Err("Nothing".into()));
    assert!(w.fetch(&away, &pieces, &one.id, (Some(0), 0, 9), now).is_err());
    assert!(w.fetch(&here, &pieces, &two.id, (Some(0), 0, 9), now).is_ok());
    w.disks[2].offline.store(false, Ordering::SeqCst);
    assert!(w.fetch(&away, &pieces, &one.id, (Some(0), 0, 9), now + 1000).is_err(), "back, it asks before it serves");
    // its bytes leave the space, and nothing else does
    w.content(|c| {
        remove_packs(c, &one.id, &BTreeSet::new()).unwrap();
        c.commit().unwrap();
        assert!(c.entries().iter().all(|e| e.name.starts_with(&hex::encode(two.id))) && c.entries().len() == 2);
    });
    // another device that still thinks the first index holds changes nothing
    assert!(both.order(&w.users, &w.owner, &w.way).is_err());
}

#[test]
fn a_device_with_an_old_list_does_not_bring_an_ended_link_back() {
    let w = World::new();
    let (ended, kept, new) = (Link::new().unwrap().keys(None), Link::new().unwrap().keys(None), Link::new().unwrap().keys(None));
    let p = w.put(&ended, &[("a", vec![1; 5000])]);
    let first = w.next(None, &[(&ended, &p), (&kept, &p)]).unwrap();
    w.order(&first);
    // two devices hold that list; one ends a link
    let less = w.next(Some(first.index()), &[(&kept, &p)]).unwrap();
    let late = w.next(Some(first.index()), &[(&ended, &p), (&kept, &p), (&new, &p)]).unwrap();
    w.order(&less);
    // the other adds one to what it knows: made before, or made now, whatever
    // number the Worker has
    assert!(late.order(&w.users, &w.owner, &w.way).is_err());
    assert!(w.next(Some(first.index()), &[(&ended, &p), (&new, &p)]).is_err());
    assert!(w.next(None, &[(&ended, &p)]).is_err(), "nor one that knows of none");
    let renumbered = Index { number: 2, ..first.index().clone() };
    assert!(w.next(Some(&renumbered), &[(&ended, &p)]).is_err(), "nor by its number alone");
    let again = w.next(Some(less.index()), &[(&kept, &p), (&new, &p)]).unwrap();
    w.order(&again);
    // and a retry of the same order is no harm
    w.order(&again);
}

#[test]
fn what_no_door_would_read_is_never_ordered() {
    let w = World::new();
    let entry = Listed { until: 0, lock: None, parts: hex::encode([1; 32]), parts_len: 9, adds: false, opens: 0 };
    let next = |n: usize, entry: &Listed| {
        let links = (0..n).map(|i| (hex::encode(digest(&i.to_be_bytes())), entry.clone())).collect();
        Next::new(&w.users, &w.owner, None, links)
    };
    assert!(next(MOST_LINKS + 1, &entry).is_err());
    assert!(next(5, &Listed { parts_len: MOST_PARTS, ..entry.clone() }).is_err(), "more parts than a door takes");
    let most = next(MOST_LINKS, &entry).unwrap();
    assert!(Index::read(&most.index().bytes()).is_some());
}

#[test]
fn a_link_follows_a_folder_and_writes_no_pack_twice() {
    let w = World::new();
    let keys = Link::new().unwrap().keys(None);
    let p = w.put(&keys, &[("a", vec![1; 5000])]);
    assert_eq!((p.packs.keys().copied().collect::<Vec<_>>(), p.list, p.next), (vec![0, 1], 1, 2));
    // the file is gone from the folder, and another came
    let mut next = p.next;
    let put = |c: &mut Content<'_>, next: &mut u32, byte: u8| put_pack(c, &keys.id, next, &mut &[byte; 6000][..], 6).unwrap();
    let (file, list) = w.content(|c| {
        let both = (put(c, &mut next, 2), put(c, &mut next, 3));
        c.commit().unwrap();
        both
    });
    assert_eq!((file, list, next), (2, 3, 4));
    let q = w.content(|c| {
        let q = parts(c, &keys.id, list, &BTreeSet::from([file]), next, Some(&p)).unwrap();
        remove_packs(c, &keys.id, &q.packs.keys().copied().collect()).unwrap();
        c.commit().unwrap();
        assert_eq!(c.entries().len(), 2);
        q
    });
    assert_eq!(q.packs.keys().copied().collect::<Vec<_>>(), [2, 3]);
    // a change that stopped half way: its number is passed over, not written on
    let mut next = q.next;
    w.content(|c| (put(c, &mut next, 4), c.commit().unwrap()));
    let mut again = q.next;
    assert_eq!(w.content(|c| put(c, &mut again, 5)), 5);
}

#[test]
fn a_long_pack_is_stored_in_steps() {
    let w = World::new();
    let id = [7; 32];
    let all: Vec<u8> = (0..(5u32 << 19)).map(|i| (i / 11) as u8).collect();
    let mut next = 0;
    let pack = w.content(|c| (put_pack(c, &id, &mut next, &mut &all[..1 << 20], 5).unwrap(), c.commit().unwrap()).0);
    // on from where it is, and from nowhere else
    w.content(|c| {
        assert_eq!(pack_there(c, &id, pack), Some((1 << 20, 5)));
        assert!(more_pack(c, &id, pack, 0, &mut &all[..], 6).is_err());
        assert!(more_pack(c, &id, pack + 1, 0, &mut &all[..], 6).is_err());
        more_pack(c, &id, pack, 1 << 20, &mut &all[1 << 20..], 6).unwrap();
        c.commit().unwrap();
        assert_eq!(pack_there(c, &id, pack), Some((all.len() as u64, 6)));
        // it ends between two chunks: whole
        assert!(more_pack(c, &id, pack, all.len() as u64, &mut &all[..9], 7).is_err());
        assert!(c.get(&format!("{}/{pack}", hex::encode(id))).unwrap() == all);
    });
}

#[test]
fn links_go_on_when_a_device_of_the_member_is_taken_away() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let asked = w.asked();
    let door = Door::new(dir.path().join("door"), room(), Box::new(asked.clone())).unwrap();
    // a second device, in the key group
    let second = key(3);
    w.users.add_way(&w.owner, &w.way, &second, 0, None).unwrap();
    let mut ring = KeyRing::new(Speaker::public(&key(200)), w.owner, Arc::new(second.clone()));
    let mut record = [0; 32];
    hex::decode_to_slice(&w.namespace.record, &mut record).unwrap();
    let settle = |ring: Option<&mut KeyRing>| {
        let mut own = w.ring.lock().unwrap();
        own.sync(&w.users, &w.transport, &record).unwrap();
        if let Some(r) = ring {
            r.sync(&w.users, &w.transport, &record).unwrap();
        }
    };
    ring.publish(&w.transport).unwrap();
    (0..4).for_each(|_| settle(Some(&mut ring)));

    let keys = Link::new().unwrap().keys(None);
    let p = w.put(&keys, &[("a", (0..700_000u32).map(|i| (i / 9) as u8).collect())]);
    let first = w.next(None, &[(&keys, &p)]).unwrap();
    w.send(&door, &asked, first.index(), &[&p]);
    w.order(&first);
    let span = (Some(0), 0, 5000);
    let before = w.fetch(&door, &w.pieces(&dir.path().join("c1"), 0), &keys.id, span, 100).unwrap();
    assert!(w.content(|c| current(c, &keys.id, &p)).unwrap());

    // the second device is lost and taken away: the space's reader key moves
    // (one device asks for it, and the recovery key does it at once)
    for by in [&w.way, &key(5)] {
        w.users.remove_way(&w.owner, by, &Speaker::public(&second)).unwrap();
    }
    (0..4).for_each(|_| settle(None));
    assert!(!w.content(|c| current(c, &keys.id, &p)).unwrap(), "seen by any device that looks");
    // the openers the door has read nothing more from the boxes
    let late = w.pieces(&dir.path().join("c3"), 0);
    let stops = || w.fetch(&door, &late, &keys.id, span, 101).is_err();
    let waits = std::time::Instant::now();
    while !stops() {
        assert!(waits.elapsed().as_secs() < 30, "the boxes ask at most ten seconds later");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let _ = std::fs::remove_dir_all(dir.path().join("c3"));
        std::fs::create_dir_all(dir.path().join("c3")).unwrap();
    }

    // renewed, with not one chunk read: every box is away meanwhile
    let q = w.content(|c| {
        w.disks.iter().for_each(|d| d.offline.store(true, Ordering::SeqCst));
        let q = renewed(c, &keys.id, &p);
        w.disks.iter().for_each(|d| d.offline.store(false, Ordering::SeqCst));
        q.unwrap()
    });
    let hashes = |p: &Parts| p.packs.values().flatten().map(|c| c.hash.clone()).collect::<Vec<_>>();
    assert!(hashes(&p) == hashes(&q) && p != q);
    let second = w.next(Some(first.index()), &[(&keys, &q)]).unwrap();
    w.send(&door, &asked, second.index(), &[&q]);
    w.order(&second);
    let fresh = w.pieces(&dir.path().join("c2"), 0);
    assert_eq!(w.fetch(&door, &fresh, &keys.id, span, 200).unwrap(), before);
    assert!(w.content(|c| current(c, &keys.id, &q)).unwrap());
}

#[test]
fn only_a_members_own_device_gives_a_door_anything() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let asked = w.asked();
    let door = Door::new(dir.path().join("door"), room(), Box::new(asked.clone())).unwrap();
    let now = *w.transport.now.lock().unwrap();
    let i = index(1, &[]).bytes();
    let give = |account: &Key, by: &SigningKey, bytes: &[u8], signature: [u8; 64]| {
        stage(&door, &asked, account, &Speaker::public(by), bytes, &signature, now)
    };
    let good = sign(&w.users, &w.owner, &w.way, &digest(&i));
    let stranger = key(66);
    assert_eq!(give(&w.owner, &stranger, &i, sign(&w.users, &w.owner, &stranger, &digest(&i))), Err(Refused::Unknown));
    let own = Speaker::public(&stranger);
    assert_eq!(give(&own, &stranger, &i, sign(&w.users, &own, &stranger, &digest(&i))), Err(Refused::Unknown));
    assert_eq!(give(&w.owner, &w.way, b"other bytes", good), Err(Refused::Unknown));
    assert_eq!(give(&own, &w.way, &i, sign(&w.users, &own, &w.way, &digest(&i))), Err(Refused::Unknown), "nor for another member");
    assert_eq!(give(&w.owner, &w.way, &i, good), Ok(vec![]));
    assert_ne!(list_id(&w.owner), list_id(&own));
    assert!(door_is_quiet(&door));
}

fn door_is_quiet(door: &Door) -> bool {
    let req = Request { id: [1; 32], pack: None, from: 0, to: 1, proof: None, opening: None, address: [192, 0, 2, 1].into() };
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
    w.order(&w.next(None, &[]).unwrap());
    let (orders, _) = w.asked().orders(&[w.owner, [3; 32]]).unwrap();
    assert!(orders[0].is_some_and(|o| o.number == 1 && !o.public) && orders[1].is_none());
}

/// The door's own program, on a port of its own.
struct Running {
    at: String,
    _dir: tempfile::TempDir,
}

fn room() -> Room {
    Room { most: 20 << 30, spare: 0, free: Box::new(|| Ok(u64::MAX)) }
}

impl Running {
    fn new(w: &World) -> Running {
        Running::keeping(w, 0)
    }

    /// With so much of its disk kept free.
    fn keeping(w: &World, spare: u64) -> Running {
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("page");
        std::fs::create_dir_all(page.join("site")).unwrap();
        std::fs::write(page.join("index.html"), "<script type=\"module\" src=\"/_/site/a.js\"></script>").unwrap();
        std::fs::write(page.join("site/a.js"), "let a;").unwrap();
        std::fs::write(page.join("site/a.js.gz"), "let a, smaller").unwrap();
        std::fs::write(page.join("site/notes.txt"), "not a page's file").unwrap();
        let listener = w._rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let config = Config {
            listen: listener.local_addr().unwrap(),
            users_url: String::new(),
            fleet: hex::encode(Speaker::public(&key(200))),
            names_key: hex::encode(Speaker::public(&key(77))),
            admins: vec![admin().public_key().to_openssh().unwrap()],
            boxes: w.specs.clone(),
            state: dir.path().join("state"),
            cache: dir.path().join("cache"),
            cache_bytes: 64 << 20,
            added_bytes: 20 << 30,
            spare_bytes: spare,
            page,
            tunnelled: true,
        };
        let at = format!("http://{}", config.listen);
        w._rt.spawn(run(config, Box::new(w.transport.clone()), listener));
        Running { at, _dir: dir }
    }

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).build().new_agent()
    }

    fn get(&self, path: &str, headers: &[(&str, &str)]) -> (u16, ureq::http::HeaderMap, Vec<u8>) {
        let mut ask = Running::agent().get(format!("{}{path}", self.at));
        for (name, value) in headers {
            ask = ask.header(*name, *value);
        }
        let mut r = ask.call().unwrap();
        let body = r.body_mut().with_config().limit(1 << 30).read_to_vec().unwrap();
        (r.status().as_u16(), r.headers().clone(), body)
    }

    fn put(&self, path: &str, headers: &[(&str, String)], body: &[u8]) -> (u16, String) {
        let mut ask = Running::agent().put(format!("{}{path}", self.at));
        for (name, value) in headers {
            ask = ask.header(*name, value);
        }
        let mut r = ask.send(body).unwrap();
        (r.status().as_u16(), r.body_mut().read_to_string().unwrap())
    }

    fn give(&self, w: &World, by: &SigningKey, index: &Index) -> (u16, String) {
        let bytes = index.bytes();
        let path = format!("/v1/index/{}/{}", hex::encode(w.owner), hex::encode(commonty_links::index::digest(&bytes)));
        let signature = hex::encode(sign(&w.users, &w.owner, by, &digest(&bytes)));
        self.put(&path, &[("link-by", hex::encode(Speaker::public(by))), ("link-signature", signature)], &bytes)
    }
}

#[test]
fn a_box_answers_a_browser_and_a_device_over_http() {
    let w = World::new();
    let door = Running::new(&w);
    let link = Link::new().unwrap();
    let keys = link.keys(Some("a word"));
    let data: Vec<u8> = (0..700_000u32).map(|i| (i / 7) as u8).collect();
    let p = w.put(&keys, &[("a.jpg", data.clone())]);
    let next = w.next(None, &[(&keys, &p)]).unwrap();
    let first = next.index().clone();

    // a device: strangers are told nothing, not even that there is such a place
    assert_eq!(door.give(&w, &key(66), &first).0, 404);
    let (account, name) = (hex::encode(w.owner), hex::encode(commonty_links::index::digest(&p.bytes())));
    let to = format!("/v1/parts/{account}/{name}");
    assert_eq!(door.put(&to, &[], &p.bytes()).0, 404, "no index names them");
    assert_eq!(door.give(&w, &w.way, &first), (200, format!("[\"{name}\"]")));
    assert_eq!(door.put(&to, &[], b"others").0, 404);
    assert_eq!(door.put(&to, &[], &vec![0; p.bytes().len() + 1]).0, 400);
    assert_eq!(door.put(&to, &[], &p.bytes()).0, 204);
    assert_eq!(door.give(&w, &w.way, &first), (200, "[]".into()));
    w.order(&next);
    // another device of the member's can have it back, and nobody else
    let index_at = format!("/v1/index/{account}/{}", hex::encode(digest(&first.bytes())));
    let back = |by: &SigningKey| {
        let (by_key, signature) = (hex::encode(Speaker::public(by)), hex::encode(sign(&w.users, &w.owner, by, &digest(&first.bytes()))));
        door.get(&index_at, &[("link-by", by_key.as_str()), ("link-signature", signature.as_str())])
    };
    let (status, _, bytes) = back(&w.way);
    assert!(status == 200 && bytes == first.bytes());
    assert_eq!((back(&key(66)).0, door.get(&index_at, &[]).0), (404, 404));

    // the page and its files, and nothing else on the disk
    let (status, headers, html) = door.get("/", &[]);
    let rules = headers["content-security-policy"].to_str().unwrap();
    assert!(status == 200 && rules.starts_with("default-src 'none'; script-src 'self';") && !rules.contains("http") && !rules.contains("unsafe"));
    assert_eq!(headers["referrer-policy"], "no-referrer");
    let html = String::from_utf8(html).unwrap();
    let src = html.split('"').find(|s| s.starts_with("/_/v-")).unwrap();
    let (status, headers, js) = door.get(src, &[]);
    assert!(status == 200 && js == b"let a;" && headers["cache-control"].to_str().unwrap().contains("immutable"));
    assert!(!door.get("/_/site/a.js", &[]).1["cache-control"].to_str().unwrap().contains("immutable"));
    // smaller for who takes it, and said so
    let (_, headers, js) = door.get(src, &[("accept-encoding", "br, gzip")]);
    assert!(js == b"let a, smaller" && headers["content-encoding"] == "gzip" && headers["vary"] == "accept-encoding" && headers["content-type"].to_str().unwrap().starts_with("text/javascript"));
    assert!(door.get(src, &[("accept-encoding", "br, xgzip")]).1.get("content-encoding").is_none());
    for not in ["/_/site/a.js.gz", "/_/site/notes.txt", "/_/index.html", "/_/..%2fstate", "/_/v-x/..%2f..%2fstate", "/v1/packs/x/0?from=0&to=9", "/anything"] {
        assert_eq!(door.get(not, &[]).0, 404, "{not}");
    }

    // a browser
    let at = |pack: &str, span: &str| format!("/v1/packs/{}/{pack}?{span}", hex::encode(keys.id));
    let proof = hex::encode(keys.proof.unwrap());
    let known = [("link-proof", proof.as_str()), ("cf-connecting-ip", "192.0.2.7")];
    let mut got = door.get(&at("list", "from=0&to=4096"), &known);
    // ordered moments ago, and the door asks again within seconds
    for _ in 0..200 {
        if got.0 != 429 { break }
        assert!(got.1.contains_key("retry-after"));
        std::thread::sleep(std::time::Duration::from_millis(100));
        got = door.get(&at("list", "from=0&to=4096"), &known);
    }
    let (status, headers, sealed) = got;
    assert_eq!(status, 200);
    for (name, value) in [("content-type", "application/octet-stream"), ("content-disposition", "attachment"), ("x-content-type-options", "nosniff"), ("content-security-policy", "sandbox; default-src 'none'")] {
        assert_eq!(headers[name], value);
    }
    assert!(headers["cache-control"].to_str().unwrap().contains("no-store"));
    assert_eq!(headers["link-length"], sealed.len().to_string().as_str());
    let list = List::open(&sealed, &keys).unwrap();
    let whole = &list.items[0].parts[WHOLE];
    let (status, _, sealed) = door.get(&at("0", &format!("from=0&to={}", sealed_len(whole.size))), &known);
    assert!(status == 200 && whole.open_all(&sealed).unwrap() == data);
    assert_eq!(door.get(&at("0", "from=99999999&to=100000000"), &known).0, 404);
    assert_eq!(door.get(&at("list", "from=0&to=4096"), &[]).0, 401, "the password is asked for");
    assert_eq!(door.get(&at("list", "from=0&to=4096"), &[("link-proof", &"0".repeat(64))]).0, 401);
}

#[test]
fn strangers_who_send_slowly_keep_no_device_out() {
    use std::io::Write;
    let w = World::new();
    let door = Running::new(&w);
    let host = door.at.strip_prefix("http://").unwrap();
    let account = hex::encode(w.owner);
    let held: Vec<_> = (0..20)
        .map(|i| {
            let mut s = std::net::TcpStream::connect(host).unwrap();
            let what = if i % 2 == 0 { "index" } else { "parts" };
            write!(s, "PUT /v1/{what}/{account}/{} HTTP/1.1\r\nhost: x\r\nlink-by: {account}\r\nlink-signature: {}\r\ncontent-length: 999\r\n\r\nx", "1".repeat(64), "2".repeat(128)).unwrap();
            s
        })
        .collect();
    assert_eq!(door.give(&w, &w.way, &index(1, &[])).0, 200);
    drop(held);
}

#[test]
fn a_door_whose_disk_is_nearly_full_says_that_there_is_no_room() {
    let w = World::new();
    // no disk has so much free
    let door = Running::keeping(&w, u64::MAX);
    let keys = Link::new().unwrap().keys(None);
    let p = w.put(&keys, &[("a.jpg", b"a".to_vec())]);
    let links = entries(&[(&keys, &p)]).into_iter().map(|(id, e)| (id, Listed { adds: true, ..e })).collect();
    let next = Next::new(&w.users, &w.owner, None, links).unwrap();
    // what a member's own devices send is not a stranger's
    assert_eq!(door.give(&w, &w.way, next.index()).0, 200);
    assert_eq!(door.put(&format!("/v1/parts/{}/{}", hex::encode(w.owner), hex::encode(digest(&p.bytes()))), &[], &p.bytes()).0, 204);
    w.order(&next);
    let sealed = seal_added(&Owner::new().unwrap().adds(), &keys.id, "from Oma.jpg", &mut &[7; 5000][..]).unwrap();
    let at = format!("/v1/added/{}/{}?at=0&of={}", hex::encode(keys.id), "5".repeat(64), sealed.len());
    let mut got = door.put(&at, &[], &sealed).0;
    // ordered moments ago
    for _ in 0..200 {
        if got != 429 { break }
        std::thread::sleep(std::time::Duration::from_millis(100));
        got = door.put(&at, &[], &sealed).0;
    }
    assert_eq!(got, 507);
}

#[test]
fn what_a_browser_adds_reaches_a_device_of_the_owners_and_nobody_else() {
    use std::io::Read;
    let w = World::new();
    let door = Running::new(&w);
    let keys = Link::new().unwrap().keys(None);
    let p = w.put(&keys, &[("a.jpg", b"a".to_vec())]);
    let links = entries(&[(&keys, &p)]).into_iter().map(|(id, e)| (id, Listed { adds: true, ..e })).collect();
    let next = Next::new(&w.users, &w.owner, None, links).unwrap();
    assert_eq!(door.give(&w, &w.way, next.index()).0, 200);
    let account = hex::encode(w.owner);
    assert_eq!(door.put(&format!("/v1/parts/{account}/{}", hex::encode(digest(&p.bytes()))), &[], &p.bytes()).0, 204);
    w.order(&next);

    let owner = Owner::new().unwrap();
    let data: Vec<u8> = (0..700_000u32).map(|i| (i / 7) as u8).collect();
    let sealed = seal_added(&owner.adds(), &keys.id, "from Oma.jpg", &mut data.as_slice()).unwrap();
    let (link, file, of) = (hex::encode(keys.id), "5".repeat(64), sealed.len());
    let to = |at: usize| format!("/v1/added/{link}/{file}?at={at}&of={of}");
    let mut got = door.put(&to(0), &[], &sealed[..300_000]);
    // ordered moments ago
    for _ in 0..200 {
        if got.0 != 429 { break }
        std::thread::sleep(std::time::Duration::from_millis(100));
        got = door.put(&to(0), &[], &sealed[..300_000]);
    }
    assert_eq!(got.0, 200);
    assert_eq!(door.put(&to(500_000), &[], &sealed[500_000..]).0, 409);
    assert_eq!(door.put(&to(300_000), &[], &sealed[300_000..]).0, 200);
    assert_eq!(door.put(&format!("/v1/added/{}/{file}?at=0&of={of}", "1".repeat(64)), &[], &sealed).0, 404);

    // whoever is refused hears it, however much they were still sending
    for _ in 0..20 {
        assert_eq!(door.put(&format!("/v1/added/{}/{file}?at=0&of={}", "1".repeat(64), 4 << 20), &[], &vec![0; 4 << 20]).0, 404);
    }

    // strangers have no way to it: not with the link, nor its number
    let (list, get) = (format!("/v1/waiting/{account}"), format!("/v1/waiting/{account}/{link}/{file}"));
    let span = format!("{get}?from=0&to={of}");
    for path in [&list, &span, &to(0), &format!("/v1/packs/{link}/{file}?from=0&to=9")] {
        assert!([404, 405].contains(&door.get(path, &[]).0), "{path}");
    }
    let by = |k: &SigningKey, what: &str| [("link-by", hex::encode(Speaker::public(k))), ("link-signature", hex::encode(sign(&w.users, &w.owner, k, &waiting(what))))];
    let ask = |path: &str, k: &SigningKey, what: &str| {
        let by = by(k, what);
        door.get(path, &by.each_ref().map(|(k, v)| (*k, v.as_str())))
    };
    assert_eq!(ask(&list, &key(66), "list").0, 404, "another member's device");
    // nor to which links were opened, also with what was signed for something else
    let opened = format!("/v1/opened/{account}");
    assert_eq!((door.get(&opened, &[]).0, ask(&opened, &key(66), "opened").0, ask(&opened, &w.way, "list").0), (404, 404, 404));
    let (status, _, told) = ask(&opened, &w.way, "opened");
    assert_eq!((status, told.as_slice()), (200, b"{}".as_slice()));
    let (status, _, told) = ask(&list, &w.way, "list");
    assert!(status == 200 && String::from_utf8(told).unwrap() == format!(r#"{{"files":[{{"link":"{link}","id":"{file}","size":{of}}}],"more":false}}"#));
    let what = format!("get {link} {file}");
    assert_eq!(ask(&span, &w.way, "list").0, 404, "a word for one thing is none for another");
    assert_eq!(ask(&span, &key(66), &what).0, 404);
    let (status, _, back) = ask(&span, &w.way, &what);
    assert!(status == 200 && back == sealed);
    let (name, k) = owner.open(&keys.id, &back[..HEAD]).unwrap();
    let mut plain = Vec::new();
    Opening::new(k, size_of(of as u64).unwrap(), &back[HEAD..]).read_to_end(&mut plain).unwrap();
    assert!(name == "from Oma.jpg" && plain == data);

    let agent = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
    let gone = |k: &SigningKey, what: &str| {
        by(k, what).iter().fold(agent.delete(format!("{}{get}", door.at)), |r, (k, v)| r.header(*k, v)).call().unwrap().status().as_u16()
    };
    assert_eq!((gone(&key(66), &format!("drop {link} {file}")), gone(&w.way, &what)), (404, 404));
    assert_eq!(ask(&list, &w.way, "list").2.len(), told_len(of));
    assert_eq!(gone(&w.way, &format!("drop {link} {file}")), 204);
    assert_eq!(ask(&list, &w.way, "list").2, br#"{"files":[],"more":false}"#);
}

fn told_len(size: usize) -> usize {
    format!(r#"{{"files":[{{"link":"{}","id":"{}","size":{size}}}],"more":false}}"#, "0".repeat(64), "0".repeat(64)).len()
}
