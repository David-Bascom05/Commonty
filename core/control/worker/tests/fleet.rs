// Members' boxes: codes shared out by home, the record digest kept beside the
// sealed copies, and a ban that takes the member's boxes out at once.
use commonty_accounts::transport::Local;
use commonty_accounts::{ownership, Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_control_worker::{
    engine::{tagger, Engine},
    fleet::{self, Claim, Lifecycle, Registry, CODES_PER_HOME},
};
use ed25519_dalek::SigningKey;
use serde_json::json;

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}
fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}
fn hexkey(i: u8) -> String {
    hex::encode(Speaker::public(&key(i)))
}

struct World {
    u: Users,
    fleet: [u8; 32],
    david: [u8; 32],
    ravi: [u8; 32],
    admin_secret: crypto_box::SecretKey,
}

fn world() -> World {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let u = Users::new(Box::new(local), fleet, admins);
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let david = u.sign_up(&key(1), "david", &key(5), &key(2), None).unwrap();
    u.invite(&david, &key(2), &Speaker::public(&key(3)), None, None).unwrap();
    let ravi = u.sign_up(&key(3), "ravi", &key(6), &key(4), None).unwrap();
    World { u, fleet, david, ravi, admin_secret: crypto_box::SecretKey::from([9; 32]) }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

// ravi's device claims box `b`'s code; returns the claim made
fn join(w: &World, r: &mut Registry, b: u8, signer: &SigningKey) -> Claim {
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let public = *w.admin_secret.public_key().as_bytes();
    let ak = ownership::sign_admin_key(&w.fleet, &w.david, &key(2), &public, 1);
    if r.admin_keys.is_empty() {
        r.publish_admin_key(&ak, &st, &w.fleet).unwrap();
    }
    let (code, _) = r.code_for(&hexkey(b), &format!("src-{b}"), "net-r", now(), &[b; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(b)), &w.ravi, &key(4), count);
    let claim = Claim {
        code,
        box_key: hexkey(b),
        owner_key: hexkey(60 + b),
        sealed: ownership::seal(&record, &[public]).unwrap(),
        record,
        to_box: None,
    };
    r.claim(&claim, &Speaker::public(&key(4)), &st, count, &w.fleet, now(), &tagger(signer)).unwrap();
    claim
}

#[test]
fn codes_are_capped_per_address_per_network_and_overall_and_never_taken() {
    let mut r = Registry::default();
    let t = now();
    let mut codes = Vec::new();
    for i in 0..CODES_PER_HOME as u8 {
        codes.push(r.code_for(&hexkey(100 + i), "addr-a", "net-1", t, &[i; 8]).unwrap().0);
    }
    // an address past its share is refused; nobody's code is taken for it
    assert!(r.code_for(&hexkey(120), "addr-a", "net-1", t, &[20; 8]).is_err());
    assert!(codes.iter().all(|c| r.codes.contains_key(c)));
    // other addresses of the network share the network's larger cap
    let mut n = 0u8;
    while r.codes.values().filter(|c| c.network == "net-1").count() < fleet::CODES_PER_NETWORK {
        n += 1;
        r.code_for(&hexkey(150 + n), &format!("addr-b{}", n / 4), "net-1", t, &[n; 8]).unwrap();
    }
    assert!(r.code_for(&hexkey(200), "addr-z", "net-1", t, &[30; 8]).is_err());
    // another network is not held up
    assert!(r.code_for(&hexkey(201), "addr-y", "net-2", t, &[31; 8]).is_ok());
    // no source seen: no code
    assert!(r.code_for(&hexkey(202), "", "", t, &[32; 8]).is_err());
    // a full table refuses everyone, and takes no code away
    let mut i = 0u32;
    while r.codes.len() < fleet::CODES_MAX {
        i += 1;
        let k = hex::encode(Speaker::public(&SigningKey::from_bytes(&{ let mut s = [8u8; 32]; s[..4].copy_from_slice(&i.to_be_bytes()); s })));
        r.code_for(&k, &format!("fill-{i}"), &format!("fillnet-{i}"), t, &i.to_be_bytes()).unwrap();
    }
    let before = r.codes.clone();
    assert!(r.code_for(&hexkey(203), "addr-new", "net-new", t, &[33; 8]).is_err());
    assert_eq!(r.codes.len(), before.len());
    // codes expire, and the box asks again
    assert!(r.code_for(&hexkey(203), "addr-new", "net-new", t + fleet::CODE_SECONDS + 1, &[34; 8]).is_ok());
}

#[test]
fn the_record_digest_lets_an_admin_catch_a_sealed_copy_that_is_not_the_record() {
    let w = world();
    let signer = key(250);
    let mut r = Registry::default();
    let claim = join(&w, &mut r, 50, &signer);
    let joined = &r.boxes[&hexkey(50)];
    assert_eq!(joined.record_digest, fleet::record_digest(&claim.record).unwrap());
    // an honest copy opens to the kept digest
    let opened = ownership::open(&joined.sealed, &w.admin_secret).unwrap();
    assert_eq!(fleet::record_digest(&opened).unwrap(), joined.record_digest);
    // a client that sealed another record beside a good one is found out
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let public = *w.admin_secret.public_key().as_bytes();
    let (code, _) = r.code_for(&hexkey(51), "src-51", "net-s", now(), &[51; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(51)), &w.ravi, &key(4), count);
    let decoy = ownership::sign_record(&w.fleet, &Speaker::public(&key(51)), &w.david, &key(2), count);
    let bad = Claim { code, box_key: hexkey(51), owner_key: hexkey(111), sealed: ownership::seal(&decoy, &[public]).unwrap(), record, to_box: None };
    r.claim(&bad, &Speaker::public(&key(4)), &st, count, &w.fleet, now(), &tagger(&signer)).unwrap();
    let joined = &r.boxes[&hexkey(51)];
    let opened = ownership::open(&joined.sealed, &w.admin_secret).unwrap();
    assert_ne!(fleet::record_digest(&opened).unwrap(), joined.record_digest, "the admin removes this box");
}

#[test]
fn a_ban_takes_the_members_boxes_out_at_once() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 50, &signer);
    join(&w, &mut engine.fleet, 52, &signer);
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    engine.accounts_changed(&hex::encode(w.fleet), &st, count, now(), now() + 600, &signer).unwrap();
    assert_eq!(engine.fleet.boxes[&hexkey(50)].lifecycle, Lifecycle::Active, "not banned yet");
    // the stored tag alone says nothing: only the controller's key makes it,
    // and one owner's two boxes carry unrelated tags
    let other = key(251);
    assert_ne!(tagger(&other).tag(&hexkey(50), &w.ravi), engine.fleet.boxes[&hexkey(50)].owner_tag);
    assert_ne!(engine.fleet.boxes[&hexkey(50)].owner_tag, engine.fleet.boxes[&hexkey(52)].owner_tag);
    w.u.ban_member(&w.david, &key(2), &w.ravi).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    engine.accounts_changed(&hex::encode(w.fleet), &st, count, now(), now() + 600, &signer).unwrap();
    for b in [50, 52] {
        assert_eq!(engine.fleet.boxes[&hexkey(b)].lifecycle, Lifecycle::Removed);
        assert!(!engine.fleet.participating(&hexkey(b)));
    }
    // and the banned member adds no box again
    let public = *w.admin_secret.public_key().as_bytes();
    let (code, _) = engine.fleet.code_for(&hexkey(53), "src-53", "net-t", now(), &[53; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(53)), &w.ravi, &key(4), count);
    let claim = Claim { code, box_key: hexkey(53), owner_key: hexkey(113), sealed: ownership::seal(&record, &[public]).unwrap(), record, to_box: None };
    assert!(engine.fleet.claim(&claim, &Speaker::public(&key(4)), &st, count, &w.fleet, now(), &tagger(&signer)).is_err());
    // nor does an older view of the names log reach the controller
    let config = commonty_control_worker::engine::Config { fleet: hex::encode(w.fleet), controller: hex::encode(Speaker::public(&signer)), epoch: 1 };
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject: hexkey(4), nonce: hex::encode([1u8; 32]), expires: now() + 30, operation: "challenge".into(), payload: "null".into(), signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(&key(4), &req.bytes(&config.fleet).unwrap()));
    let reply = engine.client(&config, &req, Some((&st, count)), "home-r", now(), &signer).unwrap();
    let challenge: commonty_control_worker::authority::Challenge = serde_json::from_str(&reply.payload).unwrap();
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject: hexkey(4), nonce: challenge.nonce, expires: now() + 30, operation: "allowance".into(),
        payload: serde_json::to_string(&hex::encode(w.david)).unwrap(), signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(&key(4), &req.bytes(&config.fleet).unwrap()));
    assert!(engine.client(&config, &req, Some((&st, count - 1)), "home-r", now(), &signer).unwrap_err().contains("behind"));
}

#[test]
fn one_account_joins_at_most_its_share_of_boxes() {
    let w = world();
    let signer = key(250);
    let mut r = Registry::default();
    for b in 0..fleet::BOXES_PER_ACCOUNT as u8 {
        join(&w, &mut r, 100 + b, &signer);
    }
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let public = *w.admin_secret.public_key().as_bytes();
    let (code, _) = r.code_for(&hexkey(140), "src-140", "net-u", now(), &[140; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(140)), &w.ravi, &key(4), count);
    let claim = Claim { code, box_key: hexkey(140), owner_key: hexkey(141), sealed: ownership::seal(&record, &[public]).unwrap(), record, to_box: None };
    assert!(r.claim(&claim, &Speaker::public(&key(4)), &st, count, &w.fleet, now(), &tagger(&signer)).is_err());
}

// Every way out of the fleet takes the member's boxes with it; a demoted
// admin stays a member and keeps them.
fn boxes_after(change: impl Fn(&World)) -> Lifecycle {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 50, &signer);
    change(&w);
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    engine.accounts_changed(&hex::encode(w.fleet), &st, count, now(), now() + 600, &signer).unwrap();
    engine.fleet.boxes[&hexkey(50)].lifecycle
}

#[test]
fn removal_and_a_ban_take_boxes_out_and_a_demotion_does_not() {
    assert_eq!(boxes_after(|_| {}), Lifecycle::Active);
    assert_eq!(boxes_after(|w| w.u.ban_member(&w.david, &key(2), &w.ravi).unwrap()), Lifecycle::Removed);
    assert_eq!(boxes_after(|w| w.u.remove_member(&w.david, &key(2), &w.ravi).unwrap()), Lifecycle::Removed);
    assert_eq!(
        boxes_after(|w| {
            assert!(w.u.make_admin(&w.david, &key(2), &w.ravi).unwrap());
            w.u.make_member(&w.david, &key(2), &w.ravi).unwrap();
        }),
        Lifecycle::Active
    );
}

// A large fleet: thousands of boxes and accounts, a few new bans per log
// advance, well within a Worker request's CPU.
#[test]
fn a_ban_in_a_large_fleet_costs_little() {
    let w = world();
    let signer = key(250);
    let tag = tagger(&signer);
    let mut r = Registry::default();
    for i in 0..fleet::BOXES_MAX as u32 {
        let b = hex::encode(Speaker::public(&SigningKey::from_bytes(&{ let mut s = [9u8; 32]; s[..4].copy_from_slice(&i.to_be_bytes()); s })));
        let owner = { let mut a = [3u8; 32]; a[..4].copy_from_slice(&(i % 2000).to_be_bytes()); a };
        r.boxes.insert(b.clone(), fleet::Joined {
            owner_key: hexkey(60), record_digest: String::new(), owner_tag: tag.tag(&b, &owner),
            sealed: vec![], sealed_for: vec![], lifecycle: Lifecycle::Active, joined_at: 0, names_count: 1, left_at: 0, to_box: None,
        });
    }
    let st = w.u.state().unwrap();
    // nothing failing: no hashing at all
    let started = std::time::Instant::now();
    assert!(r.drop_banned(&st, now(), &tag).is_empty());
    // a ban: one pass over the boxes for the newly banned account
    w.u.ban_member(&w.david, &key(2), &w.ravi).unwrap();
    let st = w.u.state().unwrap();
    r.drop_banned(&st, now(), &tag);
    assert!(r.failing.contains(&hex::encode(&w.ravi[..8])));
    // the next advance looks at nobody new
    r.drop_banned(&st, now(), &tag);
    assert!(started.elapsed() < std::time::Duration::from_millis(500), "{:?}", started.elapsed());
}

