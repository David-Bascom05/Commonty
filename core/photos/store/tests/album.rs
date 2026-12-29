//! A shared album between accounts, on a real users Worker and boxes' gates
use commonty_accounts::transport::Transport;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::KeyRing;
use commonty_accounts_testing::{key, world, Boxes, GatedStore, World};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::sync::Arc;

struct Device {
    name: &'static str,
    ring: KeyRing,
    users: Users,
    t: Arc<dyn Transport>,
}

/// The devices' rings, on the shared World and Boxes
trait Rings {
    fn device(&self, name: &'static str, account: Key, way: SigningKey, t: Arc<dyn Transport>) -> Device;
    fn honest(&self, name: &'static str, account: Key, way: SigningKey) -> Device;
}
impl Rings for World {
    fn device(&self, name: &'static str, account: Key, way: SigningKey, t: Arc<dyn Transport>) -> Device {
        let users = Users::new(Box::new(t.clone()), self.fleet, self.admins.clone());
        users.set_names_key(Some(Speaker::public(&key(77))));
        let mut ring = KeyRing::new(self.fleet, account, Arc::new(way));
        ring.publish(t.as_ref()).unwrap();
        Device { name, ring, users, t }
    }

    fn honest(&self, name: &'static str, account: Key, way: SigningKey) -> Device {
        self.device(name, account, way, Arc::new(self.local.clone()))
    }
}

// every device synced in turn until nothing changes
fn settle(ds: &mut [&mut Device], record: &Key) {
    for _ in 0..3 {
        for d in ds.iter_mut() {
            d.ring.sync(&d.users, d.t.as_ref(), record).unwrap_or_else(|e| panic!("{}: {e}", d.name));
        }
    }
}

trait Stores {
    fn stores(&self, w: &World, reader: &Key, account: Key, way: SigningKey, namespace: &commonty_accounts_worker::content::Namespace)
        -> Vec<commonty_accounts_keys::content::BoxStore>;
}
impl Stores for Boxes {
    // one device's stores for a namespace, opened the way the app opens them
    fn stores(&self, w: &World, reader: &Key, account: Key, way: SigningKey, namespace: &commonty_accounts_worker::content::Namespace)
        -> Vec<commonty_accounts_keys::content::BoxStore> {
        use commonty_storage::keys::KeySigner;
        use commonty_storage_net::shared::{Opener, SharedStore};
        let users = Arc::new(Users::new(Box::new(w.local.clone()), w.fleet, w.admins.clone()));
        users.set_names_key(Some(Speaker::public(&key(77))));
        self.disks.iter().enumerate().map(|(i, disk)| {
            let (gate, disk, seen) = (self.gates[i].clone(), disk.clone(), self.seen.clone());
            let open: Opener = Arc::new(move |signer: Arc<dyn KeySigner>| Arc::new(GatedStore { gate: gate.clone(), disk: disk.clone(), by: signer.public(), seen: seen.clone() })
                as Arc<dyn commonty_storage::boxes::PieceStore>);
            commonty_accounts_keys::content::BoxStore { home:Some(i as u64+1),region:Some(1),disk: [i as u8 + 1; 32],
                store: Arc::new(SharedStore::new([i as u8 + 1; 32], open, reader, users.clone(), account, Arc::new(way.clone()), namespace.clone())) }
        }).collect()
    }
}

// An album as Photos keeps it (photos.md, Sharing): each entry points at
// its adder's own copy with that copy's chunk keys, sealed in the album, and
// a member reads the photo from the boxes through the album's grant alone.
// A member reads only what the album references: another photo of the same
// adder's space, even with its chunk keys, is refused at the box, and an
// entry planted in someone else's name opens nothing of theirs. Taking a
// photo out, the adder losing Write, or a member taken out ends the read.
#[test]
fn an_album_shows_each_adders_copy_and_nothing_else() {
    use commonty_accounts_keys::content::{BoxStore, Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_photos_core::{kept, library::Item};
    use commonty_photos_store::album::{self, Which};
    use commonty_storage::boxes::{PieceStore, Scoped};
    use commonty_storage::client::Client;
    use commonty_storage::keys::Keys;
    use commonty_storage::shared::{Prefixed, RefReader};

    struct Space<'a> { c: Content<'a>, users: &'a Users, account: Key, way: &'a SigningKey }
    impl album::Space for Space<'_> {
        fn names(&self) -> Vec<String> { self.c.entries().into_iter().map(|e| e.name).collect() }
        fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.c.get(name) }
        fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.c.put(name, bytes, 1) }
        fn remove(&mut self, name: &str) -> Result<(), String> { self.c.remove(name) }
        fn author(&self, name: &str) -> Option<[u8; 32]> { self.c.author(name).ok().flatten() }
        fn commit(&mut self) -> Result<(), String> { self.c.commit().map(|_| ()) }
        fn grant(&self, bundles: &[[u8; 32]]) -> Result<[u8; 32], String> {
            self.users.content_refs(self.c.namespace(), &self.account, self.way, bundles)
        }
        fn me(&self) -> [u8; 32] { self.account }
    }

    let w = world();
    // a member whose account's first root is their storage's: its name in storage
    let join = |invite: u8, name: &str, dev: u8| {
        let keys = Keys::generate().unwrap();
        w.u.invite(&w.david, &w.david_dev, &Speaker::public(&key(invite)), None, None).unwrap();
        let account = w.u.sign_up(&key(invite), name, keys.signer(), &key(dev), None).unwrap();
        w.ways.lock().unwrap().push((account, key(dev)));
        w.change(json!({"do":"add", "key":hex::encode(account), "role":"member"}));
        (account, keys)
    };
    let b = Boxes::new(&w);
    // that member's personal storage, its pieces on the same three boxes
    let personal = |keys: Keys| {
        let dir = tempfile::tempdir().unwrap();
        let storage = keys.owner();
        let mut c = Client::create(&dir.path().join("dev"), "laptop", keys).unwrap();
        for (i, d) in b.disks.iter().enumerate() {
            c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), Arc::new(Scoped::new(d.clone(), &storage)));
        }
        (dir, c)
    };
    // a photo kept in it as Photos keeps one
    let keep = |c: &mut Client, id: u8, seed: u8| {
        let bytes: Vec<u8> = (0..120_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 ^ seed).collect();
        let item: Item = serde_json::from_value(json!({ "id": hex::encode([id; 32]), "fp": hex::encode([id; 32]), "content": format!("c{id}"),
            "taken": 1_700_000_000 + id as i64, "bytes": bytes.len(), "width": 4000, "height": 3000, "media": 0,
            "name": "IMG.JPG", "kind": "jpeg" })).unwrap();
        c.put(&format!("photos/o/c{id}"), &kept::keep(&bytes, &[])).unwrap();
        c.put(&commonty_photos_store::library::screen_name(&[id; 32]), &bytes[..60_000]).unwrap();
        c.sync().unwrap();
        (item, bytes)
    };
    // a device's reader of one adder's space, through the album's grant
    let reader = |stores: &[BoxStore], ns: &Namespace, storage: &Key| {
        let prefix = format!("s/{}/{}/{}/ref/{}/", ns.record, ns.service, ns.thing, hex::encode(storage));
        RefReader::new(*storage, stores.iter().enumerate().map(|(i, s)| (100 + i as u64, Arc::new(Prefixed::new(s.store.clone(), prefix.clone())) as Arc<dyn PieceStore>)).collect())
    };

    let (ana, ana_keys) = join(20, "ana", 22);
    let (ravi, ravi_keys) = join(10, "ravi", 12);
    let (aw, rw) = (key(22), key(12));
    let mut owner = w.honest("owner", w.david, key(2));
    let mut adder = w.honest("ana", ana, key(22));
    let mut member = w.honest("ravi", ravi, key(12));
    settle(&mut [&mut owner, &mut adder, &mut member], &w.record);
    // David makes the album: its thing made from his account
    let (thing, nonce) = album::make_thing(&w.david, [8; 32]);
    let ns = Namespace { record: hex::encode(w.record), service: "photos".into(), thing: hex::encode(thing) };
    {
        let p = Content::prepare(&owner.users, owner.t.as_ref(), w.david, &key(2), &mut owner.ring, ns.clone()).unwrap();
        let stores = b.stores(&w, p.reader(), w.david, key(2), &ns);
        let dw = key(2);
        let c = Content::open_prepared(&owner.users, w.david, &dw, &mut owner.ring, p, &stores).unwrap();
        let mut s = Space { c, users: &owner.users, account: w.david, way: &dw };
        album::put_name(&mut s, "Beach", Some(nonce)).unwrap();
        album::Space::commit(&mut s).unwrap();
    }
    let mine = ana_keys.owner();
    let (_d1, mut ana_storage) = personal(ana_keys);
    let (beach, beach_bytes) = keep(&mut ana_storage, 1, 0);
    let (private, _) = keep(&mut ana_storage, 2, 9);
    let library = [beach.clone(), private.clone()];
    let ana_library = |id: &[u8; 32]| library.iter().find(|i| i.id == *id).cloned();
    // a device's open album, for one account
    let opened = |d: &mut Device, account: Key, way: SigningKey| {
        let p = Content::prepare(&d.users, d.t.as_ref(), account, &way, &mut d.ring, ns.clone()).unwrap();
        let stores = b.stores(&w, p.reader(), account, way, &ns);
        (p, stores)
    };

    // Ana adds the beach photo, not the private one
    let (p, stores) = opened(&mut adder, ana, aw.clone());
    {
        let c = Content::open_prepared(&adder.users, ana, &aw, &mut adder.ring, p, &stores).unwrap();
        let mut s = Space { c, users: &adder.users, account: ana, way: &aw };
        album::add(&mut s, &ana_library, &[&beach], &|_: &[u8; 32]| Some(b"tile".to_vec()), &mut |n| ana_storage.shared_file(n).map_err(|e| e.to_string())).unwrap();
    }
    let (p, stores) = opened(&mut member, ravi, rw.clone());
    let entries = {
        let c = Content::open_prepared(&member.users, ravi, &rw, &mut member.ring, p, &stores).unwrap();
        album::entries(&Space { c, users: &member.users, account: ravi, way: &rw })
    };
    assert_eq!(entries.len(), 1);
    let e = &entries[0];
    assert_eq!((e.id, e.by, e.storage), ([1; 32], ana, mine));
    {
        let (p, stores) = opened(&mut member, ravi, rw.clone());
        let c = Content::open_prepared(&member.users, ravi, &rw, &mut member.ring, p, &stores).unwrap();
        let s = Space { c, users: &member.users, account: ravi, way: &rw };
        assert_eq!(album::name(&s, &thing, &|_| false).as_deref(), Some("Beach"), "its maker's");
        assert_eq!(album::tile(&s, e).as_deref(), Some(&b"tile"[..]));
    }
    // Ravi overwrites Ana's tile and the album's name: neither is taken
    {
        let (p, stores) = opened(&mut member, ravi, rw.clone());
        let mut c = Content::open_prepared(&member.users, ravi, &rw, &mut member.ring, p, &stores).unwrap();
        c.put(&format!("t/{}", hex::encode([1; 32])), b"another picture", 1).unwrap();
        c.put("name", br#"{"name":"Not yours","nonce":null}"#, 1).unwrap();
        c.commit().unwrap();
        let s = Space { c, users: &member.users, account: ravi, way: &rw };
        assert_eq!(album::tile(&s, e), None, "a tile only from its photo's adder");
        let mut forged = e.clone();
        forged.by = ravi;
        assert_eq!(album::tile(&s, &forged), None, "and only with the hash its entry names");
        assert_eq!(album::name(&s, &thing, &|_| false), None, "a name only from the maker or a manager");
        assert_eq!(album::name(&s, &thing, &|k| *k == ravi).as_deref(), Some("Not yours"));
    }
    let r = reader(&stores, &ns, &e.storage);
    assert_eq!(album::read(e, Which::Original, &r).unwrap(), beach_bytes);
    assert_eq!(album::read(e, Which::Screen, &r).unwrap(), beach_bytes[..60_000]);
    assert_eq!(album::read(e, Which::Half, &r).unwrap(), beach_bytes[..60_000], "no half: the screen picture");

    // the private photo's chunk keys are no use: the box refuses its bundles
    let leaked = ana_storage.shared_file("photos/o/c2").unwrap();
    assert!(r.read(&leaked).is_err(), "not referenced, not readable");

    // Ravi adds a photo of his own, from his own space
    let theirs = ravi_keys.owner();
    let (_d2, mut ravi_storage) = personal(ravi_keys);
    let (dog, dog_bytes) = keep(&mut ravi_storage, 3, 4);
    let (p, stores) = opened(&mut member, ravi, rw.clone());
    {
        let c = Content::open_prepared(&member.users, ravi, &rw, &mut member.ring, p, &stores).unwrap();
        let mut s = Space { c, users: &member.users, account: ravi, way: &rw };
        album::add(&mut s, &|_: &[u8; 32]| None, &[&dog], &|_: &[u8; 32]| None, &mut |n| ravi_storage.shared_file(n).map_err(|e| e.to_string())).unwrap();
    }
    let ana_view = |adder: &mut Device| {
        let (p, stores) = opened(adder, ana, aw.clone());
        let c = Content::open_prepared(&adder.users, ana, &aw, &mut adder.ring, p, &stores).unwrap();
        let entries = album::entries(&Space { c, users: &adder.users, account: ana, way: &aw });
        (entries, stores)
    };
    let (entries, stores) = ana_view(&mut adder);
    assert_eq!(entries.len(), 2);
    let dog_entry = entries.iter().find(|e| e.id == [3; 32]).unwrap().clone();
    assert_eq!(dog_entry.by, ravi);
    assert_eq!(album::read(&dog_entry, Which::Original, &reader(&stores, &ns, &theirs)).unwrap(), dog_bytes);

    // Ravi plants an entry saying Ana added her private photo, with its real
    // chunk lists: every device leaves it out (signed by another), and Ana's
    // grant, worked out from her own library, never takes its bundles in
    let planted = {
        let mut v = serde_json::to_value(&dog_entry).unwrap();
        v["id"] = json!(hex::encode([2; 32]));
        v["by"] = json!(hex::encode(ana));
        v["storage"] = json!(hex::encode(mine));
        v["original"] = json!(hex::encode(commonty_storage::shared::encode(&ana_storage.shared_file("photos/o/c2").unwrap())));
        v["screen"] = json!(hex::encode(commonty_storage::shared::encode(&ana_storage.shared_file(&commonty_photos_store::library::screen_name(&[2; 32])).unwrap())));
        v
    };
    let (p, stores) = opened(&mut member, ravi, rw.clone());
    {
        let mut c = Content::open_prepared(&member.users, ravi, &rw, &mut member.ring, p, &stores).unwrap();
        c.put(&format!("e/{}", hex::encode([2; 32])), &serde_json::to_vec(&planted).unwrap(), 1).unwrap();
        c.commit().unwrap();
    }
    let (entries, _) = ana_view(&mut adder);
    assert!(entries.iter().all(|e| e.id != [2; 32]), "an entry signed by another is not Ana's");
    let (p, stores) = opened(&mut adder, ana, aw.clone());
    {
        let c = Content::open_prepared(&adder.users, ana, &aw, &mut adder.ring, p, &stores).unwrap();
        let mut s = Space { c, users: &adder.users, account: ana, way: &aw };
        album::refresh(&mut s, &ana_library, &mut |n| ana_storage.shared_file(n).map_err(|e| e.to_string())).unwrap();
    }
    let (_, stores) = opened(&mut member, ravi, rw.clone());
    let planted: album::Shared = serde_json::from_value(planted).unwrap();
    assert!(album::read(&planted, Which::Original, &reader(&stores, &ns, &mine)).is_err(), "the private photo stays unreadable");
    assert_eq!(album::read(e, Which::Original, &reader(&stores, &ns, &mine)).unwrap(), beach_bytes);

    // losing Write ends the read of what Ravi added, at once
    w.change(json!({"do":"setRole", "key":hex::encode(ravi), "role":"guest"}));
    settle(&mut [&mut owner, &mut adder, &mut member], &w.record);
    let (_, stores) = ana_view(&mut adder);
    assert!(album::read(&dog_entry, Which::Original, &reader(&stores, &ns, &theirs)).is_err(), "no Write, no grant");
    w.change(json!({"do":"setRole", "key":hex::encode(ravi), "role":"member"}));
    settle(&mut [&mut owner, &mut adder, &mut member], &w.record);

    // taken out of the album: Ravi's read ends at once
    let (p, stores) = opened(&mut adder, ana, aw.clone());
    {
        let c = Content::open_prepared(&adder.users, ana, &aw, &mut adder.ring, p, &stores).unwrap();
        let mut s = Space { c, users: &adder.users, account: ana, way: &aw };
        album::remove(&mut s, &ana_library, &[[1; 32]], &mut |n| ana_storage.shared_file(n).map_err(|e| e.to_string())).unwrap();
        assert!(album::entries(&s).iter().all(|e| e.id != [1; 32]));
    }
    let (_, stores) = opened(&mut member, ravi, rw.clone());
    assert!(album::read(e, Which::Original, &reader(&stores, &ns, &mine)).is_err(), "taken out");

    // put back, then Ravi taken out of the organisation: his reader key is refused
    let (p, stores) = opened(&mut adder, ana, aw.clone());
    {
        let c = Content::open_prepared(&adder.users, ana, &aw, &mut adder.ring, p, &stores).unwrap();
        let mut s = Space { c, users: &adder.users, account: ana, way: &aw };
        album::add(&mut s, &ana_library, &[&beach], &|_: &[u8; 32]| Some(b"tile".to_vec()), &mut |n| ana_storage.shared_file(n).map_err(|e| e.to_string())).unwrap();
    }
    let (_, kept_stores) = opened(&mut member, ravi, rw.clone());
    assert_eq!(album::read(e, Which::Screen, &reader(&kept_stores, &ns, &mine)).unwrap(), beach_bytes[..60_000]);
    w.change(json!({"do":"remove", "key":hex::encode(ravi)}));
    settle(&mut [&mut owner, &mut adder], &w.record);
    let _ = opened(&mut adder, ana, aw.clone());
    assert!(album::read(e, Which::Screen, &reader(&kept_stores, &ns, &mine)).is_err(), "out of the album, out of its photos");
}
