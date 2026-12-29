use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use commonty_accounts_core::guess::FREE_GUESSES;
use commonty_accounts_core::hold::HOLD_SECS;
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::{Change, Step, Way, DEVICE, PASSWORD, SECURITY_KEY};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::password;
use commonty_accounts_worker::service::{check_log, record_key, Reply, Service, MAILBOX_SECS};
use commonty_accounts_worker::wire::{
    chain, hold_bytes, request, root_bytes, rotate_bytes, signed_bytes, way_bytes, Act, Record, Sig, Signed,
    SSH_NAMESPACE,
};
use ed25519_dalek::{Signer, SigningKey};
use proptest::prelude::*;
use rand_core::OsRng;
use serde_json::{json, Value};
use std::collections::BTreeMap;

// key 1 is an invite's: the key the code `code()` gives
fn signing(i: u8) -> SigningKey {
    if i == 1 {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(commonty_accounts_worker::wire::INVITE_KEY_DOMAIN);
        h.update(INVITE_SECRET);
        return SigningKey::from_bytes(&h.finalize().into());
    }
    SigningKey::from_bytes(&[i + 1; 32])
}

const INVITE_SECRET: [u8; 16] = [0x5a; 16];

// the invite's code, as commonty-accounts' codes::invite_code writes it
fn code() -> String {
    use sha2::{Digest, Sha256};
    const A: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut b = INVITE_SECRET.to_vec();
    b.push(Sha256::digest(INVITE_SECRET)[0]);
    let (mut acc, mut bits, mut out) = (0u32, 0, String::new());
    for x in b {
        acc = (acc << 8) | x as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(A[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(A[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out.as_bytes().chunks(5).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
}

fn public(i: u8) -> Key {
    signing(i).verifying_key().to_bytes()
}

// the first account's key: invited by the admin key, so the fleet's owner
const OWNER: u8 = 0;
// the fleet's key: no one's, named in every signature
const FLEET: u8 = 200;

fn fleet() -> Key {
    public(FLEET)
}

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

// fleet.json's adminKeys
fn admins() -> Vec<String> {
    vec![admin().public_key().to_openssh().unwrap()]
}

// a record about the fleet's key, signed by an admin SSH key
fn by_admin(k: &ssh_key::PrivateKey, act: &Act) -> Signed {
    use ssh_key::{HashAlg, SshSig};
    let msg = signed_bytes(&fleet(), act, &fleet());
    let sig = SshSig::sign(k, SSH_NAMESPACE, HashAlg::Sha512, &msg).unwrap();
    request(act, &fleet(), &Sig::Ssh(sig.to_pem(ssh_key::LineEnding::LF).unwrap()))
}

fn fleet_act(seq: u64, action: Action) -> Act {
    Act::Names(Entry {
        signer: fleet(),
        seq,
        action,
        at: 0,
    })
}

// `commonty account first-invite`: the admin key invites key `i`
fn first_invite(i: u8) -> Signed {
    by_admin(&admin(), &fleet_act(1, Action::Invite(public(i))))
}

fn name(s: &str) -> Name {
    Name::new(s.as_bytes()).unwrap()
}

fn names_act(signer: u8, seq: u64, action: Action) -> Act {
    Act::Names(Entry {
        signer: public(signer),
        seq,
        action,
        at: 0,
    })
}

// a record signed by `by` (a test key index) about `act`
fn signed(act: &Act, by: u8) -> Signed {
    let sig = signing(by)
        .sign(&signed_bytes(&fleet(), act, &public(by)))
        .to_bytes();
    request(act, &public(by), &Sig::Ed(sig))
}

fn way_proof(account: Key, w: &Way, by: u8) -> String {
    hex::encode(signing(by).sign(&way_bytes(&fleet(), &account, w)).to_bytes())
}

fn register(account: u8, seq: u64, root: u8, device: u8) -> Signed {
    let w = Way {
        key: public(device),
        kind: DEVICE,
    };
    let act = Act::SignIn(Step {
        account: public(account),
        by: public(account),
        seq,
        change: Change::Register(public(root), w),
        proven: true,
        at: 0,
    });
    let mut s = signed(&act, account);
    s.proof = Some(way_proof(public(account), &w, device));
    if root != account {
        s.root_proof = Some(hex::encode(
            signing(root)
                .sign(&root_bytes(&fleet(), &public(account), &public(root)))
                .to_bytes(),
        ));
    }
    s
}

fn add_way(account: u8, by: u8, seq: u64, key: u8, kind: u8) -> Signed {
    let w = Way {
        key: public(key),
        kind,
    };
    let act = Act::SignIn(Step {
        account: public(account),
        by: public(by),
        seq,
        change: Change::Add(w),
        proven: true,
        at: 0,
    });
    let mut s = signed(&act, by);
    s.proof = Some(way_proof(public(account), &w, key));
    s
}

fn remove_way(account: u8, by: u8, seq: u64, key: u8) -> Signed {
    let act = Act::SignIn(Step {
        account: public(account),
        by: public(by),
        seq,
        change: Change::Remove(public(key)),
        proven: true,
        at: 0,
    });
    signed(&act, by)
}

// a vouched device revoked by another: asked, then done by the same a day later
fn revoke(w: &mut World, account: u8, by: u8, seq: u64, key: u8) {
    w.one(remove_way(account, by, seq, key)).unwrap();
    w.now += commonty_accounts_core::signin::DAY;
    w.one(remove_way(account, by, seq + 1, key)).unwrap();
}

// the object's storage, as the glue keeps it
#[derive(Default)]
struct Store(BTreeMap<String, String>);

struct World {
    s: Service,
    store: Store,
    now: u64,
}

impl World {
    fn new() -> World {
        World::with_admins(admins())
    }

    fn with_admins(admins: Vec<String>) -> World {
        let s = Service::new(fleet(), admins);
        World {
            s,
            store: Store::default(),
            now: 1000,
        }
    }

    fn call(&mut self, method: &str, path: &str, _auth: Option<&str>, body: &[u8]) -> Reply {
        // as the object does: expiries first, stored on their own
        let e = self.s.expire_due(self.now);
        self.keep(&e);
        let r = self.s.handle(method, path, None, body, self.now, &mut OsRng);
        for (k, v) in &r.writes.put {
            self.store.0.insert(k.clone(), v.clone());
        }
        for k in &r.writes.delete {
            self.store.0.remove(k);
        }
        for p in &r.writes.delete_prefix {
            self.store.0.retain(|k, _| !k.starts_with(p.as_str()));
        }
        r
    }

    // exactly as glue.rs's fetch: expiries stored first; an answer that asks
    // for reads is dropped and asked again; only the last answer's writes
    // are stored
    fn glue(&mut self, method: &str, path: &str, body: &[u8]) -> (Reply, usize) {
        let e = self.s.expire_due(self.now);
        self.keep(&e);
        let mut asked = 0;
        loop {
            let r = self.s.handle(method, path, None, body, self.now, &mut OsRng);
            if r.need.is_empty() || asked >= commonty_accounts_worker::service::MOST_ASKS {
                self.keep(&r.writes);
                return (r, asked);
            }
            asked += 1;
            for k in &r.need {
                let v = self.store.0.get(k).cloned();
                self.s.supply(k, v);
            }
        }
    }

    fn keep(&mut self, w: &commonty_accounts_worker::service::Writes) {
        for (k, v) in &w.put {
            self.store.0.insert(k.clone(), v.clone());
        }
        for k in &w.delete {
            self.store.0.remove(k);
        }
        for p in &w.delete_prefix {
            self.store.0.retain(|k, _| !k.starts_with(p.as_str()));
        }
    }

    fn post(&mut self, path: &str, body: Value) -> Result<Value, (u16, String)> {
        let r = self.call("POST", path, None, body.to_string().as_bytes());
        if r.status == 200 {
            Ok(serde_json::from_str(&r.body).unwrap_or(Value::Null))
        } else {
            Err((r.status, r.body))
        }
    }

    fn one(&mut self, s: Signed) -> Result<Value, (u16, String)> {
        let path = format!("/v1/{}", s.action);
        self.post(&path, serde_json::to_value(s).unwrap())
    }

    fn batch(&mut self, entries: Vec<Signed>, extra: Value) -> Result<Value, (u16, String)> {
        let mut b = json!({ "entries": entries });
        if let Value::Object(m) = extra {
            for (k, v) in m {
                b[k] = v;
            }
        }
        self.post("/v1/batch", b)
    }

    fn hold(&mut self, invite: u8, n: &str) -> Result<Value, (u16, String)> {
        let sig = signing(invite).sign(&hold_bytes(&fleet(), &public(invite), n.as_bytes()));
        self.post(
            "/v1/hold",
            json!({ "invite": hex::encode(public(invite)), "name": n,
                    "signature": hex::encode(sig.to_bytes()) }),
        )
    }

    fn records(&self) -> Vec<Record> {
        self.s.records().to_vec()
    }

    fn restarted(&self) -> Service {
        let stored = self
            .store
            .0
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Service::restore(fleet(), vec![], stored).unwrap()
    }
}

fn refused(r: Result<Value, (u16, String)>, why: &str) {
    match r {
        Err((_, body)) => assert!(body.contains(why), "{body} is not {why}"),
        Ok(v) => panic!("taken, not refused with {why}: {v}"),
    }
}

// the first invite, by the admin key; its key claims, so owns the fleet, and
// signs itself in with one device
fn owner_in(w: &mut World) {
    w.one(first_invite(OWNER)).unwrap();
    w.one(signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER))
        .unwrap();
    // here the account's key is its own root
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
}

#[test]
fn signed_requests_build_a_checkable_log_that_restarts() {
    let mut w = World::new();
    owner_in(&mut w);
    // the owner's devices speak for it now
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(1))), 50))
        .unwrap();
    w.one(signed(&names_act(OWNER, 3, Action::Invite(public(2))), OWNER))
        .unwrap();
    w.one(signed(&names_act(1, 1, Action::Claim(name("ann"))), 1))
        .unwrap();
    refused(
        w.one(signed(&names_act(3, 1, Action::Claim(name("bob"))), 3)),
        "NotInvited",
    );
    w.one(signed(&names_act(1, 2, Action::Rename(name("anna"))), 1))
        .unwrap();
    assert_eq!(w.s.len(), 7);

    let records = w.records();
    let st = check_log(fleet(), &admins(), &records).unwrap();
    assert_eq!(st.names.accounts.len(), 2);
    assert_eq!(st.signin.accounts.len(), 1);

    // the object restarts from what it stored and carries on
    let mut again = w.restarted();
    assert_eq!(again.head(), w.s.head());
    let r = again.handle("POST", "/v1/claim", None,
        serde_json::to_string(&signed(&names_act(2, 1, Action::Claim(name("bob"))), 2))
            .unwrap()
            .as_bytes(),
        2000,
        &mut OsRng,
    );
    assert_eq!(r.status, 200, "{}", r.body);

    // a Worker that rewrites, drops or reorders records is caught by clients
    let mut tampered = records.clone();
    tampered[3].signed.key = Some(hex::encode(public(7)));
    assert!(check_log(fleet(), &admins(), &tampered).is_err());
    let mut retimed = records.clone();
    retimed[4].at += 1;
    assert!(check_log(fleet(), &admins(), &retimed).is_err());
    let mut dropped = records.clone();
    dropped.remove(2);
    assert!(check_log(fleet(), &admins(), &dropped).is_err());
    let mut swapped = records.clone();
    swapped.swap(4, 5);
    assert!(check_log(fleet(), &admins(), &swapped).is_err());
    assert!(check_log(public(9), &admins(), &records).is_err());
}

// the record an older Worker took, chained on as it would have
fn older_record(w: &World, act: &Act, by: u8) -> Record {
    let index = w.s.len();
    let bytes = signed_bytes(&fleet(), act, &public(by));
    let head = chain(&w.s.head(), index, w.now, &bytes, &signing(by).sign(&bytes).to_bytes());
    Record { index, at: w.now, signed: signed(act, by), hash: hex::encode(head) }
}

// A name claimed before the rule grew (before log::RULE_CUTOVER) still
// replays, for clients and for the Worker restarting; a new claim of it is
// refused, and so is one a Worker slips in after the cutover
#[test]
fn a_name_refused_now_still_replays() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    for n in ["c0mmonty", "notices", "badminton"] {
        assert!(Name::new(n.as_bytes()).is_none(), "{n}");
        let act = names_act(OWNER, 1, Action::Claim(Name::stored(n.as_bytes()).unwrap()));
        refused(w.one(signed(&act, OWNER)), "BadName");
        refused(w.hold(OWNER, n), "Name");
    }
    let act = names_act(OWNER, 1, Action::Claim(Name::stored(b"c0mmonty").unwrap()));
    let r = older_record(&w, &act, OWNER);
    assert_eq!(r.index, 1);
    let mut records = w.records();
    records.push(r.clone());
    let st = check_log(fleet(), &admins(), &records).unwrap();
    assert_eq!(st.account_named("c0mmonty"), Some(public(OWNER)));
    w.store.0.insert(record_key(r.index), serde_json::to_string(&r).unwrap());
    let mut w = World { s: w.restarted(), store: w.store, now: w.now };
    assert_eq!(w.s.state().username(&public(OWNER)).as_deref(), Some("c0mmonty"));

    // after the cutover a stem name never replays, whoever wrote it
    w.one(register(OWNER, 2, OWNER, 50)).unwrap();
    w.one(signed(&names_act(OWNER, 3, Action::Invite(public(1))), OWNER)).unwrap();
    let act = names_act(1, 1, Action::Claim(Name::stored(b"adm1n").unwrap()));
    refused(w.one(signed(&act, 1)), "BadName");
    let r = older_record(&w, &act, 1);
    assert!(r.index >= 3);
    let mut records = w.records();
    records.push(r.clone());
    assert!(check_log(fleet(), &admins(), &records).is_err());
    w.store.0.insert(record_key(r.index), serde_json::to_string(&r).unwrap());
    let stored = w.store.0.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert!(Service::restore(fleet(), vec![], stored).is_err());
}

#[test]
fn replays_and_forgeries_are_refused() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    let claim = signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER);
    w.one(claim.clone()).unwrap();
    refused(w.one(claim), "Replayed");
    // signed by someone else than it says
    let act = names_act(OWNER, 2, Action::Invite(public(3)));
    let sig = signing(3).sign(&signed_bytes(&fleet(), &act, &public(OWNER))).to_bytes();
    refused(w.one(request(&act, &public(OWNER), &Sig::Ed(sig))), "bad signature");
    // sent to the wrong endpoint
    let invite = signed(&act, OWNER);
    refused(
        w.post("/v1/propose-admin", serde_json::to_value(&invite).unwrap()),
        "malformed",
    );
    // an unchecked name never gets in
    let bad = json!({"action":"claim","signer":"00","seq":1,"name":"Admin/../x","signature":"00"});
    refused(w.post("/v1/claim", bad), "malformed");
    assert_eq!(w.s.len(), 2);
}

#[test]
fn a_held_name_waits_for_its_invite_and_the_invite_key_dies_at_sign_up() {
    let mut w = World::new();
    owner_in(&mut w);
    // the admin invites, with the address the invite email goes to
    w.batch(
        vec![signed(&names_act(OWNER, 2, Action::Invite(public(1))), 50)],
        json!({ "email": "ann@example.org", "code": code() }),
    )
    .unwrap();
    w.one(signed(&names_act(OWNER, 3, Action::Invite(public(2))), 50))
        .unwrap();
    let held = w.hold(1, "ann").unwrap();
    assert_eq!(held["until"], w.now + HOLD_SECS);
    refused(w.hold(2, "ann"), "HeldByOther");
    refused(
        w.one(signed(&names_act(2, 1, Action::Claim(name("ann"))), 2)),
        "HeldByOther",
    );
    refused(w.hold(9, "zed"), "NotInvited");
    // nor by renaming into it
    refused(
        w.one(signed(&names_act(OWNER, 4, Action::Rename(name("ann"))), 50)),
        "HeldByOther",
    );
    // nothing about the hold is in the log
    assert_eq!(w.s.len(), 5);
    assert!(!w.store.0.keys().any(|k| k.starts_with("e:") && w.store.0[k].contains("ann")));

    // the restarted object still holds it
    let again = w.restarted();
    assert_eq!(again.holds().len(), 1);

    // sign-up: the claim and the ways in, at once
    let joined = w
        .batch(
            vec![
                signed(&names_act(1, 1, Action::Claim(name("ann"))), 1),
                register(1, 1, 60, 61),
            ],
            json!({}),
        )
        .unwrap();
    assert_eq!(joined["entries"].as_array().unwrap().len(), 2);
    assert!(w.s.holds().is_empty(), "the hold goes with the claim");
    // the emailed invite key no longer speaks; the device and recovery key do
    refused(
        w.one(signed(&names_act(1, 2, Action::Heartbeat), 1)),
        "NotSpeaker",
    );
    w.now += 86400;
    w.one(signed(&names_act(1, 2, Action::Heartbeat), 61))
        .unwrap();

    // a second device: added by the first, and the mail side hears of it
    w.one(add_way(1, 61, 2, 62, DEVICE)).unwrap();
    let events = w.s.outbox();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event, "invite-created");
    assert_eq!(events[0].to, "ann@example.org");
    assert_eq!(events[0].code, Some(code()));
    assert_eq!(events[1].event, "device-added");
    assert_eq!(events[1].username.as_deref(), Some("ann"));
    assert_eq!(events[1].way.as_deref(), Some("device"));
    // addresses and codes are never in the log
    let log = serde_json::to_string(&w.records()).unwrap();
    assert!(!log.contains("ann@example.org") && !log.contains(&code()));
    assert!(check_log(fleet(), &admins(), &w.records()).is_ok());
}

#[test]
fn a_hold_ends_at_thirty_minutes() {
    let mut w = World::new();
    owner_in(&mut w);
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(1))), 50))
        .unwrap();
    w.one(signed(&names_act(OWNER, 3, Action::Invite(public(2))), 50))
        .unwrap();
    w.hold(1, "ann").unwrap();
    w.now += HOLD_SECS - 1;
    refused(w.hold(2, "ann"), "HeldByOther");
    // holding again does not extend it
    w.hold(1, "ann").unwrap();
    w.now += 1;
    w.hold(2, "ann").unwrap();
    refused(
        w.one(signed(&names_act(1, 1, Action::Claim(name("ann"))), 1)),
        "HeldByOther",
    );
}

#[test]
fn a_revoked_device_is_refused_by_the_worker() {
    let mut w = World::new();
    owner_in(&mut w);
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    revoke(&mut w, OWNER, 50, 3, 51);
    w.now += 86400;
    refused(
        w.one(signed(&names_act(OWNER, 2, Action::Heartbeat), 51)),
        "NotSpeaker",
    );
    refused(w.one(add_way(OWNER, 51, 5, 52, DEVICE)), "NotSpeaker");
    // the recovery key (the root) still speaks
    w.one(signed(&names_act(OWNER, 2, Action::Heartbeat), OWNER))
        .unwrap();
}

// `seq`: the log time the step is good until (small numbers here: good
// through the test's log times, but for the expiry test)
fn rotate_root(account: u8, by: u8, seq: u64, new: u8, proof_by: Option<u8>, witness: u8) -> Signed {
    let seq = if seq < 100 { 100_000 } else { seq };
    let act = Act::SignIn(Step {
        account: public(account),
        by: public(by),
        seq,
        change: Change::Root(public(new), public(witness)),
        proven: true,
        at: 0,
    });
    let mut s = signed(&act, by);
    let msg = rotate_bytes(&fleet(), &public(account), &public(by), &public(new), &public(witness), seq);
    s.root_proof = proof_by.map(|p| hex::encode(signing(p).sign(&msg).to_bytes()));
    s.proof = Some(hex::encode(signing(witness).sign(&msg).to_bytes()));
    s
}

// The recovery key replaced at the users Worker: the root in force signs it,
// the new root co-signs it; from then the old root is refused, sign-in steps
// and names-log entries alike, the log replays at clients and after a
// restart, and a mail key the old root published goes with it.
#[test]
fn the_root_hands_over_and_the_old_one_is_refused() {
    use commonty_accounts_worker::mailside::mail_key_bytes;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.one(signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)).unwrap();
    w.one(register(OWNER, 1, 60, 50)).unwrap();
    // the old root publishes the mail key, as a device set up from it would
    let k = [9; 32];
    let sig = signing(60).sign(&mail_key_bytes(&fleet(), &public(OWNER), &public(60), 1, 0, &k));
    w.post("/v1/mail-key", json!({ "account": hex::encode(public(OWNER)), "gen": 0, "key": hex::encode(k),
        "by": hex::encode(public(60)), "seq": 1, "signature": hex::encode(sig.to_bytes()) }))
        .unwrap();
    refused(w.one(rotate_root(OWNER, 50, 2, 70, Some(70), 50)), "NotSpeaker");
    refused(w.one(rotate_root(OWNER, 60, 2, 70, None, 50)), "NotProven");
    refused(w.one(rotate_root(OWNER, 60, 2, 70, Some(71), 50)), "bad signature");
    refused(w.one(rotate_root(OWNER, 60, 2, 50, Some(50), 50)), "Taken");
    // a step past the time it was good until never lands
    refused(w.one(rotate_root(OWNER, 60, 500, 70, Some(70), 50)), "Replayed");
    // a way the root alone added witnesses nothing while the device is vouched
    w.one(add_way(OWNER, 60, 2, 52, DEVICE)).unwrap();
    refused(w.one(rotate_root(OWNER, 60, 3, 70, Some(70), 52)), "NotSpeaker");
    w.one(rotate_root(OWNER, 60, 3, 70, Some(70), 50)).unwrap();
    assert!(!w.store.0.keys().any(|k| k.starts_with("x:")), "the old root's mail key went");
    w.now += 86400;
    refused(w.one(signed(&names_act(OWNER, 2, Action::Heartbeat), 60)), "NotSpeaker");
    refused(w.one(add_way(OWNER, 60, 3, 53, DEVICE)), "NotSpeaker");
    refused(w.one(rotate_root(OWNER, 60, 4, 71, Some(71), 50)), "NotSpeaker");
    w.one(signed(&names_act(OWNER, 2, Action::Heartbeat), 70)).unwrap();
    w.one(add_way(OWNER, 70, 3, 54, DEVICE)).unwrap();
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    let i = commonty_accounts_core::signin::find(&st.signin, &public(OWNER)).unwrap();
    assert_eq!(st.signin.accounts[i].root, public(70));
    assert_eq!(st.signin.accounts[i].storage, public(60));
    let again = w.restarted();
    assert_eq!(again.head(), w.s.head());
    // the root asks to remove the vouched device: asked only, the device
    // contests, and a removal a week later is asked again, not done
    w.one(remove_way(OWNER, 70, 4, 50)).unwrap();
    refused(w.one(remove_way(OWNER, 70, 5, 50)), "Waiting");
    let contest = Act::SignIn(Step { account: public(OWNER), by: public(50), seq: 5, change: Change::Contest, proven: true, at: 0 });
    w.one(signed(&contest, 50)).unwrap();
    w.now += commonty_accounts_core::signin::WAIT;
    w.one(remove_way(OWNER, 70, 6, 50)).unwrap();
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    let i = commonty_accounts_core::signin::find(&st.signin, &public(OWNER)).unwrap();
    assert!(commonty_accounts_core::signin::listed(&st.signin.accounts[i].ways, &public(50)));
}

#[test]
fn an_added_key_must_cosign() {
    let mut w = World::new();
    owner_in(&mut w);
    let mut s = add_way(OWNER, 50, 2, 51, DEVICE);
    s.proof = None;
    refused(w.one(s), "NotProven");
    let mut s = add_way(OWNER, 50, 2, 51, DEVICE);
    s.proof = Some(way_proof(public(OWNER), &Way { key: public(51), kind: DEVICE }, 52));
    refused(w.one(s), "bad signature");
}

#[test]
fn the_admin_key_makes_the_first_invite_and_nothing_else() {
    use ssh_key::{private::Ed25519Keypair, PrivateKey};
    let other = PrivateKey::from(Ed25519Keypair::from_seed(&[43; 32]));
    let mut w = World::new();
    let invite = fleet_act(1, Action::Invite(public(OWNER)));
    // a key fleet.json does not list
    refused(w.one(by_admin(&other, &invite)), "bad signature");
    // the fleet's key is no one's: it never claims, signs in or is invited,
    // and its own Ed25519 signature counts for nothing
    refused(w.one(by_admin(&admin(), &fleet_act(1, Action::Claim(name("david"))))), "bad signature");
    let fleet_in = Act::SignIn(Step {
        account: fleet(),
        by: fleet(),
        seq: 1,
        change: Change::Register(fleet(), Way { key: public(50), kind: DEVICE }),
        proven: true,
        at: 0,
    });
    let mut r = by_admin(&admin(), &fleet_in);
    r.proof = Some(way_proof(fleet(), &Way { key: public(50), kind: DEVICE }, 50));
    refused(w.one(r), "bad signature");
    refused(w.one(by_admin(&admin(), &fleet_act(1, Action::Invite(fleet())))), "bad signature");
    refused(w.one(signed(&invite, FLEET)), "bad signature");
    refused(w.hold(FLEET, "david"), "NotInvited");
    // the first invite's code is handed over, not emailed: no one sends it
    refused(w.batch(vec![by_admin(&admin(), &invite)], json!({ "email": "david@example.org" })), "malformed");
    // one first invite open at a time: a new one replaces it, and its hold goes
    w.one(by_admin(&admin(), &fleet_act(1, Action::Invite(public(2))))).unwrap();
    w.hold(2, "david").unwrap();
    w.one(by_admin(&admin(), &fleet_act(2, Action::Invite(public(OWNER))))).unwrap();
    assert_eq!(w.s.state().names.invited, vec![public(OWNER)]);
    assert!(w.s.holds().is_empty());
    refused(w.hold(2, "david"), "NotInvited");
    refused(w.one(signed(&names_act(2, 1, Action::Claim(name("bob"))), 2)), "NotInvited");
    // its holder joins like anyone: an ordinary account, which owns the fleet as the first
    w.hold(OWNER, "david").unwrap();
    w.batch(
        vec![
            signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER),
            register(OWNER, 1, 60, 50),
        ],
        json!({ "email": "david@example.org" }),
    )
    .unwrap();
    assert_eq!(w.s.state().names.owner, public(OWNER));
    assert!(w.s.state().names.accounts[0].admin);
    assert!(w.s.state().names.invited.is_empty(), "no first invite outlives the first account");
    // from then on the admin key invites nothing: the first account does
    refused(w.one(by_admin(&admin(), &fleet_act(3, Action::Invite(public(1))))), "NotAdmin");
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(1))), 50)).unwrap();
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert_eq!(st.names.accounts.len(), 1);
    assert_eq!(st.names.owner, public(OWNER));
    assert!(check_log(fleet(), &[], &w.records()).is_err(), "clients check the admin keys");
}

#[test]
fn the_mailbox_is_write_once_and_forgets() {
    let mut w = World::new();
    let id = "0123456789abcdef0123456789abcdef";
    let path = format!("/v1/mailbox/{id}");
    assert_eq!(w.call("PUT", &path, None, b"request").status, 200);
    assert_eq!(w.call("PUT", &path, None, b"other").status, 409);
    let r = w.call("GET", &path, None, b"");
    assert_eq!(B64.decode(r.body).unwrap(), b"request");
    assert_eq!(w.call("GET", "/v1/mailbox/XYZ", None, b"").status, 400);
    assert_eq!(w.call("PUT", &path, None, &vec![0; 20000]).status, 413);
    let gone = format!("/v1/mailbox/{}", "e".repeat(32));
    assert_eq!(w.call("PUT", &gone, None, b"answer").status, 200);
    assert_eq!(w.call("DELETE", &gone, None, b"").status, 200);
    assert_eq!(w.call("GET", &gone, None, b"").status, 404);
    w.now += MAILBOX_SECS;
    assert_eq!(w.call("GET", &path, None, b"").status, 404);
    let other = "f".repeat(32);
    assert_eq!(w.call("PUT", &format!("/v1/mailbox/{other}"), None, b"x").status, 200);
    assert!(!w.store.0.contains_key(&format!("j:{id}")), "expired ones are dropped");
}

#[test]
fn passwords_go_through_opaque_and_lock_after_a_few_guesses() {
    let mut w = World::new();
    owner_in(&mut w);
    let pw = b"correct horse battery staple";
    let (upload, export, cid) = register_password(&mut w, 50, 1, pw).unwrap();
    // the password's way key comes from the export key; key 70 stands in for it
    let _ = export;
    let mut add = add_way(OWNER, 50, 2, 70, PASSWORD);
    add.proof = Some(way_proof(public(OWNER), &Way { key: public(70), kind: PASSWORD }, 70));
    w.batch(vec![add], json!({ "password": B64.encode(&upload), "password_cid": cid })).unwrap();
    assert!(w.store.0.keys().any(|k| k.starts_with("p:")));

    let login = |w: &mut World, pw: &[u8]| -> Result<[u8; 64], (u16, String)> {
        let start = password::client_login_start(&mut OsRng, pw).unwrap();
        let a = w.post(
            "/v1/password/login",
            json!({ "name": "david", "request": B64.encode(&start.message) }),
        )?;
        let resp = B64.decode(a["response"].as_str().unwrap()).unwrap();
        match password::client_login_finish(&mut OsRng, &start.state, pw, &resp) {
            Ok((fin, export, _)) => {
                w.post(
                    "/v1/password/finish",
                    json!({ "id": a["id"], "finalization": B64.encode(&fin) }),
                )?;
                Ok(export)
            }
            Err(e) => Err((403, e)),
        }
    };
    assert_eq!(login(&mut w, pw).unwrap(), export, "the same export key every time");
    for _ in 0..FREE_GUESSES {
        assert_eq!(login(&mut w, b"wrong password guess").unwrap_err().0, 403);
    }
    let locked = login(&mut w, pw).unwrap_err();
    assert_eq!(locked.0, 429, "{}", locked.1);
    // the lock survives a restart
    let mut again = w.restarted();
    let start = password::client_login_start(&mut OsRng, pw).unwrap();
    let r = again.handle("POST", "/v1/password/login", None,
        json!({ "name": "david", "request": B64.encode(&start.message) }).to_string().as_bytes(),
        w.now,
        &mut OsRng,
    );
    assert_eq!(r.status, 429);
    w.now += 3600;
    assert!(login(&mut w, pw).is_ok());
    // removing the password way removes the file
    w.one(remove_way(OWNER, 50, 3, 70)).unwrap();
    assert!(!w.store.0.keys().any(|k| k.starts_with("p:")));
}

#[test]
fn the_mail_worker_is_asked_signed_and_again_until_it_takes() {
    use commonty_accounts_worker::mailside::{MailSide, Target, NAMES_CONTEXT, NOTICE_CONTEXT, RETRY_SECS};
    use ed25519_dalek::{Verifier, VerifyingKey};
    let mut w = World::new();
    let names = SigningKey::from_bytes(&[91; 32]);
    let users = SigningKey::from_bytes(&[92; 32]);
    w.s.set_mail(Some(MailSide { names: names.clone(), users: users.clone(), link_origin: "https://commonty.org".into() }));
    owner_in(&mut w);
    w.batch(vec![], json!({})).unwrap_err();
    w.batch(
        vec![signed(&names_act(OWNER, 2, Action::Invite(public(1))), 50)],
        json!({ "email": "ann@example.org", "code": code() }),
    )
    .unwrap();
    assert_eq!(w.call("GET", "/v1/outbox", None, b"").status, 404, "no outbox to read");
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    assert_eq!(due.len(), 2);
    // the names table, signed with the names key
    let b: Value = serde_json::from_str(&due[0].body).unwrap();
    let table = b["table"].as_str().unwrap();
    let sig = ed25519_dalek::Signature::from_slice(&hex::decode(b["sig"].as_str().unwrap()).unwrap()).unwrap();
    VerifyingKey::from(&names).verify(format!("{NAMES_CONTEXT}{table}").as_bytes(), &sig).unwrap();
    let t: Value = serde_json::from_str(table).unwrap();
    assert_eq!(t["accounts"][0]["names"], json!(["david"]));
    assert_eq!(t["accounts"][0]["devices"], json!([hex::encode(public(50))]));
    assert_eq!(t["accounts"][0]["mail"], Value::Null);
    assert_eq!(due[0].target, Target::Publish(1));
    w.s.mail_answered(due[0].target, 200, w.now);
    // the invite: the address confirmed first, signed with the users key
    let n: Value = serde_json::from_str(&due[1].body).unwrap();
    let message = n["message"].as_str().unwrap();
    let sig = ed25519_dalek::Signature::from_slice(&hex::decode(n["sig"].as_str().unwrap()).unwrap()).unwrap();
    VerifyingKey::from(&users).verify(format!("{NOTICE_CONTEXT}{message}").as_bytes(), &sig).unwrap();
    let m: Value = serde_json::from_str(message).unwrap();
    assert_eq!((m["op"].as_str(), m["email"].as_str()), (Some("verify"), Some("ann@example.org")));
    w.s.mail_answered(due[1].target, 200, w.now);
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    assert_eq!(due.len(), 1, "the table is published");
    let m: Value = serde_json::from_str(serde_json::from_str::<Value>(&due[0].body).unwrap()["message"].as_str().unwrap()).unwrap();
    assert_eq!(m["op"], "invite");
    assert_eq!(m["by"], "david");
    assert_eq!(m["link"], format!("https://commonty.org/join#{}", code()));
    // not confirmed yet: asked again later, not at once
    w.s.mail_answered(due[0].target, 409, w.now);
    assert!(w.s.mail_due(w.now, w.now, &mut OsRng).is_empty());
    // asked again after RETRY_SECS; the table is signed again sooner
    assert_eq!(w.s.next_mail_at(), Some(w.now + RETRY_SECS.min(commonty_accounts_worker::mailside::REPUBLISH_SECS)));
    let later = w.s.mail_due(w.now + RETRY_SECS, w.now + RETRY_SECS, &mut OsRng);
    // the invite again, and the unchanged table signed again (REPUBLISH_SECS)
    assert_eq!(later.len(), 2);
    for r in &later {
        w.store.0.extend(w.s.mail_answered(r.target, 200, w.now + RETRY_SECS).put);
    }
    assert!(w.s.outbox().is_empty());
    // a way added to an account with no address sends nothing, but republishes
    w.one(add_way(OWNER, 50, 2, 51, SECURITY_KEY)).unwrap();
    assert!(w.s.outbox().is_empty());
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].target, Target::Publish(3));
    assert!(w.store.0.contains_key(&record_key(0)));
}

