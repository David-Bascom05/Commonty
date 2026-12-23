// The users Worker and the mail Worker together, each under its local
// harness (core/accounts/worker/src/local.rs; workers/mail/serve.mjs with
// Cloudflare's address API kept in memory): sign-up publishes the names
// table, mail to the new username is taken and sealed to the account's mail
// key, a new device is told once to the confirmed address, a changed address
// is told to the old one, and the invite email carries the invite.
//
// Needs node (NODE, else on PATH) and workers/mail (COMMONTY_MAIL_WORKER,
// else beside this crate in the repository).
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::DEVICE;
use commonty_accounts_worker::local::{pump, serve};
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_mail::keys::{mail_public, mail_secret};
use commonty_mail::sealed::{open, Head, Sealed};
use commonty_mail_box::{Answer, Hold, HttpHold};
use commonty_storage::client::Client;
use commonty_storage::keys::{FileDeviceKey, KeySigner, Keys};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

struct Node(Child);

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Dev(FileDeviceKey);

impl Speaker for Dev {
    fn public(&self) -> Key {
        KeySigner::public(&self.0)
    }
    fn sign(&self, msg: &[u8]) -> [u8; 64] {
        KeySigner::sign(&self.0, msg)
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn notices(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn mail_worker(users_url: &str, notices: &Path, names: &SigningKey, users: &SigningKey) -> (Node, u16) {
    let dir = std::env::var_os("COMMONTY_MAIL_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../workers/mail"));
    let node = std::env::var_os("NODE").unwrap_or_else(|| "node".into());
    let seed = SigningKey::from_bytes(&[33; 32]);
    let mut child = Command::new(node)
        .arg(dir.join("serve.mjs"))
        .envs([
            ("DOMAIN", "commonty.org".to_string()),
            ("NAMES_KEY", hex::encode(names.verifying_key().to_bytes())),
            ("USERS_ORIGIN", users_url.into()),
            ("USERS_KEY", hex::encode(users.verifying_key().to_bytes())),
            ("WORKER_SEED", hex::encode(seed.to_bytes())),
            ("WORKER_KEY", hex::encode(seed.verifying_key().to_bytes())),
            ("NOTICE_FROM", "notices@commonty.org".into()),
            ("LINK_ORIGIN", "https://commonty.org".into()),
            ("CF_ACCOUNT", "acct".into()),
            ("CF_API_TOKEN", "token".into()),
            ("PORT", "0".into()),
            ("NOTICES", notices.display().to_string()),
            ("TEST_EMAIL", "1".into()),
            ("FAKE_CF", "1".into()),
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("node runs workers/mail/serve.mjs");
    // the port it bound itself: one picked here and handed over could be
    // taken by another test in between, which then answered for the Worker
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let node = Node(child);
    let port = lines
        .next()
        .and_then(|l| l.ok()?.strip_prefix("listening ")?.parse().ok())
        .expect("the mail Worker did not start");
    std::thread::spawn(move || lines.for_each(drop));
    (node, port)
}

fn post(url: &str, headers: &[(&str, &str)], body: &[u8]) -> (u16, String) {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let mut r = agent.post(url);
    for (k, v) in headers {
        r = r.header(*k, *v);
    }
    let mut a = r.send(body).unwrap();
    (a.status().as_u16(), a.body_mut().read_to_string().unwrap_or_default())
}

fn ssh_key(dir: &Path) -> (PathBuf, String) {
    let key = dir.join("admin");
    assert!(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "admin", "-f"])
        .arg(&key)
        .status()
        .unwrap()
        .success());
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    (key, public.trim().to_string())
}

// `commonty account first-invite`: the admin key signs an invite for the fleet's key
fn first_invite(u: &Users, admin: &Path, invitee: Key) {
    let st = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: u.owner(),
        seq: Users::next_names_seq(&st, &u.owner()),
        action: Action::Invite(invitee),
        at: 0,
    });
    let mut sign = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-q", "-n", SSH_NAMESPACE, "-f"])
        .arg(admin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    sign.stdin.take().unwrap().write_all(&u.admin_bytes(&act)).unwrap();
    let out = sign.wait_with_output().unwrap();
    assert!(out.status.success());
    let armour = String::from_utf8(out.stdout).unwrap();
    u.submit(vec![u.admin_signed(&act, armour)], json!({})).unwrap();
}

#[test]
fn sign_up_publishes_the_directory_and_notices_reach_confirmed_addresses() {
    let tmp = tempfile::tempdir().unwrap();
    let names = SigningKey::from_bytes(&[91; 32]);
    let users_key = SigningKey::from_bytes(&[92; 32]);
    let notices_file = tmp.path().join("notices");

    // the fleet's key: no one's
    let fleet = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let mut service = Service::new(fleet, vec![admin_public.clone()]);
    service.set_mail(Some(MailSide { names: names.clone(), users: users_key.clone(), link_origin: "https://commonty.org".into() }));
    let (addr, svc) = serve(service).unwrap();
    let (_node, port) = mail_worker(&format!("http://{addr}"), &notices_file, &names, &users_key);
    let mail = format!("http://127.0.0.1:{port}");
    let u = Users::http(&format!("http://{addr}"), fleet, vec![admin_public]);
    let pumped = |at: u64| pump(&svc, &mail, at);

    // the first invite, by the admin key; david joins with it, one device and an address
    let first = invite_key(&new_secret().unwrap());
    first_invite(&u, &admin, Speaker::public(&first));
    u.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david_root = SigningKey::from_bytes(&[4; 32]);
    let david = u.sign_up(&first, "david", &david_root, &laptop, Some("david@example.org")).unwrap();

    // an invite, emailed: david owns the fleet, as the first account
    let secret = new_secret().unwrap();
    let code = invite_code(&secret);
    let ik = invite_key(&secret);
    u.invite(&david, &laptop, &Speaker::public(&ik), Some("ann@example.org"), Some(&code)).unwrap();
    let t = now();
    assert!(pumped(t) >= 3, "the table, and both addresses asked to be confirmed");
    assert!(notices(&notices_file).is_empty(), "nothing to unconfirmed addresses");
    // the invite waits for ann to confirm her address with Cloudflare
    pumped(t);
    assert!(notices(&notices_file).is_empty());
    for e in ["ann@example.org", "david@example.org"] {
        assert_eq!(post(&format!("{mail}/test/confirm?email={e}"), &[], b"").0, 200);
    }
    pumped(t + 10 * 60);
    let sent = notices(&notices_file);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["to"], "ann@example.org");
    assert_eq!(sent[0]["subject"], "You are invited to Commonty");
    assert!(sent[0]["text"].as_str().unwrap().contains(&format!("https://commonty.org/join#{code}")));
    assert!(sent[0]["text"].as_str().unwrap().contains("david invited you"));

