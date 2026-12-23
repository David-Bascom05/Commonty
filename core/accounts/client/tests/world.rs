// A small world of accounts, driven by sequences of what people do
// (docs/design/testing/accounts.md): the users Worker's own logic, stored and
// started cold as the Durable Object does it, and the client the app uses,
// its log kept on disk. Nothing here picks which steps are allowed: any may
// be refused. After every step the promises are checked from outside:
//
// - who may get in can: each live account's recovery key, and each listed
//   device nothing is asked against, can still add a device;
// - who may not, cannot: a device once removed, a recovery key once
//   replaced, an invite key once used and every key of a removed member are
//   refused, for good; a device whose removal is waiting adds nothing;
// - storage is told of members only: no guest in the roots table, a removed
//   member's root zero and listed as removed;
// - a cold start changes nothing, and the client's log, a fresh check of it
//   and the Worker agree.
//
// - nothing sent before is taken again, altered or not, and what is refused
//   leaves nothing behind;
// - what the Worker refuses, the client refuses too when the Worker puts it
//   in the log all the same.
//
// The sequences are the same on every run (proptest's fixed generator), so a
// failure is one to debug, never to run again. More of them, on demand:
// ACCOUNTS_WORLD_CASES=5000 cargo test -p commonty-accounts --test world

use commonty_accounts::transport::{Answer, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::{keys_for, Kind as Record_, Service as App, Where};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::{self, Change, Step, Way};
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::{check_log, check_more, record_key, Service};
use commonty_accounts_worker::wire::{chain, signed_bytes, to_entry, Act, Kind, Record, Signed, SignedHead, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

// ---- the Worker as the Durable Object runs it ----

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn admins() -> Vec<String> {
    vec![admin().public_key().to_openssh().unwrap()]
}

// keys are numbered, so a failure names the same key on every run
fn key(n: u32) -> SigningKey {
    let mut b = [7; 32];
    b[..4].copy_from_slice(&n.to_le_bytes());
    SigningKey::from_bytes(&b)
}

fn public(n: u32) -> Key {
    Speaker::public(&key(n))
}

const FLEET: u32 = 0;

fn mail() -> MailSide {
    MailSide {
        names: SigningKey::from_bytes(&[91; 32]),
        users: SigningKey::from_bytes(&[92; 32]),
        link_origin: "https://commonty.org".into(),
    }
}

struct Object {
    // None: asleep, started again from storage at the next request
    service: Option<Service>,
    stored: BTreeMap<String, String>,
    now: u64,
    // the next request is taken, and its answer lost on the way back
    lose_answer: bool,
    // out of reach
    away: bool,
    // offering the log as it was this many records ago, under a head signed
    // for that length (a service put back from a copy)
    older: u64,
    // every batch ever sent, and whether it was taken, for someone to send
    // again or alter
    sent: Vec<(Vec<u8>, bool)>,
    // refused records the client's replay would have taken, and why the
    // Worker refused each
    taken_anyway: Vec<String>,
}

// glue.rs `load`: everything but the access records' changes ("~a:")
fn cold_start(stored: &BTreeMap<String, String>) -> Service {
    let rows = stored.range(..String::from("~")).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut s = Service::restore(public(FLEET), admins(), rows)
        .unwrap_or_else(|f| panic!("the Worker cannot start from what it stored: {}", f.message()));
    s.set_mail(Some(mail()));
    // as a fleet with the step switched on (wrangler.toml ROOT_ASK)
    s.set_root_ask(true);
    s
}

// glue.rs `fetch`: what an answer needs read is handed over and it is asked
// again; its writes are stored before it goes out
fn handle(s: &mut Service, stored: &mut BTreeMap<String, String>, method: &str, path: &str, body: &[u8], now: u64) -> Answer {
    let (path, query) = match path.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path, None),
    };
    let expired = s.expire_due(now);
    for k in &expired.delete {
        stored.remove(k);
    }
    stored.extend(expired.put);
    let mut reply = s.handle(method, path, query, body, now, &mut rand_core::OsRng);
    for _ in 0..commonty_accounts_worker::service::MOST_ASKS {
        if reply.need.is_empty() && reply.list.is_none() {
            break;
        }
        for k in std::mem::take(&mut reply.need) {
            s.supply(&k, stored.get(&k).cloned());
        }
        if let Some(prefix) = reply.list.take() {
            let under = stored.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix));
            if prefix == commonty_accounts_worker::guestbook::ROWS {
                s.guestbook_rows(under.map(|(k, v)| (k.clone(), v.clone())).collect());
            } else {
                s.supply_list(&prefix, under.map(|(k, _)| k.clone()).collect());
            }
        }
        reply = s.handle(method, path, query, body, now, &mut rand_core::OsRng);
    }
    assert!(reply.need.is_empty() && reply.list.is_none(), "{path}: never had what it asked to read");
    for k in &reply.writes.delete {
        stored.remove(k);
    }
    stored.extend(std::mem::take(&mut reply.writes.put));
    // glue.rs `page`: a page of an access record's changes is read from
    // storage (natively the Worker keeps them in memory, which a cold start
    // has not)
    let body = match &reply.page {
        Some(p) => {
            let changes: Vec<Value> = stored.range(p.start.clone()..p.end.clone()).map(|(_, v)| serde_json::from_str(v).unwrap()).collect();
            json!({ "record": p.record, "count": p.count, "changes": changes }).to_string()
        }
        None => reply.body,
    };
    Answer { status: reply.status, body: body.into_bytes() }
}

#[derive(Clone)]
struct Net(Arc<Mutex<Object>>);

impl Transport for Net {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let o = &mut *self.0.lock().unwrap();
        if o.away || (o.older > 0 && method == "POST") {
            return Err("no answer".into());
        }
        let s = o.service.get_or_insert_with(|| cold_start(&o.stored));
        let answer = handle(s, &mut o.stored, method, path, body, o.now);
        if path == "/v1/batch" {
            o.sent.push((body.to_vec(), answer.status == 200));
            if answer.status != 200 {
                if let Some(taken) = forced_in(s, &o.stored, body, o.now) {
                    o.taken_anyway.push(format!("{taken}: {}", String::from_utf8_lossy(&answer.body)));
                }
            }
        }
        if o.older > 0 && path.starts_with("/v1/log?") {
            return Ok(older_log(o, path));
        }
        if method == "POST" && std::mem::take(&mut o.lose_answer) {
            return Err("the connection dropped".into());
        }
        Ok(answer)
    }
}

// the answer to a read of the log, as it was `older` records ago
fn older_log(o: &Object, path: &str) -> Answer {
    let log = true_log(o);
    let count = (log.len() as u64).saturating_sub(o.older).max(1) as usize;
    let from: usize = path.split(['=', '&']).nth(1).unwrap().parse().unwrap();
    let entries: Vec<&Record> = log[..count].iter().skip(from).take(commonty_accounts_worker::service::PAGE as usize).collect();
    let body = json!({ "owner": hex::encode(public(FLEET)), "count": count, "entries": entries, "signed": head_of(&log[..count]) });
    Answer { status: 200, body: body.to_string().into_bytes() }
}

// What a lying Worker could do with a record it refused: put it in the log,
// hashed as it should be. The one record, if the client's replay takes it.
// Stamped with the time it was sent, as the Worker stamps it (NOTES.md,
// Names log)
fn forced_in(s: &Service, stored: &BTreeMap<String, String>, body: &[u8], now: u64) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let [entry] = v["entries"].as_array()?.as_slice() else {
        return None;
    };
    let signed: Signed = serde_json::from_value(entry.clone()).ok()?;
    let last: Record = serde_json::from_str(stored.get(&record_key(s.len().checked_sub(1)?))?).unwrap();
    let kind = Kind::from_path(&signed.action)?;
    let at = now.max(last.at);
    let p = to_entry(&public(FLEET), kind, &signed, at).ok()?;
    let mut head = [0; 32];
    hex::decode_to_slice(&last.hash, &mut head).unwrap();
    let hash = chain(&head, s.len(), at, &signed_bytes(&public(FLEET), &p.act, &p.by), &p.sig.bytes());
    let record = Record { index: s.len(), at, signed, hash: hex::encode(hash) };
    let mut st = s.state().clone();
    check_more(public(FLEET), &admins(), &mut st, &mut head, s.len(), &[record])
        .is_ok()
        .then(|| entry.to_string())
}

// ---- what people do ----

const PEOPLE: u8 = 4;

#[derive(Clone, Debug)]
enum Op {
    // david invites, the newcomer signs up
    Join,
    // `by`: 0 the recovery key, else one of the person's devices
    AddDevice { who: u8, by: u8 },
    RemoveDevice { who: u8, by: u8, target: u8 },
    Contest { who: u8, by: u8 },
    Cancel { who: u8, target: u8 },
    ReplaceRecoveryKey { who: u8, witness: u8 },
    AskRecoveryKey { who: u8, by: u8 },
    FinishAsk { who: u8 },
    RemoveMember { who: u8 },
    CloseAccount { who: u8 },
    Restore { who: u8, by: u8 },
    Guest { inviter: u8 },
    DaysPass { days: u8 },
    Sleep,
    AppRestarts,
    LoseNextAnswer,
    // an earlier batch sent again, as it was or with one field altered
    Replay { which: u16, alter: u8 },
}

fn op() -> impl Strategy<Value = Op> {
    let who = 0..PEOPLE;
    let k = 0..5u8;
    prop_oneof![
        4 => Just(Op::Join),
        5 => (who.clone(), k.clone()).prop_map(|(who, by)| Op::AddDevice { who, by }),
        5 => (who.clone(), k.clone(), k.clone()).prop_map(|(who, by, target)| Op::RemoveDevice { who, by, target }),
        1 => (who.clone(), k.clone()).prop_map(|(who, by)| Op::Contest { who, by }),
        1 => (who.clone(), k.clone()).prop_map(|(who, target)| Op::Cancel { who, target }),
        2 => (who.clone(), k.clone()).prop_map(|(who, witness)| Op::ReplaceRecoveryKey { who, witness }),
        2 => (who.clone(), k.clone()).prop_map(|(who, by)| Op::AskRecoveryKey { who, by }),
        3 => who.clone().prop_map(|who| Op::FinishAsk { who }),
        1 => who.clone().prop_map(|who| Op::RemoveMember { who }),
        2 => who.clone().prop_map(|who| Op::CloseAccount { who }),
        3 => (who.clone(), k.clone()).prop_map(|(who, by)| Op::Restore { who, by }),
        2 => who.prop_map(|inviter| Op::Guest { inviter }),
        2 => (1..100u8).prop_map(|days| Op::DaysPass { days }),
        2 => Just(Op::Sleep),
        1 => Just(Op::AppRestarts),
        1 => Just(Op::LoseNextAnswer),
        3 => (any::<u16>(), 0..8u8).prop_map(|(which, alter)| Op::Replay { which, alter }),
    ]
}