// the request the free plan's 10 ms has to cover: signature checks, the core
// checks against a log of hundreds of accounts, one hash
#[test]
fn a_request_is_cheap() {
    let mut w = World::new();
    owner_in(&mut w);
    let keys: Vec<SigningKey> = (0..300u32)
        .map(|i| {
            let mut b = [7u8; 32];
            b[..4].copy_from_slice(&i.to_be_bytes());
            SigningKey::from_bytes(&b)
        })
        .collect();
    for (i, k) in keys.iter().enumerate() {
        let pk = k.verifying_key().to_bytes();
        w.one(signed(&names_act(OWNER, i as u64 + 2, Action::Invite(pk)), 50))
            .unwrap();
        let act = Act::Names(Entry {
            signer: pk,
            seq: 1,
            action: Action::Claim(name(&format!("user-{i}"))),
            at: 0,
        });
        let sig = k.sign(&signed_bytes(&fleet(), &act, &pk)).to_bytes();
        w.one(request(&act, &pk, &Sig::Ed(sig))).unwrap();
    }
    // a heartbeat too soon: every check runs, nothing is taken
    let k = &keys[0];
    let pk = k.verifying_key().to_bytes();
    let act = Act::Names(Entry {
        signer: pk,
        seq: 2,
        action: Action::Heartbeat,
        at: 0,
    });
    let sig = k.sign(&signed_bytes(&fleet(), &act, &pk)).to_bytes();
    let b = serde_json::to_vec(&request(&act, &pk, &Sig::Ed(sig))).unwrap();
    let t = std::time::Instant::now();
    for _ in 0..20 {
        let r = w.call("POST", "/v1/heartbeat", None, &b);
        assert_eq!(r.status, 409);
    }
    let each = t.elapsed() / 20;
    assert!(each.as_millis() < 5, "{each:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // Whatever order the Worker takes signed requests in, and whatever it
    // drops or repeats, the log it can show holds each name once and passes
    // every client's check.
    #[test]
    fn any_delivery_order(order in prop::collection::vec(0usize..11, 1..30)) {
        let made = [
            first_invite(OWNER),
            signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER),
            signed(&names_act(OWNER, 2, Action::Invite(public(1))), OWNER),
            signed(&names_act(OWNER, 3, Action::Invite(public(2))), OWNER),
            signed(&names_act(1, 1, Action::Claim(name("ann"))), 1),
            signed(&names_act(2, 1, Action::Claim(name("ann"))), 2),
            signed(&names_act(2, 2, Action::Claim(name("bob"))), 2),
            signed(&names_act(1, 2, Action::Rename(name("bob"))), 1),
            register(1, 1, 60, 61),
            add_way(1, 61, 2, 62, DEVICE),
            signed(&names_act(1, 3, Action::Rename(name("cat"))), 1),
        ];
        let mut w = World::new();
        for i in order {
            let _ = w.one(made[i].clone());
        }
        let st = check_log(fleet(), &admins(), &w.records()).unwrap();
        let mut held: Vec<Vec<u8>> = vec![];
        for a in &st.names.accounts {
            for n in std::iter::once(&a.name).chain(a.old.iter()) {
                prop_assert!(!held.contains(&n.bytes().to_vec()));
                held.push(n.bytes().to_vec());
            }
        }
        prop_assert!(st.names.accounts.len() <= 3);
    }
}

fn email_change(w: &mut World, account: u8, by: u8, seq: u64, email: &str) -> Result<Value, (u16, String)> {
    let sig = signing(by).sign(&commonty_accounts_worker::wire::email_bytes(
        &fleet(),
        &public(account),
        &public(by),
        seq,
        email,
    ));
    w.post(
        "/v1/email",
        json!({ "account": hex::encode(public(account)), "email": email,
                "by": hex::encode(public(by)), "seq": seq,
                "signature": hex::encode(sig.to_bytes()) }),
    )
}

#[test]
fn a_new_way_is_told_to_the_address_on_file_and_address_changes_stand_alone() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(
        vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)],
        json!({ "email": "david@example.org" }),
    )
    .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    // one batch cannot both change the address and add a way
    refused(
        w.batch(vec![add_way(OWNER, 50, 2, 51, DEVICE)], json!({ "email": "thief@example.org" })),
        "malformed",
    );
    // changing it is its own step, and the old address hears of it
    refused(email_change(&mut w, OWNER, 77, 1, "thief@example.org"), "NotSpeaker");
    email_change(&mut w, OWNER, 50, 1, "new@example.org").unwrap();
    refused(email_change(&mut w, OWNER, 50, 1, "old@example.org"), "Replayed");
    let ev: Vec<(String, String)> = w.s.outbox().into_iter().map(|e| (e.event, e.to)).collect();
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        ev,
        vec![
            pair("verify", "david@example.org"),
            pair("address-changed", "david@example.org"),
            pair("verify", "new@example.org"),
        ]
    );
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    let last = w.s.outbox().pop().unwrap();
    assert_eq!((last.event.as_str(), last.to.as_str()), ("device-added", "new@example.org"));
    // a removed way cannot change it
    revoke(&mut w, OWNER, 50, 3, 51);
    refused(email_change(&mut w, OWNER, 51, 2, "thief@example.org"), "NotSpeaker");
    // a restart keeps the address and the change count
    let mut again = w.restarted();
    let sig = signing(50).sign(&commonty_accounts_worker::wire::email_bytes(
        &fleet(), &public(OWNER), &public(50), 1, "x@example.org"));
    let r = again.handle("POST", "/v1/email", None,
        json!({ "account": hex::encode(public(OWNER)), "email": "x@example.org", "by": hex::encode(public(50)),
                "seq": 1, "signature": hex::encode(sig.to_bytes()) }).to_string().as_bytes(), w.now, &mut OsRng);
    assert_eq!(r.status, 409, "{}", r.body);
}

#[test]
fn the_opaque_setup_is_stored_even_when_its_first_request_fails() {
    let mut w = World::new();
    owner_in(&mut w);
    let bad = w.post("/v1/password/register", json!({ "account": hex::encode(public(OWNER)), "request": "AAAA" }));
    assert!(bad.is_err());
    let setup = w.store.0.get("s:opaque").cloned().expect("stored");
    // a password registered now still opens after a restart
    let pw = b"correct horse battery staple";
    let (upload, _, cid) = register_password(&mut w, 50, 1, pw).unwrap();
    let mut add = add_way(OWNER, 50, 2, 70, PASSWORD);
    add.proof = Some(way_proof(public(OWNER), &Way { key: public(70), kind: PASSWORD }, 70));
    w.batch(vec![add], json!({ "password": B64.encode(&upload), "password_cid": cid })).unwrap();
    assert_eq!(w.store.0.get("s:opaque"), Some(&setup));
    let mut again = w.restarted();
    let start = password::client_login_start(&mut OsRng, pw).unwrap();
    let r = again.handle("POST", "/v1/password/login", None,
        json!({ "name": "david", "request": B64.encode(&start.message) }).to_string().as_bytes(),
        w.now, &mut OsRng);
    assert_eq!(r.status, 200, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert!(password::client_login_finish(&mut OsRng, &start.state, pw,
        &B64.decode(v["response"].as_str().unwrap()).unwrap()).is_ok());
}

#[test]
fn handing_over_one_email_keeps_the_ones_before_it() {
    let mut w = World::new();
    owner_in(&mut w);
    for (i, k) in [1u8, 2, 3].iter().enumerate() {
        w.batch(
            vec![signed(&names_act(OWNER, i as u64 + 2, Action::Invite(public(*k))), 50)],
            json!({ "email": format!("p{k}@example.org") }),
        )
        .unwrap();
    }
    let ns: Vec<u64> = w.s.outbox().iter().map(|e| e.n).collect();
    w.s.ack_one(ns[1]);
    let left: Vec<u64> = w.s.outbox().iter().map(|e| e.n).collect();
    assert_eq!(left, vec![ns[0], ns[2]]);
}

#[test]
fn an_invite_code_is_the_invites_own_and_only_that() {
    let mut w = World::new();
    owner_in(&mut w);
    let invite = |w: &mut World, k: u8, seq: u64, c: &str| {
        w.batch(vec![signed(&names_act(OWNER, seq, Action::Invite(public(k))), 50)], json!({ "email": "a@example.org", "code": c }))
    };
    // not a code at all: refused before anything
    for bad in ["INVITE-CODE", "https://evil.example/x", &code().to_lowercase(), &format!("{}0", code())] {
        refused(invite(&mut w, 1, 2, bad), "malformed");
    }
    // a good code, of another invite
    refused(invite(&mut w, 3, 2, &code()), "malformed");
    invite(&mut w, 1, 2, &code()).unwrap();
}

#[test]
fn a_mail_key_only_from_a_device_one_step_at_a_time_and_gone_with_it() {
    use commonty_accounts_worker::mailside::mail_key_bytes;
    let mut w = World::new();
    owner_in(&mut w);
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    w.one(add_way(OWNER, 50, 3, 52, SECURITY_KEY)).unwrap();
    let publish = |w: &mut World, by: u8, seq: u64, gen: u64, key: u8| {
        let k = [key; 32];
        let sig = signing(by).sign(&mail_key_bytes(&fleet(), &public(OWNER), &public(by), seq, gen, &k));
        w.post("/v1/mail-key", json!({ "account": hex::encode(public(OWNER)), "gen": gen, "key": hex::encode(k),
            "by": hex::encode(public(by)), "seq": seq, "signature": hex::encode(sig.to_bytes()) }))
    };
    refused(publish(&mut w, 52, 1, 0, 9), "NotSpeaker");
    refused(publish(&mut w, 51, 5, 0, 9), "Replayed");
    publish(&mut w, 51, 1, 0, 9).unwrap();
    refused(publish(&mut w, 51, 1, 0, 9), "Replayed");
    refused(publish(&mut w, 51, 2, 7, 9), "Replayed");
    refused(publish(&mut w, 51, 2, u64::MAX, 9), "Replayed");
    publish(&mut w, 50, 2, 1, 8).unwrap();
    // the root may move it further (taking the account back)
    publish(&mut w, OWNER, 3, 5, 7).unwrap();
    // the device that published it is removed: the key goes, a device still in publishes again
    publish(&mut w, 51, 4, 5, 6).unwrap();
    revoke(&mut w, OWNER, 50, 4, 51);
    assert_eq!(w.call("GET", &format!("/v1/mail-key/{}", hex::encode(public(OWNER))), None, b"").status, 404);
    assert!(!w.store.0.keys().any(|k| k.starts_with("x:")));
    publish(&mut w, 50, 1, 5, 5).unwrap();
}

#[test]
fn a_refused_table_is_never_skipped() {
    use commonty_accounts_worker::mailside::{MailSide, Target, RETRY_SECS};
    let mut w = World::new();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    owner_in(&mut w);
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    assert_eq!(due[0].target, Target::Publish(1));
    w.s.mail_answered(due[0].target, 422, w.now);
    assert!(w.s.mail_due(w.now, w.now, &mut OsRng).is_empty(), "backs off");
    assert_eq!(w.s.directory_refused(), Some(422));
    let again = w.s.mail_due(w.now + RETRY_SECS, w.now + RETRY_SECS, &mut OsRng);
    assert_eq!(again[0].target, Target::Publish(1), "the same table, not skipped");
    // not newer: published again past it
    w.s.mail_answered(again[0].target, 409, w.now + RETRY_SECS);
    let next = w.s.mail_due(w.now + 2 * RETRY_SECS, w.now, &mut OsRng);
    assert_eq!(next[0].target, Target::Publish(2));
    w.s.mail_answered(next[0].target, 200, w.now);
    assert!(w.s.mail_due(w.now + 1, w.now, &mut OsRng).is_empty());
    // unchanged, it is still signed again every REPUBLISH_SECS, so the mail
    // Worker can tell an old table from a current one
    let again = w.s.mail_due(w.now + 2 * RETRY_SECS, w.now, &mut OsRng);
    assert_eq!(again[0].target, Target::Publish(3));
}

#[test]
fn a_published_table_is_not_sent_again_after_a_restart() {
    use commonty_accounts_worker::mailside::{MailSide, Target, REPUBLISH_SECS};
    let side = || MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() };
    let mut w = World::new();
    w.s.set_mail(Some(side()));
    owner_in(&mut w);
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    assert_eq!(due[0].target, Target::Publish(1));
    let writes = w.s.mail_answered(due[0].target, 200, w.now);
    for (k, v) in writes.put {
        w.store.0.insert(k, v);
    }
    // the Durable Object woken again: nothing to send until REPUBLISH_SECS
    let mut back = w.restarted();
    back.set_mail(Some(side()));
    assert!(back.mail_due(w.now + 60, w.now + 60, &mut OsRng).is_empty(), "sent again on every wake");
    let again = back.mail_due(w.now + REPUBLISH_SECS, w.now + REPUBLISH_SECS, &mut OsRng);
    assert_eq!(again[0].target, Target::Publish(2));
}

// The mail Worker takes outside mail only on a table of the last 15 minutes:
// one publish that fails is made good long before, and until it is due the
// alarm does not ring for it
#[test]
fn a_table_not_taken_is_sent_again_after_a_minute_and_never_oftener_than_one_that_is() {
    use commonty_accounts_worker::mailside::{MailSide, Target, REPUBLISH_SECS};
    let side = || MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() };
    let mut w = World::new();
    w.s.set_mail(Some(side()));
    owner_in(&mut w);
    let taken = w.now;
    let first = w.s.mail_due(taken, taken, &mut OsRng);
    let writes = w.s.mail_answered(first[0].target, 200, taken);
    w.store.0.extend(writes.put);
    // every alarm of an outage: what it sends, and when the next one rings;
    // the Durable Object leaves memory before each
    let (mut at, mut sent, mut rang) = (taken + REPUBLISH_SECS, vec![], 0);
    while at < taken + 3600 {
        rang += 1;
        w.s = w.restarted();
        w.s.set_mail(Some(side()));
        for r in w.s.mail_due(at, at, &mut OsRng) {
            assert_eq!(r.target, Target::Publish(2));
            sent.push(at - taken);
            w.s.mail_answered(r.target, 0, at);
        }
        at = w.s.next_mail_at().unwrap().max(at + 1);
    }
    assert_eq!(sent[..6], [300, 360, 420, 540, 780, 1080]);
    assert_eq!((sent.len(), rang), (14, 14));
    // taken again: the next one that fails begins with a minute
    w.s.mail_answered(Target::Publish(2), 200, at);
    assert_eq!(w.s.next_mail_at(), Some(at + REPUBLISH_SECS));
    w.s.mail_due(at + REPUBLISH_SECS, at, &mut OsRng);
    w.s.mail_answered(Target::Publish(3), 503, at + REPUBLISH_SECS);
    assert_eq!(w.s.next_mail_at(), Some(at + REPUBLISH_SECS + 60));
}

// a password registration, signed by way `by`: the upload, the export key, the credential id
type Registered = (Vec<u8>, [u8; 64], String);

