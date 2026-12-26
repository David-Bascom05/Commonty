// The controller's requests take a person's device through one check
// (authority.rs): each operation in each state of a device, and jobs already
// running go on as before. While a device's removal waits it sees what the
// account has and stops it, and nothing else (authority.rs, stays_open).
use commonty_accounts::transport::Local;
use commonty_accounts::{ownership, Speaker, Users};
use commonty_accounts_core::{log::{Action, Entry}, policy::Purpose, signin::DEVICE};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_control_worker::{
    admin::refusal,
    authority::{self, Challenge, ClientRequest, REMOVING},
    engine::{tagger, Config, Engine},
    fleet::Claim,
    owner::{proof_bytes, Proof, Proven},
    protocol::{Observed, ResourceRequest},
    scheduler::{Lifecycle, Node},
};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

const ENGINE: &str = include_str!("../src/engine.rs");
const GLUE: &str = include_str!("../src/glue.rs");

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}
fn hexkey(i: u8) -> String {
    hex::encode(Speaker::public(&key(i)))
}
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

// david's recovery key, his first device and his second
const ROOT: u8 = 5;
const FIRST: u8 = 2;
const SECOND: u8 = 12;
const THIRD: u8 = 13;
const SIGNER: u8 = 250;
const COMPUTER: &str = "0123456789abcdef";
const GAME: &str = "1123456789abcdef";

// Every operation of the controller and its place: open to a device whose
// removal waits, open for these words only, or closed. A new one is placed
// here and in authority.rs.
enum Place {
    Open,
    Only(&'static [&'static str]),
    Closed,
}
use Place::{Closed, Only, Open};
const PLACES: &[(&str, Place)] = &[
    ("computers", Open), ("games", Open), ("image-builds", Open), ("runner-owner", Open), ("git-placement", Open),
    ("ticket-pending", Open), ("pin-unowned", Open), ("box-status", Open), ("job-status", Open), ("job-placed", Open),
    ("inspect", Open), ("inspect-effect", Open), ("target", Open), ("job-stop", Open), ("cancel", Open), ("site-domains", Open),
    ("computer-change", Only(&["stop"])), ("game-change", Only(&["stop"])), ("box-owner", Only(&["pause"])),
    ("computer-create", Closed), ("game-create", Closed), ("game-chip-in", Closed), ("job-send", Closed), ("job-public", Closed),
    ("box-seal", Closed), ("pair-lookup", Closed), ("pair-claim", Closed), ("pin-claim", Closed), ("ticket-offer", Closed),
    ("ticket-claim", Closed), ("admin-key", Closed), ("admin-boxes", Closed), ("admin", Closed), ("entitlement", Closed),
    ("entitlement-revoke", Closed), ("allowance", Closed), ("submit", Closed), ("renew", Closed), ("start", Closed),
    ("prepare", Closed), ("commit", Closed), ("approve", Closed), ("site-names", Closed), ("site-domain-add", Closed), ("site-domain-remove", Closed),
    // a box's own
    ("pair-code", Closed), ("net-placements", Closed), ("compute-orders", Closed), ("pair-status", Closed), ("ci-transport", Closed),
    ("job-take", Closed), ("job-report", Closed), ("resource-release", Closed),
];
// what the changes may say
const WORDS: &[&str] = &["start", "stop", "restart", "rebuild", "resize", "delete", "restore", "purge", "pause", "resume", "retire", "", "Stop", "stop "];

struct World {
    u: Users,
    fleet: [u8; 32],
    david: [u8; 32],
    engine: Engine,
}

