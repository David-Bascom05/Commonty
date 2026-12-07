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
    let (code, _) = r.code_for(&hexkey(b), "home-r", now(), &[b; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(b)), &w.ravi, &key(4), count);
    let claim = Claim {
        code,
        box_key: hexkey(b),
        owner_key: hexkey(60 + b),
        sealed: ownership::seal(&record, &[public]).unwrap(),
        record,
    };
    r.claim(&claim, &Speaker::public(&key(4)), &st, count, &w.fleet, now(), &tagger(signer)).unwrap();
    claim
}

#[test]
fn codes_are_shared_out_by_source() {
    let mut r = Registry::default();
    let t = now();
    let mut codes = Vec::new();
    for i in 0..CODES_PER_HOME as u8 {
        codes.push(r.code_for(&hexkey(100 + i), "busy", t, &[i; 8]).unwrap().0);
    }
    // a source past its share is refused; nobody's code is taken for it
    assert!(r.code_for(&hexkey(120), "busy", t, &[20; 8]).is_err());
    assert!(codes.iter().all(|c| r.codes.contains_key(c)));
    // another source is not held up by it
    assert!(r.code_for(&hexkey(121), "quiet", t, &[21; 8]).is_ok());
    // no source seen: no code
    assert!(r.code_for(&hexkey(122), "", t, &[22; 8]).is_err());
    // codes expire, and the source may ask again
    assert!(r.code_for(&hexkey(120), "busy", t + fleet::CODE_SECONDS + 1, &[23; 8]).is_ok());
}

#[test]
fn a_full_table_gives_way_only_from_a_source_holding_more() {
    let mut r = Registry::default();
    let t = now();
    let mut n = 0u16;
    let mut ask = |r: &mut Registry, home: &str| {
        n += 1;
        let k = hex::encode(Speaker::public(&SigningKey::from_bytes(&{ let mut s = [7u8; 32]; s[..2].copy_from_slice(&n.to_be_bytes()); s })));
        r.code_for(&k, home, t, &n.to_be_bytes())
    };
    // fill the table with sources each at their share
    while r.codes.len() < fleet::CODES_MAX {
        let home = format!("h{}", r.codes.len() / CODES_PER_HOME);
        ask(&mut r, &home).unwrap();
    }
    // a new source holds fewer: the busiest source gives up its oldest code
    assert!(ask(&mut r, "new").is_ok());
    assert_eq!(r.codes.len(), fleet::CODES_MAX);
    // a source holding as many as every other is refused, nobody evicted
    let full = format!("h{}", 1);
    while r.codes.values().filter(|c| c.home == full).count() < CODES_PER_HOME {
        ask(&mut r, &full).unwrap();
    }
    let before = r.codes.clone();
    assert!(ask(&mut r, &full).is_err());
    assert_eq!(r.codes.len(), before.len());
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
    let (code, _) = r.code_for(&hexkey(51), "home-r", now(), &[51; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(51)), &w.ravi, &key(4), count);
    let decoy = ownership::sign_record(&w.fleet, &Speaker::public(&key(51)), &w.david, &key(2), count);
    let bad = Claim { code, box_key: hexkey(51), owner_key: hexkey(111), sealed: ownership::seal(&decoy, &[public]).unwrap(), record };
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
    engine.accounts_changed(&st, count, now(), now() + 600, &signer).unwrap();
    assert_eq!(engine.fleet.boxes[&hexkey(50)].lifecycle, Lifecycle::Active, "not banned yet");
    // the stored tag alone says nothing: only the controller's key makes it,
    // and one owner's two boxes carry unrelated tags
    let other = key(251);
    assert_ne!(tagger(&other).tag(&hexkey(50), &w.ravi), engine.fleet.boxes[&hexkey(50)].owner_tag);
    assert_ne!(engine.fleet.boxes[&hexkey(50)].owner_tag, engine.fleet.boxes[&hexkey(52)].owner_tag);
    w.u.ban_member(&w.david, &key(2), &w.ravi).unwrap();
    let st = w.u.state().unwrap();
    let count = w.u.records().len() as u64;
    engine.accounts_changed(&st, count, now(), now() + 600, &signer).unwrap();
    for b in [50, 52] {
        assert_eq!(engine.fleet.boxes[&hexkey(b)].lifecycle, Lifecycle::Removed);
        assert!(!engine.fleet.participating(&hexkey(b)));
    }
    // a ban is handled once: later log advances do not look at it again
    assert!(engine.fleet.banned_seen.contains_key(&hex::encode(w.ravi)));
    assert!(engine.fleet.drop_banned(&st, count, now(), &tagger(&signer)).is_empty());
    // and the banned member adds no box again
    let public = *w.admin_secret.public_key().as_bytes();
    let (code, _) = engine.fleet.code_for(&hexkey(53), "home-r", now(), &[53; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(53)), &w.ravi, &key(4), count);
    let claim = Claim { code, box_key: hexkey(53), owner_key: hexkey(113), sealed: ownership::seal(&record, &[public]).unwrap(), record };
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
    let (code, _) = r.code_for(&hexkey(140), "home-s", now(), &[140; 8]).unwrap();
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(140)), &w.ravi, &key(4), count);
    let claim = Claim { code, box_key: hexkey(140), owner_key: hexkey(141), sealed: ownership::seal(&record, &[public]).unwrap(), record };
    assert!(r.claim(&claim, &Speaker::public(&key(4)), &st, count, &w.fleet, now(), &tagger(&signer)).is_err());
}
