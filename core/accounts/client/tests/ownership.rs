// Box ownership records: signed by a device at a names-log position, sealed
// to each current admin, opened and judged by an admin against the log at
// that position. A device removed since cannot sign a record that passes.
use commonty_accounts::ownership;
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
    let published = ownership::sign_admin_key(&fleet, &d, &david_dev, &public, 1);
    assert_eq!(ownership::current_admin_keys(std::slice::from_ref(&published), &now, &fleet), vec![public]);
    // ravi is not an admin: his key is not taken
    let other = ownership::sign_admin_key(&fleet, &r, &ravi_dev, &[8; 32], 1);
    assert_eq!(ownership::current_admin_keys(&[published.clone(), other], &now, &fleet), vec![public]);

    // the keys to seal to, from a controller's answer: only when what it
    // lists is exactly what the names log backs; a key it slipped in, or one
    // a non-admin signed, stops the sealing
    let listed = vec![hex::encode(public)];
    assert_eq!(ownership::seal_targets(std::slice::from_ref(&published), &listed, &now, &fleet).unwrap(), vec![public]);
    let forged = vec![hex::encode(public), hex::encode([7u8; 32])];
    assert!(ownership::seal_targets(std::slice::from_ref(&published), &forged, &now, &fleet).is_err());
    let theirs = ownership::sign_admin_key(&fleet, &r, &ravi_dev, &[7; 32], 2);
    assert!(ownership::seal_targets(&[published.clone(), theirs], &forged, &now, &fleet).is_err());
    assert!(ownership::seal_targets(&[], &[], &now, &fleet).is_err());

    // ravi's old device adds a box: the record names the current position
    let box_key = Speaker::public(&key(50));
    let count = { u.state().unwrap(); u.records().len() as u64 };
    let honest = ownership::sign_record(&fleet, &box_key, &r, &ravi_old, count);
    assert_eq!(honest.check_current(&now, count, &fleet, &box_key).unwrap(), r);
    // anything changed after signing is refused: the signature, the box, the
    // fleet, the position the controller took it at
    let mut forged_record = honest.clone();
    forged_record.signature = hex::encode([1u8; 64]);
    assert!(forged_record.check_current(&now, count, &fleet, &box_key).is_err());
    let other_box = Speaker::public(&key(51));
    assert!(honest.check_current(&now, count, &fleet, &other_box).is_err());
    let mut moved = honest.clone();
    moved.box_key = hex::encode(other_box);
    assert!(moved.check_current(&now, count, &fleet, &other_box).is_err(), "signed for the first box");
    assert!(honest.check_current(&now, count, &[1; 32], &box_key).is_err());
    assert!(honest.check(&now, &now, &fleet, &box_key, count + 1).is_err());
    assert!(honest.check_current(&now, count + 1, &fleet, &box_key).is_err());
    // an admin's key likewise, and each admin's newest is the one sealed to
    let mut swapped = published.clone();
    swapped.key = hex::encode([7u8; 32]);
    assert!(swapped.check(&now, &fleet).is_err());
    assert!(published.check(&now, &[1; 32]).is_err());
    let newer = ownership::sign_admin_key(&fleet, &d, &david_dev, &[6; 32], 3);
    let older = ownership::sign_admin_key(&fleet, &d, &david_dev, &[5; 32], 2);
    for keys in [[published.clone(), newer.clone(), older.clone()], [newer, older, published.clone()]] {
        assert_eq!(ownership::current_admin_keys(&keys, &now, &fleet), vec![[6; 32]]);
    }

    let sealed = ownership::seal(&honest, &[public]).unwrap();
    assert!(sealed.iter().all(|c| c.ciphertext.len() == sealed[0].ciphertext.len()));
    let opened = ownership::open(&sealed, &secret).unwrap();
    assert_eq!(opened, honest);
    assert!(ownership::open(&sealed, &crypto_box::SecretKey::from([10; 32])).is_err(), "only an admin's key opens it");

    // the old device is removed; the honest record still checks at the
    // position the controller took it at
    u.remove_way(&r, &ravi_dev, &Speaker::public(&ravi_old)).unwrap();
    *local.now.lock().unwrap() += 24 * 3600 + 1;
    u.remove_way(&r, &ravi_dev, &Speaker::public(&ravi_old)).unwrap();
    let now = u.state().unwrap();
    let records = u.records();
    let current = records.len() as u64;
    assert!(!commonty_accounts_core::signin::speaker_ok(&now.signin, &now.names, &r, &Speaker::public(&ravi_old)), "removed");
    let at = ownership::state_at(fleet, &admins, &records, count).unwrap();
    assert_eq!(opened.check(&at, &now, &fleet, &box_key, count).unwrap(), r);
    // as an admin's app asks: at that position, never at another
    let mut judge = ownership::Judge::new(&u, &now, &fleet);
    assert_eq!(judge.owner(&opened, &box_key, count).unwrap(), r);
    assert_eq!(judge.owner(&opened, &box_key, count).unwrap(), r, "and again from the replay kept");
    for other in [0, count - 1, current, current + 1] {
        assert!(judge.owner(&opened, &box_key, other).is_err(), "{other}");
    }
    assert!(judge.owner(&opened, &other_box, count).is_err());

    // the removed key signs a new record now: the controller refuses it at
    // the current position, and it fails there for admins too
    let late = ownership::sign_record(&fleet, &box_key, &r, &ravi_old, current);
    assert!(late.check_current(&now, current, &fleet, &box_key).is_err());
    let at = ownership::state_at(fleet, &admins, &records, current).unwrap();
    assert!(late.check(&at, &now, &fleet, &box_key, current).is_err());
    // backdated to a position when it was still in: the controller takes a
    // record only at its own current position, and admins judge a record
    // only at the position the controller kept beside the box
    let backdated = ownership::sign_record(&fleet, &box_key, &r, &ravi_old, count);
    assert!(backdated.check_current(&now, current, &fleet, &box_key).is_err());
    let at = ownership::state_at(fleet, &admins, &records, current).unwrap();
    assert!(backdated.check(&at, &now, &fleet, &box_key, current).is_err(), "not at the kept position");

    // the recovery root is not a device: its record fails
    let by_root = ownership::sign_record(&fleet, &box_key, &r, &key(6), current);
    assert!(by_root.check_current(&now, current, &fleet, &box_key).is_err());
    // another account's device cannot name ravi
    let framed = ownership::sign_record(&fleet, &box_key, &r, &david_dev, current);
    assert!(framed.check_current(&now, current, &fleet, &box_key).is_err());
    // a record for one box does not pass for another
    let fresh = ownership::sign_record(&fleet, &box_key, &r, &ravi_dev, current);
    assert_eq!(fresh.check_current(&now, current, &fleet, &box_key).unwrap(), r);
    assert!(fresh.check_current(&now, current, &fleet, &Speaker::public(&key(51))).is_err());
}

#[test]
fn a_record_too_large_to_seal_is_refused_and_not_cut() {
    let secret = crypto_box::SecretKey::from([9; 32]);
    let admin = *secret.public_key().as_bytes();
    let mut record = ownership::sign_record(&[1; 32], &[2; 32], &[3; 32], &key(4), 5);
    assert!(ownership::seal(&record, &[admin]).is_ok());
    record.signature = "a".repeat(ownership::PADDED);
    assert!(ownership::seal(&record, &[admin]).unwrap_err().contains("too large"));
    // the longest that fits, and one byte more
    let room = 2 * ownership::PADDED - serde_json::to_vec(&record).unwrap().len();
    record.signature = "a".repeat(room);
    let mut copies = ownership::seal(&record, &[admin]).unwrap();
    assert_eq!(ownership::open(&copies, &secret).unwrap(), record);
    record.signature = "a".repeat(room + 1);
    assert!(ownership::seal(&record, &[admin]).is_err());
    // a copy longer than any this makes is refused before it is opened
    copies[0].ciphertext.insert_str(0, "AAAA");
    assert_eq!(ownership::open(&copies, &secret).unwrap_err(), "ownership copy too large");
}