// ---- what the test knows without asking the Worker ----

struct Person {
    account: Key,
    guest: bool,
    removed: bool,
    // every key number that was ever a device of theirs
    devices: Vec<u32>,
    // the recovery key in force, and the first (the account's name in storage)
    root: u32,
    first_root: u32,
    // a recovery key asked for by a device: (the device, the new key)
    asked_root: Option<(u32, u32)>,
}

struct World {
    object: Arc<Mutex<Object>>,
    users: Users,
    dir: tempfile::TempDir,
    people: Vec<Person>,
    // keys that may never do anything again, per account
    dead: BTreeSet<(Key, u32)>,
    next: u32,
    next_name: u32,
}

fn machine_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn client(object: &Arc<Mutex<Object>>, dir: &tempfile::TempDir) -> Users {
    let u = Users::new(Box::new(Net(object.clone())), public(FLEET), admins()).kept_at(dir.path().join("users-log.jsonl")).unwrap();
    u.set_names_key(Some(mail().names.verifying_key().to_bytes()));
    u
}

impl World {
    fn new() -> World {
        // the client dates some steps by this machine's clock, so the
        // Worker's starts there
        World::starting(0)
    }

    // the Worker's clock `behind` seconds behind this machine's
    fn starting(behind: u64) -> World {
        let now = machine_now() - behind;
        let object = Arc::new(Mutex::new(Object { service: None, stored: BTreeMap::new(), now, lose_answer: false, away: false, older: 0, sent: Vec::new(), taken_anyway: Vec::new() }));
        let dir = tempfile::tempdir().unwrap();
        let users = client(&object, &dir);
        let mut w = World { object, users, dir, people: Vec::new(), dead: BTreeSet::new(), next: 1, next_name: 0 };
        w.first_account();
        w
    }

