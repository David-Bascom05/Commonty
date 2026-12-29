//! Nothing answers, neither the services nor a box: Mail is read and written
//! as ever, and what is sent goes by itself once the mail service answers.
use super::several::{again, go, keep, receive, text, ID};
use super::*;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

pub(super) const ANSWERS: u8 = 0;
pub(super) const REFUSES: u8 = 1;
// taken, and never answered: a line that is there and carries nothing
const SILENT: u8 = 2;
// cut at the question for a member's mail key, and at no other
const NO_KEYS: u8 = 3;
// the mail service has too many waiting for bob, and none for another
const BOB_FULL: u8 = 4;

// a service behind a line that can be cut
fn line(to: &str) -> (String, Arc<AtomicU8>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let how = Arc::new(AtomicU8::new(ANSWERS));
    let (to, is) = (to.trim_start_matches("http://").to_string(), how.clone());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for from in listener.incoming().flatten() {
            match is.load(Ordering::SeqCst) {
                ANSWERS | NO_KEYS | BOB_FULL => {}
                SILENT => {
                    held.push(from);
                    continue;
                }
                _ => continue,
            }
            let there = TcpStream::connect(&to).unwrap();
            let (mut asks, mut on, now) = (from.try_clone().unwrap(), there.try_clone().unwrap(), is.clone());
            std::thread::spawn(move || {
                let mut some = [0; 1 << 14];
                while let Ok(n @ 1..) = std::io::Read::read(&mut asks, &mut some) {
                    if now.load(Ordering::SeqCst) == NO_KEYS && some[..n].windows(13).any(|w| w == b"/v1/mail-key/") {
                        let _ = asks.shutdown(std::net::Shutdown::Both);
                        break;
                    }
                    let has = |what: &[u8]| some[..n].windows(what.len()).any(|w| w == what);
                    if now.load(Ordering::SeqCst) == BOB_FULL && has(b"POST /mail/deliver") && has(b"bob") {
                        let _ = asks.write_all(b"HTTP/1.1 429 Too Many Requests\r\ncontent-length: 4\r\nconnection: close\r\n\r\nfull");
                        let _ = asks.shutdown(std::net::Shutdown::Write);
                        while let Ok(1..) = std::io::Read::read(&mut asks, &mut some) {}
                        break;
                    }
                    if on.write_all(&some[..n]).is_err() {
                        break;
                    }
                }
                let _ = on.shutdown(std::net::Shutdown::Write);
            });
            let (mut there, mut from) = (there, from);
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut there, &mut from);
                let _ = from.shutdown(std::net::Shutdown::Write);
            });
        }
    });
    (url, how)
}

pub(super) struct Away {
    pub(super) lines: [Arc<AtomicU8>; 2],
    pub(super) ann_box: PathBuf,
}

impl Away {
    pub(super) fn go(&self, how: u8) {
        self.lines.iter().for_each(|l| l.store(how, Ordering::SeqCst));
        std::fs::rename(&self.ann_box, self.ann_box.with_extension("away")).unwrap();
    }
    /// the users service alone
    pub(super) fn users(&self, how: u8) {
        self.lines[0].store(how, Ordering::SeqCst);
    }
    pub(super) fn back(&self) {
        std::fs::rename(self.ann_box.with_extension("away"), &self.ann_box).unwrap();
        self.lines.iter().for_each(|l| l.store(ANSWERS, Ordering::SeqCst));
    }
}

pub(super) fn ann(w: &mut World) -> (Device, Away) {
    let real = (w.url.clone(), w.mail.clone());
    let ((url, users), (mail, hold)) = (line(&real.0), line(&real.1));
    (w.url, w.mail) = (url, mail);
    let (ann, ann_box) = w.member("ann");
    (w.url, w.mail) = real;
    (ann, Away { lines: [users, hold], ann_box })
}