#[test]
fn a_member_turns_a_code_into_a_box_key_with_few_wrong_guesses() {
    let mut r = Registry::default();
    let t = now();
    let (code, _) = r.code_for(&hexkey(90), "a", "n", t, &[90; 8]).unwrap();
    assert_eq!(r.lookup(&code, "acct", t).unwrap(), hexkey(90));
    for _ in 0..fleet::GUESSES_PER_HOUR {
        assert!(r.lookup("00000000", "acct", t).is_err());
    }
    // past the hour's wrong guesses even a right code is refused for the hour
    assert!(r.lookup(&code, "acct", t).unwrap_err().contains("too many"));
    assert!(r.lookup(&code, "other", t).is_ok());
    // the next hour it may look again
    let (later, _) = r.code_for(&hexkey(91), "a", "n", t + 3600, &[91; 8]).unwrap();
    assert!(r.lookup(&later, "acct", t + 3600).is_ok());
}

// One signed request through the engine, under a fresh challenge
fn ask(engine: &mut Engine, signer: &SigningKey, by: &SigningKey, op: &str, payload: String, accounts: Option<(&commonty_accounts_worker::service::State, u64)>, fleet: &[u8; 32]) -> Result<String, String> {
    ask_from("home-r", engine, signer, by, op, payload, accounts, fleet)
}
// the same from network `home`: a refused request leaves its challenge
// pending, and each network holds only so many
#[allow(clippy::too_many_arguments)]
fn ask_from(home: &str, engine: &mut Engine, signer: &SigningKey, by: &SigningKey, op: &str, payload: String, accounts: Option<(&commonty_accounts_worker::service::State, u64)>, fleet: &[u8; 32]) -> Result<String, String> {
    let config = commonty_control_worker::engine::Config { fleet: hex::encode(fleet), controller: hex::encode(Speaker::public(signer)), epoch: 1 };
    let subject = hex::encode(Speaker::public(by));
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject: subject.clone(), nonce: hex::encode(rand_nonce()), expires: now() + 30, operation: "challenge".into(), payload: "null".into(), signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(by, &req.bytes(&config.fleet).unwrap()));
    let reply = engine.client(&config, &req, accounts, home, now(), signer)?;
    let challenge: commonty_control_worker::authority::Challenge = serde_json::from_str(&reply.payload).unwrap();
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject, nonce: challenge.nonce, expires: now() + 30, operation: op.into(), payload, signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(by, &req.bytes(&config.fleet).unwrap()));
    Ok(engine.client(&config, &req, accounts, home, now(), signer)?.payload)
}

// an owner request: signed by the per-box key `by`, with a proof from ravi's
// device (key 4), whose account added every box in these tests (owner.rs)
fn own(engine: &mut Engine, signer: &SigningKey, by: &SigningKey, op: &str, payload: String, w: &World) -> Result<String, String> {
    own_as(engine, signer, by, &key(4), w.ravi, op, payload, w)
}
#[allow(clippy::too_many_arguments)]
fn own_as(engine: &mut Engine, signer: &SigningKey, by: &SigningKey, device: &SigningKey, account: [u8; 32], op: &str, payload: String, w: &World) -> Result<String, String> {
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let config = commonty_control_worker::engine::Config { fleet: hex::encode(w.fleet), controller: hex::encode(Speaker::public(signer)), epoch: 1 };
    let subject = hex::encode(Speaker::public(by));
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject: subject.clone(), nonce: hex::encode(rand_nonce()), expires: now() + 30, operation: "challenge".into(), payload: "null".into(), signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(by, &req.bytes(&config.fleet).unwrap()));
    let reply = engine.client(&config, &req, Some((&st, count)), &format!("home-own-{}", req.nonce), now(), signer)?;
    let challenge: commonty_control_worker::authority::Challenge = serde_json::from_str(&reply.payload).unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    // the box it names: the payload itself, its box_key, or a pair's first
    let box_key = v.as_str().or_else(|| v["box_key"].as_str()).or_else(|| v[0].as_str()).unwrap().to_string();
    let account = hex::encode(account);
    let bytes = commonty_control_worker::owner::proof_bytes(&config.fleet, &box_key, &subject, &account, &challenge.nonce);
    let proven = commonty_control_worker::owner::Proven {
        proof: commonty_control_worker::owner::Proof { account, device: hex::encode(Speaker::public(device)), signature: hex::encode(Speaker::sign(device, &bytes)) },
        body: payload,
    };
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject, nonce: challenge.nonce, expires: now() + 30, operation: op.into(), payload: serde_json::to_string(&proven).unwrap(), signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(by, &req.bytes(&config.fleet).unwrap()));
    Ok(engine.client(&config, &req, Some((&st, count)), "home-own", now(), signer)?.payload)
}
fn rand_nonce() -> [u8; 32] {
    static N: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
    [N.fetch_add(1, std::sync::atomic::Ordering::Relaxed); 32]
}

#[test]
fn the_app_learns_the_admins_keys_with_the_box_and_the_owner_sees_only_its_own_box() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    // an admin's published key, then box 70 showing a code
    join(&w, &mut engine.fleet, 71, &signer);
    let (code, _) = engine.fleet.code_for(&hexkey(70), "src-70", "net-r", now(), &[70; 8]).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    // ravi's device turns the code into the box's key and the admins' keys,
    // which it checks against the names log itself
    let found: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(4), "pair-lookup",
        json!({ "account": hex::encode(w.ravi), "code": code }).to_string(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert_eq!(found["box_key"], hexkey(70));
    let keys: Vec<ownership::AdminKey> = serde_json::from_value(found["admin_keys"].clone()).unwrap();
    assert_eq!(ownership::current_admin_keys(&keys, &st, &w.fleet), vec![*w.admin_secret.public_key().as_bytes()]);
    // box 71's owner key asks how its box is
    let status: serde_json::Value = serde_json::from_str(&own(&mut engine, &signer, &key(60 + 71), "box-status",
        serde_json::to_string(&hexkey(71)).unwrap(), &w).unwrap()).unwrap();
    assert_eq!(status["lifecycle"], "Active");
    assert_eq!(status["seen"], 0);
    assert_eq!(status["on_battery"], false);
    // what the box says of its power is its owner's to see
    engine.state.nodes.insert(71, commonty_control_worker::scheduler::Node {
        id: 71, epoch: 1, key: hexkey(71), name: "home71".into(), endpoint: None, origins: Default::default(),
        legacy_home: Default::default(), architecture: "x86_64".into(), capabilities: vec![], capacity: commonty_control_worker::protocol::ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] },
        headroom: commonty_control_worker::protocol::ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] },
        installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1, lifecycle: commonty_control_worker::scheduler::Lifecycle::Active, sequence: 0, seen: 0,
        admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
    });
    engine.on_battery.insert(71, Some(40));
    let status: serde_json::Value = serde_json::from_str(&own(&mut engine, &signer, &key(60 + 71), "box-status",
        serde_json::to_string(&hexkey(71)).unwrap(), &w).unwrap()).unwrap();
    assert_eq!((&status["on_battery"], &status["battery_percent"]), (&json!(true), &json!(40)));
    // another key, even the member's own device, learns nothing of it
    assert!(own(&mut engine, &signer, &key(4), "box-status", serde_json::to_string(&hexkey(71)).unwrap(), &w).is_err());
    assert!(own(&mut engine, &signer, &key(60 + 71), "box-status", serde_json::to_string(&hexkey(70)).unwrap(), &w).is_err());
}

#[test]
fn a_box_claimed_by_its_code_is_then_read_with_the_owner_proof_as_the_app_does() {
    // the app's order (app/tauri/src/control.rs, claim_box then joined_box):
    // pair-lookup, pair-claim, then box-status through the owner proof
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 71, &signer);
    let (code, _) = engine.fleet.code_for(&hexkey(72), "src-72", "net-r", now(), &[72; 8]).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let found: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(4), "pair-lookup",
        json!({ "account": hex::encode(w.ravi), "code": code }).to_string(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert_eq!(found["box_key"], hexkey(72));
    let keys: Vec<ownership::AdminKey> = serde_json::from_value(found["admin_keys"].clone()).unwrap();
    let admins = ownership::current_admin_keys(&keys, &st, &w.fleet);
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(72)), &w.ravi, &key(4), count);
    let claim = Claim { code, box_key: hexkey(72), owner_key: hexkey(60 + 72), sealed: ownership::seal(&record, &admins).unwrap(), record, to_box: None };
    ask(&mut engine, &signer, &key(4), "pair-claim", serde_json::to_string(&claim).unwrap(), Some((&st, count)), &w.fleet).unwrap();
    let status: serde_json::Value = serde_json::from_str(&own(&mut engine, &signer, &key(60 + 72), "box-status",
        serde_json::to_string(&hexkey(72)).unwrap(), &w).unwrap()).unwrap();
    assert_eq!(status["lifecycle"], "Active");
    // without the proof (an app from before it, 0.7), the claim still stands
    // but the status is refused
    assert!(ask(&mut engine, &signer, &key(60 + 72), "box-status", serde_json::to_string(&hexkey(72)).unwrap(),
        Some((&st, count)), &w.fleet).is_err());
}

#[test]
fn a_fresh_box_learns_its_owners_space_from_the_copy_sealed_to_it_at_joining() {
    // the app's claim_box: the record for the admins, and the same record
    // with the account's storage space sealed to the box; the box's own
    // pair-status hands that back with the digest of the record it joined
    // under, and nothing here can open it
    use commonty_control_worker::boxowner::ToBox;
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 71, &signer);
    let (code, _) = engine.fleet.code_for(&hexkey(73), "src-73", "net-r", now(), &[73; 8]).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let space = hex::encode(st.signin.accounts.iter().find(|a| a.account == w.ravi).unwrap().storage);
    let admins = vec![*w.admin_secret.public_key().as_bytes()];
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(73)), &w.ravi, &key(4), count);
    let copy = ToBox::new(record.clone(), &space, |m| Speaker::sign(&key(4), m));
    let box_x = key(73).verifying_key().to_montgomery().to_bytes();
    let sealed = crypto_box::PublicKey::from(box_x).seal(&mut crypto_box::aead::OsRng, &serde_json::to_vec(&copy).unwrap()).unwrap();
    use base64::Engine as _;
    let to_box = base64::engine::general_purpose::STANDARD.encode(sealed);
    let claim = Claim { code, box_key: hexkey(73), owner_key: hexkey(60 + 73), sealed: ownership::seal(&record, &admins).unwrap(), record, to_box: Some(to_box.clone()) };
    ask(&mut engine, &signer, &key(4), "pair-claim", serde_json::to_string(&claim).unwrap(), Some((&st, count)), &w.fleet).unwrap();
    let status: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(73), "pair-status", "null".into(), None, &w.fleet).unwrap()).unwrap();
    assert_eq!(status["to_box"], to_box);
    let digest = status["record_digest"].as_str().unwrap();
    let opened = crypto_box::SecretKey::from_bytes(key(73).to_scalar_bytes())
        .unseal(&base64::engine::general_purpose::STANDARD.decode(status["to_box"].as_str().unwrap()).unwrap())
        .unwrap();
    let got: ToBox = serde_json::from_slice(&opened).unwrap();
    assert_eq!(got.check(&hex::encode(w.fleet), &hexkey(73), digest).unwrap(), space);
    // not for another box, nor under another record
    assert!(got.check(&hex::encode(w.fleet), &hexkey(71), digest).is_err());
    assert!(got.check(&hex::encode(w.fleet), &hexkey(73), &"00".repeat(32)).is_err());
    // a box joined without one (an app before it) is handed none
    let old: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(71), "pair-status", "null".into(), None, &w.fleet).unwrap()).unwrap();
    assert!(old["to_box"].is_null());
    // an oversized copy is refused, and the box stays unclaimed
    let (code, _) = engine.fleet.code_for(&hexkey(74), "src-74", "net-r2", now(), &[74; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(74)), &w.ravi, &key(4), count);
    let claim = Claim { code, box_key: hexkey(74), owner_key: hexkey(60 + 74), sealed: ownership::seal(&record, &admins).unwrap(), record, to_box: Some("A".repeat(commonty_control_worker::boxowner::MOST + 1)) };
    assert!(ask(&mut engine, &signer, &key(4), "pair-claim", serde_json::to_string(&claim).unwrap(), Some((&st, count)), &w.fleet).is_err());
    assert!(!engine.fleet.boxes.contains_key(&hexkey(74)));
}

