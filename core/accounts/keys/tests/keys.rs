// Key sets end to end, the users Worker's logic in this process: an
// organisation with an owner on two devices, a member, and a contractor with
// Write on Git only. Each device keeps its own KeyRing and syncs against the
// access record and names log it checked itself.
use commonty_accounts::transport::{Answer, Local, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::{Service, Where};
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::DEVICE;
use commonty_accounts_keys::{KeyRing, SetState};
use commonty_accounts_testing::{key, retaining_store, world, Boxes, GatedStore, Liar, World};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const FILES: Where = Where::Service(Service::Files);
const GIT: Where = Where::Service(Service::Git);
const PHOTOS: Where = Where::Service(Service::Photos);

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

fn sync(d: &mut Device, record: &Key) -> Vec<(Where, SetState)> {
    let s = d.ring.sync(&d.users, d.t.as_ref(), record).unwrap_or_else(|e| panic!("{}: {e}", d.name));
    s.sets
}

// every device synced in turn until nothing changes
fn settle(ds: &mut [&mut Device], record: &Key) {
    for _ in 0..3 {
        for d in ds.iter_mut() {
            sync(d, record);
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

// Keys follow grants: every holder of a set has its key, nobody else does,
// and a device shown a reordered or withheld log by a lying Worker waits it
// out (organisations are on in the app since this and the shared-content
// completion checks pass).
#[test]
fn keys_follow_grants() {
    let w = world();
    let rec = w.record;
    let ravi = w.person(10, "ravi", 11, 12);
    let carol = w.person(20, "carol", 21, 22);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    w.change(json!({"do": "grant", "who": {"person": hex::encode(carol)}, "rung": "write", "at": {"service": "git"}}));

    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut d2 = w.honest("david's second", w.david, key(3));
    let mut r1 = w.honest("ravi's", ravi, key(12));
    let mut c1 = w.honest("carol's", carol, key(22));
    settle(&mut [&mut d1, &mut d2, &mut r1, &mut c1], &rec);

    // the owner's and member's devices hold every set, alike
    for at in [FILES, GIT, PHOTOS] {
        let e = w.epoch(&at);
        let k = d1.ring.key(&rec, &at, e).expect("david's first holds it");
        assert_eq!(d2.ring.key(&rec, &at, e), Some(k));
        assert_eq!(r1.ring.key(&rec, &at, e), Some(k));
    }
    // the contractor's only Git's
    let git0 = w.epoch(&GIT);
    assert_eq!(c1.ring.key(&rec, &GIT, git0), d1.ring.key(&rec, &GIT, git0));
    assert_eq!(c1.ring.key(&rec, &FILES, w.epoch(&FILES)), None);
    assert_eq!(c1.ring.key(&rec, &PHOTOS, w.epoch(&PHOTOS)), None);
    assert_eq!(sync(&mut c1, &rec).len(), 1);

    // the grant taken back: Git moves on without the contractor
    w.change(json!({"do": "ungrant", "who": {"person": hex::encode(carol)}, "at": {"service": "git"}}));
    let git1 = w.epoch(&GIT);
    assert!(git1 > git0);
    settle(&mut [&mut d1, &mut r1, &mut c1], &rec);
    let k1 = d1.ring.key(&rec, &GIT, git1).expect("the owner derives the new key");
    assert_ne!(Some(k1), d1.ring.key(&rec, &GIT, git0));
    assert_eq!(r1.ring.key(&rec, &GIT, git1), Some(k1));
    assert_eq!(c1.ring.key(&rec, &GIT, git1), None);
    // and it can not catch up: it holds no set and is in no group
    assert!(sync(&mut c1, &rec).is_empty());
    assert_eq!(c1.ring.key(&rec, &GIT, git1), None);
    // what it had before stays what it was
    assert_eq!(c1.ring.key(&rec, &GIT, git0), d1.ring.key(&rec, &GIT, git0));

    // david's second device was away; the Worker first withholds the
    // newest commit from it: it waits, and holds no wrong key
    let mode = Arc::new(AtomicU8::new(1));
    let mut d2 = Device {
        t: Arc::new(Liar {
            real: w.local.clone(),
            mode: mode.clone(),
        }),
        ..d2
    };
    let s = sync(&mut d2, &rec);
    assert!(s.iter().any(|(at, st)| *at == GIT && matches!(st, SetState::Waiting(_))), "{s:?}");
    assert_eq!(d2.ring.key(&rec, &GIT, git1), None);
    mode.store(0, Ordering::SeqCst);
    sync(&mut d2, &rec);
    assert_eq!(d2.ring.key(&rec, &GIT, git1), Some(k1));

    // a new member reads what came before: every epoch of every set
    let mia = w.person(30, "mia", 31, 32);
    w.change(json!({"do": "add", "key": hex::encode(mia), "role": "member"}));
    let mut m1 = w.honest("mia's", mia, key(32));
    sync(&mut m1, &rec);
    settle(&mut [&mut d1, &mut d2, &mut r1, &mut m1], &rec);
    for (at, e) in [(GIT, git0), (GIT, git1), (FILES, w.epoch(&FILES)), (PHOTOS, w.epoch(&PHOTOS))] {
        assert_eq!(m1.ring.key(&rec, &at, e), d1.ring.key(&rec, &at, e), "{at:?} {e}");
        assert!(m1.ring.key(&rec, &at, e).is_some());
    }

    // ravi adds a device of someone outside to Git's group: the others
    // refuse that commit and carry on without it
    let eve = w.person(40, "eve", 41, 42);
    let eve_dev = w.honest("eve's", eve, key(42));
    let eve_way = eve_dev.ring.way();
    // the Worker gives no package of a way whose account does not hold the
    // set, so there is nothing to add (were there one, the others would
    // refuse the commit: `members_ok`)
    assert!(!r1.ring.commit_adding(&r1.users, r1.t.as_ref(), &rec, &GIT, &[eve_way]).unwrap());
    let synced = d1.ring.sync(&d1.users, d1.t.as_ref(), &rec).unwrap();
    assert!(synced.refused.is_empty(), "{:?}", synced.refused);
    // the honest devices still move on together
    w.change(json!({"do": "grant", "who": {"person": hex::encode(carol)}, "rung": "read", "at": {"service": "git"}}));
    w.change(json!({"do": "ungrant", "who": {"person": hex::encode(carol)}, "at": {"service": "git"}}));
    let git2 = w.epoch(&GIT);
    assert!(git2 > git1);
    settle(&mut [&mut d1, &mut m1], &rec);
    let k2 = d1.ring.key(&rec, &GIT, git2).expect("the owner moves on");
    assert_eq!(m1.ring.key(&rec, &GIT, git2), Some(k2));

    // the Worker swaps the two newest commits for the device that was away:
    // it refuses or waits, and every key it does hold is the right one
    mode.store(2, Ordering::SeqCst);
    let _ = d2.ring.sync(&d2.users, d2.t.as_ref(), &rec);
    for (at, e) in [(GIT, git0), (GIT, git1), (GIT, git2)] {
        if let Some(k) = d2.ring.key(&rec, &at, e) {
            assert_eq!(Some(k), d1.ring.key(&rec, &at, e));
        }
    }
    mode.store(0, Ordering::SeqCst);
    sync(&mut d2, &rec);
    assert_eq!(d2.ring.key(&rec, &GIT, git2), Some(k2));

    // a member plants keys for epochs to come in its next commit's keys
    // message, then loses the set: nobody takes them, and the new key is
    // the group's own
    let (a, _) = w.u.access_state(&rec, &w.david, &w.david_dev).unwrap();
    let planted = [9u8; 32];
    for e in a.next_epoch..a.next_epoch + 4 {
        m1.ring.plant(&rec, &GIT, e, planted);
    }
    // mia's new device gives her ring a commit to send them with
    w.u.add_way(&mia, &key(32), &key(33), DEVICE, None).unwrap();
    let mut m2 = w.honest("mia's second", mia, key(33));
    settle(&mut [&mut m1, &mut m2, &mut d1, &mut d2], &rec);
    // the commit came with keys past its epoch: everyone refuses it, her new
    // device its Welcome too, and an honest member adds that device: it
    // holds the group's key, never a planted one
    assert_eq!(m2.ring.key(&rec, &GIT, git2), d1.ring.key(&rec, &GIT, git2));
    for e in a.next_epoch..a.next_epoch + 4 {
        assert_ne!(m2.ring.key(&rec, &GIT, e), Some(planted));
        assert_ne!(d1.ring.key(&rec, &GIT, e), Some(planted));
    }
    w.change(json!({"do": "remove", "key": hex::encode(mia)}));
    let git3 = w.epoch(&GIT);
    assert!(git3 > git2 && git3 < a.next_epoch + 4);
    settle(&mut [&mut d1, &mut d2, &mut m1, &mut m2], &rec);
    let k3 = d1.ring.key(&rec, &GIT, git3).expect("the owner moves on");
    assert_ne!(k3, planted);
    assert_eq!(d2.ring.key(&rec, &GIT, git3), Some(k3));
    assert_eq!(m1.ring.key(&rec, &GIT, git3).filter(|k| *k == k3), None);
    assert_eq!(m2.ring.key(&rec, &GIT, git3), None);
}

#[test]
fn a_ring_saved_and_loaded_carries_on() {
    let w = world();
    let rec = w.record;
    let mut d1 = w.honest("david's first", w.david, key(2));
    sync(&mut d1, &rec);
    let e = w.epoch(&FILES);
    let k = d1.ring.key(&rec, &FILES, e).unwrap();
    let saved = d1.ring.save();
    let ring = KeyRing::load_saved(w.fleet, w.david, Arc::new(key(2)), &saved).unwrap();
    let mut d1 = Device { ring, ..d1 };
    assert_eq!(d1.ring.key(&rec, &FILES, e), Some(k));
    // a second device joins through the loaded ring's commit
    let mut d2 = w.honest("david's second", w.david, key(3));
    sync(&mut d1, &rec);
    sync(&mut d2, &rec);
    assert_eq!(d2.ring.key(&rec, &FILES, e), Some(k));
}

#[test]
fn a_revoked_device_never_gets_the_key_new_data_is_sealed_under() {
    let w = world();
    let rec = w.record;
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut d2 = w.honest("david's second", w.david, key(3));
    let mut r1 = w.honest("ravi's", ravi, key(12));
    settle(&mut [&mut d1, &mut d2, &mut r1], &rec);
    let e = w.epoch(&FILES);
    let (first, k0) = d1.ring.newest(&rec, &FILES, e).unwrap();
    assert_eq!(d2.ring.newest(&rec, &FILES, e), Some((first, k0)));

    // david revokes his second device: the record's epoch stays, the key
    // moves to the next generation without it
    w.revoke_second();
    settle(&mut [&mut d1, &mut r1], &rec);
    let _ = d2.ring.sync(&d2.users, d2.t.as_ref(), &rec);
    assert_eq!(w.epoch(&FILES), e);
    let (next, k1) = d1.ring.newest(&rec, &FILES, e).unwrap();
    assert_eq!(next, (e, first.1 + 1));
    assert_ne!(k1, k0);
    assert_eq!(r1.ring.newest(&rec, &FILES, e), Some((next, k1)));
    assert_eq!(d2.ring.key_at(&rec, &FILES, next), None);
    assert_eq!(d2.ring.key(&rec, &FILES, e), Some(k0));
    // what was sealed before still opens for everyone who stayed
    assert_eq!(r1.ring.key_at(&rec, &FILES, first), Some(k0));
}

// an MLS PrivateMessage of `group` claiming `epoch`, with a tag naming the
// log position `after`: its body is nothing anyone can open
fn junk(group: &Key, epoch: u64, after: u64) -> Vec<u8> {
    let tag = commonty_accounts_keys::Tag { record: 1, names: 1, epoch: 0, gen: 0, after, starts: false }.bytes();
    let mut m = vec![0, 1, 0, 2, 32];
    m.extend_from_slice(group);
    m.extend_from_slice(&epoch.to_be_bytes());
    m.push(3);
    m.push(tag.len() as u8);
    m.extend_from_slice(&tag);
    m.extend_from_slice(&[4, 0, 0, 0, 0, 4, 0, 0, 0, 0]);
    m
}

#[test]
fn junk_from_a_holder_is_read_past_and_the_next_real_commit_taken() {
    let w = world();
    let rec = w.record;
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut r1 = w.honest("ravi's", ravi, key(12));
    settle(&mut [&mut d1, &mut r1], &rec);

    // ravi posts junk at the log's end: one at the group's epoch, then one
    // claiming an epoch nobody has reached
    let gid = commonty_accounts_worker::mls::group_id(&rec, &FILES);
    let ravi_way = key(12);
    let net = commonty_accounts_keys::Mls { t: &w.local, owner: w.fleet, account: ravi, way: &ravi_way };
    // one claiming a stale epoch, then one an epoch nobody has reached
    for stale in [true, false] {
        let count = net.read(&gid, 0).unwrap().count;
        let j = junk(&gid, if stale { 0 } else { count }, count);
        let b = commonty_accounts_keys::Bundle { commit: j.clone(), welcome: None, keys: j };
        assert!(matches!(net.post(&rec, &FILES, count, &b.encode()).unwrap(), commonty_accounts_keys::Posted::At(c) if c == count));
    }
    // and the Worker takes no epoch past one a commit for every entry
    let count = net.read(&gid, 0).unwrap().count;
    let j = junk(&gid, count + 1, count);
    let b = commonty_accounts_keys::Bundle { commit: j.clone(), welcome: None, keys: j };
    assert!(net.post(&rec, &FILES, count, &b.encode()).is_err());

    let s = d1.ring.sync(&d1.users, d1.t.as_ref(), &rec).unwrap();
    assert_eq!(s.refused.len(), 1, "{:?}", s.refused);
    assert!(s.sets.iter().all(|(_, st)| matches!(st, SetState::Ready(_))), "{:?}", s.sets);

    // a real commit after the junk: everyone takes it
    let mia = w.person(30, "mia", 31, 32);
    w.change(json!({"do": "add", "key": hex::encode(mia), "role": "member"}));
    let mut m1 = w.honest("mia's", mia, key(32));
    settle(&mut [&mut d1, &mut r1, &mut m1], &rec);
    let e = w.epoch(&FILES);
    let k = d1.ring.key(&rec, &FILES, e).expect("the owner holds it");
    assert_eq!(r1.ring.key(&rec, &FILES, e), Some(k));
    assert_eq!(m1.ring.key(&rec, &FILES, e), Some(k));
}

#[test]
fn a_device_too_far_behind_is_added_again() {
    let w = world();
    let rec = w.record;
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut r1 = w.honest("ravi's", ravi, key(12));
    settle(&mut [&mut d1, &mut r1], &rec);
    w.local.service.lock().unwrap().mls.set_group_keep(2);

    // ravi's device is away while people come and go: the commits it
    // needs leave the Worker's window
    for (i, name) in [(30u8, "mia"), (40, "tom")] {
        let p = w.person(i, name, i + 1, i + 2);
        w.change(json!({"do": "add", "key": hex::encode(p), "role": "member"}));
        let mut pd = w.honest(name, p, key(i + 2));
        settle(&mut [&mut d1, &mut pd], &rec);
        w.change(json!({"do": "remove", "key": hex::encode(p)}));
        settle(&mut [&mut d1], &rec);
    }
    let e = w.epoch(&FILES);
    let (id, k) = d1.ring.newest(&rec, &FILES, e).expect("the owner moves on");
    let s = sync(&mut r1, &rec);
    assert!(s.iter().any(|(at, st)| *at == FILES && matches!(st, SetState::Waiting(_))), "{s:?}");
    assert_eq!(r1.ring.key(&rec, &FILES, e), None);
    // the next holder to commit removes its leaf and adds it again: a new
    // generation, and the keys before it come with the Welcome
    settle(&mut [&mut d1, &mut r1], &rec);
    let (now, k2) = d1.ring.newest(&rec, &FILES, e).unwrap();
    assert!(now > id);
    assert_eq!(r1.ring.newest(&rec, &FILES, e), Some((now, k2)));
    assert_eq!(r1.ring.key_at(&rec, &FILES, id), Some(k));

    // a joiner whose Welcome left the window before it came online
    let zoe = w.person(50, "zoe", 51, 52);
    w.change(json!({"do": "add", "key": hex::encode(zoe), "role": "member"}));
    let mut z1 = w.honest("zoe's", zoe, key(52));
    settle(&mut [&mut d1, &mut r1], &rec);
    for (i, name) in [(60u8, "ann"), (70, "bob")] {
        let p = w.person(i, name, i + 1, i + 2);
        w.change(json!({"do": "add", "key": hex::encode(p), "role": "member"}));
        let mut pd = w.honest(name, p, key(i + 2));
        settle(&mut [&mut d1, &mut pd], &rec);
        w.change(json!({"do": "remove", "key": hex::encode(p)}));
        settle(&mut [&mut d1], &rec);
    }
    let s = sync(&mut z1, &rec);
    assert!(s.iter().any(|(at, st)| *at == FILES && matches!(st, SetState::Waiting(_))), "{s:?}");
    settle(&mut [&mut d1, &mut z1], &rec);
    let e = w.epoch(&FILES);
    assert!(z1.ring.key(&rec, &FILES, e).is_some());
    assert_eq!(z1.ring.newest(&rec, &FILES, e), d1.ring.newest(&rec, &FILES, e));
}

// junk with `n` bytes of body
fn big_junk(group: &Key, epoch: u64, after: u64, n: usize) -> Vec<u8> {
    let mut m = junk(group, epoch, after);
    m.truncate(m.len() - 5);
    m.extend_from_slice(&[0x80 | (n >> 24) as u8 & 0x3f, (n >> 16) as u8, (n >> 8) as u8, n as u8]);
    m.resize(m.len() + n, 7);
    m
}

#[test]
fn a_device_filling_its_room_never_blocks_its_own_removal() {
    let w = world();
    let rec = w.record;
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut d2 = w.honest("david's second", w.david, key(3));
    settle(&mut [&mut d1, &mut d2], &rec);
    let e = w.epoch(&FILES);
    let (before, _) = d1.ring.newest(&rec, &FILES, e).unwrap();

    // the second device fills its room in the group with junk
    let gid = commonty_accounts_worker::mls::group_id(&rec, &FILES);
    let way = key(3);
    let net = commonty_accounts_keys::Mls { t: &w.local, owner: w.fleet, account: w.david, way: &way };
    let mut full = false;
    for _ in 0..8 {
        let count = net.read(&gid, 0).unwrap().count;
        let j = big_junk(&gid, 0, count, 380_000);
        let b = commonty_accounts_keys::Bundle { commit: j.clone(), welcome: None, keys: j };
        match net.post(&rec, &FILES, count, &b.encode()) {
            Ok(_) => {}
            Err(e) => {
                assert!(e.contains("Full"), "{e}");
                full = true;
                break;
            }
        }
    }
    assert!(full);

    // david revokes it from his first device, whose commit removing it lands
    w.revoke_second();
    let s = sync(&mut d1, &rec);
    assert!(s.iter().all(|(_, st)| matches!(st, SetState::Ready(_))), "{s:?}");
    let (after, _) = d1.ring.newest(&rec, &FILES, e).unwrap();
    assert!(after > before);
    let _ = d2.ring.sync(&d2.users, d2.t.as_ref(), &rec);
    assert_eq!(d2.ring.key_at(&rec, &FILES, after), None);
}

fn post_junk(w: &World, account: Key, way: &SigningKey, at: &Where, size: usize) -> Result<(), String> {
    let gid = commonty_accounts_worker::mls::group_id(&w.record, at);
    let net = commonty_accounts_keys::Mls { t: &w.local, owner: w.fleet, account, way };
    let count = net.read(&gid, 0)?.count;
    // a stale epoch: devices read it past as nothing of theirs
    let j = if size == 0 { junk(&gid, 0, count) } else { big_junk(&gid, 0, count, size) };
    let b = commonty_accounts_keys::Bundle { commit: j.clone(), welcome: None, keys: j };
    net.post(&w.record, at, count, &b.encode()).map(|_| ())
}

fn limits(f: impl FnOnce(&mut commonty_accounts_worker::mls::Limits)) -> commonty_accounts_worker::mls::Limits {
    let mut l = commonty_accounts_worker::mls::Limits::default();
    f(&mut l);
    l
}

// what a post counts for in the logs: its way, in hex, and its bundle
fn sized(w: &World, account: Key, way: &SigningKey, size: usize) -> (usize, impl Fn() -> Result<(), String>) {
    let gid = commonty_accounts_worker::mls::group_id(&w.record, &GIT);
    let (t, fleet, record, way) = (w.local.clone(), w.fleet, w.record, way.clone());
    let make = move |count| {
        let j = if size == 0 { junk(&gid, 0, count) } else { big_junk(&gid, 0, count, size) };
        commonty_accounts_keys::Bundle { commit: j.clone(), welcome: None, keys: j }.encode()
    };
    let bytes = make(0).len().div_ceil(3) * 4 + 64;
    (bytes, move || {
        let net = commonty_accounts_keys::Mls { t: &t, owner: fleet, account, way: &way };
        let count = net.read(&gid, 0)?.count;
        net.post(&record, &GIT, count, &make(count)).map(|_| ())
    })
}

#[test]
fn a_post_fills_each_budget_to_the_byte() {
    use commonty_accounts_worker::mls::Limits;
    let w = world();
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    let total = || w.local.service.lock().unwrap().mls.bytes();
    let exactly = |post: &dyn Fn() -> Result<(), String>, set: &dyn Fn(&mut Limits, usize), room: usize, why: &str| {
        w.local.service.lock().unwrap().mls.set_limits(limits(|l| set(l, room - 1)));
        let e = post().unwrap_err();
        assert!(e.contains(why), "{e}");
        w.local.service.lock().unwrap().mls.set_limits(limits(|l| set(l, room)));
        post().unwrap();
    };
    // nothing posted by ravi's way or account yet: one post is all there is
    // room for. A small one, then what it holds is one post's worth
    let (small, post) = sized(&w, ravi, &key(12), 0);
    exactly(&post, &|l, n| l.small_way = n, small, "Full");
    exactly(&post, &|l, n| l.small_account = n, small * 2, "Full");
    let (big, post) = sized(&w, ravi, &key(12), 100_000);
    exactly(&post, &|l, n| l.way_bytes = n, big, "Full");
    exactly(&post, &|l, n| l.account_bytes = n, big * 2, "Full");
    // every group's bytes together, the reserve kept from large bundles
    exactly(&post, &|l, n| (l.all, l.reserve) = (n + 1000, 1000), total() + big, "Full");
    // posts an hour: one more than were made, for the way and the account
    let made = |post: &dyn Fn() -> Result<(), String>, set: &dyn Fn(&mut Limits, u32), n: u32| {
        w.local.service.lock().unwrap().mls.set_limits(limits(|l| set(l, n)));
        let e = post().unwrap_err();
        assert!(e.contains("TooMany"), "{e}");
        w.local.service.lock().unwrap().mls.set_limits(limits(|l| set(l, n + 1)));
        post().unwrap();
    };
    let (_, post) = sized(&w, ravi, &key(12), 0);
    made(&post, &|l, n| l.posts_way = n, 5);
    made(&post, &|l, n| l.posts_account = n, 6);
}

#[test]
fn small_bundles_have_budgets_of_their_own_and_a_removal_still_lands() {
    let w = world();
    let rec = w.record;
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut d2 = w.honest("david's second", w.david, key(3));
    settle(&mut [&mut d1, &mut d2], &rec);
    let e = w.epoch(&FILES);
    let (before, _) = d1.ring.newest(&rec, &FILES, e).unwrap();
    w.local.service.lock().unwrap().mls.set_limits(limits(|l| {
        l.small_way = 16 << 10;
        l.small_account = 256 << 10;
    }));
    // the second device floods small bundles: its own small budget runs out
    let mut n = 0;
    let err = loop {
        match post_junk(&w, w.david, &key(3), &FILES, 0) {
            Ok(()) => n += 1,
            Err(e) => break e,
        }
        assert!(n < 200, "never full");
    };
    assert!(err.contains("Full"), "{err}");
    // revoked, its account's first device still removes it
    w.revoke_second();
    let s = sync(&mut d1, &rec);
    assert!(s.iter().all(|(_, st)| matches!(st, SetState::Ready(_))), "{s:?}");
    assert!(d1.ring.newest(&rec, &FILES, e).unwrap().0 > before);

    // the object's memory: a reserve only small bundles use, and then nothing
    w.local.service.lock().unwrap().mls.set_limits(limits(|l| {
        l.all = 8 << 20;
        l.reserve = 8 << 20;
    }));
    let big = post_junk(&w, w.david, &key(2), &FILES, 380_000).unwrap_err();
    assert!(big.contains("Full"), "{big}");
    post_junk(&w, w.david, &key(2), &FILES, 0).unwrap();
}

#[test]
fn accounts_flooding_small_bundles_never_block_anothers_removal() {
    let w = world();
    let rec = w.record;
    let mut people = Vec::new();
    for (i, name) in [(10u8, "ravi"), (20, "carol"), (30, "mia")] {
        let p = w.person(i, name, i + 1, i + 2);
        w.change(json!({"do": "add", "key": hex::encode(p), "role": "member"}));
        people.push((p, key(i + 2)));
    }
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut d2 = w.honest("david's second", w.david, key(3));
    let mut others: Vec<Device> = people.iter().map(|(p, k)| w.honest("someone's", *p, k.clone())).collect();
    let mut all: Vec<&mut Device> = vec![&mut d1, &mut d2];
    all.extend(others.iter_mut());
    settle(&mut all, &rec);
    let e = w.epoch(&GIT);
    let (before, _) = d1.ring.newest(&rec, &GIT, e).unwrap();
    // the object's memory is all but full, and three accounts flood Files
    // with small bundles
    let ceiling = w.local.service.lock().unwrap().mls.bytes() + (12 << 10);
    w.local.service.lock().unwrap().mls.set_limits(limits(|l| {
        l.small_way = 8 << 10;
        l.small_account = 8 << 10;
        l.all = ceiling;
        l.reserve = 0;
        l.need_keep = 1;
    }));
    // (each flood makes room from itself once it uses the most: the object
    // stays under its ceiling whatever comes)
    for (p, k) in &people {
        let mut n = 0;
        for _ in 0..40 {
            if post_junk(&w, *p, k, &FILES, 0).is_ok() {
                n += 1;
            }
            assert!(w.local.service.lock().unwrap().mls.bytes() <= ceiling);
        }
        assert!(n > 0);
    }
    // david revokes his second device: the removal in Git lands
    w.revoke_second();
    // (Files' junk claimed the epochs the evicted entries would have had:
    // david's device may only ask to be added again there)
    let s = sync(&mut d1, &rec);
    assert!(s.iter().any(|(at, st)| *at == GIT && matches!(st, SetState::Ready(_))), "{s:?}");
    assert!(d1.ring.newest(&rec, &GIT, e).unwrap().0 > before);
    assert!(w.local.service.lock().unwrap().mls.bytes() <= ceiling);
    // whoever's entries went to make room is added again and catches up
    w.local.service.lock().unwrap().mls.set_limits(limits(|_| {}));
    let mut all: Vec<&mut Device> = vec![&mut d1];
    all.extend(others.iter_mut());
    settle(&mut all, &rec);
    let f = w.epoch(&FILES);
    for d in &others {
        assert_eq!(d.ring.newest(&rec, &GIT, e), d1.ring.newest(&rec, &GIT, e));
        assert_eq!(d.ring.newest(&rec, &FILES, f), d1.ring.newest(&rec, &FILES, f), "{}", d.name);
    }
    assert!(d1.ring.key(&rec, &FILES, f).is_some());
}

#[test]
fn an_accounts_bytes_and_posts_outlive_its_ways() {
    let w = world();
    let rec = w.record;
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut d2 = w.honest("david's second", w.david, key(3));
    settle(&mut [&mut d1, &mut d2], &rec);
    w.local.service.lock().unwrap().mls.set_limits(limits(|l| l.account_bytes = 1_500_000));
    post_junk(&w, w.david, &key(3), &FILES, 380_000).unwrap();
    // the way goes; what it posted still counts for its account
    w.revoke_second();
    let e = post_junk(&w, w.david, &key(2), &FILES, 380_000).unwrap_err();
    assert!(e.contains("Full"), "{e}");
    // posts an hour are per account too
    w.local.service.lock().unwrap().mls.set_limits(limits(|l| {
        l.posts_way = 1000;
        l.posts_account = 8;
    }));
    w.u.add_way(&w.david, &key(2), &key(4), DEVICE, None).unwrap();
    // two ways of one account together stop at the account's limit
    // (the devices' own commits to Git this hour count too)
    let (mut ok, mut refused) = (0, 0);
    for i in 0..20 {
        let way = if i % 2 == 0 { key(2) } else { key(4) };
        match post_junk(&w, w.david, &way, &GIT, 0) {
            Ok(()) => ok += 1,
            Err(e) => {
                assert!(e.contains("TooMany"), "{e}");
                refused += 1;
            }
        }
    }
    assert!((4..=8).contains(&ok) && refused == 20 - ok, "{ok}");
}

#[test]
fn a_group_whose_every_member_fell_behind_starts_again() {
    let w = world();
    let rec = w.record;
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut r1 = w.honest("ravi's", ravi, key(12));
    settle(&mut [&mut d1, &mut r1], &rec);
    let e = w.epoch(&FILES);
    let (before, k) = d1.ring.newest(&rec, &FILES, e).unwrap();
    // while both are away the window moves past everything they read
    w.local.service.lock().unwrap().mls.set_group_keep(2);
    for _ in 0..4 {
        post_junk(&w, ravi, &key(12), &FILES, 0).unwrap();
    }
    for d in [&mut d1, &mut r1] {
        let s = sync(d, &rec);
        assert!(s.iter().any(|(at, st)| *at == FILES && matches!(st, SetState::Waiting(_))), "{s:?}");
    }
    settle(&mut [&mut d1, &mut r1], &rec);
    let now = d1.ring.newest(&rec, &FILES, e).expect("started again");
    assert_eq!(r1.ring.newest(&rec, &FILES, e), Some(now));
    // what was sealed before still opens
    assert_eq!(r1.ring.key_at(&rec, &FILES, before), Some(k));
}

#[test]
fn a_device_that_lost_its_own_commit_is_added_again() {
    let w = world();
    let rec = w.record;
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut r1 = w.honest("ravi's", ravi, key(12));
    settle(&mut [&mut d1, &mut r1], &rec);
    // david's device keeps its ring just before each commit of its own,
    // commits a new member in, and crashes before it saves again
    let kept = Arc::new(std::sync::Mutex::new(None));
    let k2 = kept.clone();
    d1.ring.set_persist(Arc::new(move |b| { *k2.lock().unwrap() = Some(b); Ok(()) }));
    let mia = w.person(30, "mia", 31, 32);
    w.change(json!({"do": "add", "key": hex::encode(mia), "role": "member"}));
    let mut m1 = w.honest("mia's", mia, key(32));
    sync(&mut d1, &rec);
    let saved = kept.lock().unwrap().take().expect("kept before its commit");
    let ring = KeyRing::load_saved(w.fleet, w.david, Arc::new(key(2)), &saved).unwrap();
    let mut d1 = Device { ring, ..d1 };
    // the others move on past its commit
    w.change(json!({"do": "remove", "key": hex::encode(mia)}));
    settle(&mut [&mut r1, &mut m1], &rec);
    // reading its own commit back it cannot, and the next is past it: it
    // asks to be added again, and is
    settle(&mut [&mut d1, &mut r1], &rec);
    let e = w.epoch(&FILES);
    assert!(d1.ring.key(&rec, &FILES, e).is_some());
    assert_eq!(d1.ring.newest(&rec, &FILES, e), r1.ring.newest(&rec, &FILES, e));
}

#[test]
fn the_worker_takes_no_place_past_its_logs_and_a_take_alone_clears_no_mark() {
    let w = world();
    let rec = w.record;
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut r1 = w.honest("ravi's", ravi, key(12));
    settle(&mut [&mut d1, &mut r1], &rec);
    let gid = commonty_accounts_worker::mls::group_id(&rec, &FILES);
    let way = key(12);
    let net = commonty_accounts_keys::Mls { t: &w.local, owner: w.fleet, account: ravi, way: &way };
    // a commit naming a place past the names log, which devices would wait for
    let count = net.read(&gid, 0).unwrap().count;
    let tag = commonty_accounts_keys::Tag { record: 1, names: u64::MAX, epoch: 0, gen: 0, after: count, starts: false }.bytes();
    let mut j = junk(&gid, 0, count);
    let at = j.len() - 10 - tag.len();
    j[at..at + tag.len()].copy_from_slice(&tag);
    let b = commonty_accounts_keys::Bundle { commit: j.clone(), welcome: None, keys: j };
    assert!(net.post(&rec, &FILES, count, &b.encode()).unwrap_err().contains("Place"));
    // ravi's device says it is behind; david takes one of its packages and
    // posts nothing: the mark stays
    net.behind(&rec, &FILES).unwrap();
    let dn = commonty_accounts_keys::Mls { t: &w.local, owner: w.fleet, account: w.david, way: &key(2) as &dyn Speaker };
    let ravi_way = Speaker::public(&key(12));
    assert!(!dn.take(&rec, &FILES, &[ravi_way]).unwrap().is_empty());
    assert_eq!(net.read(&gid, 0).unwrap().behind, vec![ravi_way]);
    // its next sync, and david's commit adding it again, clear it
    settle(&mut [&mut r1, &mut d1], &rec);
    assert!(net.read(&gid, 0).unwrap().behind.is_empty());
    let e = w.epoch(&FILES);
    assert_eq!(r1.ring.newest(&rec, &FILES, e), d1.ring.newest(&rec, &FILES, e));
}

#[test]
fn junk_at_a_devices_epoch_then_past_it_changes_nothing() {
    let w = world();
    let rec = w.record;
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do": "add", "key": hex::encode(ravi), "role": "member"}));
    let mut d1 = w.honest("david's first", w.david, key(2));
    let mut r1 = w.honest("ravi's", ravi, key(12));
    settle(&mut [&mut d1, &mut r1], &rec);
    let gid = commonty_accounts_worker::mls::group_id(&rec, &FILES);
    let way = key(12);
    let net = commonty_accounts_keys::Mls { t: &w.local, owner: w.fleet, account: ravi, way: &way };
    // one at the epoch the group is at (it does not open), one past it
    let mine = net.read(&gid, 0).unwrap().count;
    for e in [mine, mine + 1] {
        let count = net.read(&gid, 0).unwrap().count;
        let j = junk(&gid, e, count);
        let b = commonty_accounts_keys::Bundle { commit: j.clone(), welcome: None, keys: j };
        net.post(&rec, &FILES, count, &b.encode()).unwrap();
    }
    let s = d1.ring.sync(&d1.users, d1.t.as_ref(), &rec).unwrap();
    assert!(s.sets.iter().all(|(_, st)| matches!(st, SetState::Ready(_))), "{:?}", s.sets);
    assert!(net.read(&gid, 0).unwrap().behind.is_empty());
}

#[test]
fn shared_files_are_independently_owned_sealed_and_revoked() {
    use commonty_accounts_keys::content::{BoxStore, Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::MemStore;
    let w = world();
    let owner_way = key(2);
    let member_way = key(12);
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do":"add", "key":hex::encode(ravi), "role":"member"}));
    let mut owner = w.honest("owner", w.david, key(2));
    let mut member = w.honest("member", ravi, key(12));
    settle(&mut [&mut owner, &mut member], &w.record);
    let boxes: Vec<_> = (0..3).map(|i| BoxStore { home:Some(i as u64+1),region:Some(1),disk: [i + 1; 32], store: retaining_store(&w,32 << 20) }).collect();
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([9; 32]) };
    let secret = b"A private design owned by the organisation, not its founder";
    let first = {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &owner_way, &mut owner.ring, namespace.clone(), &boxes).unwrap();
        c.put("plans/private.txt", secret, 123).unwrap();
        // Streaming crosses chunk boundaries without buffering the file, and
        // an interrupted source cannot replace the previous accepted entry.
        let big = vec![23; 2 * 1024 * 1024 + 51];
        c.put_reader("large.bin", &mut std::io::Cursor::new(&big), 124).unwrap();
        let mut roundtrip = Vec::new();
        std::io::Read::read_to_end(&mut c.reader("large.bin").unwrap(), &mut roundtrip).unwrap();
        assert_eq!(roundtrip, big);
        // read by range across chunk edges, after the namespace is done with
        let f = c.range_file("large.bin").unwrap();
        assert_eq!(f.size(), big.len() as u64);
        for (at, len) in [(0u64, 10u64), (1024 * 1024 - 3, 7), (2 * 1024 * 1024 + 40, 100), (5, 3 * 1024 * 1024)] {
            let want = &big[at as usize..((at + len) as usize).min(big.len())];
            assert_eq!(f.read_range(at, len).unwrap(), want, "{at}+{len}");
        }
        assert!(c.range_file("missing").is_err());
        struct Broken;
        impl std::io::Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> { Err(std::io::Error::other("source failed")) }
        }
        assert!(c.put_reader("plans/private.txt", &mut Broken, 125).is_err());
        assert_eq!(c.get("plans/private.txt").unwrap(), secret);
        c.commit().unwrap()
    };
    {
        let c = Content::open(&member.users, member.t.as_ref(), ravi, &member_way, &mut member.ring, namespace.clone(), &boxes).unwrap();
        assert_eq!(c.get("plans/private.txt").unwrap(), secret);
        for blob in boxes[0].store.list("s/").unwrap().into_iter().filter(|name|!name.contains("/recovery/")) {
            let admission = c.admission(&blob).unwrap();
            let bytes = boxes[0].store.get(&blob).unwrap();
            admission.verify_blob(&blob, &bytes).unwrap();
            assert!(admission.verify_blob(&blob, b"new unadmitted content").is_err());
        }
    }
    for b in &boxes {
        for name in b.store.list("s/").unwrap() {
            assert!(!name.contains("plans"));
            let raw = b.store.get(&name).unwrap();
            assert!(!raw.windows(secret.len()).any(|x| x == secret));
        }
    }
    // Two pieces suffice even when a whole disk is unavailable.
    let degraded = vec![boxes[0].clone(), boxes[1].clone(), BoxStore { home:None,region:None,disk: boxes[2].disk, store: Arc::new(MemStore::new(0)) }];
    {
        let c = Content::open(&member.users, member.t.as_ref(), ravi, &member_way, &mut member.ring, namespace.clone(), &degraded).unwrap();
        assert_eq!(c.get("plans/private.txt").unwrap(), secret);
    }
    // Removing an account rotates the MLS key and reseals existing bytes.
    // The removed account cannot read a fresh head or submit its old receipt.
    w.change(json!({"do":"remove", "key":hex::encode(ravi)}));
    settle(&mut [&mut owner], &w.record);
    let next = {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &owner_way, &mut owner.ring, namespace.clone(), &boxes).unwrap();
        c.reseal().unwrap()
    };
    assert_eq!(first.request.version.logical, next.request.version.logical);
    assert_ne!(first.request.version.ciphertext, next.request.version.ciphertext);
    owner.users.remember_content(std::slice::from_ref(&first)).unwrap();
    assert_eq!(owner.users.content_seen(), std::slice::from_ref(&next));
    let mut fork = next.clone();
    fork.request.version.ciphertext = hex::encode([99;32]);
    fork.request.signature = hex::encode(Speaker::sign(&owner_way, &fork.request.bytes(&w.fleet)));
    fork.signature = hex::encode(ed25519_dalek::Signer::sign(&key(77), &fork.bytes(&w.fleet)).to_bytes());
    assert!(owner.users.remember_content(&[fork]).is_err());
    assert!(Content::open(&member.users, member.t.as_ref(), ravi, &member_way, &mut member.ring, namespace.clone(), &boxes).is_err());
    {
        let c = Content::open(&owner.users, owner.t.as_ref(), w.david, &owner_way, &mut owner.ring, namespace, &boxes).unwrap();
        assert_eq!(c.get("plans/private.txt").unwrap(), secret);
    }
}

// Revoking re-encrypts nothing (storage.md, Key hierarchy): a removal moves
// the key, the next write stores only its own chunks and the manifest, and
// moves the manifest on with a link of the epoch chain. The removed member
// holds no key of the new epoch; someone added later reads every file,
// old ones through the chain. Entries are checked against Write at their
// position: one signed by a reader, or by a member after their removal, is
// refused. The same bytes in two namespaces share no stored name.
#[test]
fn revoking_reencrypts_nothing_and_the_chain_reads_history() {
    use commonty_accounts_keys::content::{BoxStore, Content};
    use commonty_accounts_worker::content::Namespace;
    let w = world();
    let (dw, rw, gw, mw) = (key(2), key(12), key(22), key(32));
    let ravi = w.person(10, "ravi", 11, 12);
    let gita = w.person(20, "gita", 21, 22);
    w.change(json!({"do":"add", "key":hex::encode(ravi), "role":"member"}));
    w.change(json!({"do":"add", "key":hex::encode(gita), "role":"guest"}));
    let mut owner = w.honest("owner", w.david, key(2));
    let mut member = w.honest("member", ravi, key(12));
    let mut guest = w.honest("guest", gita, key(22));
    settle(&mut [&mut owner, &mut member, &mut guest], &w.record);
    let boxes: Vec<_> = (0..3).map(|i| BoxStore { home:Some(i as u64+1),region:Some(1),disk: [i + 1; 32], store: retaining_store(&w,64 << 20) }).collect();
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([4; 32]) };
    let other = Namespace { thing: hex::encode([5; 32]), ..namespace.clone() };
    let old: Vec<u8> = (0..3 * 1024 * 1024 + 5).map(|i: usize| (i / 997 % 251) as u8).collect();
    let first = {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &dw, &mut owner.ring, namespace.clone(), &boxes).unwrap();
        c.put("old.bin", &old, 1).unwrap();
        c.commit().unwrap()
    };
    {
        let mut c = Content::open(&member.users, member.t.as_ref(), ravi, &rw, &mut member.ring, namespace.clone(), &boxes).unwrap();
        c.put("ravi.txt", b"written by a member with Write", 2).unwrap();
        c.commit().unwrap();
    }
    // the same bytes in another namespace: no stored name in common (no
    // convergent names a box could match), dedup never crosses namespaces
    let names = |b: &BoxStore| b.store.list("s/").unwrap().into_iter().filter(|n|!n.contains("/recovery/")).map(|n| n.rsplit('/').next().unwrap().to_string()).collect::<std::collections::BTreeSet<_>>();
    let before_other = names(&boxes[0]);
    {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &dw, &mut owner.ring, other.clone(), &boxes).unwrap();
        c.put("old.bin", &old, 1).unwrap();
        c.commit().unwrap();
    }
    let after_other = names(&boxes[0]);
    assert_eq!(after_other.len() - before_other.len(), 5, "four new pieces on this disk and a manifest: nothing shared");
    let held: Vec<_> = boxes.iter().map(|b| b.store.list("s/").unwrap().into_iter().filter(|n| n.contains("/pieces/")).collect::<std::collections::BTreeSet<_>>()).collect();

    w.change(json!({"do":"remove", "key":hex::encode(ravi)}));
    settle(&mut [&mut owner, &mut guest], &w.record);
    let next = {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &dw, &mut owner.ring, namespace.clone(), &boxes).unwrap();
        assert!(c.needs_reseal());
        assert_eq!(c.get("old.bin").unwrap(), old, "old data opens under its own epoch");
        c.put("new.txt", b"after the removal", 3).unwrap();
        c.commit().unwrap()
    };
    // nothing re-encrypted: every piece from before is still there, and the
    // write added at most its own chunk's three pieces (a tiny chunk's
    // padding piece is all zeros, and so named as another's)
    let mut added = 0;
    for (b, before) in boxes.iter().zip(&held) {
        let now: std::collections::BTreeSet<_> = b.store.list("s/").unwrap().into_iter().filter(|n| n.contains("/pieces/")).collect();
        assert!(before.is_subset(&now));
        added += now.len() - before.len();
    }
    assert!((1..=3).contains(&added), "{added}");
    let (f, n) = (first.request.version.parsed().unwrap(), next.request.version.parsed().unwrap());
    assert!(n.epoch > f.epoch || n.generation > f.generation);
    // the removed member's ring never gets the key the new head is under
    let (record, _, _) = namespace.parsed().unwrap();
    assert!(member.ring.key_at(&record, &n.keyset, (n.epoch, n.generation)).is_none());
    let _ = member.ring.sync(&member.users, member.t.as_ref(), &record);
    assert!(member.ring.key_at(&record, &n.keyset, (n.epoch, n.generation)).is_none());
    assert!(Content::open(&member.users, member.t.as_ref(), ravi, &rw, &mut member.ring, namespace.clone(), &boxes).is_err());
    // the guest reads all, the file of a member since removed included: it
    // was written while they had Write
    {
        let c = Content::open(&guest.users, guest.t.as_ref(), gita, &gw, &mut guest.ring, namespace.clone(), &boxes).unwrap();
        assert_eq!(c.get("old.bin").unwrap(), old);
        assert_eq!(c.get("ravi.txt").unwrap(), b"written by a member with Write");
        assert_eq!(c.get("new.txt").unwrap(), b"after the removal");
    }
    // someone added after reads everything: the chain needs only the newest
    // key (the walk alone is in content's own tests)
    let mina = w.person(30, "mina", 31, 32);
    w.change(json!({"do":"add", "key":hex::encode(mina), "role":"member"}));
    let mut late = w.honest("late", mina, key(32));
    settle(&mut [&mut owner, &mut guest, &mut late], &w.record);
    {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &dw, &mut owner.ring, namespace.clone(), &boxes).unwrap();
        if c.needs_reseal() { c.reseal().unwrap(); }
    }
    {
        let c = Content::open(&late.users, late.t.as_ref(), mina, &mw, &mut late.ring, namespace.clone(), &boxes).unwrap();
        assert_eq!(c.get("old.bin").unwrap(), old);
        assert_eq!(c.get("new.txt").unwrap(), b"after the removal");
    }
    // an entry signed by a reader, or by the removed member at the positions
    // after their removal: refused (an injected file never opens)
    let chain = owner.users.access_read(&record, &w.david, &dw).unwrap();
    let names_key = owner.users.pinned_names_key().unwrap();
    let mut h = n;
    h.names = owner.users.records().len() as u64;
    h.access = chain.changes.len() as u64;
    let now = owner.users.info().unwrap()["now"].as_u64().unwrap();
    let check_at = |account: Key, way: &SigningKey| {
        let bytes = b"an entry".to_vec();
        let sig = hex::encode(Speaker::sign(way, &bytes));
        commonty_accounts_worker::content::entry_policy(&owner.users.owner(), &names_key, owner.users.admins(), &owner.users.records(), &chain.changes,
            &namespace, &account, &Speaker::public(way), now, &h, &bytes, &sig)
    };
    assert!(check_at(w.david, &dw).is_ok());
    assert!(check_at(gita, &gw).is_err(), "a reader cannot author an entry");
    assert!(check_at(ravi, &rw).is_err(), "a removed member cannot author one now");
    assert!(check_at(w.david, &key(99)).is_err(), "nor a key that is no way of the account");
}