fn register_password(w: &mut World, by: u8, seq: u64, pw: &[u8]) -> Result<Registered, (u16, String)> {
    let start = password::client_register_start(&mut OsRng, pw).unwrap();
    let sig = signing(by).sign(&commonty_accounts_worker::wire::register_bytes(&fleet(), &public(OWNER), &public(by), seq, &start.message));
    let ans = w.post(
        "/v1/password/register",
        json!({ "account": hex::encode(public(OWNER)), "request": B64.encode(&start.message),
                "by": hex::encode(public(by)), "seq": seq, "signature": hex::encode(sig.to_bytes()) }),
    )?;
    let (upload, export) = password::client_register_finish(
        &mut OsRng,
        &start.state,
        pw,
        &B64.decode(ans["response"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    Ok((upload, export, ans["cid"].as_str().unwrap().to_string()))
}

#[test]
fn registering_a_password_is_signed_counted_and_never_the_login_key() {
    let mut w = World::new();
    owner_in(&mut w);
    let pw = b"correct horse battery staple";
    // unsigned, or by a stranger: refused
    let start = password::client_register_start(&mut OsRng, pw).unwrap();
    refused(
        w.post("/v1/password/register", json!({ "account": hex::encode(public(OWNER)), "request": B64.encode(&start.message) })),
        "malformed",
    );
    refused(register_password(&mut w, 77, 1, pw).map(|_| Value::Null), "NotSpeaker");
    let (upload, export, cid) = register_password(&mut w, 50, 1, pw).unwrap();
    refused(register_password(&mut w, 50, 1, pw).map(|_| Value::Null), "Replayed");
    // committed only with the id its registration was given
    let mut add = add_way(OWNER, 50, 2, 70, PASSWORD);
    add.proof = Some(way_proof(public(OWNER), &Way { key: public(70), kind: PASSWORD }, 70));
    refused(w.batch(vec![add.clone()], json!({ "password": B64.encode(&upload), "password_cid": "00".repeat(32) })), "malformed");
    w.batch(vec![add], json!({ "password": B64.encode(&upload), "password_cid": cid })).unwrap();
    // a login with the right password gives the registration's export key
    let start = password::client_login_start(&mut OsRng, pw).unwrap();
    let a = w.post("/v1/password/login", json!({ "name": "david", "request": B64.encode(&start.message) })).unwrap();
    let (fin, login_export, stretch) = password::client_login_finish(&mut OsRng, &start.state, pw,
        &B64.decode(a["response"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(stretch, password::Stretch::Strong);
    w.post("/v1/password/finish", json!({ "id": a["id"], "finalization": B64.encode(&fin) })).unwrap();
    assert_eq!(login_export, export);
    // registering again (a way of the account) evaluates another key: what it
    // gives for the same password is not the login's, so it tests nothing
    let (_, again, _) = register_password(&mut w, 50, 2, pw).unwrap();
    assert_ne!(again, login_export);
    // and every registration spends a guess: repeating them locks the password
    for seq in 3..20 {
        if register_password(&mut w, 50, seq, b"another guess entirely").is_err() {
            break;
        }
    }
    let locked = register_password(&mut w, 50, 30, pw).unwrap_err();
    assert_eq!(locked.0, 429, "{}", locked.1);
    let start = password::client_login_start(&mut OsRng, pw).unwrap();
    let l = w.post("/v1/password/login", json!({ "name": "david", "request": B64.encode(&start.message) }));
    assert_eq!(l.unwrap_err().0, 429);
}

fn open_invites(w: &mut World, account: u8, by: u8, at: u64) -> Result<Value, (u16, String)> {
    let sig = signing(by).sign(&commonty_accounts_worker::wire::invites_bytes(&fleet(), &public(account), &public(by), at));
    w.post("/v1/invites", json!({ "account": hex::encode(public(account)), "by": hex::encode(public(by)),
        "at": at, "signature": hex::encode(sig.to_bytes()) }))
}

fn tmdb(w: &mut World, account: u8, by: u8, at: u64) -> Result<Value, (u16, String)> {
    let sig = signing(by).sign(&commonty_accounts_worker::wire::tmdb_bytes(&fleet(), &public(account), &public(by), at));
    w.post("/v1/tmdb", json!({ "account": hex::encode(public(account)), "by": hex::encode(public(by)),
        "at": at, "signature": hex::encode(sig.to_bytes()) }))
}

#[test]
fn the_tmdb_token_goes_only_to_a_members_ways_now() {
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    let now = w.now;
    // none set: said so, never an empty token
    refused(tmdb(&mut w, 2, 61, now), "no TMDB token");
    w.s.set_tmdb(Some(" eyJ.read \n".into()));
    assert_eq!(tmdb(&mut w, 2, 61, now).unwrap()["token"], "eyJ.read");
    assert_eq!(tmdb(&mut w, OWNER, 50, now).unwrap()["token"], "eyJ.read");
    // not ann's way, not now, not signed by the way it names, not an account
    refused(tmdb(&mut w, 2, 50, now), "NotSpeaker");
    refused(tmdb(&mut w, 2, 61, now - 400), "Replayed");
    refused(tmdb(&mut w, 9, 9, now), "NotSpeaker");
    let sig = signing(62).sign(&commonty_accounts_worker::wire::tmdb_bytes(&fleet(), &public(2), &public(61), now));
    assert!(w.post("/v1/tmdb", json!({ "account": hex::encode(public(2)), "by": hex::encode(public(61)),
        "at": now, "signature": hex::encode(sig.to_bytes()) })).is_err());
    // a revoked device is given nothing; nothing of it is stored
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    assert!(tmdb(&mut w, OWNER, 51, now).is_ok());
    revoke(&mut w, OWNER, 50, 3, 51);
    w.now += 86400;
    let now = w.now;
    refused(tmdb(&mut w, OWNER, 51, now), "NotSpeaker");
    assert!(w.store.0.values().all(|v| !v.contains("eyJ.read")));
}

// ann (key 2) invited by the owner with her address, then signed up with
// device 61 and root 60
fn ann_in(w: &mut World) {
    w.batch(vec![signed(&names_act(OWNER, 2, Action::Invite(public(2))), OWNER)], json!({ "email": "ann@example.com" }))
        .unwrap();
    w.one(signed(&names_act(2, 1, Action::Claim(name("ann"))), 2)).unwrap();
    w.one(register(2, 1, 60, 61)).unwrap();
}

#[test]
fn admins_see_open_invites_with_their_addresses_and_cancel_them() {
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    w.batch(vec![signed(&names_act(OWNER, 3, Action::Invite(public(3))), OWNER)], json!({ "email": "sam@example.com" }))
        .unwrap();
    let now = w.now;
    let list = open_invites(&mut w, OWNER, 50, now).unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["key"], hex::encode(public(3)));
    assert_eq!(list[0]["email"], "sam@example.com");
    assert_eq!(list[0]["at"], now);
    // only an admin's way, now, sees them
    refused(open_invites(&mut w, 2, 61, now), "NotAdmin");
    refused(open_invites(&mut w, OWNER, 61, now), "NotSpeaker");
    refused(open_invites(&mut w, OWNER, 50, now - 400), "Replayed");
    assert!(w.s.outbox().iter().any(|e| e.to == "sam@example.com"));
    // cancelled: the invite, its address and its unsent email go
    w.one(signed(&names_act(OWNER, 4, Action::CancelInvite(public(3))), OWNER)).unwrap();
    assert!(open_invites(&mut w, OWNER, 50, now).unwrap().as_array().unwrap().is_empty());
    assert!(!w.s.outbox().iter().any(|e| e.to == "sam@example.com"));
    assert!(!w.store.0.contains_key(&format!("m:{}", hex::encode(public(3)))));
    refused(w.one(signed(&names_act(3, 1, Action::Claim(name("sam"))), 3)), "NotInvited");
    refused(w.one(signed(&names_act(2, 2, Action::CancelInvite(public(3))), 61)), "NotAdmin");
    // ann's invite is used: not cancelled, and her address stays
    let m = format!("m:{}", hex::encode(public(2)));
    assert!(w.store.0.contains_key(&m));
    refused(w.one(signed(&names_act(OWNER, 5, Action::CancelInvite(public(2))), OWNER)), "HasAccount");
    assert!(w.store.0.contains_key(&m));
    assert!(w.restarted().state().names.invited.contains(&public(2)));
}

#[test]
fn a_removed_member_signs_nothing_signs_in_nowhere_and_leaves_the_names_table() {
    use commonty_accounts_worker::mailside::mail_key_bytes;
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    let k = [9u8; 32];
    let sig = signing(61).sign(&mail_key_bytes(&fleet(), &public(2), &public(61), 1, 0, &k));
    let publish = json!({ "account": hex::encode(public(2)), "gen": 0, "key": hex::encode(k),
        "by": hex::encode(public(61)), "seq": 1, "signature": hex::encode(sig.to_bytes()) });
    w.post("/v1/mail-key", publish.clone()).unwrap();
    let table: Value = serde_json::from_str(&w.s.names_table(1)).unwrap();
    let ann = |t: &Value| t["accounts"].as_array().unwrap().iter().find(|a| a["names"][0] == "ann").cloned().unwrap();
    assert_eq!(ann(&table)["devices"], json!([hex::encode(public(61))]));
    assert!(!ann(&table)["mail"].is_null());

    // the owner is never removed; ann is
    refused(w.one(signed(&names_act(OWNER, 3, Action::Remove(public(OWNER))), 50)), "IsOwner");
    w.one(signed(&names_act(OWNER, 3, Action::Remove(public(2))), 50)).unwrap();

    // nothing she or her ways sign is taken
    w.now += 2 * 86400;
    for by in [61, 60, 2] {
        refused(w.one(signed(&names_act(2, 2, Action::Heartbeat), by)), "NotSpeaker");
        refused(w.one(add_way(2, by, 2, 62, DEVICE)), "Removed");
    }
    refused(w.post("/v1/mail-key", publish), "Removed");
    refused(
        w.post("/v1/email", {
            let sig = signing(61).sign(&commonty_accounts_worker::wire::email_bytes(&fleet(), &public(2), &public(61), 1, "new@example.com"));
            json!({ "account": hex::encode(public(2)), "email": "new@example.com", "by": hex::encode(public(61)),
                    "seq": 1, "signature": hex::encode(sig.to_bytes()) })
        }),
        "NotSpeaker",
    );
    // no password login: her name answers as no account
    let start = password::client_login_start(&mut OsRng, b"correct horse battery staple").unwrap();
    let r = w.post("/v1/password/login", json!({ "name": "ann", "request": B64.encode(&start.message) }));
    assert_eq!(r.unwrap_err().0, 404);
    // the names table keeps her name, held, with no device and no mail key
    let table: Value = serde_json::from_str(&w.s.names_table(2)).unwrap();
    assert_eq!(ann(&table)["devices"], json!([]));
    assert!(ann(&table)["mail"].is_null());
    assert!(!w.store.0.contains_key(&format!("x:{}", hex::encode(public(2)))));
    // a client checking the log agrees: her ways are gone, her name held
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    let i = commonty_accounts_core::signin::find(&st.signin, &public(2)).unwrap();
    assert!(st.signin.accounts[i].ways.is_empty());
    assert!(!commonty_accounts_core::log::is_member(&st.names, &public(2)));
    assert_eq!(st.account_named("ann"), Some(public(2)));
    assert_eq!(st.member_named("ann"), None);
    // and after a restart
    let again = w.restarted();
    assert!(!commonty_accounts_core::log::is_member(&again.state().names, &public(2)));
}

// storage learns removals: the roots of removed accounts, signed with the
// names key for the storage Worker, and the same from the checked log for boxes
#[test]
fn the_removed_table_names_removed_roots_only_and_is_signed_with_the_names_key() {
    use commonty_accounts_worker::mailside::MailSide;
    use commonty_accounts_worker::removed::{removed_roots, REMOVED_CONTEXT};
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    // no names key, no table
    assert_eq!(w.call("GET", "/v1/removed", None, b"").status, 503);
    let names = SigningKey::from_bytes(&[91; 32]);
    w.s.set_mail(Some(MailSide { names: names.clone(), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    let table = |w: &mut World| -> Value {
        let r = w.call("GET", "/v1/removed", None, b"");
        assert_eq!(r.status, 200, "{}", r.body);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        let text = v["table"].as_str().unwrap().to_string();
        let mut sig = [0u8; 64];
        hex::decode_to_slice(v["signature"].as_str().unwrap(), &mut sig).unwrap();
        names
            .verifying_key()
            .verify_strict(format!("{REMOVED_CONTEXT}{text}").as_bytes(), &ed25519_dalek::Signature::from_bytes(&sig))
            .unwrap();
        // the mail Worker's names table is under another context: one never passes for the other
        assert!(names
            .verifying_key()
            .verify_strict(format!("commonty mail names v1\n{text}").as_bytes(), &ed25519_dalek::Signature::from_bytes(&sig))
            .is_err());
        serde_json::from_str(&text).unwrap()
    };
    assert_eq!(table(&mut w)["removed"], json!([]));
    // ann replaces her recovery key first: her space keeps its name
    w.one(rotate_root(2, 60, 2, 63, Some(63), 61)).unwrap();
    w.one(signed(&names_act(OWNER, 3, Action::Remove(public(2))), 50)).unwrap();
    // ann's storage name (her first root, key 60), never her root now, her
    // account's key, her ways or the owner's
    let t = table(&mut w);
    assert_eq!(t["removed"], json!([hex::encode(public(60))]));
    assert_eq!(t["count"], json!(w.s.len()));
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert_eq!(removed_roots(&st), vec![public(60)]);
    assert_eq!(removed_roots(w.s.state()), vec![public(60)]);
    // and after a restart
    assert_eq!(removed_roots(w.restarted().state()), vec![public(60)]);
}

// The live log as it stands at the sign-in rules' cut-over (read from the
// public /v1/log): it replays under today's code, its records all before
// SIGNIN_CUTOVER, and the account's first way is vouched for
#[test]
fn the_live_log_replays_under_the_new_rules() {
    let page: Value = serde_json::from_str(include_str!("live-log.json")).unwrap();
    let records: Vec<Record> = serde_json::from_value(page["entries"].clone()).unwrap();
    assert!(records.len() as u64 <= commonty_accounts_core::signin::SIGNIN_CUTOVER);
    // the fleet's users owner and admin keys (fleet/fleet.json) beside it
    let mut owner = [0u8; 32];
    hex::decode_to_slice(page["owner"].as_str().unwrap(), &mut owner).unwrap();
    let admins: Vec<String> = page["adminKeys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap().to_string())
        .collect();
    let st = check_log(owner, &admins, &records).unwrap();
    assert_eq!(st.signin.accounts.len(), 1);
    let w = &st.signin.accounts[0];
    assert_eq!(w.vouched, vec![w.ways[0].key]);
    assert!(w.pending.is_empty());
}

// storage takes a chain only at the root the log holds: the roots table
// gives each member's root in force by storage name, signed with the names
// key; a rotation moves it, a removal takes it away
#[test]
fn the_roots_table_follows_rotations_and_drops_removed_members() {
    use commonty_accounts_worker::mailside::MailSide;
    use commonty_accounts_worker::removed::ROOTS_CONTEXT;
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    assert_eq!(w.call("GET", "/v1/roots", None, b"").status, 503);
    let names = SigningKey::from_bytes(&[91; 32]);
    w.s.set_mail(Some(MailSide { names: names.clone(), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    let table = |w: &mut World| -> Value {
        let r = w.call("GET", "/v1/roots", None, b"");
        assert_eq!(r.status, 200, "{}", r.body);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        let text = v["table"].as_str().unwrap().to_string();
        let mut sig = [0u8; 64];
        hex::decode_to_slice(v["signature"].as_str().unwrap(), &mut sig).unwrap();
        names
            .verifying_key()
            .verify_strict(format!("{ROOTS_CONTEXT}{text}").as_bytes(), &ed25519_dalek::Signature::from_bytes(&sig))
            .unwrap();
        serde_json::from_str(&text).unwrap()
    };
    let ann = hex::encode(public(60));
    assert_eq!(table(&mut w)["roots"][&ann], json!(hex::encode(public(60))));
    w.one(rotate_root(2, 60, 2, 63, Some(63), 61)).unwrap();
    assert_eq!(table(&mut w)["roots"][&ann], json!(hex::encode(public(63))));
    w.one(signed(&names_act(OWNER, 3, Action::Remove(public(2))), 50)).unwrap();
    assert_eq!(table(&mut w)["roots"][&ann], json!(hex::encode([0u8; 32])), "a removed member's root is no key");
}

// A guest has no storage (games.md, Guests): the roots table is who boxes
// and the storage Worker serve, so a guest's registered root is not in it
#[test]
fn a_guest_is_not_in_the_roots_table() {
    use commonty_accounts_worker::removed::{guest_roots, roots_by_storage};
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    w.one(signed(&names_act(2, 2, Action::InviteGuest(public(5))), 61)).unwrap();
    w.one(signed(&names_act(5, 1, Action::Claim(name("sam"))), 5)).unwrap();
    w.one(register(5, 1, 70, 71)).unwrap();
    let table = |w: &World| roots_by_storage(&check_log(fleet(), &admins(), &w.records()).unwrap());
    assert!(table(&w).contains_key(&public(60)), "a member is");
    assert!(!table(&w).contains_key(&public(70)), "a guest is not");
    // but in the guests' own, until they are removed; no member ever is
    let guests = |w: &World| guest_roots(&check_log(fleet(), &admins(), &w.records()).unwrap()).into_iter().collect::<Vec<_>>();
    assert_eq!(guests(&w), vec![(public(70), public(70))]);
    w.one(signed(&names_act(OWNER, 3, Action::Remove(public(5))), 50)).unwrap();
    assert!(guests(&w).is_empty());
}

fn cancel_removal(account: u8, by: u8, seq: u64, key: u8) -> Signed {
    let act = Act::SignIn(Step {
        account: public(account),
        by: public(by),
        seq,
        change: Change::Cancel(public(key)),
        proven: true,
        at: 0,
    });
    signed(&act, by)
}

// "Is this you?": a vouched device's removal of another is emailed with a
// link that only holds it; held, the asking device cannot complete it, and
// the recovery key decides
#[test]
fn is_this_you_holds_a_removal_and_only_the_recovery_key_decides() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "david@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    let users = SigningKey::from_bytes(&[92; 32]);
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: users.clone(), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    w.one(add_way(OWNER, 50, 3, 52, DEVICE)).unwrap();
    let asked_at = w.now;
    // 52 (stolen) asks to remove 51
    w.one(remove_way(OWNER, 52, 4, 51)).unwrap();
    let ev = w.s.outbox().into_iter().find(|e| e.event == "removal-asked").unwrap();
    assert_eq!(ev.to, "david@example.org");
    let r = ev.removal.clone().unwrap();
    assert!(r.hold);
    assert_eq!((r.asker.as_str(), r.until), ("device", asked_at + commonty_accounts_core::signin::DAY));
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    let notice = due.iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
        .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
        .find(|m| m["op"] == "removal").unwrap();
    assert_eq!(notice["way"], "device");
    let token = notice["hold"].as_str().unwrap().to_string();
    // the token names no secret: only keys and times
    assert!(token.len() < 300);
    // opening the link holds nothing
    let page = w.s.handle("GET", "/v1/is-this-you", Some(&format!("t={token}")), b"", w.now, &mut OsRng);
    assert_eq!(page.status, 200);
    assert!(page.body.contains("No, it wasn&#39;t me") || page.body.contains("No, it wasn't me"));
    assert!(w.s.held().is_empty());
    // a changed token holds nothing
    let mut bad = token.clone().into_bytes();
    bad[10] = if bad[10] == b'A' { b'B' } else { b'A' };
    let r = w.call("POST", "/v1/is-this-you", None, format!("t={}", String::from_utf8(bad).unwrap()).as_bytes());
    assert_eq!(r.status, 404);
    // the button holds it, once
    let r = w.call("POST", "/v1/is-this-you", None, format!("t={token}").as_bytes());
    assert_eq!(r.status, 200);
    assert_eq!(w.s.held().len(), 1);
    w.call("POST", "/v1/is-this-you", None, format!("t={token}").as_bytes());
    assert_eq!(w.s.held().len(), 1);
    // after the day, the asking device cannot complete it; the hold survives a restart
    w.now += commonty_accounts_core::signin::DAY;
    refused(w.one(remove_way(OWNER, 52, 5, 51)), "Held");
    let again = w.restarted();
    assert_eq!(again.held().len(), 1);
    // the hold removes nothing and approves nothing: 51 is still listed;
    // while its removal is held it signs nothing, and no way grants on the
    // account; the recovery key still does
    refused(w.one(add_way(OWNER, 51, 5, 53, DEVICE)), "Held");
    refused(w.one(add_way(OWNER, 50, 5, 53, DEVICE)), "Held");
    w.one(add_way(OWNER, OWNER, 5, 53, DEVICE)).unwrap();
    // the recovery key decides: cancels it
    refused(w.one(cancel_removal(OWNER, 50, 6, 51)), "NotSpeaker");
    w.one(cancel_removal(OWNER, OWNER, 6, 51)).unwrap();
    // the link is spent: it holds no new ask
    w.one(remove_way(OWNER, 52, 7, 51)).unwrap();
    let r = w.call("POST", "/v1/is-this-you", None, format!("t={token}").as_bytes());
    assert_ne!(r.status, 200, "an old link holds no new ask");
    // past its expiry, a hold of an ask no longer waiting is forgotten
    assert!(w.s.held().is_empty());
    // the new ask, not held, completes after its day
    w.now += commonty_accounts_core::signin::DAY;
    w.one(remove_way(OWNER, 52, 8, 51)).unwrap();
}

// Within its day, a link used on one ask holds no later ask of the same way
#[test]
fn a_hold_link_is_single_use() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "david@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    w.one(remove_way(OWNER, 50, 3, 51)).unwrap();
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    let token = due.iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
        .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
        .find(|m| m["op"] == "removal").unwrap()["hold"].as_str().unwrap().to_string();
    assert_eq!(w.call("POST", "/v1/is-this-you", None, format!("t={token}").as_bytes()).status, 200);
    w.one(cancel_removal(OWNER, OWNER, 4, 51)).unwrap();
    // asked again in the same second: the old hold, its ask gone, holds nothing
    w.one(remove_way(OWNER, 50, 5, 51)).unwrap();
    assert!(w.s.held().iter().all(|h| h.dead));
    // the spent link: the old hold stays as a record, the new ask is not held
    let r = w.call("POST", "/v1/is-this-you", None, format!("t={token}").as_bytes());
    assert_eq!(r.status, 410);
    assert_eq!(w.s.held().len(), 1);
    w.now += commonty_accounts_core::signin::DAY;
    w.one(remove_way(OWNER, 50, 6, 51)).unwrap();
}

// The recovery key's own asks are told too, without a link: a device contests them
#[test]
fn a_recovery_key_ask_is_told_without_a_hold_link() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "david@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(remove_way(OWNER, OWNER, 2, 50)).unwrap();
    let ev = w.s.outbox().into_iter().find(|e| e.event == "removal-asked").unwrap();
    let r = ev.removal.unwrap();
    assert!(!r.hold);
    assert_eq!(r.asker, "recovery key");
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    let notice = due.iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
        .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
        .find(|m| m["op"] == "removal").unwrap();
    assert_eq!(notice["hold"], Value::Null);
}

// The thief holds a stolen device and the owner's inbox: the owner's removal
// of that device, put on hold from the inbox, keeps it waiting but never
// speaking; the recovery key decides it
#[test]
fn a_stolen_device_with_the_inbox_holds_its_removal_but_never_speaks() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "david@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    w.one(add_way(OWNER, 50, 3, 52, DEVICE)).unwrap();
    // 52 is stolen; the owner removes it from 50
    w.one(remove_way(OWNER, 50, 4, 52)).unwrap();
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    let token = due.iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
        .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
        .find(|m| m["op"] == "removal").unwrap()["hold"].as_str().unwrap().to_string();
    // the thief, in the owner's inbox, holds it
    assert_eq!(w.call("POST", "/v1/is-this-you", None, format!("t={token}").as_bytes()).status, 200);
    // and while held 52 signs nothing: no names-log act, no new way, no
    // removal, no contest, no address change
    refused(w.one(signed(&names_act(OWNER, 2, Action::Heartbeat), 52)), "Held");
    refused(w.one(add_way(OWNER, 52, 5, 53, DEVICE)), "Held");
    refused(w.one(remove_way(OWNER, 52, 5, 50)), "Held");
    let contest = Act::SignIn(Step { account: public(OWNER), by: public(52), seq: 5, change: Change::Contest, proven: true, at: 0 });
    // (it may contest, as every way may: there is nothing to cancel)
    refused(w.one(signed(&contest, 52)), "NotListed");
    refused(email_change(&mut w, OWNER, 52, 1, "thief@example.org"), "Held");
    // after the day neither the asking device nor another of the owner's
    // completes it: the recovery key alone decides a held removal
    w.now += commonty_accounts_core::signin::DAY;
    refused(w.one(remove_way(OWNER, 50, 5, 52)), "Held");
    refused(w.one(remove_way(OWNER, 51, 5, 52)), "Held");
    w.one(remove_way(OWNER, OWNER, 5, 52)).unwrap();
    refused(w.one(signed(&names_act(OWNER, 2, Action::Heartbeat), 52)), "NotSpeaker");
    let st = w.s.state().clone();
    let i = commonty_accounts_core::signin::find(&st.signin, &public(OWNER)).unwrap();
    assert!(!commonty_accounts_core::signin::listed(&st.signin.accounts[i].ways, &public(52)));
}


// A way whose removal is asked, held or not, never moves where "Is this
// you?" goes, and adds nothing
#[test]
fn a_target_moves_no_address_and_adds_nothing() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "david@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    // the recovery key's first ask: contestable, and still the target redirects nothing
    w.one(remove_way(OWNER, OWNER, 3, 51)).unwrap();
    refused(email_change(&mut w, OWNER, 51, 1, "thief@example.org"), "Waiting");
    refused(w.one(add_way(OWNER, 51, 4, 52, DEVICE)), "Waiting");
    refused(w.one(signed(&names_act(OWNER, 2, Action::Invite(public(9))), 51)), "Waiting");
    // the device it was asked of contests it; then it may again
    let contest = Act::SignIn(Step { account: public(OWNER), by: public(51), seq: 4, change: Change::Contest, proven: true, at: 0 });
    w.one(signed(&contest, 51)).unwrap();
    email_change(&mut w, OWNER, 51, 1, "new@example.org").unwrap();
}

// A thief's device asks to remove the owner's; the owner holds it from the
// inbox: the owner's device waits, and the thief's grants, redirects and
// removes nothing until the recovery key decides
#[test]
fn a_held_ask_freezes_the_way_that_asked() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "david@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    w.one(add_way(OWNER, 50, 3, 52, DEVICE)).unwrap();
    // 52 is stolen: it asks to remove 50
    w.one(remove_way(OWNER, 52, 4, 50)).unwrap();
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    let token = due.iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
        .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
        .find(|m| m["op"] == "removal").unwrap()["hold"].as_str().unwrap().to_string();
    assert_eq!(w.call("POST", "/v1/is-this-you", None, format!("t={token}").as_bytes()).status, 200);
    refused(w.one(add_way(OWNER, 52, 5, 53, DEVICE)), "Held");
    refused(w.one(remove_way(OWNER, 52, 5, 51)), "Held");
    refused(email_change(&mut w, OWNER, 52, 1, "thief@example.org"), "Held");
    // while held nothing is granted on the account but by the recovery key,
    // which decides
    refused(w.one(add_way(OWNER, 51, 5, 54, DEVICE)), "Held");
    w.one(add_way(OWNER, OWNER, 5, 54, DEVICE)).unwrap();
    w.one(cancel_removal(OWNER, OWNER, 6, 50)).unwrap();
    w.one(remove_way(OWNER, 51, 7, 52)).unwrap();
}

// For a week after the address changes, the address it was changed from
// hears of removals asked too
#[test]
fn a_changed_address_hides_no_removal() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "david@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    email_change(&mut w, OWNER, 51, 1, "thief@example.org").unwrap();
    w.one(remove_way(OWNER, 51, 3, 50)).unwrap();
    let mut to: Vec<String> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked").map(|e| e.to).collect();
    to.sort();
    assert_eq!(to, vec!["david@example.org".to_string(), "thief@example.org".to_string()]);
    // and the restart keeps it
    assert_eq!(w.restarted().outbox().len(), w.s.outbox().len());
}

// A double change (A to B to C) leaves A hearing of removals and of the
// second change; at most PREV_EMAILS addresses changed away from a week
#[test]
fn a_double_address_change_hides_nothing() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "a@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    let every = commonty_accounts_worker::service::EMAIL_EVERY;
    email_change(&mut w, OWNER, 51, 1, "b@example.org").unwrap();
    // one change in ten minutes
    refused(email_change(&mut w, OWNER, 51, 2, "c@example.org"), "Waiting");
    w.now += every;
    email_change(&mut w, OWNER, 51, 2, "c@example.org").unwrap();
    let changed: Vec<String> = w.s.outbox().into_iter().filter(|e| e.event == "address-changed").map(|e| e.to).collect();
    // A hears: one notice waits for it, and a second change while it is
    // unsent adds none (back and forth sends no more)
    assert_eq!(changed.iter().filter(|t| *t == "a@example.org").count(), 1, "A hears, once while unsent");
    w.one(remove_way(OWNER, 51, 3, 50)).unwrap();
    let mut to: Vec<String> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked").map(|e| e.to).collect();
    to.sort();
    assert_eq!(to, vec!["a@example.org", "b@example.org", "c@example.org"]);
    // bounded: the ninth change within the week waits
    let mut seq = 3;
    loop {
        w.now += every;
        if email_change(&mut w, OWNER, 51, seq, &format!("x{seq}@example.org")).is_err() {
            break;
        }
        seq += 1;
        assert!(seq < 20);
    }
    assert_eq!(seq, 9, "eight addresses changed away from in all");
    // changing back to one already on the list always works
    w.now += every;
    email_change(&mut w, OWNER, 51, seq, "a@example.org").unwrap();
    seq += 1;
    // a stored row of the first shape, one address, still loads
    let mut stored: Vec<(String, String)> = w.store.0.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (k, v) in stored.iter_mut() {
        if k.starts_with("v:") {
            *v = serde_json::to_string(&("a@example.org", w.now + 100)).unwrap();
        }
    }
    Service::restore(fleet(), vec![], stored).unwrap();
    // a week later the old ones are forgotten and changes go on
    w.now += commonty_accounts_core::signin::WAIT;
    email_change(&mut w, OWNER, 51, seq, "later@example.org").unwrap();
}

// A stolen device that set an address gets no hold link there for its own
// removal: the owner's address still does
#[test]
fn no_hold_link_to_an_address_the_target_set() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "a@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    // 51 (stolen) sets the thief's address; the owner sets it back
    email_change(&mut w, OWNER, 51, 1, "thief@example.org").unwrap();
    w.now += commonty_accounts_worker::service::EMAIL_EVERY;
    email_change(&mut w, OWNER, 50, 2, "a@example.org").unwrap();
    w.one(remove_way(OWNER, 50, 3, 51)).unwrap();
    let asks: Vec<(String, bool)> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked")
        .map(|e| (e.to, e.removal.unwrap().hold)).collect();
    // ("a" was set back to the sign-up address: it keeps its first setter,
    // no one's, so it gets the link)
    assert!(asks.contains(&("a@example.org".to_string(), true)));
    assert!(asks.contains(&("thief@example.org".to_string(), false)), "{asks:?}");
}

// An address a way the target added set still gets the link: the line of
// adds holds the owner's own devices too (a phone approved the laptop), so
// it counts as no one's; the worst case is the recovery key deciding
#[test]
fn an_address_the_targets_ways_set_still_gets_the_link() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "a@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    // 51 (stolen) adds 52, which adds 53; 53 sets the thief's address
    w.one(add_way(OWNER, 51, 3, 52, DEVICE)).unwrap();
    w.one(add_way(OWNER, 52, 4, 53, DEVICE)).unwrap();
    email_change(&mut w, OWNER, 53, 1, "thief@example.org").unwrap();
    w.now += commonty_accounts_worker::service::EMAIL_EVERY;
    email_change(&mut w, OWNER, 50, 2, "a@example.org").unwrap();
    w.one(remove_way(OWNER, 50, 5, 51)).unwrap();
    let asks: Vec<(String, bool)> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked")
        .map(|e| (e.to, e.removal.unwrap().hold)).collect();
    // ("a" was set back to the sign-up address: it keeps its first setter,
    // no one's, so it gets the link)
    assert!(asks.contains(&("a@example.org".to_string(), true)));
    // here the owner's asking device approved the stolen one, so the
    // stolen device's line is the asker's too: no link there either
    assert!(asks.contains(&("thief@example.org".to_string(), false)), "{asks:?}");
}

// Nor to an address the asker set: a stolen device asking to remove the
// owner's cannot hold its own ask from its own address
#[test]
fn no_hold_link_to_an_address_the_asker_set() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "a@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    email_change(&mut w, OWNER, 51, 1, "thief@example.org").unwrap();
    w.one(remove_way(OWNER, 51, 3, 50)).unwrap();
    let asks: Vec<(String, bool)> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked")
        .map(|e| (e.to, e.removal.unwrap().hold)).collect();
    assert!(asks.contains(&("a@example.org".to_string(), true)), "{asks:?}");
    assert!(asks.contains(&("thief@example.org".to_string(), false)), "{asks:?}");
}

// Nor to an address a way the asker added set: a stolen device's passkey
// setting the address gives it no hold of its own ask
#[test]
fn no_hold_link_to_an_address_the_askers_ways_set() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "a@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    // 51 (stolen) adds 52, which sets the thief's address; 51 asks to remove 50
    w.one(add_way(OWNER, 51, 3, 52, DEVICE)).unwrap();
    email_change(&mut w, OWNER, 52, 1, "thief@example.org").unwrap();
    w.one(remove_way(OWNER, 51, 4, 50)).unwrap();
    let asks: Vec<(String, bool)> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked")
        .map(|e| (e.to, e.removal.unwrap().hold)).collect();
    assert!(asks.contains(&("a@example.org".to_string(), true)), "{asks:?}");
    assert!(asks.contains(&("thief@example.org".to_string(), false)), "{asks:?}");
    // and the line is known again after a restart
    let again = w.restarted();
    assert_eq!(again.outbox().len(), w.s.outbox().len());
}

// An address set by a way the asker added long before the ask (the owner's
// own device, approved by a phone later stolen) still gets the link
#[test]
fn an_address_set_by_a_way_the_asker_added_long_ago_gets_the_link() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "a@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    // the phone (50) approved the laptop (51) and the tablet (52) long ago;
    // the tablet set the address
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    w.one(add_way(OWNER, 50, 3, 52, DEVICE)).unwrap();
    email_change(&mut w, OWNER, 52, 1, "owner@example.org").unwrap();
    w.now += 2 * commonty_accounts_core::signin::WAIT;
    // the phone is stolen and asks to remove the laptop: the owner's address
    // still gets the link
    w.one(remove_way(OWNER, 50, 4, 51)).unwrap();
    let asks: Vec<(String, bool)> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked")
        .map(|e| (e.to, e.removal.unwrap().hold)).collect();
    assert!(asks.contains(&("owner@example.org".to_string(), true)), "{asks:?}");
}

// A way the asker added long ago that sets the address lately is the
// asker's own: no hold link there
#[test]
fn a_way_the_asker_added_long_ago_setting_the_address_lately_gets_no_link() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "a@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    // 51 (to be stolen) adds 52 early; eight days later 52 sets the thief's address
    w.one(add_way(OWNER, 51, 3, 52, DEVICE)).unwrap();
    w.now += commonty_accounts_core::signin::WAIT + 86400;
    email_change(&mut w, OWNER, 52, 1, "thief@example.org").unwrap();
    w.one(remove_way(OWNER, 51, 4, 50)).unwrap();
    let asks: Vec<(String, bool)> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked")
        .map(|e| (e.to, e.removal.unwrap().hold)).collect();
    assert!(asks.contains(&("thief@example.org".to_string(), false)), "{asks:?}");
    assert!(asks.contains(&("a@example.org".to_string(), true)), "{asks:?}");
}

// A stolen device cannot take over the owner's address by "changing" it to
// itself, or away and back: the owner's address keeps its link
#[test]
fn a_stolen_device_cannot_take_over_the_owners_address() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "o@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    // 51 is stolen: O to O is refused; O to A and back keeps O's first setter
    refused(email_change(&mut w, OWNER, 51, 1, "o@example.org"), "Taken");
    email_change(&mut w, OWNER, 51, 2, "a@example.org").unwrap();
    w.now += commonty_accounts_worker::service::EMAIL_EVERY;
    email_change(&mut w, OWNER, 51, 3, "o@example.org").unwrap();
    w.one(remove_way(OWNER, 51, 3, 50)).unwrap();
    let asks: Vec<(String, bool)> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked")
        .map(|e| (e.to, e.removal.unwrap().hold)).collect();
    assert!(asks.contains(&("o@example.org".to_string(), true)), "{asks:?}");
    assert!(asks.contains(&("a@example.org".to_string(), false)), "{asks:?}");
    assert_eq!(asks.iter().filter(|(a, _)| a == "o@example.org").count(), 1, "one notice per address");
}

// Two accounts sharing an address each get their own address-change notice
#[test]
fn a_shared_address_hears_of_each_accounts_change() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "family@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 2, Action::Invite(public(1))), 50)], json!({ "email": "family@example.org", "code": code() }))
        .unwrap();
    w.one(signed(&names_act(1, 1, Action::Claim(name("ann"))), 1)).unwrap();
    w.one(register(1, 1, 1, 60)).unwrap();
    email_change(&mut w, OWNER, 50, 1, "david@example.org").unwrap();
    email_change(&mut w, 1, 60, 1, "ann@example.org").unwrap();
    let to_family: Vec<Option<String>> = w.s.outbox().into_iter()
        .filter(|e| e.event == "address-changed" && e.to == "family@example.org").map(|e| e.username).collect();
    assert_eq!(to_family.len(), 2, "{to_family:?}");
}

// The owner's address with its domain in other case is the same address
#[test]
fn the_owners_address_in_other_domain_case_is_the_same() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "owner@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    refused(email_change(&mut w, OWNER, 50, 1, "owner@EXAMPLE.org"), "Taken");
    assert!(commonty_accounts_worker::service::same_address("a@B.org", "a@b.org"));
    assert!(!commonty_accounts_worker::service::same_address("a+x@b.org", "a@b.org"), "a +tag may be another mailbox");
    assert!(!commonty_accounts_worker::service::same_address("A@b.org", "a@b.org"), "the local part is exact");
}

// The sign-up address is no way's, for good: a stolen device that moves the
// address away and back after a week does not make it its own
#[test]
fn the_signup_address_stays_no_ones() {
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "o@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(add_way(OWNER, 50, 2, 51, DEVICE)).unwrap();
    email_change(&mut w, OWNER, 51, 1, "away@example.org").unwrap();
    w.now += commonty_accounts_core::signin::WAIT + 600;
    email_change(&mut w, OWNER, 51, 2, "o@example.org").unwrap();
    w.one(remove_way(OWNER, 51, 3, 50)).unwrap();
    let asks: Vec<(String, bool)> = w.s.outbox().into_iter().filter(|e| e.event == "removal-asked")
        .map(|e| (e.to, e.removal.unwrap().hold)).collect();
    assert!(asks.contains(&("o@example.org".to_string(), true)), "{asks:?}");
}

// an organisation's founding: its key made from the founding, never sent
fn found(seq: u64, n: &str) -> (Signed, Key) {
    let k = commonty_accounts_worker::wire::org_key(&fleet(), &public(OWNER), seq, n.as_bytes());
    (signed(&names_act(OWNER, seq, Action::Found(name(n), k)), OWNER), k)
}

#[test]
fn founding_an_organisation_takes_a_name_and_a_made_key() {
    let mut w = World::new();
    owner_in(&mut w);
    // a key the client picks is refused: the Worker makes it
    let mine = signed(&names_act(OWNER, 2, Action::Found(name("acme"), public(77))), OWNER);
    refused(w.one(mine), "malformed");
    let (s, k) = found(2, "acme");
    w.one(s).unwrap();
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert!(st.names.accounts.iter().any(|a| a.key == k));
    // the names table follows the new name
    assert_eq!(w.store.0.get("s:dir").map(String::as_str), Some("1"));
    // the same name again is held
    let (again, _) = found(3, "acme");
    refused(w.one(again), "NameHeld");
}

#[test]
fn a_held_name_is_not_founded_over() {
    let mut w = World::new();
    owner_in(&mut w);
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(1))), OWNER)).unwrap();
    w.hold(1, "acme").unwrap();
    let (s, _) = found(3, "acme");
    refused(w.one(s), "HeldByOther");
}

#[test]
fn the_fleet_key_founds_nothing() {
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    let k = commonty_accounts_worker::wire::org_key(&fleet(), &fleet(), 2, b"acme");
    refused(w.one(by_admin(&admin(), &fleet_act(2, Action::Found(name("acme"), k)))), "bad signature");
}

// access records (orgs.rs): a change signed by device `by` of `account`,
// at the names log's end as `w` holds it
fn change(w: &World, record: &Key, index: u64, account: u8, by: u8, op: Value) -> Value {
    let recs = w.records();
    let head = recs.last().map(|r| r.hash.clone()).unwrap_or_default();
    change_at(record, index, account, by, op, recs.len() as u64, &head, w.now)
}

#[allow(clippy::too_many_arguments)]
fn change_at(record: &Key, index: u64, account: u8, by: u8, op: Value, names: u64, head: &str, at: u64) -> Value {
    use commonty_accounts_worker::orgs::{change_bytes, Seen};
    let op = op.to_string();
    let h = if head.is_empty() { [0u8; 32] } else { commonty_accounts_worker::wire::hex32(head).unwrap() };
    let seen = Seen { names, head: h, at };
    let sig = signing(by).sign(&change_bytes(&fleet(), record, index, &public(account), &public(by), &op, &seen));
    json!({ "record": hex::encode(record), "index": index, "account": hex::encode(public(account)),
            "by": hex::encode(public(by)), "op": op, "names": names, "head": head, "at": at,
            "signature": hex::encode(sig.to_bytes()) })
}

// a record read as `account` (a page signed by its way `by`)
fn read_as(w: &mut World, rec: &Key, account: u8, by: u8) -> Result<Value, (u16, String)> {
    use commonty_accounts_worker::orgs::page_bytes;
    let at = w.now;
    let sig = signing(by).sign(&page_bytes(&fleet(), rec, 0, &public(account), &public(by), at));
    w.post("/v1/access/read", json!({ "record": hex::encode(rec), "from": 0, "account": hex::encode(public(account)),
        "by": hex::encode(public(by)), "at": at, "signature": hex::encode(sig.to_bytes()) }))
}

fn org_rec(whose: &Key) -> Key {
    commonty_accounts_worker::orgs::record_id(&fleet(), whose)
}

fn mine(w: &mut World, account: u8, by: u8) -> Value {
    use commonty_accounts_worker::orgs::mine_bytes;
    let at = w.now;
    let sig = signing(by).sign(&mine_bytes(&fleet(), &public(account), &public(by), at));
    ask(w, "/v1/access/mine", json!({ "account": hex::encode(public(account)), "by": hex::encode(public(by)),
        "at": at, "signature": hex::encode(sig.to_bytes()) })).unwrap()
}

// the owner, ann (registered with device 51) and the organisation acme
fn org_world() -> (World, Key) {
    let mut w = World::new();
    owner_in(&mut w);
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(1))), OWNER)).unwrap();
    w.one(signed(&names_act(1, 1, Action::Claim(name("ann"))), 1)).unwrap();
    w.one(register(1, 2, 1, 51)).unwrap();
    let (s, acme) = found(3, "acme");
    w.one(s).unwrap();
    (w, acme)
}

#[test]
fn an_organisations_access_record_is_kept_checked_and_restored() {
    let (mut w, acme) = org_world();
    let rec = org_rec(&acme);
    // only the founder starts it
    refused(w.post("/v1/access", change(&w, &rec, 0, 1, 51, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))), "NotAllowed");
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    // one record per organisation
    // one record per organisation: no other id is taken for it
    refused(w.post("/v1/access", change(&w, &[0x43; 32], 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))), "Record");
    // ann gets Write on Git only
    let g = json!({"do": "grant", "who": {"person": hex::encode(public(1))}, "rung": "write", "at": {"service": "git"}});
    w.post("/v1/access", change(&w, &rec, 1, OWNER, 50, g.clone())).unwrap();
    // the same index again, a key nobody has, a signature by someone else's device
    refused(w.post("/v1/access", change(&w, &rec, 1, OWNER, 50, json!({"do": "leave"}))), "Index");
    refused(w.post("/v1/access", change(&w, &rec, 2, OWNER, 50, json!({"do": "add", "key": hex::encode([9u8; 32]), "role": "member"}))), "NoAccount");
    refused(w.post("/v1/access", change(&w, &rec, 2, OWNER, 51, json!({"do": "addTeam", "name": "Ops"}))), "NotSpeaker");
    // ann may not raise herself
    refused(w.post("/v1/access", change(&w, &rec, 2, 1, 51, json!({"do": "grant", "who": {"person": hex::encode(public(1))}, "rung": "manage", "at": "everything"}))), "Itself");
    w.post("/v1/access", change(&w, &rec, 2, OWNER, 50, json!({"do": "addTeam", "name": "Ops"}))).unwrap();
    // ann lists it as hers
    let list = mine(&mut w, 1, 51);
    assert_eq!(list[0]["record"], hex::encode(rec));
    assert_eq!(list[0]["kind"], "work");

    // its people read it, and check it whole against the names log; a
    // stranger to it is told nothing
    let v = read_as(&mut w, &rec, 1, 51).unwrap();
    assert_eq!(v["count"], 3);
    let changes: Vec<commonty_accounts_worker::orgs::Stored> = serde_json::from_value(v["changes"].clone()).unwrap();
    let ch = commonty_accounts_worker::orgs::check_chain(&fleet(), Some(&admins()), &w.records(), &rec, &changes, w.now).unwrap();
    use commonty_accounts_core::access::{allows, Rung, Service, Where};
    assert!(allows(&ch.access, &public(1), &Where::Service(Service::Git), Rung::Write));
    assert!(!allows(&ch.access, &public(1), &Where::Service(Service::Files), Rung::Read));
    // a change altered after the fact does not check
    let mut bad = changes.clone();
    bad[1].change.op = bad[1].change.op.replace("write", "manage");
    assert!(commonty_accounts_worker::orgs::check_chain(&fleet(), Some(&admins()), &w.records(), &rec, &bad, w.now).is_err());

    // the object restarts with it, from its snapshot, and takes the next change
    let back = w.restarted();
    let mut w2 = World { s: back, store: Store(w.store.0.clone()), now: w.now };
    assert_eq!(read_as(&mut w2, &rec, 1, 51).unwrap()["changes"], v["changes"]);
    w2.post("/v1/access", change(&w2, &rec, 3, OWNER, 50, json!({"do": "addTeam", "name": "Two"}))).unwrap();
    // a record whose snapshot does not read is quarantined: never changed,
    // read by nobody it cannot vouch for, and its id never taken again; the
    // rest serve on
    let mut broken = w.store.0.clone();
    broken.insert(format!("~s:{}", hex::encode(rec)), json!({ "whose": hex::encode(acme) }).to_string());
    let back = commonty_accounts_worker::service::Service::restore(fleet(), vec![], broken.into_iter().collect()).unwrap();
    let mut w3 = World { s: back, store: Store::default(), now: w.now };
    refused(read_as(&mut w3, &rec, 1, 51), "NotHolder");
    assert!(w3.records().len() == w.records().len());
    refused(w3.post("/v1/access", change(&w3, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))), "Index");
    refused(w3.post("/v1/access", change(&w3, &rec, 0, OWNER, 50, json!({"do": "addTeam", "name": "Two"}))), "Quarantined");
}

