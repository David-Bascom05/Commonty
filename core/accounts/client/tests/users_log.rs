// The users log as a device keeps it (docs/design/accounts.md, Names; R9 of
// the accounts review): each fetch checks only what is new, nothing is
// locked while the Worker is asked, and the log checked is kept on disk so a
// restarted device refuses a shorter log or another history.
use commonty_accounts::transport::{Answer, Local, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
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
struct Copy(Mutex<Option<(Vec<commonty_accounts_worker::wire::Record>, commonty_accounts_worker::wire::SignedHead)>>);

impl commonty_accounts::users::LogCopy for Copy {
    fn log_after(&self, from: u64) -> Option<(Vec<commonty_accounts_worker::wire::Record>, commonty_accounts_worker::wire::SignedHead)> {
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
    forged = commonty_accounts_worker::wire::SignedHead::sign(&fleet(), &k, forged.count, &[9; 32], forged.at);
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

// Answers from a Worker, its pages of the log changed by `edit`
type Bend = Box<dyn Fn(&mut Vec<serde_json::Value>) + Send>;

#[derive(Clone)]
struct Bent {
    inner: Local,
    edit: Arc<Mutex<Option<Bend>>>,
}

impl Transport for Bent {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let mut a = self.inner.call(method, path, body)?;
        if path.starts_with("/v1/log?") {
            if let Some(edit) = self.edit.lock().unwrap().as_ref() {
                let mut v: serde_json::Value = serde_json::from_slice(&a.body).unwrap();
                edit(v["entries"].as_array_mut().unwrap());
                a.body = v.to_string().into_bytes();
            }
        }
        Ok(a)
    }
}

#[test]
fn the_log_is_read_page_by_page_and_a_record_that_does_not_check_out_accuses_nobody() {
    let w = worker();
    let t = Bent { inner: w.clone(), edit: Default::default() };
    let u = Users::new(Box::new(t.clone()), fleet(), admins());
    sign_up(&u, 1, "david");
    let other = Users::new(Box::new(w.clone()), fleet(), admins());
    for (n, name) in [(10, "ravi"), (20, "mia"), (30, "zoe")] {
        sign_up(&other, n, name);
    }
    u.state().unwrap();
    sign_up(&other, 40, "noa");
    // two records a page, asked from where the log held ends
    *t.edit.lock().unwrap() = Some(Box::new(|page| page.truncate(2)));
    let before = u.answered();
    u.state().unwrap();
    assert_eq!(u.records(), other.records());
    assert_eq!(u.answered(), before + 1, "each read the Worker answered is counted");

    // records that are not what they say: an error, and no proof of a fork
    sign_up(&other, 50, "kai");
    let held = u.count();
    *t.edit.lock().unwrap() = Some(Box::new(move |page| {
        // only the new ones: what was checked before is served as it was
        if let Some(r) = page.first_mut().filter(|r| r["index"].as_u64() >= Some(held)) {
            r["at"] = serde_json::json!(r["at"].as_u64().unwrap() + 1);
        }
    }));
    let err = u.state().unwrap_err();
    assert!(err.contains("does not check out"), "{err}");
    assert_eq!(u.forked(), None);
    *t.edit.lock().unwrap() = None;
    u.state().unwrap();
    assert_eq!(u.records(), other.records());
}

#[test]
fn a_copy_alone_gives_a_new_device_the_log() {
    let w = worker();
    w.service.lock().unwrap().set_names_key(key(77));
    let names = Speaker::public(&key(77));
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    *w.now.lock().unwrap() = real;
    let u = Users::new(Box::new(w.clone()), fleet(), admins());
    u.set_names_key(Some(names));
    sign_up(&u, 1, "david");
    let head = u.signed_head().unwrap();
    assert!(!u.display_state().1, "read just now");

    // nothing from anywhere: what is said is that the service is not reached
    let down = Down { inner: w.clone(), down: Arc::new(Mutex::new(true)) };
    let new = Users::new(Box::new(down.clone()), fleet(), admins());
    new.set_names_key(Some(names));
    new.set_copy(Arc::new(Copy(Mutex::new(None))));
    let err = new.state().unwrap_err();
    assert!(Users::unreachable(&err) && !err.contains("day old"), "{err}");
    assert!(!Users::unreachable("refused: NotAuthorised"));
    assert_eq!(new.answered(), 0);

    // the copy alone is enough
    let new = Users::new(Box::new(down), fleet(), admins());
    new.set_names_key(Some(names));
    new.set_copy(Arc::new(Copy(Mutex::new(Some((u.records(), head.clone()))))));
    assert!(new.state().unwrap().account_named("david").is_some());

}

// the record on line `i` of a kept log, altered so that it still reads
fn alter(file: &std::path::Path, lines: &[usize]) {
    let text = std::fs::read_to_string(file).unwrap();
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        let mut v: serde_json::Value = serde_json::from_str(line).unwrap();
        if lines.contains(&i) {
            v["at"] = serde_json::json!(v["at"].as_u64().unwrap() + 1);
        }
        out.push_str(&v.to_string());
        out.push('\n');
    }
    std::fs::write(file, out).unwrap();
}

// Damage in two places of the kept log: what is remembered of it is a record
// that follows from the one before it, never a damaged one, so the true log
// puts it right. And a clean log leaves no copy of a damaged one behind.
#[test]
fn a_damaged_record_is_never_what_the_log_is_held_to() {
    let dir = tempfile::tempdir().unwrap();
    let (w, _, file, seen) = seen_more_than(dir.path());
    let whole = std::fs::read(&file).unwrap();
    assert_eq!(device(&w, &file).unwrap().count(), seen);
    assert!(!file.with_extension("bad").exists());
    std::fs::remove_file(dir.path().join("users-log.jsonl.head")).unwrap();
    let last = seen as usize - 1;
    alter(&file, &[1, last]);
    assert_ne!(std::fs::read(&file).unwrap(), whole);
    let d = device(&w, &file).unwrap();
    d.state().unwrap();
    assert_eq!((d.count(), d.forked()), (seen, None));
}

// Without a names key there is no signed head: the record remembered from
// before the damage alone tells another history
#[test]
fn another_history_after_damage_is_told_by_the_record_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let (_, rolled, file, seen) = seen_more_than(dir.path());
    let u = Users::new(Box::new(rolled.clone()), fleet(), admins());
    for (n, name) in [(20, "mia"), (30, "zoe"), (40, "noa")] {
        sign_up(&u, n, name);
    }
    assert!(u.count() > seen);
    alter(&file, &[1]);
    let d = Users::new(Box::new(rolled), fleet(), admins()).kept_at(file).unwrap();
    assert!(d.state().is_err() && d.forked().is_some(), "{:?}", d.forked());
}

