use commonty_accounts::{fleet::{self, DevicePrivacy}, transport::{Local, Transport}, Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::{admission, service::Service, wire::{Act, SSH_NAMESPACE}};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

fn key(i: u8) -> SigningKey { SigningKey::from_bytes(&[i; 32]) }
fn post(local: &Local, path: &str, value: Value) -> Value {
    let r = local.call("POST", path, value.to_string().as_bytes()).unwrap();
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body)); serde_json::from_slice(&r.body).unwrap()
}

#[test]
fn protected_admin_epoch_opens_only_for_its_recipient_and_backend_key_substitution_fails() {
    let fleet = key(200).public();
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let local = Local::new(Service::new(fleet, admins.clone())); local.service.lock().unwrap().set_names_key(key(77));
    let users = Users::new(Box::new(local.clone()), fleet, admins.clone());
    let invite = Act::Names(Entry { signer: fleet, seq: 1, action: Action::Invite(key(1).public()), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &users.admin_bytes(&invite)).unwrap();
    users.submit(vec![users.admin_signed(&invite, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let account = users.sign_up(&key(1), "david", &key(5), &key(2), None).unwrap();
    let device = DevicePrivacy::generate(); device.register(&users, &account, &key(2)).unwrap();
    let state = users.state().unwrap();
    let (epoch, secret) = fleet::make_epoch(&state, &fleet, 1).unwrap();
    let command = fleet::command(fleet, account, &key(2), users.records().len() as u64, 1, admission::epoch_scope(&fleet, &epoch), *local.now.lock().unwrap()).unwrap();
    post(&local, "/v1/fleet/epoch", json!({ "epoch": epoch, "command": command }));
    let epoch = local.service.lock().unwrap().fleet().epochs[0].clone();
    fleet::verify_epoch(&fleet, &admins, &users.records(), &epoch).unwrap();
    assert_eq!(device.open_epoch(&fleet, &key(2).public(), &epoch).unwrap().public(), secret.public());
    let restored = DevicePrivacy::from_protected(&device.protected_bytes()).unwrap();
    assert_eq!(restored.open_epoch(&fleet, &key(2).public(), &epoch).unwrap().public(), secret.public());
    assert!(DevicePrivacy::generate().open_epoch(&fleet, &key(2).public(), &epoch).is_err());
    assert!(device.open_epoch(&key(201).public(), &key(2).public(), &epoch).is_err());
    let mut substituted = epoch.clone(); substituted.public = DevicePrivacy::generate().signing.public();
    assert!(fleet::verify_epoch(&fleet, &admins, &users.records(), &substituted).is_err());
    let mut moved = epoch.clone(); moved.grants[0].way = key(3).public();
    assert!(device.open_epoch(&fleet, &key(3).public(), &moved).is_err());
}