#[test]
fn a_records_snapshot_keeps_room_for_take_backs() {
    let (mut w, acme) = org_world();
    let rec = org_rec(&acme);
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    w.s.access.snapshot_max = Some(12_000);
    // grants on things until the snapshot and its room would not fit
    let mut i = 1;
    let err = loop {
        let mut t = [0u8; 32];
        t[0] = i as u8;
        let g = json!({"do": "grant", "who": {"person": hex::encode(public(1))}, "rung": "read", "at": {"thing": ["files", hex::encode(t)]}});
        match w.post("/v1/access", change(&w, &rec, i, OWNER, 50, g)) {
            Ok(_) => i += 1,
            Err(e) => break e,
        }
        assert!(i < 100, "never full");
    };
    assert!(err.1.contains("Full"), "{err:?}");
    // a take-back still goes through, whatever room it takes
    w.post("/v1/access", change(&w, &rec, i, OWNER, 50, json!({"do": "remove", "key": hex::encode(public(1))}))).unwrap();
}

#[test]
fn a_personal_record_is_its_persons_own() {
    let (mut w, _) = org_world();
    let rec = org_rec(&public(1));
    refused(w.post("/v1/access", change(&w, &org_rec(&public(OWNER)), 0, 1, 51, json!({"do": "create", "kind": "personal", "whose": hex::encode(public(OWNER))}))), "NotAllowed");
    w.post("/v1/access", change(&w, &rec, 0, 1, 51, json!({"do": "create", "kind": "personal", "whose": hex::encode(public(1))}))).unwrap();
    // ann shares one repository with the owner: a grant on one thing
    let repo = [0xaa; 32];
    w.post("/v1/access", change(&w, &rec, 1, 1, 51, json!({"do": "grant", "who": {"person": hex::encode(public(OWNER))}, "rung": "comment", "at": {"thing": ["git", hex::encode(repo)]}}))).unwrap();
    let list = mine(&mut w, OWNER, 50);
    assert!(list.as_array().unwrap().iter().any(|r| r["record"] == hex::encode(rec)));
    // malformed changes are refused before any rule
    refused(w.post("/v1/access", change(&w, &rec, 2, 1, 51, json!({"do": "grant", "who": {"person": "zz"}, "rung": "write", "at": "everything"}))), "malformed");
    refused(w.post("/v1/access", change(&w, &rec, 2, 1, 51, json!({"do": "nothing"}))), "malformed");
}

#[test]
fn nobody_unproven_learns_which_records_exist() {
    let (mut w, acme) = org_world();
    let rec = org_rec(&acme);
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    // a stranger's key (not a member) asking to start acme's record again, and
    // another organisation that has none: the same answer
    let stranger = |w: &World, whose: Key| change(w, &org_rec(&whose), 0, 9, 9, json!({"do": "create", "kind": "work", "whose": hex::encode(whose)}));
    let a = w.post("/v1/access", stranger(&w, acme)).unwrap_err();
    let b = w.post("/v1/access", stranger(&w, [0x99; 32])).unwrap_err();
    assert_eq!(a, b);
    // a signature that does not check: the same answer whatever it names
    let mut bad = change(&w, &org_rec(&acme), 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}));
    bad["signature"] = json!(hex::encode([0u8; 64]));
    let c = w.post("/v1/access", bad.clone()).unwrap_err();
    bad["op"] = json!(json!({"do": "create", "kind": "work", "whose": hex::encode([0x99; 32])}).to_string());
    assert_eq!(c, w.post("/v1/access", bad).unwrap_err());
}

#[test]
fn a_change_is_judged_where_its_signer_stood_or_later() {
    let (mut w, acme) = org_world();
    let rec = org_rec(&acme);
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    let recs = w.records();
    // a head that is not the log's, a position beyond it, a time far off
    let op = json!({"do": "addTeam", "name": "Ops"});
    refused(w.post("/v1/access", change_at(&rec, 1, OWNER, 50, op.clone(), recs.len() as u64, &hex::encode([1u8; 32]), w.now)), "Names");
    refused(w.post("/v1/access", change_at(&rec, 1, OWNER, 50, op.clone(), recs.len() as u64 + 1, "", w.now)), "Names");
    let head = recs.last().unwrap().hash.clone();
    refused(w.post("/v1/access", change_at(&rec, 1, OWNER, 50, op.clone(), recs.len() as u64, &head, w.now + 10_000)), "Time");
    // an older position is fine: the Worker judges it at the log's end
    let older = recs.len() as u64 - 1;
    w.post("/v1/access", change_at(&rec, 1, OWNER, 50, op, older, &recs[older as usize - 1].hash, w.now)).unwrap();

    // a Worker that judged a change before its place: the record does not check
    let v = read_as(&mut w, &rec, OWNER, 50).unwrap();
    let mut changes: Vec<commonty_accounts_worker::orgs::Stored> = serde_json::from_value(v["changes"].clone()).unwrap();
    assert!(commonty_accounts_worker::orgs::check_chain(&fleet(), Some(&admins()), &recs, &rec, &changes, w.now).is_ok());
    changes[1].names_at = older - 1;
    assert!(commonty_accounts_worker::orgs::check_chain(&fleet(), Some(&admins()), &recs, &rec, &changes, w.now).is_err());
}

#[test]
fn a_removed_devices_change_is_refused_however_old_its_place() {
    let (mut w, acme) = org_world();
    let rec = org_rec(&acme);
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    comes_in(&mut w, &rec, 1, 1, 51, json!({"do": "add", "key": hex::encode(public(1)), "role": "admin"}));
    let before = w.records();
    // ann's device 51 is removed from her account
    let st = check_log(fleet(), &admins(), &before).unwrap();
    let seq = st.signin.accounts.iter().find(|a| a.account == public(1)).unwrap().last + 1;
    w.one(remove_way(1, 1, seq, 51)).unwrap();
    w.now += commonty_accounts_core::signin::WAIT;
    w.one(remove_way(1, 1, seq + 1, 51)).unwrap();
    // signed as if before the removal: still judged after it
    let n = before.len() as u64;
    refused(
        w.post("/v1/access", change_at(&rec, 2, 1, 51, json!({"do": "addTeam", "name": "x"}), n, &before[n as usize - 1].hash, w.now)),
        "NotSpeaker",
    );
}

#[test]
fn a_change_dated_after_the_workers_time_is_refused() {
    let (mut w, acme) = org_world();
    let rec = org_rec(&acme);
    let recs = w.records();
    let head = recs.last().unwrap().hash.clone();
    let create = json!({"do": "create", "kind": "work", "whose": hex::encode(acme)});
    refused(w.post("/v1/access", change_at(&rec, 0, OWNER, 50, create.clone(), recs.len() as u64, &head, w.now + 1)), "Time");
    w.post("/v1/access", change_at(&rec, 0, OWNER, 50, create, recs.len() as u64, &head, w.now)).unwrap();
    // what it took checks for everyone after, a later names record included
    w.now += 10;
    w.one(signed(&names_act(OWNER, 4, Action::Invite(public(7))), OWNER)).unwrap();
    let v = read_as(&mut w, &rec, OWNER, 50).unwrap();
    let changes: Vec<commonty_accounts_worker::orgs::Stored> = serde_json::from_value(v["changes"].clone()).unwrap();
    assert!(commonty_accounts_worker::orgs::check_chain(&fleet(), Some(&admins()), &w.records(), &rec, &changes, w.now).is_ok());
}

#[test]
fn a_day_of_changes_is_bounded_but_take_backs_never_are() {
    use commonty_accounts_worker::orgs::{day_full, Change, Stored, DAY, DAY_CHANGES};
    let at = 10 * DAY;
    let mk = |op: Value, at: u64| Stored {
        change: Change {
            record: String::new(),
            index: 0,
            account: String::new(),
            by: String::new(),
            op: op.to_string(),
            names: 0,
            head: String::new(),
            at,
            signature: String::new(),
        },
        names_at: 0,
        hash: String::new(),
        attest: String::new(),
    };
    let team = json!({"do": "addTeam", "name": "x"});
    let back = json!({"do": "leave"});
    let mut changes: Vec<Stored> = (0..DAY_CHANGES - 1).map(|_| mk(team.clone(), at)).collect();
    assert!(!day_full(&changes, at));
    changes.extend((0..5000).map(|_| mk(back.clone(), at)));
    assert!(!day_full(&changes, at));
    changes.push(mk(team.clone(), at));
    assert!(day_full(&changes, at));
    // a day later there is room again
    assert!(!day_full(&changes, at + DAY + 1));
}

#[test]
fn records_are_read_by_their_people_a_page_at_a_time_and_keep_their_place() {
    use commonty_accounts_worker::orgs::{check_chain, Stored, PAGE};
    let (mut w, acme) = org_world();
    let rec = org_rec(&acme);
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    // more changes than a page
    for i in 1..=PAGE + 2 {
        let op = if i % 2 == 1 { json!({"do": "addTeam", "name": format!("t{i}")}) } else { json!({"do": "dropTeam", "team": i / 2 - 1}) };
        w.post("/v1/access", change(&w, &rec, i, OWNER, 50, op)).unwrap();
    }
    let first = read_as(&mut w, &rec, OWNER, 50).unwrap();
    assert_eq!(first["count"], PAGE + 3);
    assert_eq!(first["changes"].as_array().unwrap().len() as u64, PAGE);
    // someone not in it is told nothing, a member of the fleet or not
    refused(read_as(&mut w, &rec, 1, 51), "NotHolder");
    refused(read_as(&mut w, &rec, 9, 9), "NotSpeaker");

    // the Worker's clock goes back: the next names record still comes after
    // every access change, so the record keeps checking
    w.now -= 100;
    w.one(signed(&names_act(OWNER, 4, Action::Invite(public(7))), OWNER)).unwrap();
    let mut all: Vec<Stored> = Vec::new();
    let sign = |w: &World, from: u64| {
        let sig = signing(50).sign(&commonty_accounts_worker::orgs::page_bytes(&fleet(), &rec, from, &public(OWNER), &public(50), w.now));
        json!({ "record": hex::encode(rec), "from": from, "account": hex::encode(public(OWNER)), "by": hex::encode(public(50)), "at": w.now, "signature": hex::encode(sig.to_bytes()) })
    };
    while (all.len() as u64) < PAGE + 3 {
        let body = sign(&w, all.len() as u64);
        let v = w.post("/v1/access/read", body).unwrap();
        all.extend(serde_json::from_value::<Vec<Stored>>(v["changes"].clone()).unwrap());
    }
    let now = w.now + 100;
    assert!(check_chain(&fleet(), Some(&admins()), &w.records(), &rec, &all, now).is_ok());
    // a device whose clock is far behind the changes refuses them
    assert!(check_chain(&fleet(), Some(&admins()), &w.records(), &rec, &all, 0).is_err());
}

// Sharing and MLS use the same recovery permission table as the names
// log. A pending device may read, but cannot grant; an emailed hold freezes
// its use as well, without stopping the recovery key from deciding.
#[test]
fn sharing_and_key_distribution_obey_pending_removals_and_email_holds() {
    use commonty_accounts_worker::{mls, orgs, mailside::MailSide};
    use commonty_accounts_core::access::Where;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({"email": "david@example.org"})).unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(1))), OWNER)).unwrap();
    w.one(signed(&names_act(1, 1, Action::Claim(name("ann"))), 1)).unwrap();
    w.one(register(1, 2, 1, 51)).unwrap();
    let (s, acme) = found(3, "acme");
    w.one(s).unwrap();
    let rec = org_rec(&acme);
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    w.one(add_way(OWNER, 50, 2, 52, DEVICE)).unwrap();
    w.one(remove_way(OWNER, 52, 3, 50)).unwrap();
    let grant = json!({"do": "grant", "who": {"person": hex::encode(public(1))}, "rung": "write", "at": {"service": "git"}});
    refused(w.post("/v1/access", change(&w, &rec, 1, OWNER, 50, grant.clone())), "Waiting");
    assert_eq!(read_as(&mut w, &rec, OWNER, 50).unwrap()["count"], 1);
    assert_eq!(mine(&mut w, OWNER, 50).as_array().unwrap().len(), 1);
    let sign_mls = |w: &World, verb: &str, payload: &[u8], mut body: Value| {
        let sig = signing(50).sign(&mls::request_bytes(&fleet(), verb, &public(OWNER), &public(50), w.now, payload));
        body["account"] = json!(hex::encode(public(OWNER)));
        body["by"] = json!(hex::encode(public(50)));
        body["at"] = json!(w.now);
        body["signature"] = json!(hex::encode(sig.to_bytes()));
        body
    };
    let publish = |w: &World| sign_mls(w, "publish", &mls::publish_payload(&[vec![1]], None), json!({"kps": [B64.encode([1])]}));
    w.post("/v1/mls/keypackages", publish(&w)).unwrap();
    let place = mls::place_bytes(&Where::Everything);
    let take = sign_mls(&w, "take", &mls::take_payload(&rec, &place, &[public(50)]), json!({"record": hex::encode(rec), "place": hex::encode(&place), "ways": [hex::encode(public(50))]}));
    refused(w.post("/v1/mls/keypackages/take", take), "Waiting");
    // Checking a record received from an untrusted relay also rejects the
    // pending way's signed grant, even when it references the newest log.
    let denied: orgs::Change = serde_json::from_value(change(&w, &rec, 1, OWNER, 50, grant.clone())).unwrap();
    assert!(format!("{:?}", orgs::admit(&fleet(), w.s.state(), None, &denied, w.now)).contains("Waiting"));
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    let notice = due.iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
        .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
        .find(|m| m["op"] == "removal").unwrap();
    let token = notice["hold"].as_str().unwrap();
    assert_eq!(w.call("POST", "/v1/is-this-you", None, format!("t={token}").as_bytes()).status, 200);
    refused(read_as(&mut w, &rec, OWNER, 50), "Held");
    let sig = signing(50).sign(&orgs::mine_bytes(&fleet(), &public(OWNER), &public(50), w.now));
    refused(w.post("/v1/access/mine", json!({"account": hex::encode(public(OWNER)), "by": hex::encode(public(50)), "at": w.now, "signature": hex::encode(sig.to_bytes())})), "Held");
    refused(w.post("/v1/mls/keypackages", publish(&w)), "Held");
    refused(w.post("/v1/access", change(&w, &rec, 1, OWNER, 52, grant.clone())), "Held");
    // A hold survives restart, and the recovery key remains authoritative.
    w.s = w.restarted();
    refused(read_as(&mut w, &rec, OWNER, 50), "Held");
    w.post("/v1/access", change(&w, &rec, 1, OWNER, OWNER, grant)).unwrap();
    w.one(cancel_removal(OWNER, OWNER, 4, 50)).unwrap();
    assert_eq!(read_as(&mut w, &rec, OWNER, 50).unwrap()["count"], 2);
    w.post("/v1/mls/keypackages", publish(&w)).unwrap();
}

#[test]
fn signed_ban_keeps_recovery_and_export_and_orders_extension_before_purge() {
    use commonty_accounts_core::policy::{self, Purpose, EXPORT_SECONDS};
    let mut w = World::new();
    owner_in(&mut w);
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(2))), 50)).unwrap();
    w.one(signed(&names_act(2, 1, Action::Claim(name("member-two"))), 2)).unwrap();
    w.one(register(2, 1, 3, 4)).unwrap();
    let change = |seq, change| Act::Policy(policy::Entry { signer: public(OWNER), target: public(2), seq, change });
    let ban = change(1, policy::Change::Ban { at: w.now });
    refused(w.one(signed(&ban, 4)), "NotSpeaker");
    let mut forged = signed(&ban, 50);
    forged.policy_time = Some(w.now + 1);
    refused(w.one(forged), "bad signature");
    w.one(signed(&ban, 50)).unwrap();
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert!(st.access(&public(2), Purpose::ReadExisting, w.now));
    assert!(!st.access(&public(2), Purpose::ContentWrite, w.now));
    assert!(!st.access(&public(2), Purpose::FleetParticipation, w.now));
    // Safe credential maintenance still works through the original device.
    w.one(add_way(2, 4, 2, 5, DEVICE)).unwrap();
    let deadline = w.now + EXPORT_SECONDS;
    let old_purge = change(2, policy::Change::Purge { at: deadline });
    w.one(signed(&change(2, policy::Change::Extend { deadline: deadline + 60 }), 50)).unwrap();
    w.now = deadline;
    refused(w.one(signed(&old_purge, 50)), "Revision");
    let restored = w.restarted();
    assert!(restored.state().access(&public(2), Purpose::ReadExisting, deadline));
    assert!(!restored.state().access(&public(2), Purpose::JobSubmit, deadline));
    w.now += 60;
    w.one(signed(&change(3, policy::Change::Purge { at: w.now }), 50)).unwrap();
    refused(w.one(signed(&change(4, policy::Change::Extend { deadline: deadline + 600 }), 50)), "Purged");
    assert!(!w.s.state().access(&public(2), Purpose::ReadExisting, w.now));
}

#[test]
fn signed_policy_table_and_mail_names_carry_the_ban() {
    use commonty_accounts_core::policy::{self, EXPORT_SECONDS};
    let mut w = World::new();
    owner_in(&mut w);
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(2))), 50)).unwrap();
    w.one(signed(&names_act(2, 1, Action::Claim(name("member-two"))), 2)).unwrap();
    w.one(register(2, 1, 3, 4)).unwrap();
    let signer = signing(77);
    w.s.set_mail(Some(commonty_accounts_worker::mailside::MailSide { names: signer.clone(), users: signing(78), link_origin: "https://commonty.org".into() }));
    let table = |w: &mut World| {
        let r = w.call("GET", "/v1/policies", None, b"");
        assert_eq!(r.status, 200);
        let r: Value = serde_json::from_str(&r.body).unwrap();
        let text = r["table"].as_str().unwrap();
        let signature: [u8; 64] = hex::decode(r["signature"].as_str().unwrap()).unwrap().try_into().unwrap();
        signer.verifying_key().verify_strict(format!("{}{text}", commonty_accounts_worker::removed::POLICY_CONTEXT).as_bytes(), &ed25519_dalek::Signature::from_bytes(&signature)).unwrap();
        let t = serde_json::from_str::<Value>(text).unwrap();
        assert_eq!(t["issued"], w.now);
        t
    };
    let storage = hex::encode(public(3));
    assert_eq!(table(&mut w)["policies"][&storage]["state"], "active");
    let mail = |w: &World| -> Value {
        let t: Value = serde_json::from_str(&w.s.names_table(1)).unwrap();
        t["accounts"].as_array().unwrap().iter().find(|a| a["account"] == hex::encode(public(2))).unwrap()["policy"].clone()
    };
    assert_eq!(mail(&w)["state"], "active");
    w.one(signed(&Act::Policy(policy::Entry { signer: public(OWNER), target: public(2), seq: 1, change: policy::Change::Ban { at: w.now } }), 50)).unwrap();
    let p = &table(&mut w)["policies"][&storage];
    assert_eq!(p["state"], "export");
    assert_eq!(p["deadline"], w.now + EXPORT_SECONDS);
    assert_eq!(mail(&w)["state"], "export");
    assert_eq!(mail(&w)["deadline"], w.now + EXPORT_SECONDS);
}

// Git issue numbers (numbers.rs): a member's device asks with the hash of its
// record; numbers go one after another per repository id, each signed
#[test]
fn git_numbers_go_one_after_another_and_are_signed() {
    use commonty_accounts_worker::mailside::MailSide;
    use commonty_accounts_worker::numbers::request_bytes;
    let mut w = World::new();
    owner_in(&mut w);
    let names = SigningKey::from_bytes(&[91; 32]);
    w.s.set_mail(Some(MailSide { names: names.clone(), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    let ask = |w: &mut World, rid: [u8; 16], subject: [u8; 32], device: u8, time: u64| -> Result<Value, (u16, String)> {
        let account = public(OWNER);
        let sig = signing(device).sign(&request_bytes(&rid, &subject, &account, time));
        let body = json!({ "rid": hex::encode(rid), "subject": hex::encode(subject), "account": hex::encode(account),
                           "by": hex::encode(public(device)), "time": time, "signature": hex::encode(sig.to_bytes()) });
        // as the glue does: what a cold start did not load is read and handed back
        for _ in 0..3 {
            let r = w.call("POST", "/v1/git/number", None, body.to_string().as_bytes());
            if r.need.is_empty() {
                return if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap()) } else { Err((r.status, r.body)) };
            }
            for k in r.need {
                let v = w.store.0.get(&k).cloned();
                w.s.supply(&k, v);
            }
        }
        panic!("asked to read forever")
    };
    let (a, b) = ([1u8; 16], [2u8; 16]);
    let now = w.now;
    for want in 1..=3u64 {
        let v = ask(&mut w, a, [want as u8; 32], 50, now).unwrap();
        assert_eq!(v["number"], want);
        let mut t = [0u8; 64];
        hex::decode_to_slice(v["ticket"].as_str().unwrap(), &mut t).unwrap();
        let msg = commonty_accounts_order::number_message(&a, want, &[want as u8; 32]);
        names.verifying_key().verify_strict(&msg, &ed25519_dalek::Signature::from_bytes(&t)).unwrap();
    }
    // another repository starts at 1
    assert_eq!(ask(&mut w, b, [9; 32], 50, now).unwrap()["number"], 1);
    // after a restart the count goes on
    let mut back = w.restarted();
    back.set_mail(Some(MailSide { names: names.clone(), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    w.s = back;
    assert_eq!(ask(&mut w, a, [4; 32], 50, now).unwrap()["number"], 4);
    // not a device of the account, a stale clock, a changed request
    refused(ask(&mut w, a, [5; 32], 77, now), "NotSpeaker");
    refused(ask(&mut w, a, [5; 32], 50, now - 1000), "clock");
    let r = w.call("GET", &format!("/v1/git/number/{}", hex::encode(a)), None, b"");
    assert!(r.status == 200 || !r.need.is_empty());
}

// Git repository records ordered (visibility.rs): a device of the account
// orders each record; the chain only goes forward; a read answers the head
// with the asker's nonce under the names key, so it cannot be replayed
#[test]
fn git_records_are_ordered_and_read_fresh() {
    use commonty_accounts_worker::mailside::MailSide;
    use commonty_accounts_order::{self as rule, Head};
    let mut w = World::new();
    owner_in(&mut w);
    let names = SigningKey::from_bytes(&[91; 32]);
    let side = || Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() });
    w.s.set_mail(side());
    let fleet = w.s.owner();
    let account = public(OWNER);
    let call = |w: &mut World, path: &str, body: Value| -> Result<Value, (u16, String)> {
        for _ in 0..3 {
            let r = w.call("POST", path, None, body.to_string().as_bytes());
            if r.need.is_empty() {
                return if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap()) } else { Err((r.status, r.body)) };
            }
            for k in r.need {
                let v = w.store.0.get(&k).cloned();
                w.s.supply(&k, v);
            }
        }
        panic!("asked to read forever")
    };
    let order = |w: &mut World, repo: [u8; 32], seq: u64, meta: u8, public_: bool, device: u8| {
        let time = w.now;
        let sig = signing(device).sign(&rule::order_bytes(&fleet, &account, &repo, seq, &[meta; 32], public_, time));
        call(w, "/v1/git/visibility", json!({ "account": hex::encode(account), "by": hex::encode(public(device)), "repo": hex::encode(repo),
            "seq": seq, "meta": hex::encode([meta; 32]), "public": public_, "time": time, "signature": hex::encode(sig.to_bytes()) }))
    };
    let read = |w: &mut World, repo: [u8; 32], nonce: [u8; 32]| -> Value {
        let time = w.now;
        let sig = signing(50).sign(&rule::read_bytes(&fleet, &account, &repo, &nonce, time));
        let v = call(w, "/v1/git/visibility/read", json!({ "account": hex::encode(account), "by": hex::encode(public(50)), "repo": hex::encode(repo),
            "nonce": hex::encode(nonce), "time": time, "signature": hex::encode(sig.to_bytes()) })).unwrap();
        // the answer is the names key's, for this nonce
        let head: Option<Head> = serde_json::from_value::<Option<commonty_accounts_worker::visibility::HeadJson>>(v["head"].clone()).unwrap().map(|h| h.head().unwrap());
        let mut s = [0u8; 64];
        hex::decode_to_slice(v["signature"].as_str().unwrap(), &mut s).unwrap();
        let bytes = rule::view_bytes(&fleet, &account, &repo, head.as_ref(), v["migrated"].as_bool().unwrap(), &nonce, v["at"].as_u64().unwrap());
        names.verifying_key().verify_strict(&bytes, &ed25519_dalek::Signature::from_bytes(&s)).unwrap();
        assert!(names.verifying_key().verify_strict(&rule::view_bytes(&fleet, &account, &repo, head.as_ref(), v["migrated"].as_bool().unwrap(), &[0; 32], v["at"].as_u64().unwrap()), &ed25519_dalek::Signature::from_bytes(&s)).is_err());
        v
    };
    let repo = [7u8; 32];
    assert!(read(&mut w, repo, [1; 32])["head"].is_null());
    let first = order(&mut w, repo, 1, 10, false, 50).unwrap();
    assert_eq!(first["head"]["index"], 1);
    // each place signed by the names key, naming the one before
    let place = |v: &Value| -> (Head, [u8; 64]) {
        let h: commonty_accounts_worker::visibility::HeadJson = serde_json::from_value(v.clone()).unwrap();
        let mut a = [0u8; 64];
        hex::decode_to_slice(&h.attest, &mut a).unwrap();
        (h.head().unwrap(), a)
    };
    let (h1, a1) = place(&first["head"]);
    names.verifying_key().verify_strict(&rule::place_bytes(&fleet, &account, &repo, &h1), &ed25519_dalek::Signature::from_bytes(&a1)).unwrap();
    // a retry answers the same; a record at or below the head is behind
    assert_eq!(order(&mut w, repo, 1, 10, false, 50).unwrap()["head"], first["head"]);
    let behind = order(&mut w, repo, 1, 11, true, 50).unwrap_err();
    assert_eq!(behind.0, 409);
    let second = order(&mut w, repo, 3, 12, true, 50).unwrap();
    let (h2, _) = place(&second["head"]);
    assert_eq!((h2.index, h2.seq, h2.public), (2, 3, true));
    assert_eq!(h2.prev, commonty_accounts_worker::visibility::place_hash(&fleet, &account, &repo, &h1));
    let now = read(&mut w, repo, [2; 32]);
    assert_eq!(now["head"]["meta"], hex::encode([12u8; 32]));
    assert_eq!(now["migrated"], false);
    // after a restart the chain goes on from its head
    let mut back = w.restarted();
    back.set_mail(side());
    w.s = back;
    assert_eq!(read(&mut w, repo, [3; 32])["head"]["index"], 2);
    let third = order(&mut w, repo, 4, 13, false, 50).unwrap();
    assert_eq!(third["head"]["index"], 3);
    // only a device of the account
    refused(order(&mut w, repo, 9, 14, true, 77), "NotSpeaker");
    // every repository ordered: said once, kept
    let time = w.now;
    let sig = signing(50).sign(&rule::migrated_bytes(&fleet, &account, time));
    call(&mut w, "/v1/git/visibility/migrated", json!({ "account": hex::encode(account), "by": hex::encode(public(50)), "time": time, "signature": hex::encode(sig.to_bytes()) })).unwrap();
    assert_eq!(read(&mut w, [8; 32], [4; 32])["migrated"], true);
}

// Guests (docs/design/games.md, Guests): a member's invite, no admin; a
// username from the members' space with no address; no mail; no auto-close
#[test]
fn a_guest_takes_a_username_with_no_mail_and_stays_until_closed() {
    use commonty_accounts_worker::mailside::mail_key_bytes;
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    // ann, no admin, invites a guest: the key the link's secret makes
    w.one(signed(&names_act(2, 2, Action::InviteGuest(public(5))), 61)).unwrap();
    // a guest's name is linked to no address
    refused(
        w.batch(vec![signed(&names_act(5, 1, Action::Claim(name("sam"))), 5)], json!({ "email": "sam@example.com" })),
        "alformed",
    );
    w.one(signed(&names_act(5, 1, Action::Claim(name("sam"))), 5)).unwrap();
    w.one(register(5, 1, 70, 71)).unwrap();
    // a member cannot take the name after
    w.batch(vec![signed(&names_act(OWNER, 3, Action::Invite(public(3))), 50)], json!({ "email": "cat@example.com" }))
        .unwrap();
    refused(w.one(signed(&names_act(3, 1, Action::Claim(name("sam"))), 3)), "NameHeld");
    refused(w.hold(3, "sam"), "NameHeld");
    // no mailbox: the guest's device publishes no mail key, and the names
    // table lists the name as a guest's, with no device and no key
    let k = [9u8; 32];
    let sig = signing(71).sign(&mail_key_bytes(&fleet(), &public(5), &public(71), 1, 0, &k));
    refused(
        w.post("/v1/mail-key", json!({ "account": hex::encode(public(5)), "gen": 0, "key": hex::encode(k),
            "by": hex::encode(public(71)), "seq": 1, "signature": hex::encode(sig.to_bytes()) })),
        "Removed",
    );
    let sam = |t: &Value| t["accounts"].as_array().unwrap().iter().find(|a| a["names"].as_array().unwrap().contains(&json!("sam"))).cloned().unwrap();
    let table: Value = serde_json::from_str(&w.s.names_table(1)).unwrap();
    assert_eq!(sam(&table)["guest"], json!(true));
    assert_eq!(sam(&table)["devices"], json!([]));
    assert!(sam(&table)["mail"].is_null());
    // no auto-close: ten years on the guest still signs, its name still its own
    w.now += 10 * 365 * 86400;
    w.one(signed(&names_act(5, 2, Action::Rename(name("sam-g"))), 71)).unwrap();
    // only the guest closes it; the name stays held, the ways go
    refused(w.one(signed(&names_act(2, 3, Action::Close), 61)), "NotAGuest");
    w.one(signed(&names_act(5, 3, Action::Close), 71)).unwrap();
    refused(w.one(signed(&names_act(5, 4, Action::Rename(name("sam-h"))), 71)), "NotSpeaker");
    let table: Value = serde_json::from_str(&w.s.names_table(2)).unwrap();
    assert_eq!(sam(&table)["names"], json!(["sam-g", "sam"]));
    refused(w.one(signed(&names_act(3, 1, Action::Claim(name("sam"))), 3)), "NameHeld");
    // a client checking the log agrees
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert!(!commonty_accounts_core::log::is_guest(&st.names, &public(5)));
    assert!(commonty_accounts_core::log::holder(&st.names.accounts, b"sam").is_some());
}

// Guests have no cap (decided 2026-12-19, David), and an invite nobody took
// holds no name; a sign-up holds its name for good; scripted sign-ups are
// paced per inviter and per source, in memory only
#[test]
fn guest_sign_ups_hold_names_only_once_made_and_are_paced() {
    use commonty_accounts_worker::limits::{INVITER_SIGNUPS, SOURCE_SIGNUPS, SIGNUP_WINDOW};
    use rand_core::OsRng;
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    let claim = |w: &mut World, guest: u8, n: &str, source: &str| -> u16 {
        let s = signed(&names_act(guest, 1, Action::Claim(name(n))), guest);
        let r = w.s.handle_from(Some(source), "POST", "/v1/claim", None, serde_json::to_string(&s).unwrap().as_bytes(), w.now, &mut OsRng);
        for (k, v) in &r.writes.put {
            w.store.0.insert(k.clone(), v.clone());
        }
        r.status
    };
    // an open invite reserves nothing: a member takes any name meanwhile
    w.one(signed(&names_act(2, 2, Action::InviteGuest(public(100))), 61)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 3, Action::Invite(public(3))), 50)], json!({ "email": "cat@example.com" }))
        .unwrap();
    w.one(signed(&names_act(3, 1, Action::Claim(name("gus"))), 3)).unwrap();
    assert_eq!(claim(&mut w, 100, "gus", "198.51.100.1"), 409);
    // ann's links, taken from many places: paced per inviter
    for g in 101..=101 + INVITER_SIGNUPS as u8 {
        w.one(signed(&names_act(2, g as u64 - 98, Action::InviteGuest(public(g))), 61)).unwrap();
    }
    let seq = 4 + INVITER_SIGNUPS as u64;
    for (i, g) in (101..101 + INVITER_SIGNUPS as u8).enumerate() {
        assert_eq!(claim(&mut w, g, &format!("guest{g}"), &format!("198.51.100.{}", 10 + i)), 200);
    }
    let last = 101 + INVITER_SIGNUPS as u8;
    assert_eq!(claim(&mut w, last, "late", "198.51.100.99"), 429);
    w.now += SIGNUP_WINDOW;
    assert_eq!(claim(&mut w, last, "late", "198.51.100.99"), 200);
    // one place taking many links: paced per source
    for g in 130..130 + SOURCE_SIGNUPS as u8 + 1 {
        w.one(signed(&names_act(2, seq + (g - 130) as u64, Action::InviteGuest(public(g))), 61)).unwrap();
    }
    for g in 130..130 + SOURCE_SIGNUPS as u8 {
        assert_eq!(claim(&mut w, g, &format!("bot{g}"), "203.0.113.50"), 200);
    }
    assert_eq!(claim(&mut w, 130 + SOURCE_SIGNUPS as u8, "bot-last", "203.0.113.50"), 429);
    // a completed sign-up holds its name for good, closed or not
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert!(commonty_accounts_core::log::holder(&st.names.accounts, b"guest101").is_some());
}