// An album points at its owner's copy (shared-content.md, Who reads and
// writes, rule 8): its current reader key reads at a box exactly the
// bundles of the owner's personal space the album references, their pieces
// and stripe records and nothing else of that space; a bundle taken out of
// the references, or a member taken out of the album (the key moves), is
// refused at once. Only the writer's own space can be referenced.
#[test]
fn an_album_reads_exactly_what_it_references_until_it_stops() {
    use commonty_accounts_keys::content::{reader_public, Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::PieceStore;
    use commonty_storage_net::wire::{Op, Request, Status};
    let w = world();
    let (dw, rw) = (key(2), key(12));
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do":"add", "key":hex::encode(ravi), "role":"member"}));
    let mut owner = w.honest("owner", w.david, key(2));
    let mut member = w.honest("member", ravi, key(12));
    settle(&mut [&mut owner, &mut member], &w.record);
    let album = Namespace { record: hex::encode(w.record), service: "photos".into(), thing: hex::encode([7; 32]) };
    let b = Boxes::new(&w);
    let p = Content::prepare(&owner.users, owner.t.as_ref(), w.david, &dw, &mut owner.ring, album.clone()).unwrap();
    let stores = b.stores(&w, p.reader(), w.david, key(2), &album);
    {
        let mut c = Content::open_prepared(&owner.users, w.david, &dw, &mut owner.ring, p, &stores).unwrap();
        c.put("entries/beach", b"an album entry pointing at the owner's copy", 1).unwrap();
        c.commit().unwrap();
    }
    let p = Content::prepare(&member.users, member.t.as_ref(), ravi, &rw, &mut member.ring, album.clone()).unwrap();
    let seed = **p.reader();
    let reader = reader_public(&seed);
    // two bundles of the owner's personal space, as the box holds them
    let (photo, other) = ([0x31u8; 32], [0x32u8; 32]);
    let storage = owner.users.content_refs(&album, &w.david, &dw, &[photo]).unwrap();
    let space = commonty_storage::boxes::owner_prefix(&storage);
    let piece = |bundle: &[u8; 32]| commonty_storage::stripe::piece_name(bundle, 2, 1, 0);
    let stripe = commonty_storage::stripe::stripe_name(&photo, 2, 1);
    for (name, bytes) in [(piece(&photo), b"photo piece".to_vec()), (piece(&other), b"another photo".to_vec()), (stripe.clone(), b"stripe".to_vec()),
        ("index/0000000000000001".to_string(), b"the owner's catalog".to_vec())] {
        b.disks[0].put(&format!("{space}{name}"), &bytes).unwrap();
    }
    let now = owner.users.info().unwrap()["now"].as_u64().unwrap();
    let ask = |from: Key, op: Op, name: &str| {
        let full = format!("s/{}/photos/{}/ref/{}/{name}", album.record, album.thing, hex::encode(storage));
        let a = b.gates[0].answer(&Request { op, name: full, a: 0, b: 0, to: [0; 32], from, time: now, nonce: [0; 16], disk: 0, body: vec![] }, b.disks[0].as_ref(), now);
        (a.status, a.body)
    };
    assert_eq!(ask(reader, Op::Get, &piece(&photo)), (Status::Ok, b"photo piece".to_vec()));
    assert_eq!(ask(reader, Op::Get, &stripe).0, Status::Ok);
    assert_eq!(ask(reader, Op::Get, &piece(&other)).0, Status::Refused, "not referenced");
    assert_eq!(ask(reader, Op::Get, "index/0000000000000001").0, Status::Refused, "nothing but pieces and stripes");
    assert_eq!(ask(reader, Op::Put, &piece(&photo)).0, Status::Refused, "read only");
    assert_eq!(ask([9; 32], Op::Get, &piece(&photo)).0, Status::Refused, "only the album's reader key");
    // a member's references go into their own space, never the owner's
    let mine = [0x41u8; 32];
    let ravi_storage = member.users.content_refs(&album, &ravi, &rw, &[mine]).unwrap();
    assert_ne!(ravi_storage, storage);
    b.disks[0].put(&format!("{}{}", commonty_storage::boxes::owner_prefix(&ravi_storage), piece(&mine)), b"ravi's photo").unwrap();
    let ask_in = |space: &Key, from: Key, name: &str| {
        let full = format!("s/{}/photos/{}/ref/{}/{name}", album.record, album.thing, hex::encode(space));
        b.gates[0].answer(&Request { op: Op::Get, name: full, a: 0, b: 0, to: [0; 32], from, time: now, nonce: [0; 16], disk: 0, body: vec![] }, b.disks[0].as_ref(), now).status
    };
    assert_eq!(ask_in(&ravi_storage, reader, &piece(&mine)), Status::Ok);
    // losing Write ends the grant at once, though the references were posted
    w.change(json!({"do":"setRole", "key":hex::encode(ravi), "role":"guest"}));
    settle(&mut [&mut owner, &mut member], &w.record);
    assert_eq!(ask_in(&ravi_storage, reader, &piece(&mine)), Status::Refused, "no Write, no grant");
    // and the question dropped the references: Write again brings none back
    w.change(json!({"do":"setRole", "key":hex::encode(ravi), "role":"member"}));
    settle(&mut [&mut owner, &mut member], &w.record);
    assert_eq!(ask_in(&ravi_storage, reader, &piece(&mine)), Status::Refused, "dropped");
    w.change(json!({"do":"setRole", "key":hex::encode(ravi), "role":"guest"}));
    settle(&mut [&mut owner, &mut member], &w.record);
    // without Write it may still take references back, never add one
    assert!(member.users.content_refs(&album, &ravi, &rw, &[mine, [0x42; 32]]).is_err());
    member.users.content_refs(&album, &ravi, &rw, &[]).unwrap();
    // given Write again: nothing comes back by itself
    w.change(json!({"do":"setRole", "key":hex::encode(ravi), "role":"member"}));
    settle(&mut [&mut owner, &mut member], &w.record);
    assert_eq!(ask_in(&ravi_storage, reader, &piece(&mine)), Status::Refused);
    // taken out of the album: refused at once
    // so many references and no more
    let many = |n: usize| (0..n).map(|i| {
        let mut o = [0x55; 32];
        o[..8].copy_from_slice(&(i as u64).to_be_bytes());
        o
    }).collect::<Vec<Key>>();
    owner.users.content_refs(&album, &w.david, &dw, &many(commonty_accounts_worker::content::MOST_REFS)).unwrap();
    assert!(owner.users.content_refs(&album, &w.david, &dw, &many(commonty_accounts_worker::content::MOST_REFS + 1)).is_err());
    owner.users.content_refs(&album, &w.david, &dw, &[other]).unwrap();
    assert_eq!(ask(reader, Op::Get, &piece(&photo)).0, Status::Refused);
    assert_eq!(ask(reader, Op::Get, &piece(&other)).0, Status::Ok);
    // the member taken out: the album's key moves, the old reader key is refused
    w.change(json!({"do":"remove", "key":hex::encode(ravi)}));
    settle(&mut [&mut owner], &w.record);
    let p = Content::prepare(&owner.users, owner.t.as_ref(), w.david, &dw, &mut owner.ring, album.clone()).unwrap();
    assert_ne!(reader_public(p.reader()), reader);
    assert_eq!(ask(reader, Op::Get, &piece(&other)).0, Status::Refused);
    assert_eq!(ask(reader_public(p.reader()), Op::Get, &piece(&other)).0, Status::Ok);
}

// a reader key as a device holds it, to sign its proof
struct Reader(commonty_storage::keys::FileDeviceKey);
struct WayDevice(SigningKey,commonty_storage::keys::FileDeviceKey);
impl commonty_storage::keys::KeySigner for WayDevice {
    fn public(&self)->Key{Speaker::public(&self.0)}
    fn sign(&self,message:&[u8])->[u8;64]{Speaker::sign(&self.0,message)}
}
impl commonty_storage::keys::DeviceKey for WayDevice {
    fn seal_public(&self)->Key{commonty_storage::keys::DeviceKey::seal_public(&self.1)}
    fn unseal(&self,sealed:&[u8])->Result<Vec<u8>,commonty_storage::Error>{commonty_storage::keys::DeviceKey::unseal(&self.1,sealed)}
}
impl Speaker for Reader {
    fn public(&self) -> Key { commonty_storage::keys::KeySigner::public(&self.0) }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] { commonty_storage::keys::KeySigner::sign(&self.0, bytes) }
}

