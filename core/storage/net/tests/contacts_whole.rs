//! Recovery contacts from one end to the other: ann's device with its own files
//! keeps a space at three boxes and the users Worker; bob's device asks, waits,
//! and opens it. Real servers and signed frames, the users Worker's own code
//! behind the devices' own client, and stand-in operators for signed time.
use commonty_accounts::contacts::{Put, Who};
use commonty_accounts::transport::{Answer as Reply, Transport};
use commonty_accounts::users::{Speaker, Users};
use commonty_accounts_contacts::deal::{self, Given};
use commonty_accounts_contacts::decide::{Answer, App, Files, Switches, Thing};
use commonty_accounts_contacts::keep::{Now, Own, Signs, Space, Standing, ToBox, Took, Worker};
use commonty_accounts_contacts::space::Of;
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::{Change, Step, Way, DEVICE};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::recovery_contacts::{who, Change as C, DAY, WEEK};
use commonty_accounts_worker::service::{Service, State};
use commonty_accounts_worker::wire::{request, root_bytes, signed_bytes, way_bytes, Act, Sig, Signed, SSH_NAMESPACE};
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::shared::{RefReader, SharedFile};
use commonty_storage::time_evidence::{fake, Evidence, Policy};
use commonty_storage_net::closed::TimeSource;
use commonty_storage_net::config::place_id;
use commonty_storage_net::contacts::{shown_bytes, Contacts, Log, Shown};
use commonty_storage_net::contacts_ask::{files, At, Calls};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::{now, Answer as Said, Op, Request};
use ed25519_dalek::SigningKey;
use rand_core::OsRng;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const SALT: Key = [7; 32];

fn signing(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}
fn public(k: &SigningKey) -> Key {
    k.verifying_key().to_bytes()
}
fn fleet() -> Key {
    public(&signing(200))
}

// the users Worker, at its own time
struct Service_ {
    s: Service,
    now: u64,
}
#[derive(Clone)]
struct Online(Arc<Mutex<Service_>>);
impl Transport for Online {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Reply, String> {
        let mut w = self.0.lock().unwrap();
        let t = w.now;
        let (path, query) = path.split_once('?').map_or((path, None), |(p, q)| (p, Some(q)));
        let r = w.s.handle(method, path, query, body, t, &mut OsRng);
        Ok(Reply { status: r.status, body: r.body.into_bytes() })
    }
}
impl Log for Online {
    fn state(&self) -> Result<State, String> {
        Ok(self.0.lock().unwrap().s.state().clone())
    }
}

#[derive(Clone)]
struct Clock(Arc<AtomicU64>);
impl TimeSource for Clock {
    fn evidence(&self, _: &Policy, nonce: &[u8; 32]) -> io::Result<Evidence> {
        Ok(fake::evidence(60, nonce, self.0.load(Ordering::SeqCst)))
    }
}

struct Box_ {
    _dir: tempfile::TempDir,
    store: Arc<DirStore>,
    server: Arc<PieceServer>,
    contacts: Arc<Contacts>,
}

// a box asked by one device, in signed frames
struct By {
    server: Arc<PieceServer>,
    key: SigningKey,
}
impl By {
    fn send(&self, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>) -> Said {
        let mut r = Request::new(op, name, a, b, self.server.key(), body);
        let frame = r.seal(&self.key, now()).unwrap();
        let (_, id) = Request::open(&frame).unwrap();
        Said::open(&self.server.handle(&frame), &self.server.key(), &id).unwrap()
    }
}
impl Calls for By {
    fn key(&self) -> Key {
        self.server.key()
    }
    fn call(&self, op: Op, name: &str, a: u64, body: Vec<u8>) -> io::Result<Said> {
        Ok(self.send(op, name, a, 0, body))
    }
}

