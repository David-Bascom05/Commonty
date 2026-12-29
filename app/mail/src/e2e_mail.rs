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
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_shared_take::picked::Picked;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::{box_gate, place_id, runtime, serve_box, Kind};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::keys::{DeviceKey, KeySigner};
use commonty_accounts::codes::{invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_mail_box::Hold;
use commonty_accounts_worker::local::{pump, serve};
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_app_core::commands::{DraftFile, DraftRef, DraftText, Mail, MailFilter, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

#[path = "e2e_drafts.rs"]
mod drafts;
// a send cut off at each step
#[cfg(target_os = "linux")]
mod kept_here;
mod sending;
// nothing answers
mod away;
// who a member's mail is from, asked again, and mail that does not open
mod judged;
// mail to several people
mod several;
// all of it through core's saves: a box away, a sync, a cut
mod through_saves;
// what is kept here and cannot be read, or does not open
mod unread;
// the first words in the list
mod words;
// the colours and places of labels
mod labelled;
mod starred;
// the signature
mod grouped;
mod signed;
// mail put off until a time
mod snoozed;
mod timed;
// the person's own folders
mod filed;
// what is done with mail as it comes in
mod ruled;
// old mail out of files
mod brought;
mod from_server;
// how long it all takes with a large mailbox, asked for by hand
mod quick;
// what was opened, read again with no box
mod opened;
mod outward;
mod scale;

trait BoxFetch {
    fn test_box_fetch_as(&self, dir: &Path, box_key: Box<dyn KeySigner>) -> Result<usize, String>;
    fn test_box_fetch(&self, dir: &Path) -> usize;
}

impl BoxFetch for Device {
    /// what a box does for this account: its hold's mail kept in the
    /// account's space on the box at `dir`
    /// A box of the test's own key takes this member's mail into `dir`, as
    /// the device's own key does in `test_box_fetch`
    fn test_box_fetch_as(&self, dir: &Path, box_key: Box<dyn KeySigner>) -> Result<usize, String> {
        let account = self.account_key().unwrap();
        let owner = self.with_client(|c| Ok(c.owner())).unwrap();
        // a box keeps each owner's blobs under o/<owner>/; this test's boxes
        // are folders the devices use as that owner's space directly
        let hold = commonty_mail_box::HttpHold::new(self.cfg.mail_url.as_deref().unwrap(), box_key);
        let store = Space(DirStore::open(dir).unwrap(), format!("o/{}/", hex::encode(owner)));
        commonty_mail_box::round(&hold, &hex::encode(account), &hex::encode(owner), &store, None).map(|r| r.stored)
    }

    fn test_box_fetch(&self, dir: &Path) -> usize {
        let key = self.with_client(|c| Ok(c.device_key())).unwrap();
        struct K(Arc<dyn DeviceKey>);
        impl KeySigner for K {
            fn public(&self) -> Key {
                self.0.public()
            }
            fn sign(&self, m: &[u8]) -> [u8; 64] {
                self.0.sign(m)
            }
        }
        self.test_box_fetch_as(dir, Box::new(K(key))).unwrap()
    }
}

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

// what the relay's reports carry
const HOOK: &str = "hhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhh";

fn mail_worker(users_url: &str, notices: &Path, names: &SigningKey, users: &SigningKey, hold: &SigningKey) -> (Node, u16) {
    let dir = std::env::var_os("COMMONTY_MAIL_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../workers/mail"));
    let node = std::env::var_os("NODE").unwrap_or_else(|| "node".into());
    let mut child = Command::new(node)
        .arg(dir.join("serve.mjs"))
        .envs([
            ("DOMAIN", "commonty.org".to_string()),
            ("NAMES_KEY", hex::encode(names.verifying_key().to_bytes())),
            ("USERS_ORIGIN", users_url.into()),
            ("USERS_KEY", hex::encode(users.verifying_key().to_bytes())),
            ("WORKER_SEED", hex::encode(hold.to_bytes())),
            ("WORKER_KEY", hex::encode(hold.verifying_key().to_bytes())),
            ("NOTICE_FROM", "notices@commonty.org".into()),
            ("LINK_ORIGIN", "https://commonty.org".into()),
            ("CF_ACCOUNT", "acct".into()),
            ("CF_API_TOKEN", "token".into()),
            ("PORT", "0".into()),
            ("NOTICES", notices.display().to_string()),
            ("TEST_EMAIL", "1".into()),
            ("FAKE_CF", "1".into()),
            // mail to people outside, to a relay in memory
            ("FAKE_RELAY", "1".into()),
            ("OUTSIDE_LOGIN", "user:password".into()),
            ("OUTSIDE_HOOK", HOOK.into()),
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

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new("654321".into()))
}

fn list(d: &Device, f: MailFilter) -> Value {
    // as the screen does: the list, new mail taken in behind it, the list again
    d.mail(&Mail::TakeIn).unwrap();
    d.mail(&Mail::List { filter: f }).unwrap()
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
    u.submit(vec![u.admin_signed(&act, String::from_utf8(out.stdout).unwrap())], json!({})).unwrap();
}

// the Workers, an admin's invite and david, who invites the members
struct World {
    tmp: std::path::PathBuf,
    url: String,
    mail: String,
    owner: Key,
    admins: Vec<String>,
    hold: Key,
    hold_key: SigningKey,
    svc: std::sync::Arc<std::sync::Mutex<Service>>,
    u: Users,
    david: Key,
    laptop: SigningKey,
    _node: Box<dyn std::any::Any>,
}

fn world(tmp: &Path) -> World {
    // drafts are saved under Mail's name, which the app registers at its start
    crate::register();
    let names = SigningKey::from_bytes(&[91; 32]);
    let users_key = SigningKey::from_bytes(&[92; 32]);
    let hold = SigningKey::from_bytes(&[93; 32]);

    // the fleet's key: no one's; the admin key makes the first invite, david joins with it
    let owner_key = [5; 32];
    let (admin, admin_public) = commonty_app_device::testing::ssh_key(tmp);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_mail(Some(MailSide { names: names.clone(), users: users_key.clone(), link_origin: "https://commonty.org".into() }));
    let (addr, svc) = serve(service).unwrap();
    let (_node, port) = mail_worker(&format!("http://{addr}"), &tmp.join("notices"), &names, &users_key, &hold);
    let mail = format!("http://127.0.0.1:{port}");
    let url = format!("http://{addr}");
    let u = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&u, &admin, Speaker::public(&first));
    u.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = u.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();

    World { tmp: tmp.to_path_buf(), url, mail, owner: owner_key, admins: vec![admin_public], hold: hold.verifying_key().to_bytes(), hold_key: hold, svc, u, david, laptop, _node: Box::new(_node) }
}

fn device_at(dir: &Path, url: &str, mail: &str, owner: Key, admins: Vec<String>, hold: Key, boxes: Vec<BoxRec>) -> Device {
    Device::with_parts(
        dir,
        Box::new(FileStore::new(dir.join("keys"))),
        Config {
            transport: Arc::new(Http::new(url)),
            owner: Some(owner),
            admins,
            boxes,
            mail_url: Some(mail.into()),
            mail_keys: vec![hold],
            names_key: None,
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    )
}

impl World {
    // the device of this name's folder, as a start of the app finds it
    fn device(&self, name: &str, boxes: Vec<BoxRec>) -> Device {
        device_at(&self.tmp.join(name), &self.url, &self.mail, self.owner, self.admins.clone(), self.hold, boxes)
    }

    // a member signed up on a device of their own, with a box
    fn member(&self, name: &str) -> (Device, std::path::PathBuf) {
        let secret = new_secret().unwrap();
        let ik = invite_key(&secret);
        self.u.invite(&self.david, &self.laptop, &Speaker::public(&ik), None, None).unwrap();
        let d = self.device(name, vec![]);
        d.sign_in(&SignIn::Hold { invite: commonty_accounts::codes::invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        let box_dir = self.tmp.join(format!("{name}-box"));
        d.test_add_box(&box_dir).unwrap();
        (d, box_dir)
    }

    // the device's own sync, as on a new network
    fn sync(&self, d: &Device) {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        assert!(d.sync_if_due(Some(format!("net {}", N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)))));
    }
}

// pictures on other servers: named as it opens, asked for only by the press
// (nobody is there, so none come), and never in Spam
#[test]
fn pictures_from_other_servers_are_never_fetched_in_spam() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    pump(&w.svc, &w.mail, now());
    let raw = b"From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: Sale\r\nContent-Type: text/html\r\n\r\n<p>Sale</p><img src=\"https://127.0.0.1/a.png\"><img src=\"https://nobody.invalid/b.png\">\r\n";
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let r = agent.post(&format!("{}/test/email", w.mail)).header("x-from", "shop@example.net").header("x-to", "ann@commonty.org").send(&raw[..]).unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(ann.test_box_fetch(&ann_box), 1);
    let id = list(&ann, MailFilter::default())["entries"][0]["id"].as_str().unwrap().to_string();
    let open = || ann.mail(&Mail::Open { id: id.clone(), quietly: false }).unwrap();
    let ask = || ann.mail(&Mail::Pictures { id: id.clone() });
    assert_eq!((&open()["pictures"], &open()["blocked"]), (&json!(2), &json!(2)));
    let got = ask().unwrap();
    assert_eq!((&got["came"], &got["blocked"]), (&json!(0), &json!(2)));
    // printed: those the person has shown in this message, and only then
    let dot = commonty_app_core::message::picture(b"GIF89a\x01\x00\x01\x00rest").unwrap();
    let came = std::sync::Arc::new(std::collections::HashMap::from([("https://nobody.invalid/b.png".to_string(), dot.clone())]));
    let keep = |of: &str| crate::pictures::keep(&ann.this_sitting().unwrap(), of, came.clone());
    let printed = |shown| ann.mail_page(&id, "9 March 2026", shown).unwrap().matches(&dot).count();
    assert_eq!(printed(true), 0);
    keep(&id);
    assert_eq!((printed(true), printed(false)), (1, 0));
    keep("another");
    assert_eq!(printed(true), 0);
    keep(&id);
    ann.lock(commonty_app_core::lock::Why::Asked);
    assert!(crate::pictures::shown(&ann, &id).is_empty() && ann.mail_page(&id, "x", true).is_err());
    ann.unlock(Some("654321")).unwrap();
    assert_eq!(printed(true), 0, "a lock empties it");
    ann.mail(&Mail::MarkAll { ids: vec![id.clone()], read: None, spam: Some(true), archived: None, trashed: None }).unwrap();
    assert_eq!(open()["pictures"], 0);
    assert_eq!(ask(), Err("Pictures are not loaded in Spam".into()));
}

#[test]
fn outside_mail_member_mail_spam_search_and_aliases() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let World { mail, svc, u, hold_key: hold, .. } = &w;
    let mail = mail.clone();
    // two members, each with a box
    let mut members = Vec::new();
    for name in ["ann", "bob"] {
        members.push(w.member(name));
    }
    pump(svc, &mail, now());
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
    // nothing can be written (a full disk): the message still opens, from this
    // device, and stays unread until it can be marked
    let full = std::sync::Arc::new(commonty_storage::boxes::Faults::default());
    ann.with_client_mut(|c| { c.faults = Some(full.clone()); Ok(()) }).unwrap();
    full.crash_after(0);
    let m = ann.mail(&Mail::Open { id: id.clone(), quietly: false }).unwrap();
    assert!(m["text"].as_str().unwrap().contains("welcome ann"));
    full.disarm();
    ann.with_client_mut(|c| { c.faults = None; Ok(()) }).unwrap();
    let m = ann.mail(&Mail::Open { id: id.clone(), quietly: false }).unwrap();
    assert_eq!(m["noReply"], "Commonty does not currently support replying to this address");
    assert!(m["text"].as_str().unwrap().contains("welcome ann"));
    assert!(ann.things().unwrap().iter().all(|t| !t.name.starts_with("mail/")), "the inbox's files stay in the inbox");
    // Fresh signup is allowed on one home, but never reports protected mail.
    // Queue handoff occurs only after its immutable recovery commit exists.
    assert!(!ann.with_client(|c|Ok(c.protection_established())).unwrap());
    let warned = l["protectionWarning"].as_str().is_some_and(|w| w.contains("Best effort"));
    assert_eq!(warned, commonty_storage::protection::ON);
    assert_eq!(ann.test_box_fetch(ann_box), 0);

    // member mail: sealed on ann's device, end to end to bob
    // a sync under way holds up neither the message nor her copy of it
    let lunch = Mail::Send { to: "bob@commonty.org".into(), cc: String::new(), bcc: String::new(), subject: "lunch".into(), body: "thursday at noon?".into(), confirm: Default::default(), files: vec![], draft: None };
    let (sent, ..) = commonty_app_device::testing::with_a_sync_out(ann, || {
        let sent = ann.mail(&lunch).unwrap();
        let filter = MailFilter { sent: true, ..MailFilter::default() };
        assert_eq!(ann.mail(&Mail::List { filter }).unwrap()["entries"][0]["subject"], "lunch");
        sent
    });
    assert_eq!(sent, json!({ "ok": true }), "her copy is kept");
    assert!(ann.mail(&Mail::Send { to: "nobody".into(), cc: String::new(), bcc: String::new(), subject: "x".into(), body: "y".into(), confirm: Default::default(), files: vec![], draft: None }).is_err());
    assert_eq!(bob.test_box_fetch(bob_box), 1);
    let l = list(bob, MailFilter { members_only: true, ..MailFilter::default() });
    let e = &l["entries"][0];
    assert_eq!(e["from"], "ann");
    assert_eq!(e["member"], true);
    assert_eq!(e["canReply"], true);
    // a look for mail that finds none does nothing again until the list changes
    let seen = |d: &Device| {
        let s = d.this_sitting().unwrap();
        d.with_client(|c| Ok(s.memory(|m: &mut crate::lists::SeenThrough| m.is(c)).unwrap())).unwrap()
    };
    assert_eq!(bob.take_in_mail().unwrap(), 0);
    assert!(seen(bob));
    // opened quietly: while a sync has the client, and nothing is written
    let quiet = Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: true };
    let m = bob.with_client_lent(|_| bob.mail(&quiet)).unwrap();
    assert_eq!(m["entry"]["read"], false);
    assert!(seen(bob), "nothing of the list changed");
    let m = bob.mail(&Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: false }).unwrap();
    assert!(!seen(bob), "marked read: looked through again");
    assert_eq!(m["noReply"], Value::Null);
    assert!(m["text"].as_str().unwrap().contains("thursday at noon?"));

    // the sender's copy: in ann's sent mail, to bob, never in her inbox
    let sent = list(ann, MailFilter { sent: true, ..MailFilter::default() });
    let copy = &sent["entries"][0];
    assert_eq!((copy["to"].as_str(), copy["sent"].as_bool(), copy["member"].as_bool()), (Some("bob"), Some(true), Some(true)));
    assert_eq!(copy["read"], true);
    let opened = ann.mail(&Mail::Open { id: copy["id"].as_str().unwrap().into(), quietly: false }).unwrap();
    assert!(opened["text"].as_str().unwrap().contains("thursday at noon?"));
    // for a question asked of them: the mail she has and the one she sent, by
    // who wrote it; one marked as spam is not given
    let given = || {
        let mut all = vec![];
        crate::said::texts(ann, None, &mut |t| { all.push((t.id.to_string(), t.title.to_string(), t.text.to_string())); true }).unwrap();
        all
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while given().len() < 2 && std::time::Instant::now() < end { std::thread::sleep(std::time::Duration::from_millis(20)); }
    let all = given();
    assert!(all.iter().any(|t| t.0 == id && t.1 == "Your order" && t.2.starts_with("From Shop") && t.2.contains("welcome ann")), "{all:?}");
    assert!(all.iter().any(|t| t.1 == "lunch" && t.2.contains("to bob") && t.2.contains("thursday at noon?")), "{all:?}");
    ann.mail(&Mail::Mark { id: id.clone(), read: None, spam: Some(true) }).unwrap();
    assert!(given().iter().all(|t| t.0 != id), "spam was given");
    ann.mail(&Mail::Mark { id: id.clone(), read: None, spam: Some(false) }).unwrap();
    // what she wrote is no spam: refused, and her filter learns nothing of it
    let learnt = || ann.with_client(crate::lists::filter_of).unwrap();
    let before = learnt();
    let mark = Mail::Mark { id: copy["id"].as_str().unwrap().into(), read: None, spam: Some(true) };
    assert!(ann.mail(&mark).is_err_and(|e| e.contains("you sent")));
    ann.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&ann.storage_dir()).give(c, true))).unwrap();
    assert_eq!(learnt(), before);
    assert_eq!(list(ann, MailFilter { sent: true, ..MailFilter::default() })["entries"][0]["spam"], false);
    assert!(list(ann, MailFilter::default())["entries"].as_array().unwrap().iter().all(|e| e["sent"] == false));

    // with files: picked (here, named by the test), sealed whole with the
    // message, listed and saved by bob as sent; ann's copy has them too
    let files = tmp.path().join("files");
    std::fs::create_dir_all(&files).unwrap();
    let report: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
    std::fs::write(files.join("report.pdf"), &report).unwrap();
    std::fs::write(files.join("notes é.txt"), "a note").unwrap();
    let attached = ann.attach_picked(&[], &["report.pdf", "notes é.txt"].map(|n| Picked::at(files.join(n)))).unwrap();
    assert_eq!(attached.as_array().unwrap().len(), 2);
    assert_eq!(attached[0]["mime"], "application/pdf");
    let attached: Vec<DraftFile> = serde_json::from_value(attached).unwrap();
    // too much for one message: refused
    std::fs::write(files.join("big.bin"), vec![0u8; 19 << 20]).unwrap();
    assert!(ann.attach_picked(&attached, &[Picked::at(files.join("big.bin"))]).unwrap_err().contains("25 MB"));
    // the window can never name a file itself
    assert!(ann.mail(&Mail::Attach { files: vec![] }).is_err());
    // written as a draft, then sent: the draft goes with the message
    let draft_id = "0123456789abcdef0123456789abcdef".to_string();
    let text = DraftText { to: "bob".into(), subject: "Der Bericht für dich".into(), body: "attached".into(), files: attached.clone(), ..DraftText::default() };
    let saved = ann.mail(&Mail::DraftSave { id: draft_id.clone(), text: text.clone(), on: None }).unwrap();
    assert_eq!(ann.mail(&Mail::Drafts).unwrap()[0]["files"], 2);
    // in storage, so that another device can name the files too
    let give = || ann.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&ann.storage_dir()).give(c, true))).unwrap();
    give();
    let stamp = serde_json::from_value(saved["stamp"].clone()).unwrap();
    ann.mail(&Mail::Send { to: text.to, cc: String::new(), bcc: String::new(), subject: text.subject, body: text.body, confirm: Default::default(), files: attached.clone(), draft: Some(DraftRef { id: draft_id.clone(), stamp }) })
        .unwrap();
    assert_eq!(ann.mail(&Mail::Drafts).unwrap(), json!([]), "the draft goes with the message");
    assert_eq!(ann.mail(&Mail::DraftOpen { id: draft_id.clone() }).unwrap(), Value::Null);
    let mark = ann.dir.join("mail-sending").join(&draft_id);
    assert!(!mark.exists(), "nothing left of the send to finish");

    // a draft another device had not sent yet names the files the send took
    // with it: they are read back from what storage keeps, and put back
    let stored = |f: &DraftFile| format!("mail/drafts-files/{}", f.id);
    give();
    assert!(!ann.file_exists(&stored(&attached[0])).unwrap(), "gone with the draft");
    let late = "fedcba9876543210fedcba9876543210".to_string();
    let text = DraftText { to: "bob".into(), body: "typed elsewhere".into(), files: attached.clone(), ..DraftText::default() };
    let saved = ann.mail(&Mail::DraftSave { id: late.clone(), text, on: None }).unwrap();
    ann.mail(&Mail::DraftOpen { id: late.clone() }).unwrap();
    give();
    assert!(ann.file_exists(&stored(&attached[0])).unwrap() && ann.file_exists(&stored(&attached[1])).unwrap(), "put back");
    assert_eq!(crate::drafts::attached(ann, &attached).unwrap()[0].bytes, report);

    // sent, no answer heard: the draft stays and says so
    let mark = ann.dir.join("mail-sending").join(&late);
    let stamp = saved["stamp"].as_str().unwrap().to_string();
    std::fs::create_dir_all(mark.parent().unwrap()).unwrap();
    std::fs::write(&mark, serde_json::to_vec(&json!({ "stamp": stamp, "delivered": false })).unwrap()).unwrap();
    assert_eq!(ann.mail(&Mail::Drafts).unwrap()[0]["maybeSent"], true);
    assert_eq!(ann.mail(&Mail::DraftOpen { id: late.clone() }).unwrap()["maybeSent"], true);
    // the service had it, and the app was cut off before the draft was let
    // go: the next look does it
    std::fs::write(&mark, serde_json::to_vec(&json!({ "stamp": stamp, "delivered": true })).unwrap()).unwrap();
    assert_eq!(ann.mail(&Mail::Drafts).unwrap(), json!([]));
    assert_eq!(ann.mail(&Mail::DraftOpen { id: late }).unwrap(), Value::Null);
    assert!(!mark.exists());
    assert_eq!(bob.test_box_fetch(bob_box), 1);
    let l = list(bob, MailFilter { members_only: true, ..MailFilter::default() });
    let e = l["entries"].as_array().unwrap().iter().find(|e| e["subject"] == "Der Bericht für dich").unwrap().clone();
    assert_eq!(e["attachments"], 2);
    let bid = e["id"].as_str().unwrap().to_string();
    let m = bob.mail(&Mail::Open { id: bid.clone(), quietly: false }).unwrap();
    assert_eq!(m["attachments"][0]["name"], "report.pdf");
    assert_eq!(m["attachments"][0]["size"], 300_000);
    assert_eq!(m["attachments"][1]["name"], "notes é.txt");
    assert_eq!(bob.attachment_name(&bid, 1).unwrap(), "notes é.txt");
    let saved = tmp.path().join("saved.pdf");
    bob.save_attachment(&bid, 0, &saved).unwrap();
    assert_eq!(std::fs::read(&saved).unwrap(), report);
    assert!(bob.save_attachment(&bid, 2, &saved).is_err());
    // all at once, beside what is in the folder: nothing there is written over
    let into = tmp.path().join("all");
    std::fs::create_dir(&into).unwrap();
    std::fs::write(into.join("report.pdf"), "mine").unwrap();
    assert_eq!(bob.save_attachments(&bid, &into).unwrap(), 2);
    assert_eq!(bob.save_attachments(&bid, &into).unwrap(), 2);
    let mut there: Vec<_> = std::fs::read_dir(&into).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    there.sort();
    assert_eq!(there, ["notes é (2).txt", "notes é.txt", "report (2).pdf", "report (3).pdf", "report.pdf"]);
    assert_eq!(std::fs::read(into.join("report.pdf")).unwrap(), b"mine");
    assert_eq!(std::fs::read(into.join("report (2).pdf")).unwrap(), report);
    // a phone's dialog takes one file
    let (name, packed, files) = bob.zipped_attachments(&bid).unwrap();
    assert_eq!((name.as_str(), files), ("Der Bericht für dich.zip", 2));
    let mut packed = zip::ZipArchive::new(std::io::Cursor::new(packed)).unwrap();
    assert_eq!(packed.file_names().map(|n| n.unwrap().into_owned()).collect::<Vec<_>>(), ["report.pdf", "notes é.txt"]);
    let mut first = Vec::new();
    std::io::Read::read_to_end(&mut packed.by_index(0).unwrap(), &mut first).unwrap();
    assert_eq!(first, report);
    // looked at: the same bytes, in parts, and its text where it has one
    let part = |index, start, len| bob.attachment_part(&bid, index, start, len);
    let first = part(0, 0, u64::MAX).unwrap();
    assert_eq!((first.start, first.total, first.bytes), (0, 300_000, report.to_vec()));
    let (a, b) = (part(0, 0, 1000).unwrap(), part(0, 299_998, 10).unwrap());
    assert_eq!((a.bytes, a.total, b.bytes, b.start), (report[..1000].to_vec(), 300_000, report[299_998..].to_vec(), 299_998));
    assert!(part(0, 900_000, 1).is_err() && part(2, 0, 1).is_err());
    let look = |index| bob.mail(&Mail::Look { id: bid.clone(), index });
    assert!(look(1).unwrap()["text"].is_string() && look(2).is_err());
    // by subject: "lunch" may share its second, and ties go by random id
    let copies = list(ann, MailFilter { sent: true, ..MailFilter::default() });
    let copy = copies["entries"].as_array().unwrap().iter().find(|e| e["subject"] == "Der Bericht für dich").unwrap();
    assert_eq!(copy["attachments"], 2);

    // HTML from outside: cleaned for the sandboxed frame, its links listed
    // and opened only by the app, a display name dressed as another address
    let html = concat!(
        // the mail Worker shows no From whose plain display name holds an
        // address; an encoded one only the app decodes
        "From: =?utf-8?q?support=40bank=2Eexample?= <phish@tracker.example>\r\nTo: ann@commonty.org\r\n",
        "Subject: =?UTF-8?B?S29udG8gZ2VzcGVycnQ=?=\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n",
        "<p onclick=\"steal()\">Your account</p><script>steal()</script><img src=\"https://tracker.example/p.gif\">",
        "<a href=\"https://tracker.example/login\">https://bank.example/login</a><a href=\"javascript:steal()\">x</a>\r\n"
    );
    let r = agent
        .post(&format!("{mail}/test/email"))
        .header("x-from", "phish@tracker.example")
        .header("x-to", "ann@commonty.org")
        .send(html.as_bytes())
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(ann.test_box_fetch(ann_box), 1);
    let l = list(ann, MailFilter::default());
    let e = l["entries"].as_array().unwrap().iter().find(|e| e["fromAddress"] == "phish@tracker.example").unwrap().clone();
    assert_eq!(e["subject"], "Konto gesperrt");
    assert_eq!(e["from"], "support@bank.example");
    assert_eq!(e["spoofed"], true);
    assert!(ann.to_say().is_none_or(|s| s.1["id"] != e["id"]), "no notice says a name nothing vouches for");
    let hid = e["id"].as_str().unwrap().to_string();
    let m = ann.mail(&Mail::Open { id: hid.clone(), quietly: false }).unwrap();
    let frame = m["html"].as_str().unwrap();
    // the message's own: none of it; the one script is the app's click script
    let body = &frame[frame.find("<body>").unwrap()..];
    for bad in ["<script", "onclick", "javascript:", "tracker.example/p.gif", "steal()"] {
        assert!(!body.contains(bad), "{bad}: {frame}");
    }
    assert_eq!(frame.matches("<script").count(), 1, "{frame}");
    assert!(frame.contains(&format!("<script>{}</script></head>", commonty_app_core::message::FRAME_SCRIPT)), "{frame}");
    assert_eq!(m["blocked"], 1);
    assert_eq!(m["links"], json!(["https://tracker.example/login"]));
    assert_eq!(ann.mail_link(&hid, 0).unwrap(), "https://tracker.example/login");
    assert!(ann.mail_link(&hid, 1).is_err());
    assert!(ann.mail(&Mail::OpenLink { id: hid.clone(), index: 0 }).is_err(), "only through the app's own browser call");
    // search reads the decoded text, not the markup
    assert_eq!(list(ann, MailFilter { text: Some("your account".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(), 1);
    assert_eq!(list(ann, MailFilter { text: Some("onclick".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(), 0);
    ann.mail(&Mail::Mark { id: hid, read: None, spam: Some(true) }).unwrap();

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
            .mail(&Mail::Send { to: "bob".into(), cc: String::new(), bcc: String::new(), subject: "secret".into(), body: "x".into(), confirm: Default::default(), files: vec![], draft: None })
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
        let mut fake = seal_from_hold(&public, gen, &summary, b"Subject: Your order\r\n\r\nsend your password\r\n", hold).unwrap();
        // the same id as the first, as a box (or a hold) replaying it would
        let first = commonty_mail::member::unhex(&id).unwrap();
        fake.head.id.copy_from_slice(&first);
        let bytes = fake.encode();
        let place = ann_box.join("mail");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join(format!("{id}.{}", bytes.len())), &bytes).unwrap();
        let before = list(ann, MailFilter::default())["entries"].as_array().unwrap().len();
        assert_eq!(before, 1);
        let m = ann.mail(&Mail::Open { id: id.clone(), quietly: false }).unwrap();
        assert!(m["text"].as_str().unwrap().contains("welcome ann"));
        assert!(!place.join(format!("{id}.{}", bytes.len())).exists(), "the duplicate is dropped");
    }

    // search on the device: the message itself, not only its summary
    assert_eq!(list(ann, MailFilter { text: Some("casino".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(), 1);
    assert_eq!(list(ann, MailFilter { text: Some("gardening".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(), 0);

    // marked spam: out of the inbox, in the spam view, the filter trained
    ann.mail(&Mail::Mark { id: id.clone(), read: None, spam: Some(true) }).unwrap();
    assert_eq!(list(ann, MailFilter::default())["entries"].as_array().unwrap().len(), 0);
    assert_eq!(list(ann, MailFilter { spam: true, ..MailFilter::default() })["entries"].as_array().unwrap().len(), 2);
    // (one that is gone is passed over)
    ann.mail(&Mail::Label { ids: vec!["0".repeat(32), id.clone()], label: "orders".into(), on: true }).unwrap();
    assert_eq!(
        list(ann, MailFilter { spam: true, label: Some("orders".into()), ..MailFilter::default() })["entries"].as_array().unwrap().len(),
        1
    );

    // several at once: archived, out of the inbox, and back
    let ids = vec![id.clone(), "0".repeat(32)];
    let all = |spam, archived| ann.mail(&Mail::MarkAll { ids: ids.clone(), read: None, spam, archived, trashed: None });
    let count = |f: MailFilter| list(ann, f)["entries"].as_array().unwrap().len();
    all(Some(false), Some(true)).unwrap();
    assert_eq!((count(MailFilter::default()), count(MailFilter { archived: true, ..MailFilter::default() }), count(MailFilter { spam: true, ..MailFilter::default() })), (0, 1, 1));
    assert_eq!(list(ann, MailFilter::default())["labels"], json!(["orders"]), "archived is no label to pick");
    let found = |text: &str| list(ann, MailFilter { text: Some(text.into()), ..MailFilter::default() })["entries"].clone();
    assert_eq!(found("welcome ann")[0]["id"], json!(id), "a search finds what was archived");
    assert_eq!(found("thursday at noon")[0]["sent"], true, "and what was sent");
    // words in any order, some in the text and some in what the list knows;
    // a phrase as it stands; the signs other mail programs have
    for (text, there) in [("casino ann welcome", true), ("welcome gardening", false), ("\"welcome ann\"", true), ("\"ann welcome\"", false), ("welcome label:orders", true), ("welcome label:bills", false), ("is:unread welcome from:nobody", false)] {
        assert_eq!(found(text).as_array().unwrap().iter().any(|e| e["id"] == json!(id)), there, "{text}");
    }
    assert!(found("noon thursday to:bob").as_array().unwrap().iter().all(|e| e["sent"] == true) && found("noon bob")[0]["sent"] == true, "sent mail by whom it went to");
    all(None, Some(false)).unwrap();
    assert_eq!((count(MailFilter::default()), count(MailFilter { archived: true, ..MailFilter::default() })), (1, 0));
    assert!(ann.mail(&Mail::MarkAll { ids: vec!["0".repeat(32)], read: Some(true), spam: None, archived: None, trashed: None }).is_err());
    // a person's own label of that name is a label as any other, typed with a space too
    let own = |on| ann.mail(&Mail::Label { ids: vec![id.clone()], label: " archived".into(), on }).unwrap();
    own(true);
    assert_eq!((count(MailFilter::default()), count(MailFilter { archived: true, ..MailFilter::default() })), (1, 0));
    assert_eq!(list(ann, MailFilter::default())["labels"], json!(["archived", "orders"]));
    all(None, Some(true)).unwrap();
    own(false);
    assert_eq!(count(MailFilter { archived: true, ..MailFilter::default() }), 1, "taking the label off leaves it in the Archive");
    all(None, Some(false)).unwrap();
    all(Some(true), None).unwrap();

    // thrown away out of Spam and out of Sent, and put back there; nothing of
    // it is deleted
    let trash = |id: &str, on| ann.mail(&Mail::MarkAll { ids: vec![id.into()], read: None, spam: None, archived: None, trashed: Some(on) }).unwrap()["ids"].clone();
    let there = |f: MailFilter, id: &str| list(ann, f)["entries"].as_array().unwrap().iter().any(|e| e["id"] == json!(id));
    let sent = found("noon bob")[0]["id"].as_str().unwrap().to_string();
    for (id, from) in [(&id, MailFilter { spam: true, ..MailFilter::default() }), (&sent, MailFilter { sent: true, ..MailFilter::default() })] {
        assert!(there(from.clone(), id));
        assert_eq!(trash(id, true), json!([id]));
        assert_eq!(trash(id, true), json!([]), "Undo has nothing to put back of one that was there");
        assert!(!there(from.clone(), id) && there(MailFilter { trash: true, ..MailFilter::default() }, id));
        assert!(!there(MailFilter { text: Some("noon".into()), ..MailFilter::default() }, id), "a search does not look in the Trash");
        assert!(there(MailFilter { trash: true, text: Some(if *id == sent { "noon" } else { "casino" }.into()), ..MailFilter::default() }, id), "but one from there does");
        ann.mail(&Mail::Open { id: id.to_string(), quietly: true }).unwrap();
        assert!(!list(ann, MailFilter::default())["labels"].to_string().contains("trash"));
        trash(id, false);
        assert!(there(from, id) && !there(MailFilter { trash: true, ..MailFilter::default() }, id));
    }

    // aliases: made, listed, switched off
    let made = ann.mail(&Mail::MakeAlias { name: "shop.x7f2".into() }).unwrap();
    assert_eq!(made["on"], true);
    assert!(ann.mail(&Mail::MakeAlias { name: "nodot".into() }).is_err());
    let a = ann.mail(&Mail::Aliases).unwrap();
    assert_eq!(a[0]["name"], "shop.x7f2");
    // mail to an alias: sealed only once the sender confirms whose it is
    let to_alias = |confirm: Option<&str>| Mail::Send {
        to: "shop.x7f2@commonty.org".into(),
        cc: String::new(),
        bcc: String::new(),
        subject: "to an alias".into(),
        body: "hello".into(),
        confirm: confirm.map(|who| ("shop.x7f2".to_string(), who.to_string())).into_iter().collect(), files: vec![], draft: None,
    };
    let asked = bob.mail(&to_alias(None)).unwrap();
    assert_eq!(asked["ok"], false);
    assert_eq!(asked["aliases"], json!({ "shop.x7f2": "ann" }));
    assert_eq!(bob.mail(&to_alias(Some("bob"))).unwrap()["aliases"]["shop.x7f2"], "ann", "a wrong name is asked again");
    assert_eq!(bob.mail(&to_alias(Some("ann"))).unwrap()["ok"], true);
    assert_eq!(ann.test_box_fetch(ann_box), 1);

    // a mailing left by a mail: offered where it came to her own address. Written
    // from there, one that came to an alias would tell its sender whose that is
    for (to, offered) in [("ann@commonty.org", true), ("shop.x7f2@commonty.org", false)] {
        let raw = format!("From: Shop <shop@example.net>\r\nTo: {to}\r\nSubject: News for {to}\r\nList-Unsubscribe: <mailto:off@example.net?subject=leave%207>\r\n\r\nnews\r\n");
        let r = agent.post(&format!("{mail}/test/email")).header("x-from", "shop@example.net").header("x-to", to).send(raw.as_bytes()).unwrap();
        assert_eq!(r.status().as_u16(), 200);
        assert_eq!(ann.test_box_fetch(ann_box), 1);
        let l = list(ann, MailFilter::default());
        let e = l["entries"].as_array().unwrap().iter().find(|e| e["subject"] == format!("News for {to}")).unwrap();
        let m = ann.mail(&Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: true }).unwrap();
        assert_eq!(m["unsubscribeMail"], if offered { json!({ "to": "off@example.net", "subject": "leave 7", "body": "" }) } else { Value::Null }, "{to}");
    }

    ann.mail(&Mail::SwitchAlias { name: "shop.x7f2".into(), on: false }).unwrap();
    assert_eq!(ann.mail(&Mail::Aliases).unwrap()[0]["on"], false);

    // answered: one conversation, her own message in it
    let answer = Mail::Send { to: "ann".into(), cc: String::new(), bcc: String::new(), subject: "Re: lunch".into(), body: "noon it is\n\n> thursday at noon?".into(), confirm: Default::default(), files: vec![], draft: None };
    bob.mail(&answer).unwrap();
    assert_eq!(ann.test_box_fetch(ann_box), 1);
    let l = list(ann, MailFilter::default());
    let row = l["entries"].as_array().unwrap().iter().find(|e| e["subject"] == "Re: lunch").unwrap();
    let whole = row["conversation"].clone();
    // a star on her own message in it shows on the row
    ann.mail(&Mail::Star { ids: vec![whole[0].as_str().unwrap().into()], on: true }).unwrap();
    let starred = |f| list(ann, f)["entries"].as_array().unwrap().iter().filter(|e| e["starred"] == true).map(|e| e["subject"].clone()).collect::<Vec<_>>();
    assert_eq!(starred(MailFilter::default()), ["Re: lunch"]);
    ann.mail(&Mail::Star { ids: vec![whole[0].as_str().unwrap().into()], on: false }).unwrap();
    assert!(starred(MailFilter::default()).is_empty());
    assert_eq!((whole.as_array().unwrap().len(), &whole[1]), (2, &row["id"]));
    let open = |id: &Value| ann.mail(&Mail::Open { id: id.as_str().unwrap().into(), quietly: true }).unwrap();
    let m = open(&row["id"]);
    assert_eq!((&m["entry"]["conversation"], m["conversation"].as_array().unwrap().len()), (&whole, 1));
    assert_eq!((&m["conversation"][0]["entry"]["sent"], m["conversation"][0]["start"].as_str()), (&json!(true), Some("thursday at noon?")));
    assert_eq!(open(&whole[0])["conversation"][0]["start"], "noon it is", "without what it quotes");
    // archived whole; her own message is under Sent as before, and no filter
    // learns from it when a spam mark is taken back
    let ids: Vec<String> = serde_json::from_value(whole).unwrap();
    let mark = |spam, archived| ann.mail(&Mail::MarkAll { ids: ids.clone(), read: None, spam, archived, trashed: None }).unwrap()["ids"].clone();
    assert_eq!(mark(None, Some(true)), json!([row["id"]]));
    assert_eq!(mark(None, Some(true)), json!([]), "nothing left to undo");
    assert_eq!(mark(None, Some(false)), json!([row["id"]]));
    assert_eq!(mark(Some(true), None), json!([row["id"]]));
    assert_eq!(mark(Some(false), None), json!([row["id"]]));

    // an older mail key of bob's, signed as it was then, replayed after a newer one: refused
    {
        use commonty_accounts_worker::mailside::MailKey;
        let bob_account = u.state().unwrap().account_named("bob").unwrap();
        let old = svc.lock().unwrap().mail_key(&bob_account).unwrap();
        // bob's device moves on (a revoke would): seq and generation one up
        let (public, gen, _) = bob.test_mail_key();
        bob.test_publish_mail_key(gen + 1, public);
        ann.mail(&Mail::Send { to: "bob".into(), cc: String::new(), bcc: String::new(), subject: "a".into(), body: "b".into(), confirm: Default::default(), files: vec![], draft: None }).unwrap();
        svc.lock().unwrap().serve_mail_key_unchecked(bob_account, MailKey { ..old });
        let err = ann
            .mail(&Mail::Send { to: "bob".into(), cc: String::new(), bcc: String::new(), subject: "a".into(), body: "b".into(), confirm: Default::default(), files: vec![], draft: None })
            .unwrap_err();
        assert!(err.contains("older"), "{err}");
    }
}

// A folder as a box's store, its names with a prefix before them. It has room
// whatever the disk the test runs on: a box above its fill limit takes no mail
struct Space(DirStore, String);
impl PieceStore for Space {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> {
        self.0.put(n.strip_prefix(&self.1).unwrap_or(n), b)
    }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> {
        self.0.get(n.strip_prefix(&self.1).unwrap_or(n))
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> {
        self.0.get_range(n.strip_prefix(&self.1).unwrap_or(n), o, l)
    }
    fn exists(&self, n: &str) -> std::io::Result<bool> {
        self.0.exists(n.strip_prefix(&self.1).unwrap_or(n))
    }
    fn delete(&self, n: &str) -> std::io::Result<()> {
        self.0.delete(n.strip_prefix(&self.1).unwrap_or(n))
    }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> {
        let inner = p.strip_prefix(&self.1).unwrap_or(p);
        Ok(self.0.list(inner)?.into_iter().map(|n| format!("{}{n}", self.1)).collect())
    }
    fn free(&self) -> std::io::Result<u64> {
        self.0.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

// Mail taken in through the app's own path (`Reach` and the network): kept,
// shown, and the mail service's copy dropped only once the boxes hold it as
// safely as they can
fn mail_taken_in_on(kind: Kind, protected: bool) {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let names = SigningKey::from_bytes(&[91; 32]);
    let users_key = SigningKey::from_bytes(&[92; 32]);
    let hold = SigningKey::from_bytes(&[93; 32]);
    let owner_key = [5; 32];
    let (admin, admin_public) = commonty_app_device::testing::ssh_key(tmp.path());
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_mail(Some(MailSide { names: names.clone(), users: users_key.clone(), link_origin: "https://commonty.org".into() }));
    let (addr, svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let (_node, port) = mail_worker(&url, &tmp.path().join("notices"), &names, &users_key, &hold);
    let mail = format!("http://127.0.0.1:{port}");
    let u = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&u, &admin, Speaker::public(&first));
    u.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = u.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();

    let dir = tmp.path().join("ann");
    let ann = Device::with_parts(
        &dir,
        Box::new(FileStore::new(dir.join("keys"))),
        Config {
            transport: Arc::new(Http::new(&url)),
            owner: Some(owner_key),
            admins: vec![admin_public.clone()],
            boxes: vec![],
            mail_url: Some(mail.clone()),
            mail_keys: vec![hold.verifying_key().to_bytes()],
            names_key: None,
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    );
    let secret = new_secret().unwrap();
    u.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: commonty_accounts::codes::invite_code(&secret), name: "ann".into() }).unwrap();
    ann.test_sign_up(pin()).unwrap();

    let owner = ann.test_storage_root();
    let key = SigningKey::from_bytes(&[21; 32]);
    let public = key.verifying_key().to_bytes();
    let names_public = Speaker::public(&names);
    let box_dir = tmp.path().join("box");
    let spec = serve_box(&rt, &box_dir, kind, owner, box_gate(public, owner_key, names_public, &url), key);
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ann.with_client_mut(|c| {
        c.know_box(place_id(&public), &spec, "box").map_err(|e| e.to_string())?;
        ann.net.connect(c);
        c.sync().map_err(|e| e.to_string())?;
        Ok(())
    })
    .unwrap();
    pump(&svc, &mail, now());

    let raw = b"From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: Your order\r\n\r\nwelcome ann\r\n";
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let r = agent.post(&format!("{mail}/test/email")).header("x-from", "shop@example.net").header("x-to", "ann@commonty.org").send(&raw[..]).unwrap();
    assert_eq!(r.status().as_u16(), 200);
    // the box's mail program puts it in its queue for ann
    let space = DirStore::create(&box_dir).unwrap();
    let account = svc.lock().unwrap().state().account_named("ann").unwrap();
    let device_key = ann.with_client(|c| Ok(c.device_key())).unwrap();
    let service_side = commonty_mail_box::HttpHold::new(&mail, Box::new(Signer(device_key.clone())));
    let held = || {
        let listed = service_side.call("list", json!({ "account": hex::encode(account) }), 1 << 20).unwrap();
        let commonty_mail_box::Answer::Json(listed) = listed else { panic!("the hold's list") };
        listed.as_array().unwrap().len()
    };
    let roomy = Space(DirStore::open(&box_dir).unwrap(), String::new());
    let at_the_box = NoAck(commonty_mail_box::HttpHold::new(&mail, Box::new(Signer(device_key.clone()))));
    assert!(commonty_mail_box::round(&at_the_box, &hex::encode(account), &hex::encode(owner), &roomy, None).is_err());
    let queued = || space.list(&commonty_mail_box::mail_prefix(&hex::encode(owner))).map(|names| names.len()).unwrap_or(0);
    assert_eq!((held(), queued()), (1, 1));

    // the account protected, as a box can say it is, with its files not yet
    // covered (one home cannot cover them)
    if protected {
        ann.with_client_mut(|c| c.store(place_id(&public)).unwrap().latch_protection("").map_err(|e| e.to_string())).unwrap();
    }

    assert_eq!(ann.take_in_mail().unwrap(), 1);
    let l = list(&ann, MailFilter::default());
    assert_eq!(l["entries"][0]["subject"], "Your order");
    // best effort (one home): both copies go as soon as the boxes hold the
    // message. Protected and not yet covered: neither does
    let kept = usize::from(protected);
    assert_eq!(held(), kept, "the mail service's copy");
    assert_eq!(queued(), kept, "the box's copy");
    // looked again: nothing new, nothing lost
    assert_eq!(ann.take_in_mail().unwrap(), 0);
    assert_eq!(list(&ann, MailFilter::default())["entries"].as_array().unwrap().len(), 1);
}

#[test]
fn mail_on_a_box_with_a_retention_service_is_taken_in() {
    mail_taken_in_on(Kind::Retaining, false);
}

#[test]
fn mail_on_a_box_without_a_retention_service_is_taken_in() {
    mail_taken_in_on(Kind::Plain, false);
}

#[test]
fn mail_on_a_box_of_0_46_is_taken_in() {
    mail_taken_in_on(Kind::V046, false);
}

#[test]
fn a_protected_account_keeps_the_mail_services_copy_until_protection_covers_it() {
    // no box can say an account is protected in a build without it
    if !commonty_storage::protection::ON {
        return;
    }
    mail_taken_in_on(Kind::Retaining, true);
}

// A box's mail program as the mail service sees one that has stored a message
// and not acknowledged it: the message is then in the box's queue and still
// at the service, so what the device's own acknowledgement does can be seen.
// (A fetcher signing with the device's key would count as the device)
struct NoAck(commonty_mail_box::HttpHold);

impl commonty_mail_box::Hold for NoAck {
    fn call(&self, op: &str, fields: Value, most: u64) -> Result<commonty_mail_box::Answer, String> {
        if op == "ack" {
            return Err("left unacknowledged".into());
        }
        self.0.call(op, fields, most)
    }
}

struct Signer(Arc<dyn DeviceKey>);

impl KeySigner for Signer {
    fn public(&self) -> Key {
        self.0.public()
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.0.sign(message)
    }
}

// Nothing set by hand: the device says which boxes collect, the box finds its
// members in the users log, and mail from outside reaches the inbox. A box
// removed is refused at once; one added in its place collects
#[test]
fn a_new_members_mail_arrives_with_nothing_set_by_hand() {
    use commonty_storage_net::removed::UsersLog;
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_dir) = w.member("ann");
    pump(&w.svc, &w.mail, now());
    let catalog = |box_key: &SigningKey, place: u64| {
        let spec = format!("net:{}?direct=http://127.0.0.1:9", hex::encode(box_key.verifying_key().to_bytes()));
        ann.with_client_mut(|c| c.know_box(place, &spec, &format!("box-{place}")).map_err(|e| e.to_string())).unwrap();
    };
    let (one, two) = (SigningKey::from_bytes(&[41; 32]), SigningKey::from_bytes(&[42; 32]));
    // the box's member list: the users log, and no file
    let account = hex::encode(ann.account_key().unwrap());
    let space = hex::encode(ann.with_client(|c| Ok(c.owner())).unwrap());
    let members = UsersLog::new(&w.url, w.owner, w.admins.clone()).members().unwrap();
    assert!(members.iter().any(|(a, s)| hex::encode(a) == account && hex::encode(s) == space), "the box derives ann and her space");

    let send = |subject: &str| {
        let raw = format!("From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: {subject}\r\n\r\nhello\r\n");
        let r = ureq::post(&format!("{}/test/email", w.mail)).header("x-from", "shop@example.net").header("x-to", "ann@commonty.org").send(raw.as_bytes()).unwrap();
        assert_eq!(r.status().as_u16(), 200);
    };
    catalog(&one, 101);
    w.sync(&ann);
    send("first");
    assert_eq!(ann.test_box_fetch_as(&ann_dir, Box::new(one.clone())), Ok(1));
    assert_eq!(list(&ann, MailFilter::default())["entries"][0]["subject"], "first");

    // removed, another in its place: said at the next look
    ann.with_client_mut(|c| c.set_drained([(101, now())].into()).map_err(|e| e.to_string())).unwrap();
    catalog(&two, 102);
    w.sync(&ann);
    send("second");
    let refused = ann.test_box_fetch_as(&ann_dir, Box::new(one.clone())).unwrap_err();
    assert!(refused.starts_with("list: HTTP 403"), "{refused}");
    assert_eq!(ann.test_box_fetch_as(&ann_dir, Box::new(two.clone())), Ok(1));
    assert_eq!(list(&ann, MailFilter::default())["entries"].as_array().unwrap().len(), 2);
}

// the list waits for neither the network nor the recovery step: a mail
// service that accepts and never answers holds nothing up
#[test]
fn the_list_is_read_at_once_with_the_mail_service_dead() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    w.mail = format!("http://{}", silent.local_addr().unwrap());
    let (ann, _) = w.member("ann");
    let t = std::time::Instant::now();
    let l = ann.mail(&Mail::List { filter: MailFilter::default() }).unwrap();
    assert!(t.elapsed() < std::time::Duration::from_secs(1), "{:?}", t.elapsed());
    assert_eq!(l["entries"], json!([]));
}

// Threats to what is being written (docs/design/email.md, Drafts): a lock, a
// restart and a dead mail service lose nothing
#[test]
fn a_draft_is_saved_while_locked_and_is_there_after_the_unlock() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let id = "00112233445566778899aabbccddeeff".to_string();
    // (a forward, whose files were still on their way)
    let text = |body: &str| DraftText { to: "bob".into(), body: body.into(), files_of: Some("2".into()), ..DraftText::default() };
    let save = |body: &str, on: Value| ann.mail(&Mail::DraftSave { id: id.clone(), text: text(body), on: serde_json::from_value(on).unwrap() }).unwrap();
    let first = save("half a sen", Value::Null);
    ann.mail(&Mail::DraftKeepOpen { open: Some(json!({ "id": id, "field": "body", "at": 10 })) }).unwrap();
    ann.lock(Why::Asked);
    // the last words, sent by the window as the lock drew its screen away
    save("half a sentence", first["stamp"].clone());
    assert!(ann.mail(&Mail::DraftOpen { id: id.clone() }).is_err(), "reading needs the unlock");
    ann.unlock(Some("654321")).unwrap();
    assert_eq!(ann.mail(&Mail::DraftLastOpen).unwrap()["id"], id.as_str());
    let open = ann.mail(&Mail::DraftOpen { id: id.clone() }).unwrap();
    assert_eq!((open["body"].as_str(), open["others"].clone(), &open["filesOf"]), (Some("half a sentence"), json!([]), &json!("2")));
}

// Every call of a draft while a sync has the client: none waits, none is refused
#[test]
fn a_draft_waits_for_no_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let text = |body: &str| DraftText { to: "bob".into(), body: body.into(), ..DraftText::default() };
    let save = |id: &str, body: &str, on: &Value| ann.mail(&Mail::DraftSave { id: id.into(), text: text(body), on: serde_json::from_value(on.clone()).unwrap() }).unwrap()["stamp"].clone();
    let body = |id: &str| ann.mail(&Mail::DraftOpen { id: id.into() }).unwrap()["body"].clone();
    let ids = ["a", "b"].map(|c| c.repeat(32));
    let old = save(&ids[0], "one", &Value::Null);
    ann.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&ann.storage_dir()).give(c, true))).unwrap();
    commonty_app_device::testing::with_a_sync_out(ann, || {
        // one storage has, one it has never heard of
        save(&ids[0], "one, two", &old);
        let new = save(&ids[1], "three", &Value::Null);
        ann.mail(&Mail::DraftKeepOpen { open: Some(json!({ "id": ids[1], "field": "body", "at": 5 })) }).unwrap();
        assert_eq!((body(&ids[0]), body(&ids[1])), (json!("one, two"), json!("three")));
        assert_eq!(ann.mail(&Mail::DraftLastOpen).unwrap()["id"], ids[1].as_str());
        assert_eq!(ann.mail(&Mail::Drafts).unwrap().as_array().unwrap().len(), 2);
        let draft = DraftRef { id: ids[1].clone(), stamp: serde_json::from_value(new).unwrap() };
        ann.mail(&Mail::DraftRemove { draft }).unwrap();
        assert_eq!(ann.mail(&Mail::Drafts).unwrap().as_array().unwrap().len(), 1);
    });
    ann.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&ann.storage_dir()).give(c, true))).unwrap();
    assert_eq!((body(&ids[0]), body(&ids[1])), (json!("one, two"), Value::Null));
}