    fn fresh(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    fn name(&mut self) -> String {
        self.next_name += 1;
        format!("person-{}", self.next_name)
    }

    // the admin key's invite, and david's sign-up
    fn first_account(&mut self) {
        let invite = self.fresh();
        let st = self.users.state().unwrap();
        let act = Act::Names(Entry {
            signer: public(FLEET),
            seq: Users::next_names_seq(&st, &public(FLEET)),
            action: Action::Invite(public(invite)),
            at: 0,
        });
        let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &self.users.admin_bytes(&act)).unwrap();
        let signed = self.users.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap());
        self.users.submit(vec![signed], json!({})).unwrap();
        self.sign_up(invite, false).expect("david signs up");
    }

    fn sign_up(&mut self, invite: u32, guest: bool) -> Result<(), String> {
        let (root, device) = (self.fresh(), self.fresh());
        let name = self.name();
        let result = self.users.sign_up(&key(invite), &name, &key(root), &key(device), None);
        let account = public(invite);
        if !self.took(&result, |st| signin::find(&st.signin, &account).is_some()) {
            return result.map(|_| ());
        }
        self.dead.insert((account, invite));
        self.people.push(Person {
            account,
            guest,
            removed: false,
            devices: vec![device],
            root,
            first_root: root,
            asked_root: None,
        });
        Ok(())
    }

    // whether a step was taken: answered so, or (its answer lost) seen in the log
    fn took<T>(&self, result: &Result<T, String>, seen: impl Fn(&commonty_accounts_worker::service::State) -> bool) -> bool {
        match result {
            Ok(_) => true,
            Err(e) if Users::unreachable(e) => seen(&self.users.state().unwrap()),
            Err(_) => false,
        }
    }

    // person `who` and the key `by` names: 0 the recovery key, else a device
    fn pick(&self, who: u8, by: u8) -> (usize, u32) {
        let i = who as usize % self.people.len();
        let p = &self.people[i];
        let k = match by {
            0 => p.root,
            n => p.devices[(n as usize - 1) % p.devices.len()],
        };
        (i, k)
    }

    // the op, and whether it was accepted
    fn run(&mut self, op: &Op) -> bool {
        match *op {
            Op::Join => {
                if self.people.iter().filter(|p| !p.guest).count() >= PEOPLE as usize {
                    return false;
                }
                let invite = self.fresh();
                let david = &self.people[0];
                let (account, by) = (david.account, david.devices.clone());
                // any of david's devices still in
                let st = self.users.state().unwrap();
                let Some(by) = by.iter().copied().find(|d| listed(&st, &account, &public(*d))) else {
                    return false;
                };
                let invited = self.users.invite(&account, &key(by), &public(invite), None, None);
                let target = public(invite);
                self.took(&invited, |st| st.names.invited.contains(&target)) && self.sign_up(invite, false).is_ok()
            }
            Op::AddDevice { who, by } => {
                let (i, by) = self.pick(who, by);
                let new = self.fresh();
                let account = self.people[i].account;
                let added = self.users.add_way(&account, &key(by), &key(new), signin::DEVICE, None);
                let ok = self.took(&added, |st| listed(st, &account, &public(new)));
                if ok {
                    self.people[i].devices.push(new);
                }
                ok
            }
            Op::RemoveDevice { who, by, target } => {
                let (i, by) = self.pick(who, by);
                let (_, target) = self.pick(who, target + 1);
                let account = self.people[i].account;
                let removed = self.users.remove_way(&account, &key(by), &public(target));
                // At once or after a wait, as the rules say (`settle` follows
                // it). Taken and neither is a removal that was lost. (A lost
                // answer proves only what the log shows.)
                if removed.is_ok() {
                    let st = self.users.state().unwrap();
                    let waits = signin::find(&st.signin, &account)
                        .is_some_and(|a| st.signin.accounts[a].pending.iter().any(|p| p.key == public(target)));
                    assert!(
                        waits || !listed(&st, &account, &public(target)),
                        "WRONG ACCESS: a removal was taken and nothing came of it"
                    );
                }
                self.took(&removed, |st| !listed(st, &account, &public(target)))
            }
            Op::Contest { who, by } => {
                let (i, by) = self.pick(who, by);
                self.users.contest(&self.people[i].account, &key(by)).is_ok()
            }
            Op::Cancel { who, target } => {
                let (i, root) = self.pick(who, 0);
                let (_, target) = self.pick(who, target + 1);
                self.users.cancel_removal(&self.people[i].account, &key(root), &public(target)).is_ok()
            }
            Op::ReplaceRecoveryKey { who, witness } => {
                let (i, witness) = self.pick(who, witness + 1);
                let new = self.fresh();
                let (account, old) = (self.people[i].account, self.people[i].root);
                let sent = self
                    .users
                    .rotate_root_signed(&account, &key(old), &key(new), &key(witness))
                    .and_then(|s| self.users.send_signed(&s));
                let ok = self.took(&sent, |st| root_of(st, &account) == Some(public(new)));
                if ok {
                    self.dead.insert((account, old));
                    self.people[i].root = new;
                }
                ok
            }
            Op::AskRecoveryKey { who, by } => {
                let (i, by) = self.pick(who, by + 1);
                let new = self.fresh();
                let account = self.people[i].account;
                let asked = self.users.ask_root(&account, &key(by), &key(new));
                let ok = asked.is_ok();
                if ok {
                    self.people[i].asked_root = Some((by, new));
                }
                ok
            }
            Op::FinishAsk { who } => {
                let (i, _) = self.pick(who, 0);
                let Some((by, new)) = self.people[i].asked_root else {
                    return false;
                };
                let (account, old) = (self.people[i].account, self.people[i].root);
                let sent = self
                    .users
                    .rotate_root_by_device(&account, &key(by), &key(new))
                    .and_then(|s| self.users.send_signed(&s));
                let ok = self.took(&sent, |st| root_of(st, &account) == Some(public(new)));
                if ok {
                    self.dead.insert((account, old));
                    self.people[i].root = new;
                    self.people[i].asked_root = None;
                }
                ok
            }
            Op::RemoveMember { who } => {
                // david is the owner and stays; someone else, if anyone
                if self.people.len() < 2 {
                    return false;
                }
                let i = 1 + who as usize % (self.people.len() - 1);
                let david = &self.people[0];
                let (admin, devices) = (david.account, david.devices.clone());
                let st = self.users.state().unwrap();
                let Some(by) = devices.iter().copied().find(|d| listed(&st, &admin, &public(*d))) else {
                    return false;
                };
                let target = self.people[i].account;
                let removed = self.users.remove_member(&admin, &key(by), &target);
                let ok = self.took(&removed, |st| commonty_accounts_core::log::is_removed(&st.names, &target));
                if ok {
                    self.remove(i);
                }
                ok
            }
            Op::CloseAccount { who } => {
                let (i, root) = self.pick(who, 0);
                self.users.close_account(&self.people[i].account, &key(root)).is_ok()
            }
            Op::Restore { who, by } => {
                let (i, by) = self.pick(who, by);
                self.users.restore_account(&self.people[i].account, &key(by)).is_ok()
            }
            Op::Guest { inviter } => {
                if self.people.iter().filter(|p| p.guest).count() >= 2 {
                    return false;
                }
                let (i, _) = self.pick(inviter, 1);
                let account = self.people[i].account;
                let st = self.users.state().unwrap();
                let Some(by) = self.people[i].devices.iter().copied().find(|d| listed(&st, &account, &public(*d))) else {
                    return false;
                };
                let invite = self.fresh();
                let act = Act::Names(Entry {
                    signer: account,
                    seq: Users::next_names_seq(&st, &account),
                    action: Action::InviteGuest(public(invite)),
                    at: 0,
                });
                let invited = self.users.submit(vec![self.users.signed(&act, &key(by))], json!({}));
                invited.is_ok() && self.sign_up(invite, true).is_ok()
            }
            Op::DaysPass { days } => {
                self.object.lock().unwrap().now += u64::from(days) * 86_400;
                true
            }
            Op::Sleep => {
                self.object.lock().unwrap().service = None;
                true
            }
            Op::AppRestarts => {
                self.users = client(&self.object, &self.dir);
                true
            }
            Op::LoseNextAnswer => {
                self.object.lock().unwrap().lose_answer = true;
                true
            }
            Op::Replay { which, alter } => {
                self.replay(which, alter);
                true
            }
        }
    }

    // Nothing that was sent before is taken again, altered or not, and a
    // refused request leaves nothing behind
    fn replay(&mut self, which: u16, alter: u8) {
        let o = &mut *self.object.lock().unwrap();
        let s = o.service.get_or_insert_with(|| cold_start(&o.stored));
        let expired = s.expire_due(o.now);
        for k in &expired.delete {
            o.stored.remove(k);
        }
        o.stored.extend(expired.put);
        let (sent, taken) = &o.sent[which as usize % o.sent.len()];
        // a request refused is still its signer's, and may be taken when what
        // stood in its way is gone: only a forged signature is sure to fail
        let alter = if *taken { alter } else { 7 };
        let body = altered(sent, alter);
        let before = o.stored.clone();
        let a = handle(s, &mut o.stored, "POST", "/v1/batch", &body, o.now);
        if let Some(taken) = forced_in(s, &o.stored, &body, o.now) {
            o.taken_anyway.push(format!("{taken} (sent again)"));
        }
        assert_ne!(a.status, 200, "WRONG ACCESS: taken again: {}", String::from_utf8_lossy(&body));
        assert!(o.stored == before, "a refused request was stored: {}", String::from_utf8_lossy(&body));
    }

    fn remove(&mut self, i: usize) {
        let p = &mut self.people[i];
        p.removed = true;
        for k in p.devices.iter().chain([&p.root]) {
            self.dead.insert((p.account, *k));
        }
    }

    // What time and other people's steps did: an account closed and run out,
    // a removal asked that has happened
    fn settle(&mut self, st: &commonty_accounts_worker::service::State) {
        for i in 0..self.people.len() {
            let account = self.people[i].account;
            let gone = commonty_accounts_core::log::is_removed(&st.names, &account);
            if gone && !self.people[i].removed {
                // a guest closing is the only other end; this world has none,
                // so it is an account closed for 90 days
                assert!(
                    matches!(st.closed(&account), commonty_accounts_worker::closing::Status::Expired { .. }),
                    "an account no one removed or closed is gone"
                );
                self.remove(i);
            }
            for d in self.people[i].devices.clone() {
                if !listed(st, &account, &public(d)) {
                    self.dead.insert((account, d));
                }
            }
        }
    }

    // Would a new device added by `by` be taken now? Asked of a second Worker
    // started from the same storage, so the world is untouched
    fn lets_in(&self, st: &commonty_accounts_worker::service::State, account: &Key, by: u32) -> (u16, String) {
        let new = key(u32::MAX);
        let way = Way { key: Speaker::public(&new), kind: signin::DEVICE };
        let act = Act::SignIn(Step {
            account: *account,
            by: public(by),
            seq: Users::next_signin_seq(st, account),
            change: Change::Add(way),
            proven: true,
            at: 0,
        });
        let mut signed = self.users.signed(&act, &key(by));
        signed.proof = Some(self.users.proof(account, &way, &new));
        let o = self.object.lock().unwrap();
        let mut stored = o.stored.clone();
        let mut s = cold_start(&stored);
        let a = handle(&mut s, &mut stored, "POST", "/v1/batch", json!({ "entries": [signed] }).to_string().as_bytes(), o.now);
        (a.status, String::from_utf8_lossy(&a.body).into_owned())
    }

    fn get(&self, path: &str) -> Value {
        let a = Net(self.object.clone()).call("GET", path, b"").unwrap();
        assert_eq!(a.status, 200, "{path}: {}", String::from_utf8_lossy(&a.body));
        serde_json::from_slice(&a.body).unwrap()
    }

    fn check(&mut self) {
        let taken = std::mem::take(&mut self.object.lock().unwrap().taken_anyway);
        assert!(taken.is_empty(), "WRONG ACCESS: refused by the Worker, taken by the client's replay: {taken:?}");

        // asking is not a step: a lost answer waits for one
        let lose = std::mem::take(&mut self.object.lock().unwrap().lose_answer);
        let st = self.users.state().expect("the client reads the log");

        // the client's, a fresh check of everything served, and the Worker's
        // own, running and started cold
        let fresh = check_log(public(FLEET), &admins(), &self.users.records()).unwrap_or_else(|f| panic!("{}", f.message()));
        assert_eq!(format!("{fresh:?}"), format!("{st:?}"), "read page by page, and read whole");
        {
            let o = &mut *self.object.lock().unwrap();
            let cold = cold_start(&o.stored);
            let live = o.service.get_or_insert_with(|| cold_start(&o.stored));
            assert_eq!(format!("{:?}", live.state()), format!("{st:?}"), "the running Worker and the client");
            assert_eq!(format!("{:?}", cold.state()), format!("{st:?}"), "a cold start and the client");
            assert_eq!(cold.len(), self.users.count(), "a cold start holds the whole log");
        }

        self.settle(&st);

        for p in &self.people {
            let Some(i) = signin::find(&st.signin, &p.account) else {
                panic!("an account's ways are gone from the table");
            };
            let ways = &st.signin.accounts[i];
            if !p.removed {
                assert_eq!(ways.root, public(p.root), "the recovery key in force is the one its owner holds");
                let (status, why) = self.lets_in(&st, &p.account, p.root);
                assert!(status == 200 || why.contains("Full"), "LOCKED OUT: the recovery key is refused: {why}");
                for d in &p.devices {
                    let pk = public(*d);
                    if !listed(&st, &p.account, &pk) || self.dead.contains(&(p.account, *d)) {
                        continue;
                    }
                    let (status, why) = self.lets_in(&st, &p.account, *d);
                    if ways.pending.iter().any(|q| q.key == pk) {
                        assert_ne!(status, 200, "WRONG ACCESS: device {d}, whose removal is asked, adds devices");
                    } else {
                        assert!(status == 200 || why.contains("Full"), "LOCKED OUT: device {d} is refused: {why}");
                    }
                }
            }
        }
        for (account, k) in &self.dead {
            let (status, _) = self.lets_in(&st, account, *k);
            assert_ne!(status, 200, "WRONG ACCESS: key {k}, removed or replaced, still adds devices");
            assert!(!listed(&st, account, &public(*k)), "key {k} came back");
        }

        // what storage is told
        let table = |path: &str| -> Value { serde_json::from_str(self.get(path)["table"].as_str().unwrap()).unwrap() };
        let roots = table("/v1/roots");
        let want: serde_json::Map<String, Value> = self
            .people
            .iter()
            .filter(|p| !p.guest)
            .map(|p| {
                let root = if p.removed { [0; 32] } else { public(p.root) };
                (hex::encode(public(p.first_root)), json!(hex::encode(root)))
            })
            .collect();
        assert_eq!(roots["roots"], Value::Object(want), "WRONG ACCESS: the roots storage serves are not the members'");
        let mut gone: Vec<String> = self.people.iter().filter(|p| p.removed).map(|p| hex::encode(public(p.first_root))).collect();
        gone.sort();
        assert_eq!(table("/v1/removed")["removed"], json!(gone), "the removed members storage drops");

        self.object.lock().unwrap().lose_answer = lose;
    }
}

fn listed(st: &commonty_accounts_worker::service::State, account: &Key, k: &Key) -> bool {
    signin::find(&st.signin, account).is_some_and(|i| signin::listed(&st.signin.accounts[i].ways, k))
}

fn root_of(st: &commonty_accounts_worker::service::State, account: &Key) -> Option<Key> {
    signin::find(&st.signin, account).map(|i| st.signin.accounts[i].root)
}

#[test]
fn whatever_people_do_the_promises_hold() {
    let cases = std::env::var("ACCOUNTS_WORLD_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    // fixed generator, and nothing written beside the sources
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let rng = proptest::test_runner::TestRng::deterministic_rng(config.rng_algorithm);
    let mut runner = TestRunner::new_with_rng(config, rng);
    let taken: [AtomicUsize; 17] = Default::default();
    let result = runner.run(&prop::collection::vec(op(), 1..40), |ops| {
        let mut w = World::new();
        w.check();
        for op in &ops {
            let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if w.run(op) {
                    taken[kind(op)].fetch_add(1, Ordering::Relaxed);
                }
                w.check();
            }));
            if let Err(p) = checked {
                let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()));
                return Err(TestCaseError::fail(format!("after {op:?}: {}", why.unwrap_or_default())));
            }
        }
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    // a world where a kind of step is never accepted tests nothing of it
    let never: Vec<usize> = (0..taken.len()).filter(|i| taken[*i].load(Ordering::Relaxed) == 0).collect();
    let counts: Vec<usize> = taken.iter().map(|t| t.load(Ordering::Relaxed)).collect();
    eprintln!("steps accepted, by kind: {counts:?}");
    assert!(never.is_empty(), "kinds of step never accepted in {cases} sequences: {never:?}");
}

// `alter` 0: as it was; else one thing about its first entry changed
fn altered(body: &[u8], alter: u8) -> Vec<u8> {
    let mut v: Value = serde_json::from_slice(body).unwrap();
    let other = json!(hex::encode(public(u32::MAX - 1)));
    let e = &mut v["entries"][0];
    match alter {
        0 => return body.to_vec(),
        1 => e["seq"] = json!(e["seq"].as_u64().unwrap_or(0) + 1),
        2 => e["signer"] = other,
        3 => e["by"] = other,
        4 => e["key"] = other,
        5 => e["name"] = json!("mallory"),
        6 => e["action"] = json!("remove-way"),
        _ => e["signature"] = json!("00".repeat(64)),
    }
    v.to_string().into_bytes()
}

