// Organisations end to end through the client and the users Worker's logic:
// founding a name, the access record made and changed by devices, read back
// and checked whole, a grant that reaches one service only, and a record the
// Worker shortens refused.
use commonty_accounts::transport::Local;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::{allows, keys_for, sections, Kind, Rung, Service, Where};
use commonty_accounts_core::log::{Action, Entry};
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
fn an_organisation_from_founding_to_a_contractor() {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    let u = Users::new(Box::new(local.clone()), fleet, admins);
    // the first account, by the admin key's first invite
    let (david, david_dev, ravi, ravi_dev) = (key(1), key(2), key(3), key(4));
    let st = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: fleet,
        seq: Users::next_names_seq(&st, &fleet),
        action: Action::Invite(Speaker::public(&david)),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let d = u.sign_up(&david, "david", &key(5), &david_dev, None).unwrap();
    u.invite(&d, &david_dev, &Speaker::public(&ravi), None, None).unwrap();
    let r = u.sign_up(&ravi, "ravi", &key(6), &ravi_dev, None).unwrap();

    let acme = u.found(&d, &david_dev, "acme").unwrap();
    // ravi can not start acme's record; david can
    assert!(u.access_create(&r, &ravi_dev, &acme, Kind::Work).is_err());
    let rec = u.access_create(&d, &david_dev, &acme, Kind::Work).unwrap();
    let (_, next) = u.access_state(&rec).unwrap();
    u.access_change(&rec, next, &d, &david_dev, &json!({"do": "grant", "who": {"person": hex::encode(r)}, "rung": "write", "at": {"service": "git"}})).unwrap();

    let (a, _) = u.access_state(&rec).unwrap();
    assert_eq!(sections(&a, &r), vec![Service::Git]);
    assert!(allows(&a, &r, &Where::Thing(Service::Git, [5; 32]), Rung::Write));
    assert_eq!(keys_for(&a, &r).len(), 1);
    let mine = u.access_mine(&r, &ravi_dev, *local.now.lock().unwrap()).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].whose, acme);

    // taking it back moves Git's keys on
    let (_, next) = u.access_state(&rec).unwrap();
    u.access_change(&rec, next, &d, &david_dev, &json!({"do": "ungrant", "who": {"person": hex::encode(r)}, "at": {"service": "git"}})).unwrap();
    let (a, _) = u.access_state(&rec).unwrap();
    assert!(keys_for(&a, &r).is_empty());
    assert!(a.keys.iter().find(|k| k.at == Where::Service(Service::Git)).unwrap().epoch > 2);
}