#[test]
fn boxes_learn_no_one_and_a_removed_member_reads_nothing_once_the_key_moves() {
    use commonty_accounts_keys::content::{reader_public, Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::PieceStore;
    let w = world();
    let (dw, rw, gw) = (key(2), key(12), key(22));
    let ravi = w.person(10, "ravi", 11, 12);
    let gita = w.person(20, "gita", 21, 22);
    w.change(json!({"do":"add", "key":hex::encode(ravi), "role":"member"}));
    w.change(json!({"do":"add", "key":hex::encode(gita), "role":"guest"}));
    let mut owner = w.honest("owner", w.david, key(2));
    let mut member = w.honest("member", ravi, key(12));
    let mut guest = w.honest("guest", gita, key(22));
    settle(&mut [&mut owner, &mut member, &mut guest], &w.record);
    let namespace = Namespace { record: hex::encode(w.record), service: "photos".into(), thing: hex::encode([9;32]) };
    let b = Boxes::new(&w);
    let photo = b"an album's photo, sealed";

    let p = Content::prepare(&owner.users, owner.t.as_ref(), w.david, &key(2), &mut owner.ring, namespace.clone()).unwrap();
    let first_reader = reader_public(p.reader());
    let stores = b.stores(&w, p.reader(), w.david, key(2), &namespace);
    {
        let mut c = Content::open_prepared(&owner.users, w.david, &dw, &mut owner.ring, p, &stores).unwrap();
        c.put("2026/beach.jpg", photo, 1).unwrap();
        c.commit().unwrap();
    }
    let p = Content::prepare(&member.users, member.t.as_ref(), ravi, &key(12), &mut member.ring, namespace.clone()).unwrap();
    assert_eq!(reader_public(p.reader()), first_reader, "one reader key for everyone holding the key");
    let member_seed = **p.reader();
    let member_stores = b.stores(&w, p.reader(), ravi, key(12), &namespace);
    {
        let mut c = Content::open_prepared(&member.users, ravi, &rw, &mut member.ring, p, &member_stores).unwrap();
        assert_eq!(c.get("2026/beach.jpg").unwrap(), photo);
        c.put("2026/dog.jpg", b"the member adds one", 2).unwrap();
        c.commit().unwrap();
    }
    let p = Content::prepare(&guest.users, guest.t.as_ref(), gita, &key(22), &mut guest.ring, namespace.clone()).unwrap();
    let guest_stores = b.stores(&w, p.reader(), gita, key(22), &namespace);
    {
        let c = Content::open_prepared(&guest.users, gita, &gw, &mut guest.ring, p, &guest_stores).unwrap();
        assert_eq!(c.get("2026/dog.jpg").unwrap(), b"the member adds one");
    }
    let blob = format!("s/{}/photos/{}/pieces/{}", namespace.record, namespace.thing, blake3::hash(b"x"));
    // a guest gets no write ticket, so no box takes a blob from it
    assert!(guest.users.content_ticket(&namespace, &gita, &key(22), false, &[7; 32], &[1; 32]).is_err());
    // nor names a reader key, even one it holds and proves
    let at = commonty_accounts_core::access::keyset_of(&w.u.access_read(&w.record, &w.david, &w.david_dev).unwrap().access, Service::Photos, &[9;32]).at;
    let place = commonty_accounts_worker::mls::place_bytes(&at);
    let epoch = w.epoch(&at);
    let own = Reader(commonty_storage::keys::FileDeviceKey::from_secret([43; 32]));
    assert!(guest.users.content_reader(&namespace, &gita, &key(22), &place, epoch, 0, &[Speaker::public(&key(22))], &own).is_err());

    // A ticket is good once, from the key it names, at the box it names.
    {
        use commonty_storage::keys::KeySigner;
        use commonty_storage_net::wire::{Op, Request, Status};
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let one_off = commonty_storage::keys::FileDeviceKey::from_secret([44; 32]);
        let ticket = member.users.content_ticket(&namespace, &ravi, &key(12), false, &one_off.public(), &[1; 32]).unwrap();
        let body = serde_json::to_vec(&ticket).unwrap();
        let ticket_path = format!("s/{}/photos/{}/ticket", namespace.record, namespace.thing);
        let ask = |gate: usize, from: Key, op: Op, name: &str, body: &[u8]| b.gates[gate].answer(&Request { op, name: name.into(), a: 0, b: 0,
            to: [0;32], from, time: now, nonce: [0;16], disk: 0, body: body.to_vec() }, b.disks[gate].as_ref(), now).status;
        // someone who saw it, registering it from their own key or at another box
        assert_eq!(ask(0, [45; 32], Op::Put, &ticket_path, &body), Status::Refused);
        assert_eq!(ask(1, one_off.public(), Op::Put, &ticket_path, &body), Status::Refused);
        assert_eq!(ask(0, one_off.public(), Op::Put, &ticket_path, &body), Status::Ok);
        assert_eq!(ask(0, one_off.public(), Op::Put, &ticket_path, &body), Status::Refused);
        assert_eq!(ask(0, one_off.public(), Op::Put, &blob, b"x"), Status::Ok);
        assert_eq!(ask(0, [45; 32], Op::Put, &blob, b"x"), Status::Refused);
        // a write ticket deletes nothing
        assert_eq!(ask(0, one_off.public(), Op::Delete, &blob, b""), Status::Refused);
    }
    assert!(guest_stores[0].store.put(&blob, b"x").is_err());

    // What the boxes saw: the reader key and one-off write keys. No account,
    // no device, no way of anyone.
    let who: Vec<Key> = [w.david, ravi, gita].into_iter()
        .chain([2u8, 3, 5, 11, 12, 21, 22].into_iter().map(|i| Speaker::public(&key(i)))).collect();
    assert!(b.seen.lock().unwrap().iter().all(|k| !who.contains(k)));
    assert!(b.seen.lock().unwrap().contains(&first_reader));

    // any other key reads nothing
    let stranger = b.stores(&w, &[42; 32], gita, key(22), &namespace);
    let piece = b.disks[0].list("s/").unwrap().into_iter().find(|n| n.contains("/pieces/")).unwrap();
    assert!(stranger[0].store.get(&piece).is_err());
    assert!(member_stores[0].store.get(&piece).is_ok());

    // Removing the member moves the key set's epoch: its reader key and its
    // write ticket stop at once, and it cannot name an old reader again.
    w.change(json!({"do":"remove", "key":hex::encode(ravi)}));
    assert!(member_stores[0].store.get(&piece).is_err());
    assert!(member_stores[0].store.put(&blob, b"x").is_err());
    assert!(member.users.content_ticket(&namespace, &ravi, &key(12), false, &[7; 32], &[1; 32]).is_err());
    let old = Reader(commonty_storage::keys::FileDeviceKey::from_secret(member_seed));
    for e in [epoch, epoch + 1] {
        assert!(member.users.content_reader(&namespace, &ravi, &key(12), &place, e, 0, &[Speaker::public(&key(12))], &old).is_err());
    }
    // the guest, before any writer took the new key, opens nothing yet
    settle(&mut [&mut guest], &w.record);
    assert!(Content::prepare(&guest.users, guest.t.as_ref(), gita, &key(22), &mut guest.ring, namespace.clone()).is_err());

    // The owner's device takes the new key and names the new reader; the
    // guest, still in, reads with it; the removed member's old one stays shut.
    settle(&mut [&mut owner, &mut guest], &w.record);
    // a writer naming a reader key it does not hold is refused
    let new_epoch = w.epoch(&at);
    {
        struct Liar;
        impl Speaker for Liar {
            fn public(&self) -> Key { [46; 32] }
            fn sign(&self, _: &[u8]) -> [u8; 64] { [0; 64] }
        }
        assert!(owner.users.content_reader(&namespace, &w.david, &key(2), &place, new_epoch, 0, &[Speaker::public(&key(2))], &Liar).is_err());
    }
    let p = Content::prepare(&owner.users, owner.t.as_ref(), w.david, &key(2), &mut owner.ring, namespace.clone()).unwrap();
    assert_ne!(reader_public(p.reader()), first_reader);
    let stores = b.stores(&w, p.reader(), w.david, key(2), &namespace);
    {
        let mut c = Content::open_prepared(&owner.users, w.david, &dw, &mut owner.ring, p, &stores).unwrap();
        assert_eq!(c.get("2026/beach.jpg").unwrap(), photo);
        c.reseal().unwrap();
    }
    let p = Content::prepare(&guest.users, guest.t.as_ref(), gita, &key(22), &mut guest.ring, namespace.clone()).unwrap();
    let guest_stores = b.stores(&w, p.reader(), gita, key(22), &namespace);
    {
        let c = Content::open_prepared(&guest.users, gita, &gw, &mut guest.ring, p, &guest_stores).unwrap();
        assert_eq!(c.get("2026/beach.jpg").unwrap(), photo);
    }
    let piece = b.disks[0].list("s/").unwrap().into_iter().find(|n| n.contains("/pieces/")).unwrap();
    assert!(member_stores[0].store.get(&piece).is_err());
    assert!(guest_stores[0].store.get(&piece).is_ok());
}

// Revoking a device takes its reads and writes at the boxes at once: the gate
// shows no reader key the revoked way could read with, its ticket stops, and
// the remaining device names a reader key of the next generation.
#[test]
fn a_revoked_device_loses_reads_and_writes_at_the_boxes_at_once() {
    use commonty_accounts_keys::content::{reader_public, Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::PieceStore;
    let w = world();
    let (first_way, second_way) = (key(2), key(3));
    let mut first = w.honest("first", w.david, key(2));
    let mut second = w.honest("second", w.david, key(3));
    settle(&mut [&mut first, &mut second], &w.record);
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([5;32]) };
    let b = Boxes::new(&w);
    let p = Content::prepare(&first.users, first.t.as_ref(), w.david, &first_way, &mut first.ring, namespace.clone()).unwrap();
    let before = reader_public(p.reader());
    let stores = b.stores(&w, p.reader(), w.david, key(2), &namespace);
    {
        let mut c = Content::open_prepared(&first.users, w.david, &first_way, &mut first.ring, p, &stores).unwrap();
        c.put("before.txt", b"sealed before the revoke", 1).unwrap();
        c.commit().unwrap();
    }
    let p = Content::prepare(&second.users, second.t.as_ref(), w.david, &second_way, &mut second.ring, namespace.clone()).unwrap();
    let revoked = b.stores(&w, p.reader(), w.david, key(3), &namespace);
    let piece = b.disks[0].list("s/").unwrap().into_iter().find(|n| n.contains("/pieces/")).unwrap();
    let blob = format!("s/{}/files/{}/pieces/{}", namespace.record, namespace.thing, blake3::hash(b"y"));
    assert!(revoked[0].store.get(&piece).is_ok());
    revoked[0].store.put(&blob, b"y").unwrap();

    w.revoke_second();
    // at once, before any device does anything: no reads, no writes
    assert!(revoked[0].store.get(&piece).is_err());
    assert!(revoked[0].store.put(&blob, b"y").is_err());
    assert!(second.users.content_ticket(&namespace, &w.david, &second_way, false, &[7; 32], &[1; 32]).is_err());
    // The remaining device, before its ring takes the removal, still holds
    // the key the revoked way holds: naming that generation's reader again,
    // with the group as it is, is refused.
    {
        use commonty_accounts_keys::content::reader_seed;
        let at = commonty_accounts_core::access::keyset_of(&w.u.access_read(&w.record, &w.david, &w.david_dev).unwrap().access, Service::Files, &[5;32]).at;
        let e = w.epoch(&at);
        let (id, raw) = first.ring.newest(&w.record, &at, e).unwrap();
        let members = first.ring.members(&w.record, &at).unwrap();
        assert!(members.contains(&Speaker::public(&key(3))), "the revoked way is still in the group");
        let seed = reader_seed(&raw, &namespace, &at, id.0, id.1);
        let signer = Reader(commonty_storage::keys::FileDeviceKey::from_secret(*seed));
        let place = commonty_accounts_worker::mls::place_bytes(&at);
        assert!(first.users.content_reader(&namespace, &w.david, &first_way, &place, id.0, id.1, &members, &signer).is_err());
        assert!(revoked[0].store.get(&piece).is_err());
    }
    settle(&mut [&mut first], &w.record);
    let p = Content::prepare(&first.users, first.t.as_ref(), w.david, &first_way, &mut first.ring, namespace.clone()).unwrap();
    assert_ne!(reader_public(p.reader()), before);
    assert!(revoked[0].store.get(&piece).is_err());
    let stores = b.stores(&w, p.reader(), w.david, key(2), &namespace);
    let mut c = Content::open_prepared(&first.users, w.david, &first_way, &mut first.ring, p, &stores).unwrap();
    assert_eq!(c.get("before.txt").unwrap(), b"sealed before the revoke");
    c.put("after.txt", b"sealed after", 2).unwrap();
    c.commit().unwrap();
    for name in b.disks[0].list("s/").unwrap() { assert!(revoked[0].store.get(&name).is_err()); }
}

// a box that takes `left` more blobs, then refuses
struct Flaky {
    inner: Arc<commonty_storage::boxes::MemStore>,
    left: std::sync::Mutex<usize>,
    hidden: Option<String>,
}
impl commonty_storage::boxes::PieceStore for Flaky {
    fn protection_receipt(&self,namespace:&str)->std::io::Result<Vec<u8>>{self.inner.protection_receipt(namespace)}
    fn shared_challenge(&self, namespace: &str)->std::io::Result<[u8;32]>{self.inner.shared_challenge(namespace)}
    fn authorize_shared(&self, namespace: &str, commit: [u8;32], authorization: &[u8])->std::io::Result<()>{self.inner.authorize_shared(namespace,commit,authorization)}
    fn retirement_proof(&self,name:&str)->std::io::Result<Vec<u8>>{self.inner.retirement_proof(name)}
    fn reserve_capacity(&self,namespace:&str,desired:u64)->std::io::Result<u64>{self.inner.reserve_capacity(namespace,desired)}
    fn capacity_grant(&self,namespace:&str)->std::io::Result<u64>{self.inner.capacity_grant(namespace)}
    fn charged_usage(&self,namespace:&str)->std::io::Result<u64>{self.inner.charged_usage(namespace)}
    fn authority_key(&self)->std::io::Result<[u8;32]>{self.inner.authority_key()}
    fn recovery_receipt(&self,name:&str,epoch:u64)->std::io::Result<Vec<u8>>{self.inner.recovery_receipt(name,epoch)}
    fn admit_recovery_certificate(&self,name:&str,bytes:&[u8])->std::io::Result<()>{self.inner.admit_recovery_certificate(name,bytes)}
    fn retention_capability(&self)->std::io::Result<bool>{self.inner.retention_capability()}
    fn retention_protected(&self, namespace: &str)->std::io::Result<bool>{self.inner.retention_protected(namespace)}
    fn latch_protection(&self, namespace: &str)->std::io::Result<()>{self.inner.latch_protection(namespace)}
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8;32])])->std::io::Result<()>{self.inner.commit_recovery(name,bytes,dependencies)}
    fn commit_recovery_listed(&self,n:&str,b:&[u8],l:&commonty_storage::recovery_list::ListRef)->std::io::Result<()>{self.inner.commit_recovery_listed(n,b,l)}

    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        let mut left = self.left.lock().unwrap();
        if *left == 0 { return Err(std::io::Error::other("the box went away")); }
        *left -= 1;
        drop(left);
        self.inner.put(name, bytes)
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.inner.get(name) }
    fn get_range(&self, name: &str, at: u64, len: u64) -> std::io::Result<Vec<u8>> { self.inner.get_range(name, at, len) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.inner.exists(name) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.inner.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.inner.list(prefix).map(|names|names.into_iter().filter(|name|self.hidden.as_ref()!=Some(name)).collect()) }
    fn free(&self) -> std::io::Result<u64> { self.inner.free() }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
}

