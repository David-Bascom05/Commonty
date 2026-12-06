// Key sets end to end, the users Worker's logic in this process: an
// organisation with an owner on two devices, a member, and a contractor with
// Write on Git only. Each device keeps its own KeyRing and syncs against the
// access record and names log it checked itself.
use commonty_accounts::transport::{Answer, Local, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::{Service, Where};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::DEVICE;
use commonty_accounts_keys::{KeyRing, SetState};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const FILES: Where = Where::Service(Service::Files);
const GIT: Where = Where::Service(Service::Git);
const PHOTOS: Where = Where::Service(Service::Photos);

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

// how a device's view of the group logs is bent: 0 honest, 1 withhold the
// newest entry, 2 the newest two swapped
struct Liar {
    real: Local,
    mode: Arc<AtomicU8>,
}

impl Transport for Liar {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let mode = self.mode.load(Ordering::SeqCst);
        let Some(rest) = path.strip_prefix("/v1/mls/log/").filter(|_| mode != 0) else {
            return self.real.call(method, path, body);
        };
        let group = rest.split('?').next().unwrap_or_default();
        let whole = self.real.call("GET", &format!("/v1/mls/log/{group}?from=0"), b"")?;
        let mut v: Value = serde_json::from_slice(&whole.body).unwrap();
        let mut all: Vec<Value> = v["bundles"].as_array().unwrap().clone();
        if mode == 1 {
            all.pop();
        } else if all.len() >= 2 {
            let n = all.len();
            all.swap(n - 1, n - 2);
        }
        let from: usize = rest.split("from=").nth(1).and_then(|f| f.parse().ok()).unwrap_or(0);
        v["count"] = json!(all.len());
        v["bundles"] = json!(all.iter().skip(from).cloned().collect::<Vec<_>>());
        Ok(Answer {
            status: 200,
            body: v.to_string().into_bytes(),
        })
    }
}

struct Device {
    name: &'static str,
    ring: KeyRing,
    users: Users,
    t: Arc<dyn Transport>,
}

struct World {
    local: Local,
    fleet: Key,
    admins: Vec<String>,
    u: Users,
    record: Key,
    david: Key,
    david_dev: SigningKey,
}

impl World {
    fn device(&self, name: &'static str, account: Key, way: SigningKey, t: Arc<dyn Transport>) -> Device {
        let users = Users::new(Box::new(t.clone()), self.fleet, self.admins.clone());
        let mut ring = KeyRing::new(self.fleet, account, Arc::new(way));
        ring.publish(t.as_ref()).unwrap();
        Device { name, ring, users, t }
    }

    fn honest(&self, name: &'static str, account: Key, way: SigningKey) -> Device {
        self.device(name, account, way, Arc::new(self.local.clone()))
    }

    fn change(&self, op: Value) {
        let (_, next) = self.u.access_state(&self.record, &self.david, &self.david_dev).unwrap();
        self.u.access_change(&self.record, next, &self.david, &self.david_dev, &op).unwrap();
    }

    fn epoch(&self, at: &Where) -> u64 {
        let (a, _) = self.u.access_state(&self.record, &self.david, &self.david_dev).unwrap();
        a.keys.iter().find(|k| k.at == *at).unwrap().epoch
    }

    fn person(&self, invite: u8, name: &str, root: u8, dev: u8) -> Key {
        self.u
            .invite(&self.david, &self.david_dev, &Speaker::public(&key(invite)), None, None)
            .unwrap();
        self.u.sign_up(&key(invite), name, &key(root), &key(dev), None).unwrap()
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

fn world() -> World {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let u = Users::new(Box::new(local.clone()), fleet, admins.clone());
    let (david, david_dev) = (key(1), key(2));
    let st = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: fleet,
        seq: Users::next_names_seq(&st, &fleet),
        action: Action::Invite(Speaker::public(&david)),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let d = u.sign_up(&david, "david", &key(5), &david_dev, None).unwrap();
    u.add_way(&d, &david_dev, &key(3), DEVICE, None).unwrap();
    let acme = u.found(&d, &david_dev, "acme").unwrap();
    let record = u.access_create(&d, &david_dev, &acme, commonty_accounts_core::access::Kind::Work).unwrap();
    World {
        local,
        fleet,
        admins,
        u,
        record,
        david: d,
        david_dev,
    }
}

// Open (security review 2026-12-05, docs/design/accounts.md Not yet): a
// device that was away, shown the two newest commits swapped by a lying
// Worker, ends with a key for an epoch that is not the others'; and a
// revoked device keeps the key until the record's epoch moves. Organisations
// stay hidden in the app (app/tauri/src/org.rs ORGANISATIONS) until both
// are fixed and this passes again.
#[test]
#[ignore = "open: keys under a Worker that swaps commits, and revoked devices (review 2026-12-05)"]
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
    // the Welcome came with keys past its epoch: her new device refuses it
    assert_eq!(m2.ring.key(&rec, &GIT, git2), None);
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