#[test]
fn a_box_joined_before_its_copy_gets_one_from_its_owners_app_for_its_own_record_only() {
    // app 0.12 claimed box 75 without a copy sealed to it; app 0.13, on
    // unlock (seal_to_old_boxes), reads the log position from box-status,
    // signs the record again (Ed25519 signs alike) and seals it to the box
    use base64::Engine as _;
    use commonty_control_worker::boxowner::{Backfill, ToBox};
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 71, &signer);
    let (code, _) = engine.fleet.code_for(&hexkey(75), "src-75", "net-r", now(), &[75; 8]).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let admins = vec![*w.admin_secret.public_key().as_bytes()];
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(75)), &w.ravi, &key(4), count);
    let claim = Claim { code, box_key: hexkey(75), owner_key: hexkey(60 + 75), sealed: ownership::seal(&record, &admins).unwrap(), record, to_box: None };
    ask(&mut engine, &signer, &key(4), "pair-claim", serde_json::to_string(&claim).unwrap(), Some((&st, count)), &w.fleet).unwrap();
    let status: serde_json::Value = serde_json::from_str(&own(&mut engine, &signer, &key(60 + 75), "box-status",
        serde_json::to_string(&hexkey(75)).unwrap(), &w).unwrap()).unwrap();
    assert_eq!(status["sealed_to_box"], false);
    let at = status["names_count"].as_u64().unwrap();
    let space = hex::encode(st.signin.accounts.iter().find(|a| a.account == w.ravi).unwrap().storage);
    let seal = |r: &ownership::Record| {
        let copy = ToBox::new(r.clone(), &space, |m| Speaker::sign(&key(4), m));
        let x = key(75).verifying_key().to_montgomery().to_bytes();
        base64::engine::general_purpose::STANDARD
            .encode(crypto_box::PublicKey::from(x).seal(&mut crypto_box::aead::OsRng, &serde_json::to_vec(&copy).unwrap()).unwrap())
    };
    let ask_seal = |engine: &mut Engine, by: u8, r: ownership::Record| {
        let to_box = seal(&r);
        let body = serde_json::to_string(&Backfill { box_key: hexkey(75), record: r, to_box: to_box.clone() }).unwrap();
        own(engine, &signer, &key(by), "box-seal", body, &w).map(|_| to_box)
    };
    // another record (another log position) for the same box: refused
    let other = ownership::sign_record(&w.fleet, &Speaker::public(&key(75)), &w.ravi, &key(4), at + 1);
    assert!(ask_seal(&mut engine, 60 + 75, other).is_err());
    // another box's owner key: refused
    let again = ownership::sign_record(&w.fleet, &Speaker::public(&key(75)), &w.ravi, &key(4), at);
    assert!(ask_seal(&mut engine, 60 + 71, again.clone()).is_err());
    // the record it joined under, signed again: taken, and handed to the box
    let to_box = ask_seal(&mut engine, 60 + 75, again.clone()).unwrap();
    let status: serde_json::Value = serde_json::from_str(&own(&mut engine, &signer, &key(60 + 75), "box-status",
        serde_json::to_string(&hexkey(75)).unwrap(), &w).unwrap()).unwrap();
    assert_eq!(status["sealed_to_box"], true);
    let paired: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(75), "pair-status", "null".into(), None, &w.fleet).unwrap()).unwrap();
    assert_eq!(paired["to_box"], to_box);
    let opened = crypto_box::SecretKey::from_bytes(key(75).to_scalar_bytes())
        .unseal(&base64::engine::general_purpose::STANDARD.decode(&to_box).unwrap()).unwrap();
    let got: ToBox = serde_json::from_slice(&opened).unwrap();
    assert_eq!(got.check(&hex::encode(w.fleet), &hexkey(75), paired["record_digest"].as_str().unwrap()).unwrap(), space);
    // once only: another copy afterwards is refused, the same one is no change
    assert!(ask_seal(&mut engine, 60 + 75, again).is_err());
    let body = serde_json::to_string(&Backfill { box_key: hexkey(75), record: got.record, to_box: to_box.clone() }).unwrap();
    own(&mut engine, &signer, &key(60 + 75), "box-seal", body, &w).unwrap();
}

#[test]
fn a_box_that_leaves_loses_its_tunnel_and_its_name() {
    use commonty_control_worker::enrollment::{stale_box_resources, tunnel_keep};
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    for b in [80, 81, 82, 83] {
        join(&w, &mut engine.fleet, b, &signer);
    }
    let p = |b: u8| hexkey(b)[..20].to_string();
    let tunnels: Vec<(String, String)> = [80, 81, 82, 83]
        .iter()
        .map(|b| (format!("t{b}"), format!("commonty-box-{}", p(*b))))
        .chain([("other".to_string(), "commonty-os-home1".to_string()), ("ghost".to_string(), format!("commonty-box-{}", "f".repeat(20)))])
        .collect();
    let records: Vec<(String, String)> = [80, 81, 82, 83]
        .iter()
        .map(|b| (format!("r{b}"), format!("box-{}.commonty.org", p(*b))))
        .chain([("git".to_string(), "git.commonty.org".to_string())])
        .collect();
    let stale = |e: &Engine| stale_box_resources(&tunnels, &records, &tunnel_keep(e), "commonty.org");
    // all four take part: only a tunnel no box has goes, nothing else is touched
    assert_eq!(stale(&engine), (vec!["ghost".to_string()], vec![]));
    // 81 retired by its owner, 82 removed by an admin, 83's owner banned
    let order = fleet::OwnerOrder { box_key: hexkey(81), change: "retire".into() };
    engine.fleet.owner(&order, &hexkey(60 + 81)).unwrap();
    engine.fleet.boxes.get_mut(&hexkey(82)).unwrap().lifecycle = Lifecycle::Removed;
    w.u.ban_member(&w.david, &key(2), &w.ravi).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    engine.accounts_changed(&hex::encode(w.fleet), &st, count, now(), now() + 600, &signer).unwrap();
    let (t, r) = stale(&engine);
    // the ban took all of ravi's boxes (80 and 83 too)
    assert_eq!(t, vec!["t80", "t81", "t82", "t83", "ghost"]);
    assert_eq!(r, vec!["r80", "r81", "r82", "r83"]);
    // a pinned box never had one of these, and keeps nothing of them
    engine.pinned.insert(hexkey(80));
    assert!(!tunnel_keep(&engine).contains(&p(80)));
}

#[test]
fn the_sweep_reads_every_page_and_goes_on_past_a_failed_delete() {
    use commonty_control_worker::enrollment::{sweep, Cloudflare, Listing, PER_PAGE};
    use std::collections::BTreeSet;
    struct Fake {
        tunnels: Vec<(String, String)>,
        records: Vec<(String, String)>,
        refuse: String,
        deleted: Vec<String>,
    }
    impl Cloudflare for Fake {
        async fn page(&mut self, what: Listing, page: u64) -> Result<(Vec<(String, String)>, u64), String> {
            let all = if what == Listing::Tunnels { &self.tunnels } else { &self.records };
            let total = (all.len() as u64).div_ceil(PER_PAGE).max(1);
            let from = ((page - 1) * PER_PAGE) as usize;
            Ok((all.iter().skip(from).take(PER_PAGE as usize).cloned().collect(), total))
        }
        async fn delete(&mut self, _: Listing, id: &str) -> Result<(), String> {
            if id == self.refuse {
                return Err("refused".into());
            }
            self.deleted.push(id.into());
            Ok(())
        }
    }
    // 230 boxes' tunnels and names over five pages each; ten of them still take part
    let prefix = |i: u32| format!("{:020x}", i);
    let keep: BTreeSet<String> = (0..10).map(prefix).collect();
    let mut api = Fake {
        tunnels: (0..230).map(|i| (format!("t{i}"), format!("commonty-box-{}", prefix(i)))).collect(),
        records: (0..230).map(|i| (format!("r{i}"), format!("box-{}.commonty.org", prefix(i)))).collect(),
        refuse: "t100".into(),
        deleted: vec![],
    };
    let done = block_on(sweep(&mut api, &keep, "commonty.org"));
    // every stale one on every page, but the refused one, which is said
    assert_eq!(done.deleted.len(), 2 * 220 - 1);
    assert!(done.deleted.contains(&"t229".to_string()) && done.deleted.contains(&"r229".to_string()));
    assert!(!done.deleted.iter().any(|d| d == "t5" || d == "r5"));
    assert_eq!(done.failed.len(), 1);
    assert!(done.failed[0].contains("t100"));
    // names before tunnels
    assert!(api.deleted.iter().position(|d| d.starts_with('r')).unwrap() < api.deleted.iter().position(|d| d.starts_with('t')).unwrap());
}