// The pace is kept where records are applied (batch()), on the state as the
// batch leaves it: every guest claim in a batch counts, an invite and its
// claim in one batch count, and no body sent to another path slips past
#[test]
fn every_guest_claim_in_a_batch_is_paced() {
    use commonty_accounts_worker::limits::SOURCE_SIGNUPS;
    use rand_core::OsRng;
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    let send = |w: &mut World, path: &str, body: Value, source: &str| -> u16 {
        let r = w.s.handle_from(Some(source), "POST", path, None, body.to_string().as_bytes(), w.now, &mut OsRng);
        for (k, v) in &r.writes.put {
            w.store.0.insert(k.clone(), v.clone());
        }
        r.status
    };
    let mut seq = 2;
    let mut pairs = |n: u8, from: u8| -> Vec<Signed> {
        let mut v = vec![];
        for g in from..from + n {
            v.push(signed(&names_act(2, seq, Action::InviteGuest(public(g))), 61));
            seq += 1;
            v.push(signed(&names_act(g, 1, Action::Claim(name(&format!("b{g}")))), g));
        }
        v
    };
    let is_guest = |w: &World, g: u8| {
        let st = check_log(fleet(), &admins(), &w.records()).unwrap();
        commonty_accounts_core::log::is_guest(&st.names, &public(g))
    };
    // one batch with more sign-ups than a source may make: refused whole
    let over = pairs(SOURCE_SIGNUPS as u8 + 1, 150);
    assert_eq!(send(&mut w, "/v1/batch", json!({ "entries": over }), "203.0.113.60"), 429);
    assert!(!is_guest(&w, 150));
    // as many as it may, invites and claims together: all taken, all counted
    let ok = pairs(SOURCE_SIGNUPS as u8, 170);
    assert_eq!(send(&mut w, "/v1/batch", json!({ "entries": ok }), "203.0.113.61"), 200);
    assert!(is_guest(&w, 170) && is_guest(&w, 170 + SOURCE_SIGNUPS as u8 - 1));
    let next = pairs(1, 190);
    assert_eq!(send(&mut w, "/v1/batch", json!({ "entries": next.clone() }), "203.0.113.61"), 429);
    // the same records sent another way are no way round: a claim's body to
    // /v1/batch, a batch's to /v1/claim
    let claim = serde_json::to_value(&next[1]).unwrap();
    assert_ne!(send(&mut w, "/v1/batch", claim.clone(), "203.0.113.61"), 200);
    assert_ne!(send(&mut w, "/v1/claim", json!({ "entries": next }), "203.0.113.61"), 200);
    assert!(!is_guest(&w, 190));
}

// App 0.12's client side of OPAQUE, as it shipped (v0.12's password.rs): the
// crate's default Argon2id, never on the wire. The Worker it talks to now
// limits sign-in tries; neither the files it registered nor its logins change
mod app_0_12 {
    use commonty_accounts_worker::password::Suite;
    use opaque_ke::{
        ClientLogin, ClientLoginFinishParameters, ClientRegistration,
        ClientRegistrationFinishParameters, CredentialResponse, RegistrationResponse,
    };
    use rand_core::OsRng;

    pub fn register_finish(state: &[u8], pw: &[u8], answer: &[u8]) -> (Vec<u8>, [u8; 64]) {
        let st = ClientRegistration::<Suite>::deserialize(state).unwrap();
        let resp = RegistrationResponse::<Suite>::deserialize(answer).unwrap();
        let r = st.finish(&mut OsRng, pw, resp, ClientRegistrationFinishParameters::default()).unwrap();
        (r.message.serialize().to_vec(), r.export_key.as_slice().try_into().unwrap())
    }

    pub fn login_finish(state: &[u8], pw: &[u8], answer: &[u8]) -> Option<(Vec<u8>, [u8; 64])> {
        let st = ClientLogin::<Suite>::deserialize(state).unwrap();
        let resp = CredentialResponse::<Suite>::deserialize(answer).unwrap();
        let r = st.finish(&mut OsRng, pw, resp, ClientLoginFinishParameters::default()).ok()?;
        Some((r.message.serialize().to_vec(), r.export_key.as_slice().try_into().unwrap()))
    }
}

#[test]
fn app_0_12_still_registers_and_signs_in_and_its_files_open_for_the_new_app() {
    let mut w = World::new();
    owner_in(&mut w);
    let pw = b"correct horse battery staple";
    let start = password::client_register_start(&mut OsRng, pw).unwrap();
    let sig = signing(50).sign(&commonty_accounts_worker::wire::register_bytes(&fleet(), &public(OWNER), &public(50), 1, &start.message));
    let ans = w
        .post(
            "/v1/password/register",
            json!({ "account": hex::encode(public(OWNER)), "request": B64.encode(&start.message),
                    "by": hex::encode(public(50)), "seq": 1, "signature": hex::encode(sig.to_bytes()) }),
        )
        .unwrap();
    let (upload, export) =
        app_0_12::register_finish(&start.state, pw, &B64.decode(ans["response"].as_str().unwrap()).unwrap());
    let mut add = add_way(OWNER, 50, 2, 70, PASSWORD);
    add.proof = Some(way_proof(public(OWNER), &Way { key: public(70), kind: PASSWORD }, 70));
    w.batch(vec![add], json!({ "password": B64.encode(&upload), "password_cid": ans["cid"] })).unwrap();

    // through the Worker's own entry (handle_from: counted per account and source)
    let call = |w: &mut World, path: &str, body: Value| -> Result<Value, u16> {
        let r = w.s.handle_from(Some("203.0.113.7"), "POST", path, None, body.to_string().as_bytes(), w.now, &mut OsRng);
        for (k, v) in &r.writes.put {
            w.store.0.insert(k.clone(), v.clone());
        }
        if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap_or(Value::Null)) } else { Err(r.status) }
    };
    // a household signing in on a few devices, one after another
    for _ in 0..5 {
        let start = password::client_login_start(&mut OsRng, pw).unwrap();
        let a = call(&mut w, "/v1/password/login", json!({ "name": "david", "request": B64.encode(&start.message) })).unwrap();
        let (fin, got) =
            app_0_12::login_finish(&start.state, pw, &B64.decode(a["response"].as_str().unwrap()).unwrap()).unwrap();
        call(&mut w, "/v1/password/finish", json!({ "id": a["id"], "finalization": B64.encode(&fin) })).unwrap();
        assert_eq!(got, export, "0.12 signs in with the key it registered");
        w.now += 30;
    }
    // the new app opens the same file with the settings 0.12 used, and says so:
    // its sign-in registers the password again under the strong settings
    let start = password::client_login_start(&mut OsRng, pw).unwrap();
    let a = call(&mut w, "/v1/password/login", json!({ "name": "david", "request": B64.encode(&start.message) })).unwrap();
    let (fin, got, stretch) =
        password::client_login_finish(&mut OsRng, &start.state, pw, &B64.decode(a["response"].as_str().unwrap()).unwrap())
            .unwrap();
    call(&mut w, "/v1/password/finish", json!({ "id": a["id"], "finalization": B64.encode(&fin) })).unwrap();
    assert_eq!((got, stretch), (export, password::Stretch::Legacy));
}

// Allowance tokens (allowance.rs): a member's month in one blind batch, once;
// a box's checks are fixed-size, spend each token once, and the Worker keeps
// only per-account months and spent-token hashes
#[test]
fn allowance_tokens_are_given_once_a_month_and_spent_once() {
    use commonty_accounts_worker::allowance::{self as al, Token};
    let mut w = World::new();
    owner_in(&mut w);
    let seed = [44u8; 32];
    let storage = SigningKey::from_bytes(&[93; 32]);
    w.s.set_allowance(Some(seed), Some(storage.verifying_key().to_bytes()));
    w.now = 1_797_724_800; // 2026-12-20
    let month = al::month_of(w.now);
    // as the glue does: rows read, prefixes listed, then asked again
    let go = |w: &mut World, path: &str, body: &Value| -> Result<Value, (u16, String)> {
        for _ in 0..4 {
            let r = w.call("POST", path, None, body.to_string().as_bytes());
            if r.need.is_empty() && r.list.is_none() {
                return if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap()) } else { Err((r.status, r.body)) };
            }
            for k in r.need {
                let v = w.store.0.get(&k).cloned();
                w.s.supply(&k, v);
            }
            if let Some(p) = r.list {
                let keys = w.store.0.keys().filter(|k| k.starts_with(&p)).cloned().collect();
                w.s.supply_list(&p, keys);
            }
        }
        panic!("asked to read forever")
    };
    let issue = |w: &mut World, p: &al::Pending, device: u8, time: u64| {
        let account = public(OWNER);
        let sig = signing(device).sign(&al::issue_bytes(&al::ALLOWANCE, &account, &public(device), time, p.month, &p.blinded));
        let body = json!({ "account": hex::encode(account), "by": hex::encode(public(device)), "time": time, "month": p.month,
            "blinded": p.blinded.iter().map(hex::encode).collect::<Vec<_>>(), "signature": hex::encode(sig.to_bytes()) });
        go(w, "/v1/allowance/issue", &body)
    };
    let p = al::blind(month, al::MONTH_UNITS as usize, &mut OsRng).unwrap();
    let t0 = w.now;
    let a = issue(&mut w, &p, 50, t0).unwrap();
    let key: [u8; 32] = hex::decode(a["key"].as_str().unwrap()).unwrap().try_into().unwrap();
    // the published key is the one the batch was made under
    let k = w.call("GET", "/v1/allowance/key", None, b"");
    assert_eq!(serde_json::from_str::<Value>(&k.body).unwrap()["key"], a["key"]);
    let ev: Vec<[u8; 32]> = a["evaluated"].as_array().unwrap().iter().map(|e| hex::decode(e.as_str().unwrap()).unwrap().try_into().unwrap()).collect();
    let tokens = al::finish(&p, &key, &ev, &hex::decode(a["proof"].as_str().unwrap()).unwrap()).unwrap();
    // asked again with the same batch (a lost answer): the same tokens
    let again = issue(&mut w, &p, 50, t0).unwrap();
    assert_eq!(again["evaluated"], a["evaluated"]);
    // a second batch this month: refused, after a restart too
    let p2 = al::blind(month, al::MONTH_UNITS as usize, &mut OsRng).unwrap();
    refused(issue(&mut w, &p2, 50, t0), "given already");
    let mut back = w.restarted();
    back.set_allowance(Some(seed), Some(storage.verifying_key().to_bytes()));
    w.s = back;
    refused(issue(&mut w, &p2, 50, t0), "given already");
    // the wrong count, not a device of the account, a stale clock
    let short = al::blind(month, 3, &mut OsRng).unwrap();
    refused(issue(&mut w, &short, 50, t0), "fixed number");
    refused(issue(&mut w, &p2, 77, t0), "NotSpeaker");
    refused(issue(&mut w, &p2, 50, t0 - 1000), "clock");

    // a box of the storage Worker's list checks a padded batch
    let boxk = SigningKey::from_bytes(&[94; 32]);
    let bk = boxk.verifying_key().to_bytes();
    let entry_sig = storage.sign(al::box_message("home1", &bk, 7).as_bytes());
    // the storage Worker's current list, as the glue reads it before a check
    let list = |entries: &[(&str, &SigningKey)]| -> String {
        json!({ "boxes": entries.iter().map(|(n, k)| {
            let key = k.verifying_key().to_bytes();
            json!({ "name": n, "key": hex::encode(key), "at": 7, "sig": hex::encode(storage.sign(al::box_message(n, &key, 7).as_bytes()).to_bytes()) })
        }).collect::<Vec<_>>() }).to_string()
    };
    w.s.set_allowance_storage(Some("http://storage.invalid".into()));
    assert_eq!(w.s.allowance_boxes_due("/v1/allowance/check", w.now).as_deref(), Some("http://storage.invalid/storage/boxes"));
    assert!(w.s.allowance_boxes_due("/v1/allowance/issue", w.now).is_none());
    let check = |w: &mut World, entries: Vec<String>, signer: &SigningKey, time: u64| {
        let sig = signer.sign(&al::check_bytes(&al::ALLOWANCE, &bk, time, &entries));
        let body = json!({ "box": { "name": "home1", "key": hex::encode(bk), "at": 7, "sig": hex::encode(entry_sig.to_bytes()) },
            "time": time, "entries": entries, "signature": hex::encode(sig.to_bytes()) });
        go(w, "/v1/allowance/check", &body)
    };
    let pad = |real: &[Token]| -> Vec<String> {
        let mut v: Vec<String> = real.iter().map(|t| t.to_string()).collect();
        while v.len() < al::BATCH {
            v.push(Token::dummy(month, &mut OsRng).to_string());
        }
        v
    };
    let now = w.now;
    // no list at hand: no answer; a list without the box: refused
    refused(check(&mut w, pad(&tokens[..3]), &boxk, now), "not at hand");
    let other = SigningKey::from_bytes(&[96; 32]);
    w.s.set_allowance_boxes(&list(&[("home2", &other)]), now);
    refused(check(&mut w, pad(&tokens[..3]), &boxk, now), "current list");
    // a list a stranger signed changes nothing
    let forged = json!({ "boxes": [{ "name": "home1", "key": hex::encode(bk), "at": 7, "sig": hex::encode([1u8; 64]) }] }).to_string();
    w.s.set_allowance_boxes(&forged, now);
    refused(check(&mut w, pad(&tokens[..3]), &boxk, now), "current list");
    w.s.set_allowance_boxes(&list(&[("home1", &boxk), ("home2", &other)]), now);
    assert!(w.s.allowance_boxes_due("/v1/allowance/check", now).is_none());
    let v = check(&mut w, pad(&tokens[..3]), &boxk, now).unwrap();
    let verdicts: Vec<bool> = v["verdicts"].as_array().unwrap().iter().map(|b| b.as_bool().unwrap()).collect();
    assert_eq!(verdicts.len(), al::BATCH);
    assert_eq!(verdicts.iter().filter(|b| **b).count(), 3);
    assert!(verdicts[..3].iter().all(|b| *b));
    // spent once: the same tokens again, and twice within one batch
    let v = check(&mut w, pad(&[tokens[0], tokens[3], tokens[3]]), &boxk, now).unwrap();
    assert_eq!(v["verdicts"][0], false);
    assert_eq!(v["verdicts"][1], true);
    assert_eq!(v["verdicts"][2], false);
    // a batch of the wrong size, a box the storage Worker did not list
    let mut odd = pad(&[]);
    odd.pop();
    refused(check(&mut w, odd, &boxk, now), "fixed number");
    refused(check(&mut w, pad(&[]), &SigningKey::from_bytes(&[95; 32]), now), "ignature");
    // at most a few checks an hour
    for _ in 2..al::CHECKS_AN_HOUR {
        check(&mut w, pad(&[]), &boxk, now).unwrap();
    }
    refused(check(&mut w, pad(&[]), &boxk, now), "too many");
    // nor more under the same name with another key
    let dup = SigningKey::from_bytes(&[97; 32]);
    let dk = dup.verifying_key().to_bytes();
    w.s.set_allowance_boxes(&list(&[("home1", &boxk), ("home1", &dup)]), now);
    let entries = pad(&[]);
    let sig = dup.sign(&al::check_bytes(&al::ALLOWANCE, &dk, now, &entries));
    let body = json!({ "box": { "name": "home1", "key": hex::encode(dk), "at": 7,
        "sig": hex::encode(storage.sign(al::box_message("home1", &dk, 7).as_bytes()).to_bytes()) },
        "time": now, "entries": entries, "signature": hex::encode(sig.to_bytes()) });
    refused(go(&mut w, "/v1/allowance/check", &body), "too many");
    // the canary: what the Worker keeps is per-account months and token
    // hashes, never a token's input or output, the box or a copy
    for (k, v) in &w.store.0 {
        if k.starts_with(al::SPENT) {
            assert_eq!(v, "1");
            for t in &tokens {
                assert!(!k.contains(&hex::encode(t.input)) && !k.contains(&hex::encode(&t.output[..16])));
            }
            assert!(!k.contains(&hex::encode(bk)));
        }
        if k.starts_with(al::ISSUED) {
            for t in &tokens {
                assert!(!v.contains(&hex::encode(t.input)));
            }
        }
    }
    assert_eq!(w.store.0.keys().filter(|k| k.starts_with(al::SPENT)).count(), 4);
    // next month's first check sweeps nothing still counting; the month
    // after drops December's spent set, and December's tokens no longer count
    w.now = al::month_start(202702) + 10;
    let later = w.now;
    // the list read two hours ago no longer counts
    refused(check(&mut w, pad(&tokens[4..5]), &boxk, later), "not at hand");
    w.s.set_allowance_boxes(&list(&[("home1", &boxk)]), later);
    let v = check(&mut w, pad(&tokens[4..5]), &boxk, later).unwrap();
    assert_eq!(v["verdicts"][0], false, "a token of an ended month");
    assert_eq!(w.store.0.keys().filter(|k| k.starts_with(al::SPENT)).count(), 0);
}

// Stamps (allowance.rs, STAMP): the same tokens under a key of their own, in
// a few batches a month; the box one was good for is told so again when it
// lost the answer, another box never
#[test]
fn stamps_are_apart_from_allowance_and_good_for_one_box() {
    use commonty_accounts_worker::allowance::{self as al, Kind, Token, ALLOWANCE, STAMP};
    let mut w = World::new();
    owner_in(&mut w);
    let seed = [44u8; 32];
    let storage = SigningKey::from_bytes(&[93; 32]);
    w.s.set_allowance(Some(seed), Some(storage.verifying_key().to_bytes()));
    w.now = 1_797_724_800;
    let (now, month) = (w.now, al::month_of(w.now));
    let go = |w: &mut World, path: &str, body: &Value| -> Result<Value, (u16, String)> {
        for _ in 0..4 {
            let r = w.call("POST", path, None, body.to_string().as_bytes());
            if r.need.is_empty() && r.list.is_none() {
                return if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap()) } else { Err((r.status, r.body)) };
            }
            for k in r.need {
                let v = w.store.0.get(&k).cloned();
                w.s.supply(&k, v);
            }
            if let Some(p) = r.list {
                let keys = w.store.0.keys().filter(|k| k.starts_with(&p)).cloned().collect();
                w.s.supply_list(&p, keys);
            }
        }
        panic!("asked to read forever")
    };
    let issue = |w: &mut World, k: &'static Kind, signed_as: &'static Kind| -> Result<Vec<Token>, (u16, String)> {
        let p = al::blind(month, k.units as usize, &mut OsRng).unwrap();
        let sig = signing(50).sign(&al::issue_bytes(signed_as, &public(OWNER), &public(50), now, month, &p.blinded));
        let a = go(w, &format!("/v1/{}/issue", k.path), &json!({ "account": hex::encode(public(OWNER)), "by": hex::encode(public(50)), "time": now, "month": month,
            "blinded": p.blinded.iter().map(hex::encode).collect::<Vec<_>>(), "signature": hex::encode(sig.to_bytes()) }))?;
        let ev: Vec<[u8; 32]> = a["evaluated"].as_array().unwrap().iter().map(|e| hex::decode(e.as_str().unwrap()).unwrap().try_into().unwrap()).collect();
        Ok(al::finish(&p, &al::month_key(k, &seed, month).unwrap(), &ev, &hex::decode(a["proof"].as_str().unwrap()).unwrap()).unwrap())
    };
    // what was signed to ask for one is not good for the other
    refused(issue(&mut w, &STAMP, &ALLOWANCE).map(|_| Value::Null), "ignature");
    let mut stamps = vec![];
    for _ in 0..STAMP.batches {
        stamps.extend(issue(&mut w, &STAMP, &STAMP).unwrap());
    }
    assert_eq!(stamps.len(), 30);
    refused(issue(&mut w, &STAMP, &STAMP).map(|_| Value::Null), "given already");
    let mut back = w.restarted();
    back.set_allowance(Some(seed), Some(storage.verifying_key().to_bytes()));
    w.s = back;
    refused(issue(&mut w, &STAMP, &STAMP).map(|_| Value::Null), "given already");
    // the account's allowance is its own
    let allowance = issue(&mut w, &ALLOWANCE, &ALLOWANCE).unwrap();

    let boxes = [SigningKey::from_bytes(&[94; 32]), SigningKey::from_bytes(&[95; 32])];
    let entry = |i: usize| {
        let key = boxes[i].verifying_key().to_bytes();
        let name = format!("home{i}");
        json!({ "name": name, "key": hex::encode(key), "at": 7, "sig": hex::encode(storage.sign(al::box_message(&name, &key, 7).as_bytes()).to_bytes()) })
    };
    w.s.set_allowance_storage(Some("http://storage.invalid".into()));
    assert!(w.s.allowance_boxes_due("/v1/stamp/check", now).is_some());
    w.s.set_allowance_boxes(&json!({ "boxes": [entry(0), entry(1)] }).to_string(), now);
    let check = |w: &mut World, i: usize, k: &'static Kind, real: &[Token]| -> Vec<bool> {
        let mut entries: Vec<String> = real.iter().map(|t| t.to_string()).collect();
        while entries.len() < al::BATCH {
            entries.push(Token::dummy(month, &mut OsRng).to_string());
        }
        let key = boxes[i].verifying_key().to_bytes();
        let sig = boxes[i].sign(&al::check_bytes(k, &key, now, &entries));
        let v = go(w, &format!("/v1/{}/check", k.path), &json!({ "box": entry(i), "time": now, "entries": entries, "signature": hex::encode(sig.to_bytes()) })).unwrap();
        v["verdicts"].as_array().unwrap().iter().take(real.len()).map(|b| b.as_bool().unwrap()).collect()
    };
    assert_eq!(check(&mut w, 0, &STAMP, &[stamps[0], allowance[0], stamps[1], stamps[1]]), [true, false, true, false]);
    assert_eq!(check(&mut w, 0, &STAMP, &stamps[..1]), [true], "its answer was lost: told again");
    assert_eq!(check(&mut w, 1, &STAMP, &stamps[..3]), [false, false, true], "spent at another box");
    // the same from what is stored
    let mut back = w.restarted();
    back.set_allowance(Some(seed), Some(storage.verifying_key().to_bytes()));
    back.set_allowance_boxes(&json!({ "boxes": [entry(0), entry(1)] }).to_string(), now);
    w.s = back;
    assert_eq!(check(&mut w, 0, &STAMP, &stamps[..3]), [true, true, false]);
    // a copy's token stays spent, for the box it was good for too
    assert_eq!(check(&mut w, 0, &ALLOWANCE, &[allowance[0], stamps[3]]), [true, false]);
    assert_eq!(check(&mut w, 0, &ALLOWANCE, &allowance[..1]), [false]);
    // what is kept names no token, and no account beside a spent one
    for (k, v) in w.store.0.iter().filter(|(k, _)| k.starts_with("~p")) {
        for t in &stamps {
            assert!(!k.contains(&hex::encode(t.input)) && !v.contains(&hex::encode(t.input)));
        }
        assert!(!k.starts_with("~ps:") || !(k.contains(&hex::encode(public(OWNER))) || v.contains(&hex::encode(public(OWNER)))));
    }
}

// Closing an account (closing.rs; docs/design/accounts.md, Closing an
// account): a member with an address, a recovery key (3) and a device (4)
fn closer_in(w: &mut World) {
    owner_in(w);
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(2))), 50)).unwrap();
    w.batch(vec![signed(&names_act(2, 1, Action::Claim(name("ann"))), 2)], json!({ "email": "ann@example.org" })).unwrap();
    w.one(register(2, 1, 3, 4)).unwrap();
}

fn closing(change: commonty_accounts_worker::closing::Change, by: u8, seq: u64) -> Signed {
    signed(&Act::Closing(commonty_accounts_worker::closing::Entry { account: public(2), by: public(by), seq, change, at: 0 }), by)
}

#[test]
fn only_the_recovery_key_closes_and_a_closed_account_only_reads_until_it_is_restored() {
    use commonty_accounts_core::policy::Purpose;
    use commonty_accounts_worker::closing::{Change as C, Status};
    let mut w = World::new();
    closer_in(&mut w);
    // a stolen device alone never closes the account
    refused(w.one(closing(C::Close, 4, 1)), "NotRoot");
    // nor does anyone else's key
    refused(w.one(closing(C::Close, 9, 1)), "NotRoot");
    w.one(closing(C::Close, 3, 1)).unwrap();
    let since = w.now;
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert!(matches!(st.closed(&public(2)), Status::Closed { since: s, .. } if s == since));
    for p in [Purpose::ReadExisting, Purpose::CredentialMaintenance, Purpose::InternalRepair] {
        assert!(st.access(&public(2), p, w.now), "{p:?}");
    }
    for p in [Purpose::ContentWrite, Purpose::JobSubmit, Purpose::ManageContent, Purpose::FleetParticipation] {
        assert!(!st.access(&public(2), p, w.now), "{p:?}");
    }
    // nothing new: no rename, no invite; keeping its ways in still works
    refused(w.one(signed(&names_act(2, 2, Action::Rename(name("ann-two"))), 4)), "export-only");
    w.one(add_way(2, 4, 2, 5, DEVICE)).unwrap();
    // told to the address on file, with when it can still be restored
    let told = w.s.outbox().into_iter().find(|e| e.event == "account-closed").unwrap();
    assert_eq!(told.to, "ann@example.org");
    refused(w.one(closing(C::Close, 3, 2)), "AlreadyClosed");
    // restored from a device within the 90 days; the old close cannot be sent again
    w.now += commonty_accounts_worker::closing::CLOSE_SECONDS - 10;
    w.one(closing(C::Restore, 4, 2)).unwrap();
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert_eq!(st.closed(&public(2)), Status::Open);
    assert!(st.access(&public(2), Purpose::ContentWrite, w.now));
    refused(w.one(closing(C::Close, 3, 1)), "Revision");
    w.one(signed(&names_act(2, 2, Action::Rename(name("ann-two"))), 4)).unwrap();
    // and the account survives a restart as it is
    assert_eq!(w.restarted().state().closed(&public(2)), Status::Open);
}

#[test]
fn after_ninety_days_a_closed_account_expires_its_rows_go_and_its_name_stays_held() {
    use commonty_accounts_core::policy::Purpose;
    use commonty_accounts_worker::closing::{Change as C, Status, CLOSE_SECONDS};
    let mut w = World::new();
    closer_in(&mut w);
    w.s.set_mail(Some(commonty_accounts_worker::mailside::MailSide { names: signing(77), users: signing(78), link_origin: "https://commonty.org".into() }));
    assert!(w.store.0.keys().any(|k| k == &format!("m:{}", hex::encode(public(2)))));
    w.one(closing(C::Close, 3, 1)).unwrap();
    let since = w.now;
    // an expiry is nobody's to send, at any time
    let early = Act::Closing(commonty_accounts_worker::closing::Entry { account: public(2), by: public(2), seq: 2, change: C::Expire, at: 0 });
    refused(w.one(request(&early, &public(2), &Sig::Ed([0; 64]))), "malformed");
    // the users Worker's own time decides: a day early, nothing happens
    w.now = since + CLOSE_SECONDS - 1;
    assert!(w.s.expire_due(w.now).put.is_empty());
    assert_eq!(w.s.next_expiry_at(), Some(since + CLOSE_SECONDS));
    // at the deadline: an answer alone never expires anything (the object
    // may ask it again after a cold read), the expiry's own writes carry it
    w.now = since + CLOSE_SECONDS;
    let r = w.s.handle("GET", "/v1/info", None, b"", w.now, &mut OsRng);
    assert!(!r.writes.put.keys().any(|k| k.starts_with("e:")));
    let e = w.s.expire_due(w.now);
    assert!(e.put.keys().any(|k| k.starts_with("e:")) && e.delete.iter().any(|k| k.starts_with("m:")));
    w.keep(&e);
    refused(w.one(closing(C::Restore, 4, 2)), "NoAccount");
    let last = w.records().pop().unwrap();
    assert_eq!(last.signed.action, "expire-account");
    assert!(last.signed.signature.is_empty() && last.signed.by.is_none());
    let st = check_log(fleet(), &admins(), &w.records()).unwrap();
    assert!(matches!(st.closed(&public(2)), Status::Expired { .. }));
    for p in [Purpose::ReadExisting, Purpose::CredentialMaintenance, Purpose::InternalRepair, Purpose::ContentWrite] {
        assert!(!st.access(&public(2), p, w.now));
    }
    // its ways speak no more, and nobody else ever holds its name
    refused(w.one(add_way(2, 4, 3, 5, DEVICE)), "Removed");
    assert_eq!(st.account_named("ann"), Some(public(2)));
    assert_eq!(st.member_named("ann"), None);
    w.one(signed(&names_act(OWNER, 3, Action::Invite(public(6))), 50)).unwrap();
    refused(w.one(signed(&names_act(6, 1, Action::Claim(name("ann"))), 6)), "NameHeld");
    // what this Worker kept about it is gone: addresses, password, counts
    let a = hex::encode(public(2));
    let left: Vec<&String> = w.store.0.keys().filter(|k| k.ends_with(&a) && !k.starts_with("e:")).collect();
    assert!(left.is_empty(), "{left:?}");
    // but one last notice, which drops the address once sent
    let last = w.s.outbox().into_iter().find(|e| e.event == "account-erased").unwrap();
    assert!(last.forget && last.to == "ann@example.org");
    // the tables the storage Worker and the mail side read say purged
    let t: Value = serde_json::from_str(&w.s.names_table(1)).unwrap();
    assert_eq!(t["purged"], json!([a]));
    let r = w.call("GET", "/v1/policies", None, b"");
    let r: Value = serde_json::from_str(&r.body).unwrap();
    let table: Value = serde_json::from_str(r["table"].as_str().unwrap()).unwrap();
    assert_eq!(table["policies"][hex::encode(public(3))]["state"], "purged");
    // it all restarts as it stands, the expiry included
    let again = w.restarted();
    assert!(matches!(again.state().closed(&public(2)), Status::Expired { .. }));
    assert_eq!(again.records().len(), w.records().len());
}

// The first request after the deadline, on a cold object, asks for a read
// first (`need`) and is answered again: the expiry it set off is stored all
// the same, not lost with the first answer
#[test]
fn an_expiry_set_off_by_an_answer_asked_again_is_stored() {
    use commonty_accounts_worker::closing::{Change as C, Status, CLOSE_SECONDS};
    use commonty_accounts_worker::mailside::MailSide;
    use commonty_accounts_worker::numbers::request_bytes;
    let side = || Some(MailSide { names: signing(77), users: signing(78), link_origin: "https://commonty.org".into() });
    let mut w = World::new();
    closer_in(&mut w);
    w.s.set_mail(side());
    w.one(closing(C::Close, 3, 1)).unwrap();
    let since = w.now;
    let mut cold = w.restarted();
    cold.set_mail(side());
    w.s = cold;
    w.now = since + CLOSE_SECONDS;
    let (rid, subject, account) = ([1u8; 16], [2u8; 32], public(OWNER));
    let sig = signing(50).sign(&request_bytes(&rid, &subject, &account, w.now));
    let body = json!({ "rid": hex::encode(rid), "subject": hex::encode(subject), "account": hex::encode(account),
                       "by": hex::encode(public(50)), "time": w.now, "signature": hex::encode(sig.to_bytes()) });
    let (r, asked) = w.glue("POST", "/v1/git/number", body.to_string().as_bytes());
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(asked > 0, "the cold answer asks for a read first");
    let again = w.restarted();
    assert!(matches!(again.state().closed(&public(2)), Status::Expired { .. }));
    assert_eq!(again.records().last().unwrap().signed.action, "expire-account");
}