fn read_only<T>() -> io::Result<T> {
    Err(io::ErrorKind::PermissionDenied.into())
}
// the same as a store that is read from
impl PieceStore for By {
    fn put(&self, _: &str, _: &[u8]) -> io::Result<()> { read_only() }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> { taken(self.send(Op::Get, name, 0, 0, vec![])) }
    fn get_range(&self, name: &str, at: u64, len: u64) -> io::Result<Vec<u8>> { taken(self.send(Op::Range, name, at, len, vec![])) }
    fn exists(&self, name: &str) -> io::Result<bool> { self.get(name).map(|_| true) }
    fn delete(&self, _: &str) -> io::Result<()> { read_only() }
    fn list(&self, _: &str) -> io::Result<Vec<String>> { read_only() }
    fn free(&self) -> io::Result<u64> { Ok(0) }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(false) }
    fn takes_records(&self) -> io::Result<bool> { Ok(false) }
    fn list_page(&self, _: &str, _: &str, _: usize) -> io::Result<Vec<String>> { read_only() }
    fn space(&self) -> io::Result<(u64, u64)> { Ok((0, 0)) }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { Ok(vec![]) }
    commonty_storage::no_retention!();
}
fn taken(a: Said) -> io::Result<Vec<u8>> {
    match a.status {
        commonty_storage_net::wire::Status::Ok => Ok(a.body),
        _ => Err(io::Error::other(String::from_utf8_lossy(&a.body).into_owned())),
    }
}

// ann's files, as her device writes them
struct Mine<'a>(&'a mut Client);
impl Files for Mine<'_> {
    fn shared(&mut self, path: &str) -> Result<SharedFile, String> {
        self.0.shared_file(path).map_err(|e| e.to_string())
    }
}
impl Own for Mine<'_> {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.put(name, bytes).map_err(|e| e.to_string())?;
        self.0.sync().map(|_| ()).map_err(|e| e.to_string())
    }
    fn get(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        if !self.0.list().iter().any(|f| f.path == name) {
            return Ok(None);
        }
        self.0.get(name).map(Some).map_err(|e| e.to_string())
    }
    fn remove(&mut self, name: &str) -> Result<(), String> {
        if self.0.list().iter().any(|f| f.path == name) {
            self.0.delete(name).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

struct Ann<'a> {
    users: &'a Users,
    account: Key,
    device: &'a SigningKey,
}
impl Worker for Ann<'_> {
    fn part(&self, app: &str, naming: u64, number: u64, part: Option<&Key>) -> Result<Took, String> {
        Ok(match self.users.put_contact_part(&self.account, self.device, app, naming, number, part)? {
            Put::Took => Took::Yes,
            Put::Newer(n) => Took::Newer(n),
        })
    }
}
impl Signs for Ann<'_> {
    fn public(&self) -> Key {
        Speaker::public(self.device)
    }
    fn sign(&self, m: &[u8]) -> [u8; 64] {
        Speaker::sign(self.device, m)
    }
}

// a library of pictures, some hidden
struct Library(BTreeMap<String, bool>);
impl App for Library {
    fn name(&self) -> &str { "photos" }
    fn answers(&self) -> bool { true }
    fn folders(&self) -> Vec<String> { vec!["photos".into()] }
    fn things(&self) -> Result<Vec<String>, String> { Ok(self.0.keys().cloned().collect()) }
    fn says(&self, t: &str) -> Result<Answer, String> { Ok(if self.0[t] { Answer::Out } else { Answer::In }) }
    fn thing(&self, t: &str) -> Result<Thing, String> {
        Ok(Thing { facts: t.as_bytes().to_vec(), files: vec![("original".into(), format!("photos/{t}"))] })
    }
}

struct World {
    online: Online,
    boxes: Vec<Box_>,
    clock: Clock,
    _dir: tempfile::TempDir,
    client: Client,
    ann: Key,
    // ann's device, bob's account, his device, the one-off key and his own
    dev: SigningKey,
    bob: SigningKey,
    bob_dev: SigningKey,
    invited: SigningKey,
    own: SigningKey,
    seal: crypto_box::SecretKey,
}

fn signed(act: &Act, by: &SigningKey) -> Signed {
    request(act, &public(by), &Sig::Ed(by.sign(&signed_bytes(&fleet(), act, &public(by)))))
}

impl World {
    fn batch(&self, entries: Vec<Signed>, extra: Value) {
        let mut b = json!({ "entries": entries });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        let r = self.online.call("POST", "/v1/batch", b.to_string().as_bytes()).unwrap();
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    }

    fn names(&self, signer: &SigningKey, seq: u64, action: Action, by: &SigningKey, extra: Value) {
        self.batch(vec![signed(&Act::Names(Entry { signer: public(signer), seq, action, at: 0 }), by)], extra);
    }

