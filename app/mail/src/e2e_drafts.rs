//! What is typed in Mail through a lock, a crash and a restart, on one
//! device and on two (docs/design/email.md, Drafts). The app that crashes is
//! a process of its own, killed
use super::*;
use commonty_app_core::commands::Manage;

const ID: &str = "00112233445566778899aabbccddeeff";
const OTHER: &str = "ffeeddccbbaa99887766554433221100";

fn draft(d: &Device, id: &str) -> Value {
    d.mail(&Mail::DraftOpen { id: id.into() }).unwrap()
}

// every text of the draft, whichever device typed it
fn texts(d: &Device, id: &str) -> Vec<String> {
    let v = draft(d, id);
    let others = v["others"].as_array().into_iter().flatten();
    let mut all: Vec<String> = std::iter::once(&v).chain(others).filter_map(|t| Some(t["body"].as_str()?.to_string())).collect();
    all.sort();
    all
}

fn drafts(d: &Device) -> usize {
    d.mail(&Mail::Drafts).unwrap().as_array().unwrap().len()
}

fn typed(d: &Device, id: &str, body: &str, on: &Value) -> Value {
    let text = DraftText { to: "bob".into(), subject: "lunch".into(), body: body.into(), ..DraftText::default() };
    let r = d.mail(&Mail::DraftSave { id: id.into(), text, on: on.as_str().map(String::from) }).unwrap();
    assert!(r["stamp"].is_string(), "{r}");
    d.mail(&Mail::DraftKeepOpen { open: Some(json!({ "id": id, "field": "body", "at": body.len() })) }).unwrap();
    r["stamp"].clone()
}

// what waits goes to the boxes, and what they have comes here
fn send(w: &World, d: &Device) {
    let give = || d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    give();
    w.sync(d);
    give();
}

// The app of `crash`: types a letter at a time on the draft as this device
// has it, then `end`: "locked", or "syncing" for a sync that has the client
// from before the first letter and never gives it back
#[test]
fn types_until_killed() {
    let Ok(at) = std::env::var("COMMONTY_TYPES_UNTIL_KILLED") else { return };
    let at: Value = serde_json::from_str(&at).unwrap();
    let s = |k: &str| at[k].as_str().unwrap().to_string();
    crate::register();
    let d = device_at(Path::new(&s("dir")), &s("url"), &s("mail"), serde_json::from_value(at["owner"].clone()).unwrap(), serde_json::from_value(at["admins"].clone()).unwrap(), serde_json::from_value(at["hold"].clone()).unwrap(), vec![]);
    d.unlock(pin().as_deref().map(String::as_str)).unwrap();
    let sync = (s("end") == "syncing").then(|| commonty_app_device::testing::hold_client(&d));
    let had = draft(&d, ID);
    let (mut on, start) = (had["stamp"].clone(), had["body"].as_str().unwrap_or_default().to_string());
    let words = s("words");
    for i in 1..=words.len() {
        on = typed(&d, ID, &format!("{start}{}", &words[..i]), &on);
    }
    if sync.is_none() {
        d.lock(Why::SystemLocked);
        assert!(d.mail(&Mail::DraftOpen { id: ID.into() }).is_err(), "locked");
    }
    println!("\ntyped all");
    loop {
        std::thread::park();
    }
}

// The app started on this device's folder, typed in, and killed
fn crash(w: &World, name: &str, words: &str, end: &str) {
    // This process had the folder first, and keeps it for as long as a device
    // it let go of has a thread at work: the app starts once it is free. Let go
    // of by itself, not by closing: a program started now has a copy of it
    let folder = std::fs::File::open(w.tmp.join(name).join(commonty_app_device::device::STORAGE).join("lock")).unwrap();
    folder.lock().unwrap();
    folder.unlock().unwrap();
    let at = json!({ "dir": w.tmp.join(name), "url": w.url, "mail": w.mail, "owner": w.owner, "admins": w.admins, "hold": w.hold, "words": words, "end": end });
    let mut app = Command::new(std::env::current_exe().unwrap())
        .args(["e2e_mail::drafts::types_until_killed", "--exact", "--nocapture"])
        .env("COMMONTY_TYPES_UNTIL_KILLED", at.to_string())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let said = BufReader::new(app.stdout.take().unwrap()).lines().map_while(Result::ok).any(|l| l == "typed all");
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(said, "the app typed all of it");
}

