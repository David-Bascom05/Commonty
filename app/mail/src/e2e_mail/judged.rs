//! Whom a member's mail is from, when the member list last seen does not say:
//! read again, and while it cannot be, said to be unchecked and judged later.
//! And mail that does not open, or says no time, or was cut inside an emoji.
use super::away::{ann, ANSWERS, REFUSES};
use super::several::{go, keep, second_of, text};
use super::*;
use commonty_app_core::commands::Manage;
use commonty_mail::member::{hex as id_hex, seal_for_member};
use commonty_mail::sealed::{keys_to, public_of, random_id, seal, Sealer};
use commonty_mail::summary::{hold_signed, Envelope, Proof, Summary};

fn all(d: &Device, f: MailFilter) -> Vec<Value> {
    d.mail(&Mail::List { filter: f }).unwrap()["entries"].as_array().unwrap().clone()
}

fn open(d: &Device, e: &Value) -> Value {
    d.mail(&Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: true }).unwrap()
}

// as a box keeps it
fn put(d: &Device, id: &str, bytes: &[u8]) {
    d.with_client(|c| {
        let store = c.store(c.cat.boxes[0].place).unwrap();
        store.put(&format!("mail/{id}.{}", bytes.len()), bytes).map_err(|e| e.to_string())
    })
    .unwrap();
}

#[test]
fn a_new_devices_mail_is_from_its_member_as_soon_as_the_list_can_be_read() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob").0;
    ann.fresh_state().unwrap();
    let desk = second_of(&w, "bob", bob);
    pump(&w.svc, &w.mail, now());
    let send = |body: &str| {
        let t = text("ann", "", "", body);
        go(&desk, &t, keep(&desk, &t)).unwrap();
        ann.test_box_fetch(&away.ann_box);
    };
    // the service answers: the list is read again before anything is said
    send("one");
    ann.mail(&Mail::TakeIn).unwrap();
    let e = &all(ann, MailFilter::default())[0];
    assert_eq!((&e["from"], &e["member"], &e["canReply"]), (&json!("bob"), &json!(true), &json!(true)), "{e}");
    // a phone's notice says it, and can answer it
    let said = ann.to_say().unwrap();
    assert_eq!((said.0, said.1), (e["received"].as_u64().unwrap(), json!({ "id": e["id"], "who": "bob", "subject": e["subject"], "reply": true })));

    // it does not, and the list last seen does not have the next new device
    let third = w.device("third", vec![]);
    let code = third.sign_in(&SignIn::Join { name: "bob".into(), pin: pin() }).unwrap().joining.unwrap().code;
    bob.manage(&Manage::Approve { code }).unwrap();
    assert!(third.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);
    w.sync(&third);
    pump(&w.svc, &w.mail, now());
    third.mail(&Mail::Send { to: "ann".into(), cc: String::new(), bcc: String::new(), subject: "Shed".into(), body: "two".into(), confirm: Default::default(), files: vec![], draft: None }).unwrap();
    ann.test_box_fetch(&away.ann_box);
    away.users(REFUSES);
    let shed = |f: MailFilter| all(ann, f).into_iter().find(|e| e["subject"] == "Shed");
    for _ in 0..2 {
        ann.mail(&Mail::TakeIn).unwrap();
        let e = shed(MailFilter::default()).expect("shown meanwhile");
        assert_eq!((&e["label"], &e["from"], &e["canReply"]), (&json!("unchecked"), &json!(""), &json!(false)));
        assert!(ann.to_say().is_none_or(|s| s.1["id"] != e["id"]), "a notice names nobody before they are checked");
        let m = open(ann, &e);
        assert_eq!((&m["noReply"], m["text"].as_str().unwrap().trim()), (&json!("Sender not checked yet"), "two"));
    }
    // what is done with it meanwhile holds
    let ids = vec![shed(MailFilter::default()).unwrap()["id"].as_str().unwrap().to_string()];
    ann.mail(&Mail::MarkAll { ids: ids.clone(), read: Some(true), spam: None, archived: Some(true), trashed: None }).unwrap();
    ann.mail(&Mail::Label { ids, label: "home".into(), on: true }).unwrap();
    let archive = || MailFilter { archived: true, ..MailFilter::default() };
    assert!(shed(MailFilter::default()).is_none());
    assert_eq!(shed(archive()).unwrap()["label"], "unchecked");
    ann.mail(&Mail::TakeIn).unwrap();
    assert_eq!(shed(archive()).unwrap()["read"], true);
    away.users(ANSWERS);
    // nor is it lost with a full disk, just as it is judged
    let full = Arc::new(commonty_storage::boxes::Faults::default());
    fills(ann, Some(full.clone()));
    full.crash_after(0);
    let _ = ann.mail(&Mail::TakeIn);
    full.disarm();
    fills(ann, None);
    assert_eq!(shed(archive()).unwrap()["read"], true);
    ann.mail(&Mail::TakeIn).unwrap();
    let e = shed(archive()).unwrap();
    assert_eq!((&e["from"], &e["label"], &e["read"]), (&json!("bob"), &json!(""), &json!(true)), "{e}");
    assert!(e["labels"].as_array().unwrap().contains(&json!("home")), "{e}");
    assert_eq!(open(ann, &e)["noReply"], Value::Null);
    // judged once: it is an email of the list now, after a start too
    ann.lock(Why::Asked);
    ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
    ann.mail(&Mail::TakeIn).unwrap();
    assert_eq!(shed(archive()).unwrap()["from"], "bob");
}

