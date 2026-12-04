// A new device approved through a mailbox (the users Worker's) rather than a
// box: it knows no box, holds its key outside its folder, and gets the boxes
// from the approval, sealed to it and bound to the code. And ways in that
// are not devices join the account and can be revoked.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{finish_join_in, request_join_in, Client};
use commonty_storage::keys::{DeviceKey, FileDeviceKey, KeySigner};
use std::sync::Arc;
use tempfile::TempDir;

fn held(seed: u8) -> Arc<dyn DeviceKey> {
    Arc::new(FileDeviceKey::from_secret([seed; 32]))
}

fn owner_with_box(tmp: &TempDir, b: &Arc<MemStore>) -> Client {
    let (mut c, _recovery) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
    c.attach(1, "r", "h", "box", b.clone());
    c.put("notes.txt", b"kept").unwrap();
    c.save().unwrap();
    c.sync().unwrap();
    c
}

#[test]
fn a_device_that_knows_no_box_joins_through_the_mailbox() {
    let tmp = TempDir::new().unwrap();
    let b = Arc::new(MemStore::new(1 << 30));
    let mut laptop = owner_with_box(&tmp, &b);
    let mailbox = MemStore::new(1 << 20);
    let mailbox: Arc<dyn PieceStore> = Arc::new(mailbox);
    let dir = tmp.path().join("phone");
    let key = held(9);
    let code = request_join_in(&dir, "phone", key.as_ref(), mailbox.as_ref()).unwrap();
    let connect = |_: &commonty_storage::catalog::BoxRec, _| Some(b.clone() as Arc<dyn PieceStore>);
    let early = finish_join_in(&dir, key.clone(), mailbox.as_ref(), &connect);
    assert!(early.is_err(), "not approved yet");
    assert!(dir.join("joining").exists());

    let approved = laptop.approve_in(&code, Some(mailbox.clone())).unwrap();
    assert_eq!(approved.name, "phone");
    assert_eq!(approved.sign, key.public());
    let (mut phone, fp) = finish_join_in(&dir, key.clone(), mailbox.as_ref(), &connect).unwrap();
    assert_eq!(fp, approved.fingerprint);
    assert_eq!(phone.get("notes.txt").unwrap(), b"kept");
    assert!(!dir.join("device-key").exists(), "the key stays where it is held");
    // the one-time request, answer and box list are gone from the mailbox
    assert!(mailbox.list("").unwrap().is_empty(), "{:?}", mailbox.list(""));
    phone.put("from-phone.txt", b"hi").unwrap();
    phone.save().unwrap();
    phone.sync().unwrap();
    laptop.sync().unwrap();
    assert_eq!(laptop.get("from-phone.txt").unwrap(), b"hi");
}

#[test]
fn a_changed_box_list_is_refused() {
    let tmp = TempDir::new().unwrap();
    let b = Arc::new(MemStore::new(1 << 30));
    let mut laptop = owner_with_box(&tmp, &b);
    let mailbox: Arc<dyn PieceStore> = Arc::new(MemStore::new(1 << 20));
    let dir = tmp.path().join("phone");
    let key = held(9);
    let code = request_join_in(&dir, "phone", key.as_ref(), mailbox.as_ref()).unwrap();
    laptop.approve_in(&code, Some(mailbox.clone())).unwrap();
    let name = commonty_storage::client::join_mailbox_name(&dir).unwrap();
    let mut boxes = mailbox.get(&format!("{name}.boxes")).unwrap();
    let last = boxes.len() - 1;
    boxes[last] ^= 1;
    mailbox.delete(&format!("{name}.boxes")).unwrap();
    mailbox.put(&format!("{name}.boxes"), &boxes).unwrap();
    let connect = |_: &commonty_storage::catalog::BoxRec, _| Some(b.clone() as Arc<dyn PieceStore>);
    assert!(finish_join_in(&dir, key, mailbox.as_ref(), &connect).is_err());
}

#[test]
fn a_way_in_joins_the_account_opens_it_and_is_revoked() {
    let tmp = TempDir::new().unwrap();
    let b = Arc::new(MemStore::new(1 << 30));
    let mut laptop = owner_with_box(&tmp, &b);
    let way = FileDeviceKey::from_secret([3; 32]);
    laptop
        .add_member("security key", way.public(), way.seal_public())
        .unwrap();
    // its key opens the generation from the account the box holds
    let account = commonty_storage::account::Account::decode(
        &b.get(commonty_storage::account::ACCOUNT).unwrap(),
    )
    .unwrap();
    assert!(account.member(&way.public()).is_some());
    let ring = account.ring(&way.seal_public(), &|s| way.unseal(s));
    assert!(ring.current().1 == laptop.ring().current().1);
    laptop.revoke("security key").unwrap();
    let account = commonty_storage::account::Account::decode(
        &b.get(commonty_storage::account::ACCOUNT).unwrap(),
    )
    .unwrap();
    assert!(account.member(&way.public()).is_none());
}

#[test]
fn a_revoked_device_is_not_let_back_in_by_its_old_request() {
    let tmp = TempDir::new().unwrap();
    let b = Arc::new(MemStore::new(1 << 30));
    let mut laptop = owner_with_box(&tmp, &b);
    let mailbox: Arc<dyn PieceStore> = Arc::new(MemStore::new(1 << 20));
    let dir = tmp.path().join("phone");
    let key = held(9);
    let code = request_join_in(&dir, "phone", key.as_ref(), mailbox.as_ref()).unwrap();
    let name = commonty_storage::client::join_mailbox_name(&dir).unwrap();
    let request = mailbox.get(&name).unwrap();
    laptop.approve_in(&code, Some(mailbox.clone())).unwrap();
    let connect = |_: &commonty_storage::catalog::BoxRec, _| Some(b.clone() as Arc<dyn PieceStore>);
    finish_join_in(&dir, key.clone(), mailbox.as_ref(), &connect).unwrap();
    laptop.revoke("phone").unwrap();
    // the stolen phone puts its old request back and someone types the old code
    mailbox.put(&name, &request).unwrap();
    let err = laptop.approve_in(&code, Some(mailbox.clone())).unwrap_err();
    assert!(err.to_string().contains("before"), "{err}");
    assert!(laptop.account().member(&key.public()).is_none());
}