    fn register(&self, account: &SigningKey, root: &SigningKey, device: &SigningKey) {
        let w = Way { key: public(device), kind: DEVICE };
        let act = Act::SignIn(Step { account: public(account), by: public(account), seq: 1, change: Change::Register(public(root), w), proven: true, at: 0 });
        let mut s = signed(&act, account);
        s.proof = Some(hex::encode(device.sign(&way_bytes(&fleet(), &public(account), &w))));
        if public(root) != public(account) {
            s.root_proof = Some(hex::encode(root.sign(&root_bytes(&fleet(), &public(account), &public(root)))));
        }
        self.batch(vec![s], json!({}));
    }

    fn new() -> World {
        use ssh_key::{HashAlg, SshSig};
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let mut s = Service::new(fleet(), vec![admin.public_key().to_openssh().unwrap()]);
        s.set_contacts(true);
        let online = Online(Arc::new(Mutex::new(Service_ { s, now: 1_800_000_000 })));
        let keys = Keys::from_master([77; 32]);
        let clock = Clock(Arc::new(AtomicU64::new(1_900_000_000)));
        let boxes: Vec<Box_> = (31..34)
            .map(|k| {
                let dir = tempfile::tempdir().unwrap();
                let store = Arc::new(DirStore::create(&dir.path().join("disk")).unwrap());
                let server = Arc::new(PieceServer::new(store.clone(), signing(k), &[keys.owner()], &[], &[], 1 << 20));
                server.restarted_at(now() - 60);
                let contacts = Arc::new(Contacts::load(dir.path(), Arc::new(online.clone()), fake::policy(60), Box::new(clock.clone())).unwrap());
                let _ = server.contacts.set(contacts.clone());
                Box_ { _dir: dir, store, server, contacts }
            })
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let mut client = Client::create(&dir.path().join("laptop"), "laptop", keys.clone()).unwrap();
        for (i, b) in boxes.iter().enumerate() {
            client.attach(place_id(&b.server.key()), &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), Arc::new(Scoped::new(b.store.clone(), &keys.owner())));
        }
        let ann = signing(2);
        let w = World {
            online, boxes, clock, _dir: dir, client, ann: public(&ann), dev: signing(4),
            bob: signing(10), bob_dev: signing(12), invited: signing(20), own: signing(21), seal: crypto_box::SecretKey::from_bytes([8; 32]),
        };
        let first = Act::Names(Entry { signer: fleet(), seq: 1, action: Action::Invite(public(&signing(1))), at: 0 });
        let sig = SshSig::sign(&admin, SSH_NAMESPACE, HashAlg::Sha512, &signed_bytes(&fleet(), &first, &fleet())).unwrap();
        w.batch(vec![request(&first, &fleet(), &Sig::Ssh(sig.to_pem(ssh_key::LineEnding::LF).unwrap()))], json!({}));
        let david = signing(1);
        w.names(&david, 1, Action::Claim(Name::new(b"david").unwrap()), &david, json!({}));
        w.register(&david, &david, &signing(50));
        for (n, (account, root, device, name)) in [(&ann, keys.signer(), &w.dev, "ann"), (&w.bob, &signing(11), &w.bob_dev, "bob")].into_iter().enumerate() {
            w.names(&david, 2 + n as u64, Action::Invite(public(account)), &signing(50), json!({}));
            w.names(account, 1, Action::Claim(Name::new(name.as_bytes()).unwrap()), account, json!({ "email": format!("{name}@example.org") }));
            w.register(account, root, device);
        }
        w
    }

    fn users(&self) -> Users {
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        Users::new(Box::new(self.online.clone()), fleet(), vec![admin.public_key().to_openssh().unwrap()])
    }

    fn later(&self, seconds: u64) {
        self.online.0.lock().unwrap().now += seconds;
        self.clock.0.fetch_add(seconds, Ordering::SeqCst);
        self.pass();
    }

    fn pass(&self) {
        self.boxes.iter().for_each(|b| b.contacts.pass(&|_| true).unwrap());
    }

    fn step(&self, change: C) {
        let u = self.users();
        u.send_contact(u.sign_contact(&u.state_now().unwrap(), &self.ann, &self.dev, change).unwrap()).unwrap();
    }

    fn who(&self) -> Who<'_> {
        Who { account: public(&self.bob), salt: SALT, device: &self.bob_dev }
    }

    fn keep(&mut self, library: &Library) -> Now {
        let u = self.users();
        let st = u.state_now().unwrap();
        let named = st.contact(&self.ann).named.unwrap();
        let standing = Standing {
            fleet: fleet(), account: self.ann, storage: self.client.owner(), naming: named.m, seal: named.accepted.unwrap().1,
            ways: [Speaker::public(&self.dev), self.client.owner()].into(), stopped: Some(0),
        };
        let by: Vec<By> = self.boxes.iter().map(|b| By { server: b.server.clone(), key: Keys::from_master([77; 32]).signer().clone() }).collect();
        let at: Vec<At> = by.iter().map(|b| At { to: b, storage: self.client.owner() }).collect();
        let boxes: Vec<&dyn ToBox> = at.iter().map(|a| a as &dyn ToBox).collect();
        let ann = Ann { users: &u, account: self.ann, device: &self.dev };
        let on = Switches { account: true, apps: ["photos".to_string()].into() };
        Space { app: library, on: &on, standing: &standing, device: &ann, worker: &ann, boxes: &boxes }.keep(&mut Mine(&mut self.client)).unwrap()
    }

    // what bob's device finds: each picture's name and its bytes
    fn bob_opens(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let (u, storage) = (self.users(), self.client.owner());
        let st = u.state_now()?;
        let naming = st.contact(&self.ann).named.ok_or("no contact")?.m;
        let device = Speaker::public(&self.bob_dev);
        let msg = shown_bytes(&fleet(), &self.ann, naming, &device);
        let shown = Shown { naming, proof: self.who().proof(&fleet(), &self.ann, &msg), signature: hex::encode(Speaker::sign(&self.own, &msg)) };
        let by: Vec<Arc<By>> = self.boxes.iter().map(|b| Arc::new(By { server: b.server.clone(), key: self.bob_dev.clone() })).collect();
        let worker = u.take_contact_part(&self.ann, &self.own, &self.who(), "photos", naming)?.ok_or("nothing at the Worker")?;
        let shares: Vec<_> = by.iter().filter_map(|b| At { to: &**b, storage }.take("photos", &shown).ok()).collect();
        let of = Of { fleet: fleet(), account: self.ann, naming, app: "photos".into() };
        let root = deal::open(&of, &Given { boxes: &shares, worker, seal: &self.seal }, &|k| *k == Speaker::public(&self.dev))?;
        let stores = by.iter().map(|b| (place_id(&b.server.key()), files(b.clone(), &storage))).collect();
        let reader = RefReader::new(storage, stores);
        let mut read = |f: &SharedFile| reader.read(f).map_err(|e| e.to_string());
        let all = deal::entries(&storage, &root, &mut read)?;
        all.into_iter().map(|e| Ok((String::from_utf8(e.facts).unwrap(), read(&e.files[0].1)?))).collect()
    }
}

