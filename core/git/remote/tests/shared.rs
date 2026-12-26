use commonty_accounts::{transport::Local as Transport, Speaker, Users};
use commonty_accounts_core::{access::{Kind, Service}, log::{Action, Entry}};
use commonty_accounts_keys::{content::{BoxStore, Content}, KeyRing};
use commonty_accounts_worker::{content::Namespace, service::Service as Worker, wire::{Act, SSH_NAMESPACE}};
use commonty_git::{app::Local, gitcli::Git, repo::{self, Fresh, Update}, shared::SharedStorage, storage::Storage};
use commonty_storage::{boxes::MemStore, keys::FileDeviceKey};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::{collections::BTreeMap, path::Path, process::Command, sync::Arc};

fn key(i: u8) -> SigningKey { SigningKey::from_bytes(&[i;32]) }
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().into()
}
#[test]
fn private_git_packs_and_settings_survive_founder_leaving() {
    let fleet = Speaker::public(&key(200));
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42;32]));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let transport = Transport::new(Worker::new(fleet, admins.clone()));
    *transport.now.lock().unwrap() = repo::now();
    transport.service.lock().unwrap().set_names_key(key(77));
    let users = Arc::new(Users::new(Box::new(transport.clone()), fleet, admins));
    users.set_names_key(Some(Speaker::public(&key(77))));
    let state = users.state().unwrap();
    let invite = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&state, &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
    let signature = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &users.admin_bytes(&invite)).unwrap();
    users.submit(vec![users.admin_signed(&invite, signature.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let owner_device = Arc::new(FileDeviceKey::from_secret([2;32]));
    let owner_way = owner_device.signing_key();
    let owner = users.sign_up(&key(1), "ann", &key(5), &owner_way, None).unwrap();
    users.invite(&owner, &owner_way, &Speaker::public(&key(10)), None, None).unwrap();
    let member_device = Arc::new(FileDeviceKey::from_secret([12;32]));
    let member_way = member_device.signing_key();
    let member = users.sign_up(&key(10), "bob", &key(11), &member_way, None).unwrap();
    let organisation = users.found(&owner, &owner_way, "acme").unwrap();
    let record = users.access_create(&owner, &owner_way, &organisation, Kind::Work).unwrap();
    let change = |op| {
        let (_, next) = users.access_state(&record, &owner, &owner_way).unwrap();
        users.access_change(&record, next, &owner, &owner_way, &op).unwrap();
    };
    change(json!({"do":"add", "key":hex::encode(member), "role":"member"}));
    let mut owner_ring = KeyRing::new(fleet, owner, Arc::new(owner_way.clone()));
    let mut member_ring = KeyRing::new(fleet, member, Arc::new(member_way.clone()));
    owner_ring.publish(&transport).unwrap();
    member_ring.publish(&transport).unwrap();
    for _ in 0..3 { owner_ring.sync(&users, &transport, &record).unwrap(); member_ring.sync(&users, &transport, &record).unwrap(); }
    // a box trusts the names service for shared recovery only with home-loss
    // protection (commonty_storage::protection); the files go up either way
    let boxes: Vec<_> = (1..=3).map(|i| {let store=Arc::new(MemStore::retaining(16 << 20));if commonty_storage::protection::ON {store.trust_shared(fleet,Speaker::public(&key(77))).unwrap();}BoxStore { home:Some(i as u64),region:Some(1),disk:[i;32],store }}).collect();
    let namespace = Namespace { record: hex::encode(record), service: "git".into(), thing: hex::encode([8;32]) };
    let work = tempfile::tempdir().unwrap();
    git(work.path(), &["init", "-q", "-b", "main"]);
    git(work.path(), &["config", "user.name", "Author"]);
    git(work.path(), &["config", "user.email", "author@example.invalid"]);
    std::fs::write(work.path().join("private.txt"), "private organisation repository\n").unwrap();
    git(work.path(), &["add", "private.txt"]);
    git(work.path(), &["commit", "-qm", "private commit"]);
    let commit = git(work.path(), &["rev-parse", "HEAD"]);
    let cache = tempfile::tempdir().unwrap();
    let fresh = Fresh::with(true, 0, None);
    {
        let mut content = Content::open(&users, &transport, owner, &owner_way, &mut owner_ring, namespace.clone(), &boxes).unwrap();
        let mut storage = SharedStorage::new(&mut content, owner_device.clone(), cache.path().to_owned()).unwrap();
        let meta = repo::create(&mut storage, "secret", "acme", "Private", false, &fresh).unwrap();
        assert_eq!(meta.owner, organisation);
        let updates = [Update { src: Some(commit.clone()), dst: "refs/heads/main".into(), force: false }];
        let (answers, _) = repo::push(&mut storage, &Git::at(&work.path().join(".git")), "secret", "acme", &updates, &BTreeMap::new(), &fresh, &cache.path().join("kept"), &|_, _| true);
        for (_, answer) in answers { answer.unwrap(); }
    }
    let mirror = tempfile::tempdir().unwrap();
    {
        let mut content = Content::open(&users, &transport, member, &member_way, &mut member_ring, namespace.clone(), &boxes).unwrap();
        let mut storage = SharedStorage::new(&mut content, member_device.clone(), mirror.path().to_owned()).unwrap();
        let local = Local::new(mirror.path(), "acme");
        let (card, _) = local.mirror(&mut storage, "secret").unwrap();
        assert_eq!(card.name, "secret");
        let roots = [(mirror.path().to_owned(), "acme".into(), "secret".into())];
        let query = commonty_git::app::Action::SearchCode { q: "organisation".into(), page: None, repo: None };
        assert_eq!(commonty_git::shared::search(&roots, query.clone()).unwrap()["total"], 1);
        assert_eq!(commonty_git::shared::search(&[], query).unwrap()["total"], 0);
        assert!(repo::describe(&mut storage, "secret", Some("unauthorized settings".into()), None, None, &fresh).is_err());
        assert!(repo::delete(&mut storage, "secret").is_err());
    }
    // one who may not rename it changes nothing by trying
    {
        let mut content = Content::open(&users, &transport, member, &member_way, &mut member_ring, namespace.clone(), &boxes).unwrap();
        let mut storage = SharedStorage::new(&mut content, member_device.clone(), mirror.path().to_owned()).unwrap();
        assert!(repo::rename(&mut storage, "secret", "taken", &fresh).is_err());
    }
    // renamed, it is the same item, whole under its new name. Where that
    // stops before the old name goes, both are whole: renamed again it is
    // finished, unless one of them was changed since, and one of them deleted
    // leaves the other
    for (from, to, stops, gone) in [("secret", "vault", false, "secret"), ("vault", "secret", true, "vault"), ("secret", "vault", true, "vault")] {
        {
            let mut content = Content::open(&users, &transport, owner, &owner_way, &mut owner_ring, namespace.clone(), &boxes).unwrap();
            let mut storage = Stops { on: SharedStorage::new(&mut content, owner_device.clone(), cache.path().to_owned()).unwrap(), stops };
            let renamed = repo::rename(&mut storage, from, to, &fresh);
            assert_eq!(renamed.is_err(), stops, "{:?}", renamed.err());
        }
        let mut look = |name: &str| {
            let mut content = Content::open(&users, &transport, member, &member_way, &mut member_ring, namespace.clone(), &boxes).unwrap();
            // (on a device that has seen neither name)
            let new = tempfile::tempdir().unwrap();
            let mut storage = SharedStorage::new(&mut content, member_device.clone(), new.path().to_owned()).unwrap();
            let (loaded, refs) = Local::new(new.path(), "acme").fill(&mut storage, name).ok()?;
            loaded.meta.map(|(_, m)| (m.repo, m.description, refs.get("refs/heads/main").cloned()))
        };
        let whole = |name: &str| Some((name.to_owned(), "Private".to_owned(), Some(commit.clone())));
        if stops {
            assert_eq!((look(from), look(to)), (whole(from), whole(to)));
            let mut content = Content::open(&users, &transport, owner, &owner_way, &mut owner_ring, namespace.clone(), &boxes).unwrap();
            let mut storage = SharedStorage::new(&mut content, owner_device.clone(), cache.path().to_owned()).unwrap();
            if gone == from {
                assert_eq!(repo::rename(&mut storage, from, to, &fresh).unwrap().repo, to);
            } else {
                repo::describe(&mut storage, to, Some("Changed".into()), None, None, &fresh).unwrap();
                assert!(repo::rename(&mut storage, from, to, &fresh).unwrap_err().contains("there already"));
                repo::delete(&mut storage, gone).unwrap();
            }
        }
        assert_eq!(users.content_namespaces(&record, Service::Git, &owner, &owner_way).unwrap(), std::slice::from_ref(&namespace));
        assert_eq!((look(gone), look(if gone == from { to } else { from })), (None, whole(if gone == from { to } else { from })));
    }
    // The metadata modification was refused at the receipt boundary, even
    // though this test calls the Git library without the app's Manage guard.
    change(json!({"do":"setRole", "key":hex::encode(member), "role":"owner"}));
    change(json!({"do":"leave"}));
    for _ in 0..3 { member_ring.sync(&users, &transport, &record).unwrap(); }
    {
        let mut content = Content::open(&users, &transport, member, &member_way, &mut member_ring, namespace.clone(), &boxes).unwrap();
        content.reseal().unwrap();
        let mut storage = SharedStorage::new(&mut content, member_device, mirror.path().to_owned()).unwrap();
        let local = Local::new(mirror.path(), "acme");
        let (loaded, refs) = local.fill(&mut storage, "secret").unwrap();
        assert_eq!(refs["refs/heads/main"], commit);
        assert_eq!(loaded.meta.unwrap().1.description, "Private");
    }
    assert!(Content::open(&users, &transport, owner, &owner_way, &mut owner_ring, namespace.clone(), &boxes).is_err());
    // A real IPC agent serves stock Git's remote helper for acme/secret while
    // signed in as bob. The URL scope is independent of the window selection.
    let socket_home = tempfile::tempdir().unwrap();
    let socket = socket_home.path().join("agent.sock");
    let backend = Arc::new(SharedBackend { users: users.clone(), transport: transport.clone(), account: member,
        device: Arc::new(FileDeviceKey::from_secret([12;32])), ring: std::sync::Mutex::new(member_ring),
        namespace: namespace.clone(), boxes: boxes.clone(), dir: mirror.path().to_owned() });
    let listener = commonty_agent::ipc::Listener::bind(&socket).unwrap();
    let server = commonty_agent::server::Server::start(backend.clone(), listener, &socket_home.path().join("tmp"));
    let helper = std::path::Path::new(env!("CARGO_BIN_EXE_git-remote-commonty"));
    let path = std::env::join_paths(std::iter::once(helper.parent().unwrap().to_owned()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    let clone = socket_home.path().join("clone");
    let output = Command::new("git").args(["clone", "-q", "commonty://acme/secret"]).arg(&clone)
        .env("PATH", &path).env("COMMONTY_AGENT", &socket).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" }).output().unwrap();
    assert!(output.status.success(), "stock shared clone: {}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(std::fs::read_to_string(clone.join("private.txt")).unwrap(), "private organisation repository\n");
    git(&clone, &["config", "user.name", "Member"]);
    git(&clone, &["config", "user.email", "member@example.invalid"]);
    std::fs::write(clone.join("second.txt"), "shared helper push\n").unwrap();
    git(&clone, &["add", "second.txt"]);
    git(&clone, &["commit", "-qm", "from the surviving member"]);
    let output = Command::new("git").arg("-C").arg(&clone).args(["push", "-q", "origin", "main"])
        .env("PATH", &path).env("COMMONTY_AGENT", &socket).output().unwrap();
    assert!(output.status.success(), "stock shared push: {}", String::from_utf8_lossy(&output.stderr));
    server.stop();
    let mut member_ring = backend.ring.lock().unwrap();
    let listed = users.content_namespaces(&record, Service::Git, &member, &member_way).unwrap();
    assert_eq!(listed, std::slice::from_ref(&namespace));
    {
        let mut content = Content::open(&users, &transport, member, &member_way, &mut member_ring, namespace.clone(), &boxes).unwrap();
        let mut storage = SharedStorage::new(&mut content, Arc::new(FileDeviceKey::from_secret([12;32])), mirror.path().to_owned()).unwrap();
        repo::delete(&mut storage, "secret").unwrap();
    }
    assert!(users.content_namespaces(&record, Service::Git, &member, &member_way).unwrap().is_empty());
    assert!(Content::open(&users, &transport, member, &member_way, &mut member_ring, namespace, &boxes).is_err());
    for store in boxes {
        for name in store.store.list("s/").unwrap() {
            let raw = store.store.get(&name).unwrap();
            assert!(!raw.windows(b"private organisation repository".len()).any(|w| w == b"private organisation repository"));
        }
    }
}

// A shared repository's storage, a rename on it ending once the new name is
// there and before the old one goes
struct Stops<'a, 'b> { on: SharedStorage<'a, 'b>, stops: bool }
impl Storage for Stops<'_, '_> {
    fn owner(&self) -> [u8;32] { self.on.owner() }
    fn signers(&self) -> commonty_storage::keys::Signers { self.on.signers() }
    fn device_key(&self) -> Arc<dyn commonty_storage::keys::DeviceKey> { self.on.device_key() }
    fn dir(&self) -> &Path { self.on.dir() }
    fn boxes(&self) -> &[commonty_storage::catalog::BoxRec] { self.on.boxes() }
    fn store(&self, place: u64) -> Option<&Arc<dyn commonty_storage::boxes::PieceStore>> { self.on.store(place) }
    fn list(&self) -> Vec<commonty_storage::client::Listed> { self.on.list() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.on.get(name) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { self.on.put(name, data) }
    fn delete(&mut self, name: &str) -> Result<(), String> { self.on.delete(name) }
    fn delete_repository(&mut self, repo: &str) -> Option<Result<(), String>> {
        if self.stops { Some(Err("stopped".into())) } else { self.on.delete_repository(repo) }
    }
    fn sync(&mut self) -> Result<(), String> { self.on.sync() }
    fn put_reader(&mut self, name: &str, reader: &mut dyn std::io::Read) -> Result<(), String> { self.on.put_reader(name, reader) }
    fn reader(&self, name: &str) -> Result<Box<dyn std::io::Read + '_>, String> { self.on.reader(name) }
    fn order(&self) -> Option<Arc<dyn commonty_git::order::Order>> { self.on.order() }
}

struct SharedBackend {
    users: Arc<Users>, transport: Transport, account: [u8;32], device: Arc<FileDeviceKey>,
    ring: std::sync::Mutex<KeyRing>, namespace: Namespace, boxes: Vec<BoxStore>, dir: std::path::PathBuf,
}
impl commonty_agent::server::Backend for SharedBackend {
    fn session(&self) -> Option<u64> { Some(1) }
    fn show_unlock(&self) {}
    fn ask(&self, _: &commonty_agent::server::Question) -> bool { true }
    fn username(&self) -> Option<String> { Some("bob".into()) }
    fn serve(&self, request: commonty_agent::proto::Request, input: Option<&Path>, confirm: &mut dyn FnMut(commonty_agent::proto::Risk) -> Result<bool, String>) -> Result<commonty_agent::server::Reply, String> {
        request.check()?;
        let commonty_agent::proto::Request::GitAt { owner, request } = request else { return Err("an explicit shared owner is required".into()); };
        if owner != "acme" { return Err("no such shared owner".into()); }
        let local = Local::new(&self.dir, "acme");
        let way = self.device.signing_key();
        let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| {
            let mut ring = self.ring.lock().unwrap();
            let mut content = Content::open(&self.users, &self.transport, self.account, &way, &mut ring, self.namespace.clone(), &self.boxes)?;
            let mut storage = SharedStorage::new(&mut content, self.device.clone(), self.dir.clone())?;
            f(&mut storage);
            Ok(())
        };
        commonty_git::serve::handle(&with, &local, *request, input, confirm)
    }
}