#[test]
fn a_removed_devices_mail_is_its_members_with_a_mark_and_a_strangers_is_not() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = &w.member("ann");
    let secret = new_secret().unwrap();
    w.u.invite(&w.david, &w.laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    let bob = w.device("bob", vec![]);
    bob.sign_in(&SignIn::Hold { invite: commonty_accounts::codes::invite_code(&secret), name: "bob".into() }).unwrap();
    let recovery = bob.test_sign_up(pin()).unwrap().recovery.unwrap();
    bob.test_add_box(&w.tmp.join("bob-box")).unwrap();
    let desk = second_of(&w, "bob", &bob);
    pump(&w.svc, &w.mail, now());
    let t = text("ann", "", "", "one");
    go(&desk, &t, keep(&desk, &t)).unwrap();
    ann.test_box_fetch(ann_box);
    // removed before ann's device looks
    let key = desk.test_device_key();
    bob.manage(&Manage::Revoke { key: key.clone(), pin: pin() }).unwrap();
    bob.manage(&Manage::DecideRemoval { key, recovery: recovery.into(), remove: true, pin: pin() }).unwrap();
    // and one that says it is from bob, by a device that never was
    let (public, gen, _) = ann.test_mail_key();
    let said = Summary { to: "ann".into(), subject: "Forged".into(), received: now(), ..Summary::default() };
    let forged = seal_for_member(&public, gen, &bob.account_key().unwrap(), &SigningKey::from_bytes(&[77; 32]), said, b"Subject: Forged\r\n\r\nhi").unwrap();
    put(ann, &id_hex(&forged.head.id), &forged.encode());
    ann.mail(&Mail::TakeIn).unwrap();
    let l = all(ann, MailFilter::default());
    let of = |s: &str| l.iter().find(|e| e["subject"] == s).unwrap_or_else(|| panic!("{s}: {l:?}"));
    let garden = of("Garden");
    assert_eq!((&garden["from"], &garden["label"], &garden["member"], &garden["canReply"]), (&json!("bob"), &json!("removed"), &json!(false), &json!(true)));
    let m = open(ann, garden);
    assert_eq!((&m["entry"]["label"], &m["answer"]["to"], &m["noReply"]), (&json!("removed"), &json!(["bob"]), &Value::Null), "{m}");
    assert!(all(ann, MailFilter { members_only: true, ..MailFilter::default() }).is_empty(), "nobody vouches for it as theirs");
    assert_eq!((&of("Forged")["from"], &of("Forged")["label"], &of("Forged")["canReply"]), (&json!(""), &json!("unverified"), &json!(false)));
}

