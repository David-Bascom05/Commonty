//! Mail to several people (docs/design/email.md, Sending): each has it once,
//! whatever stops in between and whichever device goes on; nobody in Bcc is
//! named to anyone else.
use super::sending::{count, heard, AFTER_ONE, LOSE_ANSWER, LOSE_REQUEST};
use super::*;
use commonty_app_core::commands::Manage;
use commonty_app_core::message;
use commonty_mail::keys::secret_for;
use commonty_mail::sealed::{open, Sealed};
use std::sync::atomic::Ordering;

pub(super) const ID: &str = "abababababababababababababababab";

pub(super) fn text(to: &str, cc: &str, bcc: &str, body: &str) -> DraftText {
    DraftText { to: to.into(), cc: cc.into(), bcc: bcc.into(), subject: "Garden".into(), body: body.into(), ..DraftText::default() }
}

pub(super) fn keep(d: &Device, t: &DraftText) -> DraftRef {
    let on = d.mail(&Mail::DraftOpen { id: ID.into() }).unwrap()["stamp"].as_str().map(String::from);
    let saved = d.mail(&Mail::DraftSave { id: ID.into(), text: t.clone(), on, now: true }).unwrap();
    DraftRef { id: ID.into(), stamp: saved["stamp"].as_str().unwrap_or_else(|| panic!("{saved}")).into() }
}

pub(super) fn go(d: &Device, t: &DraftText, draft: DraftRef) -> Result<Value, String> {
    let t = t.clone();
    d.mail(&Mail::Send { to: t.to, cc: t.cc, bcc: t.bcc, subject: t.subject, body: t.body, confirm: Default::default(), files: t.files, draft: Some(draft) })
}

// the draft as the window opens it again, sent as it stands
pub(super) fn again(d: &Device) -> Result<Value, String> {
    let v = d.mail(&Mail::DraftOpen { id: ID.into() }).unwrap();
    let t: DraftText = serde_json::from_value(v.clone()).unwrap();
    go(d, &t, DraftRef { id: ID.into(), stamp: v["stamp"].as_str().unwrap().into() })
}

pub(super) fn receive((d, dir): &(Device, PathBuf)) {
    d.test_box_fetch(dir);
    d.mail(&Mail::TakeIn).unwrap();
}

fn the_one(d: &Device, sent: bool) -> Value {
    let l = list(d, MailFilter { sent, ..MailFilter::default() });
    let e: Vec<_> = l["entries"].as_array().unwrap().iter().filter(|e| e["subject"] == "Garden").collect();
    assert_eq!(e.len(), 1, "{l}");
    d.mail(&Mail::Open { id: e[0]["id"].as_str().unwrap().into(), quietly: true }).unwrap()
}

#[test]
fn a_mail_to_several_arrives_once_after_a_stop_between_two_copies() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let others: Vec<_> = ["bob", "carol", "frank"].map(|n| w.member(n)).into();
    pump(&w.svc, &w.mail, now());
    let t = text("bob, carol", "frank", "", "at ten");
    crate::send::stop::after(ann, 2);
    let draft = keep(ann, &t);
    assert_eq!(go(ann, &t, draft).unwrap_err(), "stopped");
    // bob is written down; carol has it and that is not. They take it in
    let open = ann.mail(&Mail::DraftOpen { id: ID.into() }).unwrap();
    assert_eq!((open["begun"]["had"][0]["name"].as_str(), open["begun"]["had"].as_array().unwrap().len(), open["body"].as_str()), (Some("bob"), 1, Some("at ten")));
    others.iter().for_each(receive);
    // other words cannot go to the rest
    let now_says = DraftText { body: "at noon".into(), ..serde_json::from_value(open.clone()).unwrap() };
    let draft = DraftRef { id: ID.into(), stamp: open["stamp"].as_str().unwrap().into() };
    assert!(go(ann, &now_says, draft).unwrap_err().contains("other words"));
    assert_eq!(again(ann).unwrap(), json!({ "ok": true }));
    others.iter().for_each(receive);
    for (d, _) in &others {
        assert_eq!(count(d, false, "Garden"), 1);
    }
    assert_eq!(the_one(ann, true)["people"], json!({ "to": ["bob", "carol"], "cc": ["frank"], "bcc": [] }));
    assert_eq!(ann.mail(&Mail::Drafts).unwrap(), json!([]));
}

// a second device that knows the draft as it was before the first sent it
pub(super) fn second(w: &World, ann: &Device) -> Device {
    second_of(w, "ann", ann)
}

pub(super) fn second_of(w: &World, name: &str, ann: &Device) -> Device {
    // into storage, as the app's uploader does
    ann.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&ann.storage_dir()).give(c, true))).unwrap();
    w.sync(ann);
    let desk = w.device("desk");
    let code = desk.sign_in(&SignIn::Join { name: name.into(), pin: pin() }).unwrap().joining.unwrap().code;
    ann.manage(&Manage::Approve { code }).unwrap();
    assert!(desk.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);
    w.sync(&desk);
    desk
}