fn kind(op: &Op) -> usize {
    match op {
        Op::Join => 0,
        Op::AddDevice { .. } => 1,
        Op::RemoveDevice { .. } => 2,
        Op::Contest { .. } => 3,
        Op::Cancel { .. } => 4,
        Op::ReplaceRecoveryKey { .. } => 5,
        Op::AskRecoveryKey { .. } => 6,
        Op::FinishAsk { .. } => 7,
        Op::RemoveMember { .. } => 8,
        Op::CloseAccount { .. } => 9,
        Op::Restore { .. } => 10,
        Op::Guest { .. } => 11,
        Op::DaysPass { .. } => 12,
        Op::Sleep => 13,
        Op::AppRestarts => 14,
        Op::LoseNextAnswer => 15,
        Op::Replay { .. } => 16,
    }
}

// ---- a users service that lies to a device, and the boxes' honest copy ----

#[derive(Clone, Debug)]
enum Lie {
    Honest,
    // the log without its newest records, under a head signed for that length
    Short(u8),
    // one field of one record changed
    Alter(u16, u16),
    // one record left out, or two changed round
    Drop(u16),
    Swap(u16, u16),
    // a second history, signed with the same key: it parts from the true one
    // where it was first asked for
    Second,
    // no head
    Unsigned,
    // every record, under a head signed for fewer
    Behind(u8),
    Away,
}

fn lie() -> impl Strategy<Value = Lie> {
    prop_oneof![
        4 => Just(Lie::Honest),
        2 => (1..6u8).prop_map(Lie::Short),
        3 => (any::<u16>(), any::<u16>()).prop_map(|(r, f)| Lie::Alter(r, f)),
        1 => any::<u16>().prop_map(Lie::Drop),
        1 => (any::<u16>(), any::<u16>()).prop_map(|(a, b)| Lie::Swap(a, b)),
        3 => Just(Lie::Second),
        2 => Just(Lie::Unsigned),
        2 => (1..6u8).prop_map(Lie::Behind),
        1 => Just(Lie::Away),
    ]
}

#[derive(Clone, Debug)]
enum Watched {
    World(Op),
    Reads(Lie),
    Restart,
    // the boxes' copy brought to the device
    Copy,
}

fn watched() -> impl Strategy<Value = Watched> {
    prop_oneof![
        4 => op().prop_map(Watched::World),
        6 => lie().prop_map(Watched::Reads),
        1 => Just(Watched::Restart),
        1 => Just(Watched::Copy),
    ]
}

fn true_log(o: &Object) -> Vec<Record> {
    o.stored.iter().filter(|(k, _)| k.starts_with("e:")).map(|(_, v)| serde_json::from_str(v).unwrap()).collect()
}

fn head_of(records: &[Record]) -> SignedHead {
    let last = records.last().unwrap();
    let mut hash = [0; 32];
    hex::decode_to_slice(&last.hash, &mut hash).unwrap();
    SignedHead::sign(&public(FLEET), &mail().names, records.len() as u64, &hash, last.at)
}

// the `n`th leaf of `v` changed by one character or one
fn alter(v: &mut Value, n: &mut usize) -> bool {
    match v {
        Value::Object(m) => m.values_mut().any(|v| alter(v, n)),
        Value::Array(a) => a.iter_mut().any(|v| alter(v, n)),
        _ if *n > 0 => {
            *n -= 1;
            false
        }
        Value::String(s) => {
            let other = if s.starts_with('0') { "1" } else { "0" };
            s.replace_range(..s.chars().next().map_or(0, char::len_utf8), other);
            true
        }
        Value::Number(x) => {
            *v = json!(x.as_u64().unwrap_or(0) + 1);
            true
        }
        _ => {
            *v = json!("0");
            true
        }
    }
}

#[derive(Clone)]
struct Liar {
    object: Arc<Mutex<Object>>,
    lie: Arc<Mutex<Lie>>,
    second: Arc<Mutex<Vec<Record>>>,
    // the head last served
    served: Arc<Mutex<Option<SignedHead>>>,
}

impl Transport for Liar {
    fn call(&self, method: &str, path: &str, _: &[u8]) -> Result<Answer, String> {
        let lie = self.lie.lock().unwrap().clone();
        let Some(query) = path.strip_prefix("/v1/log?").filter(|_| method == "GET" && !matches!(lie, Lie::Away)) else {
            return Err("no answer".into());
        };
        let number = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)).unwrap().parse::<usize>().unwrap();
        let (from, limit) = (number("from="), number("limit="));
        let second = self.second.lock().unwrap();
        let mut log = match lie {
            Lie::Second => second.clone(),
            _ => true_log(&self.object.lock().unwrap()),
        };
        if let Lie::Short(by) = lie {
            log.truncate(log.len().saturating_sub(by as usize).max(1));
        }
        let head = match lie {
            Lie::Behind(by) => head_of(&log[..log.len().saturating_sub(by as usize).max(1)]),
            _ => head_of(&log),
        };
        let count = log.len();
        let mut page: Vec<Value> = log.iter().skip(from).take(limit).map(|r| serde_json::to_value(r).unwrap()).collect();
        let at = |i: u16| i as usize % page.len().max(1);
        match lie {
            Lie::Alter(r, f) if !page.is_empty() => {
                let (i, mut n) = (at(r), f as usize % 12);
                alter(&mut page[i], &mut n);
            }
            Lie::Drop(i) if !page.is_empty() => {
                page.remove(at(i));
            }
            Lie::Swap(a, b) if !page.is_empty() => {
                let (a, b) = (at(a), at(b));
                page.swap(a, b);
            }
            _ => {}
        }
        let signed = (!matches!(lie, Lie::Unsigned)).then_some(head);
        *self.served.lock().unwrap() = signed.clone();
        let body = json!({ "entries": page, "count": count, "signed": signed });
        Ok(Answer { status: 200, body: body.to_string().into_bytes() })
    }
}

struct Boxes(Arc<Mutex<Object>>);

impl commonty_accounts::users::LogCopy for Boxes {
    fn log_after(&self, from: u64) -> Option<(Vec<Record>, SignedHead)> {
        let log = true_log(&self.0.lock().unwrap());
        let head = head_of(&log);
        Some((log.into_iter().skip(from as usize).collect(), head))
    }
}

impl World {
    // the true log and then a device of david's added that the true log never
    // has: what a service signing two histories would serve
    fn second_history(&mut self) -> Vec<Record> {
        let david = &self.people[0];
        let (account, devices) = (david.account, david.devices.clone());
        let st = self.users.state().unwrap();
        let o = self.object.lock().unwrap();
        let mut stored = o.stored.clone();
        if let Some(by) = devices.into_iter().find(|d| listed(&st, &account, &public(*d))) {
            let new = key(u32::MAX - 2);
            let way = Way { key: Speaker::public(&new), kind: signin::DEVICE };
            let act = Act::SignIn(Step {
                account,
                by: public(by),
                seq: Users::next_signin_seq(&st, &account),
                change: Change::Add(way),
                proven: true,
                at: 0,
            });
            let mut signed = self.users.signed(&act, &key(by));
            signed.proof = Some(self.users.proof(&account, &way, &new));
            let mut s = cold_start(&stored);
            handle(&mut s, &mut stored, "POST", "/v1/batch", json!({ "entries": [signed] }).to_string().as_bytes(), o.now);
        }
        stored.iter().filter(|(k, _)| k.starts_with("e:")).map(|(_, v)| serde_json::from_str(v).unwrap()).collect()
    }
}

