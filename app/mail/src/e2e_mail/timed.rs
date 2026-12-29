// A draft that goes by itself from a time on (later.rs) on whole devices: from
// whichever is open then, once, and only while it says what it said.
use super::away::{ann, Away, ANSWERS, REFUSES};
use super::sending::count;
use super::several::{go, keep, receive, second, text, ID};
use super::*;
use crate::drafts::older::opens;
use crate::records;

fn at(d: &Device, when: Option<u64>) {
    d.mail(&Mail::SendLater { id: ID.into(), when, confirm: Default::default() }).unwrap();
}

fn look(d: &Device) -> Value {
    d.mail(&Mail::SendWaiting { but: vec![] }).unwrap()
}

// when the list says it goes, and whether it waits
fn row(d: &Device) -> (Value, Value) {
    let all = d.mail(&Mail::Drafts).unwrap();
    all.as_array().unwrap().iter().find(|r| r["id"] == ID).map_or((Value::Null, Value::Null), |r| (r["sends"].clone(), r["waits"].clone()))
}

fn reach(when: u64) {
    while records::now() < when {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn both(w: &World, all: [&Device; 2]) {
    for _ in 0..3 {
        for d in all {
            d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            w.sync(d);
            d.mail(&Mail::TakeIn).unwrap();
            d.inner().synced = records::now();
        }
    }
}

#[test]
fn at_its_time_it_goes_from_the_devices_that_are_open_and_arrives_once() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let bob = &w.member("bob");
    keep(ann, &text("bob", "", "", "at ten"));
    let desk = &second(&w, ann);
    pump(&w.svc, &w.mail, now());
    let when = records::now() + 6;
    at(ann, Some(when));
    both(&w, [ann, desk]);
    assert_eq!((look(desk)["sent"].as_u64(), look(desk)["next"].as_u64(), row(desk)), (Some(0), Some(when), (json!(when), json!(false))));
    reach(when);
    // the one is stopped once bob has it, and the other has not heard of it
    crate::send::stop::after(desk, 1);
    look(desk);
    receive(bob);
    assert_eq!(count(&bob.0, false, "Garden"), 1);
    assert_eq!((look(ann)["sent"].as_u64(), row(ann).0), (Some(1), Value::Null));
    // and the first goes on, as after a restart
    look(desk);
    receive(bob);
    both(&w, [ann, desk]);
    for d in [ann, desk] {
        assert_eq!((look(d)["sent"].as_u64(), row(d).0, count(d, true, "Garden")), (Some(0), Value::Null, 1));
    }
    receive(bob);
    assert_eq!(count(&bob.0, false, "Garden"), 1);
}

// an older version knows no time: it does not show it as a draft that stays
#[test]
fn an_older_version_does_not_open_one_that_goes_by_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    keep(ann, &text("bob", "", "", "at ten"));
    assert!(opens(ann, ID), "a plain draft is as before");
    let when = records::now() + 3600;
    at(ann, Some(when));
    assert!(!opens(ann, ID));
    // left as it was opened, it goes all the same
    let same: DraftText = serde_json::from_value(ann.mail(&Mail::DraftOpen { id: ID.into() }).unwrap()).unwrap();
    assert_eq!(same, DraftText { goes: true, ..text("bob", "", "", "at ten") });
    keep(ann, &same);
    assert_eq!((opens(ann, ID), row(ann).0), (false, json!(when)));
    // changed, it does not go, and is a plain one again
    keep(ann, &text("bob", "", "", "at eleven"));
    assert_eq!((opens(ann, ID), row(ann).0), (true, Value::Null));
}

#[test]
fn taken_back_changed_or_discarded_it_does_not_go() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let bob = &w.member("bob");
    let first = text("bob", "", "", "at ten");
    keep(ann, &first);
    let desk = &second(&w, ann);
    pump(&w.svc, &w.mail, now());
    let none = |d: &Device, why: &str| {
        look(d);
        receive(bob);
        assert_eq!((count(&bob.0, false, "Garden"), row(d).1), (0, json!(false)), "{why}");
    };
    // taken back on another device: known here once this one has synced
    at(ann, Some(1));
    both(&w, [ann, desk]);
    at(ann, None);
    desk.inner().synced = 0;
    let l = look(desk);
    assert!(l["next"].as_u64().unwrap() <= records::now() + 15 && l["sent"] == 0, "it waits to hear of the others: {l}");
    none(desk, "before a sync");
    both(&w, [ann, desk]);
    none(desk, "taken back");
    // it says something else, saved by an app that knows nothing of the time
    at(ann, Some(1));
    keep(ann, &text("bob", "", "", "at eleven"));
    assert_eq!(row(ann).0, Value::Null);
    none(ann, "changed");
    // discarded, while its Undo is there; taken up again before its time
    let hold = |held| ann.mail(&Mail::DraftHold { id: ID.into(), held }).unwrap();
    let when = records::now() + 4;
    at(ann, Some(when));
    hold(true);
    hold(false);
    none(ann, "not its time yet");
    hold(true);
    reach(when);
    none(ann, "held");
    // saved again as it was, as an older app does: the same mail, and once
    hold(false);
    keep(ann, &text("bob", "", "", "at eleven"));
    look(ann);
    look(ann);
    receive(bob);
    assert_eq!(count(&bob.0, false, "Garden"), 1);
}