fn quick<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let began = Instant::now();
    let out = f();
    println!("{what:<40} {:>8.1} ms", began.elapsed().as_secs_f64() * 1000.0);
    // (far under any wait for an answer, with room for a busy machine)
    assert!(began.elapsed() < Duration::from_secs(2), "{what} waited for an answer: {:?}", began.elapsed());
    out
}

#[test]
fn with_nothing_reachable_mail_is_read_and_written_and_sent_later() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    // one that left this device
    let gone = "a prize for later";
    arrives(&w.mail, gone);
    ann.test_box_fetch(&away.ann_box);
    list(ann, MailFilter::default());
    w.sync(ann);
    let left = |c: &mut commonty_storage::client::Client| {
        for _ in 0..50 {
            c.reclaim_cache();
        }
        Ok(())
    };
    ann.with_client_mut(left).unwrap();
    // and one that is here
    arrives(&w.mail, "a prize");
    ann.test_box_fetch(&away.ann_box);
    list(ann, MailFilter::default());
    let l = ann.mail(&Mail::List { filter: MailFilter::default() }).unwrap();
    let id_of = |subject: &str| l["entries"].as_array().unwrap().iter().find(|e| e["subject"] == subject).unwrap()["id"].as_str().unwrap().to_string();
    let open = |id: String| ann.mail(&Mail::Open { id, quietly: true });

    away.go(SILENT);
    assert_eq!(quick("open one that is not here", || open(id_of(gone))).unwrap_err(), "This email is not on this device and cannot be fetched now.");
    let l = quick("list", || ann.mail(&Mail::List { filter: MailFilter::default() }).unwrap());
    assert_eq!((l["entries"].as_array().unwrap().len(), &l["protectionWarning"]), (2, &Value::Null));
    let id = id_of("a prize");
    quick("open", || ann.mail(&Mail::Open { id: id.clone(), quietly: true }).unwrap());
    quick("mark", || ann.mail(&Mail::Mark { id: id.clone(), read: Some(true), spam: None }).unwrap());
    quick("search", || ann.mail(&Mail::List { filter: MailFilter { text: Some("casino".into()), ..Default::default() } }).unwrap());
    let big = vec![7u8; 10 << 20];
    let files: Vec<DraftFile> = serde_json::from_value(quick("attach 10 MB", || ann.attach_files(&[], vec![("big.bin".into(), big.clone())]).unwrap())).unwrap();
    let t = DraftText { files, ..text("bob", "", "", "at ten") };
    let draft = quick("save the draft", || keep(ann, &t));
    quick("drafts", || ann.mail(&Mail::Drafts).unwrap());
    away.lines.iter().for_each(|l| l.store(REFUSES, Ordering::SeqCst));
    assert_eq!(ann.mail(&Mail::TakeIn).unwrap(), json!({ "changed": false }));
    let waits = json!({ "ok": true, "waits": true });
    assert_eq!(quick("send", || go(ann, &t, draft)).unwrap(), waits);
    let row = &ann.mail(&Mail::Drafts).unwrap()[0];
    assert_eq!((&row["waits"], &row["maybeSent"]), (&json!(true), &json!(false)));
    let tries = |d: &Device, but: &[&str]| d.mail(&Mail::SendWaiting { but: but.iter().map(|s| s.to_string()).collect() }).unwrap();
    let is = |sent: usize, waiting: usize| json!({ "sent": sent, "waiting": waiting, "problems": [] });
    assert_eq!(tries(ann, &[]), is(0, 1));

    // the app ends, and starts again
    ann.lock(Why::Asked);
    assert!(ann.mail(&Mail::SendWaiting { but: vec![] }).is_err());
    ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
    assert_eq!(tries(ann, &[]), is(0, 1));
    away.back();
    // not one the window has open
    assert_eq!(tries(ann, &[ID]), is(0, 1));
    assert_eq!(tries(ann, &[]), is(1, 0));
    assert_eq!(ann.mail(&Mail::Drafts).unwrap(), json!([]));
    receive(bob);
    let l = list(&bob.0, MailFilter::default());
    assert_eq!((l["entries"].as_array().unwrap().len(), l["entries"][0]["attachments"].as_u64()), (1, Some(1)));
}

