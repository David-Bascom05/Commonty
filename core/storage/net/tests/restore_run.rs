//! The scheduled restore test from end to end (docs/design/storage.md, Testing
//! a restore): the command the workflow runs, given a recovery key and
//! fleet.json's words and nothing else, against the repository's own stand-ins:
//! the users Worker's code (`local::serve`), the storage Worker's under node
//! (workers/storage/serve.mjs) and real box servers behind its relay.
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_core::signin::{Change, Step, Way, DEVICE};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::declared::NAMESPACE;
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::{request, root_bytes, signed_bytes, way_bytes, Act, Sig, Signed, SSH_NAMESPACE};
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage_net::arbiter::Worker;
use commonty_storage_net::config::place_id;
use commonty_storage_net::listed::Listed;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::relay;
use commonty_storage_net::wire::{hex, now};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use ssh_key::{HashAlg, LineEnding, PrivateKey, SshSig};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

const FLEET: u8 = 200;
const OWNER: u8 = 1;
const TEST: u8 = 2;
const NAMES: u8 = 3;
const WORKER: u8 = 4;
const BOX: u8 = 10;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}
fn public(i: u8) -> [u8; 32] {
    key(i).verifying_key().to_bytes()
}
fn release_key() -> PrivateKey {
    PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}
fn post(url: &str, body: &Value) -> Value {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let mut r = agent.post(url).header("content-type", "application/json").send(body.to_string().as_bytes()).unwrap();
    let text = r.body_mut().read_to_string().unwrap();
    assert_eq!(r.status().as_u16(), 200, "{url}: {text}");
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

// The users service: the fleet's owner, and `test` signed up as the declared
// test account
struct Users(String);

impl Users {
    fn start(owner: &Keys, test: &Keys) -> Users {
        let admin = release_key().public_key().to_openssh().unwrap();
        let mut s = Service::new(public(FLEET), vec![admin]);
        // the names key signs the tables the storage Worker reads
        s.set_mail(Some(MailSide { names: key(NAMES), users: key(NAMES + 50), link_origin: "https://commonty.org".into() }));
        let (at, _) = commonty_accounts_worker::local::serve(s).unwrap();
        let u = Users(format!("http://{at}"));
        let first = Act::Names(Entry { signer: public(FLEET), seq: 1, action: Action::Invite(public(OWNER)), at: 0 });
        let sig = SshSig::sign(&release_key(), SSH_NAMESPACE, HashAlg::Sha512, &signed_bytes(&public(FLEET), &first, &public(FLEET))).unwrap();
        u.one(request(&first, &public(FLEET), &Sig::Ssh(sig.to_pem(LineEnding::LF).unwrap())));
        u.sign_up(OWNER, "david", owner);
        let file = json!({ "fleet": hex(&public(FLEET)), "serial": 1,
            "accounts": [{ "kind": "test", "name": "test-account", "account": hex(&public(TEST)), "storage": 1000 }] });
        let file = serde_json::to_string_pretty(&file).unwrap() + "\n";
        let sig = SshSig::sign(&release_key(), NAMESPACE, HashAlg::Sha512, file.as_bytes()).unwrap();
        u.one(Signed {
            action: "declare".into(),
            signer: hex(&public(FLEET)),
            seq: 1,
            ssh: Some(sig.to_pem(LineEnding::LF).unwrap()),
            declaration: Some(file),
            ..Default::default()
        });
        u.sign_up(TEST, "test-account", test);
        u
    }

    fn one(&self, s: Signed) {
        post(&format!("{}/v1/{}", self.0, s.action), &serde_json::to_value(s).unwrap());
    }

    fn sign_up(&self, who: u8, name: &str, root: &Keys) {
        let (fleet, me) = (public(FLEET), public(who));
        let signed = |act: &Act| request(act, &me, &Sig::Ed(key(who).sign(&signed_bytes(&fleet, act, &me)).to_bytes()));
        self.one(signed(&Act::Names(Entry { signer: me, seq: 1, action: Action::Claim(Name::new(name.as_bytes()).unwrap()), at: 0 })));
        let device = who + 100;
        let way = Way { key: public(device), kind: DEVICE };
        let change = Change::Register(root.owner(), way);
        let mut s = signed(&Act::SignIn(Step { account: me, by: me, seq: 1, change, proven: true, at: 0 }));
        s.proof = Some(hex(&key(device).sign(&way_bytes(&fleet, &me, &way)).to_bytes()));
        s.root_proof = Some(hex(&root.sign(&root_bytes(&fleet, &me, &root.owner()))));
        self.one(s);
    }
}

// The storage Worker under node
struct Storage {
    child: Child,
    url: String,
}

impl Drop for Storage {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn tpm(i: u8) -> p256::ecdsa::SigningKey {
    p256::ecdsa::SigningKey::from_slice(&[i; 32]).unwrap()
}

impl Storage {
    fn start(owner: &Keys, users: &Users, boxes: usize) -> Storage {
        use base64::Engine;
        use p256::pkcs8::EncodePublicKey;
        let spki = |i| base64::engine::general_purpose::STANDARD.encode(tpm(i).verifying_key().to_public_key_der().unwrap().as_bytes());
        let named: serde_json::Map<String, Value> = (0..boxes).map(|i| (format!("box{i}"), json!({ "tpm": spki(BOX + i as u8) }))).collect();
        let mut child = Command::new(std::env::var_os("NODE").unwrap_or_else(|| "node".into()))
            .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../workers/storage/serve.mjs"))
            .envs([
                ("OWNER", hex(&owner.owner())),
                ("BOXES", Value::Object(named).to_string()),
                ("WORKER_SEED", hex(&key(WORKER).to_bytes())),
                ("WORKER_KEY", hex(&public(WORKER))),
                ("USERS_URL", users.0.clone()),
                ("NAMES_KEY", hex(&public(NAMES))),
                ("RELAY_SCALE", "1000".into()),
                ("PORT", "0".into()),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("node runs workers/storage/serve.mjs");
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let port: u16 = lines.next().and_then(|l| l.ok()?.strip_prefix("listening ")?.parse().ok()).expect("the storage Worker did not start");
        std::thread::spawn(move || lines.for_each(drop));
        Storage { child, url: format!("http://127.0.0.1:{port}") }
    }

    // frames its relay carried so far
    fn relayed(&self) -> u64 {
        let mut r = ureq::get(&format!("{}/test/relayed", self.url)).call().unwrap();
        let by: BTreeMap<String, u64> = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
        by.values().sum()
    }
}

struct World {
    dir: TempDir,
    owner: Keys,
    keys: Keys,
    disks: Vec<Arc<DirStore>>,
    users: Users,
    storage: Storage,
    // each box's leg to the relay
    legs: Vec<tokio::task::JoinHandle<()>>,
    // box 0's catalogs as they were before the last save
    older: BTreeMap<PathBuf, Vec<u8>>,
    client: Client,
    _rt: tokio::runtime::Runtime,
}

const FILES: [&str; 3] = ["private-letters/a.txt", "big-private.bin", "private-empty"];

impl World {
    // three boxes that only the storage Worker's relay reaches, and the test
    // account's one device with three files sent, one of them saved twice
    fn new() -> World {
        let dir = TempDir::new().unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let (owner, keys) = (Keys::generate().unwrap(), Keys::generate().unwrap());
        let users = Users::start(&owner, &keys);
        let storage = Storage::start(&owner, &users, 3);
        let listed = Arc::new(Listed::default());
        let (mut disks, mut servers) = (vec![], vec![]);
        for i in 0..3u8 {
            use p256::ecdsa::signature::Signer;
            use base64::Engine;
            let me = key(BOX + i);
            let name = format!("box{i}");
            let sig: p256::ecdsa::Signature = tpm(BOX + i).sign(&commonty_storage_net::tpm::message(&name, &me.verifying_key().to_bytes(), 100));
            let sig = base64::engine::general_purpose::STANDARD.encode(sig.to_der().as_bytes());
            let own = Worker::new(&storage.url, Arc::new(me.clone())).bind(&name, 100, &sig, &[], None).unwrap();
            let disk = Arc::new(DirStore::create(&dir.path().join(&name)).unwrap());
            let server = PieceServer::new(disk.clone(), me.clone(), &[owner.owner(), keys.owner()], &[], &[public(WORKER)], 1 << 30);
            servers.push((Arc::new(server.with_listed(listed.clone())), me, own));
            disks.push(disk);
        }
        listed.replace(commonty_storage_net::arbiter::fleet_boxes(&storage.url, &public(WORKER)).unwrap());
        assert_eq!(listed.boxes().len(), 3);
        let mut legs = vec![];
        for (server, me, own) in servers {
            listed.take_own(own);
            // a box takes nothing signed in the second it started
            server.restarted_at(now() - 1);
            legs.push(rt.spawn(relay(server, me, storage.url.clone())));
        }
        let mut c = Client::create(&dir.path().join("laptop"), "laptop", Keys::from_master(*keys.master())).unwrap();
        for (i, d) in disks.iter().enumerate() {
            c.attach(World::place(i), &format!("r{i}"), &format!("h{i}"), &format!("box{i}"), Arc::new(Scoped::new(d.clone(), &keys.owner())));
        }
        c.put(FILES[0], b"first").unwrap();
        c.put(FILES[1], &(0..3_000_000u32).flat_map(|i| (i.wrapping_mul(2_654_435_761)).to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        c.put(FILES[2], b"").unwrap();
        c.flush().unwrap();
        c.sync().unwrap();
        let mut older = BTreeMap::new();
        files(&disks[0].root().join(owner_prefix(&keys.owner())).join("index"), &mut older);
        c.put(FILES[0], b"second").unwrap();
        c.flush().unwrap();
        c.sync().unwrap();
        World { dir, owner, keys, disks, users, storage, legs, older, client: c, _rt: rt }
    }

    fn place(i: usize) -> u64 {
        place_id(&public(BOX + i as u8))
    }

    fn space(&self, i: usize) -> PathBuf {
        self.disks[i].root().join(owner_prefix(&self.keys.owner()))
    }

    // the pieces box `i` holds
    fn pieces(&self, i: usize) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut all = BTreeMap::new();
        files(&self.space(i).join("pieces"), &mut all);
        all
    }

    // the run fails, and names this one fault
    fn found(&self, fault: &str, result: &str) {
        let (good, said) = self.run(&self.keys.recovery_key());
        assert!(!good && said.contains(result) && said.contains(fault), "{fault}, {result}:\n{said}");
        assert_eq!(said.matches("FAULT").count(), 1, "{said}");
    }

    // every box connected, as it is some seconds after it starts
    fn connected(&self) {
        for i in 0..3 {
            let box_ = commonty_storage_net::remote::RemoteStore::new(
                public(BOX + i),
                Arc::new(self.keys.signer().clone()),
                vec![commonty_storage_net::remote::Route::Relay(self.storage.url.clone())],
            );
            let mut tries = 0;
            while let Err(e) = box_.call(commonty_storage_net::wire::Op::Disks, "", 0, 0, vec![]) {
                tries += 1;
                assert!(tries < 100, "box {i} is not connected: {e}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    // What a test changes on a disk behind its box's back, the box's list of
    // names has once its walk comes by: some steps of it at each listing
    fn noticed(&self) {
        let space = format!("{}/", owner_prefix(&self.keys.owner()).trim_end_matches('/'));
        for d in &self.disks {
            let there = d.list(&space).unwrap();
            let listed = || {
                let mut all: Vec<String> = Vec::new();
                loop {
                    let page = d.list_page(&space, all.last().map_or("", |n| n), 1024)?;
                    if page.is_empty() {
                        return std::io::Result::Ok(all);
                    }
                    all.extend(page);
                }
            };
            let from = std::time::Instant::now();
            while !listed().is_ok_and(|l| l == there) {
                assert!(from.elapsed() < Duration::from_secs(20), "a box does not list what is on its disk");
            }
        }
    }

    // the command as the workflow runs it: (whether it passed, its output)
    fn run(&self, key: &str) -> (bool, String) {
        self.noticed();
        let fleet = self.dir.path().join("fleet.json");
        let text = json!({ "storageUrl": self.storage.url, "storageWorkerKey": hex(&public(WORKER)), "usersUrl": self.users.0,
            "usersOwner": hex(&public(FLEET)), "adminKeys": [release_key().public_key().to_openssh().unwrap()] });
        std::fs::write(&fleet, text.to_string()).unwrap();
        // an empty machine: a home of its own, with nothing in it
        let home = TempDir::new().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_commonty-storage"))
            .arg("restore-test")
            .arg(&fleet)
            .env("HOME", home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(format!("{key}\n").as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0, "it leaves nothing on the machine");
        // the log is public
        let private = [key.to_string(), hex(&self.keys.owner()), "private".into(), "laptop".into(), "box0".into(), "127.0.0.1".into(), hex(&public(BOX))];
        for p in private.iter().filter(|p| !p.is_empty()) {
            assert!(!said.contains(p.as_str()), "the log says {p}:\n{said}");
        }
        (out.status.success(), said)
    }
}

fn files(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_type().unwrap().is_dir() {
            files(&e.path(), out);
        } else {
            out.insert(e.path(), std::fs::read(e.path()).unwrap());
        }
    }
}

#[test]
fn the_scheduled_run_brings_a_sound_test_account_back_and_no_other() {
    let w = World::new();
    w.connected();
    let on_disks = || {
        let mut all = BTreeMap::new();
        (0..3).for_each(|i| files(&w.space(i), &mut all));
        all
    };
    let (before, sent) = (on_disks(), w.storage.relayed());
    let (good, said) = w.run(&w.keys.recovery_key());
    assert!(good, "{said}");
    assert!(said.contains("GOOD: 3 of 3 files came back as recorded, 12000006 bytes"), "{said}");
    assert!(said.contains("older versions: 1 of 1"), "{said}");
    assert_eq!(on_disks(), before, "it changes nothing on a box");
    // what it costs through Cloudflare's relay when no box is reached another way
    let cost = w.storage.relayed() - sent;
    println!("{cost} relay requests");
    assert!((10..80).contains(&cost), "{cost}");

    // the owner's own key: a member's, not the test account's
    let sent = w.storage.relayed();
    let (good, said) = w.run(&w.owner.recovery_key());
    assert!(!good && said.contains("NOT TESTED: the key is not a test account's"), "{said}");
    // no one's
    let (good, said) = w.run(&Keys::generate().unwrap().recovery_key());
    assert!(!good && said.contains("NOT TESTED: wrong key"), "{said}");
    // no key at all
    let (good, said) = w.run("");
    assert!(!good && said.contains("NOT TESTED: what was given is not a recovery key"), "{said}");
    assert_eq!(w.storage.relayed(), sent, "no box was asked for any of them");
}

// "GOOD" never says more than it proved: what is not whole on the boxes yet
// is said beside it
#[test]
fn a_file_still_being_sent_is_said_beside_the_good_result() {
    let w = World::new();
    w.connected();
    let mut cat = (*w.client.cat).clone();
    let of = cat.index.versions.iter().filter(|v| v.path == FILES[0].as_bytes()).max_by_key(|v| v.id.seq).unwrap().content;
    let bundle = cat.chunks.get(&cat.manifests.get(&of).unwrap()[0].id).unwrap().bundle;
    cat.chunks.retain(|_, l| l.bundle != bundle);
    cat.bundles.remove(&bundle);
    cat.snapshot += 1;
    let name = format!("index/{:016x}", cat.device);
    let sealed = commonty_storage::crypto::seal(&w.client.ring().current().1.index, name.as_bytes(), &cat.encode(true)).unwrap();
    for i in 0..3 {
        let space = Scoped::new(w.disks[i].clone(), &w.keys.owner());
        space.list("index/").unwrap().iter().for_each(|n| space.delete(n).unwrap());
        space.put(&name, &sealed).unwrap();
    }
    let (good, said) = w.run(&w.keys.recovery_key());
    assert!(good && said.contains("GOOD: 2 of 3 files"), "{said}");
    assert!(said.contains("not proved: 1 files or older versions not whole on the boxes"), "{said}");
}

// Each fault put in, found and named by the command the workflow runs, and
// gone from the next run once it is put right
#[test]
fn the_scheduled_run_fails_for_each_fault_and_names_it() {
    let w = World::new();
    w.connected();
    // the boxes in the order the run numbers them
    let mut order: Vec<usize> = (0..3).collect();
    order.sort_by_key(|i| World::place(*i));
    let number = |i: usize| format!("disk {} of 3", order.iter().position(|o| *o == i).unwrap() + 1);

    // a missing piece, and an altered one
    let (path, held) = w.pieces(1).into_iter().next().expect("box 1 holds a piece");
    std::fs::remove_file(&path).unwrap();
    w.found(&format!("FAULT {}: 1 pieces missing", number(1)), "WEAKENED: 3 of 3 files");
    let mut altered = held.clone();
    *altered.last_mut().unwrap() ^= 1;
    std::fs::write(&path, &altered).unwrap();
    w.found(&format!("FAULT {}: 1 pieces altered", number(1)), "WEAKENED: 3 of 3 files");
    std::fs::write(&path, &held).unwrap();

    // an old catalog, with its own mark
    let mut newest = BTreeMap::new();
    files(&w.space(0).join("index"), &mut newest);
    assert_ne!(newest, w.older);
    let put = |out: &BTreeMap<PathBuf, Vec<u8>>, back: &BTreeMap<PathBuf, Vec<u8>>| {
        out.keys().for_each(|p| std::fs::remove_file(p).unwrap());
        back.iter().for_each(|(p, b)| std::fs::write(p, b).unwrap());
    };
    put(&newest, &w.older);
    w.found(&format!("FAULT {}: an old catalog of device 1", number(0)), "WEAKENED: 3 of 3 files");
    put(&w.older, &newest);

    // a wrong key
    let (good, said) = w.run(&Keys::generate().unwrap().recovery_key());
    assert!(!good && said.contains("NOT TESTED: wrong key"), "{said}");

    // all put right: good again
    let (good, said) = w.run(&w.keys.recovery_key());
    assert!(good && !said.contains("FAULT"), "{said}");

    // a box that does not answer
    w.legs[2].abort();
    std::thread::sleep(Duration::from_millis(300));
    w.found(&format!("FAULT {} does not answer", number(2)), "WEAKENED: 3 of 3 files");

    // more gone than the spares make good: the files are lost, and it says so
    for (path, _) in w.pieces(0) {
        std::fs::remove_file(path).unwrap();
    }
    let (good, said) = w.run(&w.keys.recovery_key());
    assert!(!good && said.contains("FAILED: 1 of 3 files") && said.contains("did not come back as recorded: 3"), "{said}");
}