// the fakes are ready at once: no executor needed beyond polling once
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[test]
fn a_private_job_goes_from_the_owner_to_its_box_by_notices_only() {
    use commonty_control_worker::jobs::{JobNotice, JobReport, NamedObject, ObjectRef};
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 90, &signer);
    join(&w, &mut engine.fleet, 91, &signer);
    let obj = |n: u8| ObjectRef { oid: hex::encode([n; 32]), size: 100 };
    let notice = |job: u8, to: u8| JobNotice {
        assignment: String::new(),
        job: hex::encode([job; 32]),
        box_key: hexkey(to),
        space: hex::encode([7u8; 32]),
        delivery: obj(1),
        source: obj(2),
        sent: 0,
        once: false,
    };
    let send = |e: &mut Engine, by: u8, n: &JobNotice| own(e, &signer, &key(by), "job-send", serde_json::to_string(n).unwrap(), &w);
    // the box shows its CI key for its owner
    ask(&mut engine, &signer, &key(90), "ci-transport", "{\"encryption_key\":\"k\"}".into(), None, &w.fleet).unwrap();
    // box 90's owner key sends it a job; another box's owner key, or a
    // member's device, cannot
    send(&mut engine, 60 + 90, &notice(5, 90)).unwrap();
    assert!(send(&mut engine, 60 + 91, &notice(6, 90)).is_err());
    assert!(send(&mut engine, 4, &notice(6, 90)).is_err());
    // the box takes what waits for it, and no other box sees it
    let waiting: Vec<JobNotice> = serde_json::from_str(&ask(&mut engine, &signer, &key(90), "job-take", "null".into(), None, &w.fleet).unwrap()).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].job, hex::encode([5u8; 32]));
    let other: Vec<JobNotice> = serde_json::from_str(&ask(&mut engine, &signer, &key(91), "job-take", "null".into(), None, &w.fleet).unwrap()).unwrap();
    assert!(other.is_empty());
    // it reports; the owner reads the report and the box's CI key
    let report = JobReport { job: hex::encode([5u8; 32]), state: "candidate".into(), outputs: vec![NamedObject { name: "log".into(), object: obj(3) }], at: 0, ran_seconds: None };
    ask(&mut engine, &signer, &key(90), "job-report", serde_json::to_string(&report).unwrap(), None, &w.fleet).unwrap();
    let status: serde_json::Value = serde_json::from_str(&own(&mut engine, &signer, &key(60 + 90), "job-status", serde_json::to_string(&hexkey(90)).unwrap(), &w).unwrap()).unwrap();
    assert_eq!(status["reports"][0]["state"], "candidate");
    // a job every device names the same (a schedule's) is sent once: a
    // second send of it is refused, to this box or another of the owner's
    let once = JobNotice { once: true, ..notice(7, 90) };
    send(&mut engine, 60 + 90, &once).unwrap();
    let told = ask(&mut engine, &signer, &key(90), "job-take", "null".into(), None, &w.fleet).unwrap();
    assert!(!told.contains("once"), "a box is told nothing of it: {told}");
    for to in [90, 91] {
        let again = JobNotice { once: true, ..notice(7, to) };
        assert!(send(&mut engine, 60 + to, &again).unwrap_err().contains("job-taken"));
    }
    ask(&mut engine, &signer, &key(90), "job-report", serde_json::to_string(&JobReport { job: once.job.clone(), state: "failed".into(), outputs: vec![], at: 0, ran_seconds: None }).unwrap(), None, &w.fleet).unwrap();
    assert!(send(&mut engine, 60 + 90, &once).unwrap_err().contains("job-taken"), "after it reported");
    assert_eq!(status["transport"], "{\"encryption_key\":\"k\"}");
    assert!(own(&mut engine, &signer, &key(60 + 91), "job-status", serde_json::to_string(&hexkey(90)).unwrap(), &w).is_err());
    // reported, it no longer waits
    let waiting: Vec<JobNotice> = serde_json::from_str(&ask(&mut engine, &signer, &key(90), "job-take", "null".into(), None, &w.fleet).unwrap()).unwrap();
    assert!(waiting.is_empty());
    // only the box's owner stops a job: a stopped one is never taken, and a
    // claimed box is told to end it
    let stop = |e: &mut Engine, by: u8, job: u8| own(e, &signer, &key(by), "job-stop", serde_json::to_string(&(hexkey(90), hex::encode([job; 32]))).unwrap(), &w);
    send(&mut engine, 60 + 90, &notice(8, 90)).unwrap();
    assert!(stop(&mut engine, 60 + 91, 8).is_err());
    assert!(stop(&mut engine, 4, 8).is_err());
    stop(&mut engine, 60 + 90, 8).unwrap();
    let took: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(90), "job-take", "\"public\"".into(), None, &w.fleet).unwrap()).unwrap();
    assert_eq!(took["private"].as_array().unwrap().len(), 0);
    assert_eq!(took["stop"], serde_json::json!([hex::encode([8u8; 32])]));
    // bounded: sixteen waiting at most
    for j in 10..26u8 {
        send(&mut engine, 60 + 90, &notice(j, 90)).unwrap();
    }
    assert!(send(&mut engine, 60 + 90, &notice(30, 90)).is_err());
    // a box taken out takes no jobs
    engine.fleet.boxes.get_mut(&hexkey(90)).unwrap().lifecycle = Lifecycle::Removed;
    assert!(ask(&mut engine, &signer, &key(90), "job-take", "null".into(), None, &w.fleet).is_err());
    assert!(send(&mut engine, 60 + 90, &notice(31, 90)).is_err());
    // the notices survive a durable round trip, and a controller saved
    // before the jobs table existed still loads
    let mut store = Mem::default();
    commonty_control_worker::durable::save(&mut store, &engine).unwrap();
    let back = commonty_control_worker::durable::load(&store).unwrap().unwrap();
    assert_eq!(back.jobs.mail[&engine.mailbox(&hexkey(90)).unwrap()].waiting.len(), 16);
    let mut manifest: serde_json::Value = serde_json::from_str(store.root.as_ref().unwrap()).unwrap();
    manifest["tables"].as_object_mut().unwrap().remove("jobs.mail");
    store.root = Some(manifest.to_string());
    let old = commonty_control_worker::durable::load(&store).unwrap().unwrap();
    assert!(old.jobs.mail.is_empty());
    assert_eq!(old.fleet.boxes.len(), 2);
    // a table it does not know is still refused
    manifest["tables"].as_object_mut().unwrap().insert("made.up".into(), serde_json::json!({}));
    store.root = Some(manifest.to_string());
    assert!(commonty_control_worker::durable::load(&store).is_err());
}

#[derive(Default)]
struct Mem {
    root: Option<String>,
    records: std::collections::BTreeMap<String, String>,
}
impl commonty_control_worker::durable::Store for Mem {
    fn root(&self) -> Result<Option<String>, String> {
        Ok(self.root.clone())
    }
    fn read(&self, h: &str) -> Result<Option<String>, String> {
        Ok(self.records.get(h).cloned())
    }
    fn stage(&mut self, h: &str, v: &str) -> Result<(), String> {
        self.records.insert(h.into(), v.into());
        Ok(())
    }
    fn publish(&mut self, m: &str) -> Result<(), String> {
        self.root = Some(m.into());
        Ok(())
    }
}

#[test]
fn a_box_added_again_starts_with_an_empty_jobs_mailbox() {
    use commonty_control_worker::jobs::{JobNotice, ObjectRef};
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 95, &signer);
    let notice = JobNotice {
        assignment: String::new(),
        job: hex::encode([5u8; 32]),
        box_key: hexkey(95),
        space: hex::encode([7u8; 32]),
        delivery: ObjectRef { oid: hex::encode([1u8; 32]), size: 1 },
        source: ObjectRef { oid: hex::encode([2u8; 32]), size: 1 },
        sent: 0,
        once: false,
    };
    own(&mut engine, &signer, &key(60 + 95), "job-send", serde_json::to_string(&notice).unwrap(), &w).unwrap();
    // the box leaves and is added again (another ownership): nothing of the
    // old mail is there, whether or not the old one was forgotten yet
    let first = engine.mailbox(&hexkey(95)).unwrap();
    engine.fleet.boxes.get_mut(&hexkey(95)).unwrap().joined_at += 10;
    let waiting: Vec<JobNotice> = serde_json::from_str(&ask(&mut engine, &signer, &key(95), "job-take", "null".into(), None, &w.fleet).unwrap()).unwrap();
    assert!(waiting.is_empty());
    assert_ne!(engine.mailbox(&hexkey(95)).unwrap(), first);
    // and the old ownership's mailbox goes at the next forgetting
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    engine.accounts_changed(&hex::encode(w.fleet), &st, count, now(), now() + 600, &signer).unwrap();
    let nonce_owner = key(60 + 95);
    let _ = own(&mut engine, &signer, &nonce_owner, "job-status", serde_json::to_string(&hexkey(95)).unwrap(), &w);
    engine.reconcile(now()).unwrap();
    assert!(!engine.jobs.mail.contains_key(&first));
}

// The owner's per-box key alone no longer does: each owner request carries a
// fresh proof from a current device of the owning account (owner.rs).
#[test]
fn an_owner_request_needs_a_current_device_of_the_owning_account() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 80, &signer);
    let status = |e: &mut Engine, device: u8, account: [u8; 32]| {
        own_as(e, &signer, &key(60 + 80), &key(device), account, "box-status", serde_json::to_string(&hexkey(80)).unwrap(), &w)
    };
    let code = |r: Result<String, String>| commonty_control_worker::admin::refusal(&r.unwrap_err()).map(|(s, c)| (s, c.split(':').next().unwrap().to_string()));
    status(&mut engine, 4, w.ravi).unwrap();
    // the per-box key with the old payload (no proof): refused
    assert_eq!(code(ask(&mut engine, &signer, &key(60 + 80), "box-status", serde_json::to_string(&hexkey(80)).unwrap(),
        Some((&w.u.state().unwrap(), w.u.records().len() as u64)), &w.fleet)), Some((400, "proof-required".into())));
    // david's device, for david or for ravi: not the owner / not a speaker
    assert_eq!(code(status(&mut engine, 2, w.david)), Some((403, "not-owner".into())));
    assert_eq!(code(status(&mut engine, 2, w.ravi)), Some((403, "not-speaker".into())));
    // any device ravi adds later can act, not only the one that added the box
    assert_eq!(code(status(&mut engine, 12, w.ravi)), Some((403, "not-speaker".into())));
    w.u.add_way(&w.ravi, &key(4), &key(12), commonty_accounts_core::signin::DEVICE, None).unwrap();
    status(&mut engine, 12, w.ravi).unwrap();
    // names log away: refused, not let through
    let proof = commonty_control_worker::owner::Proof { account: hex::encode(w.ravi), device: hexkey(4), signature: "00".repeat(64) };
    let r = engine.owner_check(&hex::encode(w.fleet), &hexkey(80), &hexkey(60 + 80), "n", &proof, None,
        commonty_accounts_core::policy::Purpose::ReadExisting, false, now(), &tagger(&signer));
    assert_eq!(code(r.map(|_| String::new())), Some((503, "names-log-unavailable".into())));
    // banned, sending jobs stops at once (the box also leaves at the next log advance)
    w.u.ban_member(&w.david, &key(2), &w.ravi).unwrap();
    let notice = commonty_control_worker::jobs::JobNotice {
        assignment: String::new(),
        job: hex::encode([5u8; 32]), box_key: hexkey(80), space: hex::encode([7u8; 32]),
        delivery: commonty_control_worker::jobs::ObjectRef { oid: hex::encode([1u8; 32]), size: 1 }, source: commonty_control_worker::jobs::ObjectRef { oid: hex::encode([2u8; 32]), size: 1 }, sent: 0, once: false,
    };
    assert_eq!(code(own(&mut engine, &signer, &key(60 + 80), "job-send", serde_json::to_string(&notice).unwrap(), &w)), Some((403, "not-allowed".into())));
}

// The fleet owner's app claims the pinned boxes nobody owns yet, with no
// screen and no code; nobody else can, and no owned or unpinned box goes.
fn pin_claim(w: &World, engine: &mut Engine, signer: &SigningKey, device: u8, account: [u8; 32], b: u8) -> Result<String, String> {
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let public = *w.admin_secret.public_key().as_bytes();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(b)), &account, &key(device), count);
    let claim = commonty_control_worker::engine::PinClaim {
        box_key: hexkey(b),
        owner_key: hexkey(60 + b),
        sealed: ownership::seal(&record, &[public]).unwrap(),
        record,
        to_box: None,
    };
    ask(engine, signer, &key(device), "pin-claim", serde_json::to_string(&claim).unwrap(), Some((&st, count)), &w.fleet)
}

#[test]
fn the_fleet_owner_claims_pinned_unowned_boxes_and_nobody_else_can() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let st = w.u.state().unwrap();
    assert_eq!(st.names.owner, w.david, "david owns the fleet in this world");
    // an admin key published, boxes 110 and 111 pinned, box 112 joined by ravi
    join(&w, &mut engine.fleet, 112, &signer);
    engine.pinned = [hexkey(110), hexkey(111), hexkey(112)].into_iter().collect();
    let count = w.u.records().len() as u64;
    let unowned: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(2), "pin-unowned",
        serde_json::to_string(&hex::encode(w.david)).unwrap(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    let mut listed: Vec<String> = serde_json::from_value(unowned["boxes"].clone()).unwrap();
    listed.sort();
    assert_eq!(listed, vec![hexkey(110), hexkey(111)]);
    // ravi is not the fleet owner: he lists nothing and claims nothing
    assert!(ask(&mut engine, &signer, &key(4), "pin-unowned", serde_json::to_string(&hex::encode(w.ravi)).unwrap(), Some((&st, count)), &w.fleet).is_err());
    assert!(pin_claim(&w, &mut engine, &signer, 4, w.ravi, 110).is_err());
    // david's device claiming for ravi's account, or a box ravi owns, or one never pinned
    assert!(pin_claim(&w, &mut engine, &signer, 2, w.ravi, 110).is_err());
    assert!(pin_claim(&w, &mut engine, &signer, 2, w.david, 112).is_err());
    assert!(pin_claim(&w, &mut engine, &signer, 2, w.david, 113).is_err());
    // david claims both; they are his, active, with his per-box keys
    pin_claim(&w, &mut engine, &signer, 2, w.david, 110).unwrap();
    pin_claim(&w, &mut engine, &signer, 2, w.david, 111).unwrap();
    assert_eq!(engine.fleet.boxes[&hexkey(110)].owner_key, hexkey(170));
    assert_eq!(engine.fleet.boxes[&hexkey(111)].lifecycle, Lifecycle::Active);
    assert_ne!(engine.fleet.boxes[&hexkey(110)].owner_tag, engine.fleet.boxes[&hexkey(112)].owner_tag);
    // and once claimed, never again, by anyone
    assert!(pin_claim(&w, &mut engine, &signer, 2, w.david, 110).is_err());
    // the owner then asks about it with a proof from his device
    own_as(&mut engine, &signer, &key(170), &key(2), w.david, "box-status", serde_json::to_string(&hexkey(110)).unwrap(), &w).unwrap();
    // names log away: nothing
    assert!(ask(&mut engine, &signer, &key(2), "pin-unowned", serde_json::to_string(&hex::encode(w.david)).unwrap(), None, &w.fleet).is_err());
}