#[test]
fn a_mail_that_waits_and_is_changed_or_wrong_goes_to_nobody() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    let tries = || ann.mail(&Mail::SendWaiting { but: vec![] }).unwrap();
    // changed since: Send is the person's again
    away.go(REFUSES);
    let t = text("bob", "", "", "at ten");
    assert_eq!(go(ann, &t, keep(ann, &t)).unwrap()["waits"], true);
    let changed = DraftText { body: "at noon".into(), ..t };
    keep(ann, &changed);
    away.back();
    assert_eq!(tries(), json!({ "sent": 0, "waiting": 0, "problems": [] }));
    receive(bob);
    assert_eq!(list(&bob.0, MailFilter::default())["entries"], json!([]));
    assert_eq!(again(ann).unwrap(), json!({ "ok": true }));
    // to nobody there is: said once, and under Drafts
    away.go(REFUSES);
    let t = text("nobody", "", "", "at ten");
    assert_eq!(go(ann, &t, keep(ann, &t)).unwrap()["waits"], true);
    away.back();
    assert_eq!(tries(), json!({ "sent": 0, "waiting": 0, "problems": [{ "id": ID, "why": "nobody is not a member" }] }));
    assert_eq!(tries()["problems"], json!([]));
    assert_eq!(ann.mail(&Mail::Drafts).unwrap()[0]["waits"], false);
}

// everything answers but the question for bob's key: it waits as for any
// answer that is missing, and a person who can have no mail is still said
#[test]
fn a_mail_waits_when_only_the_key_is_not_answered() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    away.lines[0].store(NO_KEYS, Ordering::SeqCst);
    let t = text("bob", "", "", "at ten");
    assert_eq!(go(ann, &t, keep(ann, &t)).unwrap(), json!({ "ok": true, "waits": true }));
    assert!(!crate::drafts::older::opens(ann, ID), "an older version shows it as a draft that stays");
    assert_eq!(tries(ann), json!({ "sent": 0, "waiting": 1, "problems": [] }));
    away.lines[0].store(ANSWERS, Ordering::SeqCst);
    assert_eq!(tries(ann), json!({ "sent": 1, "waiting": 0, "problems": [] }));
    assert_eq!(bodies(bob).len(), 1);
}

// the mail service takes no more for bob until his device took some: his copy
// waits and nobody is told to send it again, the others' go
#[test]
fn a_mail_waits_for_a_member_who_has_too_many_waiting() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let (bob, cem) = (&w.member("bob"), &w.member("cem"));
    pump(&w.svc, &w.mail, now());
    away.lines[1].store(BOB_FULL, Ordering::SeqCst);
    let t = text("bob, cem", "", "", "at ten");
    assert_eq!(go(ann, &t, keep(ann, &t)).unwrap(), json!({ "ok": true, "waits": true }));
    assert_eq!((bodies(cem).len(), bodies(bob).len()), (1, 0));
    assert_eq!(tries(ann), json!({ "sent": 0, "waiting": 1, "problems": [] }));
    away.lines[1].store(ANSWERS, Ordering::SeqCst);
    assert_eq!(tries(ann), json!({ "sent": 1, "waiting": 0, "problems": [] }));
    assert_eq!((bodies(cem).len(), bodies(bob).len()), (1, 1));
}

fn tries(d: &Device) -> Value {
    d.mail(&Mail::SendWaiting { but: vec![] }).unwrap()
}

// two that wait for bob, "one" and "two", and the line back
fn two_wait(ann: &Device, away: &Away) {
    away.go(REFUSES);
    for (id, body) in [(ID, "one"), (OTHER, "two")] {
        assert_eq!(go(ann, &text("bob", "", "", body), keep_as(ann, id, &text("bob", "", "", body))).unwrap()["waits"], true);
    }
    away.back();
}

const OTHER: &str = "0123456789abcdef0123456789abcdee";

