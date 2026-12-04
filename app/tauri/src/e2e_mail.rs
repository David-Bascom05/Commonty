//! The inbox from end to end, headless: the users service and the mail
//! Worker under their local harnesses (workers/mail/serve.mjs, Cloudflare's
//! address list in memory), two members' app devices, and what a box does
//! for each (commonty-mail-box's round). Mail from outside arrives labelled
//! and cannot be replied to; member mail is sealed on the sender's device and
//! arrives end to end with the sender's username; marks train the spam
//! filter; search reads the messages; aliases are made and switched off.
//!
//! Needs node (NODE, else on PATH) and workers/mail (COMMONTY_MAIL_WORKER,
//! else in the repository).
use crate::device::Device;
use crate::signin::Config;
use commonty_accounts::codes::{invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_core::signin::{Change, Step, Way, DEVICE};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::local::{pump, serve};
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::Act;
use commonty_app_core::commands::{Mail, MailFilter, SignIn};
use commonty_app_keystore::FileStore;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

struct Node(Child);

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn mail_worker(port: u16, notices: &Path, names: &SigningKey, users: &SigningKey, hold: &SigningKey) -> Node {
    let dir = std::env::var_os("COMMONTY_MAIL_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../workers/mail"));
    let node = std::env::var_os("NODE").unwrap_or_else(|| "node".into());
    let child = Command::new(node)
        .arg(dir.join("serve.mjs"))
        .envs([
            ("DOMAIN", "commonty.org".to_string()),
            ("NAMES_KEY", hex::encode(names.verifying_key().to_bytes())),
            ("USERS_KEY", hex::encode(users.verifying_key().to_bytes())),
            ("WORKER_SEED", hex::encode(hold.to_bytes())),
            ("WORKER_KEY", hex::encode(hold.verifying_key().to_bytes())),
            ("NOTICE_FROM", "notices@commonty.org".into()),
            ("LINK_ORIGIN", "https://commonty.org".into()),
            ("CF_ACCOUNT", "acct".into()),
            ("CF_API_TOKEN", "token".into()),
            ("PORT", port.to_string()),
            ("NOTICES", notices.display().to_string()),
            ("TEST_EMAIL", "1".into()),
            ("FAKE_CF", "1".into()),
        ])
        .stdout(Stdio::null())
        .spawn()
        .expect("node runs workers/mail/serve.mjs");
    let started = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(started.elapsed() < Duration::from_secs(20), "the mail Worker did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    Node(child)
}

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new("4321".into()))
}

fn list(d: &Device, f: MailFilter) -> Value {
    d.mail(&Mail::List { filter: f }).unwrap()
}

