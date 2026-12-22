//! A key list ordered by the users Worker, and a checker that goes by it: a
//! cancelled key stops once the checker has asked.

use commonty_accounts::{transport::Local, Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_limited::list::{Change, Head, KeyList, Seen, Stale, FRESH};
use commonty_accounts_limited::ordered::Order;
use commonty_accounts_worker::{
    service::Service as Worker,
    wire::{Act, SSH_NAMESPACE},
};
use ed25519_dalek::SigningKey;
use serde_json::json;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

#[test]
fn a_checker_goes_by_the_ordered_head() {
    let fleet = Speaker::public(&key(200));
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    *local.now.lock().unwrap() = now;
    local.service.lock().unwrap().set_names_key(key(77));
    let u = Users::new(Box::new(local.clone()), fleet, admins);
    u.set_names_key(Some(Speaker::public(&key(77))));
    let state = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: fleet,
        seq: Users::next_names_seq(&state, &fleet),
        action: Action::Invite(Speaker::public(&key(1))),
        at: 0,
    });
    let signature = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, signature.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let way = key(2);
    let account = u.sign_up(&key(1), "ann", &key(5), &way, None).unwrap();

    let id = [9; 32];
    assert_eq!(u.read_list(&account, &id).unwrap().0, None);
    let order = |list: &KeyList| {
        let head = list.head();
        u.order_list(&account, &way, &id, &Order { number: head.number, digest: head.digest, public: false })
    };
    let ask = |seen: &mut Seen| {
        let (order, at) = u.read_list(&account, &id).unwrap();
        let o = order.unwrap();
        seen.answer(Head { number: o.number, digest: o.digest }, at).map(|_| at)
    };

    // two changes of the list, as a device makes them
    let mut list = KeyList { number: 1, ..KeyList::default() };
    order(&list).unwrap();
    let mut seen = Seen::default();
    let at = ask(&mut seen).unwrap();
    assert_eq!(seen.current(&list, at), Ok(()));
    assert_eq!(seen.current(&list, at + FRESH), Err(Stale::Old));
    let before = list.clone();
    list.number = 2;
    order(&list).unwrap();
    let at = ask(&mut seen).unwrap();
    assert_eq!(seen.current(&before, at), Err(Stale::Changed), "the old list is not gone by");
    assert!(order(&before).is_err(), "nor ordered again");
    assert!(list.apply(&Change::Cancel { id: "nothing".into() }, at).is_err());

    // an answer under another names key is not taken
    u.set_names_key(Some(Speaker::public(&key(78))));
    assert!(u.read_list(&account, &id).is_err());
}