fn keep_as(d: &Device, id: &str, t: &DraftText) -> DraftRef {
    let on = d.mail(&Mail::DraftOpen { id: id.into() }).unwrap()["stamp"].as_str().map(String::from);
    let saved = d.mail(&Mail::DraftSave { id: id.into(), text: t.clone(), on }).unwrap();
    DraftRef { id: id.into(), stamp: saved["stamp"].as_str().unwrap().into() }
}

fn bodies(who: &(Device, PathBuf)) -> Vec<String> {
    receive(who);
    let l = list(&who.0, MailFilter::default());
    let open = |e: &Value| who.0.mail(&Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: true }).unwrap()["parts"].to_string();
    let mut all: Vec<_> = l["entries"].as_array().unwrap().iter().map(open).collect();
    all.sort();
    all
}

#[test]
fn a_mail_that_waits_does_not_go_once_it_is_discarded() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    let hold = |held: bool| ann.mail(&Mail::DraftHold { id: ID.into(), held }).unwrap();
    two_wait(ann, away);
    hold(true);
    assert_eq!(tries(ann)["sent"], 1);
    // the app ends before the Undo has passed: it is a draft
    ann.lock(Why::Asked);
    ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
    assert_eq!(tries(ann), json!({ "sent": 0, "waiting": 0, "problems": [] }));
    assert_eq!(bodies(bob).len(), 1);
    let left = ann.mail(&Mail::Drafts).unwrap();
    assert_eq!((left.as_array().unwrap().len(), &left[0]["id"], &left[0]["waits"]), (1, &json!(ID), &json!(false)));
    // Undo: it waits again
    hold(false);
    assert_eq!(ann.mail(&Mail::Drafts).unwrap()[0]["waits"], true);
    assert_eq!(tries(ann)["sent"], 1);
    assert_eq!(bodies(bob).len(), 2);
}

#[test]
fn what_is_changed_or_discarded_while_another_goes_does_not_go() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let (bob, carol) = (&w.member("bob"), &w.member("carol"));
    pump(&w.svc, &w.mail, now());
    // both changed while the first goes, whichever it is
    two_wait(ann, away);
    let d = ann.clone();
    crate::send::stop::then(ann, 1, Box::new(move || {
        for id in [ID, OTHER] {
            keep_as(&d, id, &text("bob", "", "", "three"));
        }
        Ok(())
    }));
    for _ in 0..3 {
        tries(ann);
    }
    let had = bodies(bob);
    assert!(had.len() == 1 && !had[0].contains("three"), "{had:?}");
    // the new words are all there, also of the one that went
    for id in [ID, OTHER] {
        let now = ann.mail(&Mail::DraftOpen { id: id.into() }).unwrap();
        assert_eq!((&now["body"], &now["waits"]), (&json!("three"), &json!(false)));
        ann.mail(&Mail::DraftRemove { draft: DraftRef { id: id.into(), stamp: now["stamp"].as_str().unwrap().into() } }).unwrap();
    }
    // discarded between two people: the second does not get it
    const THIRD: &str = "0123456789abcdef0123456789abcded";
    away.go(REFUSES);
    let t = text("bob, carol", "", "", "four");
    assert_eq!(go(ann, &t, keep_as(ann, THIRD, &t)).unwrap()["waits"], true);
    away.back();
    let d = ann.clone();
    crate::send::stop::then(ann, 1, Box::new(move || d.mail(&Mail::DraftHold { id: THIRD.into(), held: true }).map(drop)));
    assert_eq!(tries(ann), json!({ "sent": 0, "waiting": 0, "problems": [] }));
    assert_eq!(tries(ann)["sent"], 0);
    assert_eq!((bodies(bob).len(), bodies(carol).len()), (2, 0));
}

