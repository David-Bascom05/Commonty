// A device set up from the recovery key that reaches only boxes of another
// home (through the relay) joins the newest account, which the Worker holds,
// not the older one those boxes still have; and the Worker is told at once.
use commonty_storage::account::ACCOUNT;
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{AccountService, Client};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct Worker {
    account: Mutex<Vec<u8>>,
    told: Mutex<Vec<Vec<u8>>>,
}

impl AccountService for Worker {
    fn newest(&self) -> Vec<Vec<u8>> {
        vec![self.account.lock().unwrap().clone()]
    }
    fn tell(&self, account: &[u8]) {
        self.told.lock().unwrap().push(account.to_vec());
    }
}

fn recovered(dir: &TempDir, name: &str, key: &str, far: &Arc<MemStore>) -> Client {
    let mut c = Client::recover(&dir.path().join(name), name, key).unwrap();
    c.attach(200, "eu", "away", "far", far.clone());
    c
}

#[test]
fn a_recovered_device_joins_the_newest_account_through_the_relay() {
    let dir = TempDir::new().unwrap();
    let (mut laptop, key) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let home = Arc::new(MemStore::new(1 << 40));
    let far = Arc::new(MemStore::new(1 << 40));
    laptop.attach(100, "us", "house", "home", home.clone());
    laptop.attach(200, "eu", "away", "far", far.clone());
    laptop.put("a", b"1").unwrap();
    laptop.sync().unwrap();
    // the far box is left with this account; a phone joins at home since
    let older = far.get(ACCOUNT).unwrap();
    let mut phone = Client::recover(&dir.path().join("phone"), "phone", &key).unwrap();
    phone.attach(100, "us", "house", "home", home.clone());
    phone.sync().unwrap();
    let newest = home.get(ACCOUNT).unwrap();
    assert_ne!(older, newest);
    far.put(ACCOUNT, &older).unwrap();
    let phone_key = phone.device_key().public();

    // without the Worker's copy the far box's older chain is extended: a
    // branch without the phone, which the relay refuses
    let mut stale = recovered(&dir, "stale", &key, &far);
    stale.sync().unwrap();
    assert!(stale.account().member(&phone_key).is_none());

    // with it, the newest: the phone stays, the new device is added after it
    far.put(ACCOUNT, &older).unwrap();
    let worker = Arc::new(Worker {
        account: Mutex::new(newest.clone()),
        told: Mutex::new(vec![]),
    });
    let mut away = recovered(&dir, "away", &key, &far);
    away.account_service = Some(worker.clone());
    away.put("b", b"2").unwrap();
    away.sync().unwrap();
    let acc = away.account().clone();
    assert!(acc.member(&phone_key).is_some(), "the phone was dropped");
    assert!(acc.member(&away.device_key().public()).is_some());
    let newest_acc = commonty_storage::account::Account::decode(&newest).unwrap();
    assert!(
        acc.extends(&newest_acc),
        "not an extension of the Worker's chain"
    );
    let told = worker.told.lock().unwrap().clone();
    assert_eq!(told.last(), Some(&acc.encode()), "the Worker was not told");
    assert_eq!(far.get(ACCOUNT).unwrap(), acc.encode());
    // and it saved through the far box
    assert!(!far.list("pieces/").unwrap().is_empty());
    assert_eq!(away.get("b").unwrap(), b"2");
}