// every way the challenge step and the engine turn a request down is a
// worded refusal (never a fault, which the Worker answers as a 500), at any
// number: a refused request spends its challenge, so none pile up
#[test]
fn a_refusal_stays_a_refusal_however_often_it_is_asked() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let accounts = Some((&st, count));
    let config = commonty_control_worker::engine::Config { fleet: hex::encode(w.fleet), controller: hex::encode(Speaker::public(&signer)), epoch: 1 };
    let stranger = serde_json::to_string(&hexkey(90)).unwrap();
    let status = |e: String| commonty_control_worker::admin::refusal(&e).unwrap_or_else(|| panic!("a fault: {e}")).0;
    let signed = |by: u8, nonce: String, operation: &str, payload: String| {
        let by = key(by);
        let mut req = commonty_control_worker::authority::ClientRequest {
            subject: hex::encode(Speaker::public(&by)), nonce, expires: now() + 30, operation: operation.into(), payload, signature: String::new(),
        };
        req.signature = hex::encode(Speaker::sign(&by, &req.bytes(&config.fleet).unwrap()));
        req
    };
    // one network, more devices than it may keep challenges waiting
    for device in 0..40 {
        let said = ask(&mut engine, &signer, &key(90 + device), "pin-unowned", stranger.clone(), accounts, &w.fleet).unwrap_err();
        assert!(said.starts_with("refused 403 not-member"), "{device}: {said}");
        assert!(engine.challenges.pending.is_empty(), "{device}");
    }
    // the same signed request again: its challenge is spent
    let challenge = |engine: &mut Engine, by: u8, nonce: u8| -> Result<String, String> {
        let req = signed(by, hex::encode([nonce; 32]), "challenge", "null".into());
        let reply = engine.client(&config, &req, accounts, "home", now(), &signer)?;
        Ok(serde_json::from_str::<commonty_control_worker::authority::Challenge>(&reply.payload).unwrap().nonce)
    };
    let nonce = challenge(&mut engine, 90, 1).unwrap();
    let req = signed(90, nonce, "pin-unowned", stranger.clone());
    assert_eq!(status(engine.client(&config, &req, accounts, "home", now(), &signer).unwrap_err()), 403);
    assert_eq!(status(engine.client(&config, &req, accounts, "home", now(), &signer).unwrap_err()), 409);
    // a network with all its challenges waiting is told to slow down
    for n in 0..commonty_control_worker::authority::CHALLENGES_PER_SOURCE as u8 {
        challenge(&mut engine, 90, 10 + n).unwrap();
    }
    for n in 0..20 {
        assert_eq!(status(challenge(&mut engine, 90, 100 + n).unwrap_err()), 429);
    }
}

// Claim by stick: the app signs a ticket, the box installed from the stick
// offers it, the app that signed it completes the claim. Once, before it
// expires, and only by that device for that account (ticket.rs).
fn ticket(w: &World, device: u8, account: [u8; 32], id: u8, expires: u64) -> commonty_control_worker::ticket::Ticket {
    bound_ticket(w, device, account, id, expires, None)
}
// the stick's secret for ticket `id`
fn secret(id: u8) -> String {
    hex::encode([id.wrapping_add(100); 32])
}
fn bound_ticket(w: &World, device: u8, account: [u8; 32], id: u8, expires: u64, bound: Option<String>) -> commonty_control_worker::ticket::Ticket {
    let mut t = commonty_control_worker::ticket::Ticket {
        fleet: hex::encode(w.fleet), account: hex::encode(account), device: hexkey(device),
        id: hex::encode([id; 32]), expires, secret: commonty_control_worker::wire::digest(secret(id).as_bytes()),
        bound, signature: String::new(),
    };
    t.signature = hex::encode(Speaker::sign(&key(device), &t.bytes()));
    t
}
fn offer(w: &World, engine: &mut Engine, signer: &SigningKey, b: u8, t: &commonty_control_worker::ticket::Ticket) -> Result<String, String> {
    let id = u8::from_str_radix(&t.id[..2], 16).unwrap();
    offer_with(w, engine, signer, b, t, &secret(id))
}
fn offer_with(w: &World, engine: &mut Engine, signer: &SigningKey, b: u8, t: &commonty_control_worker::ticket::Ticket, secret: &str) -> Result<String, String> {
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let o = commonty_control_worker::ticket::Offer { ticket: t.clone(), secret: secret.into() };
    ask(engine, signer, &key(b), "ticket-offer", serde_json::to_string(&o).unwrap(), Some((&st, count)), &w.fleet)
}
fn complete(w: &World, engine: &mut Engine, signer: &SigningKey, device: u8, account: [u8; 32], b: u8, t: &commonty_control_worker::ticket::Ticket) -> Result<String, String> {
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let public = *w.admin_secret.public_key().as_bytes();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(b)), &account, &key(device), count);
    let c = commonty_control_worker::ticket::Completion {
        ticket: t.clone(), box_key: hexkey(b), owner_key: hexkey(60 + b),
        sealed: ownership::seal(&record, &[public]).unwrap(), record, to_box: None,
    };
    ask(engine, signer, &key(device), "ticket-claim", serde_json::to_string(&c).unwrap(), Some((&st, count)), &w.fleet)
}

#[test]
fn a_box_from_a_signed_stick_is_claimed_by_the_app_that_signed_it_once() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 120, &signer); // publishes an admin key
    let t = ticket(&w, 4, w.ravi, 1, now() + 3 * 86400);
    // box 121 offers it; it waits for ravi's device
    offer(&w, &mut engine, &signer, 121, &t).unwrap();
    offer(&w, &mut engine, &signer, 121, &t).unwrap(); // the same box again: fine
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let pending: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(4), "ticket-pending", "null".into(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert_eq!(pending["claims"][0]["box_key"], hexkey(121));
    // another device sees nothing of it
    let other: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(2), "ticket-pending", "null".into(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert!(other["claims"].as_array().unwrap().is_empty());
    // another box cannot offer the same ticket (single use)
    assert!(offer(&w, &mut engine, &signer, 122, &t).is_err());
    // david's device, or ravi's device for david's account, cannot complete it
    assert!(complete(&w, &mut engine, &signer, 2, w.david, 121, &t).is_err());
    assert!(complete(&w, &mut engine, &signer, 4, w.david, 121, &t).is_err());
    // ravi's device completes it; the box is his
    complete(&w, &mut engine, &signer, 4, w.ravi, 121, &t).unwrap();
    assert_eq!(engine.fleet.boxes[&hexkey(121)].owner_key, hexkey(181));
    // spent: never completed or offered again
    assert!(complete(&w, &mut engine, &signer, 4, w.ravi, 121, &t).is_err());
    assert!(offer(&w, &mut engine, &signer, 123, &t).is_err());
}

#[test]
fn forged_expired_or_overlong_tickets_add_no_box() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 130, &signer);
    // signed by a key that is not the device it names
    let mut forged = ticket(&w, 4, w.ravi, 2, now() + 86400);
    forged.signature = hex::encode(Speaker::sign(&key(77), &forged.bytes()));
    assert!(offer(&w, &mut engine, &signer, 131, &forged).is_err());
    // altered after signing (another account named)
    let mut altered = ticket(&w, 4, w.ravi, 3, now() + 86400);
    altered.account = hex::encode(w.david);
    assert!(offer(&w, &mut engine, &signer, 131, &altered).is_err());
    // a device that speaks for nobody
    assert!(offer(&w, &mut engine, &signer, 131, &ticket(&w, 77, w.ravi, 4, now() + 86400)).is_err());
    // expired, or standing longer than a ticket may
    assert!(offer(&w, &mut engine, &signer, 131, &ticket(&w, 4, w.ravi, 5, now() - 1)).is_err());
    assert!(offer(&w, &mut engine, &signer, 131, &ticket(&w, 4, w.ravi, 6, now() + 30 * 86400)).is_err());
    // a box already someone's
    assert!(offer(&w, &mut engine, &signer, 130, &ticket(&w, 4, w.ravi, 7, now() + 86400)).is_err());
    // the names log away
    let t = ticket(&w, 4, w.ravi, 8, now() + 86400);
    let o = commonty_control_worker::ticket::Offer { ticket: t.clone(), secret: secret(8) };
    assert!(ask(&mut engine, &signer, &key(131), "ticket-offer", serde_json::to_string(&o).unwrap(), None, &w.fleet).is_err());
    assert!(engine.tickets.is_empty());
    // a banned member's ticket adds nothing
    w.u.ban_member(&w.david, &key(2), &w.ravi).unwrap();
    assert!(offer(&w, &mut engine, &signer, 131, &t).is_err());
}

#[test]
fn a_ticket_that_expires_while_pending_cannot_be_completed() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 140, &signer);
    let t = ticket(&w, 4, w.ravi, 9, now() + 3);
    offer(&w, &mut engine, &signer, 141, &t).unwrap();
    // pretend the ticket's time passed: the pending claim stays, the ticket does not
    let mut late = engine.clone();
    for p in late.tickets.values_mut() {
        p.expires = now() - 1;
    }
    let mut lt = t.clone();
    lt.expires = now() - 1;
    lt.signature = hex::encode(Speaker::sign(&key(4), &lt.bytes()));
    assert!(complete(&w, &mut late, &signer, 4, w.ravi, 141, &lt).is_err());
    assert!(!late.fleet.boxes.contains_key(&hexkey(141)));
}

// A ticket copied without its stick's secret, or a ticket bound to the box the
// member's device installed offered from another box, adds nothing; one
// member cannot hold more tickets waiting than boxes it may add.
#[test]
fn a_copied_ticket_or_another_box_cannot_take_a_members_claim() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 150, &signer);
    // the ticket alone (seen in the app, or its digest guessed): no secret, no box
    let t = ticket(&w, 4, w.ravi, 20, now() + 86400);
    assert!(offer_with(&w, &mut engine, &signer, 151, &t, &hex::encode([0u8; 32])).is_err());
    assert!(offer_with(&w, &mut engine, &signer, 151, &t, "not hex").is_err());
    // bound to box 152 at install: box 151 with the right secret is refused, 152 is taken
    let b = bound_ticket(&w, 4, w.ravi, 21, now() + 86400, Some(hexkey(152)));
    assert!(offer(&w, &mut engine, &signer, 151, &b).is_err());
    offer(&w, &mut engine, &signer, 152, &b).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let pending: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(4), "ticket-pending", "null".into(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert_eq!(pending["claims"][0]["bound"], true);
    // an unbound ticket offered by a box: shown as not bound (the app says so)
    offer(&w, &mut engine, &signer, 153, &ticket(&w, 4, w.ravi, 22, now() + 86400)).unwrap();
    let pending: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(4), "ticket-pending", "null".into(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert!(pending["claims"].as_array().unwrap().iter().any(|c| c["bound"] == false));
}

#[test]
fn one_member_holds_no_more_tickets_than_boxes_it_may_add() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 160, &signer); // ravi has one box
    // a second device of ravi's: the account's allowance is shared by both
    w.u.add_way(&w.ravi, &key(4), &key(14), commonty_accounts_core::signin::DEVICE, None).unwrap();
    let allowance = commonty_control_worker::fleet::BOXES_PER_ACCOUNT - 1;
    let per = commonty_control_worker::ticket::PER_DEVICE;
    let mut n = 0u8;
    // one device stops at its own cap
    for _ in 0..per {
        offer(&w, &mut engine, &signer, 170 + n, &ticket(&w, 4, w.ravi, 30 + n, now() + 86400)).unwrap();
        n += 1;
    }
    let over = offer(&w, &mut engine, &signer, 230, &ticket(&w, 4, w.ravi, 90, now() + 86400)).unwrap_err();
    assert!(over.starts_with("refused 429 tickets-allowance"), "{over}");
    // more devices of the same account never pass the account's allowance
    let devices = [14u8, 15, 16, 17];
    for d in &devices[1..] {
        w.u.add_way(&w.ravi, &key(4), &key(*d), commonty_accounts_core::signin::DEVICE, None).unwrap();
    }
    let mut taken = per;
    'all: for d in devices {
        for _ in 0..per {
            if taken >= allowance {
                break 'all;
            }
            offer(&w, &mut engine, &signer, 170 + n, &ticket(&w, d, w.ravi, 30 + n, now() + 86400)).unwrap();
            n += 1;
            taken += 1;
        }
    }
    assert_eq!(taken, allowance);
    let over = offer(&w, &mut engine, &signer, 231, &ticket(&w, 17, w.ravi, 91, now() + 86400)).unwrap_err();
    assert!(over.starts_with("refused 429 tickets-allowance"), "{over}");
    // nothing stored names the account
    let stored = serde_json::to_string(&engine.tickets).unwrap();
    assert!(!stored.contains(&hex::encode(w.ravi)));
}

