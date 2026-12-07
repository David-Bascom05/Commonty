// Box ownership records: signed by a device at a names-log position, sealed
// to each current admin, opened and judged by an admin against the log at
// that position. A device removed since cannot sign a record that passes.
use commonty_accounts::ownership::{self, AdminKey, Record};
use commonty_accounts::transport::Local;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_core::signin::DEVICE;
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use serde_json::json;

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

#[test]
fn sealed_records_open_for_admins_and_judge_the_device_at_its_log_position() {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let u = Users::new(Box::new(local.clone()), fleet, admins.clone());
    let (david, david_dev, ravi, ravi_dev, ravi_old) = (key(1), key(2), key(3), key(4), key(7));
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&david)), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let d = u.sign_up(&david, "david", &key(5), &david_dev, None).unwrap();
    u.invite(&d, &david_dev, &Speaker::public(&ravi), None, None).unwrap();
    let r = u.sign_up(&ravi, "ravi", &key(6), &ravi_dev, None).unwrap();
    u.add_way(&r, &ravi_dev, &ravi_old, DEVICE, None).unwrap();

    // david, the first account, is an admin: his moderation key is current
    let secret = crypto_box::SecretKey::from([9; 32]);
    let public = *secret.public_key().as_bytes();
    let now = u.state().unwrap();
    let published = AdminKey::sign(&fleet, &d, &david_dev, &public, 1);
    assert_eq!(ownership::current_admin_keys(&[published.clone()], &now, &fleet), vec![public]);
    // ravi is not an admin: his key is not taken
    let other = AdminKey::sign(&fleet, &r, &ravi_dev, &[8; 32], 1);
    assert_eq!(ownership::current_admin_keys(&[published, other], &now, &fleet), vec![public]);

    // ravi's old device adds a box: the record names the current position
    let box_key = Speaker::public(&key(50));
    let count = { u.state().unwrap(); u.records().len() as u64 };
    let honest = Record::sign(&fleet, &box_key, &r, &ravi_old, count);
    assert_eq!(honest.check_current(&now, count, &fleet, &box_key).unwrap(), r);
    let sealed = ownership::seal(&honest, &[public]).unwrap();
    assert!(sealed.iter().all(|c| c.ciphertext.len() == sealed[0].ciphertext.len()));
    let opened = ownership::open(&sealed, &secret).unwrap();
    assert_eq!(opened, honest);
    assert!(ownership::open(&sealed, &crypto_box::SecretKey::from([10; 32])).is_err(), "only an admin's key opens it");

    // the old device is removed; the honest record still checks at its position
    // asked by ravi's first device, it completes after its day
    u.remove_way(&r, &ravi_dev, &Speaker::public(&ravi_old)).unwrap();
    *local.now.lock().unwrap() += 24 * 3600 + 1;
    u.remove_way(&r, &ravi_dev, &Speaker::public(&ravi_old)).unwrap();
    let now = u.state().unwrap();
    let records = u.records();
    assert!(!commonty_accounts_core::signin::speaker_ok(&now.signin, &now.names, &r, &Speaker::public(&ravi_old)), "removed");
    let at = ownership::state_at(fleet, &admins, &records, honest.names_count).unwrap();
    assert_eq!(opened.check(&at, &now, &fleet, &box_key).unwrap(), r);

    // the removed key signs a new record after its removal: it fails, at any
    // position after the removal, and the controller never takes it
    let late = Record::sign(&fleet, &box_key, &r, &ravi_old, records.len() as u64);
    let at = ownership::state_at(fleet, &admins, &records, late.names_count).unwrap();
    assert!(late.check(&at, &now, &fleet, &box_key).is_err());
    assert!(late.check_current(&now, records.len() as u64, &fleet, &box_key).is_err());
    // backdated to a position when it was in, it still cannot reach the
    // controller, which takes records only from a device current now
    let backdated = Record::sign(&fleet, &box_key, &r, &ravi_old, count);
    assert!(backdated.check_current(&now, records.len() as u64, &fleet, &box_key).is_err());

    // the recovery root is not a device: its record fails
    let by_root = Record::sign(&fleet, &box_key, &r, &key(6), records.len() as u64);
    assert!(by_root.check(&now, &now, &fleet, &box_key).is_err());
    // another account's device cannot name ravi
    let framed = Record::sign(&fleet, &box_key, &r, &david_dev, records.len() as u64);
    assert!(framed.check_current(&now, records.len() as u64, &fleet, &box_key).is_err());
    // a record for one box does not pass for another
    assert!(honest.check_current(&now, count, &fleet, &Speaker::public(&key(51))).is_err());
}