// A rewrite after a member leaves is resumable: one cut short leaves the old
// head whole, and the next attempt finishes, even with a disk down.
#[test]
fn an_interrupted_reseal_keeps_the_old_head_and_waits_for_restored_home() {
    use commonty_accounts_keys::content::{BoxStore, Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::MemStore;
    let w = world();
    let way = key(2);
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do":"add", "key":hex::encode(ravi), "role":"member"}));
    let mut owner = w.honest("owner", w.david, key(2));
    settle(&mut [&mut owner], &w.record);
    let disks: Vec<_> = (0..3).map(|_| retaining_store(&w,32 << 20)).collect();
    let healthy: Vec<_> = disks.iter().enumerate().map(|(i, d)| BoxStore { home:Some(i as u64+1),region:Some(1),disk: [i as u8 + 1; 32], store: d.clone() as Arc<dyn commonty_storage::boxes::PieceStore> }).collect();
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([6;32]) };
    let big = vec![9u8; 3 * 1024 * 1024 + 7];
    let first = {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, namespace.clone(), &healthy).unwrap();
        c.put("album/big.raw", &big, 1).unwrap();
        c.commit().unwrap()
    };
    w.change(json!({"do":"remove", "key":hex::encode(ravi)}));
    settle(&mut [&mut owner], &w.record);
    // two boxes go away partway through the rewrite
    let flaky: Vec<_> = disks.iter().enumerate().map(|(i, d)| BoxStore { home:Some(i as u64+1),region:Some(1),disk: [i as u8 + 1; 32],
        store: Arc::new(Flaky { inner: d.clone(), hidden:None,left: std::sync::Mutex::new(if i == 0 { usize::MAX } else { 2 }) }) as Arc<dyn commonty_storage::boxes::PieceStore> }).collect();
    // the optional re-encryption, cut short: the old head stays, readable
    {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, namespace.clone(), &flaky).unwrap();
        assert!(c.needs_reseal());
        assert!(c.reencrypt().is_err());
    }
    {
        let c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, namespace.clone(), &healthy).unwrap();
        assert!(c.needs_reseal(), "the cut-short rewrite moved nothing");
        assert_eq!(c.get("album/big.raw").unwrap(), big);
    }
    let down = vec![healthy[0].clone(), healthy[1].clone(), BoxStore { home:None,region:None,disk: [3; 32], store: Arc::new(MemStore::new(0)) }];
    {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, namespace.clone(), &down).unwrap();
        if commonty_storage::protection::ON {
            assert!(c.reencrypt().is_err(), "protected replacement waits for an independent home");
        }
        assert_eq!(c.get("album/big.raw").unwrap(), big);
    }
    let next = {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, namespace.clone(), &healthy).unwrap();
        c.reencrypt().unwrap()
    };
    assert_eq!(first.request.version.logical, next.request.version.logical);
    assert_ne!(first.request.version.epoch, next.request.version.epoch);
    let c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, namespace, &down).unwrap();
    assert!(!c.needs_reseal());
    assert_eq!(c.get("album/big.raw").unwrap(), big);
}