// "Is runner B owned by author X": signed, computed from the tag, nothing
// kept; only members' devices and the fleet's boxes ask, a few an hour.
#[test]
fn the_controller_says_whether_an_author_owns_a_runner_and_nothing_more() {
    use ed25519_dalek::Verifier;
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    join(&w, &mut engine.fleet, 180, &signer); // ravi's box
    engine.pinned = [hexkey(181)].into_iter().collect(); // pinned, nobody's: the fleet owner's
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let ask_by = |e: &mut Engine, by: u8, runner: u8, author: [u8; 32]| -> Result<commonty_control_worker::ownership::Statement, String> {
        let a = commonty_control_worker::ownership::Ask { runner: hexkey(runner), author: hex::encode(author) };
        Ok(serde_json::from_str(&ask(e, &signer, &key(by), "runner-owner", serde_json::to_string(&a).unwrap(), Some((&st, count)), &w.fleet)?).unwrap())
    };
    let s = ask_by(&mut engine, 2, 180, w.ravi).unwrap();
    assert!(s.owned);
    let sig = ed25519_dalek::Signature::from_slice(&hex::decode(&s.signature).unwrap()).unwrap();
    signer.verifying_key().verify(&s.bytes(), &sig).unwrap();
    assert!(!ask_by(&mut engine, 2, 180, w.david).unwrap().owned);
    assert!(ask_by(&mut engine, 4, 181, w.david).unwrap().owned);
    assert!(!ask_by(&mut engine, 4, 181, w.ravi).unwrap().owned);
    // a key that is no member's device and no box: refused
    assert!(ask_by(&mut engine, 77, 180, w.ravi).is_err());
    // nothing about who owns which was kept
    assert!(!serde_json::to_string(&engine.owner_asks).unwrap().contains(&hex::encode(w.ravi)));
    // a member asking about everyone is stopped within the hour
    engine.owner_asks.insert(hexkey(4), (now() / 3600, commonty_control_worker::ownership::PER_HOUR));
    let over = ask_by(&mut engine, 4, 180, w.ravi).unwrap_err();
    assert!(over.contains("owner-asks"), "{over}");
    assert!(ask_by(&mut engine, 2, 180, w.ravi).is_ok(), "another asker is not stopped");
}

// Where public Git is served: a member's device asks, and hears the names of
// the active boxes it is placed and running on, nothing else
#[test]
fn a_member_hears_which_boxes_serve_public_git() {
    use commonty_control_worker::protocol::{ResourceRequest, GIT_SERVICE};
    use commonty_control_worker::scheduler::{Assignment, Lifecycle as Life, Node, ReservationState};
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
    for (id, name, life) in [(1u64, "home1", Life::Active), (2, "home2", Life::Active), (3, "home3", Life::Revoked)] {
        engine.state.nodes.insert(id, Node {
            id, epoch: 1, key: hexkey(id as u8 + 60), name: name.into(), endpoint: None, origins: Default::default(),
            legacy_home: Default::default(), architecture: "x86_64".into(), capabilities: vec![], capacity: ResourceRequest { cpu_millis: 1000, memory_bytes: 1 << 30, scratch_bytes: 1 << 30, named: vec![] }, headroom: none(),
            installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1, lifecycle: life, sequence: 0, seen: now(),
            admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
        });
    }
    // home1 runs it; home2's is desired but not running yet; home3 is out
    for (id, box_id, applied) in [(10u64, 1u64, true), (11, 2, false), (12, 3, true)] {
        engine.state.assignments.insert(id, Assignment {
            id, service: GIT_SERVICE, box_id, box_epoch: 1, generation: 1, contract: String::new(), release: String::new(),
            resources: none(), desired: true, applied, ready: applied, reservation: ReservationState::Allocated, job: None,
        });
    }
    engine.state.generation = 1;
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let placed = ask(&mut engine, &signer, &key(2), "git-placement", "null".into(), Some((&st, count)), &w.fleet).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&placed).unwrap(), json!({ "boxes": ["home1"] }));
    // a key that is no member's device: refused
    assert!(ask(&mut engine, &signer, &key(77), "git-placement", "null".into(), Some((&st, count)), &w.fleet).is_err());
}

// A box asks for its things' placements on the private networks: signed by
// the controller's key afresh, its own things and every tombstone; a box out
// of placement, or a key that is no box, is refused (network.rs).
#[test]
fn a_box_is_told_where_its_things_run_on_the_networks() {
    use commonty_control_worker::network::{Answer, Placement, LIFE};
    use commonty_control_worker::protocol::ResourceRequest;
    use commonty_control_worker::scheduler::{Lifecycle as Life, Node};
    use ed25519_dalek::Verifier;
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
    for (id, life) in [(1u64, Life::Active), (2, Life::Active), (3, Life::Revoked)] {
        engine.state.nodes.insert(id, Node {
            id, epoch: 1, key: hexkey(id as u8 + 60), name: format!("home{id}"), endpoint: None, origins: Default::default(),
            legacy_home: Default::default(), architecture: "x86_64".into(), capabilities: vec![], capacity: none(), headroom: none(),
            installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1, lifecycle: life, sequence: 0, seen: now(),
            admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
        });
    }
    let alice = hex::encode([1u8; 32]);
    engine.net.place(&alice, "db.blog", "database", &hexkey(61), now()).unwrap();
    engine.net.place(&alice, "craft", "game-server", &hexkey(62), now()).unwrap();
    engine.net.place(&alice, "old", "computer", &hexkey(62), now()).unwrap();
    engine.net.remove(&alice, "old", now());
    let carrier = hex::encode([50u8; 32]);
    let asked = |engine: &mut Engine, by: u8, carrier: &str| {
        ask(engine, &signer, &key(by), "net-placements", json!({ "carrier": carrier }).to_string(), None, &w.fleet)
    };
    let a: Answer = serde_json::from_str(&asked(&mut engine, 61, &carrier).unwrap()).unwrap();
    let vk = signer.verifying_key();
    let got: Vec<Placement> = a
        .placements
        .iter()
        .map(|s| {
            let mut m = b"commonty network placement v1\0".to_vec();
            m.extend_from_slice(s.placement.as_bytes());
            let sig = ed25519_dalek::Signature::from_slice(&hex::decode(&s.signature).unwrap()).unwrap();
            vk.verify(&m, &sig).expect("the controller's signature");
            serde_json::from_str(&s.placement).unwrap()
        })
        .collect();
    assert_eq!(got.len(), 2, "its own thing and the tombstone: {got:?}");
    let db = got.iter().find(|p| p.name == "db.blog").unwrap();
    assert!(db.carrier == carrier && !db.gone && db.until <= now() + LIFE && db.seq > 0);
    assert!(got.iter().any(|p| p.name == "old" && p.gone));
    // the other box is told its game server, under a thing naming its owner
    let b: Answer = serde_json::from_str(&asked(&mut engine, 62, &carrier).unwrap()).unwrap();
    assert!(b.placements.iter().any(|s| s.placement.contains(&format!("game:{alice}:craft"))));
    // a box out of placement and a key that is no box: refused
    assert!(asked(&mut engine, 63, &carrier).is_err());
    assert!(asked(&mut engine, 77, &carrier).is_err());
    assert!(asked(&mut engine, 61, "not a key").is_err());
}

