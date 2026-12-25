// An account with a temporary device (the Commonty USB), for the storage
// Worker's tests to read:
// `cargo run --example temporary_fixture > workers/storage/fixture-temporary.json`
use commonty_storage::account::ACCOUNT;
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use commonty_storage::keys::Keys;
use commonty_storage_net::wire::hex;
use serde_json::json;
use std::sync::Arc;

fn main() {
    let dir = tempfile::TempDir::new().unwrap();
    let keys = Keys::from_master([11; 32]);
    let store = Arc::new(MemStore::new(1 << 40));
    let rec = BoxRec { place: 1, path: "mem:1".into(), region: "r".into(), home: "h".into(), name: "b".into() };
    let mut laptop = Client::create(&dir.path().join("laptop"), "laptop", keys.clone()).unwrap();
    laptop.clock = Some(1_000_000);
    laptop.attach(rec.place, &rec.region, &rec.home, &rec.name, store.clone());
    laptop.sync().unwrap();
    let usb = dir.path().join("usb");
    let code = request_join(&usb, "Commonty USB", store.clone(), &rec).unwrap();
    laptop.approve_temporary(&code, None).unwrap();
    let (usb, _) = finish_join(&usb, store.clone()).unwrap();
    let out = json!({
        "owner": hex(&keys.owner()),
        "usb": hex(&usb.device_key().public()),
        "until": 1_000_000 + commonty_storage::account::TEMPORARY_LIFE,
        "account": hex(&store.get(ACCOUNT).unwrap()),
    });
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}
