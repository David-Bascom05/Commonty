// The counter in the users Worker (numbers.rs there) giving an issue its
// number through the users client, and the ticket checking on the device.
use commonty_accounts_local::Local as Transport;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_wire::wire::{Act, SSH_NAMESPACE};
use commonty_git::talk::{self, Counter};
use commonty_git_core::collab::Kind;
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::sync::Arc;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

struct ByUsers<'a> {
    users: &'a Users,
    account: [u8; 32],
    way: SigningKey,
}

impl Counter for ByUsers<'_> {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        self.users.git_number(&self.account, &self.way, rid, subject)
    }
}

#[test]
fn the_users_worker_numbers_issues() {
    let fleet = Speaker::public(&key(200));
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let transport = Transport::new(Worker::new(fleet, admins.clone()));
    *transport.now.lock().unwrap() = commonty_git::repo::now();
    transport.service.lock().unwrap().set_names_key(key(77));
    let users = Arc::new(Users::new(Box::new(transport.clone()), fleet, admins));
    let state = users.state().unwrap();
    let invite = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&state, &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
    let signature = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &users.admin_bytes(&invite)).unwrap();
    users.submit(vec![users.admin_signed(&invite, signature.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let way = key(2);
    let account = users.sign_up(&key(1), "ann", &key(5), &way, None).unwrap();
    let by = ByUsers { users: &users, account, way: way.clone() };
    let rid = [9u8; 16];
    let author = [4u8; 32];
    let first = talk::numbered(&by, &rid, &author, Kind::Issue, "Crash on start", "It crashes.", None).unwrap();
    let second = talk::numbered(&by, &rid, &author, Kind::Issue, "Another", "", None).unwrap();
    assert_eq!((first.number, second.number), (1, 2));
    let names = Speaker::public(&key(77));
    assert!(talk::ticket_ok(&names, &rid, &author, &first) && talk::ticket_ok(&names, &rid, &author, &second));
    // another repository starts at 1; a device the account does not have is refused
    assert_eq!(talk::numbered(&by, &[8; 16], &author, Kind::Issue, "x", "", None).unwrap().number, 1);
    let stranger = ByUsers { users: &users, account, way: key(66) };
    assert!(talk::numbered(&stranger, &rid, &author, Kind::Issue, "x", "", None).is_err());
}