#[test]
fn with_no_sync_to_be_had_it_goes_all_the_same() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let bob = &w.member("bob");
    keep(ann, &text("bob", "", "", "at ten"));
    pump(&w.svc, &w.mail, now());
    at(ann, Some(1));
    ann.inner().synced = 0;
    assert_eq!(look(ann)["sent"], 0);
    crate::send::waited(ann, 180);
    assert_eq!(look(ann)["sent"], 1);
    receive(bob);
    assert_eq!(count(&bob.0, false, "Garden"), 1);
}

fn lines(away: &Away, how: u8) {
    away.lines.iter().for_each(|l| l.store(how, std::sync::atomic::Ordering::SeqCst));
}

// Send with no line: it waits, and goes once there is one
fn sent_with_no_line(d: &Device, away: &Away, t: &DraftText) {
    lines(away, REFUSES);
    assert_eq!(go(d, t, keep(d, t)).unwrap(), json!({ "ok": true, "waits": true }));
    assert_eq!((row(d), look(d)["waiting"].as_u64()), ((Value::Null, json!(true)), Some(1)));
}

#[test]
fn one_that_waits_and_is_given_a_time_goes_then_and_not_before() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    sent_with_no_line(ann, away, &text("bob", "", "", "at ten"));
    let when = records::now() + 5;
    at(ann, Some(when));
    assert_eq!(row(ann), (json!(when), json!(false)));
    lines(away, ANSWERS);
    let l = look(ann);
    receive(bob);
    assert_eq!((count(&bob.0, false, "Garden"), &l["waiting"], &l["next"]), (0, &json!(0), &json!(when)), "it went before its time");
    reach(when);
    ann.inner().synced = records::now();
    look(ann);
    look(ann);
    receive(bob);
    assert_eq!((count(&bob.0, false, "Garden"), row(ann).0), (1, Value::Null));
}

// it waits on the one device, and the other gives it a time
#[test]
fn a_time_given_on_another_device_holds_here_too() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    let t = text("bob", "", "", "at ten");
    keep(ann, &t);
    let desk = &second(&w, ann);
    pump(&w.svc, &w.mail, now());
    sent_with_no_line(ann, away, &t);
    lines(away, ANSWERS);
    both(&w, [ann, desk]);
    reach(records::now() + 2);
    let when = records::now() + 3600;
    at(desk, Some(when));
    both(&w, [ann, desk]);
    look(ann);
    receive(bob);
    assert_eq!((count(&bob.0, false, "Garden"), row(ann)), (0, (json!(when), json!(false))), "it went before its time");
    // taken back there, it stays here: the Send before that is over
    at(desk, None);
    both(&w, [ann, desk]);
    look(ann);
    receive(bob);
    assert_eq!((count(&bob.0, false, "Garden"), row(ann)), (0, (Value::Null, json!(false))));
    // pressed again it goes, once
    go(ann, &t, keep(ann, &t)).unwrap();
    look(ann);
    receive(bob);
    assert_eq!(count(&bob.0, false, "Garden"), 1);
}

// the other way round: Send does not leave the time standing
#[test]
fn one_with_a_time_goes_at_once_when_send_is_pressed() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    let t = text("bob", "", "", "at ten");
    keep(ann, &t);
    at(ann, Some(records::now() + 3600));
    sent_with_no_line(ann, away, &t);
    // discarded, and its Undo: it waits on
    for held in [true, false] {
        ann.mail(&Mail::DraftHold { id: ID.into(), held }).unwrap();
    }
    assert_eq!(row(ann), (Value::Null, json!(true)));
    lines(away, ANSWERS);
    look(ann);
    look(ann);
    receive(bob);
    assert_eq!((count(&bob.0, false, "Garden"), row(ann).0), (1, Value::Null));
}

// that it waits cannot be taken away: said, and no time is given
#[test]
fn no_time_is_given_while_it_would_go_before() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    keep(ann, &text("bob", "", "", "at ten"));
    let note = ann.dir.join(crate::drafts::waits_file(ID).unwrap());
    std::fs::create_dir_all(note.join("in the way")).unwrap();
    assert!(ann.mail(&Mail::SendLater { id: ID.into(), when: Some(records::now() + 3600), confirm: Default::default() }).is_err());
    std::fs::remove_dir_all(&note).unwrap();
    assert_eq!(row(ann), (Value::Null, json!(false)));
}