// `first` goes from one device and is stopped once bob has it; `then` goes
// from another that has not heard of it, and then the first goes on
fn once_from_two_devices(first: &DraftText, then: &DraftText) {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let others: Vec<_> = ["bob", "carol"].map(|n| w.member(n)).into();
    let draft = keep(ann, first);
    let desk = second(&w, ann);
    pump(&w.svc, &w.mail, now());
    crate::send::stop::after(ann, 1);
    assert_eq!(go(ann, first, draft).unwrap_err(), "stopped");
    others.iter().for_each(receive);
    let open = desk.mail(&Mail::DraftOpen { id: ID.into() }).unwrap();
    assert!(open["begun"].is_null() && open["body"] == "at ten", "it knows the draft and no more: {open}");
    let changed = keep(&desk, then);
    assert_eq!(go(&desk, then, changed).unwrap(), json!({ "ok": true }));
    others.iter().for_each(receive);
    assert_eq!(count(&others[0].0, false, "Garden"), 1);
    // and the first goes on with it too, knowing nothing of the second
    assert_eq!(again(ann).unwrap(), json!({ "ok": true }));
    others.iter().for_each(receive);
    for (d, _) in &others {
        assert_eq!(count(d, false, "Garden"), 1);
    }
}

#[test]
fn a_mail_to_several_goes_on_from_a_second_device_and_arrives_once() {
    let t = text("bob", "carol", "", "at ten");
    once_from_two_devices(&t, &t);
}

#[test]
fn a_mail_to_several_cut_to_one_on_a_second_device_arrives_once() {
    once_from_two_devices(&text("bob, carol", "", "", "at ten"), &text("bob", "", "", "at ten"));
}

#[test]
fn a_mail_to_one_made_one_to_several_on_a_second_device_arrives_once() {
    let (one, both) = (text("bob", "", "", "at ten"), text("bob", "carol", "", "at ten"));
    once_from_two_devices(&one, &both);
}

#[test]
fn nobody_in_bcc_is_named_in_anothers_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let real = w.mail.clone();
    let (proxy, _, all) = heard(real.clone());
    w.mail = proxy;
    let (ann, _) = &w.member("ann");
    w.mail = real;
    let who = ["bob", "carol", "dorothea", "evelyn"];
    let others: Vec<_> = who.map(|n| w.member(n)).into();
    pump(&w.svc, &w.mail, now());
    let t = text("bob", "carol", "dorothea evelyn", "at ten");
    let draft = keep(ann, &t);
    assert_eq!(go(ann, &t, draft).unwrap(), json!({ "ok": true }));
    let all = all.lock().unwrap();
    assert_eq!(all.len(), 4);
    let secret = ["dorothea", "evelyn"];
    for ((name, (d, _)), (asked, bytes)) in who.iter().zip(&others).zip(all.iter()) {
        let sealed = Sealed::decode(bytes).unwrap();
        let key = d.with_client(|c| secret_for(c.ring(), sealed.head.gen).ok_or("no key".to_string())).unwrap();
        let (summary, raw) = open(&key, &sealed).expect("theirs to open");
        for part in [&summary[..], &raw[..], &bytes[..], asked.as_bytes()] {
            let said = String::from_utf8_lossy(part).to_lowercase();
            assert!(secret.iter().all(|s| s == name || !said.contains(s)), "{name}'s copy: {said}");
        }
        let people = message::people(&raw);
        assert_eq!((people.to, people.cc), (vec!["bob@commonty.org".to_string()], vec!["carol@commonty.org".to_string()]));
        assert_eq!(people.bcc, if secret.contains(name) { vec![format!("{name}@commonty.org")] } else { vec![] });
    }
    drop(all);
    others.iter().for_each(receive);
    // answering all: the sender and the rest, never oneself nor one in Bcc
    let of = |to: &[&str], cc: &[&str]| json!({ "to": to, "cc": cc, "bcc": [] });
    assert_eq!(the_one(&others[0].0, false)["answerAll"], of(&["ann"], &["carol"]));
    assert_eq!(the_one(&others[1].0, false)["answerAll"], of(&["ann", "bob"], &[]));
    let hers = the_one(&others[2].0, false);
    assert_eq!((&hers["answerAll"], &hers["people"]["bcc"], &hers["answer"]), (&of(&["ann", "bob"], &["carol"]), &json!(["dorothea"]), &of(&["ann"], &[])));
    // the sender sees all of them, and answers those everyone sees
    let sent = the_one(ann, true);
    assert_eq!((&sent["people"]["bcc"], &sent["answerAll"], &sent["answer"]), (&json!(secret), &of(&["bob"], &["carol"]), &of(&["bob"], &[])));
    assert_eq!(sent["entry"]["to"], "bob, carol, dorothea, evelyn");
}