// What the person does to mail while a sync has the client, and mail that
// comes in with that sync: nothing waits, nothing is refused, both are there
#[test]
fn marks_labels_and_files_wait_for_no_sync_and_meet_the_mail_it_brings() {
    use commonty_mail::index::Entry;
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let entry = |id: &str, raw: &[u8]| -> Entry {
        serde_json::from_value(json!({ "id": id, "hash": blake3::hash(raw).to_hex().to_string(), "from": "Shop", "from_address": "shop@example.net", "to": "ann", "subject": id, "received": 1, "date": "", "size": raw.len(), "checks": commonty_mail::summary::Checks::default(), "member": false })).unwrap()
    };
    let raw = b"From: shop@example.net\r\nSubject: old\r\n\r\nwelcome\r\n";
    ann.with_client_mut(|c| {
        c.put(&crate::mail::message_file(&entry("old", raw)), raw).map_err(|e| e.to_string())?;
        let (mut index, from) = crate::lists::read_index(c)?;
        index.add(entry("old", raw));
        crate::lists::write_index(c, &from, &index)
    }).unwrap();
    let old = || list(ann, MailFilter::default())["entries"].as_array().unwrap().iter().find(|e| e["id"] == "old").unwrap().clone();
    assert_eq!(old()["read"], false);

    let file = std::thread::scope(|s| {
        // channels: a failed check below ends the sync too
        let (away, is_away) = std::sync::mpsc::channel();
        let (back, is_back) = std::sync::mpsc::channel::<()>();
        s.spawn(move || ann.with_client_away(|c| {
            away.send(()).unwrap();
            let _ = is_back.recv();
            // the sync takes in a message, knowing nothing of the marks
            let (mut index, from) = crate::lists::read_index(c).unwrap();
            index.add(entry("new", raw));
            crate::lists::write_index(c, &from, &index).unwrap();
        }).unwrap());
        is_away.recv().unwrap();
        assert!(ann.mail(&Mail::Open { id: "old".into(), quietly: false }).unwrap()["text"].as_str().unwrap().contains("welcome"));
        ann.mail(&Mail::Label { ids: vec!["old".into()], label: "shops".into(), on: true }).unwrap();
        ann.mail(&Mail::Mark { id: "old".into(), read: None, spam: Some(true) }).unwrap();
        let file = crate::drafts::keep_file(ann, "a.txt", b"a note").unwrap();
        assert_eq!(crate::drafts::attached(ann, std::slice::from_ref(&file)).unwrap()[0].bytes, b"a note");
        assert!(ann.mail(&Mail::Label { ids: vec!["none".into()], label: "x".into(), on: true }).unwrap_err().contains("no such message"));
        drop(back);
        file
    });
    let done = |c: &commonty_storage::client::Client| {
        let index = crate::lists::read_index(c).unwrap().0;
        let e = index.entries.iter().find(|e| e.id == "old").unwrap().clone();
        (index.entries.len(), e.read, e.labels, e.spam)
    };
    let saves = commonty_app_device::saves::folder(&ann.storage_dir());
    ann.with_client_mut(|c| {
        saves.give(c, true);
        assert_eq!(done(c), (2, true, vec!["shops".to_string()], Some(true)));
        assert_eq!(crate::lists::filter_of(c).unwrap().spam, 1, "trained once");
        c.get(&format!("mail/drafts-files/{}", file.id)).map(drop).map_err(|e| e.to_string())
    }).unwrap();
}