// An erased account's address is forgotten by the mail side only while no
// other account uses it, compared as the mail Worker compares (in any case):
// as its current address, its sign-up one or one it left that still hears.
// Asked again when the last notice is sent
#[test]
fn an_erased_accounts_address_is_kept_while_another_account_uses_it() {
    use commonty_accounts_worker::closing::{Change as C, CLOSE_SECONDS};
    use commonty_accounts_core::signin::DAY;
    // ann (ann@example.org) and bea, who signs up with `signup`
    let world = |signup: &str| {
        let mut w = World::new();
        closer_in(&mut w);
        w.s.set_mail(Some(commonty_accounts_worker::mailside::MailSide { names: signing(77), users: signing(78), link_origin: "https://commonty.org".into() }));
        w.one(signed(&names_act(OWNER, 3, Action::Invite(public(6))), 50)).unwrap();
        w.batch(vec![signed(&names_act(6, 1, Action::Claim(name("bea"))), 6)], json!({ "email": signup })).unwrap();
        w.one(register(6, 1, 7, 8)).unwrap();
        w.one(closing(C::Close, 3, 1)).unwrap();
        w
    };
    let expire = |w: &mut World| {
        let e = w.s.expire_due(w.now);
        w.keep(&e);
        let erased = w.s.outbox().into_iter().find(|e| e.event == "account-erased").unwrap();
        assert_eq!(erased.to, "ann@example.org");
        erased.forget
    };
    // what the mail Worker is told with ann's last notice
    let sent = |w: &mut World| -> Value {
        w.s.mail_due(w.now, w.now, &mut OsRng).iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
            .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
            .find(|m| m["op"] == "account-erased").unwrap()["forget"].clone()
    };
    // bea signed up with it in capitals, and moved on long ago
    let mut w = world("ANN@EXAMPLE.ORG");
    email_change(&mut w, 6, 8, 1, "bea@example.org").unwrap();
    w.now += CLOSE_SECONDS;
    assert!(!expire(&mut w));
    assert_eq!(sent(&mut w), false);
    // it is bea's current address
    let mut w = world("bea@example.org");
    email_change(&mut w, 6, 8, 1, "Ann@Example.Org").unwrap();
    w.now += CLOSE_SECONDS;
    assert!(!expire(&mut w));
    assert_eq!(sent(&mut w), false);
    // bea left it this week: it still hears
    let mut w = world("bea@example.org");
    email_change(&mut w, 6, 8, 1, "ann@EXAMPLE.org").unwrap();
    w.now += CLOSE_SECONDS - DAY;
    email_change(&mut w, 6, 8, 2, "bea2@example.org").unwrap();
    w.now += DAY;
    assert!(!expire(&mut w));
    assert_eq!(sent(&mut w), false);
    // nobody's at the expiry, but bea's by the time the notice goes
    let mut w = world("bea@example.org");
    w.now += CLOSE_SECONDS;
    assert!(expire(&mut w));
    email_change(&mut w, 6, 8, 1, "ANN@example.org").unwrap();
    assert_eq!(sent(&mut w), false);
    // and nobody's then either: forgotten
    let mut w = world("bea@example.org");
    w.now += CLOSE_SECONDS;
    assert!(expire(&mut w));
    assert_eq!(sent(&mut w), true);
}

// A close is told to the current address, each address left that still
// hears and the sign-up one, each a separate address here; the reminder a
// week before the deadline goes to the current one
#[test]
fn a_close_is_told_to_the_current_the_still_hearing_and_the_sign_up_address() {
    use commonty_accounts_core::signin::DAY;
    use commonty_accounts_worker::closing::{Change as C, CLOSE_SECONDS, REMIND_BEFORE};
    let mut w = World::new();
    closer_in(&mut w);
    w.s.set_mail(Some(commonty_accounts_worker::mailside::MailSide { names: signing(77), users: signing(78), link_origin: "https://commonty.org".into() }));
    // signed up with ann@example.org, left it weeks ago; left ann@b.example yesterday
    email_change(&mut w, 2, 4, 1, "ann@b.example").unwrap();
    w.now += 30 * DAY;
    email_change(&mut w, 2, 4, 2, "ann@c.example").unwrap();
    w.now += DAY;
    w.one(closing(C::Close, 3, 1)).unwrap();
    let mut told: Vec<String> = w.s.outbox().into_iter().filter(|e| e.event == "account-closed").map(|e| e.to).collect();
    told.sort();
    assert_eq!(told, vec!["ann@b.example", "ann@c.example", "ann@example.org"]);
    let remind: Vec<_> = w.s.outbox().into_iter().filter(|e| e.event == "account-closing").collect();
    assert_eq!(remind.len(), 1);
    assert_eq!((remind[0].to.as_str(), remind[0].next_at), ("ann@c.example", w.now + CLOSE_SECONDS - REMIND_BEFORE));
    // the reminder is sent when due, with the deadline
    let due = |w: &mut World| -> Vec<Value> {
        w.s.mail_due(w.now, w.now, &mut OsRng).iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
            .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
            .filter(|m| m["op"] == "account-closing").collect()
    };
    let closed_at = w.now;
    assert!(due(&mut w).is_empty());
    w.now = closed_at + CLOSE_SECONDS - REMIND_BEFORE;
    let sent = due(&mut w);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["until"], closed_at + CLOSE_SECONDS);
}

// A log whose expiry comes before the deadline does not check: no reader
// takes it, whatever the Worker that served it says
#[test]
fn an_early_expiry_breaks_the_log() {
    use commonty_accounts_worker::closing::{Change as C, CLOSE_SECONDS};
    let mut w = World::new();
    closer_in(&mut w);
    w.one(closing(C::Close, 3, 1)).unwrap();
    let since = w.now;
    w.now = since + CLOSE_SECONDS;
    w.s.expire_due(w.now);
    let mut log = w.records();
    check_log(fleet(), &admins(), &log).unwrap();
    // the same expiry stamped a second before the deadline, its chain made good
    let n = log.len() - 1;
    let prev: [u8; 32] = hex::decode(&log[n - 1].hash).unwrap().try_into().unwrap();
    let act = Act::Closing(commonty_accounts_worker::closing::Entry { account: public(2), by: public(2), seq: 2, change: C::Expire, at: since + CLOSE_SECONDS - 1 });
    log[n].at = since + CLOSE_SECONDS - 1;
    log[n].hash = hex::encode(chain(&prev, n as u64, log[n].at, &signed_bytes(&fleet(), &act, &public(2)), &[0; 64]));
    assert!(format!("{:?}", check_log(fleet(), &admins(), &log).unwrap_err()).contains("NotDue"));
}

// The notices of a close: every address that hears of a removal, a reminder
// a week before, taken back by a restore; an erased account's notices are
// found by the account, never by an address another account shares, and an
// address is forgotten only while nobody uses it, in any case
#[test]
fn closing_notices_go_to_every_address_and_erasing_touches_no_one_elses() {
    use commonty_accounts_worker::closing::{Change as C, CLOSE_SECONDS, REMIND_BEFORE};
    let mut w = World::new();
    closer_in(&mut w);
    w.s.set_mail(Some(commonty_accounts_worker::mailside::MailSide { names: signing(77), users: signing(78), link_origin: "https://commonty.org".into() }));
    // ann moves to a new address: the sign-up one still hears this week
    email_change(&mut w, 2, 4, 1, "ann@new.example").unwrap();
    w.one(closing(C::Close, 3, 1)).unwrap();
    let since = w.now;
    let closed: Vec<String> = w.s.outbox().into_iter().filter(|e| e.event == "account-closed").map(|e| e.to).collect();
    assert_eq!(closed, vec!["ann@new.example".to_string(), "ann@example.org".to_string()]);
    let remind = w.s.outbox().into_iter().find(|e| e.event == "account-closing").unwrap();
    assert_eq!(remind.next_at, since + CLOSE_SECONDS - REMIND_BEFORE);
    // restored: the reminder goes; closed again: a new one
    w.one(closing(C::Restore, 4, 2)).unwrap();
    assert!(!w.s.outbox().iter().any(|e| e.event == "account-closing"));
    w.one(closing(C::Close, 3, 3)).unwrap();
    let since = w.now;
    // another member signs up with ann's old address, in capitals
    w.one(signed(&names_act(OWNER, 3, Action::Invite(public(6))), 50)).unwrap();
    w.batch(vec![signed(&names_act(6, 1, Action::Claim(name("bea"))), 6)], json!({ "email": "ANN@Example.org" })).unwrap();
    w.one(register(6, 1, 7, 8)).unwrap();
    w.one(add_way(6, 8, 2, 9, DEVICE)).unwrap();
    let beas = |w: &World| w.s.outbox().into_iter().filter(|e| e.account.as_deref() == Some(hex::encode(public(6)).as_str())).count();
    let before = beas(&w);
    assert!(before > 0);
    // an admin removes ann meanwhile: the expiry comes all the same
    w.one(signed(&names_act(OWNER, 4, Action::Remove(public(2))), 50)).unwrap();
    w.now = since + CLOSE_SECONDS;
    w.call("GET", "/v1/info", None, b"");
    assert!(matches!(w.s.state().closed(&public(2)), commonty_accounts_worker::closing::Status::Expired { .. }));
    assert_eq!(w.s.next_expiry_at(), None);
    // bea's notices are hers still; ann's last notices drop no address in use
    assert_eq!(beas(&w), before);
    let last: Vec<_> = w.s.outbox().into_iter().filter(|e| e.event == "account-erased").collect();
    assert_eq!(last.len(), 1);
    let due = w.s.mail_due(w.now, w.now, &mut OsRng);
    let erased = due.iter().map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
        .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
        .find(|m| m["op"] == "account-erased").unwrap();
    // the current address ann@new.example: nobody else's, so forgotten
    assert_eq!(erased["email"], "ann@new.example");
    assert_eq!(erased["forget"], true);
}

// Deployed before its seed is set: tokens are off, said plainly, and nothing
// else changes. A box then takes no paid copy (it can read no month's key)
// and keeps its owner's and the fleet's
#[test]
fn without_the_allowance_seed_only_tokens_are_off() {
    let mut w = World::new();
    w.s.set_allowance(None, Some([7; 32]));
    let k = w.call("GET", "/v1/allowance/key", None, b"");
    assert_eq!((k.status, k.body.contains("no allowance key")), (503, true), "{}", k.body);
    let check = json!({ "box": "", "entries": [], "time": w.now, "signature": "" }).to_string();
    assert!(w.call("POST", "/v1/allowance/check", None, check.as_bytes()).status >= 400);
    assert_eq!(w.call("GET", "/v1/info", None, b"").status, 200);
}

// Without a seed the Worker says so itself, word for word as the object does;
// from the first request after one is set, the object is asked and gives the key
#[test]
fn a_missing_allowance_key_is_said_without_the_object_and_a_new_one_is_seen_at_once() {
    use commonty_accounts_worker::answers::{keepable, no_allowance_key};
    let mut w = World::new();
    w.s.set_allowance(None, Some([7; 32]));
    let month = commonty_accounts_worker::allowance::month_of(w.now);
    for query in [None, Some(format!("month={month}")), Some("month=1".into())] {
        let object = w.call("GET", "/v1/allowance/key", query.as_deref(), b"");
        assert_eq!(no_allowance_key("GET", "/v1/allowance/key", false), Some((object.status, object.body.as_str())));
    }
    w.s.set_allowance(Some([9; 32]), Some([7; 32]));
    assert_eq!(no_allowance_key("GET", "/v1/allowance/key", true), None);
    assert!(!keepable("GET", "/v1/allowance/key", None), "no answer about the key is kept");
    let key = w.call("GET", "/v1/allowance/key", Some(&format!("month={month}")), b"");
    assert_eq!((key.status, key.body.contains("\"key\"")), (200, true), "{}", key.body);
    // everything else is the object's, seed or none
    for (method, path) in [("POST", "/v1/allowance/key"), ("POST", "/v1/allowance/check"), ("POST", "/v1/allowance/issue"), ("GET", "/v1/info"), ("GET", "/v1/log")] {
        assert_eq!(no_allowance_key(method, path, false), None, "{method} {path}");
    }
}

// Shared content's rows in the object's memory and storage (content.rs)
mod content_rows {
    use super::*;
    use commonty_accounts_worker::content::{GateQuery, Namespace, ReaderPost, Request, Version};

    const NAMES: u8 = 77;

    // org_world with acme's record, ann a member of it (Write)
    pub fn shared() -> (World, Key) {
        let (mut w, acme) = org_world();
        let rec = org_rec(&acme);
        w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
        comes_in(&mut w, &rec, 1, 1, 51, json!({"do": "add", "key": hex::encode(public(1)), "role": "member"}));
        w.s.access.attester = Some(signing(NAMES));
        // as the object: rows are read when asked for, and only so many kept
        w.s.content.lazy = true;
        (w, rec)
    }

    pub fn thing(n: u32) -> String {
        let mut t = [7u8; 32];
        t[..4].copy_from_slice(&n.to_be_bytes());
        hex::encode(t)
    }

    pub fn space(rec: &Key, n: u32) -> Namespace {
        Namespace { record: hex::encode(rec), service: "files".into(), thing: thing(n) }
    }

    // a request as the object answers it; an answer still asking for rows
    // after glue.rs's tries is what it says "busy" to
    pub fn ask(w: &mut World, route: &str, body: Value) -> Reply {
        let (r, _) = w.glue("POST", &format!("/v1/content/{route}"), body.to_string().as_bytes());
        assert!(r.need.is_empty(), "{route} never got its rows, still asking for {:?}", r.need);
        r
    }

    pub fn gate(w: &mut World, ns: &Namespace) -> Value {
        let q = GateQuery { namespace: ns.clone(), challenge: hex::encode([1; 32]), object: None };
        let r = ask(w, "gate", json!(q));
        assert_eq!(r.status, 200, "{}", r.body);
        serde_json::from_str(&r.body).unwrap()
    }

    fn keyset(w: &mut World, ns: &Namespace) -> (String, u64) {
        let g = gate(w, ns);
        (g["keyset"].as_str().unwrap().into(), g["epoch"].as_u64().unwrap())
    }

    pub fn reader_body(w: &mut World, ns: &Namespace, account: u8, by: u8) -> Value {
        let (keyset, epoch) = keyset(w, ns);
        let reader = signing(90);
        let mut p = ReaderPost { namespace: ns.clone(), account: hex::encode(public(account)), by: hex::encode(public(by)), at: w.now,
            keyset, epoch, generation: 0, reader: hex::encode(reader.verifying_key().to_bytes()), members: vec![hex::encode(public(by))],
            proof: String::new(), signature: String::new() };
        p.proof = hex::encode(reader.sign(&p.proof_bytes(&fleet())).to_bytes());
        p.signature = hex::encode(signing(by).sign(&p.bytes(&fleet())).to_bytes());
        json!(p)
    }

    pub fn name_reader(w: &mut World, ns: &Namespace, account: u8, by: u8) -> Reply {
        let body = reader_body(w, ns, account, by);
        ask(w, "reader", body)
    }

    // the first save of a thing: its head and its index entry
    pub fn save(w: &mut World, ns: &Namespace, account: u8, by: u8) -> Reply {
        let (keyset, epoch) = keyset(w, ns);
        let version = Version { sequence: 0, ciphertext: hex::encode([2; 32]), blob_root: hex::encode([3; 32]), blob_bytes: 1, blob_count: 1,
            logical: hex::encode([4; 32]), protected: hex::encode([0; 32]), keyset, epoch, generation: 0,
            names: w.records().len() as u64, access: 2, deleted: false };
        let mut r = Request { namespace: ns.clone(), account: hex::encode(public(account)), by: hex::encode(public(by)), at: w.now,
            previous: hex::encode([0; 32]), operation: "edit".into(), version, signature: String::new() };
        r.signature = hex::encode(signing(by).sign(&r.bytes(&fleet())).to_bytes());
        ask(w, "commit", json!(r))
    }

    // Reader rows of things never saved, as a client that retried a failing
    // save with a new thing each time left them, filled the object's memory;
    // the rows a save needs sort before theirs, so reading one threw out the
    // other, and every member's save answered "busy" until a restart.
    #[test]
    fn a_memory_full_of_reader_rows_blocks_no_ones_save() {
        let (mut w, rec) = shared();
        name_reader(&mut w, &space(&rec, 0), 1, 51);
        let row = w.store.0[&space(&rec, 0).reader_key().unwrap()].clone();
        for n in 1..600 {
            w.store.0.insert(space(&rec, n).reader_key().unwrap(), row.clone());
            gate(&mut w, &space(&rec, n));
        }
        let ns = space(&rec, 5000);
        let r = name_reader(&mut w, &ns, OWNER, 50);
        assert_eq!(r.status, 200, "{}", r.body);
        let r = save(&mut w, &ns, OWNER, 50);
        assert_eq!(r.status, 200, "{}", r.body);
        assert!(w.store.0.contains_key(&ns.storage_key().unwrap()));
    }

    use commonty_accounts_worker::content::{sweep, sweep_due, Due, RefsPost, Sweep, SWEEP_GRACE, MOST_UNSAVED, SWEPT, UNSAVED, UNSAVED_FOR, UNSAVED_HELD};

    fn reader_row(w: &World, ns: &Namespace) -> bool {
        w.store.0.contains_key(&ns.reader_key().unwrap())
    }

    fn refs(w: &mut World, ns: &Namespace, account: u8, by: u8, objects: usize) -> Reply {
        let mut p = RefsPost { namespace: ns.clone(), account: hex::encode(public(account)), by: hex::encode(public(by)), at: w.now,
            objects: (0..objects).map(|i| hex::encode([i as u8 + 1; 32])).collect(), signature: String::new() };
        p.signature = hex::encode(signing(by).sign(&p.bytes(&fleet())).to_bytes());
        ask(w, "refs", json!(p))
    }

    fn refs_rows(w: &World) -> usize {
        w.store.0.keys().filter(|k| k.starts_with("~cf:")).count()
    }

    // the object evicted and loaded again, as glue.rs loads it: no row from "~" on
    fn evicted(w: &mut World) {
        let stored = w.store.0.iter().filter(|(k, _)| k.as_str() < "~").map(|(k, v)| (k.clone(), v.clone())).collect();
        w.s = Service::restore(fleet(), admins(), stored).unwrap();
        w.s.access.attester = Some(signing(NAMES));
        w.s.content.lazy = true;
    }

    // glue.rs's sweep, as the upload `version`
    fn swept_as(w: &mut World, version: &str) -> Option<Sweep> {
        if !w.s.content.look(w.now) {
            return None;
        }
        match sweep_due(w.store.0.get(SWEPT).map(String::as_str), version, w.now) {
            Due::No => return None,
            Due::Later(value) => {
                w.store.0.insert(SWEPT.into(), value);
                return None;
            }
            Due::Now => {}
        }
        let rows = w.store.0.iter().filter(|(k, _)| k.starts_with('~')).map(|(k, v)| (k.clone(), v.clone())).collect();
        let (writes, done) = sweep(&rows, version, w.now);
        w.s.content.swept(&writes);
        w.keep(&writes);
        Some(done)
    }

    fn swept(w: &mut World) -> Option<Sweep> {
        swept_as(w, "one")
    }

    // One member, a new thing each time and nothing ever saved: at most
    // MOST_UNSAVED rows, told how long to wait, and no one else held up
    #[test]
    fn one_member_holds_only_so_many_rows_of_things_never_saved() {
        let (mut w, rec) = shared();
        let saved = space(&rec, 1000);
        assert_eq!(name_reader(&mut w, &saved, 1, 51).status, 200);
        assert_eq!(save(&mut w, &saved, 1, 51).status, 200);
        let n = MOST_UNSAVED as u32;
        // the saved thing frees its place; reader and reference rows share one bound
        for i in 0..n - 1 {
            assert_eq!(name_reader(&mut w, &space(&rec, i), 1, 51).status, 200);
            w.now += 1;
        }
        assert_eq!(refs(&mut w, &space(&rec, n - 1), 1, 51, 2).status, 200);
        let rows = w.store.0.len();
        for i in n..n + 20 {
            let r = name_reader(&mut w, &space(&rec, i), 1, 51);
            assert_eq!(r.status, 429, "{}", r.body);
            let wait = r.retry_after.unwrap();
            assert!(wait > 0 && wait <= UNSAVED_HELD);
            assert_eq!(serde_json::from_str::<Value>(&r.body).unwrap()["retry_after"], wait);
        }
        assert_eq!(refs(&mut w, &space(&rec, n + 30), 1, 51, 1).status, 429);
        assert_eq!(w.store.0.len(), rows, "a refusal stores nothing");
        // naming the same thing again, another member, and a saved thing
        assert_eq!(name_reader(&mut w, &space(&rec, 3), 1, 51).status, 200);
        assert_eq!(name_reader(&mut w, &space(&rec, 2000), OWNER, 50).status, 200);
        assert_eq!(refs(&mut w, &saved, 1, 51, 3).status, 200);
        // an hour on, the oldest gives way: cold, so within the glue's asks
        w.now += UNSAVED_HELD;
        evicted(&mut w);
        let r = name_reader(&mut w, &space(&rec, n), 1, 51);
        assert_eq!(r.status, 200, "{}", r.body);
        assert!(!reader_row(&w, &space(&rec, 0)) && reader_row(&w, &space(&rec, 1)) && reader_row(&w, &space(&rec, n)));
        assert!(reader_row(&w, &saved), "a saved thing's row never gives way");
        evicted(&mut w);
        assert_eq!(refs(&mut w, &space(&rec, n + 1), 1, 51, 1).status, 200);
        assert!(!reader_row(&w, &space(&rec, 1)));
        // no references is no row
        let held = refs_rows(&w);
        assert_eq!(refs(&mut w, &saved, 1, 51, 0).status, 200);
        assert_eq!(refs_rows(&w), held - 1);
    }

    // A row the old Worker wrote a moment before the deploy, for a save still
    // in flight, has no age: nobody's first save after the deploy loses it
    #[test]
    fn the_first_sweep_after_a_deploy_leaves_young_rows() {
        let (mut w, rec) = shared();
        let ns = space(&rec, 1);
        assert_eq!(name_reader(&mut w, &ns, 1, 51).status, 200);
        w.store.0.retain(|k, _| !k.starts_with(UNSAVED));
        evicted(&mut w);
        for _ in 0..3 {
            assert_eq!(swept(&mut w), None);
            assert!(reader_row(&w, &ns));
            w.now += SWEEP_GRACE / 3 - 1;
        }
        assert_eq!(save(&mut w, &ns, 1, 51).status, 200);
        assert!(!gate(&mut w, &ns)["reader"].is_null());
        w.now += SWEEP_GRACE;
        assert_eq!(swept(&mut w).unwrap().readers_removed, 0, "saved by now");
        // rolled back and deployed again: the old code's rows are young again
        let other = space(&rec, 2).reader_key().unwrap();
        let row = w.store.0[&ns.reader_key().unwrap()].clone();
        w.store.0.insert(other.clone(), row);
        w.now += 2 * 86_400;
        assert_eq!(swept_as(&mut w, "two"), None);
        assert!(w.store.0.contains_key(&other));
        w.now += SWEEP_GRACE;
        assert_eq!(swept_as(&mut w, "two").unwrap().readers_removed, 1);
    }

    #[test]
    fn rows_of_things_never_saved_run_out_and_saved_things_keep_theirs() {
        let (mut w, rec) = shared();
        let (saved, unsaved, later) = (space(&rec, 1), space(&rec, 2), space(&rec, 3));
        for ns in [&saved, &unsaved] {
            assert_eq!(name_reader(&mut w, ns, 1, 51).status, 200);
            assert_eq!(refs(&mut w, ns, 1, 51, 1).status, 200);
        }
        assert_eq!(save(&mut w, &saved, 1, 51).status, 200);
        // left by a Worker that kept no lists: gone at the first sweep
        let old = space(&rec, 9).reader_key().unwrap();
        let row = w.store.0[&saved.reader_key().unwrap()].clone();
        w.store.0.insert(old.clone(), row);
        // the first content request after a deploy takes nothing away
        assert_eq!(swept(&mut w), None);
        w.now += SWEEP_GRACE;
        let done = swept(&mut w).unwrap();
        assert_eq!(done, Sweep { saved: 1, readers_removed: 1, refs_removed: 0, unsaved_kept: 2 });
        assert!(!w.store.0.contains_key(&old) && reader_row(&w, &unsaved));
        // once a day, and a cold object reads when it last did
        w.now += 3600;
        assert_eq!(swept(&mut w), None);
        w.now += UNSAVED_FOR - 3600 - SWEEP_GRACE;
        evicted(&mut w);
        assert_eq!(name_reader(&mut w, &later, 1, 51).status, 200);
        let done = swept(&mut w).unwrap();
        assert_eq!(done, Sweep { saved: 1, readers_removed: 1, refs_removed: 1, unsaved_kept: 1 });
        assert!(!reader_row(&w, &unsaved) && reader_row(&w, &later) && reader_row(&w, &saved));
        assert_eq!(refs_rows(&w), 1);
        assert!(gate(&mut w, &unsaved)["reader"].is_null(), "memory forgot it too");
        // its writer opens it again, and it is named again
        assert_eq!(name_reader(&mut w, &unsaved, 1, 51).status, 200);
        assert!(!gate(&mut w, &unsaved)["reader"].is_null());
        // a list with nothing left goes
        w.now += UNSAVED_FOR;
        swept(&mut w).unwrap();
        assert!(!w.store.0.keys().any(|k| k.starts_with(UNSAVED)));
        assert!(reader_row(&w, &saved));
        // the whole store, lists and sweep time and all, loads again natively
        w.restarted();
    }
}

// a full mailbox is a wait with a length, the oldest message's time left
#[test]
fn a_full_mailbox_says_how_long_to_wait() {
    use commonty_accounts_worker::service::MAILBOX_MAX;
    let mut w = World::new();
    for i in 0..MAILBOX_MAX {
        assert_eq!(w.call("PUT", &format!("/v1/mailbox/{i:032x}"), None, b"x").status, 200);
    }
    w.now += 100;
    let r = w.call("PUT", &format!("/v1/mailbox/{}", "f".repeat(32)), None, b"x");
    assert_eq!((r.status, r.retry_after), (503, Some(MAILBOX_SECS - 100)));
    assert_eq!(serde_json::from_str::<Value>(&r.body).unwrap()["retry_after"], MAILBOX_SECS - 100);
    w.now += MAILBOX_SECS - 100;
    assert_eq!(w.call("PUT", &format!("/v1/mailbox/{}", "f".repeat(32)), None, b"x").status, 200);
}

// The guests ledger (guestbook.rs) as devices reach it.

// a request as the object's glue takes it: rows read and listed, asked again
fn asked(w: &mut World, path: &str, body: &Value) -> Result<Value, (u16, String)> {
    for _ in 0..4 {
        let r = w.call("POST", path, None, body.to_string().as_bytes());
        if r.need.is_empty() && r.list.is_none() {
            return if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap()) } else { Err((r.status, r.body)) };
        }
        for k in r.need {
            let v = w.store.0.get(&k).cloned();
            w.s.supply(&k, v);
        }
        if let Some(p) = r.list {
            let rows = w.store.0.iter().filter(|(k, _)| k.starts_with(&p)).map(|(k, v)| (k.clone(), v.clone())).collect();
            w.s.guestbook_rows(rows);
        }
    }
    panic!("asked to read forever")
}

fn guest_step(w: &mut World, account: u8, by: u8, at: u64, act: Value) -> Result<Value, (u16, String)> {
    use commonty_accounts_worker::guestbook::{step_bytes, Act};
    let a: Act = serde_json::from_value(act.clone()).unwrap();
    let sig = signing(by).sign(&step_bytes(&fleet(), &public(account), &public(by), &a, at));
    let body = json!({ "account": hex::encode(public(account)), "by": hex::encode(public(by)), "act": act, "time": at,
        "signature": hex::encode(sig.to_bytes()) });
    asked(w, "/v1/guests", &body)
}

fn guest_read(w: &mut World, account: u8, by: u8) -> Result<Value, (u16, String)> {
    use commonty_accounts_worker::guestbook::read_bytes;
    let at = w.now;
    let sig = signing(by).sign(&read_bytes(&fleet(), &public(account), &public(by), at));
    let body = json!({ "account": hex::encode(public(account)), "by": hex::encode(public(by)), "time": at,
        "signature": hex::encode(sig.to_bytes()) });
    asked(w, "/v1/guests/read", &body)
}

fn ledger_of(v: Value) -> Value {
    assert_eq!(v["k"], "guests");
    serde_json::from_str(v["body"].as_str().unwrap()).unwrap()
}

// the servers' records in an answer, and whether the whole ledger is with them
fn servers_of(v: &Value) -> (BTreeMap<String, Value>, bool) {
    assert_eq!(v["k"], "guests-list");
    let mut out = BTreeMap::new();
    let mut whole = false;
    for r in v["records"].as_array().unwrap() {
        let body: Value = serde_json::from_str(r["body"].as_str().unwrap()).unwrap();
        match r["k"].as_str().unwrap() {
            "guests" => whole = true,
            "guests-at" => drop(out.insert(body["thing"].as_str().unwrap().to_string(), body)),
            k => panic!("{k}"),
        }
    }
    (out, whole)
}

// gus takes the link: he is answered with that server's guests, never the
// whole ledger; the ledger as a member's device then reads it
fn accepted(w: &mut World, at: u64) -> Value {
    let (servers, whole) = servers_of(&guest_step(w, 5, 71, at, accept()).unwrap());
    assert!(!whole && servers.len() == 1);
    ledger_of(guest_read(w, OWNER, 50).unwrap())
}

const LINK: [u8; 32] = [88; 32];

fn link_token() -> String {
    hex::encode(commonty_accounts_guests::link_key(&LINK).verifying_key().to_bytes())
}

// ann invites a guest to the names log; it takes a name and signs in
fn gus_in(w: &mut World, ann_seq: u64) {
    w.one(signed(&names_act(1, ann_seq, Action::InviteGuest(public(5))), 51)).unwrap();
    w.one(signed(&names_act(5, 1, Action::Claim(name("gus"))), 5)).unwrap();
    w.one(register(5, 1, 70, 71)).unwrap();
}

fn accept() -> Value {
    let proof = commonty_accounts_guests::prove(&LINK, &public(5));
    json!({ "do": "accept", "token": link_token(), "name": "Gus", "proof": hex::encode(proof) })
}

fn guests_world() -> (World, Key) {
    use commonty_accounts_worker::mailside::MailSide;
    let (mut w, acme) = org_world();
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: String::new() }));
    gus_in(&mut w, 2);
    (w, acme)
}

#[test]
fn a_guest_step_is_taken_only_from_a_device_that_speaks_for_its_account_now() {
    let (mut w, _) = guests_world();
    let game = commonty_accounts_guests::game_thing(&public(OWNER), "craft");
    let invite = json!({ "do": "invite", "thing": game, "token": link_token() });
    let now = w.now;
    let refused_as = |r: Result<Value, (u16, String)>, status: u16, why: &str| {
        let (s, body) = r.unwrap_err();
        assert!(s == status && body.contains(why), "{s} {body} is not {status} {why}");
    };
    // five minutes of clock and no more
    for at in [now + 301, now - 301] {
        refused_as(guest_step(&mut w, OWNER, 50, at, invite.clone()), 400, "clock");
    }
    // another account's device, a key that is no device, no such account
    assert!(guest_step(&mut w, OWNER, 51, now, invite.clone()).is_err());
    assert!(guest_step(&mut w, OWNER, OWNER, now, invite.clone()).is_err());
    assert!(guest_step(&mut w, 99, 50, now, invite.clone()).is_err());
    assert!(guest_read(&mut w, OWNER, 51).is_err());
    // a member who does not manage it, and a guest
    refused_as(guest_step(&mut w, 1, 51, now, invite.clone()), 409, "NotManager");
    refused_as(guest_step(&mut w, 5, 71, now, invite.clone()), 409, "NotMember");
    let l = ledger_of(guest_step(&mut w, OWNER, 50, now + 300, invite).unwrap());
    assert_eq!((l["guests"].clone(), l["grants"].clone()), (json!([]), json!([])));
    assert_eq!(w.store.0.keys().filter(|k| k.starts_with("~guests/")).count(), 1);
    let l = accepted(&mut w, now);
    assert_eq!(l["guests"][0]["key"], hex::encode(public(5)));
    assert_eq!(l["grants"][0]["thing"], game);
    assert_eq!(l["grants"][0]["by"], hex::encode(public(OWNER)));
    // the link's row went, the grant has its own
    let rows: Vec<&String> = w.store.0.keys().filter(|k| k.starts_with("~guests/")).collect();
    assert!(rows.len() == 1 && rows[0].starts_with("~guests/g"), "{rows:?}");
    // the ledger is for members' devices
    assert_eq!(ledger_of(guest_read(&mut w, 1, 51).unwrap()), l);
    refused_as(guest_read(&mut w, 5, 71), 403, "only members");
    // unchanged facts sign nothing new and write nothing
    let before = w.store.0.clone();
    assert_eq!(ledger_of(guest_read(&mut w, OWNER, 50).unwrap()), l);
    assert_eq!(w.store.0, before);
    // after a restart the same ledger is read back from its rows
    let back = w.restarted();
    w.s = back;
    w.s.set_mail(Some(commonty_accounts_worker::mailside::MailSide {
        names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: String::new() }));
    assert_eq!(ledger_of(guest_read(&mut w, OWNER, 50).unwrap()), l);
    // the guest's account closed: its grants go at the next read
    w.one(signed(&names_act(5, 2, Action::Close), 71)).unwrap();
    let after = ledger_of(guest_read(&mut w, OWNER, 50).unwrap());
    assert_eq!((after["guests"].clone(), after["grants"].clone()), (json!([]), json!([])));
    assert!(after["version"].as_u64() > l["version"].as_u64());
    assert!(w.store.0.keys().all(|k| !k.starts_with("~guests/")));
}

