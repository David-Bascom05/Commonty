// The users log as a device keeps it (docs/design/accounts.md, Names; R9 of
// the accounts review): each fetch checks only what is new, nothing is
// locked while the Worker is asked, and the log checked is kept on disk so a
// restarted device refuses a shorter log or another history.
use commonty_accounts_local::Local;
use commonty_accounts::transport::{Answer, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_wire::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::path::PathBuf;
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

fn worker() -> Local {
    let l = Local::new(Worker::new(fleet(), admins()));
    *l.now.lock().unwrap() = 1_800_000_000;
    l
}

// an account `name` with invite key `i` (its key), root `i + 1`, device
// `i + 2`: the first by the admin key, later ones invited by david (key 1)
fn sign_up(u: &Users, i: u8, name: &str) {
    let st = u.state().unwrap();
    if st.account_named("david").is_some() {
        u.invite(&Speaker::public(&key(1)), &key(3), &Speaker::public(&key(i)), None, None).unwrap();
        u.sign_up(&key(i), name, &key(i + 1), &key(i + 2), None).unwrap();
        u.state().unwrap();
        return;
    }
    let act = Act::Names(Entry {
        signer: fleet(),
        seq: Users::next_names_seq(&st, &fleet()),
        action: Action::Invite(Speaker::public(&key(i))),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    u.sign_up(&key(i), name, &key(i + 1), &key(i + 2), None).unwrap();
    // read back: the log held, and its head, after the sign-up
    u.state().unwrap();
}

// what the device asked, and a gate a test holds a call at
#[derive(Clone)]
struct Watched {
    inner: Local,
    asked: Arc<Mutex<Vec<String>>>,
    gate: Arc<Mutex<()>>,
}

impl Transport for Watched {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        self.asked.lock().unwrap().push(path.to_string());
        drop(self.gate.lock().unwrap());
        self.inner.call(method, path, body)
    }
}

#[test]
fn each_fetch_checks_only_the_new_records_and_locks_nothing_while_asking() {
    let w = worker();
    let t = Watched { inner: w.clone(), asked: Default::default(), gate: Default::default() };
    let u = Arc::new(Users::new(Box::new(t.clone()), fleet(), admins()));
    sign_up(&u, 1, "david");
    let n = u.count();
    assert!(n >= 3);
    t.asked.lock().unwrap().clear();
    u.state().unwrap();
    // asked from where it ended, once: nothing before it fetched or checked again
    assert_eq!(*t.asked.lock().unwrap(), vec![format!("/v1/log?from={n}&limit=500&fresh=1")]);

    // a fetch held at the Worker leaves the log readable meanwhile
    let held = t.gate.lock().unwrap();
    let bg = {
        let u = u.clone();
        std::thread::spawn(move || u.state().map(|_| ()))
    };
    while t.asked.lock().unwrap().len() < 2 {
        std::thread::yield_now();
    }
    let started = std::time::Instant::now();
    assert_eq!(u.count(), n);
    assert_eq!(u.records().len() as u64, n);
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    drop(held);
    bg.join().unwrap().unwrap();
}

#[test]
fn two_fetches_at_once_keep_one_log() {
    let w = worker();
    let u = Arc::new(Users::new(Box::new(w.clone()), fleet(), admins()));
    sign_up(&u, 1, "david");
    let other = Users::new(Box::new(w.clone()), fleet(), admins());
    sign_up(&other, 10, "ravi");
    let all: Vec<_> = (0..8)
        .map(|_| {
            let u = u.clone();
            std::thread::spawn(move || u.state().map(|st| st.account_named("ravi").is_some()))
        })
        .collect();
    for h in all {
        assert!(h.join().unwrap().unwrap());
    }
    assert_eq!(u.records(), other.records());
}

// writes to both Workers while `on`; everything else from `a`
#[derive(Clone)]
struct Tee {
    a: Local,
    b: Local,
    on: Arc<Mutex<bool>>,
}

impl Transport for Tee {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if method == "POST" && *self.on.lock().unwrap() {
            self.b.call(method, path, body)?;
        }
        self.a.call(method, path, body)
    }
}

#[test]
fn a_restarted_device_refuses_a_shorter_log_or_another_history() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users-log.jsonl");
    let w = worker();
    // a second Worker that took the same writes until the second account:
    // the first, rolled back
    let rolled = worker();
    let tee = Tee { a: w.clone(), b: rolled.clone(), on: Arc::new(Mutex::new(true)) };
    let u = Users::new(Box::new(tee.clone()), fleet(), admins()).kept_at(file.clone()).unwrap();
    sign_up(&u, 1, "david");
    let n = u.count();
    *tee.on.lock().unwrap() = false;
    sign_up(&u, 10, "ravi");
    let seen = u.count();
    assert!(seen > n);

    // kept: a new run starts from the file, and asks only what is newer
    let again = Users::new(Box::new(w.clone()), fleet(), admins()).kept_at(file.clone()).unwrap();
    assert_eq!(again.count(), seen);
    assert!(again.state().unwrap().account_named("ravi").is_some());

    // the Worker rolled back: refused after a restart, and nothing is lost
    let again = Users::new(Box::new(rolled.clone()), fleet(), admins()).kept_at(file.clone()).unwrap();
    assert!(again.state().unwrap_err().contains("got shorter"));
    assert_eq!(again.count(), seen);

    // another history from that point (another name where ravi was): refused
    let other = Users::new(Box::new(rolled.clone()), fleet(), admins());
    sign_up(&other, 20, "anna");
    sign_up(&other, 30, "bo");
    assert!(other.count() > seen);
    // (on a copy of the file: the proof of a fork is kept, and stops that device for good)
    let forked = dir.path().join("forked.jsonl");
    std::fs::copy(&file, &forked).unwrap();
    let again = Users::new(Box::new(rolled), fleet(), admins()).kept_at(forked.clone()).unwrap();
    assert!(again.state().unwrap_err().contains("different history"));
    assert!(again.forked().is_some());
    let restarted = Users::new(Box::new(w.clone()), fleet(), admins()).kept_at(forked).unwrap();
    assert!(restarted.state().unwrap_err().contains("different history"), "kept across a restart");

    // a line cut short by a crash is dropped, and the log read on from before it
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&file, &whole[..whole.len() - 10]).unwrap();
    let again = Users::new(Box::new(w.clone()), fleet(), admins()).kept_at(file.clone()).unwrap();
    assert_eq!(again.count(), seen - 1);
    again.state().unwrap();
    assert_eq!(again.count(), seen);
    assert_eq!(std::fs::read(&file).unwrap(), whole);
}

