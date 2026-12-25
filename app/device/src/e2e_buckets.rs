//! Buckets as the screen makes them (docs/design/buckets.md): a member's
//! device signed up for real against the users Worker's own code and two
//! boxes on this machine.
use crate::buckets::{act, serve as tick, Action};
use crate::device::Device;
use crate::signin::Config;
use crate::testing::{commonty, pin, runtime, ssh_key};
use commonty_accounts::transport::Http;
use commonty_accounts::Speaker;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn, Step};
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
    let make = |name: &str| {
        let dir = tmp.path().join(name);
        Arc::new(Device::with_parts(
            &dir,
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport: Arc::new(Http::new(&url)),
                owner: Some(owner),
                admins: admins.clone(),
                boxes: boxes.clone(),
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
        ))
    };
    let device = make("laptop");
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

    questions_reach_the_other_device(&device, &make("phone"), key["made"]["id"].as_str().unwrap_or_default());
}

/// A key that asks, asked on the laptop and answered on the phone.
fn questions_reach_the_other_device(laptop: &Arc<Device>, phone: &Arc<Device>, _old: &str) {
    let adding = |s: Step| s.adding.expect("the approving side says what it shows");
    let code = adding(laptop.manage(&Manage::Offer).unwrap()).code;
    phone.sign_in(&SignIn::Add { code: Some(code), pin: pin() }).unwrap();
    laptop.manage(&Manage::Watch).unwrap();
    phone.sign_in(&SignIn::Poll { pin: None }).unwrap();
    laptop.manage(&Manage::Watch).unwrap();
    laptop.manage(&Manage::Allow).unwrap();
    assert!(phone.sign_in(&SignIn::Poll { pin: None }).unwrap().done);

    let view = ask(laptop, json!({ "do": "key", "bucket": "my-backups", "name": "sync", "under": "", "may": "everything", "asks": true })).unwrap();
    let (at, id, secret) = (view["address"].as_str().unwrap().to_string(), view["made"]["id"].as_str().unwrap().to_string(), view["made"]["secret"].as_str().unwrap().to_string());
    let put = |body: &[u8]| put_as(&at, &id, &secret, "/my-backups/a.txt", body);
    assert_eq!(put(b"one"), 200, "adding asks nothing");
    assert_eq!(put(b"two"), 503, "replacing asks");

    // the laptop's own round writes the question; the phone reads it
    tick(laptop, 0).unwrap();
    laptop.sync_now().unwrap().unwrap();
    phone.sync_now().unwrap().unwrap();
    assert_eq!(ask(phone, json!({ "do": "asked" })).unwrap(), json!(1));
    let seen = ask(phone, json!({ "do": "waiting" })).unwrap();
    let q = &seen["waiting"][0];
    assert_eq!(q["key"], json!("sync"));
    assert!(q["what"].as_str().unwrap().starts_with("Replace files in my-backups"), "{q}");
    // Files does not show where they wait
    assert!(phone.personal_things().unwrap().iter().all(|t| !t.name.contains("asks")));

    // an answer that does not name the question whole is dropped, not taken
    let wrong = format!(".commonty/asks/to-{}/stale.json", q["from"].as_str().unwrap());
    let stale = json!({ "id": q["id"], "ends": 1, "what": q["what"], "yes": true });
    laptop.save_file(&wrong, stale.to_string().as_bytes()).unwrap();
    tick(laptop, 0).unwrap();
    assert_eq!(put(b"two"), 503);
    assert!(laptop.personal_things().unwrap().iter().all(|t| !t.name.contains("asks")));
    assert!(laptop.get_file(&wrong).is_err(), "and not left there");

    let after = ask(phone, json!({ "do": "answer", "id": q["id"], "yes": true, "from": q["from"] })).unwrap();
    assert_eq!(after["waiting"], json!([]), "answered once");
    assert_eq!(put(b"two"), 503, "the answer is not here yet");
    phone.sync_now().unwrap().unwrap();
    laptop.sync_now().unwrap().unwrap();
    tick(laptop, 0).unwrap();
    assert_eq!(put(b"two"), 200);

    // and the question is gone from the phone
    laptop.sync_now().unwrap().unwrap();
    phone.sync_now().unwrap().unwrap();
    assert_eq!(ask(phone, json!({ "do": "asked" })).unwrap(), json!(0));
}

/// One PUT signed as an S3 program signs it.
fn put_as(at: &str, id: &str, secret: &str, path: &str, body: &[u8]) -> u16 {
    use commonty_buckets::sigv4::{hash, hmac, signing_key};
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    // the day's date from the days since 1970 (Howard Hinnant's civil_from_days)
    let z = t / 86400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + u64::from(month <= 2);
    let (s, date) = (t % 86400, format!("{year}{month:02}{day:02}"));
    let stamp = format!("{date}T{:02}{:02}{:02}Z", s / 3600, s % 3600 / 60, s % 60);
    let host = at.trim_start_matches("http://");
    let sum = hash(body);
    let signed = "host;x-amz-content-sha256;x-amz-date";
    let canonical = format!("PUT\n{path}\n\nhost:{host}\nx-amz-content-sha256:{sum}\nx-amz-date:{stamp}\n\n{signed}\n{sum}");
    let scope = format!("{date}/us-east-1/s3/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", hash(canonical.as_bytes()));
    let signature = hex::encode(hmac(&signing_key(secret, &date, "us-east-1"), &to_sign));
    let answer = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().new_agent()
        .put(format!("{at}{path}"))
        .header("x-amz-content-sha256", &sum)
        .header("x-amz-date", &stamp)
        .header("authorization", format!("AWS4-HMAC-SHA256 Credential={id}/{scope}, SignedHeaders={signed}, Signature={signature}"))
        .send(body)
        .unwrap();
    answer.status().as_u16()
}
