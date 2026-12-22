//! The crate has no API of its own: it holds the tests where the users
//! Worker and the mail crates meet. Its promise, kept here without node or
//! the mail Worker: a mail key a member's device publishes is checked by any
//! sender, and mail sealed to it opens with that generation's secret only.
use commonty_accounts::transport::Local;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_mail::keys::{mail_public, mail_secret};
use commonty_mail::sealed::{open, seal};
use commonty_storage::keys::GenKeys;
use ed25519_dalek::SigningKey;
use serde_json::json;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn fleet() -> [u8; 32] {
    Speaker::public(&key(200))
}

// ann (invite key 10, root 11, phone 12), invited by the admin key
fn ann() -> (Users, [u8; 32]) {
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let l = Local::new(Service::new(fleet(), admins.clone()));
    *l.now.lock().unwrap() = 1_800_000_000;
    let u = Users::new(Box::new(l), fleet(), admins);
    let st = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: fleet(),
        seq: Users::next_names_seq(&st, &fleet()),
        action: Action::Invite(Speaker::public(&key(10))),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let account = u.sign_up(&key(10), "ann", &key(11), &key(12), None).unwrap();
    (u, account)
}

#[test]
fn a_published_mail_key_is_what_a_sender_seals_to() {
    let (u, ann) = ann();
    let gen = GenKeys::from_secret([1; 32], &[2; 32]);
    let public = mail_public(&gen).unwrap();
    assert!(u.publish_mail_key(&ann, &key(12), 3, &public).unwrap());
    let st = u.state().unwrap();
    assert_eq!(u.verified_mail_key(&st, &ann).unwrap(), (3, public));
}

#[test]
fn only_a_members_device_publishes_its_mail_key() {
    let (u, ann) = ann();
    let public = mail_public(&GenKeys::from_secret([1; 32], &[2; 32])).unwrap();
    assert!(u.publish_mail_key(&ann, &key(99), 1, &public).is_err());
    let st = u.state().unwrap();
    assert!(u.verified_mail_key(&st, &ann).is_err());
}

#[test]
fn mail_sealed_to_a_generation_opens_with_its_secret_only() {
    let gen = GenKeys::from_secret([1; 32], &[2; 32]);
    let other = GenKeys::from_secret([1; 32], &[3; 32]);
    let raw = b"From: shop@example.net\r\nTo: ann@commonty.org\r\n\r\nhello\r\n";
    let sealed = seal(&mail_public(&gen).unwrap(), 3, b"summary", raw).unwrap();
    let (summary, opened) = open(&mail_secret(&gen), &sealed).unwrap();
    assert_eq!((summary.as_slice(), opened.as_slice()), (&b"summary"[..], &raw[..]));
    assert!(open(&mail_secret(&other), &sealed).is_err());
}