#[test]
fn bob_opens_ann_s_pictures_after_the_wait_and_never_a_hidden_one() {
    let mut w = World::new();
    let picture = |i: u8| vec![i; 70_000 + i as usize];
    for i in 0..6u8 {
        w.client.put(&format!("photos/{i}"), &picture(i)).unwrap();
    }
    w.client.sync().unwrap();
    let mut library = Library((0..6).map(|i| (i.to_string(), i == 3)).collect());

    w.step(C::Name { key: public(&w.invited), who: who(&fleet(), &w.ann, &public(&w.bob), &SALT), days: 30 });
    w.users().accept_contact(&w.ann, &w.invited, &w.own, w.seal.public_key().as_bytes(), &w.who()).unwrap();
    assert_eq!(w.keep(&library), Now::Kept { inside: 5 });

    // bob asks, and the Worker and the boxes each count thirty days
    w.later(WEEK);
    assert!(w.bob_opens().is_err());
    w.users().contact_act(&w.ann, &w.own, &w.who(), C::Ask).unwrap();
    w.pass();
    w.later(30 * DAY - 300);
    assert!(w.users().contact_act(&w.ann, &w.own, &w.who(), C::Take).is_err());
    assert!(w.bob_opens().is_err());
    w.later(600);
    w.users().contact_act(&w.ann, &w.own, &w.who(), C::Take).unwrap();
    w.pass();
    let all = w.bob_opens().unwrap();
    assert_eq!(all, (0..6).filter(|i| *i != 3).map(|i| (i.to_string(), picture(i))).collect());

    // another picture is hidden while he looks
    library.0.insert("5".into(), true);
    assert_eq!(w.keep(&library), Now::Kept { inside: 4 });
    assert_eq!(w.bob_opens().unwrap().into_keys().collect::<Vec<_>>(), ["0", "1", "2", "4"]);

    // ann closes it
    w.step(C::Close);
    assert!(w.bob_opens().is_err());
}