#[test]
fn only_what_send_was_pressed_for_goes_later() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    away.go(REFUSES);
    // another text took the draft's place before Send was heard, in the same
    // second: neither goes by itself
    let draft = keep(ann, &text("bob", "", "", "ours"));
    keep(ann, &text("bob", "", "", "theirs"));
    assert_eq!(go(ann, &text("bob", "", "", "ours"), draft).unwrap_err(), "The mail service did not answer: not sent");
    assert_eq!(ann.mail(&Mail::Drafts).unwrap()[0]["waits"], false);
    away.back();
    assert_eq!(tries(ann)["sent"], 0);
    assert_eq!(bodies(bob).len(), 0);
    // changed within the second that Send was pressed in
    away.go(REFUSES);
    let t = text(" bob ,", "", "", "ours");
    assert_eq!(go(ann, &text("bob ,", "", "", "ours"), keep(ann, &t)).unwrap()["waits"], true);
    keep(ann, &text("bob", "", "", "changed"));
    away.back();
    assert_eq!(tries(ann)["sent"], 0);
    // and the names as the window sends them, without the spaces, are the same
    away.go(REFUSES);
    assert_eq!(go(ann, &text("bob ,", "", "", "ours"), keep(ann, &t)).unwrap()["waits"], true);
    away.back();
    assert_eq!(tries(ann)["sent"], 1);
    assert_eq!(bodies(bob).len(), 1);
}

// Send was pressed, and the app ended before its Undo had passed: it goes once
// the app is open again, to whom the person confirmed, and once
#[test]
fn a_press_on_send_outlives_the_app() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    bob.0.mail(&Mail::MakeAlias { name: "shop.x7f2".into() }).unwrap();
    let press = |whom: Option<&str>| {
        let confirm = whom.map(|w| [("shop.x7f2".to_string(), w.to_string())].into());
        ann.mail(&Mail::SendSoon { id: ID.into(), confirm }).unwrap();
    };
    let ends = || {
        ann.lock(Why::Asked);
        ann.unlock(Some("654321")).unwrap();
    };
    let passes = || crate::drafts::undo_passed(ann, ID);
    // taken back: it stays a draft
    keep(ann, &text("shop.x7f2", "", "", "seeds"));
    press(Some("bob"));
    press(None);
    ends();
    assert_eq!((tries(ann)["sent"].as_u64(), ann.mail(&Mail::Drafts).unwrap()[0]["waits"].as_bool()), (Some(0), Some(false)));
    // an alias that reaches another than was confirmed: said, and not sent
    press(Some("carol"));
    ends();
    passes();
    let r = tries(ann);
    assert_eq!((r["sent"].as_u64(), r["problems"][0]["why"].as_str()), (Some(0), Some("Not sent: shop.x7f2 reaches bob")), "{r}");
    // not while its Undo stands, nor with no line; then it goes
    press(Some("bob"));
    assert_eq!((tries(ann)["sent"].as_u64(), tries(ann)["waiting"].as_u64()), (Some(0), Some(1)));
    let note = std::fs::read_to_string(ann.dir.join(crate::drafts::waits_file(ID).unwrap())).unwrap();
    assert!(!note.contains("bob") && !note.contains("shop"), "{note}");
    ends();
    passes();
    assert_eq!(ann.mail(&Mail::Drafts).unwrap()[0]["waits"], true);
    away.go(REFUSES);
    assert_eq!(tries(ann)["sent"], 0);
    ends();
    away.back();
    assert_eq!(tries(ann)["sent"], 1);
    assert_eq!(tries(ann)["sent"], 0);
    assert_eq!(bodies(bob).len(), 1);
}

// what cannot be said to wait is not promised to go
#[test]
fn a_mail_that_cannot_be_kept_waiting_is_said_not_to_be_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let _bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    away.go(REFUSES);
    // no folder can be made where a file is
    std::fs::write(ann.dir.join("mail-waiting"), b"x").unwrap();
    let t = text("bob", "", "", "seeds");
    let why = go(ann, &t, keep(ann, &t)).unwrap_err();
    assert!(why.starts_with("The mail service did not answer: not sent. That it waits could not be saved here"), "{why}");
    assert_eq!(ann.mail(&Mail::Drafts).unwrap()[0]["waits"], false);
}