// a Worker, a second one rolled back to before the last account, and a file
// of the whole log with the head signed for it
fn seen_more_than(dir: &std::path::Path) -> (Local, Local, PathBuf, u64) {
    let file = dir.join("users-log.jsonl");
    let (w, rolled) = (worker(), worker());
    for w in [&w, &rolled] {
        w.service.lock().unwrap().set_names_key(key(77));
    }
    let tee = Tee { a: w.clone(), b: rolled.clone(), on: Arc::new(Mutex::new(true)) };
    let u = device(&tee, &file).unwrap();
    sign_up(&u, 1, "david");
    *tee.on.lock().unwrap() = false;
    sign_up(&u, 10, "ravi");
    u.state().unwrap();
    assert_eq!(u.signed_head().unwrap().count, u.count());
    (w, rolled, file, u.count())
}

fn device(t: &(impl Transport + Clone + 'static), file: &std::path::Path) -> Result<Users, String> {
    let u = Users::new(Box::new(t.clone()), fleet(), admins()).kept_at(file.to_path_buf())?;
    u.set_names_key(Some(Speaker::public(&key(77))));
    Ok(u)
}

// The last record damaged, so that nothing but the signed head tells of it,
// and then another history that has grown longer: the head held is proof
// against it, and is not let go for the newer one
#[test]
fn a_longer_other_history_after_damage_is_told_by_the_head_held() {
    let dir = tempfile::tempdir().unwrap();
    let (w, rolled, file, seen) = seen_more_than(dir.path());
    let u = device(&rolled, &dir.path().join("other.jsonl")).unwrap();
    for (n, name) in [(20, "mia"), (30, "zoe"), (40, "noa")] {
        sign_up(&u, n, name);
    }
    u.state().unwrap();
    assert!(u.count() > seen);
    let mut log = std::fs::read(&file).unwrap();
    let at = log.len() - 10;
    log[at] ^= 1;
    std::fs::write(&file, log).unwrap();
    let d = device(&rolled, &file).unwrap();
    assert!(d.count() < seen);
    assert!(d.state().is_err() && d.forked().is_some(), "{:?}", d.forked());
    // kept, whoever answers next
    assert!(device(&w, &file).unwrap().state().is_err());
}

// Damage to the kept log, or to the head beside it, at any place: the users
// service can never show less than was seen, however often the app was closed
// in between and whether or not the service answered; and the true log puts
// it right
#[test]
fn a_damaged_log_is_never_held_to_less_than_was_seen() {
    let dir = tempfile::tempdir().unwrap();
    let (w, rolled, file, seen) = seen_more_than(dir.path());
    let side = dir.path().join("users-log.jsonl.head");
    let (log, head) = (std::fs::read(&file).unwrap(), std::fs::read(&side).unwrap());
    let records = device(&w, &file).unwrap().records();
    let changed = |b: &[u8], at: usize| {
        let mut b = b.to_vec();
        b[at] ^= 0x15;
        b
    };
    let damaged = (0..log.len()).step_by(13).map(|at| (changed(&log, at), head.clone()));
    let damaged = damaged.chain((0..log.len()).step_by(61).map(|cut| (log[..cut].to_vec(), head.clone())));
    let damaged = damaged.chain((0..head.len()).step_by(7).map(|at| (log.clone(), changed(&head, at))));
    // both at once, in the first record: what follows it in the file still counts
    let damaged = damaged.chain([(changed(&log, 40), b"{".to_vec())]);
    for (n, (bad_log, bad_head)) in damaged.enumerate() {
        std::fs::write(&file, &bad_log).unwrap();
        std::fs::write(&side, &bad_head).unwrap();
        let away = Down { inner: w.clone(), down: Arc::new(Mutex::new(true)) };
        // closed twice before the service answers
        for _ in 0..2 {
            let u = device(&away, &file).unwrap();
            if let Ok(st) = u.state() {
                assert!(st.account_named("ravi").is_some(), "damage {n}");
            }
        }
        // the one rolled back answers first
        let u = device(&rolled, &file).unwrap();
        assert!(u.state().is_err(), "damage {n}");
        assert!(u.forked().is_none(), "damage {n}: a shorter log is no second history");
        drop(u);
        let u = device(&w, &file).unwrap();
        assert!(u.state().unwrap().account_named("ravi").is_some(), "damage {n}");
        assert_eq!(u.count(), seen);
        // (a byte the record's hash does not cover may stay as it is)
        assert_eq!(u.records(), records, "damage {n}: whole again");
        drop(u);
        assert!(device(&away, &file).unwrap().state().is_ok(), "damage {n}: and enough by itself");
    }
}

// No network and a damaged file: said, shown as it was, and over once the
// service answers
#[test]
fn a_damaged_log_with_no_network_is_said_and_mended_later() {
    let dir = tempfile::tempdir().unwrap();
    let (w, _, file, seen) = seen_more_than(dir.path());
    let mut log = std::fs::read(&file).unwrap();
    let last = log.len() - 300;
    log[last] ^= 0x15;
    std::fs::write(&file, &log).unwrap();
    let t = Down { inner: w, down: Arc::new(Mutex::new(true)) };
    let u = device(&t, &file).unwrap();
    assert!(u.state().unwrap_err().contains("read again as soon as"));
    let (st, stale) = u.display_state();
    assert!(st.account_named("david").is_some() && stale);
    *t.down.lock().unwrap() = false;
    assert!(u.state().is_ok());
    assert_eq!(u.count(), seen);
}

// A damaged file and no room to put it right (nothing can be written beside
// it): the log opens, decides nothing until it is read again, and then
// decides. The file is left as it was, for the next start to find the same,
// and is whole once there is room, with what was read meanwhile
#[test]
fn a_damaged_log_with_no_room_opens_and_is_put_right_later() {
    for blocked in ["users-log.jsonl.tmp", "users-log.bad", "users-log.tmp"] {
        let dir = tempfile::tempdir().unwrap();
        let (w, rolled, file, seen) = seen_more_than(dir.path());
        let mut log = std::fs::read(&file).unwrap();
        log[40] ^= 0x15;
        std::fs::write(&file, &log).unwrap();
        // no head tells of it either: only what the file holds past the damage
        std::fs::remove_file(dir.path().join("users-log.jsonl.head")).unwrap();
        let full = dir.path().join(blocked);
        std::fs::create_dir(&full).unwrap();
        let t = Down { inner: w.clone(), down: Arc::new(Mutex::new(true)) };
        for _ in 0..2 {
            let u = device(&t, &file).unwrap();
            assert!(u.state().unwrap_err().contains("read again as soon as"), "{blocked}");
            assert_eq!(std::fs::read(&file).unwrap(), log, "{blocked}: left as it was");
        }
        assert!(device(&rolled, &file).unwrap().state().is_err(), "{blocked}: less than it held");
        *t.down.lock().unwrap() = false;
        let u = device(&t, &file).unwrap();
        assert!(u.state().unwrap().account_named("ravi").is_some(), "{blocked}");
        assert_eq!(u.count(), seen);
        assert_eq!(std::fs::read(&file).unwrap(), log, "{blocked}: nothing added behind the damage");
        // room again: the next record brings all of them
        std::fs::remove_dir(&full).unwrap();
        sign_up(&u, 20, "mia");
        u.state().unwrap();
        let records = u.records();
        assert!(records.len() as u64 > seen);
        drop(u);
        *t.down.lock().unwrap() = true;
        let u = device(&t, &file).unwrap();
        assert_eq!(u.records(), records, "{blocked}: whole on the disk");
        assert!(u.state().unwrap().account_named("mia").is_some());
    }
}

#[test]
fn a_kept_log_that_cannot_be_read_now_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (w, _, file, _) = seen_more_than(dir.path());
    let held = dir.path().join("held");
    std::fs::rename(&file, &held).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(device(&w, &file).is_err());
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(&held, &file).unwrap();
    assert!(device(&w, &file).unwrap().state().is_ok());
}