// Whatever a users service answers a device: it takes only records of a
// history the service wrote, never goes back or over to another from what it
// took, stays stopped once shown two, and reads to the newest again when
// answered truly
#[test]
fn a_lying_service_neither_turns_a_device_back_nor_feeds_it_what_was_not_written() {
    let cases = std::env::var("ACCOUNTS_WORLD_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let rng = proptest::test_runner::TestRng::deterministic_rng(config.rng_algorithm);
    let mut runner = TestRunner::new_with_rng(config, rng);
    // sequences in which the device was shown two histories and saw it
    let caught = AtomicUsize::new(0);
    let result = runner.run(&prop::collection::vec(watched(), 1..40), |ops| {
        let mut w = World::new();
        let liar = Liar { object: w.object.clone(), lie: Arc::new(Mutex::new(Lie::Honest)), second: Default::default(), served: Default::default() };
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let u = Users::new(Box::new(liar.clone()), public(FLEET), admins()).kept_at(dir.path().join("users-log.jsonl")).unwrap();
            u.set_names_key(Some(mail().names.verifying_key().to_bytes()));
            u
        };
        let mut device = open();
        let mut held: Vec<Record> = Vec::new();
        let (mut stopped, mut altered) = (false, false);
        // the boxes' copy is at hand, with its own head, until a restart
        let mut copied = false;
        for (n, step) in ops.iter().enumerate() {
            let fail = |why: String| TestCaseError::fail(format!("step {n} {step:?}: {why}"));
            match step {
                Watched::World(op) => {
                    w.run(op);
                    continue;
                }
                Watched::Reads(l) => {
                    if matches!(l, Lie::Second) && liar.second.lock().unwrap().is_empty() {
                        let second = w.second_history();
                        *liar.second.lock().unwrap() = second;
                    }
                    altered |= matches!(l, Lie::Alter(..));
                    *liar.lie.lock().unwrap() = l.clone();
                    *liar.served.lock().unwrap() = None;
                    let _ = device.state();
                    // the device checks a head it was given against its log,
                    // and takes nothing past it
                    if let Some(h) = liar.served.lock().unwrap().as_ref() {
                        let now = device.records();
                        if !copied && now.len() as u64 > h.count.max(held.len() as u64) {
                            return Err(fail(format!("took {} records under a head of {}", now.len(), h.count)));
                        }
                        if h.parts(&now) && device.forked().is_none() {
                            return Err(fail(format!("a head of {} its log parts from, and it went on", h.count)));
                        }
                    }
                }
                Watched::Restart => (device, copied) = (open(), false),
                Watched::Copy => {
                    copied = true;
                    device.set_copy(Arc::new(Boxes(w.object.clone())));
                    *liar.lie.lock().unwrap() = Lie::Away;
                    let _ = device.state();
                }
            }
            let now = device.records();
            if now.len() < held.len() || now[..held.len()] != held[..] {
                return Err(fail(format!("went back or over: held {}, holds {}", held.len(), now.len())));
            }
            let real = true_log(&w.object.lock().unwrap());
            let second = liar.second.lock().unwrap().clone();
            if let Some(i) = (0..now.len()).find(|&i| real.get(i) != Some(&now[i]) && second.get(i) != Some(&now[i])) {
                return Err(fail(format!("took record {i}, which no history holds: {:?}", now[i])));
            }
            if stopped && device.forked().is_none() {
                return Err(fail("forgot it was shown two histories".into()));
            }
            stopped = device.forked().is_some();
            if stopped && second.is_empty() && !altered {
                return Err(fail("accused a service that signed one history".into()));
            }
            held = now;
        }
        *liar.lie.lock().unwrap() = Lie::Honest;
        let read = device.state();
        let real = true_log(&w.object.lock().unwrap());
        let true_so_far = real.starts_with(&device.records()) && device.forked().is_none();
        if true_so_far && (read.is_err() || device.records() != real) {
            return Err(TestCaseError::fail(format!("answered truly, holds {} of {}: {:?}", device.records().len(), real.len(), read.err())));
        }
        caught.fetch_add(usize::from(device.forked().is_some()), Ordering::Relaxed);
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    let caught = caught.into_inner();
    assert!(caught >= 5, "two histories were seen in only {caught} sequences");
}

// ---- organisations, their access records and keys, and the join mailbox ----

#[derive(Clone, Debug)]
enum Shared {
    World(Op),
    // an organisation's name and its access record
    Found { who: u8, by: u8 },
    // a grant of one service to a person, or it taken back, by anyone
    Grant { org: u8, who: u8, by: u8, to: u8, app: u8 },
    Ungrant { org: u8, who: u8, by: u8, to: u8, app: u8 },
    // a new device's request or its answer waiting in the mailbox
    Put { id: u8, body: u8 },
    Take { id: u8 },
}

fn shared() -> impl Strategy<Value = Shared> {
    let (k, a) = (0..4u8, 0..2u8);
    let who = prop_oneof![3 => Just(0u8), 1 => 0..PEOPLE];
    prop_oneof![
        // (no days pass, as the client dates its requests by this machine's clock
        // and the Worker rightly refuses old ones; no answers lost, which the
        // first run has)
        6 => op()
            .prop_filter("neither", |o| !matches!(o, Op::DaysPass { .. } | Op::LoseNextAnswer))
            .prop_map(Shared::World),
        2 => (who.clone(), k.clone()).prop_map(|(who, by)| Shared::Found { who, by }),
        4 => (k.clone(), who.clone(), k.clone(), 0..PEOPLE, a.clone())
            .prop_map(|(org, who, by, to, app)| Shared::Grant { org, who, by, to, app }),
        3 => (k.clone(), who, k.clone(), 0..PEOPLE, a)
            .prop_map(|(org, who, by, to, app)| Shared::Ungrant { org, who, by, to, app }),
        2 => (0..3u8, any::<u8>()).prop_map(|(id, body)| Shared::Put { id, body }),
        2 => (0..3u8).prop_map(|id| Shared::Take { id }),
    ]
}

const APPS: [App; 2] = [App::Git, App::Photos];

struct Org {
    record: Key,
    founder: usize,
    granted: BTreeSet<(usize, usize)>,
    // the highest epoch seen of each service's keys
    epochs: [u64; 2],
}

impl World {
    // whether `k` of person `i` may still change anything
    fn may_act(&self, st: &commonty_accounts_worker::service::State, i: usize, k: u32) -> bool {
        let p = &self.people[i];
        let waiting = signin::find(&st.signin, &p.account)
            .is_some_and(|a| st.signin.accounts[a].pending.iter().any(|q| q.key == public(k)));
        !p.removed && !self.dead.contains(&(p.account, k)) && !waiting
    }

    // a device of person `i`'s that may, when the account is open
    fn open_device(&self, st: &commonty_accounts_worker::service::State, i: usize) -> Option<u32> {
        let p = &self.people[i];
        if !matches!(st.closed(&p.account), commonty_accounts_worker::closing::Status::Open) {
            return None;
        }
        p.devices.iter().copied().find(|d| listed(st, &p.account, &public(*d)) && self.may_act(st, i, *d))
    }

    // the access record as its founder reads it: who holds keys is who was
    // granted, and no epoch goes back
    fn check_org(&self, org: &mut Org) -> Result<(), String> {
        let st = self.users.state().unwrap();
        let i = org.founder;
        let Some(by) = self.open_device(&st, i) else { return Ok(()) };
        let (a, _) = self
            .users
            .access_state(&org.record, &self.people[i].account, &key(by))
            .map_err(|e| format!("LOCKED OUT of the organisation: {e}"))?;
        for (j, p) in self.people.iter().enumerate() {
            if j == i || p.removed {
                continue;
            }
            for (n, app) in APPS.iter().enumerate() {
                let has = keys_for(&a, &p.account).iter().any(|k| k.at == Where::Service(*app));
                let granted = org.granted.contains(&(j, n));
                if has != granted {
                    return Err(format!("WRONG ACCESS: person {j} {app:?}: granted {granted}, holds keys {has}"));
                }
            }
        }
        for (n, app) in APPS.iter().enumerate() {
            let epoch = a.keys.iter().find(|k| k.at == Where::Service(*app)).map_or(0, |k| k.epoch);
            if epoch < org.epochs[n] {
                return Err(format!("{app:?}'s keys went back from epoch {} to {epoch}", org.epochs[n]));
            }
            org.epochs[n] = epoch;
        }
        // a key removed or replaced reads nothing
        for (account, k) in self.dead.iter().filter(|(account, _)| *account == self.people[i].account) {
            if self.users.access_state(&org.record, account, &key(*k)).is_ok() {
                return Err(format!("WRONG ACCESS: key {k}, removed or replaced, reads the record"));
            }
        }
        Ok(())
    }
}

#[test]
fn organisations_give_keys_to_those_granted_and_the_mailbox_holds_one_message() {
    let cases = std::env::var("ACCOUNTS_WORLD_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let rng = proptest::test_runner::TestRng::deterministic_rng(config.rng_algorithm);
    let mut runner = TestRunner::new_with_rng(config, rng);
    // founded, granted, taken back, read from the mailbox
    let done: [AtomicUsize; 4] = Default::default();
    let did = |n: usize| done[n].fetch_add(1, Ordering::Relaxed);
    let result = runner.run(&prop::collection::vec(shared(), 1..40), |ops| {
        let mut w = World::new();
        assert!(w.run(&Op::Join) && w.run(&Op::Join), "two more people");
        let mut orgs: Vec<Org> = Vec::new();
        // the message waiting under each name
        let mut mail: BTreeMap<u8, u8> = BTreeMap::new();
        for (step, op) in ops.iter().enumerate() {
            let fail = |why: String| TestCaseError::fail(format!("step {step} {op:?}: {why}"));
            match *op {
                Shared::World(ref op) => {
                    w.run(op);
                    // what a removed member was granted is not theirs to check
                    for o in &mut orgs {
                        o.granted.retain(|(j, _)| !w.people[*j].removed);
                    }
                }
                Shared::Found { who, by } => {
                    let (i, by) = w.pick(who, by);
                    let st = w.users.state().unwrap();
                    let account = w.people[i].account;
                    let name = format!("org-{}", orgs.len() + 1);
                    if let Ok(org) = w.users.found(&account, &key(by), &name) {
                        if !w.may_act(&st, i, by) {
                            return Err(fail("WRONG ACCESS: founded by a key that may not".into()));
                        }
                        if let Ok(record) = w.users.access_create(&account, &key(by), &org, Record_::Work) {
                            orgs.push(Org { record, founder: i, granted: BTreeSet::new(), epochs: [0; 2] });
                            did(0);
                        }
                    }
                }
                Shared::Grant { org, who, by, to, app } | Shared::Ungrant { org, who, by, to, app } => {
                    if orgs.is_empty() {
                        continue;
                    }
                    let grant = matches!(op, Shared::Grant { .. });
                    let n = org as usize % orgs.len();
                    let (i, by) = w.pick(who, by);
                    // taking back: mostly one there is
                    let there = orgs[n].granted.iter().nth(to as usize % orgs[n].granted.len().max(1)).copied();
                    let (j, app) = match there.filter(|_| !grant) {
                        Some((j, app)) => (j, app as u8),
                        None => (w.pick(to, 0).0, app),
                    };
                    let st = w.users.state().unwrap();
                    let founder = orgs[n].founder;
                    let (account, target) = (w.people[i].account, w.people[j].account);
                    // the change's place, as its founder sees it
                    let Some(look) = w.open_device(&st, founder) else { continue };
                    let Ok((_, next)) = w.users.access_state(&orgs[n].record, &w.people[founder].account, &key(look)) else { continue };
                    let mut change = json!({ "do": if grant { "grant" } else { "ungrant" }, "who": {"person": hex::encode(target)}, "at": {"service": (["git", "photos"][app as usize])} });
                    if grant {
                        change["rung"] = json!("write");
                    }
                    if w.users.access_change(&orgs[n].record, next, &account, &key(by), &change).is_ok() {
                        // the founder; or anyone giving up their own grant
                        if (i != founder && (grant || i != j)) || !w.may_act(&st, i, by) {
                            return Err(fail("WRONG ACCESS: the record changed by a key that may not".into()));
                        }
                        let held = (j, app as usize);
                        if grant && j != founder {
                            orgs[n].granted.insert(held);
                            did(1);
                        } else if !grant && orgs[n].granted.remove(&held) {
                            // taken back: the service's keys move on
                            let before = orgs[n].epochs[app as usize];
                            w.check_org(&mut orgs[n]).map_err(fail)?;
                            if orgs[n].epochs[app as usize] <= before {
                                return Err(fail(format!("taken back, and the keys stay at epoch {before}")));
                            }
                            did(2);
                        }
                    }
                }
                Shared::Put { id, body } => {
                    if w.users.mailbox_put(&format!("{id:032x}"), &[body]).is_ok() {
                        if mail.contains_key(&id) {
                            return Err(fail("a waiting message was written over".into()));
                        }
                        mail.insert(id, body);
                    }
                }
                Shared::Take { id } => {
                    let got = w.users.mailbox_get(&format!("{id:032x}")).map_err(fail)?;
                    let want = mail.get(&id).map(|body| vec![*body]);
                    if got != want {
                        return Err(fail(format!("put {want:?}, read {got:?}")));
                    }
                    if got.is_some() {
                        did(3);
                    }
                }
            }
            for o in &mut orgs {
                w.check_org(o).map_err(fail)?;
            }
        }
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    let done: Vec<usize> = done.iter().map(|d| d.load(Ordering::Relaxed)).collect();
    eprintln!("founded, granted, taken back, read from the mailbox: {done:?}");
    assert!(done.iter().all(|d| *d >= 10), "a world where these hardly happen tests little of them: {done:?}");
}

// ---- the worst day: every device lost, or the recovery key ----

#[derive(Clone, Debug)]
struct Worst {
    before: Vec<Op>,
    who: u8,
    // under way at that moment: an organisation the person founded, a device
    // asked to be removed (by which of theirs, which), and a new recovery key
    // asked for by one of theirs
    organisation: bool,
    removal: Option<(u8, u8)>,
    hand_over: Option<u8>,
    // None: every device lost, the recovery key kept. Some: that device kept,
    // the recovery key lost
    kept: Option<u8>,
}

fn worst() -> impl Strategy<Value = Worst> {
    // the days pass in the recovery itself, and no answer is lost there
    let before = op().prop_filter("neither", |o| !matches!(o, Op::DaysPass { .. } | Op::LoseNextAnswer));
    let ways = (prop::option::of((0..4u8, 0..4u8)), prop::option::of(0..4u8), prop::option::of(0..4u8));
    (prop::collection::vec(before, 0..15), 0..PEOPLE, any::<bool>(), ways).prop_map(|(before, who, organisation, (removal, hand_over, kept))| {
        Worst { before, who, organisation, removal, hand_over, kept }
    })
}

impl World {
    // the account's devices listed now
    fn devices_in(&self, i: usize) -> Vec<u32> {
        let st = self.users.state().unwrap();
        let p = &self.people[i];
        p.devices.iter().copied().filter(|d| listed(&st, &p.account, &public(*d))).collect()
    }

    fn vouched(&self, i: usize, d: u32) -> bool {
        let st = self.users.state().unwrap();
        signin::find(&st.signin, &self.people[i].account).is_some_and(|a| st.signin.accounts[a].vouched.contains(&public(d)))
    }

    fn waiting(&self, i: usize, d: u32) -> bool {
        let st = self.users.state().unwrap();
        signin::find(&st.signin, &self.people[i].account).is_some_and(|a| st.signin.accounts[a].pending.iter().any(|q| q.key == public(d)))
    }

    // the Worker's clock comes up to this machine's: more than any wait
    fn wait_out(&self) {
        let mut o = self.object.lock().unwrap();
        o.now = o.now.max(machine_now());
    }

    // `by` removes `target`, asked first when the rules make it wait. The
    // recovery key asks once an hour, so each comes an hour on
    fn ask_out(&self, i: usize, by: u32, target: u32) -> Result<(), String> {
        self.object.lock().unwrap().now += 3600;
        self.users.remove_way(&self.people[i].account, &key(by), &public(target))
    }
}

#[derive(Debug, Default)]
struct Days {
    // days recovered from: by the recovery key, by a device; with a removal,
    // a hand-over and an organisation under way
    by: [usize; 5],
}

// One worst day: the person gets back in by the steps accounts.md gives, and
// nobody else does
fn one_day(day: &Worst, days: &mut Days) -> Result<(), String> {
    let mut w = World::starting(30 * 86_400);
    for op in &day.before {
        w.run(op);
        w.check();
    }
    let i = day.who as usize % w.people.len();
    let st = w.users.state().unwrap();
    let account = w.people[i].account;
    if w.people[i].removed || !matches!(st.closed(&account), commonty_accounts_worker::closing::Status::Open) {
        return Ok(());
    }
    // two vouched devices at least, so that one can ask of the other
    let root = w.people[i].root;
    let listed_now = w.devices_in(i);
    if !listed_now.iter().any(|d| w.vouched(i, *d)) {
        return Ok(());
    }
    let first = *listed_now.iter().find(|d| w.vouched(i, **d) && !w.waiting(i, **d)).unwrap_or(&listed_now[0]);
    let second = w.fresh();
    if w.users.add_way(&account, &key(first), &key(second), signin::DEVICE, None).is_ok() {
        w.people[i].devices.push(second);
    }

    let mut org = None;
    if day.organisation {
        let name = format!("org-of-{}", day.who);
        // one of the person's own, where their account may found now
        if let Ok(o) = w.users.found(&account, &key(root), &name) {
            if let Ok(record) = w.users.access_create(&account, &key(root), &o, Record_::Work) {
                org = Some(Org { record, founder: i, granted: BTreeSet::new(), epochs: [0; 2] });
            }
        }
    }
    let devices = w.devices_in(i);
    let which = |n: u8| devices[n as usize % devices.len()];
    let kept = day.kept.map(which);
    // (a removal under way of a device that is not the one kept)
    if let Some((by, target)) = day.removal {
        let (by, target) = (which(by), which(target));
        if by != target && Some(target) != kept {
            let _ = w.ask_out(i, by, target);
        }
    }
    let removal = devices.iter().any(|d| w.waiting(i, *d));
    if let Some(by) = day.hand_over {
        let new = w.fresh();
        let _ = w.users.ask_root(&account, &key(which(by)), &key(new));
    }
    let st = w.users.state().unwrap();
    let hand_over = signin::find(&st.signin, &account).is_some_and(|a| st.signin.accounts[a].root_ask.is_some());

    let new_root = w.fresh();
    let has = match kept {
        // every device lost
        None => {
            let new = w.fresh();
            w.users.add_way(&account, &key(root), &key(new), signin::DEVICE, None).map_err(|e| format!("LOCKED OUT: the recovery key adds no device: {e}"))?;
            w.people[i].devices.push(new);
            if hand_over {
                w.users.cancel_root(&account, &key(root)).map_err(|e| format!("the recovery key cannot call off a hand-over: {e}"))?;
            }
            // (those no device approved first: they go at once, and take the
            // removals they asked with them)
            let mut order = devices.clone();
            order.sort_by_key(|d| w.vouched(i, *d));
            for d in &order {
                if w.devices_in(i).contains(d) {
                    if let Err(e) = w.ask_out(i, root, *d) {
                        // unless the key asked for it already, and waits
                        if !w.waiting(i, *d) {
                            return Err(format!("LOCKED OUT: a lost device cannot be asked out: {e}"));
                        }
                    }
                }
            }
            // (two weeks, where the key asks again after a contest)
            w.object.lock().unwrap().now += 15 * 86_400;
            for d in &devices {
                if w.devices_in(i).contains(d) {
                    w.ask_out(i, root, *d).map_err(|e| format!("LOCKED OUT: a lost device cannot be removed after the wait: {e}"))?;
                }
            }
            // (the waits were all behind this machine's clock, which a new
            // recovery key and the organisation's requests are dated by)
            w.wait_out();
            let sent = w.users.rotate_root_signed(&account, &key(root), &key(new_root), &key(new)).and_then(|s| w.users.send_signed(&s));
            sent.map_err(|e| format!("LOCKED OUT: the recovery key is not replaced: {e}"))?;
            days.by[0] += 1;
            new
        }
        // the recovery key lost
        Some(me) => {
            if !w.vouched(i, me) {
                return Ok(());
            }
            // as the app does at every unlock: an ask by the recovery key or a
            // device it added is called off by this device's word
            if w.waiting(i, me) {
                let _ = w.users.contest(&account, &key(me));
                // (a day where one still waits is not covered here)
                if w.waiting(i, me) {
                    return Ok(());
                }
            }
            if hand_over {
                w.users.cancel_root(&account, &key(me)).map_err(|e| format!("a device cannot call off a hand-over: {e}"))?;
            }
            w.users.ask_root(&account, &key(me), &key(new_root)).map_err(|e| format!("LOCKED OUT: the device left cannot ask for a new recovery key: {e}"))?;
            w.wait_out();
            let sent = w.users.rotate_root_by_device(&account, &key(me), &key(new_root)).and_then(|s| w.users.send_signed(&s));
            sent.map_err(|e| format!("LOCKED OUT: the device left cannot replace the recovery key: {e}"))?;
            days.by[1] += 1;
            me
        }
    };
    w.dead.insert((account, root));
    w.people[i].root = new_root;
    days.by[2] += usize::from(removal);
    days.by[3] += usize::from(hand_over);

    // the organisation is theirs still, and they can change it
    if let Some(mut o) = org {
        w.check_org(&mut o)?;
        let (_, next) = w.users.access_state(&o.record, &account, &key(has)).map_err(|e| format!("LOCKED OUT of the organisation: {e}"))?;
        if let Some(target) = w.people.iter().find(|p| p.account != account && !p.removed && !p.guest).map(|p| p.account) {
            let change = json!({ "do": "grant", "who": {"person": hex::encode(target)}, "rung": "write", "at": {"service": "git"} });
            w.users.access_change(&o.record, next, &account, &key(has), &change).map_err(|e| format!("LOCKED OUT of the organisation: no grant: {e}"))?;
        }
        days.by[4] += 1;
    }

    // what is left of the lost ones goes (a new recovery key drops every ask,
    // so each is asked again)
    let lost: Vec<u32> = w.people[i].devices.iter().copied().filter(|d| *d != has && w.devices_in(i).contains(d)).collect();
    for d in &lost {
        if w.devices_in(i).contains(d) {
            w.ask_out(i, has, *d).map_err(|e| format!("a lost device cannot be asked out: {e}"))?;
        }
    }
    w.object.lock().unwrap().now += 15 * 86_400;
    for d in &lost {
        if w.devices_in(i).contains(d) {
            w.ask_out(i, has, *d).map_err(|e| format!("a lost device cannot be removed: {e}"))?;
        }
    }
    if w.devices_in(i) != [has] {
        return Err(format!("devices left: {:?}, not {has} alone", w.devices_in(i)));
    }

    // they are in: they add a device; nobody else's key does anything here
    let another = w.fresh();
    w.users.add_way(&account, &key(has), &key(another), signin::DEVICE, None).map_err(|e| format!("LOCKED OUT: no new device: {e}"))?;
    w.people[i].devices.push(another);
    let st = w.users.state().unwrap();
    let others: Vec<u32> = w.people.iter().filter(|p| p.account != account).flat_map(|p| p.devices.iter().copied().chain([p.root])).collect();
    for k in others {
        if w.lets_in(&st, &account, k).0 == 200 {
            return Err(format!("WRONG ACCESS: another person's key {k} adds devices"));
        }
    }
    // the dead stay dead, storage is told of the new root
    w.check();
    Ok(())
}

#[test]
fn on_the_worst_day_the_person_gets_back_in_and_nobody_else_does() {
    let cases = std::env::var("ACCOUNTS_WORLD_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let rng = proptest::test_runner::TestRng::deterministic_rng(config.rng_algorithm);
    let mut runner = TestRunner::new_with_rng(config, rng);
    let days = Mutex::new(Days::default());
    let result = runner.run(&worst(), |day| {
        let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one_day(&day, &mut days.lock().unwrap_or_else(|e| e.into_inner()))));
        checked
            .unwrap_or_else(|p| Err(p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()))
            .map_err(TestCaseError::fail)
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    let days = days.into_inner().unwrap_or_else(|e| e.into_inner()).by;
    eprintln!("recovered by the key, by a device, with a removal, a hand-over, an organisation: {days:?}");
    assert!(days.iter().all(|d| *d >= 20), "a kind of day that hardly happens is hardly tested: {days:?}");
}

// ---- the files kept on the device, damaged ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Damaged {
    Log,
    Side,
    // either, the other one once the app has restarted and read to the newest
    // since the last damage
    Mended,
}

#[derive(Clone, Debug)]
enum Kept {
    World(Op),
    // a file cut to this many 65536ths of its length (`side`: which, where
    // either may be)
    Cut(u16, bool),
    // one byte of it changed
    Flip(u16, u8, bool),
    // the boxes' copy of the log, so many records old, read
    Copy(u8),
    Restart,
    Away,
    // the service offers the log as it was so many records ago
    Older(u8),
    // the service as it should be again
    Back,
}

fn kept_op() -> impl Strategy<Value = Kept> {
    prop_oneof![
        6 => op().prop_map(Kept::World),
        2 => (any::<u16>(), any::<bool>()).prop_map(|(at, s)| Kept::Cut(at, s)),
        3 => (any::<u16>(), 1..=255u8, any::<bool>()).prop_map(|(at, x, s)| Kept::Flip(at, x, s)),
        1 => (0..6u8).prop_map(Kept::Copy),
        3 => Just(Kept::Restart),
        2 => Just(Kept::Away),
        2 => (1..6u8).prop_map(Kept::Older),
        2 => Just(Kept::Back),
    ]
}

// The client never decides by a state older than the newest it has accepted;
// and with the service working it gets to the newest, whatever a kept file has
// become
fn kept_files(damaged: Damaged) {
    let cases = std::env::var("ACCOUNTS_WORLD_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let rng = proptest::test_runner::TestRng::deterministic_rng(config.rng_algorithm);
    let mut runner = TestRunner::new_with_rng(config, rng);
    let steps = prop::collection::vec(kept_op(), 1..30);
    let result = runner.run(&steps, |ops| {
        let mut w = World::new();
        let mut newest = 0;
        // the file damaged and not yet mended, and whether restarted since
        let mut torn: Option<(bool, bool)> = None;
        for (n, op) in ops.iter().enumerate() {
            let mut op = op.clone();
            if damaged == Damaged::Mended {
                if let Kept::Cut(_, side) | Kept::Flip(_, _, side) = &mut op {
                    if let Some((held, _)) = torn {
                        *side = held;
                    }
                    torn = Some((*side, false));
                }
                if let (Kept::Restart, Some(t)) = (&op, &mut torn) {
                    t.1 = true;
                }
            }
            let op = &op;
            let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.kept_step(op, damaged, &mut newest)));
            let working = {
                let o = w.object.lock().unwrap();
                !o.away && o.older == 0
            };
            if working && torn.is_some_and(|t| t.1) {
                torn = None;
            }
            if let Err(p) = checked {
                let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()));
                return Err(TestCaseError::fail(format!("step {n} {op:?}: {}", why.unwrap_or_default())));
            }
        }
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
}

#[test]
fn a_damaged_log_neither_takes_the_client_back_nor_locks_it_out() {
    kept_files(Damaged::Log);
}

#[test]
fn a_damaged_head_neither_takes_the_client_back_nor_locks_it_out() {
    kept_files(Damaged::Side);
}

#[test]
fn damage_to_one_kept_file_after_the_other_was_mended_neither_takes_the_client_back() {
    kept_files(Damaged::Mended);
}

impl World {
    fn kept_step(&mut self, op: &Kept, damaged: Damaged, newest: &mut u64) {
        let working = |w: &World| {
            let o = w.object.lock().unwrap();
            !o.away && o.older == 0
        };
        let file = |side: bool| {
            let side = damaged == Damaged::Side || (damaged == Damaged::Mended && side);
            self.dir.path().join(if side { "users-log.jsonl.head" } else { "users-log.jsonl" })
        };
        let mut copy = None;
        match *op {
            // people act while the service answers
            Kept::World(ref op) => {
                if working(self) {
                    self.run(op);
                }
            }
            Kept::Cut(at, side) => {
                let mut bytes = std::fs::read(file(side)).unwrap_or_default();
                if !bytes.is_empty() {
                    bytes.truncate(bytes.len() * at as usize / 65536);
                    std::fs::write(file(side), bytes).unwrap();
                }
            }
            Kept::Flip(at, x, side) => {
                let mut bytes = std::fs::read(file(side)).unwrap_or_default();
                if !bytes.is_empty() {
                    let i = bytes.len() * at as usize / 65536;
                    bytes[i] ^= x;
                    std::fs::write(file(side), bytes).unwrap();
                }
            }
            Kept::Copy(by) => copy = Some(self.users.read_copy(&OldCopy(self.object.clone(), by.into()))),
            Kept::Restart => self.users = client(&self.object, &self.dir),
            Kept::Away => self.object.lock().unwrap().away = true,
            Kept::Older(by) => self.object.lock().unwrap().older = u64::from(by),
            Kept::Back => {
                let mut o = self.object.lock().unwrap();
                (o.away, o.older) = (false, 0);
            }
        }
        // a lost answer is for the next thing a person does
        let lose = std::mem::take(&mut self.object.lock().unwrap().lose_answer);
        if let Some(Ok(_)) = copy {
            let count = self.users.count();
            assert!(count >= *newest, "WENT BACK: decides by a copy, {count} records, having accepted {newest}");
            *newest = count;
        }
        let decided = self.users.state();
        let count = self.users.count();
        match decided {
            Ok(_) => {
                assert!(count >= *newest, "WENT BACK: decides by {count} records, having accepted {newest}");
                *newest = count;
            }
            Err(e) => assert!(!working(self), "LOCKED OUT with the service working: {e}"),
        }
        if working(self) {
            let s = self.object.lock().unwrap();
            let all = s.stored.keys().filter(|k| k.starts_with("e:")).count();
            drop(s);
            assert!(count >= all as u64, "behind a working service: {count} of {all}");
        }
        self.object.lock().unwrap().lose_answer = lose;
    }
}

// the boxes' copy of the log, as it was so many records ago
struct OldCopy(Arc<Mutex<Object>>, usize);

impl commonty_accounts::users::LogCopy for OldCopy {
    fn log_after(&self, from: u64) -> Option<(Vec<Record>, SignedHead)> {
        let log = true_log(&self.0.lock().unwrap());
        let count = log.len().saturating_sub(self.1).max(1);
        let head = head_of(&log[..count]);
        Some((log[..count].iter().skip(from as usize).cloned().collect(), head))
    }
}

// ---- a log written once, read by every later version ----

// Every kind of step the world takes, in one fixed order
fn script() -> Vec<Op> {
    use Op::*;
    vec![
        Join,
        Join,
        Join,
        AddDevice { who: 1, by: 1 },
        AddDevice { who: 1, by: 0 },
        RemoveDevice { who: 1, by: 1, target: 1 },
        // by the recovery key: waits, then happens
        RemoveDevice { who: 1, by: 0, target: 0 },
        Contest { who: 1, by: 2 },
        AddDevice { who: 2, by: 1 },
        ReplaceRecoveryKey { who: 2, witness: 0 },
        AskRecoveryKey { who: 0, by: 0 },
        DaysPass { days: 8 },
        AddDevice { who: 0, by: 1 },
        FinishAsk { who: 0 },
        Guest { inviter: 1 },
        RemoveMember { who: 2 },
        CloseAccount { who: 2 },
        Restore { who: 2, by: 0 },
        CloseAccount { who: 1 },
        DaysPass { days: 95 },
        AddDevice { who: 0, by: 1 },
    ]
}

// what a log says of each account: what a later version must still say
fn accounts_of(st: &commonty_accounts_worker::service::State) -> Value {
    let mut out: Vec<Value> = st
        .signin
        .accounts
        .iter()
        .map(|w| {
            json!({
                "name": st.username(&w.account),
                "member": commonty_accounts_core::log::is_member(&st.names, &w.account),
                "root": hex::encode(w.root),
                "storage": hex::encode(w.storage),
                "ways": w.ways.iter().map(|y| hex::encode(y.key)).collect::<Vec<_>>(),
            })
        })
        .collect();
    out.sort_by_key(|v| v.to_string());
    Value::Array(out)
}

// A log as this version writes it, kept in tests/logs/. A rule changed so
// that it no longer replays, or replays to other accounts, would lock out or
// let in people of a fleet that exists. At each release that changes the
// records, add its log, and keep the old ones:
// ACCOUNTS_WORLD_LOG=core/accounts/client/tests/logs/<version>.json
#[test]
fn every_kept_log_replays_to_the_same_accounts() {
    if let Some(path) = std::env::var_os("ACCOUNTS_WORLD_LOG") {
        let mut w = World::new();
        for op in script() {
            // ReplaceRecoveryKey after days passed needs a record of today
            assert!(w.run(&op), "the script's step was refused: {op:?}");
            w.check();
        }
        let st = w.users.state().unwrap();
        let kept = json!({ "records": w.users.records(), "accounts": accounts_of(&st) });
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(path);
        std::fs::write(path, serde_json::to_string_pretty(&kept).unwrap() + "\n").unwrap();
    }
    let logs: &[(&str, &str)] = &[("2026-12", include_str!("logs/2026-12.json"))];
    for (version, text) in logs {
        let kept: Value = serde_json::from_str(text).unwrap();
        let records: Vec<Record> = serde_json::from_value(kept["records"].clone()).unwrap();
        let st = check_log(public(FLEET), &admins(), &records)
            .unwrap_or_else(|f| panic!("the log of {version} no longer replays: {}", f.message()));
        assert_eq!(accounts_of(&st), kept["accounts"], "the log of {version}");
    }
}

// ---- limits, across cold starts ----

// The Worker sleeps between requests whenever Cloudflare likes: a count, a
// hold or a mailbox that lived only in memory would be no limit at all
#[test]
fn a_cold_start_forgets_no_limit() {
    let mut w = World::new();
    let sleep = |w: &World| w.object.lock().unwrap().service = None;
    let pass = |w: &World, secs: u64| w.object.lock().unwrap().now += secs;
    let (account, device) = (w.people[0].account, w.people[0].devices[0]);

    // a password: five guesses (registering it spends one), then locked for
    // an hour
    let pw = "violet-tractor-unwinds-slowly-41";
    let (upload, cid, secret) = w.users.password_register(&account, &key(device), pw).unwrap();
    let way = SigningKey::from_bytes(&secret);
    w.users.add_way(&account, &key(device), &way, signin::PASSWORD, Some((&upload, &cid))).unwrap();
    for guess in 0..4 {
        sleep(&w);
        let why = w.users.password_login("person-1", "not the password at all").unwrap_err();
        assert!(why.contains("wrong password"), "guess {guess}: {why}");
    }
    sleep(&w);
    let locked = w.users.password_login("person-1", pw).unwrap_err();
    assert!(!locked.contains("wrong password"), "a sixth try was counted and answered: {locked}");
    pass(&w, 3601);
    sleep(&w);
    assert_eq!(w.users.password_login("person-1", pw).expect("after the hour, the right one").0, account);

    // a held name stays one invite's for 30 minutes
    let (first, second) = (w.fresh(), w.fresh());
    for invite in [first, second] {
        w.users.invite(&account, &key(device), &public(invite), None, None).unwrap();
    }
    w.users.hold(&key(first), "quill").unwrap();
    sleep(&w);
    assert!(w.users.hold(&key(second), "quill").is_err(), "a held name was held again");
    pass(&w, 30 * 60 + 1);
    sleep(&w);
    w.users.hold(&key(second), "quill").expect("the hold ran out");

    // a join request is written once, and gone after 15 minutes
    let id = "0".repeat(32);
    w.users.mailbox_put(&id, b"cmVxdWVzdA==").unwrap();
    sleep(&w);
    assert!(w.users.mailbox_put(&id, b"b3RoZXI=").is_err(), "a join request was written over");
    assert!(w.users.mailbox_get(&id).unwrap().is_some());
    pass(&w, 15 * 60 + 1);
    sleep(&w);
    assert!(w.users.mailbox_get(&id).unwrap().is_none(), "a join request outlived its 15 minutes");
}

// ---- anyone can send the Worker anything ----

// every route the Worker has, as it is asked; now and then another way
const POSTS: &[&str] = &[
    "batch", "hold", "is-this-you", "password/register", "password/login", "password/finish", "email", "invites",
    "tmdb", "mail-key", "git/number", "git/visibility", "git/visibility/read", "git/visibility/migrated", "guests",
    "guests/read", "access", "access/mine", "access/read", "content/get", "content/put", "mls/behind", "claim",
    "add-way", "remove-way", "rotate-root", "remove-member",
];
const GETS: &[&str] = &[
    "info", "log", "removed", "roots", "policies", "is-this-you", "git/number/ff", "mail-key/ff",
    "mailbox/00000000000000000000000000000000",
];
const MAILBOX: &str = "mailbox/00000000000000000000000000000000";

fn route() -> impl Strategy<Value = (&'static str, &'static str)> {
    prop_oneof![
        16 => prop::sample::select(POSTS).prop_map(|r| ("POST", r)),
        3 => prop::sample::select(GETS).prop_map(|r| ("GET", r)),
        1 => prop::sample::select(&["PUT", "GET", "DELETE"][..]).prop_map(|m| (m, MAILBOX)),
        1 => (prop::sample::select(&["POST", "PUT", "GET", "DELETE"][..]), prop::sample::select(&["nothing", "batch", "git/number/x"][..])),
    ]
}

// a value of the kinds the routes' fields hold, and some they do not
fn value() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<u64>().prop_map(|n| json!(n)),
        Just(json!(u64::MAX)),
        any::<i64>().prop_map(|n| json!(n)),
        ".{0,70}".prop_map(|s| json!(s)),
        "[0-9a-f]{0,3}".prop_map(|s| json!(s)),
        any::<u8>().prop_map(|b| json!(hex::encode([b; 32]))),
        any::<u8>().prop_map(|b| json!(hex::encode([b; 64]))),
        (0..8u32).prop_map(|n| json!(hex::encode(public(n)))),
        Just(json!("person-1")),
        Just(json!([])),
        Just(json!({})),
    ]
}

#[derive(Clone, Debug)]
enum Sent {
    Bytes(Vec<u8>),
    Fields(Vec<(&'static str, Value)>),
    // a batch from the log's making, a field of its first entry replaced (or,
    // `one`, that entry alone at its own route)
    Altered { which: u16, field: &'static str, value: Value, one: bool },
}

const FIELDS: &[&str] = &[
    "account", "by", "name", "invite", "request", "response", "id", "finalization", "signature", "at", "seq",
    "email", "entries", "key", "action", "signer", "gen", "record", "from", "proof", "root", "root_proof", "ssh",
    "policy_time", "password", "password_cid", "code", "repo", "meta", "public", "op", "hash",
];

fn field() -> impl Strategy<Value = &'static str> {
    prop::sample::select(FIELDS)
}

fn altered_entry(one: bool) -> impl Strategy<Value = Sent> {
    (any::<u16>(), field(), value()).prop_map(move |(which, field, value)| Sent::Altered { which, field, value, one })
}

// a request: method, route and body
fn request() -> impl Strategy<Value = (&'static str, &'static str, Sent)> {
    let sent = prop_oneof![
        1 => prop::collection::vec(any::<u8>(), 0..200).prop_map(Sent::Bytes),
        3 => prop::collection::vec((field(), value()), 0..10).prop_map(Sent::Fields),
        1 => altered_entry(false),
    ];
    prop_oneof![
        3 => altered_entry(false).prop_map(|s| ("POST", "batch", s)),
        1 => altered_entry(true).prop_map(|s| ("POST", "", s)),
        5 => (route(), sent).prop_map(|((method, route), s)| (method, route, s)),
    ]
}

#[test]
fn whatever_is_sent_nothing_breaks_and_a_refusal_changes_nothing() {
    let mut w = World::new();
    for op in script().into_iter().take(10) {
        assert!(w.run(&op), "{op:?}");
    }
    let (stored, batches, now) = {
        let o = w.object.lock().unwrap();
        (o.stored.clone(), o.sent.iter().map(|(b, _)| b.clone()).collect::<Vec<_>>(), o.now)
    };
    let config = Config { cases: 3000, failure_persistence: None, ..Config::default() };
    let rng = proptest::test_runner::TestRng::deterministic_rng(config.rng_algorithm);
    let service = std::cell::RefCell::new(cold_start(&stored));
    // requests well formed enough to be refused by a rule
    let ruled = AtomicUsize::new(0);
    let result = TestRunner::new_with_rng(config, rng).run(&request(), |(method, route, sent)| {
        let mut path = format!("/v1/{route}");
        let body = match sent {
            Sent::Bytes(b) => b,
            Sent::Fields(f) => serde_json::to_vec(&f.into_iter().collect::<BTreeMap<_, _>>()).unwrap(),
            Sent::Altered { which, field, value, one } => {
                let mut v: Value = serde_json::from_slice(&batches[which as usize % batches.len()]).unwrap();
                v["entries"][0][field] = value;
                if one {
                    let entry = v["entries"][0].take();
                    path = format!("/v1/{}", entry["action"].as_str().unwrap_or("batch"));
                    v = entry;
                }
                v.to_string().into_bytes()
            }
        };
        let mut rows = stored.clone();
        let a = handle(&mut service.borrow_mut(), &mut rows, method, &path, &body, now);
        let why = String::from_utf8_lossy(&a.body);
        if why.contains("refused: ") {
            ruled.fetch_add(1, Ordering::Relaxed);
        }
        prop_assert!(a.status < 500 || a.status == 503, "{method} {path}: {} {why}", a.status);
        if a.status >= 400 {
            // the password service's own setup is stored whatever the outcome
            rows.remove("s:opaque");
            let changed: Vec<&String> = rows
                .iter()
                .filter(|(k, v)| stored.get(*k) != Some(v))
                .map(|(k, _)| k)
                .chain(stored.keys().filter(|k| !rows.contains_key(*k)))
                .collect();
            prop_assert!(changed.is_empty(), "{method} {path}: refused ({why}), and stored {changed:?}");
        } else {
            // taken (a read, a mailbox): the next request starts over
            *service.borrow_mut() = cold_start(&stored);
        }
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    let ruled = ruled.into_inner();
    assert!(ruled >= 500, "only {ruled} requests reached a rule: the rest stop at their shape");
    // nothing sent above got into the log, and the Worker it reached is whole
    assert_eq!(service.borrow().len(), cold_start(&stored).len());
}