// A rung lowered without losing Read keeps the keys, but a write ticket from
// before stops at once: tickets are good only while the namespace's writers
// are those they were made for.
#[test]
fn a_ticket_stops_when_its_writer_loses_write() {
    use commonty_accounts_keys::content::Content;
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::PieceStore;
    let w = world();
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do":"add", "key":hex::encode(ravi), "role":"member"}));
    let mut owner = w.honest("owner", w.david, key(2));
    let mut member = w.honest("member", ravi, key(12));
    settle(&mut [&mut owner, &mut member], &w.record);
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([4;32]) };
    let b = Boxes::new(&w);
    let p = Content::prepare(&member.users, member.t.as_ref(), ravi, &key(12), &mut member.ring, namespace.clone()).unwrap();
    let stores = b.stores(&w, p.reader(), ravi, key(12), &namespace);
    let blob = |x: &[u8]| format!("s/{}/files/{}/pieces/{}", namespace.record, namespace.thing, blake3::hash(x));
    stores[0].store.put(&blob(b"one"), b"one").unwrap();
    let at = commonty_accounts_core::access::keyset_of(&w.u.access_read(&w.record, &w.david, &w.david_dev).unwrap().access, Service::Files, &[4;32]).at;
    let epoch = w.epoch(&at);
    w.change(json!({"do":"setRole", "key":hex::encode(ravi), "role":"guest"}));
    assert_eq!(w.epoch(&at), epoch, "a guest still reads: no new keys");
    assert!(stores[0].store.put(&blob(b"two"), b"two").is_err());
    assert!(b.disks[0].get(&blob(b"two")).is_err());
}

// Tickets and reader namings are bounded per account an hour at the Worker.
#[test]
fn tickets_are_rationed_per_account() {
    use commonty_accounts_worker::content::{Namespace, ASKS_AN_HOUR};
    let w = world();
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([3;32]) };
    for _ in 0..ASKS_AN_HOUR { w.u.content_ticket(&namespace, &w.david, &w.david_dev, false, &[7; 32], &[1; 32]).unwrap(); }
    assert!(w.u.content_ticket(&namespace, &w.david, &w.david_dev, false, &[7; 32], &[1; 32]).is_err());
}

// A Worker's ticket is taken only if it is for what was asked: each field
// changed, and signed again with the Worker's key, is refused.
#[test]
fn a_ticket_for_something_else_than_was_asked_is_refused() {
    use commonty_accounts_worker::content::Namespace;
    let w = world();
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([3; 32]) };
    for field in ["thing", "nonce", "delete", "key", "box"] {
        let t = Retickets { real: w.local.clone(), owner: w.fleet, field };
        let users = Users::new(Box::new(t), w.fleet, w.admins.clone());
        users.set_names_key(Some(Speaker::public(&key(77))));
        let err = users.content_ticket(&namespace, &w.david, &w.david_dev, false, &[7; 32], &[1; 32]).unwrap_err();
        assert!(err.contains("changed the ticket"), "{field}: {err}");
    }
}

struct Retickets {
    real: Local,
    owner: Key,
    field: &'static str,
}

impl Transport for Retickets {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        use commonty_accounts_worker::content::Ticket;
        use ed25519_dalek::Signer;
        let mut a = self.real.call(method, path, body)?;
        if path == "/v1/content/ticket" {
            let mut v: Value = serde_json::from_slice(&a.body).unwrap();
            v[self.field] = if self.field == "delete" { json!(true) } else { json!(hex::encode([0xee; 32])) };
            let ticket: Ticket = serde_json::from_value(v.clone()).unwrap();
            v["signature"] = json!(hex::encode(Signer::sign(&key(77), &ticket.bytes(&self.owner)).to_bytes()));
            a.body = v.to_string().into_bytes();
        }
        Ok(a)
    }
}

#[test]
fn recovered_key_archive_restarts_mls_after_all_old_devices_are_removed() {
    use commonty_accounts_keys::content::{BoxStore, Content};
    use commonty_accounts_worker::content::Namespace;
    let w = world();
    let mut old = w.honest("lost device", w.david, key(2));
    let mut other = w.honest("also lost", w.david, key(3));
    settle(&mut [&mut old, &mut other], &w.record);
    let boxes: Vec<_> = (1..=3).map(|i| BoxStore { home:Some(i as u64),region:Some(1),disk: [i;32], store: retaining_store(&w,1 << 20) }).collect();
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([7;32]) };
    let way = key(2);
    let first = {
        let mut c = Content::open(&old.users, old.t.as_ref(), w.david, &way, &mut old.ring, namespace.clone(), &boxes).unwrap();
        c.put("family-photo.txt", b"survives losing every device", 123).unwrap();
        c.commit().unwrap()
    };
    let archive = old.ring.export_keys();
    // Recovery has all personal generation keys and decrypts the extra archive
    // envelope. None of the lost devices' MLS provider/leaf state is restored.
    // Establish a vouched replacement way through the real signed flow. The
    // separate account-recovery tests cover the waiting period for a root-only
    // replacement. This device still receives no old MLS provider state.
    w.u.add_way(&w.david, &key(2), &key(7), DEVICE, None).unwrap();
    for lost in [2, 3] {
        w.u.remove_way(&w.david, &key(7), &Speaker::public(&key(lost))).unwrap();
        w.u.remove_way(&w.david, &key(5), &Speaker::public(&key(lost))).unwrap();
    }
    let mut recovered = w.honest("recovered", w.david, key(7));
    recovered.ring.import_keys(&archive).unwrap();
    settle(&mut [&mut recovered], &w.record);
    let new_way = key(7);
    let next = {
        let mut c = Content::open(&recovered.users, recovered.t.as_ref(), w.david, &new_way, &mut recovered.ring, namespace.clone(), &boxes).unwrap();
        assert_eq!(c.get("family-photo.txt").unwrap(), b"survives losing every device");
        c.reseal().unwrap()
    };
    assert_eq!(first.request.version.logical, next.request.version.logical);
    assert!(next.request.version.generation > first.request.version.generation);
    assert_ne!(first.request.version.ciphertext, next.request.version.ciphertext);
    let c = Content::open(&recovered.users, recovered.t.as_ref(), w.david, &new_way, &mut recovered.ring, namespace, &boxes).unwrap();
    assert_eq!(c.get("family-photo.txt").unwrap(), b"survives losing every device");
}

#[test]
fn worker_attestation_cannot_authorize_an_unsigned_acl_privilege() {
    use commonty_accounts_core::content::Head;
    use commonty_accounts_worker::content::{Namespace, Receipt, Request, Version};
    use ed25519_dalek::Signer;
    let w = world();
    let outsider = w.person(10, "outsider", 11, 12);
    let chain = w.u.access_read(&w.record, &w.david, &w.david_dev).unwrap();
    let set = commonty_accounts_core::access::keyset_of(&chain.access, Service::Files, &[8;32]);
    let h = Head { sequence: 0, ciphertext: [1;32], blob_root: [4;32], blob_bytes: 1, blob_count: 1, logical: [2;32], protected: [0;32], keyset: set.at,
        epoch: set.epoch, generation: 0, names: w.u.records().len() as u64, access: chain.changes.len() as u64, deleted: false };
    let mut request = Request { namespace: Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([8;32]) },
        account: hex::encode(outsider), by: hex::encode(Speaker::public(&key(12))), at: *w.local.now.lock().unwrap(),
        previous: hex::encode([0;32]), operation: "edit".into(), version: Version::from_head(&h), signature: String::new() };
    request.signature = hex::encode(Speaker::sign(&key(12), &request.bytes(&w.fleet)));
    let mut receipt = Receipt { request, settings: None, signature: String::new() };
    receipt.signature = hex::encode(Signer::sign(&key(77), &receipt.bytes(&w.fleet)).to_bytes());
    receipt.verify(&w.fleet, &Speaker::public(&key(77))).unwrap(); // cryptographic signatures are genuine
    assert!(receipt.verify_policy(&w.fleet, &Speaker::public(&key(77)), &w.admins, &w.u.records(), &chain.changes).is_err());

    // nor does a device take that head from a Worker that answers a read with it
    let t = Attests { real: w.local.clone(), owner: w.fleet, receipt };
    let users = Users::new(Box::new(t), w.fleet, w.admins.clone());
    users.set_names_key(Some(Speaker::public(&key(77))));
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([8;32]) };
    let err = users.content_read(&namespace, &w.david, &w.david_dev).unwrap_err();
    assert!(err.contains("Permission") || err.contains("permission"), "{err}");
    assert!(users.content_seen().is_empty());
}

// A Worker that answers every content read with its own signature on
// `receipt`, whatever it holds.
struct Attests {
    real: Local,
    owner: Key,
    receipt: commonty_accounts_worker::content::Receipt,
}

impl Transport for Attests {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        use commonty_accounts_worker::content::{Read, View};
        use ed25519_dalek::Signer;
        if path != "/v1/content/read" {
            return self.real.call(method, path, body);
        }
        let read: Read = serde_json::from_slice(body).unwrap();
        let mut view = View { names: 0, access: 0, receipt: Some(self.receipt.clone()), at: read.at, nonce: read.nonce.clone(), signature: String::new() };
        view.signature = hex::encode(Signer::sign(&key(77), &view.bytes(&self.owner, &read)).to_bytes());
        Ok(Answer { status: 200, body: serde_json::to_vec(&view).unwrap() })
    }
}

#[test]
fn narrow_file_grants_reseal_only_the_selected_namespace_and_never_give_readers_write_access() {
    use commonty_accounts_keys::content::{BoxStore, Content};
    use commonty_accounts_worker::content::Namespace;
    let w = world();
    let contractor = w.person(20, "contractor", 21, 22);
    let owner_way = key(2);
    let guest_way = key(22);
    let mut owner = w.honest("owner", w.david, key(2));
    let mut guest = w.honest("contractor", contractor, key(22));
    settle(&mut [&mut owner], &w.record);
    let boxes: Vec<_> = (0..3).map(|i| BoxStore { home:Some(i as u64+1),region:Some(1),disk: [i + 1; 32], store: retaining_store(&w,32 << 20) }).collect();
    let shared = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([41;32]) };
    let private = Namespace { thing: hex::encode([42;32]), ..shared.clone() };
    for (ns, data) in [(shared.clone(), b"shared design".as_slice()), (private.clone(), b"private finances".as_slice())] {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &owner_way, &mut owner.ring, ns, &boxes).unwrap();
        c.put("folder/file.txt", data, 1).unwrap();
        c.commit().unwrap();
    }
    let scope = json!({"thing":["files", shared.thing]});
    w.change(json!({"do":"grant","who":{"person":hex::encode(contractor)},"rung":"read","at":scope}));
    settle(&mut [&mut owner, &mut guest], &w.record);
    // The contractor was never given the broader Files service key. An
    // existing authorized writer must rewrite under the new narrow keyset.
    assert!(Content::open(&guest.users, guest.t.as_ref(), contractor, &guest_way, &mut guest.ring, shared.clone(), &boxes).is_err());
    {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &owner_way, &mut owner.ring, shared.clone(), &boxes).unwrap();
        assert!(c.needs_reseal());
        c.reseal().unwrap();
    }
    w.change(json!({"do":"grant","who":{"person":hex::encode(contractor)},"rung":"read","at":{"thing":["photos", hex::encode([44;32])]}}));
    settle(&mut [&mut owner, &mut guest], &w.record);
    let visible = guest.users.content_namespaces(&w.record, Service::Files, &contractor, &guest_way).unwrap();
    assert_eq!(visible, vec![shared.clone()]);
    let mut all = owner.users.content_namespaces(&w.record, Service::Files, &w.david, &owner_way).unwrap();
    all.sort_by(|a, b| a.thing.cmp(&b.thing));
    assert_eq!(all, vec![shared.clone(), private.clone()]);
    assert!(Content::open(&guest.users, guest.t.as_ref(), contractor, &guest_way, &mut guest.ring, private, &boxes).is_err());
    {
        let mut c = Content::open(&guest.users, guest.t.as_ref(), contractor, &guest_way, &mut guest.ring, shared.clone(), &boxes).unwrap();
        assert_eq!(c.get("folder/file.txt").unwrap(), b"shared design");
        assert!(c.put("folder/file.txt", b"changed", 2).is_err());
        assert!(c.reseal().is_err());
    }
    w.change(json!({"do":"ungrant","who":{"person":hex::encode(contractor)},"at":scope}));
    settle(&mut [&mut owner], &w.record);
    {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &owner_way, &mut owner.ring, shared.clone(), &boxes).unwrap();
        c.reseal().unwrap();
        assert_eq!(c.get("folder/file.txt").unwrap(), b"shared design");
    }
    assert!(Content::open(&guest.users, guest.t.as_ref(), contractor, &guest_way, &mut guest.ring, shared, &boxes).is_err());
}

#[test]
fn durable_shared_file_intents_preserve_concurrent_versions_and_retry_idempotently() {
    use commonty_accounts_keys::content::{BoxStore, Content};
    use commonty_accounts_worker::content::Namespace;
    let w = world();
    let way = key(2);
    let mut owner = w.honest("owner", w.david, key(2));
    settle(&mut [&mut owner], &w.record);
    let boxes: Vec<_> = (0..3).map(|i| BoxStore { home:Some(i as u64+1),region:Some(1),disk: [i + 1;32], store: retaining_store(&w,32 << 20) }).collect();
    let ns = Namespace { record:hex::encode(w.record), service:"files".into(), thing:hex::encode([43;32]) };
    let edit = {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, ns.clone(), &boxes).unwrap();
        c.put("notes.txt", b"base", 1).unwrap(); c.commit().unwrap();
        let pending = c.file_edit("notes.txt", b"offline edit", 2).unwrap();
        c.put("notes.txt", b"concurrent remote edit", 3).unwrap(); c.commit().unwrap();
        serde_json::to_vec(&pending).unwrap()
    };
    // The app stores this serialization device-sealed. Deserialize after a
    // simulated restart; keys and permissions come from the fresh open only.
    let edit = serde_json::from_slice(&edit).unwrap();
    let conflict = {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, ns.clone(), &boxes).unwrap();
        let name = c.apply_file_edit(&edit).unwrap();
        assert!(name.starts_with("notes.txt.conflict-"));
        c.commit().unwrap(); name
    };
    {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, ns.clone(), &boxes).unwrap();
        assert_eq!(c.apply_file_edit(&edit).unwrap(), conflict);
        assert_eq!(c.entries().len(), 2, "a lost acknowledgement does not duplicate the edit");
        assert_eq!(c.get("notes.txt").unwrap(), b"concurrent remote edit");
        assert_eq!(c.get(&conflict).unwrap(), b"offline edit");
        let mut wrong = serde_json::from_slice::<commonty_accounts_keys::content::FileEdit>(&serde_json::to_vec(&edit).unwrap()).unwrap();
        wrong.namespace.thing = hex::encode([44;32]);
        assert!(c.apply_file_edit(&wrong).is_err());
    }
}

// The live change feed on a shared space (docs/design/feed.md, Following):
// the box's feed takes the users Worker's word as reads do, so a member
// taken out of an album hears nothing more of it once the key moves on (at
// most GATE_FOR later), cannot follow it again with its old reader key, and
// a reader still in follows with the new one.
struct FeedGate {
    gate: Arc<commonty_storage_net::shared::SharedGate>,
    // seconds added to the clock: GATE_FOR passing without the wait
    later: std::sync::atomic::AtomicU64,
}
impl FeedGate {
    fn now(&self) -> u64 {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        t + self.later.load(Ordering::SeqCst)
    }
}
// what the box's BoxGate does for a shared space (storage net feed.rs)
impl commonty_feed::Gate for FeedGate {
    fn may_read(&self, _: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        reader.is_some_and(|r| self.gate.feed_reads(prefix, r, self.now(), false))
    }
    fn may_follow(&self, _: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        reader.is_some_and(|r| self.gate.feed_reads(prefix, r, self.now(), true))
    }
    fn may_keep(&self, _: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        reader.is_some_and(|r| self.gate.feed_keeps(prefix, r))
    }
    fn serves(&self, prefix: &str) -> bool { prefix.starts_with("s/") }
}