#[test]
fn a_mail_that_reached_some_goes_to_the_rest_only() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let real = w.mail.clone();
    let (proxy, lose, all) = heard(real.clone());
    w.mail = proxy;
    let (ann, _) = &w.member("ann");
    w.mail = real;
    let others: Vec<_> = ["bob", "carol", "frank"].map(|n| w.member(n)).into();
    pump(&w.svc, &w.mail, now());
    // wrong names are all said, and nothing went
    let t = text("bob, nobody", "noone", "", "at ten");
    let why = go(ann, &t, keep(ann, &t)).unwrap_err();
    assert!(why.contains("nobody, noone are not members"), "{why}");
    let many = text(&(0..51).map(|i| format!("p{i}")).collect::<Vec<_>>().join(","), "", "", "x");
    assert!(go(ann, &many, keep(ann, &many)).unwrap_err().contains("at most 50"));
    assert_eq!(all.lock().unwrap().len(), 0);
    // to several without a draft there is nothing to go on from
    let bare = Mail::Send { to: "bob, carol".into(), cc: String::new(), bcc: String::new(), subject: "x".into(), body: "y".into(), confirm: Default::default(), files: vec![], draft: None };
    assert!(ann.mail(&bare).unwrap_err().contains("not saved"));

    // the first request is lost: the rest wait, nobody has it
    let t = text("bob, carol, frank", "", "", "at ten");
    lose.store(LOSE_REQUEST, Ordering::SeqCst);
    let waits = json!({ "ok": true, "waits": true });
    assert_eq!(go(ann, &t, keep(ann, &t)).unwrap(), waits);
    // bob has it, and carol's answer is lost
    crate::send::stop::after(ann, 1);
    assert_eq!(again(ann).unwrap_err(), "stopped");
    lose.store(LOSE_ANSWER + AFTER_ONE, Ordering::SeqCst);
    assert_eq!(again(ann).unwrap(), waits);
    let row = &ann.mail(&Mail::Drafts).unwrap()[0];
    assert_eq!((&row["had"], row["to"].as_str(), row["maybeSent"].as_bool()), (&json!(["bob"]), Some("bob, carol, frank"), Some(true)));
    assert_eq!(the_one(ann, true)["people"]["to"], json!(["bob"]), "Sent names who has it");
    let before = all.lock().unwrap().len();
    assert_eq!(again(ann).unwrap(), json!({ "ok": true }));
    assert_eq!(all.lock().unwrap().len() - before, 2, "bob is not sent it again");
    others.iter().for_each(receive);
    for (d, _) in &others {
        assert_eq!(count(d, false, "Garden"), 1);
    }
    assert_eq!(the_one(ann, true)["people"]["to"], json!(["bob", "carol", "frank"]), "one copy, naming all");
}

// it went to one, no answer was heard, and another was added
#[test]
fn a_mail_to_one_made_one_to_several_reaches_the_first_once() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let real = w.mail.clone();
    let (proxy, lose, _) = heard(real.clone());
    w.mail = proxy;
    let (ann, _) = &w.member("ann");
    w.mail = real;
    let others: Vec<_> = ["bob", "carol"].map(|n| w.member(n)).into();
    pump(&w.svc, &w.mail, now());
    let t = text("bob", "", "", "at ten");
    lose.store(LOSE_ANSWER, Ordering::SeqCst);
    assert_eq!(go(ann, &t, keep(ann, &t)).unwrap()["waits"], true);
    others.iter().for_each(receive);
    let both = DraftText { cc: "carol".into(), ..t };
    let draft = keep(ann, &both);
    // and that stops too, before it is written down that bob has it
    crate::send::stop::after(ann, 1);
    assert_eq!(go(ann, &both, draft).unwrap_err(), "stopped");
    assert_eq!(again(ann).unwrap(), json!({ "ok": true }));
    others.iter().for_each(receive);
    for (d, _) in &others {
        assert_eq!(count(d, false, "Garden"), 1);
    }
}

// what main before this reads of a draft and of Sent
#[test]
fn an_older_version_reads_the_draft() {
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Was {
        to: String,
        subject: String,
        body: String,
        files: Vec<DraftFile>,
    }
    #[derive(serde::Deserialize)]
    struct Kept {
        #[serde(flatten)]
        text: Was,
        #[serde(default)]
        at: u64,
    }
    let mut t = text("bob, carol", "frank", "dorothea", "at ten");
    t.begun = Some(commonty_app_core::commands::Begun { words: "00".into(), had: vec![Default::default()] });
    let old: Kept = serde_json::from_slice(&serde_json::to_vec(&t).unwrap()).unwrap();
    assert_eq!((old.text.to.as_str(), old.text.subject.as_str(), old.text.body.as_str(), old.text.files.len(), old.at), ("bob, carol", "Garden", "at ten", 0, 0));
    // and a mail to one is saved as it was
    let one = serde_json::to_value(text("bob", "", "", "x")).unwrap();
    assert_eq!(one, json!({ "to": "bob", "subject": "Garden", "body": "x", "files": [] }));
}