// A kept head that the users service did not sign proves nothing
#[test]
fn a_kept_head_signed_by_another_is_passed_over() {
    let dir = tempfile::tempdir().unwrap();
    let (w, _, file, seen) = seen_more_than(dir.path());
    let forged = commonty_accounts_worker::wire::SignedHead::sign(&fleet(), &key(78), seen + 5, &[9; 32], 1);
    // as an earlier version kept it: without a sum
    let side = serde_json::json!({ "signed": forged, "forked": null, "floor": null });
    std::fs::write(dir.path().join("users-log.jsonl.head"), side.to_string()).unwrap();
    let d = device(&w, &file).unwrap();
    d.state().unwrap();
    assert_eq!(d.forked(), None);
}

// A step signed with the service out of reach is sent later, and sent again
// is already done
#[test]
fn a_device_way_signed_and_sent_later_is_added_once() {
    let w = worker();
    let u = Users::new(Box::new(w.clone()), fleet(), admins());
    sign_up(&u, 1, "david");
    let st = u.state().unwrap();
    let account = st.account_named("david").unwrap();
    let signed = u.add_device_signed(&st, &account, &key(3), &key(9));
    u.send_signed(&signed).unwrap();
    u.state().unwrap();
    let n = u.count();
    u.send_signed(&signed).unwrap();
    u.state().unwrap();
    assert_eq!(u.count(), n);
    let has = |k: u8| {
        let st = u.state().unwrap();
        st.signin.accounts.iter().any(|a| a.account == account && a.ways.iter().any(|x| x.key == Speaker::public(&key(k))))
    };
    assert!(has(9));
    assert!(!has(8));
}