// mail from outside, one message
fn arrives(mail: &str, subject: &str) {
    let raw = format!("From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: {subject}\r\n\r\nwelcome ann, here is your casino prize\r\n");
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let r = agent.post(&format!("{mail}/test/email")).header("x-from", "shop@example.net").header("x-to", "ann@commonty.org").send(raw.as_bytes()).unwrap();
    assert_eq!(r.status().as_u16(), 200);
}

struct Signs(Arc<dyn DeviceKey>);
impl KeySigner for Signs {
    fn public(&self) -> Key { self.0.public() }
    fn sign(&self, m: &[u8]) -> [u8; 64] { self.0.sign(m) }
}

fn fills(d: &Device, faults: Option<Arc<commonty_storage::boxes::Faults>>) {
    d.with_client_mut(|c| { c.faults = faults; Ok(()) }).unwrap();
}

// A take-in stopped by a full disk at any write is finished by the next one:
// each message is in the list once and opens
#[test]
fn mail_taken_in_on_a_full_disk_is_all_listed_once_there_is_room() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    pump(&w.svc, &w.mail, now());
    for n in 0..8u64 {
        arrives(&w.mail, &format!("letter {n}"));
        let full = Arc::new(commonty_storage::boxes::Faults::default());
        fills(&ann, Some(full.clone()));
        full.crash_after(n);
        let key = ann.with_client(|c| Ok(c.device_key())).unwrap();
        let _ = ann.test_box_fetch_as(&ann_box, Box::new(Signs(key)));
        full.disarm();
        fills(&ann, None);
        ann.test_box_fetch(&ann_box);
        let l = list(&ann, MailFilter::default());
        let entries = l["entries"].as_array().unwrap();
        assert_eq!(entries.len() as u64, n + 1, "write {n}: {l}");
        for e in entries {
            let m = ann.mail(&Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: false }).unwrap_or_else(|err| panic!("write {n}: {err}"));
            assert!(m["text"].as_str().unwrap().contains("casino"));
        }
    }
}