#[test]
fn mail_that_does_not_open_is_said_and_a_cut_emoji_or_no_time_hides_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let (public, gen, _) = ann.test_mail_key();
    // a subject cut inside an emoji, as the mail service writes it
    let id = random_id().unwrap();
    let outside = |subject: &str, received: &str| {
        let json = format!(r#"{{"from":"Shop","from_address":"shop@example.net","to":"ann","subject":"{subject}"{received},"size":3}}"#).into_bytes();
        let sig = ed25519_dalek::Signer::sign(&w.hold_key, &hold_signed(&id, &public, &json)).to_bytes();
        let e = Envelope { json, proof: Proof::Hold { key: w.hold, sig } };
        let (enc, keys) = keys_to(&public, &id).unwrap();
        let mut s = Sealer::with_keys(id, gen, enc, keys, &e.encode()).unwrap();
        s.write(b"Subject: x\r\n\r\nhi").unwrap();
        s.finish().unwrap()
    };
    let began = now();
    let cut = outside("Sale \\ud83d", "");
    put(ann, &id_hex(&id), &cut.encode());
    // sealed to a key that is not ann's, and one that is no mail at all
    let other = seal(&public_of(&[9; 32]).unwrap(), gen, b"secret words", b"secret words").unwrap();
    put(ann, &id_hex(&other.head.id), &other.encode());
    put(ann, &"ab".repeat(16), b"no mail");
    ann.mail(&Mail::TakeIn).unwrap();
    let l = ann.mail(&Mail::List { filter: MailFilter::default() }).unwrap();
    let e = &l["entries"][0];
    assert_eq!((&e["subject"], &e["from"], &e["fromAddress"]), (&json!("Sale "), &json!("Shop"), &json!("shop@example.net")), "{l}");
    assert!((began..=now()).contains(&e["received"].as_u64().unwrap()), "{e}");
    let said: Vec<&str> = l["notOpened"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    assert_eq!(said.len(), 2, "{l}");
    assert!(said.iter().any(|s| s.starts_with(&id_hex(&other.head.id))) && said.iter().any(|s| s.starts_with(&"ab".repeat(16))), "{said:?}");
    assert!(!l.to_string().contains("secret"));
    // gone from the boxes, it is said no more
    ann.with_client(|c| {
        let store = c.store(c.cat.boxes[0].place).unwrap();
        store.list("mail/").unwrap().iter().for_each(|n| store.delete(n).unwrap());
        Ok(())
    })
    .unwrap();
    ann.mail(&Mail::TakeIn).unwrap();
    assert_eq!(ann.mail(&Mail::List { filter: MailFilter::default() }).unwrap()["notOpened"], json!([]));
}

#[test]
fn a_member_whose_keys_count_began_again_is_written_to_after_a_restart_too() {
    use commonty_app_device::trust;
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = w.member("ann");
    let (bob, _) = &w.member("bob");
    let (public, gen, _) = bob.test_mail_key();
    let to = bob.account_key().unwrap();
    let send = |ann: &Device| ann.mail(&Mail::Send { to: "bob".into(), cc: String::new(), bcc: String::new(), subject: "x".into(), body: "y".into(), confirm: Default::default(), files: vec![], draft: None });
    // the service has this key of bob's, as his device signed it
    let has = |key: Key, seq: u64| {
        let me = bob.with_client(|c| Ok(c.device_key())).unwrap();
        let sig = me.sign(&commonty_accounts_worker::mailside::mail_key_bytes(&w.svc.lock().unwrap().owner(), &to, &me.public(), seq, gen, &key));
        w.svc.lock().unwrap().serve_mail_key_unchecked(to, commonty_accounts_worker::mailside::MailKey { gen, key: hex::encode(key), seq, by: hex::encode(me.public()), sig: hex::encode(sig) });
        pump(&w.svc, &w.mail, now());
    };
    let again = |ann: Device| {
        ann.lock(Why::Asked);
        drop(ann);
        let ann = w.device("ann", vec![]);
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        ann
    };
    has(public, 3);
    send(&ann).unwrap();
    let ann = again(ann);
    has(public, 1);
    send(&ann).unwrap();
    // a key of the same generation that is not the one seen
    let ann = again(ann);
    has([9; 32], 1);
    assert!(send(&ann).unwrap_err().contains("older"));
    has(public, 4);
    send(&ann).unwrap();
    // an earlier version reads its file as ever, and moves its count on; what
    // stands beside another count is not gone by
    let file = ann.dir.join(trust::MAIL_KEYS);
    let rows = trust::read(&ann.dir, trust::MAIL_KEYS, |r: (String, u64, u64)| Some(r)).unwrap();
    assert_eq!(rows, [(hex::encode(to), 4, gen)]);
    let ann = again(ann);
    commonty_storage::kept::write_twice(&file, &serde_json::to_vec(&[(hex::encode(to), 6, gen)]).unwrap()).unwrap();
    assert!(send(&ann).unwrap_err().contains("older"));
    // damaged, it holds nothing up, and is whole again after
    let ann = again(ann);
    for f in commonty_storage::kept::twins(&ann.dir.join(trust::MAIL_KEYS_WHOLE)) {
        std::fs::write(f, b"no rows").unwrap();
    }
    has(public, 7);
    send(&ann).unwrap();
    let whole = trust::read(&ann.dir, trust::MAIL_KEYS_WHOLE, |r: (String, u64, u64, String)| Some(r)).unwrap();
    assert_eq!(whole, [(hex::encode(to), 7, gen, hex::encode(public))]);
}