#[test]
fn a_removed_member_follows_an_album_no_more_and_a_reader_still_in_does() {
    use commonty_accounts_keys::content::{reader_public, Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_feed::{follow::Space, Event, Follower, FollowerConfig, Hub};
    use commonty_storage::keys::{FileDeviceKey, KeySigner};
    use commonty_transport::{mem::Hub as Switch, Kind, NodeAddr, NodeKey, Peer, Roster};
    use std::sync::mpsc;
    use std::time::Duration;
    let w = world();
    let (dw, gw) = (key(2), key(22));
    let ravi = w.person(10, "ravi", 11, 12);
    let gita = w.person(20, "gita", 21, 22);
    w.change(json!({"do":"add", "key":hex::encode(ravi), "role":"member"}));
    w.change(json!({"do":"add", "key":hex::encode(gita), "role":"guest"}));
    let mut owner = w.honest("owner", w.david, key(2));
    let mut member = w.honest("member", ravi, key(12));
    let mut guest = w.honest("guest", gita, key(22));
    settle(&mut [&mut owner, &mut member, &mut guest], &w.record);
    let namespace = Namespace { record: hex::encode(w.record), service: "photos".into(), thing: hex::encode([9;32]) };
    let album = format!("s/{}/photos/{}/", namespace.record, namespace.thing);
    let b = Boxes::new(&w);
    let p = Content::prepare(&owner.users, owner.t.as_ref(), w.david, &key(2), &mut owner.ring, namespace.clone()).unwrap();
    let stores = b.stores(&w, p.reader(), w.david, key(2), &namespace);
    {
        let mut c = Content::open_prepared(&owner.users, w.david, &dw, &mut owner.ring, p, &stores).unwrap();
        c.put("2026/beach.jpg", b"photo", 1).unwrap();
        c.commit().unwrap();
    }
    let member_seed = **Content::prepare(&member.users, member.t.as_ref(), ravi, &key(12), &mut member.ring, namespace.clone()).unwrap().reader();

    // one box's feed over the box's shared gate, the Worker asked every time
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _in = rt.enter();
    let gate = Arc::new(FeedGate { gate: b.gates[0].clone(), later: Default::default() });
    let (switch, roster) = (Switch::new(), Roster::new());
    let nk = |k: &SigningKey| NodeKey(k.verifying_key().to_bytes());
    let bk = key(90);
    roster.set(nk(&bk), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    let bt: Arc<dyn commonty_transport::Transport> = switch.node(nk(&bk), roster.clone(), vec![commonty_feed::ALPN.to_vec()]);
    let hub = Hub::new(nk(&bk), gate.clone(), None, None);
    {
        let (h, t) = (hub.clone(), bt.clone());
        rt.spawn(async move { while let Some(c) = t.accept().await { tokio::spawn(h.clone().handle(c)); } });
    }
    let follow = |device: &SigningKey, seed: Key| {
        roster.set(nk(device), Peer { kind: Kind::Device, name: "phone".into(), owner: String::new() });
        let t: Arc<dyn commonty_transport::Transport> = switch.node(nk(device), roster.clone(), vec![]);
        let (tx, rx) = mpsc::channel();
        let dk = device.clone();
        let reader = FileDeviceKey::from_secret(seed);
        let cfg = FollowerConfig {
            me: device.verifying_key().to_bytes(), seal: [0; 32], push: vec![],
            sign: Arc::new(move |m| ed25519_dalek::Signer::sign(&dk, m).to_bytes()),
            readers: Arc::new(move |_, m| Some(reader.sign(m))),
        };
        let spaces = vec![Space { prefix: album.clone(), reader: Some(reader_public(&seed)) }];
        let f = Follower::start(rt.handle(), t, vec![NodeAddr::new(nk(&bk))], spaces.clone(), cfg,
            Arc::new(move |e| { let _ = tx.send(e); }));
        (f, rx, spaces)
    };
    // What a follower is told next, past its connections coming and going.
    // Everything asked for here does come, so the bound only ends a hung test:
    // nothing passes by hearing nothing in time. A refused follower's box
    // closes its link and it dials again, to be told `Refused` each time, so
    // silence is never what a removed member gets.
    let next = |rx: &mpsc::Receiver<Event>| loop {
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(Event::Connected(_)) | Ok(Event::Lost) | Ok(Event::Records(_)) => continue,
            Ok(e) => break e,
            Err(e) => panic!("told nothing: {e}"),
        }
    };
    // the box's yes has come: the follow is in place, and what is stored from
    // here on is signalled to it
    let followed = |f: &Follower| {
        for _ in 0..6000 {
            if f.cursor(&album).is_some() { return; }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never followed");
    };
    let (mf, mrx, mspaces) = follow(&key(12), member_seed);
    followed(&mf);
    hub.stored(&format!("{album}head"), b"h1");
    assert!(matches!(next(&mrx), Event::Changed { .. }), "a member hears of a change");

    // taken out: the key set's epoch moves, the Worker names no reader yet
    w.change(json!({"do":"remove", "key":hex::encode(ravi)}));
    gate.later.fetch_add(commonty_storage_net::shared::GATE_FOR, Ordering::SeqCst);
    hub.stored(&format!("{album}head"), b"h2");
    assert!(matches!(next(&mrx), Event::Refused { .. }), "a removed member is told no, and not of the change");
    // nor following again with the old reader key
    mf.follow_again(mspaces.clone());
    assert!(matches!(next(&mrx), Event::Refused { .. }));

    // the owner takes the new key and names the new reader; the guest, still
    // in, follows with it and hears of the next change; the member does not
    settle(&mut [&mut owner, &mut guest], &w.record);
    let p = Content::prepare(&owner.users, owner.t.as_ref(), w.david, &key(2), &mut owner.ring, namespace.clone()).unwrap();
    let stores = b.stores(&w, p.reader(), w.david, key(2), &namespace);
    Content::open_prepared(&owner.users, w.david, &dw, &mut owner.ring, p, &stores).unwrap().reseal().unwrap();
    let guest_seed = **Content::prepare(&guest.users, guest.t.as_ref(), gita, &key(22), &mut guest.ring, namespace.clone()).unwrap().reader();
    assert_ne!(guest_seed, member_seed);
    gate.later.fetch_add(commonty_storage_net::shared::GATE_FOR, Ordering::SeqCst);
    let (gf, grx, _) = follow(&gw, guest_seed);
    followed(&gf);
    hub.stored(&format!("{album}head"), b"h3");
    assert!(matches!(next(&grx), Event::Changed { .. }), "a reader still in hears");
    mf.follow_again(mspaces);
    assert!(matches!(next(&mrx), Event::Refused { .. }));
    // the box holds the guest alone: there is nobody else to signal
    assert_eq!(hub.followers(), 1);
    hub.stored(&format!("{album}head"), b"h4");
    assert!(matches!(next(&grx), Event::Changed { .. }));
    assert!(mrx.try_iter().all(|e| !matches!(e, Event::Changed { .. } | Event::Gap { .. })));
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn shared_recovery_survives_home_loss_and_restores_deleted_plaintext_without_services() {
    use commonty_accounts_keys::content::{BoxStore,Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::{boxes::{MemStore,PieceStore},Client};
    let w=world();let way=key(2);let mut device=w.honest("recovery owner",w.david,key(2));
    settle(&mut [&mut device],&w.record);
    let stores:Vec<_>=(0..3).map(|_|{let store=Arc::new(MemStore::retaining(64<<20));store.trust_shared(w.fleet,Speaker::public(&key(77))).unwrap();store}).collect();
    let boxes:Vec<_>=stores.iter().enumerate().map(|(i,s)|BoxStore{disk:[i as u8+1;32],home:Some(i as u64+1),region:Some(1),store:s.clone()}).collect();
    let namespace=Namespace{record:hex::encode(w.record),service:"files".into(),thing:hex::encode([91;32])};
    let prefix=format!("s/{}/{}/{}/",namespace.record,namespace.service,namespace.thing);
    let roots;
    {
        let mut content=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,namespace.clone(),&boxes).unwrap();
        content.put("folder/secret",b"retained shared plaintext",100).unwrap();content.commit().unwrap();
        for store in &stores{assert!(store.retention_protected(&prefix).unwrap());}
        content.remove("folder/secret").unwrap();content.commit().unwrap();
        assert!(content.verify_recovery_sample(0).unwrap().is_some(),"deleted real plaintext remains verifiable");
        content.verify_synthetic_recovery().unwrap();
        roots=content.export_recovery_roots().unwrap();
    }
    // Back up only the recoverable exporter keys inside the personal immutable
    // envelope, matching the app's account-bound encrypted auxiliary archive.
    // As in the app, the shared way and the personal storage device are one key.
    let state=tempfile::tempdir().unwrap();
    let (mut personal,recovery)=Client::init_with(state.path(),"owner",Arc::new(WayDevice(key(2),commonty_storage::keys::FileDeviceKey::from_secret([2;32])))).unwrap();
    for (i,store) in stores.iter().enumerate(){personal.attach(100+i as u64,"region",&format!("home{i}"),&format!("box{i}"),store.clone());}
    let path="shared-keys/test.sealed";let generation=personal.account().gen();
    let key=blake3::derive_key("commonty shared recovery archive v1",&personal.ring().gen(generation).unwrap().data);
    let mut aad=b"commonty shared recovery archive v1\0".to_vec();aad.extend(w.david);aad.extend(path.as_bytes());
    let mut archive=b"CTYKEYS1".to_vec();archive.extend(generation.to_be_bytes());archive.extend(commonty_storage::crypto::seal(&key,&aad,&device.ring.export_keys()).unwrap());
    personal.retain_recovery_auxiliary(path,&archive).unwrap();personal.retain_recovery_auxiliary(&format!("{path}.account"),&w.david).unwrap();
    personal.retain_recovery_auxiliary("shared-keys/test.roots",&roots).unwrap();
    // A well-signed checkpoint from a key outside the account names a root that
    // does not exist; trusting it would make export fail on "missing" history.
    let original:serde_json::Value=serde_json::from_slice(&roots).unwrap();
    let checkpoint=|signature:&[u8]|format!(r#"{{"namespace":{},"signer":{},"roots":{},"signature":{}}}"#,original["namespace"],
        serde_json::to_string(&Speaker::public(&SigningKey::from_bytes(&[9;32]))).unwrap(),serde_json::to_string(&[format!("{prefix}recovery/commits/{}","ff".repeat(32))]).unwrap(),
        serde_json::to_string(signature).unwrap());
    let mut message=b"commonty shared remembered roots v1\0".to_vec();message.extend(checkpoint(&[]).into_bytes());
    personal.retain_recovery_auxiliary("shared-keys/foreign.roots",checkpoint(&Speaker::sign(&SigningKey::from_bytes(&[9;32]),&message)).as_bytes()).unwrap();
    assert!(personal.commit_recovery().unwrap().current_protected);
    let copies=tempfile::tempdir().unwrap();let mut paths=Vec::new();
    for (i,store) in stores.iter().enumerate().skip(1){
        let root=copies.path().join(format!("disk{i}"));commonty_storage::boxes::DirStore::create(&root).unwrap();
        for name in store.list("").unwrap(){let target=root.join(&name);std::fs::create_dir_all(target.parent().unwrap()).unwrap();std::fs::write(target,store.get(&name).unwrap()).unwrap();}
        paths.push(root);
    }
    // Retained originals can exist only inside a newer immutable envelope.
    // Recovery must traverse them even when the enclosing payload is unusable.
    let retained:Vec<_>=stores[1].list(&format!("{prefix}recovery/commits/")).unwrap().iter().map(|name|stores[1].get(name).unwrap()).collect();
    let mut wrapper=commonty_storage::shared_recovery::Envelope::parse(&retained[0]).unwrap();
    wrapper.sequence+=100;wrapper.payload=vec![0];wrapper.retained_envelopes=retained;
    let wrapped=wrapper.sign(&commonty_storage::keys::FileDeviceKey::from_secret([79;32])).unwrap();
    let wrapped_name=commonty_storage::shared_recovery::name(&wrapped).unwrap();
    for root in &paths {
        for entry in std::fs::read_dir(root.join(format!("{prefix}recovery/commits"))).unwrap(){std::fs::remove_file(entry.unwrap().path()).unwrap();}
        std::fs::write(root.join(&wrapped_name),&wrapped).unwrap();
    }
    drop(device);drop(w);drop(personal);std::fs::remove_dir_all(state.path()).unwrap();
    let sources=commonty_storage::recovery::Disks::open(&paths).unwrap();
    let snapshots=sources.snapshots(&commonty_storage::keys::Keys::from_recovery(&recovery).unwrap()).unwrap();
    let output=tempfile::tempdir().unwrap();let destination=output.path().join("shared");
    assert_eq!(commonty_accounts_keys::content::export_recovery(&sources,&snapshots,&destination).unwrap(),1);
    let versions=destination.join(&namespace.record).join("files").join(&namespace.thing);
    let version=std::fs::read_dir(versions).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read(version.join("folder/secret")).unwrap(),b"retained shared plaintext");
    for root in &paths{std::fs::remove_file(root.join(&wrapped_name)).unwrap();}
    assert!(commonty_accounts_keys::content::export_recovery(&sources,&snapshots,&output.path().join("missing-known-root")).is_err(),"offline export must not silently omit checkpointed shared history");
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn shared_bootstrap_anchor_prevents_stale_creator_partition_downgrade() {
    use commonty_accounts_keys::content::{BoxStore,Content,Creation};
    use commonty_storage::boxes::PieceStore;
    let w=world();let way=key(2);let mut device=w.honest("owner",w.david,key(2));
    settle(&mut [&mut device],&w.record);
    let first=retaining_store(&w,64<<20);
    let mut boxes=vec![BoxStore{disk:[1;32],home:Some(1),region:Some(1),store:first.clone()}];
    let mut creation=Creation::new(&hex::encode(w.record),"files").unwrap();
    creation.bind_anchors(&boxes).unwrap();
    let namespace=creation.namespace().clone();
    let prefix=format!("s/{}/{}/{}/",namespace.record,namespace.service,namespace.thing);
    {
        let mut content=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,namespace.clone(),&boxes).unwrap();
        content.authorize_creation(&creation).unwrap();content.put("first",b"one home",1).unwrap();content.commit().unwrap();
        assert!(!first.retention_protected(&prefix).unwrap());
    }
    for i in 2..=3{boxes.push(BoxStore{disk:[i as u8;32],home:Some(i),region:Some(1),store:retaining_store(&w,64<<20)});}
    {
        let mut content=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,namespace.clone(),&boxes).unwrap();
        content.authorize_creation(&creation).unwrap();assert!(content.maintain_recovery().unwrap(),"topology upgrade needs no new user write");
        assert!(first.retention_protected(&prefix).unwrap());
    }
    // A malicious router sends the original creator to a fresh authority,
    // copying readable data but hiding every durable policy latch.
    let fresh=retaining_store(&w,64<<20);
    for name in first.list(&prefix).unwrap().into_iter().filter(|name|!name.contains("/recovery/")){fresh.put(&name,&first.get(&name).unwrap()).unwrap();}
    let partition=vec![BoxStore{disk:[9;32],home:Some(9),region:Some(2),store:fresh}];
    let mut stale=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,namespace,&partition).unwrap();
    stale.authorize_creation(&creation).unwrap();
    assert!(stale.put("unsafe",b"must stay pending",3).and_then(|_|stale.commit().map(|_|())).is_err());
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn shared_upgrade_refuses_history_omitted_by_a_holder_list() {
    use commonty_accounts_keys::content::{BoxStore,Content,Creation};
    use commonty_storage::boxes::PieceStore;
    let w=world();let way=key(2);let mut device=w.honest("owner",w.david,key(2));settle(&mut [&mut device],&w.record);
    let first=retaining_store(&w,64<<20);
    let original=BoxStore{disk:[1;32],home:Some(1),region:Some(1),store:first.clone()};
    let mut creation=Creation::new(&hex::encode(w.record),"files").unwrap();creation.bind_anchors(std::slice::from_ref(&original)).unwrap();
    let namespace=creation.namespace();let prefix=format!("s/{}/{}/{}/",namespace.record,namespace.service,namespace.thing);
    {
        let boxes=vec![original.clone()];let mut content=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,namespace.clone(),&boxes).unwrap();
        content.authorize_creation(&creation).unwrap();content.put("old",b"retained original",1).unwrap();content.commit().unwrap();
        content.remove("old").unwrap();content.commit().unwrap();
    }
    let hidden=first.list(&format!("{prefix}recovery/commits/")).unwrap().into_iter().find(|name|
        commonty_storage::shared_recovery::Envelope::parse(&first.get(name).unwrap()).unwrap().sequence==1).unwrap();
    let mut boxes=vec![BoxStore{store:Arc::new(Flaky{inner:first.clone(),left:std::sync::Mutex::new(usize::MAX),hidden:Some(hidden)}),..original.clone()}];
    for i in 2..=3{boxes.push(BoxStore{disk:[i as u8;32],home:Some(i),region:Some(1),store:retaining_store(&w,64<<20)});}
    {
        let mut content=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,namespace.clone(),&boxes).unwrap();content.authorize_creation(&creation).unwrap();
        assert!(content.maintain_recovery().unwrap(),"signed predecessor traversal recovers omitted history before authority inventory admits the upgrade");
        assert!(first.retention_protected(&prefix).unwrap());
        let sample=content.verify_recovery_sample_page(0,None,32<<20).unwrap();
        assert!(sample.complete && sample.next_cursor.is_some(),"the omitted deleted file remains recoverable");
    }
    boxes[0]=original;
    let mut content=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,namespace,&boxes).unwrap();content.authorize_creation(&creation).unwrap();
    assert!(content.maintain_recovery().unwrap(),"a staged upgrade resumes after the complete history is visible");
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn shared_maintenance_and_range_reads_have_bounded_io() {
 use commonty_accounts_keys::content::{BoxStore,Content};
 use commonty_accounts_worker::content::Namespace;
 use commonty_storage::boxes::MemStore;
 let w=world();let way=key(2);let mut device=w.honest("owner",w.david,key(2));
 settle(&mut [&mut device],&w.record);
 let stores:Vec<_>=(0..3).map(|_|{let s=Arc::new(MemStore::retaining(64<<20));s.trust_shared(w.fleet,Speaker::public(&key(77))).unwrap();s}).collect();
 let boxes:Vec<_>=stores.iter().enumerate().map(|(i,s)|BoxStore{disk:[i as u8+1;32],home:Some(i as u64+1),region:Some(1),store:s.clone()}).collect();
 let ns=Namespace{record:hex::encode(w.record),service:"files".into(),thing:hex::encode([91;32])};
 let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns,&boxes).unwrap();
 let mut data=vec![0u8;1<<20]; let mut x=9u64;for b in &mut data {x^=x<<13;x^=x>>7;x^=x<<17;*b=x as u8;}
 c.put("file",&data,100).unwrap();c.commit().unwrap();
 for pass in 0..2 {for s in &stores{s.reads.store(0,Ordering::SeqCst);s.read_bytes.store(0,Ordering::SeqCst);}
 c.maintain_recovery().unwrap();
 let reads:u64=stores.iter().map(|s|s.reads.load(Ordering::SeqCst)).sum();
 let bytes:u64=stores.iter().map(|s|s.read_bytes.load(Ordering::SeqCst)).sum();
 println!("AUDIT unchanged shared pass={pass} input={} reads={reads} read_bytes={bytes}",data.len());
 assert!(bytes<4*data.len() as u64,"unchanged maintenance must not repeatedly read each piece: {bytes}");
 if pass==1{assert_eq!(bytes,0,"prior exact admission must require zero payload reads");}}
 c.scrub_recovery().unwrap();
 assert!(stores.iter().map(|s|s.read_bytes.load(Ordering::SeqCst)).sum::<u64>()>=data.len() as u64,"explicit scrub must bypass admission memo");
 let file=c.range_file("file").unwrap();
 for s in &stores{s.reads.store(0,Ordering::SeqCst);s.read_bytes.store(0,Ordering::SeqCst);}
 assert_eq!(file.read_range(1,32).unwrap(),data[1..33]);
 let first:u64=stores.iter().map(|s|s.read_bytes.load(Ordering::SeqCst)).sum();
 assert!(first<3*data.len() as u64/2,"healthy reads should fetch k pieces, not parity");
 assert_eq!(file.read_range(100,32).unwrap(),data[100..132]);
 assert_eq!(first,stores.iter().map(|s|s.read_bytes.load(Ordering::SeqCst)).sum::<u64>());
 use commonty_storage::boxes::PieceStore;
 let piece=stores[0].list("s/").unwrap().into_iter().find(|name|name.contains("/pieces/")).unwrap();
 assert!(stores[0].tamper(&piece,0));
 c.set_recovery_work_budget(0);
 assert!(c.scrub_recovery().unwrap_err().contains("budget"),"explicit scrub must expose corruption and defer unbudgeted reconstruction");
 c.set_recovery_work_budget(64<<20);
 assert!(c.scrub_recovery().unwrap(),"next pass resumes and repairs the corrupted piece");
 stores[0].wipe();
 assert!(c.maintain_recovery().is_err(),"changed authenticated authority must invalidate admission memo");
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn shared_scrub_and_plaintext_checks_resume_with_signed_bounded_work() {
    use commonty_accounts_keys::content::{BoxStore,Content,PlainProgress,ScrubProgress};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::{MemStore,PieceStore};
    let w=world();let way=key(2);let mut device=w.honest("budget owner",w.david,key(2));
    settle(&mut [&mut device],&w.record);
    let stores:Vec<_>=(0..3).map(|_|{let s=Arc::new(MemStore::retaining(128<<20));s.trust_shared(w.fleet,Speaker::public(&key(77))).unwrap();s}).collect();
    let boxes:Vec<_>=stores.iter().enumerate().map(|(i,s)|BoxStore{disk:[i as u8+1;32],home:Some(i as u64+1),region:Some(1),store:s.clone()}).collect();
    let ns=Namespace{record:hex::encode(w.record),service:"files".into(),thing:hex::encode([92;32])};
    let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns,&boxes).unwrap();
    let mut data=vec![0u8;20<<20];let mut x=17u64;for byte in &mut data{x^=x<<13;x^=x>>7;x^=x<<17;*byte=x as u8;}
    c.put("large-retained-file",&data,100).unwrap();c.commit().unwrap();drop(data);
    const BUDGET:u64=10<<20;
    let mut scrub:Option<ScrubProgress>=None;let mut passes=0;
    loop {
        let step=c.scrub_recovery_page(scrub.as_ref(),BUDGET).unwrap();passes+=1;
        assert!(step.checked_bytes<=BUDGET,"physical checking must reserve bytes before IO");
        if step.complete{break;}
        assert!(passes<32,"bounded scrub must make forward progress");
        // Round-trip exactly as the app persists a continuation across restarts.
        scrub=Some(serde_json::from_slice(&serde_json::to_vec(&step.progress).unwrap()).unwrap());
    }
    assert!(passes>1,"fixture must require a real continuation");
    let mut forged=serde_json::to_value(scrub.as_ref().unwrap()).unwrap();forged["next_name"]=json!(usize::MAX);
    let forged:ScrubProgress=serde_json::from_value(forged).unwrap();
    assert!(!c.scrub_recovery_page(Some(&forged),0).unwrap().complete,"forged progress cannot claim a completed scrub");
    let mut plain:Option<PlainProgress>=None;let mut cursor=0;let mut passes=0;
    loop {
        let step=c.verify_recovery_sample_page(cursor,plain.as_ref(),BUDGET).unwrap();passes+=1;
        assert!(step.checked_bytes<=BUDGET);cursor=step.cursor;
        if step.complete{assert!(step.next_cursor.is_some());break;}
        assert!(step.next_cursor.is_none(),"a partial file must not count as recovered");
        assert!(passes<16,"a large file must eventually finish, not be skipped each round");
        if passes==1 {
            let pieces:Vec<_>=stores.iter().flat_map(|store|store.list("s/").unwrap().into_iter().filter(|name|name.contains("/pieces/")).map(|name|(store.clone(),name))).collect();
            for (store,name) in &pieces {assert!(store.tamper(name,0));}
            assert!(c.verify_recovery_sample_page(cursor,step.progress.as_ref(),BUDGET).is_err(),"corruption after a partial check cannot become a full-file success");
            for (store,name) in &pieces {assert!(store.tamper(name,0));}
        }
        plain=step.progress.map(|p|serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap());
    }
    assert!(passes>1);
    let mut forged=serde_json::to_value(plain.unwrap()).unwrap();forged["chunk"]=json!(usize::MAX);
    let forged:PlainProgress=serde_json::from_value(forged).unwrap();
    assert!(!c.verify_recovery_sample_page(cursor,Some(&forged),0).unwrap().complete);
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn shared_plaintext_sampling_reaches_deleted_versions_embedded_in_a_wrapper() {
    use commonty_accounts_keys::content::{BoxStore,Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::{boxes::{MemStore,PieceStore},shared_recovery::Envelope,keys::FileDeviceKey};
    struct Overlay {inner:Arc<MemStore>,name:String,bytes:Vec<u8>}
    impl PieceStore for Overlay {
        fn put(&self,n:&str,b:&[u8])->std::io::Result<()>{self.inner.put(n,b)}
        fn get(&self,n:&str)->std::io::Result<Vec<u8>>{if n==self.name{Ok(self.bytes.clone())}else{self.inner.get(n)}}
        fn get_range(&self,n:&str,at:u64,len:u64)->std::io::Result<Vec<u8>>{if n==self.name{let at=(at as usize).min(self.bytes.len());Ok(self.bytes[at..at.saturating_add(len as usize).min(self.bytes.len())].to_vec())}else{self.inner.get_range(n,at,len)}}
        fn exists(&self,n:&str)->std::io::Result<bool>{if n==self.name{Ok(true)}else{self.inner.exists(n)}}
        fn delete(&self,n:&str)->std::io::Result<()>{self.inner.delete(n)}
        fn list(&self,p:&str)->std::io::Result<Vec<String>>{let mut names:Vec<_>=self.inner.list(p)?.into_iter().filter(|n|!n.contains("/recovery/commits/")).collect();if self.name.starts_with(p){names.push(self.name.clone());}names.sort();Ok(names)}
        fn free(&self)->std::io::Result<u64>{self.inner.free()}
        fn authority_key(&self)->std::io::Result<[u8;32]>{self.inner.authority_key()}
        fn retention_capability(&self)->std::io::Result<bool>{self.inner.retention_capability()}
        fn retention_protected(&self,n:&str)->std::io::Result<bool>{self.inner.retention_protected(n)}
        fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
            commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
        }
        fn space(&self) -> std::io::Result<(u64, u64)> {
            self.free().map(|f| (f, 0))
        }
        fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
            Ok(vec![])
        }
        fn takes_checkpoints(&self) -> std::io::Result<bool> {
            Ok(true)
        }
        fn commit_recovery(&self, _: &str, _: &[u8], _: &[(String, [u8; 32])]) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn commit_recovery_listed(&self, _: &str, _: &[u8], _: &commonty_storage::recovery_list::ListRef) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn latch_protection(&self, _: &str) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn protection_receipt(&self, _: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn shared_challenge(&self, _: &str) -> std::io::Result<[u8; 32]> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn authorize_shared(&self, _: &str, _: [u8; 32], _: &[u8]) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn retirement_proof(&self, _: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn recovery_receipt(&self, _: &str, _: u64) -> std::io::Result<Vec<u8>> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn admit_recovery_certificate(&self, _: &str, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn reserve_capacity(&self, _: &str, _: u64) -> std::io::Result<u64> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn capacity_grant(&self, _: &str) -> std::io::Result<u64> {
            Ok(0)
        }
        fn charged_usage(&self, _: &str) -> std::io::Result<u64> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }
    let w=world();let way=key(2);let mut device=w.honest("nested owner",w.david,key(2));settle(&mut [&mut device],&w.record);
    let stores:Vec<_>=(0..3).map(|_|{let s=Arc::new(MemStore::retaining(64<<20));s.trust_shared(w.fleet,Speaker::public(&key(77))).unwrap();s}).collect();
    let boxes:Vec<_>=stores.iter().enumerate().map(|(i,s)|BoxStore{disk:[i as u8+1;32],home:Some(i as u64+1),region:Some(1),store:s.clone()}).collect();
    let ns=Namespace{record:hex::encode(w.record),service:"files".into(),thing:hex::encode([93;32])};
    let prefix=format!("s/{}/{}/{}/",ns.record,ns.service,ns.thing);
    {let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns.clone(),&boxes).unwrap();c.put("deleted",b"retained nested plaintext",1).unwrap();c.commit().unwrap();c.remove("deleted").unwrap();c.commit().unwrap();}
    let mut versions:Vec<_>=stores[0].list(&format!("{prefix}recovery/commits/")).unwrap().into_iter().map(|name|{let bytes=stores[0].get(&name).unwrap();let e=Envelope::parse(&bytes).unwrap();(e.sequence,bytes,e)}).collect();versions.sort_by_key(|v|v.0);
    let old=versions.first().unwrap().1.clone();let mut wrapper=versions.last().unwrap().2.clone();wrapper.sequence+=100;wrapper.retained_envelopes=vec![old];
    let bytes=wrapper.sign(&FileDeviceKey::from_secret([94;32])).unwrap();let name=commonty_storage::shared_recovery::name(&bytes).unwrap();
    let overlay:Vec<_>=stores.iter().enumerate().map(|(i,inner)|BoxStore{store:Arc::new(Overlay{inner:inner.clone(),name:name.clone(),bytes:bytes.clone()}),..boxes[i].clone()}).collect();
    let c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns,&overlay).unwrap();
    let step=c.verify_recovery_sample_page(0,None,32<<20).unwrap();
    assert!(step.complete && step.next_cursor.is_some(),"empty wrapper must not hide its retained deleted file from sampling");
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn shared_remembered_roots_survive_omitted_inventory_and_reject_tampering() {
    use commonty_accounts_keys::content::{BoxStore,Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::MemStore;
    let w=world();let way=key(2);let mut device=w.honest("remembered owner",w.david,key(2));settle(&mut [&mut device],&w.record);
    let stores:Vec<_>=(0..3).map(|_|{let s=Arc::new(MemStore::retaining(64<<20));s.trust_shared(w.fleet,Speaker::public(&key(77))).unwrap();s}).collect();
    let boxes:Vec<_>=stores.iter().enumerate().map(|(i,s)|BoxStore{disk:[i as u8+1;32],home:Some(i as u64+1),region:Some(1),store:s.clone()}).collect();
    let ns=Namespace{record:hex::encode(w.record),service:"files".into(),thing:hex::encode([95;32])};
    let checkpoint={let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns.clone(),&boxes).unwrap();c.put("remembered",b"must survive lying List",1).unwrap();c.commit().unwrap();c.export_recovery_roots().unwrap()};
    let value:serde_json::Value=serde_json::from_slice(&checkpoint).unwrap();let hidden=value["roots"][0].as_str().unwrap().to_string();
    let omitted:Vec<_>=stores.iter().enumerate().map(|(i,s)|BoxStore{store:Arc::new(Flaky{inner:s.clone(),left:std::sync::Mutex::new(usize::MAX),hidden:Some(hidden.clone())}),..boxes[i].clone()}).collect();
    let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns,&omitted).unwrap();
    let mut tampered=value.clone();tampered["roots"]=serde_json::json!([]);
    assert!(c.import_recovery_roots(&serde_json::to_vec(&tampered).unwrap()).is_err());
    c.import_recovery_roots(&checkpoint).unwrap();
    let step=c.verify_recovery_sample_page(0,None,32<<20).unwrap();assert!(step.complete && step.next_cursor.is_some());
    for store in &stores{store.wipe();}
    assert!(c.verify_recovery_sample_page(0,None,32<<20).is_err(),"missing acknowledged roots cannot become an empty successful sample");
}