#[test]
fn a_member_who_is_removed_takes_the_guests_they_invited() {
    let (mut w, _) = guests_world();
    let game = commonty_accounts_guests::game_thing(&public(1), "craft");
    let now = w.now;
    guest_step(&mut w, 1, 51, now, json!({ "do": "invite", "thing": game, "token": link_token() })).unwrap();
    let l = accepted(&mut w, now);
    assert_eq!(l["grants"].as_array().unwrap().len(), 1);
    w.one(signed(&names_act(OWNER, 4, Action::Remove(public(1))), 50)).unwrap();
    let after = ledger_of(guest_read(&mut w, OWNER, 50).unwrap());
    assert_eq!(after["grants"], json!([]));
    assert!(guest_read(&mut w, 1, 51).is_err());
}

#[test]
fn an_organisations_game_is_shared_by_those_it_lets_manage_everything() {
    let (mut w, acme) = guests_world();
    let rec = org_rec(&acme);
    let game = commonty_accounts_guests::game_thing(&acme, "craft");
    let invite = json!({ "do": "invite", "thing": game, "token": link_token() });
    let now = w.now;
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    assert!(guest_step(&mut w, 1, 51, now, invite.clone()).is_err(), "not yet hers to share");
    let g = |rung: &str| json!({"do": "grant", "who": {"person": hex::encode(public(1))}, "rung": rung, "at": "everything"});
    comes_in(&mut w, &rec, 1, 1, 51, g("write"));
    assert!(guest_step(&mut w, 1, 51, now, invite.clone()).is_err(), "write is not managing");
    w.post("/v1/access", change(&w, &rec, 2, OWNER, 50, g("manage"))).unwrap();
    guest_step(&mut w, 1, 51, now, invite).unwrap();
    let l = accepted(&mut w, now);
    assert_eq!(l["grants"][0]["thing"], game);
    // taken back in the organisation: the guest's grant goes with it
    w.post("/v1/access", change(&w, &rec, 3, OWNER, 50, g("write"))).unwrap();
    assert_eq!(ledger_of(guest_read(&mut w, OWNER, 50).unwrap())["grants"], json!([]));
}

fn with_servers(mut body: Value) -> Value {
    body["servers"] = json!(true);
    body
}

// Each server's guests are a record of their own: a guest hears of the ones
// their step was about and of no other server, guest or name; a member's
// device that asks for them gets every one, with the whole ledger for boxes
// of an earlier release. A record moves only when its own guests do, and
// stays, empty, after the last one left
#[test]
fn a_guest_is_answered_with_their_own_servers_and_nothing_else() {
    use commonty_accounts_guests::{game_thing, link_key, prove};
    use commonty_accounts_worker::guestbook::{read_bytes, short_key};
    let (mut w, _) = guests_world();
    let now = w.now;
    // a second guest, zed (6), on another server
    w.one(signed(&names_act(1, 3, Action::InviteGuest(public(6))), 51)).unwrap();
    w.one(signed(&names_act(6, 1, Action::Claim(name("zed"))), 6)).unwrap();
    w.one(register(6, 1, 72, 73)).unwrap();
    let (craft, mine) = (game_thing(&public(OWNER), "craft"), game_thing(&public(1), "mine"));
    let link = |n: u8| (hex::encode(link_key(&[n; 32]).verifying_key().to_bytes()), n);
    let take = |w: &mut World, who: u8, by: u8, l: &(String, u8), name: &str| {
        let proof = hex::encode(prove(&[l.1; 32], &public(who)));
        guest_step(w, who, by, now, json!({ "do": "accept", "token": l.0, "name": name, "proof": proof })).unwrap()
    };
    guest_step(&mut w, 1, 51, now, json!({ "do": "invite", "thing": mine, "token": link(61).0 })).unwrap();
    let zed = take(&mut w, 6, 73, &link(61), "Zed");
    assert!(zed.to_string().contains("Zed"));
    guest_step(&mut w, OWNER, 50, now, json!({ "do": "invite", "thing": craft, "token": link(62).0 })).unwrap();
    let gus = take(&mut w, 5, 71, &link(62), "Gus");
    let (servers, whole) = servers_of(&gus);
    assert!(!whole && servers.keys().eq([&craft]) && !gus.to_string().contains("Zed"), "{gus}");
    let said = &servers[&craft]["grants"][0];
    assert_eq!((&said["guest"], &said["name"], &said["by"]), (&json!(short_key(&public(5))), &json!("Gus"), &json!(short_key(&public(OWNER)))));
    // leaving a server he is not on tells him nothing of it
    let none = guest_step(&mut w, 5, 71, now, json!({ "do": "leave", "thing": mine })).unwrap();
    assert_eq!(servers_of(&none), (BTreeMap::new(), false));
    // a member's device: as before unless it asks, then every server's
    let ask = {
        let sig = hex::encode(signing(50).sign(&read_bytes(&fleet(), &public(OWNER), &public(50), now)).to_bytes());
        with_servers(json!({ "account": hex::encode(public(OWNER)), "by": hex::encode(public(50)), "time": now, "signature": sig }))
    };
    let l = ledger_of(guest_read(&mut w, OWNER, 50).unwrap());
    let (all, whole) = servers_of(&asked(&mut w, "/v1/guests/read", &ask).unwrap());
    assert!(whole && all.len() == 2 && all.contains_key(&craft) && all.contains_key(&mine));
    assert_eq!(all[&craft], servers[&craft], "the same record for everyone");
    assert!(all[&mine]["version"].as_u64() < all[&craft]["version"].as_u64() && all[&craft]["version"].as_u64() <= l["version"].as_u64());
    // the last guest leaves: the record stands, empty and newer, also after
    // a restart, and the other server's is unmoved
    let left = servers_of(&guest_step(&mut w, 5, 71, now, json!({ "do": "leave", "thing": null })).unwrap()).0;
    assert!(left.keys().eq([&craft]) && left[&craft]["grants"] == json!([]) && left[&craft]["version"].as_u64() > all[&craft]["version"].as_u64());
    let back = w.restarted();
    w.s = back;
    w.s.set_mail(Some(commonty_accounts_worker::mailside::MailSide {
        names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: String::new() }));
    let (again, _) = servers_of(&asked(&mut w, "/v1/guests/read", &ask).unwrap());
    assert_eq!((&again[&craft], &again[&mine]), (&left[&craft], &all[&mine]));
    // a ledger kept before servers had records: they are signed at the next
    // read, past every version said before
    let mut kept: Value = serde_json::from_str(&w.store.0["~guests"]).unwrap();
    let was = kept["version"].as_u64();
    kept.as_object_mut().unwrap().remove("servers").unwrap();
    w.store.0.insert("~guests".into(), kept.to_string());
    let back = w.restarted();
    w.s = back;
    w.s.set_mail(Some(commonty_accounts_worker::mailside::MailSide {
        names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: String::new() }));
    let (moved, _) = servers_of(&asked(&mut w, "/v1/guests/read", &ask).unwrap());
    assert!(moved.keys().eq([&mine]) && moved[&mine]["version"].as_u64() > was && moved[&mine]["grants"] == all[&mine]["grants"]);
}

// a box of the storage Worker's current list reads all of it, by its own
// signature, a few times an hour; nobody else does by that road
#[test]
fn a_box_of_the_fleet_reads_the_ledger() {
    use commonty_accounts_worker::allowance::box_message;
    use commonty_accounts_worker::guestbook::{box_bytes, BOX_READS};
    let (mut w, _) = guests_world();
    w.now = 7200;
    let now = w.now;
    let game = commonty_accounts_guests::game_thing(&public(OWNER), "craft");
    guest_step(&mut w, OWNER, 50, now, json!({ "do": "invite", "thing": game, "token": link_token() })).unwrap();
    accepted(&mut w, now);
    let (storage, home, other) = (SigningKey::from_bytes(&[93; 32]), SigningKey::from_bytes(&[94; 32]), SigningKey::from_bytes(&[96; 32]));
    let entry = |n: &str, k: &SigningKey| {
        let key = k.verifying_key().to_bytes();
        json!({ "name": n, "key": hex::encode(key), "at": 7, "sig": hex::encode(storage.sign(box_message(n, &key, 7).as_bytes()).to_bytes()) })
    };
    let ask = |by: Value, k: &SigningKey, time: u64| {
        let key: [u8; 32] = hex::decode(by["key"].as_str().unwrap()).unwrap().try_into().unwrap();
        json!({ "box": by, "time": time, "signature": hex::encode(k.sign(&box_bytes(&fleet(), &key, time)).to_bytes()) })
    };
    let good = ask(entry("home1", &home), &home, now);
    let path = "/v1/guests/box";
    // no storage Worker's key, then no list at hand: no answer
    assert_eq!(asked(&mut w, path, &good).unwrap_err().0, 503);
    w.s.set_allowance(None, Some(storage.verifying_key().to_bytes()));
    w.s.set_allowance_storage(Some("http://storage.invalid".into()));
    assert!(w.s.allowance_boxes_due(path, now).is_some());
    assert_eq!(asked(&mut w, path, &good).unwrap_err().0, 503);
    let list = |e: Vec<Value>| json!({ "boxes": e }).to_string();
    w.s.set_allowance_boxes(&list(vec![entry("home2", &other)]), now);
    assert_eq!(asked(&mut w, path, &good).unwrap_err().0, 409, "a box taken off the list");
    w.s.set_allowance_boxes(&list(vec![entry("home1", &home), entry("home2", &other)]), now);
    // another box's entry, a stale time, an entry the storage Worker did not sign
    assert_eq!(asked(&mut w, path, &ask(entry("home1", &home), &other, now)).unwrap_err().0, 403);
    assert_eq!(asked(&mut w, path, &ask(entry("home1", &home), &home, now - 1000)).unwrap_err().0, 400);
    let mut forged = entry("home1", &home);
    forged["at"] = json!(8);
    assert_eq!(asked(&mut w, path, &ask(forged, &home, now)).unwrap_err().0, 403);
    for _ in 0..BOX_READS {
        let (servers, whole) = servers_of(&asked(&mut w, path, &good).unwrap());
        assert!(whole && servers.len() == 1);
    }
    assert_eq!(asked(&mut w, path, &good).unwrap_err().0, 429);
    assert!(asked(&mut w, path, &ask(entry("home2", &other), &other, now)).is_ok(), "each box its own count");
    w.now += 3600;
    let later = w.now;
    assert!(asked(&mut w, path, &ask(entry("home1", &home), &home, later)).is_ok());
}

#[test]
fn guest_steps_are_counted_by_the_hour() {
    use commonty_accounts_worker::guestbook::RATE;
    let (mut w, _) = guests_world();
    let game = commonty_accounts_guests::game_thing(&public(OWNER), "craft");
    w.now = 7200;
    let invite = |n: u32| {
        let mut t = [3u8; 32];
        t[..4].copy_from_slice(&n.to_le_bytes());
        json!({ "do": "invite", "thing": game, "token": hex::encode(t) })
    };
    for n in 0..RATE {
        guest_step(&mut w, OWNER, 50, 7200, invite(n)).unwrap();
    }
    assert_eq!(guest_step(&mut w, OWNER, 50, 7200, invite(RATE)).unwrap_err().0, 429);
    w.now = 7200 + 3599;
    assert_eq!(guest_step(&mut w, OWNER, 50, 7200 + 3599, invite(RATE)).unwrap_err().0, 429);
    w.now = 7200 + 3600;
    guest_step(&mut w, OWNER, 50, 7200 + 3600, invite(RATE)).unwrap();
}

#[test]
fn a_months_start_and_its_last_second_fall_in_their_months() {
    use commonty_accounts_worker::allowance as al;
    for year in 1970..2420u32 {
        for m in 1..=12u32 {
            let month = year * 100 + m;
            let start = al::month_start(month);
            assert_eq!(al::month_of(start), month);
            if start > 0 {
                assert_eq!(al::month_of(start - 1), al::prev_month(month), "before {month}");
                let days = (start - al::month_start(al::prev_month(month))) / 86_400;
                assert!((28..=31).contains(&days), "{month}: {days}");
            }
        }
    }
    assert_eq!(al::month_start(202603), 1_772_323_200);
    assert_eq!(al::month_start(200003), 951_868_800);
    for (month, ok) in [(197001, true), (999912, true), (196912, false), (1000001, false), (202600, false), (202613, false)] {
        assert_eq!(al::month_ok(month), ok, "{month}");
    }
    assert_eq!((al::BOXES_EVERY, al::GRACE, al::SKEW, al::CHECKS_AN_HOUR), (3600, 172_800, 300, 4));
    // a token of last month counts for the first two days of this one
    let march = al::month_start(202603);
    assert!(al::accepted(202602, march + al::GRACE - 1) && !al::accepted(202602, march + al::GRACE));
}

#[test]
fn a_token_is_read_only_in_its_one_form() {
    use commonty_accounts_worker::allowance::{self as al, Token};
    let t = Token::dummy(202612, &mut OsRng).to_string();
    let parts: Vec<&str> = t.split('.').collect();
    assert_eq!(Token::parse(&t).unwrap().to_string(), t);
    let (i, o) = (parts[1].to_uppercase(), parts[2].to_uppercase());
    for bad in [
        format!("{t}.0"),
        format!("2026120.{}.{}", parts[1], parts[2]),
        format!("+02612.{}.{}", parts[1], parts[2]),
        format!("202613.{}.{}", parts[1], parts[2]),
        format!("202612.{i}.{}", parts[2]),
        format!("202612.{}.{o}", parts[1]),
    ] {
        assert!(Token::parse(&bad).is_none(), "{bad}");
    }
    let mut p = al::blind(202612, 2, &mut OsRng).unwrap();
    let (ev, proof) = al::evaluate(&al::ALLOWANCE, &[5; 32], 202612, &p.blinded, &mut OsRng).unwrap();
    let key = al::month_key(&al::ALLOWANCE, &[5; 32], 202612).unwrap();
    assert_eq!(al::finish(&p, &key, &ev, &proof).unwrap().len(), 2);
    assert!(al::finish(&p, &key, &ev[..1], &proof).unwrap_err().contains("number"));
    p.states.pop();
    assert!(al::finish(&p, &key, &ev, &proof).unwrap_err().contains("number"));
}

// what is signed names every field, and a box's entry is this exact text
#[test]
fn the_allowances_signed_bytes_name_every_field() {
    use commonty_accounts_worker::allowance as al;
    let base = al::issue_bytes(&al::ALLOWANCE, &[1; 32], &[2; 32], 3, 202601, &[[4; 32]]);
    for other in [
        al::issue_bytes(&al::ALLOWANCE, &[9; 32], &[2; 32], 3, 202601, &[[4; 32]]),
        al::issue_bytes(&al::ALLOWANCE, &[1; 32], &[9; 32], 3, 202601, &[[4; 32]]),
        al::issue_bytes(&al::ALLOWANCE, &[1; 32], &[2; 32], 9, 202601, &[[4; 32]]),
        al::issue_bytes(&al::ALLOWANCE, &[1; 32], &[2; 32], 3, 202602, &[[4; 32]]),
        al::issue_bytes(&al::ALLOWANCE, &[1; 32], &[2; 32], 3, 202601, &[[9; 32]]),
    ] {
        assert_ne!(base, other);
    }
    assert!(base.starts_with(al::ISSUE_CONTEXT));
    let e = |s: &[&str]| al::check_bytes(&al::ALLOWANCE, &[1; 32], 3, &s.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    assert_ne!(e(&["ab", "c"]), e(&["a", "bc"]));
    assert_ne!(e(&["a"]), al::check_bytes(&al::ALLOWANCE, &[9; 32], 3, &["a".into()]));
    assert_ne!(e(&["a"]), al::check_bytes(&al::ALLOWANCE, &[1; 32], 9, &["a".into()]));
    assert!(e(&[]).starts_with(al::CHECK_CONTEXT));
    assert_eq!(al::box_message("home1", &[0xab; 32], 7), format!("commonty storage box v1\nhome1\n{}\n7", "ab".repeat(32)));
}

// the local service reads the storage Worker's list over HTTP
#[test]
fn the_boxes_list_is_what_the_storage_worker_answers_with_200() {
    use std::io::{Read, Write};
    let serve = |status: &'static str| {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/storage/boxes", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut got = vec![];
            let mut buf = [0u8; 1024];
            while !got.ends_with(b"{}") {
                let n = c.read(&mut buf).unwrap();
                assert!(n > 0);
                got.extend_from_slice(&buf[..n]);
            }
            write!(c, "HTTP/1.1 {status}\r\ncontent-length: 4\r\nconnection: close\r\n\r\nlist").unwrap();
            String::from_utf8(got).unwrap()
        });
        (commonty_accounts_worker::allowance::fetch_boxes(&url), h.join().unwrap())
    };
    let (text, asked) = serve("200 OK");
    assert_eq!(text.as_deref(), Some("list"));
    assert!(asked.starts_with("POST /storage/boxes "), "{asked}");
    assert_eq!(serve("503 Service Unavailable").0, None);
}

#[test]
fn a_box_is_answered_up_to_each_limit_and_no_further() {
    use commonty_accounts_worker::allowance::{self as al, Token};
    let mut w = World::new();
    owner_in(&mut w);
    let seed = [44u8; 32];
    let storage = SigningKey::from_bytes(&[93; 32]);
    w.s.set_allowance(Some(seed), Some(storage.verifying_key().to_bytes()));
    w.s.set_allowance_storage(Some("https://storage.invalid/".into()));
    w.now = al::month_start(202603) + 100;
    let entry = |n: &str, k: &SigningKey| {
        let key = k.verifying_key().to_bytes();
        json!({ "name": n, "key": hex::encode(key), "at": 7, "sig": hex::encode(storage.sign(al::box_message(n, &key, 7).as_bytes()).to_bytes()) })
    };
    let check = |w: &mut World, name: &str, k: &SigningKey, time: u64, entries: &[String]| {
        let sig = k.sign(&al::check_bytes(&al::ALLOWANCE, &k.verifying_key().to_bytes(), time, entries));
        let body = json!({ "box": entry(name, k), "time": time, "entries": entries, "signature": hex::encode(sig.to_bytes()) });
        for _ in 0..4 {
            let r = w.call("POST", "/v1/allowance/check", None, body.to_string().as_bytes());
            if r.need.is_empty() && r.list.is_none() {
                return (r.status, r.body);
            }
            for k in r.need {
                let v = w.store.0.get(&k).cloned();
                w.s.supply(&k, v);
            }
            if let Some(p) = r.list {
                let keys = w.store.0.keys().filter(|k| k.starts_with(&p)).cloned().collect();
                w.s.supply_list(&p, keys);
            }
        }
        panic!("asked to read forever")
    };
    let pad = || (0..al::BATCH).map(|_| Token::dummy(202603, &mut OsRng).to_string()).collect::<Vec<_>>();
    let (a, b) = (SigningKey::from_bytes(&[94; 32]), SigningKey::from_bytes(&[95; 32]));
    let (long, longer) = ("n".repeat(64), "n".repeat(65));
    let listed = |w: &mut World| {
        let at = w.now;
        w.s.set_allowance_boxes(&json!({ "boxes": [entry(&long, &a), entry("home2", &b), entry(&longer, &b)] }).to_string(), at);
    };
    listed(&mut w);
    let now = w.now;
    let due = |w: &World, at| w.s.allowance_boxes_due("/v1/allowance/check", at);
    assert_eq!(due(&w, now + al::BOXES_EVERY - 1), None);
    assert_eq!(due(&w, now + al::BOXES_EVERY).as_deref(), Some("https://storage.invalid/storage/boxes"));
    // the box's clock, and a name of 64 at most
    for time in [now - al::SKEW - 1, now + al::SKEW + 1] {
        assert_eq!(check(&mut w, "home2", &b, time, &pad()).0, 400, "{time}");
    }
    let r = check(&mut w, &longer, &b, now, &pad());
    assert!(r.1.contains("ignature"), "{r:?}");
    let r = check(&mut w, &long, &a, now + al::SKEW, &pad());
    assert_eq!(r.0, 200, "{r:?}");
    for _ in 1..al::CHECKS_AN_HOUR {
        assert_eq!(check(&mut w, &long, &a, now, &pad()).0, 200);
    }
    // another box in between does not reset the first's count
    assert_eq!(check(&mut w, "home2", &b, now - al::SKEW, &pad()).0, 200);
    assert_eq!(check(&mut w, &long, &a, now, &pad()).0, 429);
    // the list counts for twice the reading interval, and no longer
    w.now = now + 2 * al::BOXES_EVERY - 1;
    let at = w.now;
    assert_eq!(check(&mut w, &long, &a, at, &pad()).0, 200, "a new hour");
    w.now += 1;
    assert_eq!(check(&mut w, &long, &a, at, &pad()).0, 503);
    // last month's spent tokens stay while they can still count
    w.now = al::month_start(202603) + 10;
    listed(&mut w);
    let old = "~ts:202602:aa".to_string();
    let older = "~ts:202601:bb".to_string();
    w.store.0.insert(old.clone(), "1".into());
    w.store.0.insert(older.clone(), "1".into());
    let back = w.restarted();
    w.s = back;
    w.s.set_allowance(Some(seed), Some(storage.verifying_key().to_bytes()));
    listed(&mut w);
    let at = w.now;
    assert_eq!(check(&mut w, &long, &a, at, &pad()).0, 200);
    assert!(w.store.0.contains_key(&old) && !w.store.0.contains_key(&older));
    // a key is published only for the months whose tokens count
    let key = |w: &mut World, q: &str| w.s.tokens_route("GET", "allowance/key", Some(q), b"", al::month_start(202603) + al::GRACE, &mut OsRng).unwrap().status;
    assert_eq!((key(&mut w, "month=202603"), key(&mut w, "month=202602"), key(&mut w, "month=202001")), (200, 404, 404));
}

// A finish that was not made from this login's answer opens nothing, and
// does not start the count of guesses again.
#[test]
fn a_password_login_finishes_only_with_what_its_own_password_made() {
    let mut w = World::new();
    owner_in(&mut w);
    let pw = b"correct horse battery staple";
    let (upload, _, cid) = register_password(&mut w, 50, 1, pw).unwrap();
    let add = add_way(OWNER, 50, 2, 70, PASSWORD);
    w.batch(vec![add], json!({ "password": B64.encode(&upload), "password_cid": cid })).unwrap();
    let login = |w: &mut World| {
        let start = password::client_login_start(&mut OsRng, pw).unwrap();
        let a = w.post("/v1/password/login", json!({ "name": "david", "request": B64.encode(&start.message) })).unwrap();
        let resp = B64.decode(a["response"].as_str().unwrap()).unwrap();
        let (fin, _, _) = password::client_login_finish(&mut OsRng, &start.state, pw, &resp).unwrap();
        (a["id"].clone(), fin, a["left"].as_u64().unwrap())
    };
    let finish = |w: &mut World, id: &Value, fin: &[u8]| w.post("/v1/password/finish", json!({ "id": id, "finalization": B64.encode(fin) }));
    let (first, fin, left) = login(&mut w);
    let (second, _, _) = login(&mut w);
    refused(finish(&mut w, &second, &fin), "wrong password");
    refused(finish(&mut w, &second, &fin), "that login is over");
    refused(finish(&mut w, &first, &[0; 64]), "wrong password");
    let (third, fin, after) = login(&mut w);
    assert_eq!(after, left - 2, "a refused finish leaves the guesses spent");
    finish(&mut w, &third, &fin).unwrap();
    assert_eq!(login(&mut w).2, FREE_GUESSES - 1, "a right one starts the count again");
}

// Fleet orders and members' signatures, judged against the replayed log
// (fleet.rs; the control Worker's use of it)
#[test]
fn a_fleet_order_is_taken_only_whole_fresh_and_from_a_current_admins_device() {
    use commonty_accounts_core::policy::Purpose;
    use commonty_accounts_worker::fleet::{admin_bytes, verify_admin, verify_member, AdminCommand, AuthorityCache, FRESH_SECONDS};
    let mut w = World::new();
    owner_in(&mut w);
    ann_in(&mut w);
    let records = w.records();
    let n = records.len() as u64;
    let mut cache = AuthorityCache::new(fleet(), admins());
    cache.append(&records).unwrap();
    assert_eq!(cache.count(), n);
    assert_eq!(hex::encode(cache.head()), records.last().unwrap().hash);
    let st = cache.current().unwrap();
    let now = 10_000;
    let order = |account: u8, by: u8| {
        let mut a = AdminCommand { fleet: fleet(), account: public(account), by: public(by), names_count: n, sequence: 5,
            issued_at: now, expires_at: now + FRESH_SECONDS, scope: [7; 32], signature: String::new() };
        a.signature = hex::encode(signing(by).sign(&admin_bytes(&a)).to_bytes());
        a
    };
    let judged = |a: &AdminCommand| verify_admin(st, a, &fleet(), n, &[7; 32], now, 4);
    let good = order(OWNER, 50);
    assert_eq!(judged(&good), Ok(()));
    assert!(verify_admin(st, &good, &[1; 32], n, &[7; 32], now, 4).is_err(), "another fleet");
    assert!(verify_admin(st, &good, &fleet(), n, &[8; 32], now, 4).is_err(), "another action");
    assert!(verify_admin(st, &good, &fleet(), n - 1, &[7; 32], now, 4).is_err(), "a log not yet read");
    assert!(verify_admin(st, &good, &fleet(), n + 1, &[7; 32], now, 4).is_ok());
    assert!(verify_admin(st, &good, &fleet(), n, &[7; 32], now, 5).is_err(), "a sequence used");
    assert!(verify_admin(st, &good, &fleet(), n, &[7; 32], now + FRESH_SECONDS + 1, 4).is_err(), "expired");
    assert!(judged(&order(2, 61)).is_err(), "a member is no admin");
    assert!(judged(&order(OWNER, 61)).is_err(), "another account's device");
    let mut unsigned = good.clone();
    unsigned.sequence += 1;
    assert!(judged(&unsigned).is_err(), "changed after signing");

    let sig = hex::encode(signing(61).sign(b"do it").to_bytes());
    let member = |account: u8, by: u8, bytes: &[u8]| verify_member(st, &public(account), &public(by), bytes, &sig, Purpose::ContentWrite, now);
    assert_eq!(member(2, 61, b"do it"), Ok(()));
    assert!(member(2, 61, b"do that").is_err());
    assert!(member(OWNER, 61, b"do it").is_err());
    assert!(member(99, 61, b"do it").is_err());

    // the pin: the log is read on only if it passes through the same entry
    let head = cache.head();
    let pinned = |count: u64, head: Key| {
        let mut c = AuthorityCache::new(fleet(), admins());
        c.pin(count, head)?;
        Ok::<_, String>(c)
    };
    assert!(pinned(0, [1; 32]).is_err());
    assert!(cache.pin(n, head).is_err(), "only before a replay");
    let mut c = pinned(n, head).unwrap();
    c.append(&records[..2]).unwrap();
    assert!(c.current().is_err(), "behind the pin");
    c.append(&records[2..]).unwrap();
    assert!(c.current().is_ok());
    let mut other = pinned(n, [1; 32]).unwrap();
    other.append(&records[..2]).unwrap();
    assert!(other.append(&records[2..]).unwrap_err().contains("persisted pin"));
    assert_eq!(other.count(), 2, "nothing of a refused page is kept");
}

#[test]
fn a_closed_organisation_manages_no_guest() {
    let (mut w, acme) = guests_world();
    let rec = org_rec(&acme);
    let game = commonty_accounts_guests::game_thing(&acme, "craft");
    let now = w.now;
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    guest_step(&mut w, OWNER, 50, now, json!({ "do": "invite", "thing": game, "token": link_token() })).unwrap();
    let l = accepted(&mut w, now);
    assert_eq!(l["grants"].as_array().unwrap().len(), 1);
    w.post("/v1/access", change(&w, &rec, 1, OWNER, 50, json!({"do": "close"}))).unwrap();
    assert_eq!(ledger_of(guest_read(&mut w, OWNER, 50).unwrap())["grants"], json!([]));
    assert!(guest_step(&mut w, OWNER, 50, now, json!({ "do": "invite", "thing": game, "token": "07".repeat(32) })).is_err());
}

#[test]
fn only_what_is_taken_back_leaves_its_row_and_an_invite_runs_out() {
    use commonty_accounts_guests::{game_thing, INVITE_LIFE};
    let (mut w, _) = guests_world();
    let (one, two) = (game_thing(&public(OWNER), "one"), game_thing(&public(OWNER), "two"));
    let now = w.now;
    let token = hex::encode(public(5));
    for thing in [&one, &two] {
        guest_step(&mut w, OWNER, 50, now, json!({ "do": "invite", "thing": thing, "token": link_token() })).unwrap();
        guest_step(&mut w, 5, 71, now, accept()).unwrap();
    }
    let l = ledger_of(guest_step(&mut w, OWNER, 50, now, json!({ "do": "invite", "thing": one, "token": token })).unwrap());
    let rows = |w: &World| w.store.0.keys().filter(|k| k.starts_with("~guests/")).cloned().collect::<Vec<_>>();
    let before = rows(&w);
    assert_eq!(before.len(), 3);
    let after = ledger_of(guest_step(&mut w, OWNER, 50, now, json!({ "do": "revoke", "guest": hex::encode(public(5)), "thing": two })).unwrap());
    assert_eq!(after["grants"].as_array().unwrap().iter().map(|g| g["thing"].clone()).collect::<Vec<_>>(), [json!(one)]);
    let left = rows(&w);
    assert!(left.len() == 2 && left.iter().all(|k| before.contains(k)), "{left:?}");
    // the open invite runs out: its row goes, the signed ledger stays
    w.now = now + INVITE_LIFE + 1;
    let read = ledger_of(guest_read(&mut w, OWNER, 50).unwrap());
    assert_eq!(read["version"], after["version"]);
    assert!(rows(&w).len() == 1 && rows(&w)[0].starts_with("~guests/g"), "{:?}", rows(&w));
    let stored = w.store.0.clone();
    guest_read(&mut w, OWNER, 50).unwrap();
    assert_eq!(w.store.0, stored);
    assert!(l["version"].as_u64() < after["version"].as_u64());
}

#[test]
fn a_read_of_the_ledger_is_signed_for_its_account_and_time() {
    use commonty_accounts_worker::guestbook::read_bytes;
    let (mut w, _) = guests_world();
    let now = w.now;
    let sig = hex::encode(signing(50).sign(&read_bytes(&fleet(), &public(OWNER), &public(50), now)).to_bytes());
    let body = |account: u8, time: u64| json!({ "account": hex::encode(public(account)), "by": hex::encode(public(50)), "time": time, "signature": sig });
    asked(&mut w, "/v1/guests/read", &body(OWNER, now)).unwrap();
    for bad in [body(OWNER, now + 1), body(1, now)] {
        let (status, why) = asked(&mut w, "/v1/guests/read", &bad).unwrap_err();
        assert!(why.contains("ignature"), "{status} {why}");
    }
}

#[test]
fn a_time_in_a_message_is_written_as_the_calendar_has_it() {
    use commonty_accounts_worker::held::at_utc;
    for (t, written) in [
        (0, "1970-01-01 00:00"),
        (951_827_696, "2000-02-29 12:34"),
        (1_709_164_799, "2024-02-28 23:59"),
        (1_735_689_599, "2024-12-31 23:59"),
        (1_798_765_323, "2027-01-01 01:02"),
        (4_102_444_800, "2100-01-01 00:00"),
    ] {
        assert_eq!(at_utc(t), written, "{t}");
    }
}