#[test]
fn outside_mail_member_mail_spam_search_and_aliases() {
    let tmp = tempfile::tempdir().unwrap();
    let names = SigningKey::from_bytes(&[91; 32]);
    let users_key = SigningKey::from_bytes(&[92; 32]);
    let hold = SigningKey::from_bytes(&[93; 32]);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let _node = mail_worker(port, &tmp.path().join("notices"), &names, &users_key, &hold);
    let mail = format!("http://127.0.0.1:{port}");

    let owner = SigningKey::from_bytes(&[5; 32]);
    let owner_key = Speaker::public(&owner);
    let mut service = Service::new(owner_key, vec![]);
    service.set_mail(Some(MailSide { names, users: users_key, link_origin: "https://commonty.org".into() }));
    let (addr, svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let u = Users::http(&url, owner_key, vec![]);
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let st = u.state().unwrap();
    let claim = u.signed(
        &Act::Names(Entry { signer: owner_key, seq: Users::next_names_seq(&st, &owner_key), action: Action::Claim(Name::new(b"david").unwrap()), at: 0 }),
        &owner,
    );
    let w = Way { key: Speaker::public(&laptop), kind: DEVICE };
    let mut reg = u.signed(
        &Act::SignIn(Step { account: owner_key, by: owner_key, seq: 1, change: Change::Register(owner_key, w), proven: true }),
        &owner,
    );
    reg.proof = Some(u.proof(&owner_key, &w, &laptop));
    u.submit(vec![claim, reg], json!({})).unwrap();

    let device = |name: &str| {
        let dir = tmp.path().join(name);
        Device::with_parts(
            &dir,
            Box::new(FileStore::new(dir.join("keys"))),
            Config {
                transport: Arc::new(Http::new(&url)),
                owner: Some(owner_key),
                admins: vec![],
                boxes: vec![],
                mail_url: Some(mail.clone()),
                mail_keys: vec![hold.verifying_key().to_bytes()],
                domain: "commonty.org".into(),
            },
            None,
            None,
        )
    };
    // two members, each with a box
    let mut members = Vec::new();
    for name in ["ann", "bob"] {
        let secret = new_secret().unwrap();
        let ik = invite_key(&secret);
        u.invite(&owner_key, &laptop, &Speaker::public(&ik), None, None).unwrap();
        let code = commonty_accounts::codes::invite_code(&secret);
        let d = device(name);
        d.sign_in(&SignIn::Hold { invite: code, name: name.into() }).unwrap();
        d.sign_in(&SignIn::Create { pin: pin() }).unwrap();
        let box_dir = tmp.path().join(format!("{name}-box"));
        d.test_add_box(&box_dir).unwrap();
        members.push((d, box_dir));
    }
    pump(&svc, &mail, now());
    let (ann, ann_box) = &members[0];
    let (bob, bob_box) = &members[1];

    // from outside: labelled unverified (no sender checks here), no reply
    let raw = b"From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: Your order\r\n\r\nwelcome ann, here is your casino prize\r\n";
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let r = agent
        .post(&format!("{mail}/test/email"))
        .header("x-from", "shop@example.net")
        .header("x-to", "ann@commonty.org")
        .send(&raw[..])
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(ann.test_box_fetch(ann_box), 1);
    let l = list(ann, MailFilter::default());
    let e = &l["entries"][0];
    assert_eq!(e["subject"], "Your order");
    assert_eq!(e["member"], false);
    assert_eq!(e["label"], "unverified");
    assert_eq!(e["canReply"], false);
    assert!(l["addresses"].as_array().unwrap().contains(&json!("ann")));
    let id = e["id"].as_str().unwrap().to_string();
    let m = ann.mail(&Mail::Open { id: id.clone() }).unwrap();
    assert_eq!(m["noReply"], "Commonty does not currently support replying to this address");
    assert!(m["text"].as_str().unwrap().contains("welcome ann"));
    assert!(ann.things().unwrap().iter().all(|t| !t.name.starts_with("mail/")), "the inbox's files stay in the inbox");
    // the box's copy is gone once kept on the device
    assert_eq!(ann.test_box_fetch(ann_box), 0);

    // member mail: sealed on ann's device, end to end to bob
    ann.mail(&Mail::Send { to: "bob@commonty.org".into(), subject: "lunch".into(), body: "thursday at noon?".into(), confirm: None })
        .unwrap();
    assert!(ann.mail(&Mail::Send { to: "nobody".into(), subject: "x".into(), body: "y".into(), confirm: None }).is_err());
    assert_eq!(bob.test_box_fetch(bob_box), 1);
    let l = list(bob, MailFilter { members_only: true, ..MailFilter::default() });
    let e = &l["entries"][0];
    assert_eq!(e["from"], "ann");
    assert_eq!(e["member"], true);
    assert_eq!(e["canReply"], true);
    let m = bob.mail(&Mail::Open { id: e["id"].as_str().unwrap().into() }).unwrap();
    assert_eq!(m["noReply"], Value::Null);
    assert!(m["text"].as_str().unwrap().contains("thursday at noon?"));

    // a lying users service serving bob's mail key as someone else's: refused
    {
        use commonty_accounts_worker::mailside::MailKey;
        let st = u.state().unwrap();
        let bob_account = st.account_named("bob").unwrap();
        let mut s = svc.lock().unwrap();
        let real = s.mail_key(&bob_account).unwrap();
        let forged = MailKey { key: hex::encode([66u8; 32]), ..real.clone() };
        s.serve_mail_key_unchecked(bob_account, forged);
        drop(s);
        let err = ann
            .mail(&Mail::Send { to: "bob".into(), subject: "secret".into(), body: "x".into(), confirm: None })
            .unwrap_err();
        assert!(err.contains("signature") || err.contains("another key"), "{err}");
        svc.lock().unwrap().serve_mail_key_unchecked(bob_account, real);
    }

    // a second message reusing a taken-in id, with other content: dropped
    // unread, the first one intact
    {
        use commonty_mail::summary::{seal_from_hold, Summary};
        let (public, gen, _) = ann.test_mail_key();
        let summary = Summary { to: "ann".into(), subject: "Your order".into(), ..Summary::default() };
        let mut fake = seal_from_hold(&public, gen, &summary, b"Subject: Your order\r\n\r\nsend your password\r\n", &hold).unwrap();
        // the same id as the first, as a box (or a hold) replaying it would
        let first = commonty_mail::member::unhex(&id).unwrap();
        fake.head.id.copy_from_slice(&first);
        let bytes = fake.encode();
        let place = ann_box.join("mail");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join(format!("{id}.{}", bytes.len())), &bytes).unwrap();
        let before = list(ann, MailFilter::default())["entries"].as_array().unwrap().len();
        assert_eq!(before, 1);
        let m = ann.mail(&Mail::Open { id: id.clone() }).unwrap();
        assert!(m["text"].as_str().unwrap().contains("welcome ann"));
        assert!(!place.join(format!("{id}.{}", bytes.len())).exists(), "the duplicate is dropped");
    }

    // search on the device: the message itself, not only its summary
    assert_eq!(list(ann, MailFilter { text: Some("casino".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(), 1);
    assert_eq!(list(ann, MailFilter { text: Some("gardening".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(), 0);

    // marked spam: out of the inbox, in the spam view, the filter trained
    ann.mail(&Mail::Mark { id: id.clone(), read: None, spam: Some(true) }).unwrap();
    assert_eq!(list(ann, MailFilter::default())["entries"].as_array().unwrap().len(), 0);
    assert_eq!(list(ann, MailFilter { spam: true, ..MailFilter::default() })["entries"].as_array().unwrap().len(), 1);
    ann.mail(&Mail::Label { id: id.clone(), label: "orders".into(), on: true }).unwrap();
    assert_eq!(
        list(ann, MailFilter { spam: true, label: Some("orders".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(),
        1
    );

    // aliases: made, listed, switched off
    let made = ann.mail(&Mail::MakeAlias { name: "shop.x7f2".into() }).unwrap();
    assert_eq!(made["on"], true);
    assert!(ann.mail(&Mail::MakeAlias { name: "nodot".into() }).is_err());
    let a = ann.mail(&Mail::Aliases).unwrap();
    assert_eq!(a[0]["name"], "shop.x7f2");
    // mail to an alias: sealed only once the sender confirms whose it is
    let to_alias = |confirm: Option<&str>| Mail::Send {
        to: "shop.x7f2@commonty.org".into(),
        subject: "to an alias".into(),
        body: "hello".into(),
        confirm: confirm.map(String::from),
    };
    let asked = bob.mail(&to_alias(None)).unwrap();
    assert_eq!(asked["ok"], false);
    assert_eq!(asked["aliasOf"], "ann");
    assert_eq!(bob.mail(&to_alias(Some("bob"))).unwrap()["aliasOf"], "ann", "a wrong name is asked again");
    assert_eq!(bob.mail(&to_alias(Some("ann"))).unwrap()["ok"], true);
    assert_eq!(ann.test_box_fetch(ann_box), 1);

    ann.mail(&Mail::SwitchAlias { name: "shop.x7f2".into(), on: false }).unwrap();
    assert_eq!(ann.mail(&Mail::Aliases).unwrap()[0]["on"], false);

    // an older mail key of bob's, signed as it was then, replayed after a newer one: refused
    {
        use commonty_accounts_worker::mailside::MailKey;
        let bob_account = u.state().unwrap().account_named("bob").unwrap();
        let old = svc.lock().unwrap().mail_key(&bob_account).unwrap();
        // bob's device moves on (a revoke would): seq and generation one up
        let (public, gen, _) = bob.test_mail_key();
        bob.test_publish_mail_key(gen + 1, public);
        ann.mail(&Mail::Send { to: "bob".into(), subject: "a".into(), body: "b".into(), confirm: None }).unwrap();
        svc.lock().unwrap().serve_mail_key_unchecked(bob_account, MailKey { ..old });
        let err = ann
            .mail(&Mail::Send { to: "bob".into(), subject: "a".into(), body: "b".into(), confirm: None })
            .unwrap_err();
        assert!(err.contains("older"), "{err}");
    }
}