// A copy's records count only under a head the names key signed that they
// reach: nothing else a box says moves the log
#[test]
fn a_copy_counts_only_under_a_head_the_names_key_signed_for_those_records() {
    let w = worker();
    w.service.lock().unwrap().set_names_key(key(77));
    let names = Speaker::public(&key(77));
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    *w.now.lock().unwrap() = real;
    let u = Users::new(Box::new(w.clone()), fleet(), admins());
    u.set_names_key(Some(names));
    sign_up(&u, 1, "david");
    let (records, head) = (u.records(), u.signed_head().unwrap());
    let hash: [u8; 32] = hex::decode(&head.hash).unwrap().try_into().unwrap();
    let signed = |by: u8, hash: &[u8; 32], at: u64| commonty_accounts_worker::wire::SignedHead::sign(&fleet(), &key(by), head.count, hash, at);

    let down = Down { inner: w.clone(), down: Arc::new(Mutex::new(true)) };
    let reads = |pinned: bool, offered: commonty_accounts_worker::wire::SignedHead| {
        let new = Users::new(Box::new(down.clone()), fleet(), admins());
        new.set_names_key(pinned.then_some(names));
        new.set_copy(Arc::new(Copy(Mutex::new(Some((records.clone(), offered))))));
        let got = new.state().map(|_| ());
        (got, new.count())
    };
    assert_eq!(reads(true, head.clone()), (Ok(()), head.count));
    // signed by another key; nothing pinned to check it with; signed for
    // another time or another last record
    for (pinned, offered) in [
        (true, signed(78, &hash, head.at)),
        (false, head.clone()),
        (true, signed(77, &hash, head.at + 60)),
        (true, signed(77, &[9; 32], head.at)),
    ] {
        let (got, count) = reads(pinned, offered);
        assert!(got.is_err() && count == 0, "{got:?} {count}");
    }

    // a bad copy beside a Worker that answers changes nothing
    let fine = Users::new(Box::new(w.clone()), fleet(), admins());
    fine.set_names_key(Some(names));
    fine.set_copy(Arc::new(Copy(Mutex::new(Some((records.clone(), signed(78, &hash, head.at)))))));
    fine.state().unwrap();
    assert_eq!(fine.count(), head.count);

    // nor does it stop a good copy beside it from being read
    let two = Users::new(Box::new(down.clone()), fleet(), admins());
    two.set_names_key(Some(names));
    two.set_copy(Arc::new(Copy(Mutex::new(Some((records.clone(), head.clone()))))));
    two.set_copy(Arc::new(Copy(Mutex::new(Some((records.clone(), signed(78, &hash, head.at)))))));
    two.state().unwrap();
    assert_eq!(two.count(), head.count);

    // the Worker's own head has to be reached by what it sends too
    let t = Heads { inner: w.clone(), head: Default::default() };
    let other = Users::new(Box::new(t.clone()), fleet(), admins());
    other.set_names_key(Some(names));
    *t.head.lock().unwrap() = Some(serde_json::to_value(signed(77, &[9; 32], head.at)).unwrap());
    let err = other.state().unwrap_err();
    assert!(err.contains("do not reach the head"), "{err}");
    assert_eq!(other.count(), 0);

    // a signed head that parts from the log held, short of its end, is proof
    let short = commonty_accounts_worker::wire::SignedHead::sign(&fleet(), &key(77), head.count - 1, &[9; 32], head.at);
    u.set_copy(Arc::new(Copy(Mutex::new(Some((records.clone(), short))))));
    assert!(u.state().is_err() && u.forked().is_some());
}

// a Worker that signs `head` over whatever it sends
#[derive(Clone)]
struct Heads {
    inner: Local,
    head: Arc<Mutex<Option<serde_json::Value>>>,
}

impl Transport for Heads {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let mut a = self.inner.call(method, path, body)?;
        if path.starts_with("/v1/log?") {
            if let Some(head) = self.head.lock().unwrap().clone() {
                let mut v: serde_json::Value = serde_json::from_slice(&a.body).unwrap();
                v["signed"] = head;
                a.body = v.to_string().into_bytes();
            }
        }
        Ok(a)
    }
}