#[test]
fn a_hold_link_is_read_only_whole_and_only_under_the_users_key() {
    use commonty_accounts_worker::held::{is_held, read_token, token, Ask, Held};
    let users = SigningKey::from_bytes(&[92; 32]);
    let ask = Ask { account: [1; 32], key: [2; 32], by: [3; 32], since: 4, expires: 5 };
    let t = token(&users, &ask);
    assert_eq!(read_token(&users.verifying_key(), &t), Some(ask));
    assert_eq!(read_token(&SigningKey::from_bytes(&[93; 32]).verifying_key(), &t), None);
    for bad in [String::new(), t[..t.len() - 4].to_string(), format!("{t}AAAA"), "A".repeat(401)] {
        assert_eq!(read_token(&users.verifying_key(), &bad), None, "{bad}");
    }
    // a hold is of one ask: account, key, asker and time
    let held = [Held { account: [1; 32], key: [2; 32], by: [3; 32], since: 4, expires: 5, dead: false }];
    let p = |key: u8, by: u8, since| commonty_accounts_core::signin::Pending {
        key: [key; 32], since, by: [by; 32], wait: 1, contestable: false, disputed: false,
    };
    assert!(is_held(&held, &[1; 32], &p(2, 3, 4)));
    assert!(!is_held(&held, &[9; 32], &p(2, 3, 4)));
    for other in [p(9, 3, 4), p(2, 9, 4), p(2, 3, 9)] {
        assert!(!is_held(&held, &[1; 32], &other), "{other:?}");
    }
}

// two asks at once: holding one says nothing of the other, and a link's page
// is good until it expires
#[test]
fn a_hold_link_holds_its_own_ask_and_runs_out() {
    use commonty_accounts_worker::held::{at_utc, read_token};
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    w.one(first_invite(OWNER)).unwrap();
    w.batch(vec![signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)], json!({ "email": "david@example.org" }))
        .unwrap();
    w.one(register(OWNER, 1, OWNER, 50)).unwrap();
    let users = SigningKey::from_bytes(&[92; 32]);
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: users.clone(), link_origin: "https://commonty.org".into() }));
    for (seq, key) in [(2, 51), (3, 52), (4, 53)] {
        w.one(add_way(OWNER, 50, seq, key, DEVICE)).unwrap();
    }
    w.now = 1_798_765_323;
    w.one(remove_way(OWNER, 52, 5, 51)).unwrap();
    w.one(remove_way(OWNER, 52, 6, 53)).unwrap();
    let tokens: Vec<String> = w.s.mail_due(w.now, w.now, &mut OsRng).iter()
        .map(|d| serde_json::from_str::<Value>(&d.body).unwrap())
        .filter_map(|b| b["message"].as_str().map(|m| serde_json::from_str::<Value>(m).unwrap()))
        .filter(|m| m["op"] == "removal")
        .map(|m| m["hold"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(tokens.len(), 2);
    let asked = |w: &mut World, t: &str, at: u64| w.s.handle("GET", "/v1/is-this-you", Some(&format!("t={t}")), b"", at, &mut OsRng);
    let now = w.now;
    let first = asked(&mut w, &tokens[0], now);
    let when = at_utc(now + commonty_accounts_core::signin::DAY);
    assert!(first.body.contains(&when) && first.body.contains("david"), "{}", first.body);
    assert_eq!(w.call("POST", "/v1/is-this-you", None, format!("t={}", tokens[0]).as_bytes()).status, 200);
    assert_eq!(asked(&mut w, &tokens[1], now).body, asked(&mut w, &tokens[1], now).body);
    assert!(asked(&mut w, &tokens[1], now).body.contains(&when), "the second ask is not held");
    assert_ne!(asked(&mut w, &tokens[0], now).body, asked(&mut w, &tokens[1], now).body);
    let expires = read_token(&users.verifying_key(), &tokens[1]).unwrap().expires;
    assert_eq!(asked(&mut w, &tokens[1], expires - 1).status, 200);
    assert_eq!(asked(&mut w, &tokens[1], expires).status, 410);
    w.now = expires;
    assert_eq!(w.call("POST", "/v1/is-this-you", None, format!("t={}", tokens[1]).as_bytes()).status, 410);
    assert_eq!(w.s.held().len(), 1);
}

#[test]
fn a_change_is_read_as_exactly_what_its_text_says() {
    use commonty_accounts_core::access::{Grant, Kind, Op, Rung, Service, Where, Who};
    use commonty_accounts_core::org::{Leaving, Removers, Role, Settings, StorageMode};
    use commonty_accounts_worker::orgs::{op_from, Parsed, OP_MAX};
    let k = hex::encode([7u8; 32]);
    let key = [7u8; 32];
    let parsed = |v: Value| match op_from(&v.to_string()) {
        Ok(Parsed::Op(op)) => Some(format!("{op:?}")),
        Ok(Parsed::Create(c)) => Some(format!("create {:?} {}", c.kind, hex::encode(c.whose))),
        Err(_) => None,
    };
    let is = |v: Value, op: Op| assert_eq!(parsed(v.clone()), Some(format!("{op:?}")), "{v}");
    for (name, kind) in [("family", Kind::Family), ("work", Kind::Work), ("personal", Kind::Personal)] {
        assert_eq!(parsed(json!({"do": "create", "kind": name, "whose": k})), Some(format!("create {kind:?} {k}")));
    }
    for (name, role) in [("owner", Role::Owner), ("admin", Role::Admin), ("member", Role::Member), ("guest", Role::Guest)] {
        is(json!({"do": "add", "key": k, "role": name}), Op::Add(key, role));
        is(json!({"do": "setRole", "key": k, "role": name}), Op::SetRole(key, role));
    }
    for (name, rung) in [("read", Rung::Read), ("comment", Rung::Comment), ("write", Rung::Write), ("manage", Rung::Manage), ("owner", Rung::Owner)] {
        let who = Who::Person(key);
        let at = Where::Thing(Service::Movies, key);
        is(json!({"do": "grant", "who": {"person": k}, "rung": name, "at": {"thing": ["movies", k]}}), Op::Grant(Grant { who, rung, at }));
    }
    is(json!({"do": "ungrant", "who": {"team": 3}, "at": {"service": "photos"}}), Op::Ungrant(Who::Team(3), Where::Service(Service::Photos)));
    for (s, l, r, storage, leaving, removers) in [
        ("shared", "go", "owners", StorageMode::Shared, Leaving::Go, Removers::Owners),
        ("owners", "stay", "ownersAndAdmins", StorageMode::Owners, Leaving::Stay, Removers::OwnersAndAdmins),
    ] {
        is(json!({"do": "configure", "storage": s, "leaving": l, "removers": r}), Op::Configure(Settings { storage, leaving, removers, hidden: 0 }));
    }
    is(json!({"do": "addTeam", "name": "t".repeat(64)}), Op::AddTeam(vec![b't'; 64]));
    is(json!({"do": "dropTeam", "team": 2}), Op::DropTeam(2));
    is(json!({"do": "join", "team": 2, "key": k}), Op::Join(2, key));
    is(json!({"do": "part", "team": 2, "key": k}), Op::Part(2, key));
    is(json!({"do": "remove", "key": k}), Op::Remove(key));
    is(json!({"do": "leave"}), Op::Leave);
    is(json!({"do": "succeed"}), Op::Succeed);
    is(json!({"do": "close"}), Op::Close);
    is(json!({"do": "open", "service": "git"}), Op::Open(Service::Git));
    for bad in [
        json!({"do": "create", "kind": "club", "whose": k}),
        json!({"do": "add", "key": k, "role": "root"}),
        json!({"do": "grant", "who": {"person": k}, "rung": "all", "at": "everything"}),
        json!({"do": "configure", "storage": "none", "leaving": "go", "removers": "owners"}),
        json!({"do": "configure", "storage": "shared", "leaving": "none", "removers": "owners"}),
        json!({"do": "configure", "storage": "shared", "leaving": "go", "removers": "none"}),
        json!({"do": "addTeam", "name": ""}),
        json!({"do": "addTeam", "name": "t".repeat(65)}),
        json!({"do": "addTeam", "name": "a\nb"}),
        json!({"do": "ungrant", "who": {"team": 3}, "at": {"thing": ["git", k, k]}}),
        json!({"do": "take"}),
    ] {
        assert_eq!(parsed(bad.clone()), None, "{bad}");
    }
    let padded = |n: usize| {
        let base = r#"{"do":"leave","x":""}"#;
        base.replace(r#""""#, &format!("\"{}\"", "a".repeat(n - base.len())))
    };
    assert!(op_from(&padded(OP_MAX)).is_ok());
    assert!(op_from(&padded(OP_MAX + 1)).is_err());
}

// what a change says its signer saw: a place in the names log no more than a
// few records back, its head, and a time between that record and the next
#[test]
fn a_change_is_placed_no_further_back_than_allowed() {
    use commonty_accounts_worker::orgs::NAMES_BEHIND;
    let (mut w, acme) = org_world();
    let rec = org_rec(&acme);
    w.post("/v1/access", change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}))).unwrap();
    for n in 0..NAMES_BEHIND {
        w.now += 10;
        w.one(signed(&names_act(OWNER, 4 + n, Action::Invite(public(100 + n as u8))), OWNER)).unwrap();
    }
    let recs = w.records();
    let at_place = |n: usize, at: u64, index: u64| {
        change_at(&rec, index, OWNER, 50, json!({"do": "addTeam", "name": format!("t{index}")}), n as u64, &recs[n - 1].hash, at)
    };
    let far = recs.len() - NAMES_BEHIND as usize - 1;
    refused(w.post("/v1/access", at_place(far, recs[far - 1].at, 1)), "Names");
    let back = far + 1;
    refused(w.post("/v1/access", at_place(back, recs[back - 1].at - 1, 1)), "Time");
    w.post("/v1/access", at_place(recs.len(), recs.last().unwrap().at, 1)).unwrap();
}

// Key lists and public buckets ordered (ordered.rs): a device of the account
// orders each next one; whoever knows the list's id reads it with a nonce,
// signed by the names key
#[test]
fn lists_are_ordered_and_read_fresh() {
    use commonty_accounts_limited::ordered::{self as rule, Order};
    use commonty_accounts_worker::mailside::MailSide;
    let mut w = World::new();
    owner_in(&mut w);
    let names = SigningKey::from_bytes(&[91; 32]);
    w.s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    let fleet = w.s.owner();
    let account = public(OWNER);
    let call = |w: &mut World, path: &str, body: Value| -> Result<Value, u16> {
        for _ in 0..3 {
            let r = w.call("POST", path, None, body.to_string().as_bytes());
            if r.need.is_empty() {
                return if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap()) } else { Err(r.status) };
            }
            for k in r.need {
                let v = w.store.0.get(&k).cloned();
                w.s.supply(&k, v);
            }
        }
        panic!("asked to read forever")
    };
    let order = |w: &mut World, id: [u8; 32], number: u64, digest: u8, public_: bool, device: u8, signed_for: [u8; 32]| {
        let time = w.now;
        let next = Order { number, digest: [digest; 32], public: public_ };
        let sig = signing(device).sign(&rule::order_bytes(&fleet, &account, &signed_for, &next, time));
        call(w, "/v1/ordered", json!({ "account": hex::encode(account), "by": hex::encode(public(device)), "id": hex::encode(id),
            "number": number, "digest": hex::encode([digest; 32]), "public": public_, "time": time, "signature": hex::encode(sig.to_bytes()) }))
    };
    let read = |w: &mut World, id: [u8; 32], nonce: [u8; 32]| -> Option<Order> {
        let v = call(w, "/v1/ordered/read", json!({ "account": hex::encode(account), "id": hex::encode(id), "nonce": hex::encode(nonce) })).unwrap();
        let head = serde_json::from_value::<Option<commonty_accounts_worker::ordered::OrderJson>>(v["head"].clone()).unwrap().map(|h| h.order().unwrap());
        let mut s = [0u8; 64];
        hex::decode_to_slice(v["signature"].as_str().unwrap(), &mut s).unwrap();
        let at = v["at"].as_u64().unwrap();
        let key = names.verifying_key().to_bytes();
        assert!(rule::viewed(&key, &rule::view_bytes(&fleet, &account, &id, head.as_ref(), &nonce, at), &s));
        assert!(!rule::viewed(&key, &rule::view_bytes(&fleet, &account, &id, head.as_ref(), &[0; 32], at), &s));
        head
    };
    let id = [7u8; 32];
    assert_eq!(read(&mut w, id, [1; 32]), None);
    order(&mut w, id, 1, 10, false, 50, id).unwrap();
    order(&mut w, id, 1, 10, false, 50, id).unwrap(); // a retry
    assert_eq!(order(&mut w, id, 1, 11, false, 50, id), Err(409));
    assert_eq!(order(&mut w, id, 3, 11, false, 50, id), Err(409));
    order(&mut w, id, 2, 11, true, 50, id).unwrap();
    assert_eq!(read(&mut w, id, [2; 32]), Some(Order { number: 2, digest: [11; 32], public: true }));
    // only the account's devices order, and a signature is for one list
    assert!(order(&mut w, id, 3, 12, false, 51, id).is_err());
    assert!(order(&mut w, id, 3, 12, false, 50, [8; 32]).is_err());
    assert_eq!(read(&mut w, id, [3; 32]).map(|o| o.number), Some(2));
    // and no more lists than an account may have
    for i in 1..commonty_accounts_worker::ordered::MOST {
        let mut other = [9u8; 32];
        other[..4].copy_from_slice(&i.to_be_bytes());
        order(&mut w, other, 1, 1, false, 50, other).unwrap();
    }
    assert_eq!(order(&mut w, [6; 32], 1, 1, false, 50, [6; 32]), Err(429));
    order(&mut w, id, 3, 12, false, 50, id).unwrap();
}

// invitations into organisations (invited.rs)
fn changes(w: &World, rec: &Key) -> u64 {
    w.s.access.chains[rec].len
}

// `about`: how many changes the record has, for a new one; else the signature of
// the invitation answered
fn say(w: &mut World, rec: &Key, person: u8, say: &str, op: &Value, about: &Value, (account, by): (u8, u8)) -> Result<Value, (u16, String)> {
    use commonty_accounts_worker::invited::{step_bytes, About, Say};
    let said: Say = serde_json::from_value(json!(say)).unwrap();
    let (op, at) = (op.to_string(), w.now);
    let (since, to) = (about.as_u64().unwrap_or_default(), about.as_str().unwrap_or_default());
    let about = if said == Say::Invite { About::Record(since) } else { About::Invitation(to) };
    let sig = signing(by).sign(&step_bytes(&fleet(), rec, &public(person), said, &op, about, &public(account), &public(by), at));
    ask(w, "/v1/access/invite", json!({ "record": hex::encode(rec), "person": hex::encode(public(person)), "say": say, "op": op, "since": since, "to": to,
        "account": hex::encode(public(account)), "by": hex::encode(public(by)), "at": at, "signature": hex::encode(sig.to_bytes()) }))
}

fn invited(w: &mut World, rec: Option<&Key>, account: u8, by: u8) -> Result<Value, (u16, String)> {
    let at = w.now;
    let sig = signing(by).sign(&commonty_accounts_worker::invited::read_bytes(&fleet(), rec, &public(account), &public(by), at));
    ask(w, "/v1/access/invited", json!({ "record": rec.map(hex::encode), "account": hex::encode(public(account)), "by": hex::encode(public(by)),
        "at": at, "signature": hex::encode(sig.to_bytes()) }))
}

// as the object answers: what a request needs is read from storage and it is
// asked again, and nothing of invitations is held between two requests
fn ask(w: &mut World, path: &str, body: Value) -> Result<Value, (u16, String)> {
    let body = body.to_string();
    let mut asked = 0;
    loop {
        let r = w.s.handle("POST", path, None, body.as_bytes(), w.now, &mut OsRng);
        if r.need.is_empty() && r.list.is_none() {
            w.keep(&r.writes);
            if w.s.access.reads {
                assert!(!w.s.access.cold.keys().any(|k| k.starts_with(commonty_accounts_worker::invited::STORED) || k.starts_with(commonty_accounts_worker::invited::YES)), "an invitation is held after its answer");
            }
            return if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap()) } else { Err((r.status, r.body)) };
        }
        assert!(asked < commonty_accounts_worker::service::MOST_ASKS, "{path}: asked too often");
        asked += 1;
        for k in &r.need {
            let v = w.store.0.get(k).cloned();
            w.s.supply(k, v);
        }
        if let Some(p) = &r.list {
            let keys = w.store.0.keys().filter(|k| k.starts_with(p.as_str())).cloned().collect();
            w.s.supply_list(p, keys);
        }
    }
}

fn invite(w: &mut World, rec: &Key, person: u8, op: &Value, by: (u8, u8)) -> Result<Value, (u16, String)> {
    let n = changes(w, rec);
    say(w, rec, person, "invite", op, &json!(n), by)
}

// `person` (their way `way`) says yes to `op`, and the owner makes it
fn comes_in(w: &mut World, rec: &Key, index: u64, person: u8, way: u8, op: Value) {
    say(w, rec, person, "invite", &op, &json!(index), (OWNER, 50)).unwrap();
    let to = invited(w, None, person, way).unwrap()[0]["invitation"]["said"]["signature"].clone();
    say(w, rec, person, "accept", &op, &to, (person, way)).unwrap();
    let c = change(w, rec, index, OWNER, 50, op);
    ask(w, "/v1/access", c).unwrap();
}

fn acme_open(reads: bool) -> (World, Key) {
    let (mut w, acme) = org_world();
    w.s.access.reads = reads;
    let rec = org_rec(&acme);
    let c = change(&w, &rec, 0, OWNER, 50, json!({"do": "create", "kind": "work", "whose": hex::encode(acme)}));
    ask(&mut w, "/v1/access", c).unwrap();
    (w, rec)
}

fn waiting(w: &World) -> usize {
    use commonty_accounts_worker::invited::{MARK, STORED};
    w.store.0.keys().filter(|k| k.starts_with(STORED) || k.starts_with(MARK)).count()
}

#[test]
fn nobody_comes_into_an_organisation_without_their_own_yes() {
    for reads in [false, true] {
        let (mut w, rec) = acme_open(reads);
        let ann = hex::encode(public(1));
        let as_member = json!({"do": "add", "key": ann, "role": "member"});
        let try_it = |w: &mut World, i: u64, op: &Value| {
            let c = change(w, &rec, i, OWNER, 50, op.clone());
            ask(w, "/v1/access", c)
        };
        refused(try_it(&mut w, 1, &as_member), "NotAccepted");
        // all of it by a grant is in as well; a part of it is not
        let all = json!({"do": "grant", "who": {"person": ann}, "rung": "read", "at": "everything"});
        refused(try_it(&mut w, 1, &all), "NotAccepted");
        invite(&mut w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        refused(try_it(&mut w, 1, &as_member), "NotAccepted");
        assert!(mine(&mut w, 1, 51).as_array().unwrap().is_empty(), "invited, and listed as in it");
        refused(read_as(&mut w, &rec, 1, 51), "NotHolder");

        // both sides see it, and it says what it is to
        let hers = invited(&mut w, None, 1, 51).unwrap();
        assert_eq!((&hers[0]["record"], &hers[0]["kind"], &hers[0]["invitation"]["yes"]), (&json!(hex::encode(rec)), &json!("work"), &Value::Null));
        assert_eq!(hers[0]["invitation"]["op"], as_member.to_string());
        assert_eq!(invited(&mut w, Some(&rec), OWNER, 50).unwrap(), hers);
        refused(invited(&mut w, Some(&rec), 1, 51), "NotHolder");
        let to = hers[0]["invitation"]["said"]["signature"].clone();

        // the yes is hers alone, to this change and this invitation
        refused(say(&mut w, &rec, 1, "accept", &as_member, &to, (OWNER, 50)), "NotAllowed");
        refused(say(&mut w, &rec, 1, "accept", &as_member, &json!("another's"), (1, 51)), "NoInvitation");
        let as_admin = json!({"do": "add", "key": ann, "role": "admin"});
        refused(say(&mut w, &rec, 1, "accept", &as_admin, &to, (1, 51)), "NoInvitation");
        say(&mut w, &rec, 1, "accept", &as_member, &to, (1, 51)).unwrap();
        // who may take her in is told with the records, without asking
        assert_eq!(mine(&mut w, OWNER, 50)[0]["accepted"], true);
        assert!(invited(&mut w, Some(&rec), OWNER, 50).unwrap()[0]["invitation"]["yes"].is_object());
        refused(try_it(&mut w, 1, &as_admin), "NotAccepted");
        // asked for the same again it stands; for another, her yes is gone
        invite(&mut w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        assert!(invited(&mut w, None, 1, 51).unwrap()[0]["invitation"]["yes"].is_object());
        invite(&mut w, &rec, 1, &as_admin, (OWNER, 50)).unwrap();
        refused(try_it(&mut w, 1, &as_admin), "NotAccepted");
        refused(try_it(&mut w, 1, &as_member), "NotAccepted");
        // the yes from before is not one to it, nor to the first asked again
        w.now += 1;
        invite(&mut w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        refused(say(&mut w, &rec, 1, "accept", &as_member, &to, (1, 51)), "NoInvitation");

        // a restart between, then her yes, and she is in; nothing of it stays
        let to = invited(&mut w, None, 1, 51).unwrap()[0]["invitation"]["said"]["signature"].clone();
        say(&mut w, &rec, 1, "accept", &as_member, &to, (1, 51)).unwrap();
        w.s = Service::restore(fleet(), admins(), w.store.0.clone().into_iter().collect()).unwrap();
        w.s.access.reads = reads;
        if reads {
            // the object loads none of them at a cold start
            w.s.access.cold.retain(|k, _| !k.starts_with(commonty_accounts_worker::invited::STORED) && !k.starts_with(commonty_accounts_worker::invited::YES));
        }
        try_it(&mut w, 1, &as_member).unwrap();
        assert_eq!(waiting(&w), 0);
        assert_eq!(mine(&mut w, 1, 51)[0]["record"], hex::encode(rec));
        // looked at once more, nobody who said yes waits
        assert_eq!(invited(&mut w, Some(&rec), OWNER, 50).unwrap(), json!([]));
        assert_eq!(mine(&mut w, OWNER, 50)[0]["accepted"], Value::Null);
        // in it, her role and grants change as before
        try_it(&mut w, 2, &json!({"do": "setRole", "key": ann, "role": "admin"})).unwrap();
        // out of it and wanted again, she is asked again
        try_it(&mut w, 3, &json!({"do": "remove", "key": ann})).unwrap();
        refused(try_it(&mut w, 4, &as_member), "NotAccepted");
        // and a yes runs out
        invite(&mut w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        let to = invited(&mut w, None, 1, 51).unwrap()[0]["invitation"]["said"]["signature"].clone();
        say(&mut w, &rec, 1, "accept", &as_member, &to, (1, 51)).unwrap();
        w.now += commonty_accounts_worker::invited::LASTS + 1;
        refused(try_it(&mut w, 4, &as_member), "NotAccepted");
        assert_eq!((invited(&mut w, None, 1, 51).unwrap(), waiting(&w)), (json!([]), 0));
    }
}

#[test]
fn an_invitation_is_declined_withdrawn_and_made_only_by_who_may() {
    let (mut w, rec) = acme_open(true);
    let ann = hex::encode(public(1));
    let as_member = json!({"do": "add", "key": ann, "role": "member"});
    // not for a part of it, not for herself, not by somebody else, not for nobody
    let git = json!({"do": "grant", "who": {"person": ann}, "rung": "write", "at": {"service": "git"}});
    refused(invite(&mut w, &rec, 1, &git, (OWNER, 50)), "NotAllowed");
    refused(invite(&mut w, &rec, 1, &as_member, (1, 51)), "NotHolder");
    let nobody = json!({"do": "add", "key": hex::encode(public(9)), "role": "member"});
    refused(invite(&mut w, &rec, 9, &nobody, (OWNER, 50)), "NoAccount");
    refused(invite(&mut w, &rec, 1, &nobody, (OWNER, 50)), "NotAllowed");
    // a part of it needs no yes, and who has it may invite nobody
    let c = change(&w, &rec, 1, OWNER, 50, git);
    ask(&mut w, "/v1/access", c).unwrap();
    refused(invite(&mut w, &rec, 1, &as_member, (1, 51)), "refused");
    let asked = |w: &mut World| {
        invite(w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        invited(w, None, 1, 51).unwrap()[0]["invitation"]["said"]["signature"].clone()
    };
    // she reads the record and sees no invitation in it that she may not make
    let to = asked(&mut w);
    assert_eq!(invited(&mut w, Some(&rec), 1, 51).unwrap(), json!([]));
    refused(say(&mut w, &rec, 1, "withdraw", &as_member, &to, (1, 51)), "refused");
    // no: gone, for both
    say(&mut w, &rec, 1, "decline", &as_member, &to, (1, 51)).unwrap();
    assert_eq!((waiting(&w), invited(&mut w, Some(&rec), OWNER, 50).unwrap()), (0, json!([])));
    // withdrawn: her yes comes too late
    let to = asked(&mut w);
    say(&mut w, &rec, 1, "withdraw", &as_member, &to, (OWNER, 50)).unwrap();
    refused(say(&mut w, &rec, 1, "accept", &as_member, &to, (1, 51)), "NoInvitation");
    assert_eq!(waiting(&w), 0);
    // said long ago is said to nobody
    let at = w.now;
    let to = asked(&mut w);
    w.now += 301;
    let sig = signing(51).sign(&commonty_accounts_worker::invited::step_bytes(&fleet(), &rec, &public(1), commonty_accounts_worker::invited::Say::Accept, &as_member.to_string(), commonty_accounts_worker::invited::About::Invitation(to.as_str().unwrap()), &public(1), &public(51), at));
    refused(ask(&mut w, "/v1/access/invite", json!({ "record": hex::encode(rec), "person": ann, "say": "accept", "op": as_member.to_string(), "to": to,
        "account": ann, "by": hex::encode(public(51)), "at": at, "signature": hex::encode(sig.to_bytes()) })), "Replayed");
}

// a team that reaches all of it takes its people in with it
#[test]
fn a_team_takes_nobody_in_without_their_yes_either() {
    let (mut w, rec) = acme_open(true);
    let ann = hex::encode(public(1));
    let mut i = 0;
    let mut does = |w: &mut World, op: &Value| {
        let c = change(w, &rec, i + 1, OWNER, 50, op.clone());
        ask(w, "/v1/access", c).map(|_| i += 1)
    };
    does(&mut w, &json!({"do": "addTeam", "name": "Ops"})).unwrap();
    let r = read_as(&mut w, &rec, OWNER, 50).unwrap();
    assert_eq!(r["count"], 2);
    let team = commonty_accounts_core::access::new_access(public(OWNER), commonty_accounts_core::access::Kind::Work, 0).next_team;
    let join = json!({"do": "join", "team": team, "key": ann});
    does(&mut w, &join).unwrap();
    let all = json!({"do": "grant", "who": {"team": team}, "rung": "write", "at": "everything"});
    assert_eq!(does(&mut w, &all).unwrap_err().0, 409);
    invite(&mut w, &rec, 1, &all, (OWNER, 50)).unwrap();
    let to = invited(&mut w, None, 1, 51).unwrap()[0]["invitation"]["said"]["signature"].clone();
    say(&mut w, &rec, 1, "accept", &all, &to, (1, 51)).unwrap();
    does(&mut w, &all).unwrap();
    does(&mut w, &json!({"do": "part", "team": team, "key": ann})).unwrap();
    assert_eq!(does(&mut w, &join).unwrap_err().0, 409);
}

// whether ann is asked, and whether her yes stands, as each side is told
fn stands(w: &mut World, rec: &Key, way: u8, boss: u8) -> Option<bool> {
    let hers = invited(w, None, 1, way).unwrap();
    assert_eq!(invited(w, Some(rec), OWNER, boss).unwrap(), hers);
    hers.get(0).map(|i| i["invitation"]["yes"].is_object())
}

fn agrees(w: &mut World, rec: &Key, op: &Value, way: u8) {
    let to = invited(w, None, 1, way).unwrap()[0]["invitation"]["said"]["signature"].clone();
    say(w, rec, 1, "accept", op, &to, (1, way)).unwrap();
}

// what a device signed counts while it is one of theirs: with it gone the
// person is asked again at once, and a lost inviter's invitation is none
#[test]
fn an_invitation_signed_by_a_device_since_removed_is_asked_again() {
    for reads in [false, true] {
        let (mut w, rec) = acme_open(reads);
        let as_member = json!({"do": "add", "key": hex::encode(public(1)), "role": "member"});
        w.one(add_way(1, 51, 3, 52, DEVICE)).unwrap();
        invite(&mut w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        agrees(&mut w, &rec, &as_member, 51);
        assert_eq!(stands(&mut w, &rec, 52, 50), Some(true));
        revoke(&mut w, 1, 52, 4, 51);
        assert_eq!(stands(&mut w, &rec, 52, 50), Some(false), "her yes went with her device, and nobody asks her");
        let c = change(&w, &rec, 1, OWNER, 50, as_member.clone());
        refused(ask(&mut w, "/v1/access", c), "NotAccepted");
        assert_eq!(mine(&mut w, OWNER, 50)[0]["accepted"], Value::Null);
        // asked for the same by the same device it is the same one, still open
        invite(&mut w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        agrees(&mut w, &rec, &as_member, 52);
        assert_eq!(stands(&mut w, &rec, 52, 50), Some(true));
        // the inviter's device goes: nobody is invited, and the next one counts
        let seq = check_log(fleet(), &admins(), &w.records()).unwrap().signin.accounts.iter().find(|a| a.account == public(OWNER)).unwrap().last;
        w.one(add_way(OWNER, 50, seq + 1, 60, DEVICE)).unwrap();
        revoke(&mut w, OWNER, 60, seq + 2, 50);
        let to = {
            let i: Value = serde_json::from_str(w.store.0.iter().find(|(k, _)| k.starts_with(commonty_accounts_worker::invited::STORED)).unwrap().1).unwrap();
            i["said"]["signature"].clone()
        };
        refused(say(&mut w, &rec, 1, "accept", &as_member, &to, (1, 52)), "NoInvitation");
        assert_eq!((stands(&mut w, &rec, 52, 60), waiting(&w)), (None, 0));
        invite(&mut w, &rec, 1, &as_member, (OWNER, 60)).unwrap();
        agrees(&mut w, &rec, &as_member, 52);
        let c = change(&w, &rec, 1, OWNER, 60, as_member.clone());
        ask(&mut w, "/v1/access", c).unwrap();
        assert_eq!(waiting(&w), 0);
    }
}

// access taken from somebody ends the invitation from before it, their yes
// too, in whichever way it is taken; they come in by a new one alone
#[test]
fn nobody_comes_back_by_an_invitation_from_before_their_access_was_taken() {
    let ann = hex::encode(public(1));
    let as_member = json!({"do": "add", "key": ann, "role": "member"});
    let team = commonty_accounts_core::access::new_access(public(OWNER), commonty_accounts_core::access::Kind::Work, 0).next_team;
    let (git, hers, ops) = (json!({"service": "git"}), json!({"person": ann}), json!({"team": team}));
    let grant = |who: &Value, rung: &str| json!({"do": "grant", "who": who, "rung": rung, "at": git});
    let in_team = vec![json!({"do": "addTeam", "name": "Ops"}), json!({"do": "join", "team": team, "key": ann}), grant(&ops, "write")];
    let ways = [
        (vec![grant(&hers, "write")], json!({"do": "ungrant", "who": hers, "at": git})),
        (vec![grant(&hers, "manage")], grant(&hers, "read")),
        (vec![grant(&hers, "write")], json!({"do": "remove", "key": ann})),
        (in_team.clone(), json!({"do": "ungrant", "who": ops, "at": git})),
        (in_team.clone(), json!({"do": "part", "team": team, "key": ann})),
        (in_team, json!({"do": "dropTeam", "team": team})),
    ];
    for (reads, (given, taken)) in ways.iter().flat_map(|x| [(false, x), (true, x)]) {
        let (mut w, rec) = acme_open(reads);
        let does = |w: &mut World, op: &Value| {
            let c = change(w, &rec, changes(w, &rec), OWNER, 50, op.clone());
            ask(w, "/v1/access", c)
        };
        for op in given {
            does(&mut w, op).unwrap();
        }
        let before = changes(&w, &rec);
        invite(&mut w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        agrees(&mut w, &rec, &as_member, 51);
        // what is given her, or taken from somebody else, changes nothing of it
        does(&mut w, &json!({"do": "grant", "who": hers, "rung": "read", "at": {"service": "files"}})).unwrap();
        assert_eq!(stands(&mut w, &rec, 51, 50), Some(true));
        does(&mut w, taken).unwrap();
        assert_eq!((stands(&mut w, &rec, 51, 50), waiting(&w)), (None, 0), "{taken}");
        refused(does(&mut w, &as_member), "NotAccepted");
        // nor by one signed before it that comes late
        refused(say(&mut w, &rec, 1, "invite", &as_member, &json!(before), (OWNER, 50)), "Index");
        invite(&mut w, &rec, 1, &as_member, (OWNER, 50)).unwrap();
        agrees(&mut w, &rec, &as_member, 51);
        does(&mut w, &as_member).unwrap();
    }
}
