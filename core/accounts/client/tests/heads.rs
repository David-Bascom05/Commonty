// What a device takes of the users log: only records under a head the users
// service signed, from the service or from a copy, and proof of two
// histories stops it for good.
use commonty_accounts::transport::{Answer, Local, Transport};
use commonty_accounts::users::LogCopy;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, Record, SignedHead, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn fleet() -> [u8; 32] {
    Speaker::public(&key(200))
}

fn admins() -> Vec<String> {
    vec![admin().public_key().to_openssh().unwrap()]
}

fn machine_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn worker(at: u64) -> Local {
    let l = Local::new(Worker::new(fleet(), admins()));
    *l.now.lock().unwrap() = at;
    l.service.lock().unwrap().set_names_key(key(77));
    l
}

fn device(t: impl Transport + 'static) -> Users {
    let u = Users::new(Box::new(t), fleet(), admins());
    u.set_names_key(Some(Speaker::public(&key(77))));
    u
}

// david, invited by the admin key, with a root and a device
fn david(w: &Local, name: &str) -> Users {
    let u = device(w.clone());
    let act = Act::Names(Entry {
        signer: fleet(),
        seq: Users::next_names_seq(&u.state().unwrap(), &fleet()),
        action: Action::Invite(Speaker::public(&key(1))),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    u.sign_up(&key(1), name, &key(2), &key(3), None).unwrap();
    u.state().unwrap();
    u
}

#[derive(Clone)]
struct Copy {
    records: Vec<Record>,
    head: SignedHead,
    forked: bool,
}

impl Copy {
    fn of(u: &Users) -> Copy {
        Copy { records: u.records(), head: u.signed_head().unwrap(), forked: false }
    }
}

impl LogCopy for Copy {
    fn log_after(&self, from: u64) -> Option<(Vec<Record>, SignedHead)> {
        Some((self.records.iter().skip(from as usize).cloned().collect(), self.head.clone()))
    }

    fn forked(&self) -> bool {
        self.forked
    }
}

fn head_of(records: &[Record]) -> SignedHead {
    let last = records.last().unwrap();
    let hash: [u8; 32] = hex::decode(&last.hash).unwrap().try_into().unwrap();
    SignedHead::sign(&fleet(), &key(77), records.len() as u64, &hash, last.at)
}

fn forged(mut head: SignedHead) -> SignedHead {
    head.sig = SignedHead::sign(&fleet(), &key(78), head.count, &head.hash().unwrap(), head.at).sig;
    head
}

#[test]
fn a_copy_counts_only_up_to_a_head_the_users_service_signed() {
    let w = worker(machine_now());
    let good = Copy::of(&david(&w, "david"));
    let n = good.records.len() as u64;
    let fresh = || device(worker(machine_now()));

    let u = fresh();
    assert!(u.read_copy(&good).unwrap().account_named("david").is_some());
    assert_eq!((u.count(), u.signed_head()), (n, Some(good.head.clone())));
    // the same again: nothing further, nothing wrong
    u.read_copy(&good).unwrap();

    let bad = [
        ("a head another key signed", Copy { head: forged(good.head.clone()), ..good.clone() }),
        ("records that stop short of the head", Copy { records: good.records[..n as usize - 1].to_vec(), ..good.clone() }),
        ("a head of another last record", Copy { head: SignedHead::sign(&fleet(), &key(77), n, &[9; 32], good.head.at), ..good.clone() }),
        ("a head of another time", Copy { head: SignedHead::sign(&fleet(), &key(77), n, &good.head.hash().unwrap(), good.head.at + 1), ..good.clone() }),
    ];
    for (what, c) in bad {
        let u = fresh();
        assert!(u.read_copy(&c).is_err(), "{what}");
        assert_eq!((u.count(), u.signed_head()), (0, None), "{what}");
    }
    // nothing is taken from a copy with no names key to check its head by
    let u = Users::new(Box::new(worker(machine_now())), fleet(), admins());
    assert!(u.read_copy(&good).is_err());
    assert_eq!(u.count(), 0);
    // what the head covers, and no further
    let u = fresh();
    let short = Copy { head: head_of(&good.records[..1]), ..good.clone() };
    u.read_copy(&short).unwrap();
    assert_eq!(u.count(), 1);
    // boxes holding proof of two histories are believed
    let u = fresh();
    assert!(u.read_copy(&Copy { forked: true, ..good.clone() }).is_err());
    assert!(u.forked().is_some());
    assert!(u.read_copy(&good).is_err() && u.state().is_err());
}

#[test]
fn a_copy_older_than_a_day_is_not_decided_on() {
    let w = worker(machine_now() - 2 * 86_400);
    let old = Copy::of(&david(&w, "david"));
    let u = device(worker(machine_now()));
    assert!(u.read_copy(&old).unwrap_err().contains("day old"));
    assert_eq!(u.count(), old.records.len() as u64);
    assert!(u.display_state().1, "shown as out of date");
}

#[test]
fn a_copy_that_leaves_the_history_held_is_proof_of_two() {
    let at = machine_now();
    let (w, other) = (worker(at), worker(at));
    let held = Copy::of(&david(&w, "david"));
    let theirs = Copy::of(&david(&other, "dave"));
    let n = held.records.len();
    // longer and shorter than what is held, and at the same length
    for upto in [n, n - 1] {
        let u = device(worker(at));
        u.read_copy(&held).unwrap();
        let c = Copy { head: head_of(&theirs.records[..upto]), records: theirs.records[..upto].to_vec(), forked: false };
        assert!(u.read_copy(&c).is_err(), "{upto}");
        assert!(u.forked().is_some(), "{upto}");
        assert_eq!(u.records(), held.records);
    }
}

// the Worker's answers with their log page changed by `change`
#[derive(Clone)]
struct Lies {
    w: Local,
    change: Arc<Mutex<fn(&mut Value)>>,
}

impl Transport for Lies {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let mut a = self.w.call(method, path, body)?;
        if path.starts_with("/v1/log?") {
            let mut v: Value = serde_json::from_slice(&a.body).unwrap();
            (self.change.lock().unwrap())(&mut v);
            a.body = v.to_string().into_bytes();
        }
        Ok(a)
    }
}

#[test]
fn the_services_log_is_taken_only_under_its_own_signature() {
    let w = worker(machine_now());
    david(&w, "david");
    let lies = Lies { w, change: Arc::new(Mutex::new(|v| {
        if !v["signed"].is_null() {
            v["signed"]["sig"] = json!("00".repeat(64));
        }
    })) };
    let u = device(lies.clone());
    assert!(u.state().unwrap_err().contains("not signed"));
    assert_eq!(u.count(), 0);
    // a head, well signed, that is not of the records sent with it
    *lies.change.lock().unwrap() = |v| {
        if let Ok(h) = serde_json::from_value::<SignedHead>(v["signed"].clone()) {
            v["signed"] = json!(SignedHead::sign(&fleet(), &key(77), h.count, &[9; 32], h.at));
        }
    };
    let u = device(lies.clone());
    assert!(u.state().unwrap_err().contains("do not reach the head"));
    assert_eq!(u.count(), 0);
    *lies.change.lock().unwrap() = |_| {};
    assert!(u.state().unwrap().account_named("david").is_some());
}

#[test]
fn a_bad_copy_beside_a_working_service_is_passed_over_and_a_fork_is_not() {
    let w = worker(machine_now());
    let good = Copy::of(&david(&w, "david"));
    let u = device(w.clone());
    u.set_copy(Arc::new(Copy { head: forged(good.head.clone()), ..good.clone() }));
    u.state().unwrap();
    assert!(u.forked().is_none());
    u.set_copy(Arc::new(Copy { forked: true, ..good }));
    assert!(u.state().is_err() && u.forked().is_some());
}