// a Worker that can be cut off
#[derive(Clone)]
struct Down {
    inner: Local,
    down: Arc<Mutex<bool>>,
}

impl Transport for Down {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if *self.down.lock().unwrap() {
            return Err("connection refused".into());
        }
        self.inner.call(method, path, body)
    }
}

// another copy of the log: what a box holds
struct Copy(Mutex<Option<(Vec<commonty_accounts_wire::wire::Record>, commonty_accounts_wire::wire::SignedHead)>>);

impl commonty_accounts::users::LogCopy for Copy {
    fn log_after(&self, from: u64) -> Option<(Vec<commonty_accounts_wire::wire::Record>, commonty_accounts_wire::wire::SignedHead)> {
        let (r, h) = self.0.lock().unwrap().clone()?;
        Some((r.get(from as usize..).unwrap_or_default().to_vec(), h))
    }
}

// The boxes' copy, beside the Worker (accounts.md, Names: copies): taken
// when it goes further under a signed head, read alone while the Worker is
// out of reach, and a head that parts from the log seen is kept as proof
// of two histories
#[test]
fn a_copy_counts_up_to_a_signed_head_and_two_heads_prove_a_fork() {
    let w = worker();
    w.service.lock().unwrap().set_names_key(key(77));
    let names = Speaker::public(&key(77));
    let t = Down { inner: w.clone(), down: Default::default() };
    let u = Users::new(Box::new(t.clone()), fleet(), admins());
    u.set_names_key(Some(names));
    sign_up(&u, 1, "david");
    let n = u.count();
    let head = u.signed_head().unwrap();
    assert_eq!(head.count, n);
    // more at the Worker, seen by another device only
    let other = Users::new(Box::new(w.clone()), fleet(), admins());
    other.set_names_key(Some(names));
    sign_up(&other, 10, "ravi");
    let copy = Arc::new(Copy(Mutex::new(None)));
    u.set_copy(copy.clone());
    *t.down.lock().unwrap() = true;
    // the Worker down, no copy yet: the log held stands
    assert!(u.state().unwrap().account_named("ravi").is_none());
    // a copy whose records go past its head: only what the head covers
    let mut records = other.records();
    let head2 = other.signed_head().unwrap();
    *copy.0.lock().unwrap() = Some((records[..n as usize].to_vec(), head2.clone()));
    assert!(u.state().unwrap().account_named("ravi").is_none());
    assert_eq!(u.count(), n);
    // the copy reaching its head: taken, with the Worker still down
    *copy.0.lock().unwrap() = Some((records.clone(), head2.clone()));
    assert!(u.state().unwrap().account_named("ravi").is_some());
    assert_eq!(u.signed_head(), Some(head2.clone()));
    // a copy restamped (the last record's time moved on a week): it never
    // reaches a signed head, so it is not taken
    let fresh = Users::new(Box::new(Down { inner: w.clone(), down: Arc::new(Mutex::new(true)) }), fleet(), admins());
    fresh.set_names_key(Some(names));
    let last = records.len() - 1;
    records[last].at += 7 * 86_400;
    let restamped = Arc::new(Copy(Mutex::new(Some((records, head2.clone())))));
    fresh.set_copy(restamped);
    assert!(fresh.state().is_err());
    assert_eq!(fresh.count(), 0);
    // a head the names key signed at the same count with another hash: the
    // Worker's second history, kept and said
    let mut forged = head2.clone();
    let k = key(77);
    forged = commonty_accounts_wire::wire::SignedHead::sign(&fleet(), &k, forged.count, &[9; 32], forged.at);
    *copy.0.lock().unwrap() = Some((vec![], forged));
    let e = u.state().unwrap_err();
    assert!(e.contains("different history"), "{e}");
    assert!(u.forked().is_some());
    *t.down.lock().unwrap() = false;
    assert!(u.state().is_err(), "a forked log is not trusted again");
}