#[test]
fn streaming_shared_edit_resumes_without_exposing_partial_files_and_preserves_conflicts() {
    use commonty_accounts_keys::content::{BoxStore,Content,StreamingEdit};
    use commonty_accounts_worker::content::Namespace;
    let w=world();let way=key(2);let mut device=w.honest("stream owner",w.david,key(2));settle(&mut [&mut device],&w.record);
    let stores:Vec<_>=(0..3).map(|_|retaining_store(&w,64<<20)).collect();
    let boxes:Vec<_>=stores.iter().enumerate().map(|(i,store)|BoxStore{disk:[i as u8+1;32],home:Some(i as u64+1),region:Some(1),store:store.clone()}).collect();
    let ns=Namespace{record:hex::encode(w.record),service:"files".into(),thing:hex::encode([96;32])};
    let mut progress={let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns.clone(),&boxes).unwrap();let edit=c.file_edit("streamed",&[],7).unwrap();c.begin_streaming_edit(edit,5*1024*1024+17).unwrap()};
    for index in 0..6 {
        let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns.clone(),&boxes).unwrap();
        assert!(!c.entries().iter().any(|entry|entry.name=="streamed"));
        let data=vec![index as u8;if index==5{17}else{1024*1024}];c.append_streaming_edit(&mut progress,&data).unwrap();
        if index<5{assert!(c.finish_streaming_edit(&progress).is_err());}
        let encoded=serde_json::to_vec(&progress).unwrap();assert!(encoded.len()<16384,"checkpoint contains metadata, never file plaintext");progress=serde_json::from_slice::<StreamingEdit>(&encoded).unwrap();
    }
    let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns,&boxes).unwrap();
    c.put("streamed",b"concurrent change",9).unwrap();c.commit().unwrap();
    let target=c.finish_streaming_edit(&progress).unwrap();assert!(target.starts_with("streamed.conflict-"));c.commit().unwrap();
    assert_eq!(c.finish_streaming_edit(&progress).unwrap(),target,"lost response retry must be idempotent");
    let file=c.range_file(&target).unwrap();assert_eq!(file.read_range(5*1024*1024,17).unwrap(),vec![5;17]);
    assert_eq!(c.range_file("streamed").unwrap().read_range(0,17).unwrap(),b"concurrent change");
}

