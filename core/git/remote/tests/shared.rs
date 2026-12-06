use commonty_accounts::{transport::Local as Transport, Speaker, Users};
use commonty_accounts_core::{access::{Kind, Service}, log::{Action, Entry}};
use commonty_accounts_keys::{content::{BoxStore, Content}, KeyRing};
use commonty_accounts_worker::{content::Namespace, service::Service as Worker, wire::{Act, SSH_NAMESPACE}};
use commonty_git::{app::Local, gitcli::Git, repo::{self, Fresh, Update}, shared::SharedStorage};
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
    let users = Users::new(Box::new(transport.clone()), fleet, admins);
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
    let boxes: Vec<_> = (1..=3).map(|i| BoxStore { disk: [i;32], store: Arc::new(MemStore::new(16 << 20)) }).collect();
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
    let fresh = Fresh { synced: true, seen_meta: 0 };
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
        assert!(repo::describe(&mut storage, "secret", Some("unauthorized settings".into()), None, None, &fresh).is_err());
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
    let listed = users.content_namespaces(&record, Service::Git, &member, &member_way).unwrap();
    assert_eq!(listed, [namespace]);
    for store in boxes {
        for name in store.store.list("s/").unwrap() {
            let raw = store.store.get(&name).unwrap();
            assert!(!raw.windows(b"private organisation repository".len()).any(|w| w == b"private organisation repository"));
        }
    }
}