// A member's device asks for a computer: the controller picks a box that
// hosts computers, has the image and room, places it on the member's
// network, and the box asks for its orders, signed afresh for it alone.
#[test]
fn a_members_computer_is_placed_and_its_box_takes_the_orders() {
    use commonty_control_worker::protocol::{Observed, ResourceRequest};
    use commonty_control_worker::scheduler::{Lifecycle as Life, Node};
    use commonty_control_worker::wire::Envelope;
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
    let hosts = vec!["compute".to_string(), "compute-cpu:2000".into(), "compute-memory:3072".into()];
    for (id, caps, images) in [(1u64, vec![], vec!["nixos".to_string()]), (2, hosts.clone(), vec![]), (3, hosts.clone(), vec!["nixos".to_string()])] {
        engine.state.nodes.insert(id, Node {
            id, epoch: 1, key: hexkey(id as u8 + 60), name: format!("home{id}"), endpoint: None, origins: Default::default(),
            legacy_home: Default::default(), architecture: "x86_64".into(), capabilities: caps, capacity: none(), headroom: none(),
            installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1, lifecycle: Life::Active, sequence: 0, seen: now(),
            admission_backoff: 0, observed: Observed { kvm: true, compute_images: images, ..Default::default() }, report_minute: 0, reports: 0,
        });
        engine.pinned.insert(hexkey(id as u8 + 60));
    }
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let ssh = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri";
    let create = json!({ "id": "0123456789abcdef", "name": "dev", "os": "nixos", "cpuMillis": 1000, "memory": 1u64 << 30,
        "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "any", "user": "dana", "sshKeys": [ssh] }).to_string();
    // a key that is no member's device: refused
    assert!(ask(&mut engine, &signer, &key(77), "computer-create", create.clone(), Some((&st, count)), &w.fleet).is_err());
    let made: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(2), "computer-create", create, Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert_eq!(made["box"], "home3", "the only box that hosts computers and has the image");
    let david = hex::encode(w.david);
    assert_eq!(engine.net.things[&format!("{david}/dev")].box_key, hexkey(63));
    assert!(engine.compute.changed.contains(&hexkey(63)));
    // the box asks: two orders, for it alone
    let got: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(63), "compute-orders", json!({ "after": 0 }).to_string(), None, &w.fleet).unwrap()).unwrap();
    let orders: Vec<Envelope> = serde_json::from_value(got["orders"].clone()).unwrap();
    assert_eq!(orders.len(), 2);
    let vk = hex::encode(signer.verifying_key().to_bytes());
    for o in &orders {
        o.verify(&vk, &hex::encode(w.fleet), "compute/box/3", now()).unwrap();
    }
    let first: serde_json::Value = serde_json::from_str(&orders[0].payload).unwrap();
    assert_eq!(first["settings"]["networks"][0]["node"], "dev.david");
    // it made it, and its start failed: the record says so, never running
    let done = json!({ "after": orders[1].sequence, "done": [{ "seq": orders[0].sequence }, { "seq": orders[1].sequence, "error": "this box has no room for it now" }] });
    let none_left: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(63), "compute-orders", done.to_string(), None, &w.fleet).unwrap()).unwrap();
    assert_eq!(none_left["orders"], json!([]));
    let list: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(2), "computers", "null".into(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert_eq!(list["computers"][0]["running"], false);
    assert_eq!(list["computers"][0]["failed"], "this box has no room for it now");
    assert_eq!(list["computers"][0]["pending"], json!(null));
    // another box cannot speak for this one's orders
    ask(&mut engine, &signer, &key(62), "compute-orders", json!({ "after": 0, "done": [{ "seq": orders[0].sequence, "error": "no" }] }).to_string(), None, &w.fleet).unwrap();
    assert!(!engine.compute.kept["0123456789abcdef"].unmade);
    assert!(ask(&mut engine, &signer, &key(77), "compute-orders", json!({ "after": 0 }).to_string(), None, &w.fleet).is_err(), "no box");
    // ravi cannot stop david's; david deletes it, and it leaves his network
    let stop = json!({ "id": "0123456789abcdef", "do": "stop" }).to_string();
    assert!(ask(&mut engine, &signer, &key(4), "computer-change", stop, Some((&st, count)), &w.fleet).is_err());
    let del = json!({ "id": "0123456789abcdef", "do": "delete" }).to_string();
    ask(&mut engine, &signer, &key(2), "computer-change", del, Some((&st, count)), &w.fleet).unwrap();
    assert!(engine.net.things[&format!("{david}/dev")].gone_until > 0);
    let list: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(2), "computers", "null".into(), Some((&st, count)), &w.fleet).unwrap()).unwrap();
    assert_eq!(list["computers"][0]["running"], false);
    assert_eq!(list["computers"][0]["pending"], "delete");
    // back from Trash it is on his network again; purged, its box frees it
    // and it is gone once the box says so
    let again = |e: &mut Engine, what: &str| ask(e, &signer, &key(2), "computer-change", json!({ "id": "0123456789abcdef", "do": what }).to_string(), Some((&st, count)), &w.fleet);
    again(&mut engine, "restore").unwrap();
    assert_eq!(engine.net.things[&format!("{david}/dev")].gone_until, 0);
    again(&mut engine, "delete").unwrap();
    let purging: serde_json::Value = serde_json::from_str(&again(&mut engine, "purge").unwrap()).unwrap();
    assert_eq!(purging["purging"], true);
    let mut after = orders[1].sequence;
    loop {
        let got: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(63), "compute-orders", json!({ "after": after }).to_string(), None, &w.fleet).unwrap()).unwrap();
        let got: Vec<Envelope> = serde_json::from_value(got["orders"].clone()).unwrap();
        let Some(last) = got.last() else { break };
        let done: Vec<serde_json::Value> = got.iter().map(|o| json!({ "seq": o.sequence })).collect();
        after = last.sequence;
        ask(&mut engine, &signer, &key(63), "compute-orders", json!({ "after": after, "done": done }).to_string(), None, &w.fleet).unwrap();
    }
    assert!(!engine.compute.kept.contains_key("0123456789abcdef"), "purged");
    // a member winding down (banned: export only) may stop theirs and see
    // them, never start one or make one
    let ravis = json!({ "id": "1123456789abcdef", "name": "rv", "os": "nixos", "cpuMillis": 1000, "memory": 1u64 << 30,
        "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "any", "user": "ravi", "sshKeys": [ssh] }).to_string();
    ask(&mut engine, &signer, &key(4), "computer-create", ravis, Some((&st, count)), &w.fleet).unwrap();
    w.u.ban_member(&w.david, &key(2), &w.ravi).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let change = |e: &mut Engine, what: &str| ask(e, &signer, &key(4), "computer-change", json!({ "id": "1123456789abcdef", "do": what }).to_string(), Some((&st, count)), &w.fleet);
    change(&mut engine, "stop").unwrap();
    let started = change(&mut engine, "start").unwrap_err();
    assert!(started.contains("not-member"), "{started}");
    let more = json!({ "id": "2123456789abcdef", "name": "rv2", "os": "nixos", "cpuMillis": 1000, "memory": 1u64 << 30,
        "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "any", "user": "ravi", "sshKeys": [ssh] }).to_string();
    assert!(ask(&mut engine, &signer, &key(4), "computer-create", more, Some((&st, count)), &w.fleet).is_err());
    assert!(ask(&mut engine, &signer, &key(4), "computers", "null".into(), Some((&st, count)), &w.fleet).is_ok());
    change(&mut engine, "delete").unwrap();
    change(&mut engine, "purge").unwrap();
}

// A member's game server (games.md, Where they run; Chip in): placed on a
// box with the games image, on its owner's network and its own, listed by
// Games and never by Computers; another member chips in with the owner's
// signed invite list, and nobody else may.
#[test]
fn a_members_game_server_and_its_chip_ins() {
    use commonty_control_worker::protocol::{Observed, ResourceRequest};
    use commonty_control_worker::scheduler::{Lifecycle as Life, Node};
    let w = world();
    // gus, a guest by david's invite: he joins things and gives nothing
    let st = w.u.state().unwrap();
    let act = Act::Names(Entry { signer: w.david, seq: Users::next_names_seq(&st, &w.david), action: Action::InviteGuest(Speaker::public(&key(7))), at: 0 });
    w.u.submit(vec![w.u.signed(&act, &key(2))], json!({})).unwrap();
    w.u.sign_up(&key(7), "gus", &key(8), &key(9), None).unwrap();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
    let hosts = vec!["compute".to_string(), "compute-cpu:16000".into(), "compute-memory:65536".into()];
    for (id, images) in [(1u64, vec!["nixos".to_string()]), (3, vec!["games".to_string(), "nixos".to_string()])] {
        engine.state.nodes.insert(id, Node {
            id, epoch: 1, key: hexkey(id as u8 + 60), name: format!("home{id}"), endpoint: None, origins: Default::default(),
            legacy_home: Default::default(), architecture: "x86_64".into(), capabilities: hosts.clone(), capacity: none(), headroom: none(),
            installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1, lifecycle: Life::Active, sequence: 0, seen: now(),
            admission_backoff: 0, observed: Observed { kvm: true, compute_images: images, ..Default::default() }, report_minute: 0, reports: 0,
        });
        engine.pinned.insert(hexkey(id as u8 + 60));
    }
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let acc = Some((&st, count));
    let ssh = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri";
    let create = |id: &str, name: &str, cpu: u64, mem: u64| json!({ "id": id, "name": name, "game": "minecraft-vanilla", "cpuMillis": cpu,
        "memory": mem, "disk": 16u64 << 30, "where": "any", "sshKeys": [ssh] }).to_string();
    let id = "0123456789abcdef";
    assert!(ask(&mut engine, &signer, &key(9), "game-create", create(id, "craft", 1000, 2 << 30), acc, &w.fleet).unwrap_err().contains("not-member"), "a guest makes nothing");
    let made: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(2), "game-create", create(id, "craft", 1000, 2 << 30), acc, &w.fleet).unwrap()).unwrap();
    assert_eq!((made["box"].as_str(), made["address"].as_str(), made["game"].as_str()), (Some("home3"), Some("craft.david.internal"), Some("minecraft-vanilla")));
    let david = hex::encode(w.david);
    let thing = format!("game:{david}:craft");
    assert_eq!(made["thing"], thing);
    let placed = &engine.net.things[&format!("{david}/craft")];
    assert_eq!((placed.kind.as_str(), placed.thing.as_str(), placed.box_key.as_str()), ("game-server", thing.as_str(), hexkey(63).as_str()));
    // one at a time on other people's boxes
    assert!(ask(&mut engine, &signer, &key(2), "game-create", create("1123456789abcdef", "two", 1000, 1 << 30), acc, &w.fleet).unwrap_err().contains("at a time"));
    // Computers never list or change it; Games never a computer
    let computers: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(2), "computers", "null".into(), acc, &w.fleet).unwrap()).unwrap();
    assert_eq!(computers["computers"], json!([]));
    assert!(ask(&mut engine, &signer, &key(2), "computer-change", json!({ "id": id, "do": "stop" }).to_string(), acc, &w.fleet).is_err());
    // the order its box takes names the games image and both networks
    let got: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(63), "compute-orders", json!({ "after": 0 }).to_string(), None, &w.fleet).unwrap()).unwrap();
    let first: serde_json::Value = serde_json::from_str(got["orders"][0]["payload"].as_str().unwrap()).unwrap();
    assert_eq!(first["settings"]["os"], "games");
    assert_eq!(first["settings"]["networks"][1]["node"], "craft.david");
    // grown past david's own allowance, stopped: it waits for chip-ins
    let change = |e: &mut Engine, by: u8, c: serde_json::Value| ask(e, &signer, &key(by), "game-change", c.to_string(), acc, &w.fleet);
    change(&mut engine, 2, json!({ "id": id, "do": "stop" })).unwrap();
    change(&mut engine, 2, json!({ "id": id, "do": "resize", "cpuMillis": 3000, "memory": 6u64 << 30, "disk": 16u64 << 30 })).unwrap();
    assert!(change(&mut engine, 4, json!({ "id": id, "do": "start" })).is_err(), "not ravi's");
    assert!(change(&mut engine, 2, json!({ "id": id, "do": "start" })).unwrap_err().contains("allowance"));
    // ravi chips in, with david's invite list as his device signed it
    let list = |by: &SigningKey, invited: &[String]| {
        let body = json!({ "thing": thing, "version": 2, "managers": [], "invited": invited }).to_string();
        let mut m = b"commonty network invites v1\0".to_vec();
        m.extend_from_slice(body.as_bytes());
        json!({ "body": body, "by": hex::encode(by.verifying_key().to_bytes()), "sig": hex::encode(ed25519_dalek::Signer::sign(by, &m).to_bytes()) })
    };
    let ravi = hex::encode(w.ravi);
    let chip = |e: &mut Engine, by: u8, cpu: u64, mem: u64, invites: Option<serde_json::Value>| {
        let mut c = json!({ "server": thing, "cpuMillis": cpu, "memory": mem });
        if let Some(i) = invites {
            c["invites"] = i;
        }
        ask_from(&format!("home-{by}"), e, &signer, &key(by), "game-chip-in", c.to_string(), acc, &w.fleet)
    };
    assert!(chip(&mut engine, 4, 1000, 2 << 30, None).unwrap_err().contains("no such game server"), "no list");
    assert!(chip(&mut engine, 4, 1000, 2 << 30, Some(list(&key(4), std::slice::from_ref(&ravi)))).unwrap_err().contains("no such game server"), "his own list");
    assert!(chip(&mut engine, 4, 1000, 2 << 30, Some(list(&key(2), &[]))).unwrap_err().contains("no such game server"), "not on it");
    let e = chip(&mut engine, 9, 1000, 2 << 30, Some(list(&key(2), &[hex::encode(Speaker::public(&key(7)))]))).unwrap_err();
    assert!(e.contains("not-member"), "a guest gives nothing: {e}");
    assert!(chip(&mut engine, 77, 1000, 2 << 30, Some(list(&key(2), std::slice::from_ref(&ravi)))).is_err(), "no member at all");
    let given: serde_json::Value = serde_json::from_str(&chip(&mut engine, 4, 1000, 2 << 30, Some(list(&key(2), std::slice::from_ref(&ravi)))).unwrap()).unwrap();
    assert_eq!(given["chipped"], json!({ "cpuMillis": 1000, "memory": 2u64 << 30 }));
    let started: serde_json::Value = serde_json::from_str(&change(&mut engine, 2, json!({ "id": id, "do": "start" })).unwrap()).unwrap();
    assert_eq!(started["running"], true);
    // the owner sees each giver; ravi sees what he gave and the total
    let mine: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(2), "games", "null".into(), acc, &w.fleet).unwrap()).unwrap();
    assert_eq!(mine["games"][0]["chipIns"], json!([{ "account": ravi, "cpuMillis": 1000, "memory": 2u64 << 30 }]));
    assert_eq!(mine["elsewhere"]["running"], 1);
    let his: serde_json::Value = serde_json::from_str(&ask(&mut engine, &signer, &key(4), "games", "null".into(), acc, &w.fleet).unwrap()).unwrap();
    assert_eq!(his["games"], json!([]));
    assert_eq!((his["chippedIn"][0]["owner"].as_str(), his["chippedIn"][0]["name"].as_str()), (Some("david"), Some("craft")));
    assert!(his["chippedIn"][0].get("chipIns").is_none());
    // taken back, with no list: the server no longer fits and stops
    let back: serde_json::Value = serde_json::from_str(&chip(&mut engine, 4, 0, 0, None).unwrap()).unwrap();
    assert_eq!((back["stopped"].as_bool(), back["running"].as_bool()), (Some(true), Some(false)));
    assert!(engine.compute.kept[id].chips.is_empty());
    // taking back again, or by one who never gave: no such server
    assert!(chip(&mut engine, 4, 0, 0, None).unwrap_err().contains("no such game server"));
    assert!(chip(&mut engine, 2, 0, 0, None).is_err(), "nor the owner");
}