// A box as a writer finds it: every call noted, and no two of one box at once.
// `meet` holds each piece until every box has one in hand, `after` until the
// others have stored theirs
#[derive(Default)]
struct Seen { calls: [usize; 3], busy: [usize; 3], most: usize, stored: [usize; 3] }
#[derive(Default)]
struct Boxed { seen: std::sync::Mutex<Seen>, turn: std::sync::Condvar }
struct Side { at: usize, store: Arc<commonty_storage::boxes::MemStore>, all: Arc<Boxed>, meet: bool, after: bool, full: bool }
impl Side {
    fn call<T>(&self, f: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
        {
            let mut s = self.all.seen.lock().unwrap();
            s.calls[self.at] += 1;
            s.busy[self.at] += 1;
            assert_eq!(s.busy[self.at], 1, "two requests to box {} at once", self.at);
        }
        let done = f();
        self.all.seen.lock().unwrap().busy[self.at] -= 1;
        done
    }
    #[track_caller]
    fn wait(&self, until: impl Fn(&Seen) -> bool) {
        let seen = self.all.seen.lock().unwrap();
        let (_seen, out) = self.all.turn.wait_timeout_while(seen, std::time::Duration::from_secs(20), |s| !until(s)).unwrap();
        assert!(!out.timed_out(), "the boxes were not served side by side");
    }
}
impl commonty_storage::boxes::PieceStore for Side {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> {
        let piece = n.contains("/pieces/");
        self.call(|| {
            if piece && self.meet {
                let mut s = self.all.seen.lock().unwrap();
                s.most = s.most.max(s.busy.iter().sum());
                self.all.turn.notify_all();
                drop(s);
                self.wait(|s| s.most == 3);
            }
            if piece && self.after {
                let n = self.all.seen.lock().unwrap().stored[self.at];
                self.wait(|s| (0..3).filter(|i| *i != self.at).all(|i| s.stored[i] > n));
            }
            if piece && self.full { return Err(std::io::ErrorKind::StorageFull.into()); }
            self.store.put(n, b)?;
            if piece {
                self.all.seen.lock().unwrap().stored[self.at] += 1;
                self.all.turn.notify_all();
            }
            Ok(())
        })
    }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.call(|| self.store.get(n)) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.call(|| self.store.get_range(n, o, l)) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.call(|| self.store.exists(n)) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.call(|| self.store.delete(n)) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.call(|| self.store.list(p)) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> std::io::Result<Vec<String>> { self.call(|| self.store.list_page(p, a, l)) }
    fn free(&self) -> std::io::Result<u64> { self.store.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.store.space() }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.store.disks() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

#[test]
fn a_shared_files_pieces_go_to_the_boxes_side_by_side() {
    use commonty_accounts_keys::content::{BoxStore, Content};
    use commonty_accounts_worker::content::Namespace;
    use commonty_storage::boxes::MemStore;
    let w = world();
    let way = key(2);
    let mut owner = w.honest("owner", w.david, key(2));
    settle(&mut [&mut owner], &w.record);
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([9; 32]) };
    let disks: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(32 << 20))).collect();
    // `room`: what each box has, `meet` and `after` as above
    let boxes = |all: &Arc<Boxed>, meet: bool, after: Option<usize>, full: &[usize]| -> Vec<BoxStore> {
        (0..3).map(|i| {
            BoxStore { home: Some(i as u64 + 1), region: Some(1), disk: [i as u8 + 1; 32], store: Arc::new(Side { at: i, store: disks[i].clone(), all: all.clone(), meet, after: after == Some(i), full: full.contains(&i) }) }
        }).collect()
    };
    let mut put = |boxes: &[BoxStore], name: &str, commit: bool| -> Result<(), String> {
        let mut c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, namespace.clone(), boxes)?;
        c.put(name, name.as_bytes(), 1)?;
        if commit { c.commit()?; }
        Ok(())
    };
    let count = |all: &Boxed| all.seen.lock().unwrap().stored;

    let all = Arc::new(Boxed::default());
    put(&boxes(&all, true, None, &[]), "together", true).unwrap();
    assert_eq!(count(&all), [1, 1, 1]);
    // a slow box's piece does not keep the others waiting for theirs
    for slow in 0..3 {
        let all = Arc::new(Boxed::default());
        put(&boxes(&all, false, Some(slow), &[]), &format!("slow {slow}"), true).unwrap();
        assert_eq!(count(&all), [1, 1, 1]);
    }
    // one full box is no refusal, two are
    let all = Arc::new(Boxed::default());
    put(&boxes(&all, false, None, &[2]), "one full", true).unwrap();
    let why = put(&boxes(&all, false, None, &[1, 2]), "two full", true).unwrap_err();
    assert_eq!(why, "not enough independent boxes accepted the shared data");
    // stored and never committed, as after a kill: nothing of it is there
    put(&boxes(&all, false, None, &[]), "cut off", false).unwrap();
    let healthy = boxes(&all, false, None, &[]);
    let c = Content::open(&owner.users, owner.t.as_ref(), w.david, &way, &mut owner.ring, namespace.clone(), &healthy).unwrap();
    assert_eq!(c.get("one full").unwrap(), b"one full");
    assert!(c.get("two full").is_err() && c.get("cut off").is_err());
}

// What a device holds a signed head to before it takes it: a way of the
// account that asked, the rung the change needs, and the key set and epoch in
// force at the positions it names
#[test]
fn a_head_is_accepted_only_for_who_could_make_that_change_then() {
    use commonty_accounts_core::content::Head;
    use commonty_accounts_worker::content::{Namespace, Receipt, Request, SettingsReceipt, Version};
    use ed25519_dalek::Signer;
    let w = world();
    let ravi = w.person(10, "ravi", 11, 12);
    w.change(json!({"do":"add", "key":hex::encode(ravi), "role":"member"}));
    w.change(json!({"do":"grant","who":{"person":hex::encode(ravi)},"rung":"write","at":{"service":"files"}}));
    let chain = w.u.access_read(&w.record, &w.david, &w.david_dev).unwrap();
    let set = commonty_accounts_core::access::keyset_of(&chain.access, Service::Files, &[8; 32]);
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([8; 32]) };
    let names = w.u.records();
    let at = *w.local.now.lock().unwrap();

    #[derive(Clone)]
    struct Ask { account: Key, way: u8, operation: &'static str, sequence: u64, previous: [u8; 32], keyset: Where, epoch: u64 }
    let request = |a: &Ask, protected: [u8; 32]| {
        let h = Head { sequence: a.sequence, ciphertext: [1; 32], blob_root: [4; 32], blob_bytes: 1, blob_count: 1, logical: [2; 32],
            protected, keyset: a.keyset, epoch: a.epoch, generation: 0, names: names.len() as u64, access: chain.changes.len() as u64,
            deleted: a.operation == "delete" };
        let mut r = Request { namespace: namespace.clone(), account: hex::encode(a.account), by: hex::encode(Speaker::public(&key(a.way))), at,
            previous: hex::encode(a.previous), operation: a.operation.into(), version: Version::from_head(&h), signature: String::new() };
        r.signature = hex::encode(Speaker::sign(&key(a.way), &r.bytes(&w.fleet)));
        r
    };
    // `settings`: who last set the protected settings, and at which change
    let taken = |a: &Ask, settings: Option<&Ask>| {
        let protected = if settings.is_some() { [6; 32] } else { [0; 32] };
        let settings = settings.map(|s| {
            let mut s = SettingsReceipt { request: request(s, protected), signature: String::new() };
            let mut b = b"commonty shared protected settings v1\0".to_vec();
            b.extend_from_slice(&w.fleet);
            b.extend(serde_json::to_vec(&s.request).unwrap());
            s.signature = hex::encode(Signer::sign(&key(77), &b).to_bytes());
            s
        });
        let mut r = Receipt { request: request(a, protected), settings, signature: String::new() };
        r.signature = hex::encode(Signer::sign(&key(77), &r.bytes(&w.fleet)).to_bytes());
        r.verify(&w.fleet, &Speaker::public(&key(77))).unwrap();
        r.verify_policy(&w.fleet, &Speaker::public(&key(77)), &w.admins, &names, &chain.changes).is_ok()
    };

    let david = Ask { account: w.david, way: 2, operation: "edit", sequence: 0, previous: [0; 32], keyset: set.at, epoch: set.epoch };
    let writer = Ask { account: ravi, way: 12, ..david.clone() };
    assert!(taken(&david, None));
    assert!(taken(&writer, None));
    // another account's way, and a key that is nobody's
    assert!(!taken(&Ask { way: 12, ..david.clone() }, None));
    assert!(!taken(&Ask { way: 99, ..david.clone() }, None));
    // nor the recovery key, which speaks for the account and writes nothing
    assert!(!taken(&Ask { way: 5, ..david.clone() }, None));
    // another epoch, and another key set
    assert!(!taken(&Ask { epoch: set.epoch + 1, ..david.clone() }, None));
    assert!(!taken(&Ask { keyset: Where::Thing(Service::Files, [9; 32]), ..david.clone() }, None));
    // deleting takes an owner
    assert!(taken(&Ask { operation: "delete", ..david.clone() }, None));
    assert!(!taken(&Ask { operation: "delete", ..writer.clone() }, None));
    // a writer names a thing's settings when making it, and not after
    let later = Ask { sequence: 1, previous: [3; 32], ..writer.clone() };
    assert!(taken(&later, Some(&writer)));
    assert!(taken(&later, Some(&Ask { sequence: 1, previous: [3; 32], ..david.clone() })));
    assert!(!taken(&later, Some(&later)));
    assert!(!taken(&later, Some(&Ask { sequence: 1, ..writer.clone() })));
    assert!(!taken(&later, Some(&Ask { previous: [3; 32], ..writer.clone() })));
}

// What the users service takes into the shared content store: a reader key
// only from a holder of the key in force whose named members are members now,
// never one replacing a later or a still-held one; a head only at the
// positions in force; and a list of a service's things only for who reads it
#[test]
fn the_content_store_takes_and_lists_only_what_the_record_allows_now() {
    use commonty_accounts_core::content::{Head, Operation};
    use commonty_accounts_worker::content::{List, Namespace, Read};
    let w = world();
    let contractor = w.person(20, "contractor", 21, 22);
    w.change(json!({"do":"grant","who":{"person":hex::encode(contractor)},"rung":"read","at":{"thing":["files", hex::encode([41;32])]}}));
    let mut owner = w.honest("owner", w.david, key(2));
    settle(&mut [&mut owner], &w.record);
    let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([8;32]) };
    let chain = || w.u.access_read(&w.record, &w.david, &w.david_dev).unwrap();
    let set = commonty_accounts_core::access::keyset_of(&chain().access, Service::Files, &[8;32]);
    let place = commonty_accounts_worker::mls::place_bytes(&set.at);
    let (laptop, phone) = (Speaker::public(&key(2)), Speaker::public(&key(3)));

    let name = |reader: u8, place: &[u8], epoch: u64, generation: u64, members: &[Key]| {
        let reader = Reader(commonty_storage::keys::FileDeviceKey::from_secret([reader; 32]));
        w.u.content_reader(&namespace, &w.david, &w.david_dev, place, epoch, generation, members, &reader)
    };
    assert!(name(50, &place, set.epoch + 1, 0, &[laptop]).unwrap_err().contains("ContentKeyset"));
    assert!(name(50, &[0], set.epoch, 0, &[laptop]).unwrap_err().contains("ContentKeyset"));
    // the one naming it is among its members, each once
    assert!(name(50, &place, set.epoch, 0, &[phone]).is_err());
    assert!(name(50, &place, set.epoch, 0, &[laptop, laptop]).is_err());
    // one who does not read this thing is no member of its reader key
    let err = name(50, &place, set.epoch, 0, &[laptop, Speaker::public(&key(22))]).unwrap_err();
    assert!(err.contains("ContentReaderLostMember"), "{err}");
    name(50, &place, set.epoch, 0, &[laptop]).unwrap();
    // said again, it costs nothing of the account's hour
    for _ in 0..=commonty_accounts_worker::content::ASKS_AN_HOUR {
        name(50, &place, set.epoch, 0, &[laptop]).unwrap();
    }
    name(54, &place, set.epoch, 1, &[laptop, phone]).unwrap();
    // another key of the same generation, while all who held that one are here
    name(51, &place, set.epoch, 1, &[laptop, phone]).unwrap();
    assert!(name(52, &place, set.epoch, 0, &[laptop]).unwrap_err().contains("ContentReaderHeld"));
    // a member of the one held is gone: its generation's key is still with it
    w.revoke_second();
    assert!(name(53, &place, set.epoch, 1, &[laptop]).unwrap_err().contains("ContentReaderHeld"));

    // a head only at both positions in force
    let now = chain();
    let (names, access) = (w.u.records().len() as u64, now.changes.len() as u64);
    let head = |names: u64, access: u64| Head { sequence: 0, ciphertext: [1;32], blob_root: [4;32], blob_bytes: 1, blob_count: 1, logical: [2;32],
        protected: [0;32], keyset: set.at, epoch: set.epoch, generation: 1, names, access, deleted: false };
    for (n, a) in [(names - 1, access), (names, access - 1)] {
        let err = w.u.content_commit(&namespace, &w.david, &w.david_dev, &[0;32], &head(n, a), Operation::Edit).unwrap_err();
        assert!(err.contains("StaleContentPolicy"), "{err}");
    }
    w.u.content_commit(&namespace, &w.david, &w.david_dev, &[0;32], &head(names, access), Operation::Edit).unwrap();

    // a thing's settings stay as their author signed them until they change
    let commit = |thing: u8, sequence: u64, previous: u8, protected: u8| {
        let ns = Namespace { thing: hex::encode([thing; 32]), ..namespace.clone() };
        let set = commonty_accounts_core::access::keyset_of(&now.access, Service::Files, &[thing; 32]);
        let h = Head { sequence, ciphertext: [sequence as u8 + 1; 32], protected: [protected; 32], keyset: set.at, epoch: set.epoch, ..head(names, access) };
        let h = Head { names: w.u.records().len() as u64, access: chain().changes.len() as u64, ..h };
        w.u.content_commit(&ns, &w.david, &w.david_dev, &[previous; 32], &h, Operation::Edit).unwrap()
    };
    let first = commit(60, 0, 0, 7).settings.expect("protected, so its settings are signed");
    assert_eq!(commit(60, 1, 1, 7).settings, Some(first.clone()));
    let changed = commit(60, 2, 2, 9).settings.unwrap();
    assert_ne!(changed, first);
    assert_eq!(commit(60, 3, 3, 0).settings, None);

    // the list of a whole service's things: not for a reader of one of them
    let list = |account: Key, by: &SigningKey| {
        let mut read = Read { namespace: Namespace { thing: hex::encode([0;32]), ..namespace.clone() }, account: hex::encode(account),
            by: hex::encode(Speaker::public(by)), at: *w.local.now.lock().unwrap(), nonce: hex::encode([5;32]), signature: String::new() };
        read.signature = hex::encode(Speaker::sign(by, &read.bytes(&w.fleet)));
        w.local.call("POST", "/v1/content/list", json!(List { read, page: 0 }).to_string().as_bytes()).unwrap()
    };
    assert_eq!(list(w.david, &w.david_dev).status, 200);
    let refused = list(contractor, &key(22));
    assert!(refused.status != 200 && String::from_utf8_lossy(&refused.body).contains("NotHolder"), "{}", refused.status);

    // a page of the list says whether another follows
    let page = |n: u64| {
        let mut read = Read { namespace: Namespace { thing: hex::encode([0;32]), ..namespace.clone() }, account: hex::encode(w.david),
            by: hex::encode(laptop), at: *w.local.now.lock().unwrap(), nonce: hex::encode([5;32]), signature: String::new() };
        read.signature = hex::encode(Speaker::sign(&w.david_dev, &read.bytes(&w.fleet)));
        let a = w.local.call("POST", "/v1/content/list", json!(List { read, page: n }).to_string().as_bytes()).unwrap();
        let v: Value = serde_json::from_slice(&a.body).unwrap();
        (v["things"].as_array().unwrap().len() as u64, v["more"].as_bool().unwrap())
    };
    use commonty_accounts_worker::content::INDEX_PAGE;
    // two so far: things 8 and 60
    for thing in 0..INDEX_PAGE - 2 {
        commit(100 + thing as u8, 0, 0, 0);
    }
    assert_eq!(page(0), (INDEX_PAGE, false));
    commit(61, 0, 0, 0);
    assert_eq!((page(0), page(1)), ((INDEX_PAGE, true), (1, false)));

    // the longest request the store reads, and a byte more
    let mut read = Read { namespace: Namespace { thing: hex::encode([0;32]), ..namespace.clone() }, account: hex::encode(w.david),
        by: hex::encode(laptop), at: *w.local.now.lock().unwrap(), nonce: hex::encode([5;32]), signature: String::new() };
    read.signature = hex::encode(Speaker::sign(&w.david_dev, &read.bytes(&w.fleet)));
    let asked = json!(List { read, page: 0 }).to_string();
    let padded = |n: usize| w.local.call("POST", "/v1/content/list", format!("{asked}{}", " ".repeat(n - asked.len())).as_bytes()).unwrap().status;
    assert_eq!(padded(8192), 200);
    assert_ne!(padded(8193), 200);
}

// An organisation's record is read, and an account's records listed, only for
// someone in it, asked now by one of that account's own ways
#[test]
fn a_record_is_read_and_listed_only_for_its_people_by_their_ways_now() {
    use commonty_accounts_worker::orgs::{mine_bytes, page_bytes, AT_SLACK};
    let w = world();
    let outsider = w.person(10, "outsider", 11, 12);
    let now = *w.local.now.lock().unwrap();
    // `way` signs, naming `account`; `spoil` changes what was signed
    let read = |account: Key, way: u8, at: u64, spoil: bool| {
        let by = Speaker::public(&key(way));
        let from = if spoil { 1 } else { 0 };
        let sig = Speaker::sign(&key(way), &page_bytes(&w.fleet, &w.record, from, &account, &by, at));
        let body = json!({"record": hex::encode(w.record), "from": 0, "account": hex::encode(account), "by": hex::encode(by),
            "at": at, "signature": hex::encode(sig)});
        w.local.call("POST", "/v1/access/read", body.to_string().as_bytes()).unwrap().status
    };
    let mine = |account: Key, way: u8, at: u64, spoil: bool| {
        let by = Speaker::public(&key(way));
        let sig = Speaker::sign(&key(way), &mine_bytes(&w.fleet, &account, &by, if spoil { at + 1 } else { at }));
        let body = json!({"account": hex::encode(account), "by": hex::encode(by), "at": at, "signature": hex::encode(sig)});
        let a = w.local.call("POST", "/v1/access/mine", body.to_string().as_bytes()).unwrap();
        let listed = serde_json::from_slice::<Value>(&a.body).ok().and_then(|v| v.as_array().map(Vec::len));
        (a.status, listed)
    };

    assert_eq!(read(w.david, 2, now, false), 200);
    assert_eq!(mine(w.david, 2, now, false), (200, Some(1)));
    // the recovery key speaks for its account, so it reads what the account does
    assert_eq!(read(w.david, 5, now, false), 200);
    for at in [now - AT_SLACK, now + AT_SLACK] {
        assert_eq!((read(w.david, 2, at, false), mine(w.david, 2, at, false).0), (200, 200), "{at}");
    }
    let no = |account: Key, way: u8, at: u64, spoil: bool, why: &str| {
        assert_ne!(read(account, way, at, spoil), 200, "read: {why}");
        assert_ne!(mine(account, way, at, spoil).0, 200, "mine: {why}");
    };
    no(w.david, 2, now - AT_SLACK - 1, false, "too long ago");
    no(w.david, 2, now + AT_SLACK + 1, false, "too far ahead");
    no(w.david, 2, now, true, "signed for something else");
    no(w.david, 12, now, false, "another account's device");
    no(Speaker::public(&key(40)), 40, now, false, "no account");
    // an account of the fleet, in no record
    assert_ne!(read(outsider, 12, now, false), 200);
    assert_eq!(mine(outsider, 12, now, false), (200, Some(0)));
}