impl World {
    // david's first device and a second one it approved, on boxes that host
    // computers and games
    fn new() -> World {
        let fleet = Speaker::public(&key(200));
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let admins = vec![admin.public_key().to_openssh().unwrap()];
        let local = Local::new(Worker::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = now();
        let u = Users::new(Box::new(local), fleet, admins);
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
        let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
        let david = u.sign_up(&key(1), "david", &key(ROOT), &key(FIRST), None).unwrap();
        u.add_way(&david, &key(FIRST), &key(SECOND), DEVICE, None).unwrap();
        let mut engine = Engine::new(1, now()).unwrap();
        let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
        engine.state.nodes.insert(3, Node {
            id: 3, epoch: 1, key: hexkey(63), name: "home3".into(), endpoint: None, origins: Default::default(),
            legacy_home: Default::default(), architecture: "x86_64".into(),
            capabilities: vec!["compute".into(), "compute-cpu:16000".into(), "compute-memory:65536".into()],
            capacity: none(), headroom: none(), installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1,
            lifecycle: Lifecycle::Active, sequence: 0, seen: now(), admission_backoff: 0,
            observed: Observed { kvm: true, compute_images: vec!["games".into(), "nixos".into()], ..Default::default() }, report_minute: 0, reports: 0,
        });
        engine.pinned.insert(hexkey(63));
        World { u, fleet, david, engine }
    }

    // the second device's state changed, and the log the controller reads next
    fn change(&mut self) {
        self.change_by(FIRST);
    }
    fn change_by(&mut self, by: u8) {
        self.change_of(by, SECOND);
    }
    fn change_of(&mut self, by: u8, whom: u8) {
        self.u.remove_way(&self.david, &key(by), &Speaker::public(&key(whom))).unwrap();
        let st = self.u.state().unwrap();
        let w = st.signin.accounts.iter().find(|w| w.account == self.david).unwrap();
        assert!(w.ways.iter().any(|x| x.key == Speaker::public(&key(whom))), "in the list");
        let count = self.u.records().len() as u64;
        self.engine.accounts_changed(&hex::encode(self.fleet), &st, count, now(), now() + 600, &key(SIGNER)).unwrap();
    }

    fn call(&mut self, by: u8, op: &str, payload: &dyn Fn(&str) -> String) -> Result<String, String> {
        let st = self.u.state().unwrap();
        let count = self.u.records().len() as u64;
        let config = Config { fleet: hex::encode(self.fleet), controller: hexkey(SIGNER), epoch: 1 };
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // each from its own network, which holds only so many challenges
        let home = format!("home-{n}");
        let mut nonce = [0u8; 32];
        nonce[..8].copy_from_slice(&n.to_be_bytes());
        let sign = |nonce: String, op: &str, payload: String| {
            let mut r = ClientRequest { subject: hexkey(by), nonce, expires: now() + 30, operation: op.into(), payload, signature: String::new() };
            r.signature = hex::encode(Speaker::sign(&key(by), &r.bytes(&config.fleet).unwrap()));
            r
        };
        let r = sign(hex::encode(nonce), "challenge", "null".into());
        let c: Challenge = serde_json::from_str(&self.engine.client(&config, &r, Some((&st, count)), &home, now(), &key(SIGNER))?.payload).unwrap();
        let r = sign(c.nonce.clone(), op, payload(&c.nonce));
        Ok(self.engine.client(&config, &r, Some((&st, count)), &home, now(), &key(SIGNER))?.payload)
    }
    fn ask(&mut self, by: u8, op: &str, payload: Value) -> Result<String, String> {
        self.call(by, op, &|_| payload.to_string())
    }
    // a computer and a game server of david's
    fn make(&mut self, by: u8) {
        let ssh = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri";
        self.ask(by, "computer-create", json!({ "id": COMPUTER, "name": "dev", "os": "nixos", "cpuMillis": 1000, "memory": 1u64 << 30,
            "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "any", "user": "dana", "sshKeys": [ssh] })).unwrap();
        self.ask(by, "game-create", json!({ "id": GAME, "name": "craft", "game": "minecraft-vanilla", "cpuMillis": 1000,
            "memory": 1u64 << 30, "disk": 16u64 << 30, "where": "any", "sshKeys": [ssh] })).unwrap();
    }
    fn running(&self) -> Vec<bool> {
        [COMPUTER, GAME].map(|id| self.engine.compute.kept[id].running).to_vec()
    }
    // `device` sees what there is, stops it, and does nothing else
    fn sees_and_stops(&mut self, device: u8) {
        for op in ["computers", "games", "git-placement", "ticket-pending", "image-builds"] {
            self.ask(device, op, Value::Null).unwrap_or_else(|e| panic!("{op}: {e}"));
        }
        for (op, id) in [("computer-change", COMPUTER), ("game-change", GAME)] {
            for what in ["start", "restart", "rebuild", "delete", "restore", "purge"] {
                checked(self.ask(device, op, json!({ "id": id, "do": what })), what);
            }
            self.ask(device, op, json!({ "id": id, "do": "stop" })).unwrap_or_else(|e| panic!("{op}: {e}"));
        }
        checked(self.ask(device, "game-change", json!({ "id": GAME, "do": "resize", "cpuMillis": 2000, "memory": 2u64 << 30, "disk": 16u64 << 30 })), "a resize");
        assert_eq!(self.running(), [false, false]);
    }
    // an owner request for box 80, by the key made for it, proved by `device`
    fn own(&mut self, device: u8, op: &str, body: Value) -> Result<String, String> {
        let (fleet, account) = (hex::encode(self.fleet), hex::encode(self.david));
        self.call(140, op, &|nonce| {
            let m = proof_bytes(&fleet, &hexkey(80), &hexkey(140), &account, nonce);
            let proof = Proof { account: account.clone(), device: hexkey(device), signature: hex::encode(Speaker::sign(&key(device), &m)) };
            serde_json::to_string(&Proven { proof, body: body.to_string() }).unwrap()
        })
    }
    fn claim(&mut self, device: u8, b: u8) -> Result<(), String> {
        let st = self.u.state().unwrap();
        let count = self.u.records().len() as u64;
        let public = *crypto_box::SecretKey::from([9; 32]).public_key().as_bytes();
        let ak = ownership::sign_admin_key(&self.fleet, &self.david, &key(FIRST), &public, 1);
        if self.engine.fleet.admin_keys.is_empty() {
            self.engine.fleet.publish_admin_key(&ak, &st, &self.fleet).unwrap();
        }
        let (code, _) = self.engine.fleet.code_for(&hexkey(b), &format!("src-{b}"), &format!("net-{b}"), now(), &[b; 8]).unwrap();
        let record = ownership::sign_record(&self.fleet, &Speaker::public(&key(b)), &self.david, &key(device), count);
        let claim = Claim { code, box_key: hexkey(b), owner_key: hexkey(b + 60), sealed: ownership::seal(&record, &[public]).unwrap(), record, to_box: None };
        self.engine.fleet.claim(&claim, &Speaker::public(&key(device)), &st, count, &self.fleet, now(), &tagger(&key(SIGNER)))
    }
}

fn checked(r: Result<String, String>, what: &str) {
    let e = r.expect_err(what);
    assert_eq!(refusal(&e), Some((403, format!("being-removed: {REMOVING}").as_str())), "{what}: {e}");
}

// every operation `Engine::client` takes, as its source lists them
fn operations() -> Vec<String> {
    let ops: Vec<String> = ENGINE.split_once("match req.operation.as_str() {").unwrap().1.lines()
        .take_while(|l| !l.contains("unsupported client operation"))
        .filter(|l| l.starts_with("                    \"") && l.contains("=> {"))
        .flat_map(|l| l.split("=>").next().unwrap().split('|').map(|o| o.trim().trim_matches('"').to_string()).collect::<Vec<_>>())
        .collect();
    assert!(ops.len() > 40 && ops.iter().any(|o| o == "computers") && ops.iter().any(|o| o == "cancel"), "{ops:?}");
    ops
}

// Each operation is placed, and the source has no other
#[test]
fn every_operation_has_its_place() {
    let ops = operations();
    for op in &ops {
        assert_eq!(PLACES.iter().filter(|(p, _)| p == op).count(), 1, "{op}: place it here and in authority::stays_open");
    }
    for (op, place) in PLACES {
        assert!(ops.iter().any(|o| o == op), "{op} is no operation");
        for word in WORDS {
            let said = match *op {
                "box-owner" => json!({ "proof": {}, "body": json!({ "box_key": "", "change": word }).to_string() }),
                _ => json!({ "id": COMPUTER, "do": word, "change": word }),
            };
            let open = match place {
                Open => true,
                Only(words) => words.contains(word),
                Closed => false,
            };
            assert_eq!(authority::stays_open(op, &said.to_string()), open, "{op} {word:?}");
        }
        assert_eq!(authority::stays_open(op, "null"), matches!(place, Open), "{op} with nothing said");
        assert_eq!(authority::stays_open(op, "{"), matches!(place, Open), "{op} that does not read");
    }
    for op in ["", "Computers", "computers ", "new-one", "oidc-begin", "challenge"] {
        assert!(!authority::stays_open(op, r#"{"do":"stop"}"#), "{op}");
    }
    assert!(authority::stays_open("oidc-end", ""), "an end to a job's grant (glue.rs)");
}

// what `device` is told of each operation, by its place
fn each_by_its_place(w: &mut World, device: u8) {
    for (op, place) in PLACES {
        let r = w.ask(device, op, Value::Null);
        match place {
            Open => assert!(r.as_ref().err().is_none_or(|e| !e.contains("being-removed")), "{op}: {r:?}"),
            _ => checked(r, op),
        }
    }
}

#[test]
fn every_operation_asks_the_check() {
    let mut w = World::new();
    assert!(w.ask(SECOND, "computers", Value::Null).is_ok());
    w.change();
    each_by_its_place(&mut w, SECOND);
    assert!(w.ask(FIRST, "computers", Value::Null).is_ok(), "the first device");
}

// One device asks the removal of the others: each still sees what there is and
// stops it, and begins nothing.
#[test]
fn the_others_see_and_stop() {
    let mut w = World::new();
    w.u.add_way(&w.david, &key(FIRST), &key(THIRD), DEVICE, None).unwrap();
    w.make(FIRST);
    w.change_of(FIRST, SECOND);
    w.change_of(FIRST, THIRD);
    for device in [SECOND, THIRD] {
        w.sees_and_stops(device);
        checked(w.ask(device, "computer-create", Value::Null), "a computer");
        for (op, id) in [("computer-change", COMPUTER), ("game-change", GAME)] {
            w.ask(FIRST, op, json!({ "id": id, "do": "start" })).unwrap();
        }
    }
    assert_eq!(w.running(), [true, true]);
}

// The recovery key calls it off: the device starts again at once.
#[test]
fn called_off_it_starts_again() {
    let mut w = World::new();
    w.make(SECOND);
    w.change();
    w.sees_and_stops(SECOND);
    w.u.cancel_removal(&w.david, &key(ROOT), &Speaker::public(&key(SECOND))).unwrap();
    for (op, id) in [("computer-change", COMPUTER), ("game-change", GAME)] {
        w.ask(SECOND, op, json!({ "id": id, "do": "start" })).unwrap();
    }
    assert_eq!(w.running(), [true, true]);
}

// Disputed by another device it waits for the recovery key: seen and stopped
// meanwhile.
#[test]
fn disputed_it_sees_and_stops() {
    let mut w = World::new();
    w.u.add_way(&w.david, &key(FIRST), &key(THIRD), DEVICE, None).unwrap();
    w.make(SECOND);
    w.change();
    w.u.dispute_removal(&w.david, &key(THIRD), &Speaker::public(&key(SECOND))).unwrap();
    let st = w.u.state().unwrap();
    assert!(st.signin.accounts.iter().any(|a| a.pending.iter().any(|p| p.disputed)));
    w.sees_and_stops(SECOND);
}

// Every operation again, in the state after.
#[test]
fn every_operation_asks_the_check_in_the_state_after() {
    let mut w = World::new();
    w.claim(SECOND, 80).unwrap();
    w.change();
    w.u.remove_way(&w.david, &key(ROOT), &Speaker::public(&key(SECOND))).unwrap();
    let st = w.u.state().unwrap();
    assert!(st.signin.accounts.iter().all(|a| a.pending.is_empty() && a.ways.iter().all(|x| x.key != Speaker::public(&key(SECOND)))));
    let answers = |r: Result<String, String>, what: &str| {
        let e = r.expect_err(what);
        assert_eq!(refusal(&e), Some((403, format!("device-removed: {}", authority::REMOVED).as_str())), "{what}: {e}");
    };
    for op in operations() {
        answers(w.ask(SECOND, &op, Value::Null), &op);
    }
    answers(w.own(SECOND, "box-status", json!(hexkey(80))), "a proof");
    assert!(w.ask(FIRST, "computers", Value::Null).is_ok());
}

// Every operation again, the state changed by the recovery key and back.
#[test]
fn every_operation_asks_the_check_with_the_recovery_key() {
    let mut w = World::new();
    w.change_by(ROOT);
    each_by_its_place(&mut w, SECOND);
    assert!(w.ask(FIRST, "computers", Value::Null).is_ok());
    w.u.contest(&w.david, &key(FIRST)).unwrap();
    assert!(w.ask(SECOND, "computers", Value::Null).is_ok());
}

// Only authority.rs reads the sign-in list, and each operation is asked with
// the log, or is a box's.
#[test]
fn the_check_is_asked_everywhere() {
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
        let f = f.unwrap().path();
        let text = std::fs::read_to_string(&f).unwrap();
        if f.file_name().unwrap() == "authority.rs" {
            continue;
        }
        for (i, l) in text.lines().enumerate() {
            assert!(!["signin::", ".signin", ".ways", "speaker_ok"].iter().any(|t| l.contains(t)), "{}:{}: ask authority::current: {l}", f.display(), i + 1);
        }
        let began = text.matches("authority::began(").count();
        assert_eq!(began, usize::from(f.file_name().unwrap() == "oidc.rs"), "{}: only a running job's grant", f.display());
    }
    let with_log = GLUE.split("let accounts = if matches!(").nth(1).unwrap().split(") {").next().unwrap();
    // asked by boxes for themselves, or not answered without the log
    let others = ["pair-code", "net-placements", "compute-orders", "pair-status", "ci-transport", "job-take", "job-report", "resource-release",
        "entitlement", "entitlement-revoke"];
    for op in operations() {
        assert_ne!(with_log.contains(&format!("\"{op}\"")), others.contains(&op.as_str()), "{op}");
    }
}

#[test]
fn an_owners_command_and_a_new_box_ask_the_check() {
    let mut w = World::new();
    w.claim(SECOND, 80).unwrap();
    w.own(SECOND, "box-status", json!(hexkey(80))).unwrap();
    w.change();
    use commonty_control_worker::fleet::Lifecycle as Box_;
    let lifecycle = |w: &World| w.engine.fleet.boxes[&hexkey(80)].lifecycle;
    let order = |change: &str| json!({ "box_key": hexkey(80), "change": change });
    w.own(SECOND, "box-status", json!(hexkey(80))).unwrap();
    w.own(SECOND, "job-status", json!(hexkey(80))).unwrap();
    checked(w.own(SECOND, "box-owner", order("retire")), "a retiring");
    let record = ownership::sign_record(&w.fleet, &Speaker::public(&key(80)), &w.david, &key(SECOND), w.u.records().len() as u64);
    checked(w.own(SECOND, "box-seal", json!({ "box_key": hexkey(80), "record": record, "to_box": "" })), "a copy");
    let object = json!({ "oid": hex::encode([2u8; 32]), "size": 100 });
    let notice = json!({ "job": hex::encode([1u8; 32]), "box_key": hexkey(80), "space": hex::encode([7u8; 32]), "delivery": object, "source": object });
    serde_json::from_value::<commonty_control_worker::jobs::JobNotice>(notice.clone()).unwrap();
    checked(w.own(SECOND, "job-send", notice), "a job");
    w.own(SECOND, "job-stop", json!([hexkey(80), "none"])).map(|_| ()).or_else(|e| if e.contains("being-removed") { Err(e) } else { Ok(()) }).unwrap();
    assert_eq!(lifecycle(&w), Box_::Active);
    w.own(SECOND, "box-owner", order("pause")).unwrap();
    assert_eq!(lifecycle(&w), Box_::Paused);
    checked(w.own(SECOND, "box-owner", order("resume")), "a resuming");
    assert_eq!(lifecycle(&w), Box_::Paused);
    w.own(FIRST, "box-owner", order("resume")).unwrap();
    assert_eq!(lifecycle(&w), Box_::Active);
    assert!(w.claim(SECOND, 81).is_err(), "a new box");
    w.claim(FIRST, 82).unwrap();
}

#[test]
fn computers_and_games_go_on() {
    let mut w = World::new();
    w.make(SECOND);
    let kept = |w: &World| serde_json::to_value(&w.engine.compute.kept).unwrap();
    let orders = |w: &mut World| {
        let v: Value = serde_json::from_str(&w.ask(63, "compute-orders", json!({ "after": 0 })).unwrap()).unwrap();
        v["orders"].as_array().unwrap().iter().map(|o| o["payload"].clone()).collect::<Vec<_>>()
    };
    let (before, sent) = (kept(&w), orders(&mut w));
    assert!(before.as_object().unwrap().values().all(|k| k["running"] == true), "{before}");
    w.change();
    for what in ["delete", "purge", "rebuild"] {
        checked(w.ask(SECOND, "computer-change", json!({ "id": "0123456789abcdef", "do": what })), what);
        checked(w.ask(SECOND, "game-change", json!({ "id": "1123456789abcdef", "do": what })), what);
    }
    w.engine.reconcile(now()).unwrap();
    assert_eq!(kept(&w), before);
    assert_eq!(orders(&mut w), sent, "the orders its box has");
    // the first device's change is taken
    w.ask(FIRST, "computer-change", json!({ "id": "0123456789abcdef", "do": "stop" })).unwrap();
}

#[test]
fn a_running_jobs_grant_goes_on() {
    let mut w = World::new();
    let (account, device) = (hex::encode(w.david), hexkey(SECOND));
    w.change();
    let st = w.u.state().unwrap();
    authority::began(&st, &account, &device, Purpose::JobSubmit, now()).unwrap();
    assert_eq!(authority::member(&st, &account, &device, Purpose::JobSubmit, now()).unwrap_err(), REMOVING);
    assert!(authority::account_of(&st, &Speaker::public(&key(SECOND)), Purpose::ReadExisting, false, now()).is_none());
    // the state after
    w.u.remove_way(&w.david, &key(ROOT), &Speaker::public(&key(SECOND))).unwrap();
    let st = w.u.state().unwrap();
    assert!(authority::began(&st, &account, &device, Purpose::JobSubmit, now()).is_err());
}