// With the Worker out of reach, the log held is decided on only while it is
// at most a day old (its newest signed head's time, or the last read of the
// Worker); older, it is only shown, marked out of date
#[test]
fn a_log_older_than_a_day_is_shown_but_not_decided_on() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("users-log.jsonl");
    let w = worker();
    // the Worker's clock two days back: the head it signs is that old
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    *w.now.lock().unwrap() = real - 2 * 86_400;
    w.service.lock().unwrap().set_names_key(key(77));
    let names = Speaker::public(&key(77));
    let t = Down { inner: w.clone(), down: Default::default() };
    let u = Users::new(Box::new(t.clone()), fleet(), admins()).kept_at(file.clone()).unwrap();
    u.set_names_key(Some(names));
    sign_up(&u, 1, "david");
    // read just now: decided on while the Worker is out of reach
    *t.down.lock().unwrap() = true;
    assert!(u.state().is_ok());
    // a restart: only the old head to go by
    let again = Users::new(Box::new(t.clone()), fleet(), admins()).kept_at(file).unwrap();
    again.set_names_key(Some(names));
    assert!(again.state().unwrap_err().contains("more than a day old"));
    let (st, stale) = again.display_state();
    assert!(stale && st.account_named("david").is_some());
}

// a Worker that fails to answer: the edge's error page for it
#[derive(Clone)]
struct Failing {
    inner: Local,
    with: Arc<Mutex<Option<u16>>>,
}

impl Transport for Failing {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        match *self.with.lock().unwrap() {
            Some(status) => Ok(Answer { status, body: b"error code: 1101".to_vec() }),
            None => self.inner.call(method, path, body),
        }
    }
}

#[test]
fn a_server_error_is_no_answer_and_the_log_held_stands() {
    let t = Failing { inner: worker(), with: Default::default() };
    let u = Users::new(Box::new(t.clone()), fleet(), admins());
    sign_up(&u, 1, "david");
    // (200: an answer cut off, or a network's sign-in page)
    for status in [200, 500, 502, 503, 530] {
        *t.with.lock().unwrap() = Some(status);
        let st = u.state().unwrap_or_else(|e| panic!("{status}: {e}"));
        assert!(st.account_named("david").is_some(), "{status}");
    }
    // a device with no log yet has nothing to stand on, and says why
    let new = Users::new(Box::new(t.clone()), fleet(), admins());
    let why = new.state().unwrap_err();
    assert!(Users::unreachable(&why), "{why}");
    // a refusal is an answer
    *t.with.lock().unwrap() = Some(403);
    assert!(u.state().is_err());
}