// the app started again after that. It remembers nothing of the folder; this
// process, which had it before the app that was killed, is made to forget
fn restarted(w: &World, name: &str) -> Device {
    commonty_app_device::saves::folder(&w.tmp.join(name).join(commonty_app_device::device::STORAGE)).look_again();
    let d = w.device(name, vec![]);
    d.unlock(pin().as_deref().map(String::as_str)).unwrap();
    d
}

// ann's laptop, and her phone it approved
fn two(w: &World) -> (Device, Device) {
    let (laptop, _) = w.member("ann");
    let phone = w.device("phone", laptop.test_boxes());
    let code = phone.sign_in(&SignIn::Join { name: "ann".into(), pin: pin() }).unwrap().joining.unwrap().code;
    laptop.manage(&Manage::Approve { code }).unwrap();
    assert!(phone.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);
    (laptop, phone)
}

#[test]
fn a_mail_being_typed_is_there_after_a_lock_a_crash_and_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    drop(w.member("ann"));
    crash(&w, "ann", "Dear Bob", "locked");
    let d = restarted(&w, "ann");
    assert_eq!(d.mail(&Mail::DraftLastOpen).unwrap()["id"], ID, "Mail opens on it");
    let v = draft(&d, ID);
    assert_eq!((v["to"].as_str(), v["subject"].as_str(), v["body"].as_str()), (Some("bob"), Some("lunch"), Some("Dear Bob")));
    drop(d);
    // typed on while a sync never ends, and no lock before the crash
    crash(&w, "ann", ", thursday", "syncing");
    let d = restarted(&w, "ann");
    assert_eq!((texts(&d, ID), drafts(&d)), (vec!["Dear Bob, thursday".into()], 1));
}

#[test]
fn two_devices_that_crash_while_typing_on_one_draft_keep_both_texts() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (laptop, phone) = two(&w);
    typed(&laptop, ID, "Dear Bob", &Value::Null);
    send(&w, &laptop);
    send(&w, &phone);
    assert_eq!(texts(&phone, ID), ["Dear Bob"]);
    drop((laptop, phone));
    // neither has seen what the other types
    crash(&w, "ann", ", the laptop", "locked");
    crash(&w, "phone", ", the phone", "syncing");
    let (laptop, phone) = (restarted(&w, "ann"), restarted(&w, "phone"));
    send(&w, &laptop);
    // the phone hears of the laptop's text while its own still waits
    w.sync(&phone);
    send(&w, &phone);
    send(&w, &laptop);
    let both = ["Dear Bob, the laptop", "Dear Bob, the phone"];
    assert_eq!((texts(&laptop, ID), texts(&phone, ID)), (both.map(String::from).into(), both.map(String::from).into()));
}

#[test]
fn a_draft_sent_or_discarded_is_gone_on_both_devices_and_after_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (bob, _) = w.member("bob");
    let (laptop, phone) = two(&w);
    // the mail service hears of the new members
    pump(&w.svc, &w.mail, now());
    let to_send = typed(&laptop, ID, "Dear Bob", &Value::Null);
    typed(&laptop, OTHER, "never mind", &Value::Null);
    send(&w, &laptop);
    send(&w, &phone);
    assert_eq!((drafts(&laptop), drafts(&phone)), (2, 2));
    let stamp = to_send.as_str().unwrap().to_string();
    laptop
        .mail(&Mail::Send { to: "bob".into(), cc: String::new(), bcc: String::new(), subject: "lunch".into(), body: "Dear Bob".into(), confirm: Default::default(), files: vec![], draft: Some(DraftRef { id: ID.into(), stamp }) })
        .unwrap();
    let discarded = draft(&phone, OTHER)["stamp"].as_str().unwrap().to_string();
    phone.mail(&Mail::DraftRemove { draft: DraftRef { id: OTHER.into(), stamp: discarded } }).unwrap();
    // gone at once where it was done, though no box has heard of it
    assert_eq!((draft(&laptop, ID), draft(&phone, OTHER)), (Value::Null, Value::Null));
    drop((laptop, phone));
    let (laptop, phone) = (restarted(&w, "ann"), restarted(&w, "phone"));
    assert_eq!((draft(&laptop, ID), draft(&phone, OTHER)), (Value::Null, Value::Null), "a restart brings none back");
    for d in [&laptop, &phone, &laptop] {
        send(&w, d);
    }
    assert_eq!((drafts(&laptop), drafts(&phone)), (0, 0));
    drop(bob);
}
