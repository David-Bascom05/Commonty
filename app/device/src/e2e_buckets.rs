//! Buckets as the screen makes them (docs/design/buckets.md): a member's
//! device signed up for real against the users Worker's own code and two
//! boxes on this machine.
use crate::buckets::{act, Action};
use crate::device::Device;
use crate::signin::Config;
use crate::testing::{commonty, pin, runtime, ssh_key};
use commonty_accounts::transport::Http;
use commonty_accounts::Speaker;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_keystore::FileStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::boxes::DirStore;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::removed::{RootGate, UsersLog};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::shared::SharedGate;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::Arc;

fn ask(device: &Arc<Device>, action: Value) -> Result<Value, String> {
    let action: Action = serde_json::from_value(action).unwrap();
    act(device, 0, action)
}

#[test]
fn a_bucket_and_its_key_are_made_from_the_screen() {
    let tmp = tempfile::tempdir().unwrap();
    let rt = runtime();
    let (admin, admin_public) = ssh_key(tmp.path());
    let owner = [5; 32];
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [&admin_public] }).to_string()).unwrap();
    let names = SigningKey::from_bytes(&[91; 32]);
    let mut service = Service::new(owner, vec![admin_public.clone()]);
    service.set_mail(Some(MailSide { names: names.clone(), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    let (addr, _service) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let names_key = Speaker::public(&names);
    let admins = vec![admin_public.clone()];
    let boxes = (0..3u8)
        .map(|i| {
            let key = SigningKey::from_bytes(&[70 + i; 32]);
            let public = key.verifying_key().to_bytes();
            let gate = SharedGate::new(public, owner, names_key, Arc::new(Http::new(&url))).remembering_for(0);
            // a fleet box: it takes its members' own uploads and shared spaces
            let disk = Arc::new(DirStore::create(&tmp.path().join(format!("box{i}"))).unwrap());
            let roots = RootGate::new(Box::new(Arc::new(UsersLog::new(&url, owner, admins.clone()).every(0))), 0);
            let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(Arc::new(roots)).with_shared(Arc::new(gate)));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let at = listener.local_addr().unwrap();
            rt.spawn(commonty_storage_net::service::direct(listener, server, key.clone()));
            let path = spec(&public, &[Route::Direct(format!("http://{at}"))]);
            BoxRec { place: crate::testing::place_id(&public), path, region: format!("r{i}"), home: format!("h{i}"), name: format!("box{i}") }
        })
        .collect::<Vec<_>>();
    let dir = tmp.path().join("laptop");
    let device = Arc::new(Device::with_parts(
        &dir,
        Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
        Config {
            transport: Arc::new(Http::new(&url)),
            owner: Some(owner),
            admins,
            boxes,
            mail_url: None,
            mail_keys: vec![],
            names_key: Some(names_key),
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    ));
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let out = commonty(tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    device.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    device.test_sign_up(pin()).unwrap();

    let made = ask(&device, json!({ "do": "make", "name": "my-backups" })).unwrap();
    assert_eq!(made["buckets"], json!(["my-backups"]));
    let again = ask(&device, json!({ "do": "make", "name": "my-backups" })).unwrap_err();
    assert!(again.contains("here already"), "{again}");
    // the second finds the account's record there and makes no other
    let two = ask(&device, json!({ "do": "make", "name": "photos" })).unwrap();
    assert_eq!(two["buckets"], json!(["my-backups", "photos"]));

    // Files shows them as folders, and what is in one
    assert_eq!(ask(&device, json!({ "do": "names" })).unwrap(), json!(["my-backups", "photos"]));
    let record = hex::encode(device.own_record().unwrap());
    let spaces = device.shared_namespaces(&record, commonty_accounts_core::access::Service::Files).unwrap();
    for space in spaces {
        device.with_shared(space, true, |c| { c.put("2025/notes.txt", b"kept", 7).map_err(|e| e.to_string())?; c.commit().map(|_| ()).map_err(|e| e.to_string()) }).unwrap();
    }
    let listed = ask(&device, json!({ "do": "files", "name": "photos" })).unwrap();
    assert_eq!(listed, json!([{ "name": "2025/notes.txt", "size": 4, "time": 7 }]));
    let open = ask(&device, json!({ "do": "open", "name": "photos", "file": "2025/notes.txt" })).unwrap();
    assert_eq!(open["text"], json!("kept"));
    assert!(ask(&device, json!({ "do": "open", "name": "photos", "file": "2025" })).unwrap_err().contains("no such file"));
    let key = ask(&device, json!({ "do": "key", "bucket": "my-backups", "name": "restic", "under": "", "may": "everything" })).unwrap();
    assert!(key["made"]["secret"].as_str().is_some_and(|s| !s.is_empty()));
}