// Two reservations signed at the same moment: the controller takes one
// request at a time, each against what the one before it saved, so together
// they never pass half of the member's boxes.
#[test]
fn reservations_made_at_once_never_pass_the_half_together() {
    use commonty_control_worker::protocol::{Observed, ResourceRequest};
    use commonty_control_worker::scheduler::{Lifecycle as Life, Node};
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
    // two boxes of 8 cores and 32 GB, each with room for 6: half of both is 8
    for id in [1u64, 2] {
        let key = hexkey(id as u8 + 60);
        let capabilities = ["compute", "compute-cpu:6000", "compute-memory:24576", "box-cpu:8000", "box-memory:32768"].map(String::from).into();
        engine.state.nodes.insert(id, Node {
            id, epoch: 1, key: key.clone(), name: format!("home{id}"), endpoint: None, origins: Default::default(),
            legacy_home: Default::default(), architecture: "x86_64".into(), capabilities, capacity: none(), headroom: none(),
            installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1, lifecycle: Life::Active, sequence: 0, seen: now(),
            admission_backoff: 0, observed: Observed { kvm: true, compute_images: vec!["nixos".into()], ..Default::default() }, report_minute: 0, reports: 0,
        });
        engine.pinned.insert(key.clone());
        let joined = serde_json::from_value(json!({
            "owner_key": "", "record_digest": "", "owner_tag": commonty_control_worker::engine::tagger(&signer).tag(&key, &w.david),
            "sealed": [], "sealed_for": [], "lifecycle": "Active", "joined_at": 100, "names_count": 0,
        }))
        .unwrap();
        engine.fleet.boxes.insert(key, joined);
    }
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let create = |n: u8| json!({ "id": format!("{n}123456789abcdef"), "name": format!("c{n}"), "os": "nixos", "cpuMillis": 3000, "memory": 1u64 << 30,
        "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "myHardwareOnly", "user": "dana",
        "sshKeys": ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri"] }).to_string();
    let answers: Vec<_> = (1..=3).map(|n| ask(&mut engine, &signer, &key(2), "computer-create", create(n), Some((&st, count)), &w.fleet)).collect();
    assert!(answers[0].is_ok() && answers[1].is_ok(), "{answers:?}");
    assert!(answers[2].as_ref().unwrap_err().contains("half of what your boxes have"), "{answers:?}");
    assert_eq!(engine.compute.kept.len(), 2);
}

// Satisfactory (4 cores, 12 GB) asked for with Any box by a member who added
// a box of that size whose own room is less: it starts on the one box of the
// fleet with room, and what that box says later never stops it.
#[test]
fn a_large_game_starts_on_any_box_for_who_added_as_much() {
    use commonty_control_worker::protocol::{Observed, ResourceRequest};
    use commonty_control_worker::scheduler::{Lifecycle as Life, Node};
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
    // david's box: 4 cores and 12 GB in all, 8 of it for computers. The
    // other is nobody's he knows
    for (id, owner, room) in [(1u64, w.david, "compute-memory:8192"), (3, w.ravi, "compute-memory:65536")] {
        let key = hexkey(id as u8 + 60);
        let mut capabilities: std::collections::BTreeSet<String> = ["compute", "compute-cpu:8000", room].map(String::from).into();
        capabilities.extend(if id == 1 { ["box-cpu:4000", "box-memory:12288"] } else { ["box-cpu:24000", "box-memory:69632"] }.map(String::from));
        engine.state.nodes.insert(id, Node {
            id, epoch: 1, key: key.clone(), name: format!("home{id}"), endpoint: None, origins: Default::default(),
            legacy_home: Default::default(), architecture: "x86_64".into(), capabilities: capabilities.into_iter().collect(), capacity: none(), headroom: none(),
            installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1, lifecycle: Life::Active, sequence: 0, seen: now(),
            admission_backoff: 0, observed: Observed { kvm: true, compute_images: vec!["games".into()], ..Default::default() }, report_minute: 0, reports: 0,
        });
        engine.pinned.insert(key.clone());
        let joined = serde_json::from_value(json!({
            "owner_key": "", "record_digest": "", "owner_tag": commonty_control_worker::engine::tagger(&signer).tag(&key, &owner),
            "sealed": [], "sealed_for": [], "lifecycle": "Active", "joined_at": 100, "names_count": 0,
        }))
        .unwrap();
        engine.fleet.boxes.insert(key, joined);
    }
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let acc = Some((&st, count));
    let id = "0123456789abcdef";
    let made = ask(&mut engine, &signer, &key(2), "game-create", json!({ "id": id, "name": "factory", "game": "satisfactory", "cpuMillis": 4000,
        "memory": 12u64 << 30, "disk": 32u64 << 30, "where": "any",
        "sshKeys": ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri"] }).to_string(), acc, &w.fleet).unwrap();
    let made: serde_json::Value = serde_json::from_str(&made).unwrap();
    assert_eq!((made["box"].as_str(), made["running"].as_bool()), (Some("home3"), Some(true)));
    // its box takes the orders, then refuses a resize: the size it had is
    // admitted again, against all david added
    let mut after = 0;
    let mut report = |engine: &mut Engine, refuse: bool| {
        let got: serde_json::Value = serde_json::from_str(&ask(engine, &signer, &key(63), "compute-orders", json!({ "after": after }).to_string(), None, &w.fleet).unwrap()).unwrap();
        let done: Vec<_> = got["orders"].as_array().unwrap().iter().map(|o| {
            let v: serde_json::Value = serde_json::from_str(o["payload"].as_str().unwrap()).unwrap();
            after = o["sequence"].as_u64().unwrap();
            if refuse && v["do"] == "resize" { json!({ "seq": after, "error": "no" }) } else { json!({ "seq": after }) }
        }).collect();
        assert!(!done.is_empty());
        // a controller just started knows no allowances yet
        engine.compute.allowances.clear();
        ask(engine, &signer, &key(63), "compute-orders", json!({ "after": after, "done": done }).to_string(), None, &w.fleet).unwrap();
    };
    report(&mut engine, false);
    assert!(engine.compute.kept[id].running);
    ask(&mut engine, &signer, &key(2), "game-change", json!({ "id": id, "do": "resize", "cpuMillis": 3000, "memory": 12u64 << 30, "disk": 40u64 << 30 }).to_string(), acc, &w.fleet).unwrap();
    report(&mut engine, true);
    let k = &engine.compute.kept[id];
    assert!(k.resize_failed && k.running, "{k:?}");
}

// A member's device asks for a domain for a site of theirs (domains.rs):
// only for a site under their own name, only where the deployment has them.
#[test]
fn a_member_asks_for_a_domain_for_their_own_site_only() {
    use commonty_control_worker::domains::{Did, Limits, Seen, Step};
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let asks = |e: &mut Engine, who: u8, op: &str, body: serde_json::Value| -> Result<serde_json::Value, String> {
        ask(e, &signer, &key(who), op, body.to_string(), Some((&st, count)), &w.fleet).map(|a| serde_json::from_str(&a).unwrap())
    };
    let wish = json!({ "domain": "www.example.com", "site": "blog--david" });
    assert!(asks(&mut engine, 2, "site-domain-add", wish.clone()).unwrap_err().contains("no-domains"), "off unless the deployment says so");
    engine.sites_under = Some(commonty_control_worker::doors::Sites { domain: "sites.example".into(), zone: "z".into(), own: Some(Limits { fleet: 100, per_member: 3 }), ..Default::default() });
    engine.own_domains = vec!["commonty.org".into()];
    assert!(asks(&mut engine, 77, "site-domain-add", wish.clone()).is_err(), "no member's device");
    for (domain, site) in [("example.com", "blog--ravi"), ("git.commonty.org", "blog--david")] {
        assert!(asks(&mut engine, 2, "site-domain-add", json!({ "domain": domain, "site": site })).is_err(), "{domain} {site}");
    }
    assert!(engine.domains.is_empty());
    let v = asks(&mut engine, 2, "site-domain-add", wish).unwrap();
    assert_eq!((&v["domains"][0]["domain"], &v["domains"][0]["hosts"][0]["value"]), (&json!("www.example.com"), &json!("domains.sites.example")));
    // the record is of the account the names log says, and another sees nothing of it
    let david = hex::encode(w.david);
    assert_eq!(v["domains"][0]["proof"]["value"], json!(commonty_site_names::proof(&david, "example.com")));
    assert_eq!(asks(&mut engine, 4, "site-domains", json!(null)).unwrap()["domains"], json!([]));
    assert!(asks(&mut engine, 4, "site-domain-remove", json!({ "domain": "example.com" })).is_err());
    // the state is stored and read back, and one that has none is as it was before
    let kept: Engine = serde_json::from_str(&serde_json::to_string(&engine).unwrap()).unwrap();
    assert_eq!(kept.domains, engine.domains);
    let step = engine.domains.due(&Limits { fleet: 100, per_member: 3 }, now()).unwrap();
    assert!(matches!(&step, Step::Look { base, .. } if base == "example.com"));
    engine.domains.did(&step, Did::Saw(Seen::default()), now());
    asks(&mut engine, 2, "site-domain-remove", json!({ "domain": "www.example.com" })).unwrap();
    assert!(!serde_json::to_string(&engine).unwrap().contains("\"domains\""));
}

#[test]
fn only_the_fleets_owner_asks_for_names_under_commontys_own_domain() {
    let w = world();
    let signer = key(250);
    let mut engine = Engine::new(1, now()).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    let asks = |e: &mut Engine, who: u8, site: &str| -> Result<serde_json::Value, String> {
        let say = json!({ "sites": { site: [site] } });
        ask(e, &signer, &key(who), "site-names", say.to_string(), Some((&st, count)), &w.fleet).map(|a| serde_json::from_str(&a).unwrap())
    };
    let own = |owner_only| Some(commonty_control_worker::doors::Sites { domain: "commonty.org".into(), zone: "z".into(), owner_only, ..Default::default() });
    assert!(asks(&mut engine, 2, "blog--david").unwrap_err().contains("no-names"), "off unless the deployment says so");
    engine.sites_under = own(false);
    assert!(asks(&mut engine, 2, "blog--david").unwrap_err().contains("no-names"));
    engine.sites_under = own(true);
    // ravi is a member, and signs for his own name
    assert!(asks(&mut engine, 4, "blog--ravi").unwrap_err().contains("owner-only"));
    assert!(asks(&mut engine, 77, "blog--david").is_err(), "no member's device");
    assert!(asks(&mut engine, 2, "blog--ravi").unwrap_err().contains("bad-site"));
    assert!(engine.doors.is_empty());
    assert_eq!(asks(&mut engine, 2, "blog--david").unwrap(), json!({ "blog--david": { "works": false, "why": "" } }));
    let kept: Engine = serde_json::from_str(&serde_json::to_string(&engine).unwrap()).unwrap();
    assert_eq!(kept.doors, engine.doors);
    // nor does another member bring a domain of their own meanwhile
    engine.sites_under.as_mut().unwrap().own = Some(commonty_control_worker::domains::Limits { fleet: 100, per_member: 3 });
    let wish = json!({ "domain": "example.com", "site": "blog--ravi" });
    let said = ask(&mut engine, &signer, &key(4), "site-domain-add", wish.to_string(), Some((&st, count)), &w.fleet);
    assert!(said.unwrap_err().contains("owner-only"));
}