    // ann signs up: the name held, the account and a device; her phone
    // publishes the account's mail key
    u.hold(&ik, "ann").unwrap();
    let root = Keys::generate().unwrap();
    let phone_key = FileDeviceKey::from_secret([7; 32]);
    let client = Client::init_keys_with(&tmp.path().join("phone"), "phone", &root, Arc::new(FileDeviceKey::from_secret([7; 32])), commonty_storage::FleetConfig::TOOL).unwrap();
    let phone = Dev(phone_key);
    let ann = u.sign_up(&ik, "ann", root.signer(), &phone, None).unwrap();
    let (gen, keys) = client.ring().current();
    let mail_pub = mail_public(keys).unwrap();
    assert!(u.publish_mail_key(&ann, &phone, gen, &mail_pub).unwrap());
    assert!(!u.publish_mail_key(&ann, &phone, gen, &mail_pub).unwrap(), "only when it moved");
    pumped(now());

    // mail to the new username is taken, sealed to her mail key
    let raw = b"From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: hello\r\n\r\nwelcome ann\r\n";
    let (status, body) = post(
        &format!("{mail}/test/email"),
        &[("x-from", "shop@example.net"), ("x-to", "ann@commonty.org")],
        raw,
    );
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["rejected"], Value::Null);
    let (_, body) = post(
        &format!("{mail}/test/email"),
        &[("x-from", "shop@example.net"), ("x-to", "nobody@commonty.org")],
        raw,
    );
    assert_ne!(serde_json::from_str::<Value>(&body).unwrap()["rejected"], Value::Null, "nobody holds that name");
    let hold = HttpHold::new(&mail, Box::new(FileDeviceKey::from_secret([7; 32])));
    let Answer::Json(list) = hold.call("list", json!({ "account": hex::encode(ann) }), 1 << 20).unwrap() else {
        panic!("a list")
    };
    let item = &list.as_array().unwrap()[0];
    let id = item["id"].as_str().unwrap().to_string();
    let Answer::Bytes(head) = hold.call("get", json!({ "account": hex::encode(ann), "id": id, "part": -1 }), 1 << 20).unwrap() else {
        panic!("a head")
    };
    let mut pieces = Vec::new();
    for part in 0..item["pieces"].as_u64().unwrap() {
        let Answer::Bytes(p) = hold.call("get", json!({ "account": hex::encode(ann), "id": id, "part": part }), 2 << 20).unwrap() else {
            panic!("a piece")
        };
        pieces.push(p);
    }
    let sealed = Sealed { head: Head::decode(&head).unwrap(), pieces };
    let (_, opened) = open(&mail_secret(keys), &sealed).unwrap();
    assert_eq!(opened, raw);

    // a new device: told once, to the confirmed address
    let tablet = SigningKey::from_bytes(&[8; 32]);
    u.add_way(&ann, &phone, &tablet, DEVICE, None).unwrap();
    pumped(now());
    pumped(now() + 10 * 60);
    let devices: Vec<Value> = notices(&notices_file)
        .into_iter()
        .filter(|n| n["subject"] == "A new device signed in to your Commonty account")
        .collect();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0]["to"], "ann@example.org");
    assert!(devices[0]["text"].as_str().unwrap().contains("account ann"));

    // a changed address: the old one is told
    u.change_email(&ann, &phone, 1, "ann.new@example.org").unwrap();
    pumped(now());
    let changed: Vec<Value> = notices(&notices_file)
        .into_iter()
        .filter(|n| n["subject"] == "Is this you?")
        .collect();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0]["to"], "ann@example.org");
    // and nothing went anywhere twice
    pumped(now() + 20 * 60);
    assert_eq!(notices(&notices_file).len(), 3);

    // the ban reaches the mail Worker in the next signed names table: new
    // uploads stop, existing downloads stay
    u.ban_member(&david, &laptop, &ann).unwrap();
    pumped(now() + 40 * 60);
    assert!(hold.call("list", json!({"account":hex::encode(ann)}), 1 << 20).is_ok());
    assert!(hold.call("get", json!({"account":hex::encode(ann),"id":id,"part":-1}), 1 << 20).is_ok());
    assert!(hold.call("alias-make", json!({"account":hex::encode(ann),"name":"new.address"}), 1 << 20).is_err());
    assert!(hold.call("ack", json!({"account":hex::encode(ann),"id":id}), 1 << 20).is_err());
    let (_, body) = post(&format!("{mail}/test/email"), &[("x-from","shop@example.net"),("x-to","ann@commonty.org")], raw);
    assert!(serde_json::from_str::<Value>(&body).unwrap()["rejected"].as_str().unwrap().contains("not accepting"));
}