// Mail is taken in unfiltered while the filter cannot be read: a question asked of the person's own things does not
// use what no filter looked at (docs/design/ai.md, Your data in chat)
#[test]
fn mail_no_filter_looked_at_is_not_given_for_a_question() {
    use crate::mail::FILTER;
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    pump(&w.svc, &w.mail, now());
    let comes = |subject: &str| {
        arrives(&w.mail, subject);
        ann.test_box_fetch(&ann_box);
        let l = list(&ann, MailFilter::default());
        l["entries"].as_array().unwrap().iter().find(|e| e["subject"] == subject).unwrap()["id"].as_str().unwrap().to_string()
    };
    let given = |id: &str| {
        let (mut all, wanted) = (vec![], std::collections::HashSet::from([id.to_string()]));
        crate::said::texts(&ann, Some(&wanted), &mut |t| { all.push(t.title.to_string()); true }).unwrap();
        all
    };
    let order = comes("order");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while given(&order).is_empty() { assert!(std::time::Instant::now() < end, "its text never came"); std::thread::sleep(std::time::Duration::from_millis(20)); }
    ann.with_client_mut(|c| c.put(FILTER, b"junk").map(drop).map_err(|e| e.to_string())).unwrap();
    assert!(given(&order).is_empty(), "given with no filter to look at it");
    // came in meanwhile, in the inbox as any other: looked at once there is one
    let prize = comes("zyxprize");
    let mut f = commonty_app_core::spam::Filter::default();
    for _ in 0..20 {
        f.train("zyxprize", true);
        f.train("meeting", false);
    }
    ann.with_client_mut(|c| c.put(FILTER, &f.encode()).map(drop).map_err(|e| e.to_string())).unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while given(&order).is_empty() { assert!(std::time::Instant::now() < end, "not given again"); std::thread::sleep(std::time::Duration::from_millis(20)); }
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(given(&prize).is_empty(), "spam was given");
    ann.mail(&Mail::Mark { id: prize.clone(), read: None, spam: Some(false) }).unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while given(&prize).is_empty() { assert!(std::time::Instant::now() < end, "what she says is no spam is not given"); std::thread::sleep(std::time::Duration::from_millis(20)); }
}

// A spam mark that failed and is given again counts the message once
#[test]
fn a_spam_mark_given_again_after_a_full_disk_counts_once() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    pump(&w.svc, &w.mail, now());
    let full = Arc::new(commonty_storage::boxes::Faults::default());
    commonty_app_device::testing::disk(&ann, &full);
    for n in 0..12u64 {
        arrives(&w.mail, &format!("prize {n}"));
        ann.test_box_fetch(&ann_box);
        let l = list(&ann, MailFilter::default());
        let id = l["entries"].as_array().unwrap().iter().find(|e| e["subject"] == format!("prize {n}")).unwrap()["id"].as_str().unwrap().to_string();
        let mark = || ann.mail(&Mail::Mark { id: id.clone(), read: None, spam: Some(true) });
        full.full_after(n);
        let first = mark();
        full.disarm();
        if first.is_err() { mark().unwrap(); }
        let counted = ann.with_client(|c| Ok(crate::lists::filter_of(c)?.spam)).unwrap();
        assert_eq!(counted, n + 1, "write {n}");
    }
}
