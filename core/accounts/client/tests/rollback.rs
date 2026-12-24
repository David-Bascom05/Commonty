// What a device has seen only moves forward: the shared content heads it
// keeps, and the access records it remembers across restarts.
use commonty_accounts::transport::Local;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::Where;
use commonty_accounts_core::content::Head;
use commonty_accounts_worker::content::{Namespace, Receipt, Request, Version};
use commonty_accounts_worker::service::Service as Worker;
use ed25519_dalek::SigningKey;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn device() -> Users {
    let fleet = Speaker::public(&key(200));
    let u = Users::new(Box::new(Local::new(Worker::new(fleet, vec![]))), fleet, vec![]);
    u.set_names_key(Some(Speaker::public(&key(77))));
    u
}

fn head() -> Head {
    Head { sequence: 5, ciphertext: [5; 32], blob_root: [4; 32], blob_bytes: 1, blob_count: 1, logical: [3; 32],
        protected: [0; 32], keyset: Where::Everything, epoch: 3, generation: 2, names: 7, access: 9, deleted: false }
}

/// A head as the users service gives it, signed by its writer and the names key
fn receipt(u: &Users, head: &Head, previous: u8) -> Receipt {
    let writer = key(1);
    let namespace = Namespace { record: "11".repeat(32), service: "files".into(), thing: "22".repeat(32) };
    let mut request = Request { namespace, account: hex::encode([2; 32]), by: hex::encode(Speaker::public(&writer)), at: 1,
        previous: hex::encode([previous; 32]), operation: "edit".into(), version: Version::from_head(head), signature: String::new() };
    request.signature = hex::encode(writer.sign(&request.bytes(&u.owner())));
    let mut r = Receipt { request, settings: None, signature: String::new() };
    r.signature = hex::encode(key(77).sign(&r.bytes(&u.owner())));
    r
}

#[test]
fn a_shared_head_once_seen_is_never_replaced_by_an_older_or_another() {
    let u = device();
    let seen = receipt(&u, &head(), 4);
    u.remember_content(std::slice::from_ref(&seen)).unwrap();
    assert_eq!(u.content_seen(), vec![seen.clone()]);
    u.remember_content(std::slice::from_ref(&seen)).expect("the same head again");

    // an older one a device kept is passed over
    let older = receipt(&u, &Head { sequence: 4, ciphertext: [4; 32], ..head() }, 3);
    u.remember_content(&[older]).unwrap();
    assert_eq!(u.content_seen(), vec![seen.clone()]);

    let next = Head { sequence: 6, ciphertext: [6; 32], ..head() };
    let refused = [
        ("another head at the same place", receipt(&u, &Head { ciphertext: [9; 32], ..head() }, 4)),
        ("a next head that follows another one", receipt(&u, &next, 9)),
        ("an older key epoch", receipt(&u, &Head { epoch: 2, ..next }, 5)),
        ("an older generation", receipt(&u, &Head { generation: 1, ..next }, 5)),
        ("older names", receipt(&u, &Head { names: 6, ..next }, 5)),
        ("older access", receipt(&u, &Head { access: 8, ..next }, 5)),
    ];
    for (what, r) in refused {
        assert!(u.remember_content(&[r]).is_err(), "{what}");
        assert_eq!(u.content_seen(), vec![seen.clone()], "{what}");
    }

    let next = receipt(&u, &next, 5);
    u.remember_content(std::slice::from_ref(&next)).unwrap();
    assert_eq!(u.content_seen(), vec![next]);
}

#[test]
fn what_a_device_remembers_of_an_access_record_only_moves_forward() {
    let u = device();
    let at = |n: u64, head: &str| vec![([1; 32], n, head.to_string())];
    u.remember_access(&at(2, "two"));
    assert_eq!(u.access_seen(), at(2, "two"));
    u.remember_access(&at(1, "one"));
    u.remember_access(&at(2, "another"));
    assert_eq!(u.access_seen(), at(2, "two"));
    u.remember_access(&at(3, "three"));
    assert_eq!(u.access_seen(), at(3, "three"));
}