// The boxes' pages alone are decided on only while their head is a day old at most
#[test]
fn a_copy_read_alone_is_refused_when_its_head_is_more_than_a_day_old() {
    let names = Speaker::public(&key(77));
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    for (age, fresh) in [(60, true), (2 * 86_400, false)] {
        let w = worker();
        w.service.lock().unwrap().set_names_key(key(77));
        *w.now.lock().unwrap() = real - age;
        let u = Users::new(Box::new(w.clone()), fleet(), admins());
        u.set_names_key(Some(names));
        sign_up(&u, 1, "david");
        let copy = Copy(Mutex::new(Some((u.records(), u.signed_head().unwrap()))));
        let new = Users::new(Box::new(Down { inner: w, down: Arc::new(Mutex::new(true)) }), fleet(), admins());
        new.set_names_key(Some(names));
        let got = new.read_copy(&copy);
        assert_eq!(got.is_ok(), fresh, "{:?}", got.err());
    }
}

// A record remembered from before damage tells another history even when the
// signed head beside it agrees with the log read now: two things signed, and
// one of them is not in this log
#[test]
fn a_remembered_record_is_not_cleared_by_a_head_that_agrees() {
    let dir = tempfile::tempdir().unwrap();
    let (w, _, file, _) = seen_more_than(dir.path());
    let u = device(&w, &file).unwrap();
    u.state().unwrap();
    let mut other = u.records()[1].clone();
    other.at += 1;
    let side = serde_json::json!({ "signed": u.signed_head().unwrap(), "forked": null, "floor": other });
    std::fs::write(dir.path().join("users-log.jsonl.head"), side.to_string()).unwrap();
    let d = device(&w, &file).unwrap();
    assert!(d.state().is_err() && d.forked().is_some(), "{:?}", d.forked());
}

#[test]
fn a_step_signed_with_a_proof_adds_the_way() {
    let w = worker();
    let u = Users::new(Box::new(w), fleet(), admins());
    sign_up(&u, 1, "david");
    let st = u.state().unwrap();
    let account = st.account_named("david").unwrap();
    let way = commonty_accounts_core::signin::Way { key: Speaker::public(&key(9)), kind: commonty_accounts_core::signin::DEVICE };
    let proof = u.proof(&account, &way, &key(9));
    let signed = u.add_way_proven_signed(&st, &account, &key(3), way, proof);
    u.send_signed(&signed).unwrap();
    let st = u.state().unwrap();
    assert!(st.signin.accounts.iter().any(|a| a.account == account && a.ways.iter().any(|x| x.key == way.key)));
}

#[test]
fn a_mail_key_is_published_when_its_generation_or_key_moves() {
    let w = worker();
    let u = Users::new(Box::new(w), fleet(), admins());
    sign_up(&u, 1, "david");
    let account = u.state().unwrap().account_named("david").unwrap();
    let publish = |gen, k: u8| u.publish_mail_key(&account, &key(3), gen, &Speaker::public(&key(k)));
    assert_eq!(publish(1, 50), Ok(true));
    assert_eq!(publish(1, 50), Ok(false));
    assert_eq!(publish(2, 50), Ok(true));
    assert_eq!(u.mail_key(&account).unwrap().map(|(g, k, _)| (g, k)), Some((2, Speaker::public(&key(50)))));
}

#[test]
fn a_mailbox_is_emptied_and_a_refused_guest_step_is_said() {
    let w = worker();
    let u = Users::new(Box::new(w), fleet(), admins());
    sign_up(&u, 1, "david");
    let id = "0123456789abcdef0123456789abcdef";
    u.mailbox_put(id, b"hello").unwrap();
    assert_eq!(u.mailbox_get(id), Ok(Some(b"hello".to_vec())));
    u.mailbox_delete(id).unwrap();
    assert_eq!(u.mailbox_get(id), Ok(None));
    let account = u.state().unwrap().account_named("david").unwrap();
    let cancel = commonty_accounts_worker::guestbook::Act::CancelInvite { token: "00".repeat(32) };
    assert!(u.guest_step(&account, &key(3), &cancel).is_err());
}
